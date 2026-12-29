import { type CSSProperties, type ReactNode, useEffect, useLayoutEffect } from "react";
import { CircleAlert, Info } from "./icons";
import { Splitter, toneOf, useSize } from "./components/common";
import { Dialogs } from "./components/Dialogs";
import { Editor } from "./components/Editor";
import { StatusBar, Strip, TitleBar, ToolStrip } from "./components/Frame";
import { Questions } from "./components/GitDialogs";
import { ProjectTree } from "./components/ProjectTree";
import { Structure } from "./components/Structure";
import { Welcome } from "./components/Welcome";
import { recolour, refont } from "./consoles";
import { applyPalette, effectiveMode } from "./palette";
import { applyLook } from "./editor/look";
import { inDesktopApp } from "./host/api";
import { isMac, nameMenu } from "./host/platform";
import { languageOf, t } from "./i18n";
import { dismissToast, get, report, set, useStore } from "./state";
import { onDemand } from "./components/onDemand";
import { Harmless } from "./waiting/Harmless";
import { useTurns } from "./waiting/turns";

const Bottom = onDemand(() => import("./components/Bottom").then((m) => ({ default: m.Bottom })));
const Services = onDemand(() => import("./components/Services"));
const Commit = onDemand(() => import("./components/Commit").then((m) => ({ default: m.Commit })));
const Maven = onDemand(() => import("./components/Maven").then((m) => ({ default: m.Maven })));
const Databases = onDemand(() => import("./components/Databases"));
const Activity = onDemand(() => import("./components/Activity"));
const AgentCard = onDemand(() => import("./waiting/AgentCard"));

import { WindowControls } from "./components/WindowControls";
import { compactMode, layout, useCompanion, windowsDesktop } from "./companion";
const Companion = onDemand(() => import("./components/Companion"), { onFailure: () => { void layout("normal"); } });

const menuWords = ["about", "hide", "hideOthers", "showAll", "quit", "edit", "cut", "copy", "paste", "selectAll", "window", "minimize", "fullscreen"] as const;

/** Applies the theme and the language to the page, and follows the system if asked to. */
function useTheme(): void {
  const theme = useStore((s) => s.settings.theme);
  const palettes = useStore((s) => s.settings.palettes);
  const language = useStore((s) => s.settings.language);
  useLayoutEffect(() => {
    const system = matchMedia("(prefers-color-scheme: dark)");
    let reset: (() => void) | undefined;
    const apply = () => {
      const mode = effectiveMode(theme, system.matches);
      reset?.();
      reset = applyPalette(document.documentElement, mode, palettes?.[mode].current);
      recolour();
    };
    apply();
    system.addEventListener("change", apply);
    return () => { system.removeEventListener("change", apply); reset?.(); };
  }, [theme, palettes]);
  useEffect(() => {
    document.documentElement.lang = languageOf(language) === "zh" ? "zh-CN" : "en";
    nameMenu(Object.fromEntries(menuWords.map((word) => [word, t(`menu.${word}`)]))).catch(report);
  }, [language]);
}

/** Applies how code looks, whenever it changes. */
function useLook(): void {
  const look = useStore((s) => s.settings.editor);
  useEffect(() => {
    applyLook(look);
    refont(look);
  }, [look]);
}

/** Notes which part of the window one works in. Its button in the strip has a colour then. */
function useFocus(): void {
  useEffect(() => {
    const note = (e: Event) => {
      const part = e.target instanceof Element && e.target.closest("[data-part]")?.getAttribute("data-part");
      if (part && part !== get().focused) set({ focused: part });
    };
    addEventListener("pointerdown", note, true);
    addEventListener("focusin", note, true);
    const unsubscribe = useStore.subscribe((now, before) => {
      const opened = (["left", "bottom", "right"] as const).find((side) => now[side] !== before[side] && now[side]);
      if (opened && now.focused === before.focused) set({ focused: now[opened] ?? "editor" });
    });
    return () => {
      removeEventListener("pointerdown", note, true);
      removeEventListener("focusin", note, true);
      unsubscribe();
    };
  }, []);
}

/** A part of the window. They lie apart on the same ground, like islands. */
function Island({ part, side, className = "", style, children }: { part: string; side?: boolean; className?: string; style?: CSSProperties; children: ReactNode }) {
  const isFocused = useStore((s) => s.focused === part);
  const Element = side ? "aside" : "div";
  return <Element className={`island ${className} ${isFocused ? "focused" : ""}`} data-part={part} style={style}>{children}</Element>;
}

function Workbench() {
  const compact = useCompanion(s => compactMode(s.mode));
  const left = useStore((s) => s.left);
  const bottom = useStore((s) => s.bottom);
  const right = useStore((s) => s.right);
  const root = useStore((s) => s.project?.root);
  const [leftSize, setLeftSize] = useSize(`left.${root}`, 280);
  const [rightSize, setRightSize] = useSize(`right.${root}`, 300);
  const [bottomSize, setBottomSize] = useSize(`bottom.${root}`, 270);
  useFocus();
  return (
    <>
      <TitleBar />
      <div className="main">
        <Strip />
        <div className={right === "activity" ? "islands tracking" : "islands"}>
          <div className="upper">
            {left && (
              <>
                <Island side part={left} style={{ width: leftSize }}>{left === "project" ? <ProjectTree /> : left === "commit" ? <Commit /> : <Structure />}</Island>
                <Splitter size={leftSize} min={160} max={720} reset={280} onChange={setLeftSize} />
              </>
            )}
            <Island part="editor" className="centre"><Editor /></Island>
            {right && (
              <>
                <Splitter reversed size={rightSize} min={right === "activity" ? 224 : 200} max={720} reset={300} onChange={setRightSize} />
                <Island side part={right} style={{ width: rightSize }}>{right === "maven" ? <Maven /> : right === "activity" ? <Activity /> : <Databases />}</Island>
              </>
            )}
          </div>
          {bottom && !compact && (
            <>
              <Splitter vertical reversed size={bottomSize} min={110} max={760} reset={270} onChange={setBottomSize} />
              <Island part={bottom} className="bottom" style={{ height: bottomSize }}>
                {bottom === "services" ? <Services /> : <Bottom />}
              </Island>
            </>
          )}
        </div>
        <ToolStrip />
      </div>
      <StatusBar />
    </>
  );
}

export function App() {
  useTheme();
  useLook();
  const open = useStore((s) => s.project !== null);
  const tone = useStore((s) => (s.project ? toneOf(s.project.name) : "var(--accent)"));
  const toasts = useStore((s) => s.toasts);
  const companion = useCompanion(s => s.mode !== "normal");
  const hasCard = useTurns((s) => s.card !== null);
  return (
    <div className={`app ${windowsDesktop ? "windows" : inDesktopApp && isMac ? "inset" : ""}`} style={{ "--tone": tone } as CSSProperties}>
      {windowsDesktop && <WindowControls welcome={!open} />}
      {open ? <Workbench /> : <Welcome />}
      {companion && <Companion />}
      {hasCard && open && !companion && <Harmless><AgentCard /></Harmless>}
      <Dialogs />
      <Questions />
      <div className="toasts" role="status">
        {toasts.map(({ id, text, bad, offer }) => (
          <div key={id} className={`toast ${bad ? "bad" : ""}`}>
            {bad ? <CircleAlert className="toast-icon" /> : <Info className="toast-icon" />}
            <button type="button" className="toast-text" onClick={() => dismissToast(id)}>{text}</button>
            {offer && <button type="button" className="link" onClick={() => { dismissToast(id); offer.run(); }}>{offer.label}</button>}
          </div>
        ))}
      </div>
    </div>
  );
}
