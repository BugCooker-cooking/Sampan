// Lets the page believe that it runs in the desktop app. Its calls still go to
// the test server. What only the native shell can do is played here, and
// `window.shell` tells what was asked of it.

export async function pretendDesktop(page, options = {}) {
  await page.addInitScript(({ release, version }) => {
    const callbacks = new Map();
    const memory = window.sessionStorage;
    const token = new URL(location.href).searchParams.get("token");
    let ids = 0;
    const shell = { asked: [], installed: memory.getItem("shell.version") ?? version, release, isOnline: true, download: null };
    // As on Windows: a new size, position or even minimum size ends "maximized".
    const area = { x: 0, y: 40, width: 1920, height: 1040 };
    const desk = shell.window = { frame: { x: 200, y: 120, width: 1360, height: 860 }, maximized: false, onTop: false };
    const now = () => desk.maximized ? area : desk.frame;
    const change = (part) => { desk.maximized = false; Object.assign(desk.frame, part); };
    const value = (args) => Object.values(JSON.parse(JSON.stringify(args.value)))[0];
    const send = (channel) => { let index = 0; return (message) => callbacks.get(channel.id)?.({ index: index++, message }); };
    const handlers = {
      async call({ method, params }) {
        if (method === "window.projects") return [];
        const response = await fetch("/api/call", { method: "POST", headers: { "content-type": "application/json", "x-sampan-token": token }, body: JSON.stringify({ method, params }) });
        const answer = await response.json();
        if (!response.ok) throw answer;
        return method === "app.info" ? { ...answer, version: shell.installed } : answer;
      },
      subscribe({ channel }) {
        const source = new EventSource(`/api/events?token=${encodeURIComponent(token)}`), deliver = send(channel);
        source.onmessage = (message) => deliver(JSON.parse(message.data));
        return new Promise((done) => { source.onopen = () => done(null); });
      },
      startup_folder: () => new URL(location.href).searchParams.get("open"),
      can_update: () => true,
      "plugin:event|listen": () => ++ids,
      "plugin:window|get_all_windows": () => ["main"],
      "plugin:window|current_monitor": () => ({ name: null, scaleFactor: 1, position: { x: 0, y: 0 }, size: { width: 1920, height: 1080 },
        workArea: { position: { x: area.x, y: area.y }, size: { width: area.width, height: area.height } } }),
      "plugin:window|is_fullscreen": () => false,
      "plugin:window|is_maximized": () => desk.maximized,
      "plugin:window|is_always_on_top": () => desk.onTop,
      "plugin:window|outer_position": () => ({ x: now().x, y: now().y }),
      "plugin:window|outer_size": () => ({ width: now().width, height: now().height }),
      "plugin:window|inner_size": () => ({ width: now().width, height: now().height }),
      "plugin:window|set_always_on_top": (args) => { desk.onTop = args.value; },
      "plugin:window|set_size": (args) => change(value(args)),
      "plugin:window|set_position": (args) => change(value(args)),
      "plugin:window|set_min_size": () => change({ width: now().width, height: now().height }),
      "plugin:window|maximize": () => { desk.maximized = true; },
      "plugin:window|unmaximize": () => { desk.maximized = false; },
      "plugin:updater|check": () => {
        if (!shell.isOnline) throw "error sending request for url";
        return shell.release && shell.release.version !== shell.installed ? { rid: 1, currentVersion: shell.installed, rawJson: {}, ...shell.release } : null;
      },
      "plugin:updater|download": ({ onEvent }) => new Promise((done, fail) => {
        const tell = send(onEvent), size = 11 * 1024 * 1024;
        tell({ event: "Started", data: { contentLength: size } });
        shell.download = {
          arrive: (part) => tell({ event: "Progress", data: { chunkLength: Math.round(size * part) } }),
          finish: () => { tell({ event: "Finished" }); done(2); },
          fail,
        };
      }),
      "plugin:updater|install": () => { memory.setItem("shell.version", shell.release.version); },
      // The app starts anew, without the folder it was started with.
      restart: () => {
        const next = new URL(location.href);
        next.searchParams.delete("open");
        setTimeout(() => location.replace(next), 50);
      },
    };
    window.shell = shell;
    window.isTauri = true;
    window.__TAURI_INTERNALS__ = {
      metadata: { currentWindow: { label: "main" }, currentWebview: { windowLabel: "main", label: "main" } },
      transformCallback: (callback) => { callbacks.set(++ids, callback); return ids; },
      unregisterCallback: (id) => callbacks.delete(id),
      invoke: async (command, args) => { if (command !== "call") shell.asked.push(command); return handlers[command]?.(args) ?? null; },
    };
    window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
  }, { version: "0.0.1", release: null, ...options });
}
