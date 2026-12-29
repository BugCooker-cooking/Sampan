import { useEffect, useRef, useState } from "react";
import { ArrowRight, BranchPlus, GearTool, type Icon, OpenFolder, PluginsTool, ProjectTool, Search, X } from "../icons";
import { call } from "../host/api";
import { folderOf } from "../host/platform";
import { useT } from "../i18n";
import { report, set, useStore } from "../state";
import { chooseProject, openProject } from "../sync";
import { Empty, IconButton, Logo, Monogram } from "./common";
import { projectName, shortPath } from "./Dialogs";
import { onDemand } from "./onDemand";
import { UpdatePill } from "./UpdatePill";

const Harbor = onDemand(() => import("./Harbor"));

/** A large button for the first steps, with what it does. */
function FirstStep({ icon: Icon, title, hint, onClick }: { icon: Icon; title: string; hint: string; onClick: () => void }) {
  return (
    <button type="button" className="first-step" onClick={onClick}>
      <span className="empty-icon"><Icon size={22} /></span>
      <strong>{title}</strong>
      <small>{hint}</small>
      <ArrowRight className="step-arrow" size={18} />
    </button>
  );
}

function Recent({ paths }: { paths: string[] }) {
  const t = useT();
  const list = useRef<HTMLUListElement>(null);
  const [query, setQuery] = useState("");
  const [chosen, setChosen] = useState(0);
  const wanted = query.trim().toLowerCase();
  const shown = paths.filter((path) => path.toLowerCase().includes(wanted));
  const at = Math.min(chosen, shown.length - 1);
  const start = (path: string) => void openProject(path).catch(report);
  const keyDown = (e: React.KeyboardEvent) => {
    const step = { ArrowDown: 1, ArrowUp: -1 }[e.key];
    if (e.nativeEvent.isComposing) return;
    if (step && shown.length > 0) {
      const next = (at + step + shown.length) % shown.length;
      setChosen(next);
      list.current?.children[next]?.scrollIntoView({ block: "nearest" });
    } else if (e.key === "Enter" && shown[at]) start(shown[at]);
    else if (e.key === "Escape" && query) {
      setQuery("");
      setChosen(0);
    } else return;
    e.preventDefault();
  };
  return (
    <>
      <header className="welcome-bar" data-tauri-drag-region>
        <h2>{t("app.recent")}<span>{shown.length}</span></h2>
        <button type="button" className="button primary" onClick={() => void chooseProject(t("app.choose")).catch(report)}><OpenFolder /> {t("app.open")}</button>
        <button type="button" className="button" onClick={() => set({ dialog: { kind: "clone" } })}><BranchPlus /> {t("git.cloneDots")}</button>
        <label className="field">
          <Search size={17} />
          <input
            autoFocus aria-label={t("welcome.search")} value={query} placeholder={t("welcome.search")} spellCheck={false} onKeyDown={keyDown}
            onChange={(e) => {
              setQuery(e.target.value);
              setChosen(0);
            }}
          />
          {shown.length > 0 && <span className="welcome-keys"><kbd>↑</kbd><kbd>↓</kbd>{t("search.move")}<kbd>↵</kbd>{t("welcome.enter")}</span>}
        </label>
      </header>
      <ul ref={list} className="welcome-recent">
        {shown.map((path, i) => (
          <li key={path} className={i === at ? "chosen" : ""} onMouseMove={() => { if (i !== at) setChosen(i); }}>
            <button type="button" className="recent" aria-current={i === at || undefined} title={path} onClick={() => start(path)}>
              <Monogram name={projectName(path)} />
              <span className="recent-text"><strong>{projectName(path)}</strong><small>{shortPath(folderOf(path))}</small></span>
              <ArrowRight className="step-arrow" size={17} />
            </button>
            <IconButton icon={X} label={t("app.remove")} onClick={() => void call("settings.forgetRecent", { path }).then((settings) => set({ settings }), report)} />
          </li>
        ))}
        {shown.length === 0 && <li className="nothing"><Empty icon={Search}>{t("welcome.none", { text: query })}</Empty></li>}
      </ul>
    </>
  );
}

export function Welcome() {
  const t = useT();
  const main = useRef<HTMLElement>(null);
  const recent = useStore((s) => s.settings.recent);
  const version = useStore((s) => s.info?.version);
  useEffect(() => {
    if (!version) call("app.info", {}).then((info) => set({ info }), () => {});
  }, [version]);
  return (
    <main className="welcome">
      <aside className="welcome-side" data-tauri-drag-region>
        <div className="welcome-brand">
          <Logo size={40} />
          <div><h1>Sampan</h1>{version && <small>{version}</small>}</div>
        </div>
        <nav>
          <button type="button" className="active" aria-current="page" onClick={() => main.current?.querySelector<HTMLElement>(".welcome-bar input, .first-step")?.focus()}><ProjectTool /> {t("welcome.projects")}</button>
          <button type="button" onClick={() => set({ dialog: { kind: "settings" } })}><GearTool /> {t("welcome.customize")}</button>
          <button type="button" onClick={() => set({ dialog: { kind: "settings", section: "plugins" } })}><PluginsTool /> {t("plugins.title")}</button>
        </nav>
        <UpdatePill />
        {recent.length > 0 && <div className="welcome-coast" aria-hidden="true"><Harbor /></div>}
      </aside>
      <section className="welcome-main" ref={main}>
        {recent.length > 0 ? <Recent paths={recent} /> : (
          <div className="welcome-first" data-tauri-drag-region>
            <div className="welcome-intro">
              <div className="harbor" aria-hidden="true"><Harbor /></div>
              <h2>{t("welcome.title")}</h2>
              <p>{t("app.tagline")}</p>
            </div>
            <div className="welcome-actions">
              <FirstStep icon={OpenFolder} title={t("app.open")} hint={t("welcome.openHint")} onClick={() => void chooseProject(t("app.choose")).catch(report)} />
              <FirstStep icon={BranchPlus} title={t("git.cloneDots")} hint={t("welcome.cloneHint")} onClick={() => set({ dialog: { kind: "clone" } })} />
            </div>
          </div>
        )}
      </section>
    </main>
  );
}
