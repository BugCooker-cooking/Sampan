// The window for run and debug configurations, as in IDEA: the list by kind on
// the left, what the chosen one starts with on the right. Nothing is kept
// until it is saved.

import { ArchiveFile, Copy, OpenFolder, Pin, Plus, Trash } from "../icons";
import { useEffect, useRef, useState } from "react";
import type { Jdk } from "../bindings/Jdk";
import type { ModuleView } from "../bindings/ModuleView";
import type { RunConfiguration } from "../bindings/RunConfiguration";
import type { RunKind } from "../bindings/RunKind";
import type { RunTarget } from "../bindings/RunTarget";
import { closeDialog } from "../editor/documents";
import { call, inDesktopApp } from "../host/api";
import { folderOf, pickFile, pickFolder, relativePath } from "../host/platform";
import { useT } from "../i18n";
import { runConfiguration } from "../running";
import { type MenuItem, projectId, report, set, useStore } from "../state";
import { Empty, IconButton, Menu } from "./common";
import { Modal, Segments } from "./Modal";

import { ConfigIcon, kinds } from "./ConfigIcon";

const order: RunKind[] = ["application", "springBoot", "tomcat", "junit", "maven", "gradle", "remote"];

let made = 0;
/** Ids the host keeps as they are. */
const newId = () => `n${Date.now().toString(36)}${(made++).toString(36)}`;

function blank(kind: RunKind): RunConfiguration {
  return {
    id: newId(), name: "", kind, temporary: false, mainClass: "", testPath: "", testClass: "", testMethod: "",
    command: kind === "maven" ? "clean install" : kind === "gradle" ? "build" : "",
    module: "", args: "", vmArgs: "", profiles: "", env: {}, workingDir: "", jdk: null, buildFirst: true, host: "localhost", port: kind === "tomcat" ? 8080 : 5005,
    tomcatHome: "", contextPath: "/", artifact: "",
  };
}

const simple = (binary: string) => binary.split(/[.$]/).pop() ?? binary;

/** The name a configuration gets if it is given none, as the host would. */
function nameOf(c: RunConfiguration, unnamed: string): string {
  if (c.name.trim()) return c.name.trim();
  switch (c.kind) {
    case "application":
    case "springBoot":
      return c.mainClass.trim() ? simple(c.mainClass.trim()) : unnamed;
    case "junit":
      if (c.testClass.trim()) return c.testMethod.trim() ? `${simple(c.testClass.trim())}.${c.testMethod.trim()}` : simple(c.testClass.trim());
      return c.testPath.trim() ? (c.testPath.trim().split(/[\\/]/).filter(Boolean).pop() ?? unnamed) : unnamed;
    case "maven":
      return c.command.trim() ? `mvn ${c.command.trim()}` : unnamed;
    case "gradle":
      return c.command.trim() ? `gradle ${c.command.trim()}` : unnamed;
    case "tomcat":
      return `Tomcat :${c.port || 8080}`;
    case "remote":
      return `${c.host.trim() || "localhost"}:${c.port}`;
  }
}

type Scope = "folder" | "class" | "method";
const scopeOf = (c: RunConfiguration): Scope => (c.testMethod.trim() ? "method" : c.testClass.trim() ? "class" : "folder");

/** What the dialog edits: the environment as text, so that a line can be half written. */
interface Draft {
  config: RunConfiguration;
  env: string;
  scope: Scope;
}

const draftOf = (config: RunConfiguration): Draft => ({
  config,
  env: Object.entries(config.env).map(([k, v]) => `${k}=${v}`).join("\n"),
  scope: scopeOf(config),
});

function finished({ config, env, scope }: Draft, unnamed: string): RunConfiguration {
  const lines = env.split("\n").filter((l) => l.includes("=") && l.slice(0, l.indexOf("=")).trim());
  const c = {
    ...config,
    env: Object.fromEntries(lines.map((l) => [l.slice(0, l.indexOf("=")).trim(), l.slice(l.indexOf("=") + 1)])),
    testClass: config.kind === "junit" && scope === "folder" ? "" : config.testClass.trim(),
    testMethod: config.kind === "junit" && scope !== "method" ? "" : config.testMethod.trim(),
    testPath: config.kind === "junit" && scope !== "folder" ? "" : config.testPath.trim(),
    mainClass: config.mainClass.trim(),
    command: config.command.trim(),
    tomcatHome: config.tomcatHome.trim(), artifact: config.artifact.trim(), contextPath: config.contextPath.trim(),
  };
  return { ...c, name: nameOf(c, unnamed) };
}

/** Says what keeps a configuration from starting. */
function problemOf({ config: c, scope }: Draft, t: ReturnType<typeof useT>, targets: RunTarget[]): string | null {
  switch (c.kind) {
    case "application":
    case "springBoot": {
      const main = c.mainClass.trim();
      if (!main) return t("configs.needMainClass");
      const found = targets.filter((x) => x.mainClass === main);
      if (c.mainFile && found.length && !found.some((x) => x.path === c.mainFile)) return t("configs.needMainFile");
      return found.length > 1 && !c.mainFile ? t("configs.needMainFile") : null;
    }
    case "junit":
      if (scope !== "folder" && !c.testClass.trim()) return t("configs.needTestClass");
      return scope === "method" && !c.testMethod.trim() ? t("configs.needMethod") : null;
    case "maven":
      return c.command.trim() ? null : t("configs.needGoals");
    case "gradle":
      return c.command.trim() ? null : t("configs.needTasks");
    case "tomcat":
      if (!c.tomcatHome.trim()) return t("configs.needTomcat");
      if (!c.artifact.trim()) return t("configs.needArtifact");
      if (!/^\/(?:[a-zA-Z0-9_.-]+(?:\/[a-zA-Z0-9_.-]+)*)?$/.test(c.contextPath.trim()) ||
          c.contextPath.trim().split("/").some((p) => p.endsWith(".")) || c.contextPath.trim().toLowerCase() === "/root") return t("configs.badContext");
      return Number.isInteger(c.port) && c.port > 0 && c.port < 65536 ? null : t("configs.badPort");
    case "remote":
      if (!c.host.trim()) return t("configs.needHost");
      return Number.isInteger(c.port) && c.port > 0 && c.port < 65536 ? null : t("configs.badPort");
  }
}

export function ConfigurationsDialog({ focus, add }: { focus?: string | null; add?: RunKind }) {
  const t = useT();
  const project = useStore((s) => s.project);
  const [targets, setTargets] = useState<RunTarget[]>([]);
  const [drafts, setDrafts] = useState<Draft[] | null>(null);
  const [chosen, choose] = useState<string | null>(null);
  const [jdks, setJdks] = useState<Jdk[]>([]);
  const [modules, setModules] = useState<ModuleView[]>([]);
  const [adding, setAdding] = useState<{ x: number; y: number } | null>(null);
  const firstField = useRef<HTMLDivElement>(null);
  const unnamed = t("configs.unnamed");

  // Only the main-class field needs candidates from other files.
  const needsTargets = drafts?.some((d) => d.config.kind === "application" || d.config.kind === "springBoot");
  useEffect(() => {
    if (!needsTargets || !project || project.loading) return;
    let live = true;
    void call("run.targets", { project: project.id }).then((all) => { if (live) setTargets(all); }, report);
    return () => { live = false; };
  }, [needsTargets, project]);

  useEffect(() => {
    void call("run.configurations", { project: projectId() }).then(({ list, selected }) => {
      const all = list.map(draftOf);
      let shown = focus ?? selected ?? all[0]?.config.id ?? null;
      if (add) {
        const fresh = blank(add);
        all.push(draftOf(fresh));
        shown = fresh.id;
      }
      setDrafts(all);
      choose(shown);
    }, report);
    void call("jdk.list", {}).then(setJdks, report);
    void call("maven.modules", { project: projectId() }).then(setModules, () => {});
  }, [focus, add]);

  const current = drafts?.find((d) => d.config.id === chosen) ?? null;
  const problem = current ? problemOf(current, t, targets) : null;
  const change = (patch: Partial<RunConfiguration>, rest: Partial<Omit<Draft, "config">> = {}) =>
    setDrafts((all) => all?.map((d) => {
      if (d.config.id !== chosen) return d;
      const config = { ...d.config, ...patch, temporary: false };
      if (config.mainClass.trim() !== d.config.mainClass.trim()) delete config.mainFile;
      return { ...d, ...rest, config };
    }) ?? null);
  const addKind = (kind: RunKind) => {
    const fresh = blank(kind);
    setDrafts((all) => [...(all ?? []), draftOf(fresh)]);
    choose(fresh.id);
    setTimeout(() => firstField.current?.querySelector<HTMLInputElement>("input.text")?.focus());
  };
  const remove = () => {
    if (!drafts || !current) return;
    const at = drafts.indexOf(current);
    const rest = drafts.filter((d) => d !== current);
    setDrafts(rest);
    choose(rest[Math.min(at, rest.length - 1)]?.config.id ?? null);
  };
  const copy = () => {
    if (!drafts || !current) return;
    const names = new Set(drafts.map((d) => nameOf(d.config, unnamed)));
    const base = nameOf(current.config, unnamed);
    let n = 2;
    while (names.has(`${base} (${n})`)) n++;
    const twin = { ...current, config: { ...current.config, id: newId(), name: `${base} (${n})`, temporary: false } };
    setDrafts([...drafts, twin]);
    choose(twin.config.id);
  };
  const save = async (then?: "run" | "debug") => {
    if (!drafts) return;
    const list = drafts.map((d) => finished(d, unnamed));
    const configurations = await call("run.configure", { project: projectId(), list, selected: chosen });
    set({ configurations });
    closeDialog();
    if (then && chosen) await runConfiguration(chosen, then === "debug");
  };

  const kindItems: MenuItem[] = order
    .filter((kind) => kind !== "gradle" || (project?.gradleModules ?? 0) > 0)
    .filter((kind) => kind !== "maven" || (project?.gradleModules ?? 0) < (project?.modules ?? 0))
    .map((kind) => ({ label: t(kinds[kind].title), icon: <ConfigIcon kind={kind} />, run: () => addKind(kind) }));

  const list = drafts ?? [];
  const groups = order.map((kind) => [kind, list.filter((d) => d.config.kind === kind)] as const).filter(([, of]) => of.length > 0);
  // A program to attach to can only be debugged.
  const remote = current?.config.kind === "remote";
  const canRun = current !== null && problem === null && !remote;
  const footer = (
    <>
      <button type="button" className="button" onClick={closeDialog}>{t("prompt.cancel")}</button>
      <button type="button" className="button" disabled={!drafts} onClick={() => void save().catch(report)}>{t("run.save")}</button>
      <button type="button" className={`button ${remote ? "primary" : ""}`} disabled={!current || problem !== null} onClick={() => void save("debug").catch(report)}>{t("run.saveAndDebug")}</button>
      {!remote && <button type="button" className="button primary" disabled={!canRun} onClick={() => void save("run").catch(report)}>{t("run.saveAndRun")}</button>}
    </>
  );

  return (
    <Modal title={t("configs.title")} wide="extra" footer={footer}>
      <div className="configs">
        <aside>
          <div className="configs-tools">
            <IconButton icon={Plus} label={t("configs.add")} onClick={(e) => {
              const box = e.currentTarget.getBoundingClientRect();
              setAdding({ x: box.left, y: box.bottom + 4 });
            }} />
            <IconButton icon={Copy} label={t("configs.copy")} disabled={!current} onClick={copy} />
            <IconButton icon={Trash} label={t("configs.remove")} disabled={!current} onClick={remove} />
          </div>
          <div className="configs-list" role="listbox" aria-label={t("configs.title")}>
            {groups.map(([kind, of]) => (
              <div key={kind} className="configs-group">
                <h4><ConfigIcon kind={kind} size={13} /> {t(kinds[kind].title)}</h4>
                {of.map((d) => (
                  <button
                    key={d.config.id} type="button" role="option" aria-selected={d.config.id === chosen}
                    className={`${d.config.id === chosen ? "active" : ""} ${d.config.temporary ? "temporary" : ""}`}
                    onClick={() => choose(d.config.id)}
                  >
                    <ConfigIcon kind={kind} />
                    <span>{nameOf(d.config, unnamed)}</span>
                    {problemOf(d, t, targets) && <i className="configs-wrong" title={problemOf(d, t, targets) ?? ""} />}
                  </button>
                ))}
              </div>
            ))}
          </div>
        </aside>
        <section className="configs-form" ref={firstField}>
          {drafts && !current && (
            <Empty icon={Plus}>
              {t("configs.none")}
              <span className="configs-starters">
                {kindItems.map((item) => <button key={item.label} type="button" className="button" onClick={item.run}>{item.icon} {item.label}</button>)}
              </span>
            </Empty>
          )}
          {current && <Form key={current.config.id} draft={current} problem={problem} targets={targets} jdks={jdks} modules={modules} change={change} unnamed={unnamed} />}
        </section>
      </div>
      {adding && <Menu x={adding.x} y={adding.y} items={kindItems} onClose={() => setAdding(null)} />}
    </Modal>
  );
}

function Form({ draft, problem, targets, jdks, modules, change, unnamed }: {
  draft: Draft;
  problem: string | null;
  targets: RunTarget[];
  jdks: Jdk[];
  modules: ModuleView[];
  change: (patch: Partial<RunConfiguration>, rest?: Partial<Omit<Draft, "config">>) => void;
  unnamed: string;
}) {
  const t = useT();
  const root = useStore((s) => s.project?.root ?? "");
  const projectJdk = useStore((s) => s.project?.jdk?.version);
  const { config: c, scope } = draft;
  const row = (label: string, control: React.ReactNode, hint?: string) => (
    <label className="form-row">
      <span>{label}</span>
      {hint ? <div>{control}<p className="hint">{hint}</p></div> : control}
    </label>
  );
  const text = (key: "args" | "vmArgs" | "profiles" | "command" | "testClass" | "testMethod" | "testPath" | "mainClass" | "host" | "tomcatHome" | "artifact" | "contextPath", placeholder = "", list?: string) => (
    <input className="text mono" value={c[key]} placeholder={placeholder} spellCheck={false} list={list} onChange={(e) => change({ [key]: e.target.value })} />
  );
  const folder = async (key: "workingDir" | "testPath") => {
    const picked = await pickFolder(t(key === "workingDir" ? "configs.workingDir" : "configs.testPath"));
    // Inside the project it is kept relative, so that it moves with it.
    if (picked) change({ [key]: relativePath(root, picked) });
  };
  const withFolder = (key: "workingDir" | "testPath", placeholder: string) => (
    <div className="configs-path">
      <input className="text mono" value={c[key]} placeholder={placeholder} spellCheck={false} onChange={(e) => change({ [key]: e.target.value })} />
      {inDesktopApp && <IconButton icon={OpenFolder} label={t("configs.choose")} onClick={() => void folder(key).catch(report)} />}
    </div>
  );
  const isClass = c.kind === "application" || c.kind === "springBoot";
  const sources = targets.filter((x) => x.mainClass === c.mainClass.trim());
  const knownClass = !c.mainClass.trim() || targets.length === 0 || sources.length > 0;
  const ofKind = modules.filter((m) => (c.kind === "gradle" ? m.gradle !== null : m.gradle === null));
  const folderOfModule = (m: ModuleView) => relativePath(root, folderOf(m.pom));
  const option = c.kind === "remote" ? `-agentlib:jdwp=transport=dt_socket,server=y,suspend=n,address=${["localhost", "127.0.0.1"].includes(c.host.trim()) ? "" : "*:"}${c.port || 5005}` : "";

  return (
    <div className="configs-fields">
      <div className="configs-head">
        <ConfigIcon kind={c.kind} size={16} />
        <input className="text" aria-label={t("configs.name")} value={c.name} placeholder={nameOf({ ...c, name: "" }, unnamed)} onChange={(e) => change({ name: e.target.value })} />
      </div>
      {c.temporary && (
        <p className="configs-temporary">
          <span>{t("configs.temporary")}</span>
          <button type="button" className="button" onClick={() => change({})}><Pin size={14} /> {t("configs.keep")}</button>
        </p>
      )}

      {isClass && (
        <>
          {row(t("configs.mainClass"), text("mainClass", "shop.ShopApplication", "configs-main-classes"), knownClass ? undefined : t("configs.mainClassMissing"))}
          <datalist id="configs-main-classes">{targets.map((x) => <option key={x.path + ":" + x.mainClass} value={x.mainClass}>{x.module}</option>)}</datalist>
          {(sources.length > 1 || c.mainFile) && row(t("configs.mainFile"), (
            <select className="text" value={c.mainFile ?? ""} onChange={(e) => change({ mainFile: e.target.value || undefined })}>
              <option value="">{t("configs.chooseMainFile")}</option>
              {sources.map((x) => <option key={x.path} value={x.path}>{relativePath(root, x.path)}</option>)}
            </select>
          ))}
          {row(t("run.args"), text("args"))}
        </>
      )}

      {c.kind === "junit" && (
        <>
          <div className="form-row"><span>{t("configs.scope")}</span>
            <Segments label={t("configs.scope")} value={scope} choices={[["folder", t("configs.scopeFolder")], ["class", t("configs.scopeClass")], ["method", t("configs.scopeMethod")]]} onChange={(s) => change({}, { scope: s })} />
          </div>
          {scope === "folder" && row(t("configs.testPath"), withFolder("testPath", t("configs.wholeProject")))}
          {scope !== "folder" && row(t("configs.testClass"), text("testClass", "shop.OrderTest"))}
          {scope === "method" && row(t("configs.testMethod"), text("testMethod", "pays"))}
        </>
      )}

      {(c.kind === "maven" || c.kind === "gradle") && (
        <>
          {row(t(c.kind === "maven" ? "configs.goals" : "configs.tasks"), text("command", c.kind === "maven" ? "clean install" : "build"))}
          <label className="form-row"><span>{t(c.kind === "maven" ? "configs.module" : "configs.gradleProject")}</span>
            <select className="text" value={c.module} onChange={(e) => change({ module: e.target.value })}>
              <option value="">{t("configs.wholeProject")}</option>
              {ofKind.map((m) => {
                const dir = folderOfModule(m);
                return dir ? <option key={m.id} value={dir}>{c.kind === "gradle" ? m.gradle : m.name} ({dir})</option> : null;
              })}
              {c.module && !ofKind.some((m) => folderOfModule(m) === c.module) && <option value={c.module}>{c.module}</option>}
            </select>
          </label>
        </>
      )}

      {c.kind === "tomcat" && (
        <>
          {row(t("configs.tomcatHome"), <div className="configs-path">
            {text("tomcatHome", "/opt/apache-tomcat")}
            {inDesktopApp && <IconButton icon={OpenFolder} label={t("configs.tomcatHome")} onClick={() => void pickFolder(t("configs.tomcatHome")).then((dir) => dir && change({ tomcatHome: dir }), report)} />}
          </div>)}
          {row(t("configs.artifact"), <div className="configs-path">
            {text("artifact", "target/shop.war")}
            {inDesktopApp && <>
              <IconButton icon={ArchiveFile} label={t("configs.war")} onClick={() => void pickFile(t("configs.war"), ["war"]).then((path) => path && change({ artifact: relativePath(root, path) }), report)} />
              <IconButton icon={OpenFolder} label={t("configs.exploded")} onClick={() => void pickFolder(t("configs.exploded")).then((dir) => dir && change({ artifact: relativePath(root, dir) }), report)} />
            </>}
          </div>, t("configs.artifactHint"))}
          {row(t("configs.context"), text("contextPath", "/"))}
          {row(t("configs.http"), <input className="text mono configs-port" type="number" min={1} max={65535} value={c.port || ""} onChange={(e) => change({ port: Number(e.target.value) })} />, t("configs.tomcatHint"))}
          {!problem && <div className="form-row"><span>URL</span><div className="copyable"><code>http://127.0.0.1:{c.port}{c.contextPath}</code></div></div>}
        </>
      )}

      {c.kind === "remote" && (
        <>
          {row(t("configs.host"), text("host", "localhost"))}
          <label className="form-row"><span>{t("configs.port")}</span>
            <input className="text mono configs-port" type="number" min={1} max={65535} value={c.port || ""} onChange={(e) => change({ port: Number(e.target.value) })} />
          </label>
          <div className="form-row top"><span>{t("attach.option")}</span>
            <div>
              <div className="copyable"><code>{option}</code><IconButton icon={Copy} label={t("text.copy")} onClick={() => void navigator.clipboard.writeText(option)} /></div>
              <p className="hint">{t(option.includes("*:") ? "attach.remoteHint" : "attach.hint", { port: c.port || 5005 })}</p>
            </div>
          </div>
        </>
      )}

      {c.kind !== "remote" && row(t("run.vmArgs"), text("vmArgs", c.kind === "maven" || c.kind === "gradle" ? "-Xmx2g" : "-Xmx512m -Dfile.encoding=UTF-8"), c.kind === "maven" ? t("configs.mavenVm") : c.kind === "gradle" ? t("configs.gradleVm") : undefined)}
      {(c.kind === "springBoot" || c.kind === "junit") && row(t("run.profiles"), text("profiles", "dev"), c.kind === "junit" ? t("configs.profilesTests") : undefined)}
      {c.kind !== "remote" && (
        <label className="form-row top"><span>{t("run.env")}</span>
          <textarea className="text mono" rows={3} value={draft.env} placeholder={t("configs.envFormat")} spellCheck={false} onChange={(e) => change({}, { env: e.target.value })} />
        </label>
      )}
      {(isClass || c.kind === "junit" || c.kind === "tomcat") && row(t("configs.workingDir"), withFolder("workingDir", t(c.kind === "junit" ? "configs.moduleFolder" : "configs.projectFolder")))}
      {c.kind !== "remote" && (
        <label className="form-row"><span>JDK</span>
          <select className="text" value={c.jdk ?? ""} onChange={(e) => change({ jdk: e.target.value || null })}>
            <option value="">{projectJdk ? t("configs.projectJdkFor", { version: projectJdk }) : t("configs.projectJdk")}</option>
            {jdks.map((j) => <option key={j.home} value={j.home}>{j.version}{j.vendor ? ` · ${j.vendor}` : ""}</option>)}
            {c.jdk && !jdks.some((j) => j.home === c.jdk) && <option value={c.jdk}>{c.jdk}</option>}
          </select>
        </label>
      )}
      {isClass && (
        <label className="settings-check configs-check">
          <input type="checkbox" checked={c.buildFirst} onChange={(e) => change({ buildFirst: e.target.checked })} />
          <span>{t("configs.buildFirst")}<small>{t("configs.buildFirstHint")}</small></span>
        </label>
      )}
      {problem && <p className="bad configs-problem">{problem}</p>}
    </div>
  );
}
