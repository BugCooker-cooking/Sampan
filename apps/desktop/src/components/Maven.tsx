import { useEffect, useMemo, useState } from "react";
import { Books, Box, BoxPlus, ChevronDown, ChevronRight, CircleAlert, Download, Gear, Gradle, Maven as MavenSign, Play, Refresh, TriangleAlert } from "../icons";
import type { DependencyView } from "../bindings/DependencyView";
import type { ImportProblem } from "../bindings/ImportProblem";
import type { MavenTool } from "../bindings/MavenTool";
import type { ModuleView } from "../bindings/ModuleView";
import { open } from "../editor/documents";
import { call } from "../host/api";
import { relativePath } from "../host/platform";
import { useT } from "../i18n";
import { runGradle, runMaven } from "../running";
import { projectId, report, set, useStore } from "../state";
import { IconButton, Rows } from "./common";
import { Hide } from "./Hide";
import { PanelHeader } from "./PanelHeader";

const PHASES = ["clean", "validate", "compile", "test", "package", "verify", "install"];

type Row =
  | { kind: "module"; key: string; depth: number; module: ModuleView }
  | { kind: "group"; key: string; depth: number; label: string; phases: boolean }
  | { kind: "phase"; key: string; depth: number; module: ModuleView; phase: string }
  | { kind: "dependency"; key: string; depth: number; dependency: DependencyView; hasChildren: boolean };

type Labels = { lifecycle: string; tasks: string; dependencies: string };

function rowsOf(modules: ModuleView[], expanded: ReadonlySet<string>, labels: Labels): Row[] {
  const out: Row[] = [];
  const addDependencies = (module: ModuleView, depth: number, prefix: string) => {
    const path: string[] = [];
    let hiddenBelow = Infinity;
    module.dependencies.forEach((dependency, i) => {
      if (dependency.depth > hiddenBelow) return;
      hiddenBelow = Infinity;
      path.length = dependency.depth;
      path.push(dependency.name);
      const key = `${prefix}/${path.join(">")}`;
      const hasChildren = (module.dependencies[i + 1]?.depth ?? 0) > dependency.depth;
      out.push({ kind: "dependency", key, depth: depth + dependency.depth, dependency, hasChildren });
      if (!expanded.has(key)) hiddenBelow = dependency.depth;
    });
  };
  const add = (module: ModuleView, depth: number) => {
    const key = `m${module.id}`;
    out.push({ kind: "module", key, depth, module });
    if (!expanded.has(key)) return;
    // A Gradle project has tasks where a Maven module has phases.
    const gradle = module.gradle !== null;
    out.push({ kind: "group", key: `${key}/l`, depth: depth + 1, label: gradle ? labels.tasks : labels.lifecycle, phases: true });
    if (expanded.has(`${key}/l`)) (gradle ? module.tasks : PHASES).forEach((phase) => out.push({ kind: "phase", key: `${key}/l/${phase}`, depth: depth + 2, module, phase }));
    if (module.dependencies.length > 0) {
      out.push({ kind: "group", key: `${key}/d`, depth: depth + 1, label: labels.dependencies, phases: false });
      if (expanded.has(`${key}/d`)) addDependencies(module, depth + 2, `${key}/d`);
    }
    modules.filter((m) => m.aggregator === module.id).forEach((m) => add(m, depth + 1));
  };
  modules.filter((m) => m.aggregator === null).forEach((m) => add(m, 0));
  return out;
}

export function Maven() {
  const t = useT();
  const project = useStore((s) => s.project);
  const [modules, setModules] = useState<ModuleView[]>([]);
  const [expanded, setExpanded] = useState<ReadonlySet<string>>(new Set());
  const [goals, setGoals] = useState("");
  const [selected, setSelected] = useState<string | null>(null);
  const loading = project?.loading;

  useEffect(() => {
    if (loading) return;
    void call("maven.modules", { project: projectId() }).then((found) => {
      setModules(found);
      const tops = found.filter((m) => m.aggregator === null).map((m) => `m${m.id}`);
      setExpanded((all) => (all.size > 0 ? all : new Set(tops)));
    }, report);
  }, [loading]);

  const rows = useMemo(
    () => rowsOf(modules, expanded, { lifecycle: t("maven.lifecycle"), tasks: t("gradle.tasks"), dependencies: t("maven.dependencies") }),
    [modules, expanded, t],
  );
  const toggle = (key: string) =>
    setExpanded((all) => {
      const next = new Set(all);
      if (!next.delete(key)) next.add(key);
      return next;
    });
  const module = rows.find((r) => r.key === selected);
  const target = module && "module" in module ? module.module.id : null;
  const hasGradle = modules.some((m) => m.gradle !== null);
  const hasMaven = modules.some((m) => m.gradle === null);
  // Without a module, what is typed is for the kind of build the project has.
  const isGradle = (id: number | null) => (id === null ? hasGradle && !hasMaven : modules.find((m) => m.id === id)?.gradle != null);
  const start = (what: string, id: number | null) => void (isGradle(id) ? runGradle : runMaven)(what, id).catch(report);
  const missing = project?.missing.length ?? 0;
  // Compiling the tests needs everything they compile with. Each Gradle build
  // that lacks something is asked once, from its root project.
  const download = () => {
    const lacking = modules.filter((m) => m.dependencies.some((d) => d.missing));
    if (lacking.length === 0) {
      void (isGradle(null) ? runGradle("testClasses", null) : runMaven("test-compile", null)).catch(report);
      return;
    }
    const rootOf = (m: ModuleView): ModuleView => {
      const up = modules.find((x) => x.id === m.aggregator);
      return up?.gradle != null ? rootOf(up) : m;
    };
    const builds = new Set(lacking.filter((m) => m.gradle !== null).map((m) => rootOf(m).id));
    if (lacking.some((m) => m.gradle === null)) void runMaven("test-compile", null).catch(report);
    builds.forEach((id) => void runGradle("testClasses", id).catch(report));
  };
  const title = hasGradle ? t(hasMaven ? "panel.build" : "panel.gradle") : t("panel.maven");

  return (
    <section className="panel">
      <PanelHeader title={title}>
        <IconButton icon={BoxPlus} label={t("packages.short")} disabled={loading || !modules.length} onClick={() => set({ dialog: { kind: "packages", module: target } })} />
        <IconButton icon={Refresh} label={t("maven.reload")} disabled={loading} onClick={() => void call("project.reload", { project: projectId() }).catch(report)} />
        <Hide side="right" />
      </PanelHeader>
      <MavenMissing />
      <BuildProblems />
      {missing > 0 && (
        <div className="notice">
          <strong><CircleAlert /> {t("maven.missing", { count: missing })}</strong>
          <p>{t("maven.missingHint")}</p>
          <button type="button" className="button" onClick={download}><Download /> {t("maven.download")}</button>
        </div>
      )}
      <Rows
        items={rows} empty={!loading && <p className="empty">{t("maven.none")}</p>}
        render={(row, _, style) => {
          const canOpen = row.kind === "module" || row.kind === "group" || (row.kind === "dependency" && row.hasChildren);
          return (
            <div
              key={row.key} className={`row ${row.key === selected ? "selected" : ""}`} style={{ ...style, paddingLeft: 8 + row.depth * 15 }}
              onClick={() => {
                setSelected(row.key);
                if (canOpen && row.kind !== "module") toggle(row.key);
              }}
              onDoubleClick={() => {
                if (row.kind === "phase") start(row.phase, row.module.id);
                if (row.kind === "module") void open({ path: row.module.pom, libraryType: null }).catch(report);
              }}
            >
              <span className="chevron" onClick={() => row.kind === "module" && toggle(row.key)}>
                {canOpen && (expanded.has(row.key) ? <ChevronDown /> : <ChevronRight />)}
              </span>
              {row.kind === "module" && <>{row.module.gradle !== null ? <Gradle className="icon" /> : <MavenSign className="icon" />}<span className="name">{row.module.name}</span><span className="detail">{row.module.gradle !== null && row.module.packaging === "pom" ? "" : row.module.packaging}</span></>}
              {row.kind === "group" && <>{row.phases ? <Gear className="icon tone-plain" /> : <Books className="icon tone-plain" />}<span className="name">{row.label}</span></>}
              {row.kind === "phase" && <><Gear className="icon tone-plain" /><span className="name">{row.phase}</span><button type="button" className="row-action" title={t("title.run")} onClick={() => start(row.phase, row.module.id)}><Play size={14} /></button></>}
              {row.kind === "dependency" && <><Box className={`icon ${row.dependency.missing ? "tone-red" : "tone-plain"}`} /><span className={`name ${row.dependency.missing ? "missing" : ""}`} title={`${row.dependency.name}:${row.dependency.version}`}>{row.dependency.name.split(":")[1]}<span className="detail">{row.dependency.version}{row.dependency.scope === "compile" ? "" : ` · ${row.dependency.scope}`}</span></span></>}
            </div>
          );
        }}
      />
      <form
        className="goal" onSubmit={(e) => {
          e.preventDefault();
          if (goals.trim()) start(goals, target);
        }}
      >
        <input value={goals} onChange={(e) => setGoals(e.target.value)} placeholder={t(isGradle(target) ? "gradle.task" : "maven.goal")} spellCheck={false} />
        <IconButton icon={Play} label={t("title.run")} onClick={() => goals.trim() && start(goals, target)} />
      </form>
    </section>
  );
}

/** What could not be read in the build files. What is missing has its own notice. */
function BuildProblems() {
  const t = useT();
  const problems = useStore((s) => s.project?.problems);
  const root = useStore((s) => s.project?.root ?? "");
  const [expanded, setExpanded] = useState(false);
  const shown = (problems ?? []).filter((p) => p.kind !== "missing");
  if (shown.length === 0) return null;
  const say = (p: ImportProblem) =>
    p.kind === "other" ? p.message : t(`buildProblem.${p.kind}`, { subject: p.subject, count: Number(p.subject) });
  return (
    <div className="notice quiet">
      <button type="button" className="notice-toggle" aria-expanded={expanded} onClick={() => setExpanded(!expanded)}>
        {expanded ? <ChevronDown /> : <ChevronRight />}
        <TriangleAlert /> {t("buildProblem.count", { count: shown.length })}
      </button>
      {expanded && (
        <ul className="notice-list">
          {shown.map((p, i) => (
            <li key={i} title={p.message} onClick={() => void open({ path: p.pom, libraryType: null }).catch(report)}>
              <span>{say(p)}</span>
              <span className="detail">{relativePath(root, p.pom)}</span>
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}

/** Offers to download Maven on a computer that has none. */
function MavenMissing() {
  const t = useT();
  // Only Maven modules need Maven.
  const modules = useStore((s) => (s.project?.modules ?? 0) - (s.project?.gradleModules ?? 0));
  const download = useStore((s) => s.download);
  const [tools, setTools] = useState<MavenTool[] | null>(null);
  const [busy, setBusy] = useState(false);
  useEffect(() => void call("maven.tools", { project: projectId() }).then(setTools, () => {}), []);
  if (modules === 0 || tools === null || tools.length > 0) return null;
  const install = async () => {
    setBusy(true);
    try {
      setTools([await call("maven.install", {})]);
    } finally {
      setBusy(false);
      set({ download: null });
    }
  };
  const percent = download?.total ? `${Math.round((100 * download.received) / download.total)}%` : "";
  return (
    <div className="notice">
      <strong><CircleAlert /> {t("maven.noTool")}</strong>
      <button type="button" className="button" disabled={busy} onClick={() => void install().catch(report)}>
        <Download /> {busy ? t("maven.installing", { percent }) : t("maven.install", { version: "3.9" })}
      </button>
    </div>
  );
}
