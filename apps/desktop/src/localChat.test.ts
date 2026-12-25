import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { ChatPhase } from "./bindings/ChatPhase";
import { call } from "./host/api";
import { pair, releaseDesktop, requests } from "./localChat";

vi.mock("./host/api", () => ({ call: vi.fn() }));
const host = vi.mocked(call);
type Options = Parameters<typeof pair>[0];

beforeEach(() => { vi.useFakeTimers(); });
afterEach(() => {
  vi.useRealTimers();
  host.mockReset();
});

function delayed<T>() {
  let finish!: (value: T) => void;
  const promise = new Promise<T>(resolve => { finish = resolve; });
  return { promise, finish };
}

function client() {
  const off = vi.fn();
  const listen = vi.fn<Options["listen"]>().mockResolvedValue(off);
  const focus = (active: boolean) => listen.mock.calls[0]![0](active);
  const send = vi.fn<Options["send"]>().mockResolvedValue("detached");
  const show = vi.fn<Options["show"]>();
  const expand = vi.fn();
  const failedRestore = vi.fn();
  const link = pair({ send, listen, show, expand, failedRestore });
  return { ...link, send, listen, focus, off, show, expand, failedRestore };
}

describe("local desktop window", () => {
  it("keeps the same lease behind a dialog across focus changes, checks and resize", async () => {
    const c = client();
    c.send.mockResolvedValue("linked");
    await c.start();
    c.focus(false);
    c.focus(true);
    c.overlay(true);
    await vi.advanceTimersByTimeAsync(1000);
    c.focus(false);
    c.focus(true);
    c.resize();
    await vi.advanceTimersByTimeAsync(50);
    c.overlay(false);
    await vi.advanceTimersByTimeAsync(150);
    expect(c.send.mock.calls).toEqual([["attach"], ["cover"], ["cover"], ["cover"], ["check"]]);
    expect(c.expand).not.toHaveBeenCalled();
    expect(c.show.mock.calls.filter(([phase]) => phase === "starting")).toHaveLength(1);
    c.close();
    expect(vi.getTimerCount()).toBe(0);
  });

  it("reconciles dialog changes during launch and an outstanding cover without a polling delay", async () => {
    const c = client();
    const attach = delayed<ChatPhase>();
    const cover = delayed<ChatPhase>();
    c.send.mockReturnValueOnce(attach.promise).mockReturnValueOnce(cover.promise).mockResolvedValue("linked");
    const started = c.start();
    c.overlay(true);
    attach.finish("linked");
    await vi.advanceTimersByTimeAsync(0);
    expect(c.send.mock.calls).toEqual([["attach"], ["cover"]]);
    c.overlay(false);
    c.overlay(true);
    c.overlay(false);
    cover.finish("linked");
    await started;
    await vi.advanceTimersByTimeAsync(0);
    expect(c.send.mock.calls).toEqual([["attach"], ["cover"], ["check"]]);
    c.close();
  });

  it("still reacts to a moved client and never uncovers it after closing", async () => {
    const c = client();
    c.send.mockResolvedValueOnce("starting").mockResolvedValueOnce("linked").mockResolvedValueOnce("moved");
    await c.start();
    c.overlay(true);
    await vi.advanceTimersByTimeAsync(2200);
    expect(c.expand).toHaveBeenCalledTimes(1);
    c.close();
    c.overlay(false);
    await vi.advanceTimersByTimeAsync(2000);
    expect(c.send.mock.calls).toEqual([["attach"], ["cover"], ["cover"], ["detach"]]);
  });

  it("coalesces native resizes into one immediate check without adding another polling loop", async () => {
    const c = client();
    c.send.mockResolvedValue("linked");
    await c.start();
    c.resize();
    await vi.advanceTimersByTimeAsync(30);
    c.resize();
    await vi.advanceTimersByTimeAsync(50);
    expect(c.send.mock.calls).toEqual([["attach"], ["check"]]);
    await vi.advanceTimersByTimeAsync(1000);
    expect(c.send).toHaveBeenCalledTimes(3);
    c.resize();
    c.close();
    await vi.advanceTimersByTimeAsync(1000);
    expect(c.send.mock.calls.slice(3)).toEqual([["detach"]]);
  });

  it("waits for a real return and lets a click in the review column finish first", async () => {
    const c = client();
    c.send.mockResolvedValueOnce("linked");
    await c.start();
    c.focus(true);
    vi.advanceTimersByTime(200);
    expect(c.expand).not.toHaveBeenCalled();
    c.focus(false);
    c.focus(true);
    vi.advanceTimersByTime(119);
    expect(c.expand).not.toHaveBeenCalled();
    c.focus(false);
    vi.advanceTimersByTime(200);
    expect(c.expand).not.toHaveBeenCalled();
    c.focus(true);
    c.focus(true);
    vi.advanceTimersByTime(120);
    expect(c.expand).toHaveBeenCalledTimes(1);
    c.close();
    expect(c.off).toHaveBeenCalledTimes(1);
    expect(vi.getTimerCount()).toBe(0);
  });

  it("catches a round trip during activation, ignoring repeated launch clicks", async () => {
    const c = client();
    const window = delayed<ChatPhase>();
    c.send.mockReturnValueOnce(window.promise);
    const started = c.start();
    await vi.advanceTimersByTimeAsync(0);
    expect(c.listen).toHaveBeenCalledBefore(c.send);
    await c.start();
    await c.authorize();
    c.focus(false);
    c.focus(true);
    await vi.advanceTimersByTimeAsync(2000);
    expect(c.send.mock.calls).toEqual([["attach"]]);
    expect(c.expand).not.toHaveBeenCalled();
    window.finish("linked");
    await started;
    vi.advanceTimersByTime(120);
    expect(c.expand).toHaveBeenCalledTimes(1);
    c.close();
  });

  it.each(["unsupported", "missing", "permission", "small", "space", "unavailable"] as const)(
    "does not poll, authorize or expand when the window reports %s", async phase => {
      const c = client();
      c.send.mockResolvedValueOnce(phase);
      await c.start();
      c.focus(false);
      c.focus(true);
      await vi.advanceTimersByTimeAsync(5000);
      expect(c.send.mock.calls).toEqual([["attach"]]);
      expect(c.show.mock.calls).toEqual([["starting"], [phase]]);
      expect(c.expand).not.toHaveBeenCalled();
      expect(vi.getTimerCount()).toBe(0);
      c.close();
    },
  );

  it("requires explicit authorization and reuses its listener when permission is granted", async () => {
    const c = client();
    c.send.mockResolvedValueOnce("permission").mockResolvedValueOnce("permission")
      .mockResolvedValueOnce("ready").mockResolvedValueOnce("linked");
    await c.start();
    await c.authorize();
    c.focus(false);
    c.focus(true);
    await vi.advanceTimersByTimeAsync(3000);
    expect(c.send.mock.calls).toEqual([["attach"], ["authorize"]]);
    await c.authorize();
    expect(c.listen).toHaveBeenCalledTimes(1);
    expect(c.send.mock.calls).toEqual([["attach"], ["authorize"], ["authorize"], ["attach"]]);
    expect(c.show).toHaveBeenLastCalledWith("linked");
    vi.advanceTimersByTime(120);
    expect(c.expand).not.toHaveBeenCalled();
    c.close();
  });

  it("unsubscribes a late focus listener without starting the app", async () => {
    const c = client();
    const listener = delayed<() => void>();
    c.listen.mockReturnValueOnce(listener.promise);
    const started = c.start();
    c.close();
    c.close();
    listener.finish(c.off);
    await started;
    c.focus(false);
    c.focus(true);
    expect(c.off).toHaveBeenCalledTimes(1);
    expect(c.send.mock.calls).toEqual([["detach"]]);
    expect(vi.getTimerCount()).toBe(0);
  });

  it("ignores a permission grant arriving after the review closed", async () => {
    const c = client();
    const permission = delayed<ChatPhase>();
    c.send.mockReturnValueOnce(permission.promise);
    const started = c.authorize();
    await vi.advanceTimersByTimeAsync(0);
    c.close();
    permission.finish("ready");
    await started;
    expect(c.send.mock.calls).toEqual([["authorize"], ["detach"]]);
    expect(vi.getTimerCount()).toBe(0);
  });

  it.each(["attach", "authorize"] as const)("reports a late restoration failure after %s", async action => {
    const c = client();
    const window = delayed<ChatPhase>();
    if (action === "authorize") c.send.mockResolvedValueOnce("ready");
    c.send.mockReturnValueOnce(window.promise);
    const started = action === "authorize" ? c.authorize() : c.start();
    await vi.advanceTimersByTimeAsync(0);
    expect(c.send).toHaveBeenLastCalledWith("attach");
    c.close();
    window.finish("restoreFailed");
    await started;
    expect(c.show.mock.calls).toEqual([["starting"]]);
    expect(c.failedRestore).toHaveBeenCalledTimes(1);
    expect(vi.getTimerCount()).toBe(0);
  });

  it.each(["moved", "detached", "restoreFailed"] as const)(
    "stops checking and expands after %s, with no overlapping checks", async phase => {
      const c = client();
      const check = delayed<ChatPhase>();
      c.send.mockResolvedValueOnce("linked").mockReturnValueOnce(check.promise);
      await c.start();
      await vi.advanceTimersByTimeAsync(999);
      expect(c.send.mock.calls).toEqual([["attach"]]);
      await vi.advanceTimersByTimeAsync(3001);
      expect(c.send.mock.calls).toEqual([["attach"], ["check"]]);
      check.finish(phase);
      await vi.advanceTimersByTimeAsync(3000);
      expect(c.show).toHaveBeenLastCalledWith(phase);
      expect(c.failedRestore).toHaveBeenCalledTimes(phase === "restoreFailed" ? 1 : 0);
      expect(c.expand).toHaveBeenCalledTimes(1);
      expect(vi.getTimerCount()).toBe(0);
      c.close();
    },
  );

  it.each(["moved", "detached"] as const)("cannot cancel a %s handoff by losing focus again", async phase => {
    const c = client();
    c.send.mockResolvedValueOnce("linked").mockResolvedValueOnce(phase);
    await c.start();
    await vi.advanceTimersByTimeAsync(990);
    c.focus(false);
    c.focus(true);
    // The health check ends this pairing before the 120 ms click delay elapses.
    await vi.advanceTimersByTimeAsync(10);
    expect(c.show).toHaveBeenLastCalledWith(phase);
    c.focus(false);
    await vi.advanceTimersByTimeAsync(120);
    expect(c.expand).toHaveBeenCalledTimes(1);
    expect(vi.getTimerCount()).toBe(0);
    c.close();
  });

  it("returns to the IDE if an established connection stops responding", async () => {
    const c = client();
    c.send.mockResolvedValueOnce("linked").mockRejectedValueOnce(new Error("disconnected"));
    await c.start();
    await vi.advanceTimersByTimeAsync(2500);
    expect(c.show).toHaveBeenLastCalledWith("unavailable");
    expect(c.expand).toHaveBeenCalledTimes(1);
    expect(c.send.mock.calls).toEqual([["attach"], ["check"]]);
    expect(vi.getTimerCount()).toBe(0);
    c.close();
  });

  it("checks a pending activation until linked and closes before a scheduled handoff", async () => {
    const c = client();
    c.send.mockResolvedValueOnce("starting").mockResolvedValueOnce("linked").mockResolvedValueOnce("restoreFailed");
    await c.start();
    await vi.advanceTimersByTimeAsync(1000);
    expect(c.show).toHaveBeenLastCalledWith("linked");
    c.focus(false);
    c.focus(true);
    c.close();
    await vi.advanceTimersByTimeAsync(3000);
    expect(c.expand).not.toHaveBeenCalled();
    expect(c.failedRestore).toHaveBeenCalledTimes(1);
    expect(c.send.mock.calls).toEqual([["attach"], ["check"], ["detach"]]);
  });
});

describe("desktop client requests", () => {
  it("waits for the native child and retries failed restoration before closing", async () => {
    const last = delayed<ChatPhase>();
    host.mockResolvedValueOnce("linked").mockResolvedValueOnce("restoreFailed").mockReturnValueOnce(last.promise);
    await requests(8, 7, "DeepSeek Harness")("attach");
    await expect(releaseDesktop()).resolves.toBe(false);
    const done = vi.fn();
    const closing = releaseDesktop().then(done);
    await vi.advanceTimersByTimeAsync(0);
    expect(done).not.toHaveBeenCalled();
    expect(host).toHaveBeenLastCalledWith("activity.localChat", { project: 8, session: 7, app: "DeepSeek Harness", action: "detach" });
    last.finish("detached");
    await closing;
    expect(done).toHaveBeenCalledWith(true);
    await expect(releaseDesktop()).resolves.toBe(true);
    expect(host).toHaveBeenCalledTimes(3);
  });

  it("does not trap close after the host has already removed the project", async () => {
    host.mockResolvedValueOnce("linked").mockRejectedValueOnce({ code: "notFound" });
    await requests(5, 2, "ChatGPT")("attach");
    await expect(releaseDesktop()).resolves.toBe(true);
  });

  it("skips a queued launch if the review closes before its turn", async () => {
    host.mockResolvedValue("detached");
    const send = requests(8, 1);
    const first = send("attach");
    const last = send("detach");
    await expect(first).resolves.toBe("detached");
    await last;
    await expect(send("check")).resolves.toBe("detached");
    expect(host.mock.calls).toEqual([["activity.localChat", { project: 8, session: 1, action: "detach" }]]);
  });

  it("never sends a new attach after closing between microtasks", async () => {
    host.mockResolvedValue("detached");
    const send = requests(7, 1);
    const first = send("attach");
    await Promise.resolve();
    const beforeClose = host.mock.calls.length;
    await Promise.all([first, send("detach")]);
    for (const [, params] of host.mock.calls.slice(beforeClose)) expect(params).toMatchObject({ action: "detach" });
  });

  it("cancels in flight then finishes restoring the old window before activating another project", async () => {
    const first = delayed<ChatPhase>();
    const last = delayed<ChatPhase>();
    host.mockReturnValueOnce(first.promise).mockResolvedValueOnce("restoreFailed")
      .mockReturnValueOnce(last.promise).mockResolvedValueOnce("linked");
    const old = requests(8, 1);
    const attach = old("attach");
    await vi.advanceTimersByTimeAsync(0);
    const detach = old("detach");
    const next = requests(9, 2)("attach");
    const cancel = ["activity.localChat", { project: 8, session: 1, action: "detach" }];
    expect(host.mock.calls).toEqual([
      ["activity.localChat", { project: 8, session: 1, action: "attach" }], cancel,
    ]);
    first.finish("detached");
    await attach;
    await vi.advanceTimersByTimeAsync(0);
    expect(host.mock.calls).toHaveLength(3);
    expect(host.mock.calls[2]).toEqual(cancel);
    last.finish("detached");
    await expect(detach).resolves.toBe("restoreFailed");
    await expect(next).resolves.toBe("linked");
    expect(host).toHaveBeenLastCalledWith("activity.localChat", { project: 9, session: 2, action: "attach" });
  });

  it("keeps an early restoration warning when the project closes before the last detach", async () => {
    const first = delayed<ChatPhase>();
    host.mockReturnValueOnce(first.promise).mockResolvedValueOnce("restoreFailed")
      .mockRejectedValueOnce(new Error("project closed"));
    const send = requests(4, 1);
    const attach = send("attach");
    await vi.advanceTimersByTimeAsync(0);
    const detach = send("detach");
    first.finish("detached");
    await attach;
    await expect(detach).resolves.toBe("restoreFailed");
    expect(host).toHaveBeenCalledTimes(3);
  });

  it("does not let one rejected RPC block a later review", async () => {
    host.mockRejectedValueOnce(new Error("closed")).mockResolvedValueOnce("linked");
    const old = requests(5, 2)("detach");
    const next = requests(5, 3)("attach");
    await expect(old).rejects.toThrow("closed");
    await expect(next).resolves.toBe("linked");
  });
});
