import { useEffect, useState } from "react";
import { useT } from "../i18n";
import { report } from "../state";

const currentWindow = async () => (await import("@tauri-apps/api/window")).getCurrentWindow();

/** The top-level window is shared by the IDE and the native desktop companion. */
export function WindowControls({ welcome }: { welcome: boolean }) {
  const t = useT();
  const [maximized, setMaximized] = useState(false);
  useEffect(() => {
    const frame = currentWindow();
    let version = 0;
    const sync = () => {
      const request = ++version;
      void frame.then(w => w.isMaximized()).then(value => { if (request === version) setMaximized(value); }).catch(report);
    };
    sync();
    window.addEventListener("resize", sync);
    return () => { ++version; window.removeEventListener("resize", sync); };
  }, []);
  const control = (action: "minimize" | "toggleMaximize" | "close", label: string, d: string) => (
    <button type="button" className={action} title={label} aria-label={label}
      onClick={() => void currentWindow().then(w => w[action]()).catch(report)}>
      <svg aria-hidden="true" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.15"><path d={d} /></svg>
    </button>
  );
  return <>
    {welcome && <div className="welcome-drag" data-tauri-drag-region />}
    <div className="window-controls">
      {control("minimize", t("frame.minimize"), "M3 8.5h10")}
      {control("toggleMaximize", t(maximized ? "frame.restore" : "frame.maximize"), maximized
        ? "M5.5 5.5V2.5h8v8h-3M2.5 5.5h8v8h-8z" : "M3.5 3.5h9v9h-9z")}
      {/* close(), not destroy(): honour dirty files and release the borrowed HWND. */}
      {control("close", t("frame.close"), "M3.5 3.5l9 9m0-9-9 9")}
    </div>
  </>;
}
