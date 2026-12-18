import { useEffect } from "react";
import { CircleAlert, Info } from "lucide-react";
import { Bottom } from "./components/Bottom";
import { Commit } from "./components/Commit";
import { Splitter, useSize } from "./components/common";
import { Dialogs } from "./components/Dialogs";
import { Editor } from "./components/Editor";
import { StatusBar, Strip, TitleBar } from "./components/Frame";
import { Questions } from "./components/GitDialogs";
import { Maven } from "./components/Maven";
import { ProjectTree } from "./components/ProjectTree";
import { Structure } from "./components/Structure";
import { Welcome } from "./components/Welcome";
import { recolour, refont } from "./consoles";
import { applyLook } from "./editor/look";
import { inDesktopApp } from "./host/api";
import { isMac } from "./host/platform";
import { languageOf } from "./i18n";
import { dismissToast, useStore } from "./state";

/** Applies the theme to the page, and follows the system if asked to. */
function useTheme(): void {
  const theme = useStore((s) => s.settings.theme);
  const language = useStore((s) => s.settings.language);
  useEffect(() => {
    const system = matchMedia("(prefers-color-scheme: dark)");
    const apply = () => {
      const dark = theme === "dark" || (theme !== "light" && system.matches);
      document.documentElement.dataset.theme = dark ? "dark" : "light";
      recolour();
    };
    apply();
    system.addEventListener("change", apply);
    return () => system.removeEventListener("change", apply);
  }, [theme]);
  useEffect(() => void (document.documentElement.lang = languageOf(language) === "zh" ? "zh-CN" : "en"), [language]);
}

/** Applies how code looks, whenever it changes. */
function useLook(): void {
  const look = useStore((s) => s.settings.editor);
  useEffect(() => {
    applyLook(look);
    refont(look);
  }, [look]);
}

function Workbench() {
  const { left, bottom, maven } = useStore();
  const [leftSize, setLeftSize] = useSize("left", 280);
  const [rightSize, setRightSize] = useSize("right", 300);
  const [bottomSize, setBottomSize] = useSize("bottom", 260);
  return (
    <>
      <TitleBar />
      <div className="main">
        <Strip />
        {left && (
          <>
            <aside style={{ width: leftSize }}>{left === "project" ? <ProjectTree /> : left === "commit" ? <Commit /> : <Structure />}</aside>
            <Splitter size={leftSize} min={160} max={720} onChange={setLeftSize} />
          </>
        )}
        <div className="centre">
          <Editor />
          {bottom && (
            <>
              <Splitter vertical reversed size={bottomSize} min={110} max={760} onChange={setBottomSize} />
              <div className="bottom" style={{ height: bottomSize }}><Bottom /></div>
            </>
          )}
        </div>
        {maven && (
          <>
            <Splitter reversed size={rightSize} min={200} max={720} onChange={setRightSize} />
            <aside style={{ width: rightSize }}><Maven /></aside>
          </>
        )}
      </div>
      <StatusBar />
    </>
  );
}

export function App() {
  useTheme();
  useLook();
  const open = useStore((s) => s.project !== null);
  const toasts = useStore((s) => s.toasts);
  return (
    <div className={`app ${inDesktopApp && isMac ? "inset" : ""}`}>
      {open ? <Workbench /> : <Welcome />}
      <Dialogs />
      <Questions />
      <div className="toasts" role="status">
        {toasts.map(({ id, text, bad, offer }) => (
          <div key={id} className={`toast ${bad ? "bad" : ""}`}>
            {bad ? <CircleAlert className="toast-icon" size={15} /> : <Info className="toast-icon" size={15} />}
            <button type="button" className="toast-text" onClick={() => dismissToast(id)}>{text}</button>
            {offer && <button type="button" className="link" onClick={() => { dismissToast(id); offer.run(); }}>{offer.label}</button>}
          </div>
        ))}
      </div>
    </div>
  );
}
