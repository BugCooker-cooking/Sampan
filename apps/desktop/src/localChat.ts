// Never overlap an attach with the previous window's restoration, even when
// React has already unmounted the old workspace and mounted a new one.
import type { ChatPhase } from "./bindings/ChatPhase";
import { call } from "./host/api";

type Action = "attach" | "authorize" | "check" | "detach";
type Request = (action: Action) => Promise<ChatPhase>;
let pending = Promise.resolve();

export function requests(project: number, session: number): Request {
  let closed = false;
  let working = false;
  const send = (action: Action) => call("activity.localChat", { project, session, action });
  return action => {
    // An outstanding native attach must be cancellable before it completes.
    // A final serialized detach also covers a cancellation delivered before
    // the original RPC started running on its worker.
    closed ||= action === "detach";
    const cancel = closed && working ? send("detach").catch(() => undefined) : undefined;
    const reply = pending.then(async (): Promise<ChatPhase> => {
      if (closed && action !== "detach") return "detached";
      const early = cancel && await cancel;
      working = true;
      try {
        const result = await send(action);
        return early === "restoreFailed" ? early : result;
      } catch (error) {
        if (early === "restoreFailed") return early;
        throw error;
      } finally {
        working = false;
      }
    });
    pending = reply.then(() => {}, () => {});
    return reply;
  };
}

type Options = {
  send: Request;
  listen: (focus: (active: boolean) => void) => Promise<() => void>;
  show: (phase: ChatPhase) => void;
  expand: () => void;
  failedRestore: () => void;
};

/** Listen before the client is activated. macOS can deliver a complete
 * blur/focus round trip while an AX call is still returning to the host. */
export function pair({ send, listen, show, expand, failedRestore }: Options) {
  let live = true;
  let busy = false;
  let linked = false;
  let away = false;
  let returned = false;
  let finished = false;
  let unlisten: (() => void) | undefined;
  let health: ReturnType<typeof setTimeout> | undefined;
  let handoff: ReturnType<typeof setTimeout> | undefined;

  function back(final = false) {
    finished ||= final;
    if (!live || handoff !== undefined) return;
    // Let a click in the review column reach its file before hiding it.
    handoff = setTimeout(() => { if (live) expand(); }, 120);
  }

  function focus(active: boolean) {
    if (!live || finished) return;
    if (!active) {
      away = true;
      clearTimeout(handoff);
      handoff = undefined;
    }
    returned = active && away;
    if (returned && linked) back();
  }

  async function run(action: Exclude<Action, "detach">) {
    if (!live || busy) return;
    busy = true;
    if (action !== "check") {
      away = returned = false;
      show("starting");
    }
    try {
      if (!unlisten) {
        const off = await listen(focus);
        if (!live) { off(); return; }
        unlisten = off;
      }
      let phase = await send(action);
      if (live && action === "authorize" && phase === "ready") {
        phase = await send("attach");
      }
      if (phase === "restoreFailed") failedRestore();
      if (!live) return;
      show(phase);
      if (phase === "linked" || phase === "starting") {
        linked = phase === "linked";
        if (returned) back();
        // Only a pairing needs a health check. No background discovery.
        health = setTimeout(() => void run("check"), 1000);
      } else if (linked || phase === "detached" || phase === "moved") {
        back(true);
      }
    } catch {
      if (live) {
        show("unavailable");
        if (linked) back(true);
      }
    } finally {
      busy = false;
    }
  }

  return {
    start: () => run("attach"),
    authorize: () => run("authorize"),
    close() {
      if (!live) return;
      live = false;
      clearTimeout(handoff);
      clearTimeout(health);
      unlisten?.();
      // Project close and Stop also release the exact lease in the host.
      void send("detach").then(result => {
        if (result === "restoreFailed") failedRestore();
      }).catch(() => {});
    },
  };
}
