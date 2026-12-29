// The settings, in sections as in IDEA. What is changed takes effect at once.

import "./settings.css";
import { indentUnit } from "@codemirror/language";
import { EditorState } from "@codemirror/state";
import { EditorView } from "@codemirror/view";
import { ArrowRight, ClassNode, CodePage, Coffee, Download, Gradle, type Icon, Keyboard, Maven as MavenIcon, OpenFolder, PageSearch, Palette, Puzzle, Refresh, RotateCcw, Search, Sparkles, TextSize, Trash } from "../icons";
import { type ReactNode, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import type { EditorSettings } from "../bindings/EditorSettings";
import type { GradleTools } from "../bindings/GradleTools";
import type { Jdk } from "../bindings/Jdk";
import type { JdkOrigin } from "../bindings/JdkOrigin";
import type { MavenDefaults } from "../bindings/MavenDefaults";
import type { MavenTool } from "../bindings/MavenTool";
import type { Profile } from "../bindings/Profile";
import type { ProjectSettings } from "../bindings/ProjectSettings";
import type { ProjectTools } from "../bindings/ProjectTools";
import type { WaitingSettings } from "../bindings/WaitingSettings";
import { actions } from "../actions";
import { paletteStyle } from "../palette";
import { shortcut } from "../shortcuts";
import { closeDialog } from "../editor/documents";
import { indentGuides } from "../editor/guides";
import { java } from "../editor/javaNames";
import { installedFonts, standardLook, whitespace } from "../editor/look";
import { readingLook } from "../editor/setup";
import { chooseDesktop, useCompanion, windowsDesktop } from "../companion";
import { changeAgents, useAgentPrograms } from "../activity";
import { call, inDesktopApp } from "../host/api";
import { folderOf, isMac, pickFile, pickFolder } from "../host/platform";
import { type Key, languageOf, useT } from "../i18n";
import { report, set, useStore } from "../state";
import { enablePlugin, pluginIds } from "../tools";
import { shortPath } from "./Dialogs";
import { IconButton } from "./common";
import { Binding, ResetKeymap } from "./Keymap";
import { appearance, changeGradle, changeLook, changeMaven, changeUpdates, changeWaiting } from "./settingChanges";
import { ColourScheme, colourWords, schemeNames } from "./ColourScheme";
import { Modal, Segments } from "./Modal";
import Templates, { type TemplateDraft } from "./Templates";
import { VersionCheck } from "./Updates";
import { useUpdate } from "../update";
import "./templates.css";

type SectionId = "appearance" | "waiting" | "editor" | "keymap" | "templates" | "jdk" | "maven" | "gradle" | "plugins" | "updates";

interface Row {
  key: string;
  /** What the search looks at. */
  words: string;
  node: ReactNode;
}

/** The colour of each sign. What is a tile by itself has one. */
const tones: Record<SectionId, string> = {
  appearance: "ic-purple", waiting: "ic-pink", editor: "ic-blue", templates: "ic-teal", keymap: "ic-grey", jdk: "ic-orange", maven: "whole", gradle: "whole", plugins: "ic-purple", updates: "ic-green",
};

interface Section {
  id: SectionId;
  title: string;
  icon: Icon;
  rows: Row[];
  /** Shown above the rows, whatever is searched. */
  intro?: ReactNode;
}

const SAMPLE = `/** 舢板：轻装上阵 */
public record Order(long id, String customer, List<Item> items, Instant placedAt) {
    BigDecimal total() {
        return items.stream().map(Item::price)
                .reduce(BigDecimal.ZERO, BigDecimal::add);
    }
    boolean isSmall() {
\treturn items.size() <= 3 && id != 0x1F; // -> != <= ==
    }
}`;

const THEME_SAMPLE = `public record Order(int id, String customer) {
    // #42 · Sampan
    String label() { return "#" + id + " · " + customer; }
    boolean isNew() { return id == 0; }
}`;

/** The look of code, as it will be in the editor. */
function Preview({ sample = SAMPLE }: { sample?: string }) {
  const box = useRef<HTMLDivElement>(null);
  const view = useRef<EditorView | null>(null);
  const look = useStore((s) => s.settings.editor);
  useEffect(() => {
    if (!box.current) return;
    view.current = new EditorView({
      parent: box.current,
      state: EditorState.create({ doc: sample, extensions: [readingLook, java(), whitespace, indentGuides, indentUnit.of("    "), EditorView.editable.of(false)] }),
    });
    return () => view.current?.destroy();
  }, [sample]);
  useEffect(() => {
    view.current?.requestMeasure();
    view.current?.dispatch({});
  }, [look]);
  return <div ref={box} className={`settings-preview ${look.wrap ? "wraps" : ""}`} />;
}

function Choice<T extends string | number>({ label, value, choices, onChange }: {
  label: string;
  value: T;
  choices: readonly (readonly [T, string])[];
  onChange: (value: T) => void;
}) {
  return (
    <select className="text" aria-label={label} value={String(value)} onChange={(e) => onChange(choices.find(([v]) => String(v) === e.target.value)?.[0] ?? value)}>
      {choices.map(([v, text]) => <option key={String(v)} value={String(v)}>{text}</option>)}
    </select>
  );
}

/** The themes as small pictures of the window. */
function ThemeChoice({ value, onChange }: { value: string; onChange: (theme: string) => void }) {
  const t = useT();
  const choices = [["system", t("settings.system")], ["light", t("settings.light")], ["dark", t("settings.dark")]] as const;
  const palettes = useStore((s) => s.settings.palettes);
  const mini = (theme: "light" | "dark") => <span className={`mini ${theme}`} style={paletteStyle(theme, palettes[theme].current)}>
    <i /><i /><i /><i /><i />
  </span>;
  return (
    <div className="themes" role="radiogroup" aria-label={t("settings.theme")} onKeyDown={(e) => {
      const step = { ArrowRight: 1, ArrowDown: 1, ArrowLeft: -1, ArrowUp: -1 }[e.key];
      if (!step || e.altKey || e.ctrlKey || e.metaKey || e.shiftKey) return;
      e.preventDefault();
      const buttons = [...e.currentTarget.querySelectorAll("button")];
      const next = buttons[(buttons.indexOf(e.target as HTMLButtonElement) + step + buttons.length) % buttons.length];
      if (!next) return;
      next.focus();
      next.click();
    }}>
      {choices.map(([key, label]) => (
        <button key={key} type="button" role="radio" tabIndex={value === key ? 0 : -1} aria-checked={value === key} className={`theme-choice ${value === key ? "active" : ""}`} onClick={() => onChange(key)}>
          <span className={`theme-picture ${key}`}>{key === "dark" ? mini("dark") : mini("light")}{key === "system" && mini("dark")}</span>
          <span>{label}</span>
        </button>
      ))}
    </div>
  );
}

function Check({ checked, label, hint, onChange }: { checked: boolean; label: string; hint: string; onChange: (on: boolean) => void }) {
  return (
    <label className="settings-check">
      <input type="checkbox" checked={checked} onChange={(e) => onChange(e.target.checked)} />
      <span>{label}<small>{hint}</small></span>
    </label>
  );
}

/** Kept when one leaves the field or presses Enter, and not at each key. */
function LazyText({ label, value, placeholder, onDone }: { label: string; value: string; placeholder?: string; onDone: (value: string) => void }) {
  const [text, setText] = useState(value);
  useEffect(() => setText(value), [value]);
  const done = () => text.trim() !== value.trim() && onDone(text.trim());
  return (
    <input
      className="text mono" aria-label={label} value={text} placeholder={placeholder} spellCheck={false}
      onChange={(e) => setText(e.target.value)} onBlur={done}
      // Saves the field, rather than closing the window as Enter does elsewhere in it.
      onKeyDown={(e) => e.key === "Enter" && (e.preventDefault(), done())}
    />
  );
}

/** A file or folder: typed, or chosen with the system's dialog. */
function PathField({ label, value, placeholder, file, onDone }: { label: string; value: string | null; placeholder?: string; file?: string[]; onDone: (value: string | null) => void }) {
  const t = useT();
  const choose = async () => {
    const picked = file ? await pickFile(label, file) : await pickFolder(label);
    if (picked) onDone(picked);
  };
  return (
    <div className="path-field">
      <LazyText label={label} value={value ?? ""} placeholder={placeholder} onDone={(v) => onDone(v || null)} />
      {inDesktopApp && <IconButton icon={file ? PageSearch : OpenFolder} label={t(file ? "settings.chooseFile" : "settings.chooseFolder")} onClick={() => void choose().catch(report)} />}
    </div>
  );
}

const origins: Partial<Record<JdkOrigin, Key>> = { manual: "settings.originManual", system: "settings.originSystem" };
const originNames: Record<JdkOrigin, string> = {
  manual: "", javaHome: "JAVA_HOME", path: "PATH", system: "", homebrew: "Homebrew", sdkman: "SDKMAN", intelliJ: "IntelliJ IDEA", asdf: "asdf", mise: "mise", gradle: "Gradle", scoop: "Scoop",
};

const sizes = [10, 11, 12, 12.5, 13, 14, 15, 16, 17, 18, 20, 22, 24];
const heights = [1.2, 1.3, 1.4, 1.5, 1.6, 1.7, 1.8, 2];

export function SettingsDialog({ section }: { section?: SectionId }) {
  const t = useT();
  const { settings, project } = useStore();
  const connected = useCompanion(s => s.mode === "local");
  const canUpdate = useUpdate((s) => s.isPossible);
  const look = settings.editor;
  const [query, setQuery] = useState("");
  const [chosenSection, choose] = useState<SectionId>(section ?? "appearance");
  // The draft outlives a section switch or a settings search, but never
  // leaves this dialog until the user explicitly saves it.
  const [draft, changeDraft] = useState<TemplateDraft>();
  const [discard, askDiscard] = useState(false);
  const close = () => {
    if (!draft) return closeDialog();
    setQuery("");
    choose("templates");
    askDiscard(!discard);
  };
  const programs = useAgentPrograms(chosenSection === "plugins" && !settings.disabledPlugins.includes("activity"));
  const [jdks, setJdks] = useState<Jdk[] | null>(null);
  const [tools, setTools] = useState<MavenTool[]>([]);
  const [chosen, setChosen] = useState<ProjectSettings | null>(null);
  const [profiles, setProfiles] = useState<Profile[]>([]);
  const [gradleTools, setGradleTools] = useState<GradleTools | null>(null);
  const [defaults, setDefaults] = useState<MavenDefaults | null>(null);
  const id = project?.id;
  const loading = project?.loading;
  useEffect(() => {
    void call("jdk.list", {}).then(setJdks, report);
    if (id === undefined) return;
    void call("maven.tools", { project: id }).then(setTools, report);
    void call("project.settings", { project: id }).then(setChosen, report);
    void call("gradle.tools", { project: id }).then(setGradleTools, report);
  }, [id]);
  // The import says which profiles are on.
  useEffect(() => {
    if (id !== undefined && !loading) void call("maven.profiles", { project: id }).then(setProfiles, report);
  }, [id, loading]);
  const userSettings = settings.maven.userSettings;
  useEffect(() => void call("maven.defaults", { userSettings }).then(setDefaults, report), [userSettings]);

  const configure = async (change: Partial<ProjectTools>) => {
    if (id === undefined || !chosen) return;
    const next = { ...chosen, ...change };
    setChosen(next);
    const { jdk, maven, mavenProfiles, gradle, gradleJdk } = next;
    await call("project.configure", { project: id, jdk, maven, mavenProfiles, gradle, gradleJdk });
  };
  const removeJdk = async (home: string) => {
    setJdks(await call("jdk.remove", { home }));
    if (chosen?.jdk === home) await configure({ jdk: null });
    if (chosen?.gradleJdk === home) await configure({ gradleJdk: null });
  };
  const addJdk = async () => {
    const add = async (home: string) => {
      const jdk = await call("jdk.add", { home });
      set({ dialog: { kind: "settings" } });
      setJdks(await call("jdk.list", {}));
      await configure({ jdk: jdk.home });
    };
    const home = await pickFolder(t("settings.jdkFolder"));
    if (home) await add(home);
    else if (home === undefined) set({ dialog: { kind: "folder", title: t("settings.jdkFolder"), done: (path) => void add(path).catch(report) } });
  };

  const fonts = useMemo(() => installedFonts(), []);
  const row = (key: string, label: string, control: ReactNode, words = ""): Row => ({
    key, words: `${label} ${words}`,
    node: <div className="form-row" key={key}><span>{label}</span>{control}</div>,
  });
  const check = (key: "ligatures" | "wrap" | "whitespace" | "guides" | "parameterHints" | "typeHints" | "chainHints" | "stickyLines" | "localHistory", label: string, hint: string): Row => ({
    key, words: `${label} ${hint}`,
    node: <Check key={key} checked={look[key]} label={label} hint={hint} onChange={(on) => changeLook({ [key]: on })} />,
  });
  const option = (key: string, label: string, hint: string, on: boolean, change: (on: boolean) => void): Row => ({
    key, words: `${label} ${hint}`,
    node: <Check key={key} checked={on} label={label} hint={hint} onChange={change} />,
  });
  const waiting = (key: keyof WaitingSettings, label: string, hint: string): Row => option(key, label, hint, settings.waiting[key], (on) => {
    changeWaiting({ [key]: on });
    // So that one knows what to listen for.
    if (key === "bell" && on) void import("../waiting/bell").then(({ ring }) => ring()).catch(report);
  });
  const heading = (key: string, text: string): Row => ({ key, words: "", node: <h3 key={key} className="settings-group">{text}</h3> });
  const explained = (key: string, label: string, control: ReactNode, hint: string, words = ""): Row => ({
    key, words: `${label} ${hint} ${words}`,
    node: <div className="form-row top" key={key}><span>{label}</span><div>{control}<p className="hint">{hint}</p></div></div>,
  });
  const jdkLabel = (j: Jdk) => `${j.version}${j.vendor ? ` · ${j.vendor}` : ""}`;
  const jdkChoice = (key: string, label: string, value: string | null, auto: string, change: (home: string | null) => void): Row =>
    row(key, label, (
      <select className="text" aria-label={label} value={value ?? ""} onChange={(e) => change(e.target.value || null)}>
        <option value="">{auto}</option>
        {jdks?.map((j) => <option key={j.home} value={j.home}>{jdkLabel(j)}</option>)}
        {value && !jdks?.some((j) => j.home === value) && <option value={value}>{shortPath(value)}</option>}
      </select>
    ), `JDK Java ${jdks?.map(jdkLabel).join(" ") ?? ""}`);
  const release = project?.javaRelease;
  const isStandard = (Object.keys(standardLook) as (keyof EditorSettings)[]).every((k) => k === "localHistory" || look[k] === standardLook[k]);

  const sections: Section[] = [
    {
      id: "appearance", title: t("settings.appearance"), icon: Palette,
      rows: [
        row("theme", t("settings.theme"), <ThemeChoice value={settings.theme || "system"} onChange={(theme) => appearance({ theme })} />, [t("settings.light"), t("settings.dark"), ...schemeNames.map((key) => t(`palette.${key}`))].join(" ")),
        { key: "palette", words: [t("palette.palette"), ...colourWords.map((key) => t(`palette.${key}`)), "hex"].join(" "), node: <ColourScheme key="palette" /> },
        row("language", t("settings.language"), <Segments label={t("settings.language")} value={languageOf(settings.language)} choices={[["zh", "简体中文"], ["en", "English"]]} onChange={(language) => appearance({ language })} />, "简体中文 English"),
      ],
    },
    {
      id: "waiting", title: t("settings.waiting"), icon: Sparkles,
      rows: [
        waiting("status", t("settings.status"), t("settings.statusHint")),
        // The others only have something to say while the status is followed.
        ...(settings.waiting.status ? [
          waiting("words", t("settings.words"), t("settings.wordsHint")),
          waiting("bell", t("settings.bell"), t("settings.bellHint")),
          ...(inDesktopApp ? [waiting("nudge", t(isMac ? "settings.nudgeMac" : "settings.nudge"), t("settings.nudgeHint"))] : []),
        ] : []),
      ],
    },
    {
      id: "editor", title: t("settings.editor"), icon: TextSize,
      rows: [
        row("font", t("settings.font"), <Choice label={t("settings.font")} value={look.font} choices={[["", t("settings.fontBuiltIn")], ...[...new Set([...fonts, ...(look.font ? [look.font] : [])])].map((f) => [f, f] as const)]} onChange={(font) => changeLook({ font })} />, fonts.join(" ")),
        row("size", t("settings.fontSize"), <Choice label={t("settings.fontSize")} value={look.fontSize} choices={[...new Set([...sizes, look.fontSize])].sort((a, b) => a - b).map((s) => [s, String(s)] as const)} onChange={(fontSize) => changeLook({ fontSize })} />),
        row("height", t("settings.lineHeight"), <Choice label={t("settings.lineHeight")} value={look.lineHeight} choices={[...new Set([...heights, look.lineHeight])].sort((a, b) => a - b).map((h) => [h, h.toFixed(1)] as const)} onChange={(lineHeight) => changeLook({ lineHeight })} />),
        check("ligatures", t("settings.ligatures"), t("settings.ligaturesHint")),
        check("wrap", t("settings.wrap"), t("settings.wrapHint")),
        check("whitespace", t("settings.whitespace"), t("settings.whitespaceHint")),
        check("guides", t("settings.guides"), t("settings.guidesHint")),
        check("localHistory", t("history.name"), t("history.hint")),
        check("stickyLines", t("settings.stickyLines"), t("settings.stickyLinesHint")),
        heading("hints", t("settings.hints")),
        check("parameterHints", t("settings.parameterHints"), t("settings.parameterHintsHint")),
        check("typeHints", t("settings.typeHints"), t("settings.typeHintsHint")),
        check("chainHints", t("settings.chainHints"), t("settings.chainHintsHint")),
        {
          key: "preview", words: t("settings.preview"),
          node: (
            <div className="settings-preview-box" key="preview">
              <div className="settings-preview-head">
                <span>{t("settings.preview")}</span>
                <button type="button" className="settings-restore" disabled={isStandard} onClick={() => changeLook({ ...standardLook, localHistory: look.localHistory })}><RotateCcw size={14} /> {t("settings.restore")}</button>
              </div>
              <Preview />
            </div>
          ),
        },
      ],
    },
    {
      id: "templates", title: t("templates.title"), icon: CodePage,
      intro: <p className="settings-note">{t("templates.intro")}</p>,
      rows: [{ key: "templates", words: ["Java", t("templates.intro"), ...settings.templates.map((t) => t.key)].join(" "), node: <Templates key="templates" draft={draft} onChange={(next) => { changeDraft(next); askDiscard(false); }} /> }],
    },
    {
      id: "keymap", title: t("settings.keymap"), icon: Keyboard,
      intro: <><p className="settings-note">{t("settings.keymapNote", { system: isMac ? "macOS" : "Windows" })}</p><ResetKeymap /></>,
      rows: actions.flatMap((action) => {
        const keys = shortcut(action.id);
        const title = t(action.title);
        return [{ key: action.id, words: `${title} ${keys}`, node: <Binding key={action.id} action={action} /> }];
      }),
    },
  ];
  const inUse = project?.jdk?.home;
  sections.push({
    id: "jdk", title: "JDK", icon: Coffee,
    intro: <p className="settings-note">{t("settings.jdkIntro")}</p>,
    rows: [
      ...(project && chosen ? [jdkChoice("projectJdk", t("settings.jdk"), chosen.jdk, release ? t("settings.jdkAuto", { release }) : t("settings.jdkAutoAny"), (jdk) => void configure({ jdk }).catch(report))] : []),
      heading("installed", t("settings.installedJdks")),
      {
        key: "jdks", words: `JDK Java ${jdks?.map((j) => `${j.version} ${j.vendor} ${j.home}`).join(" ") ?? ""}`,
        node: (
          <div className="jdk-list" key="jdks">
            {jdks?.map((j) => (
              <div key={j.home} className="jdk-row">
                <Coffee className="icon tone-orange" />
                <div className="jdk-what">
                  <span><b>{j.version}</b> {j.vendor}{j.arch && <small> {j.arch}</small>}</span>
                  <small>{shortPath(j.home)}</small>
                </div>
                {j.home === inUse && <span className="tag good">{t("settings.inUse")}</span>}
                <span className="tag">{origins[j.origin] ? t(origins[j.origin]!) : originNames[j.origin]}</span>
                {j.origin === "manual" ? <IconButton icon={Trash} label={t("settings.jdkRemove")} onClick={() => void removeJdk(j.home).catch(report)} /> : <span className="jdk-spacer" />}
              </div>
            ))}
            {jdks?.length === 0 && <p className="empty">{t("settings.noJdk")}</p>}
            <div className="inline">
              <button type="button" className="button" onClick={() => void addJdk().catch(report)}>{t("settings.jdkAdd")}</button>
              <button type="button" className="button" onClick={() => void call("jdk.list", { refresh: true }).then(setJdks, report)}><Refresh /> {t("settings.refresh")}</button>
            </div>
          </div>
        ),
      },
    ],
  });

  const maven = settings.maven;
  const explicit = (id: string) => (chosen?.mavenProfiles.includes(id) ? true : chosen?.mavenProfiles.includes(`!${id}`) ? false : null);
  const switchProfile = (id: string, on: boolean) => {
    const rest = (chosen?.mavenProfiles ?? []).filter((p) => p !== id && p !== `!${id}`);
    void configure({ mavenProfiles: [...rest, on ? id : `!${id}`] }).catch(report);
  };
  const isMaven = project !== null && project.gradleModules < project.modules;
  sections.push({
    id: "maven", title: "Maven", icon: MavenIcon,
    rows: [
      heading("mavenAll", t("settings.forAll")),
      explained("userSettings", t("settings.userSettings"), <PathField label={t("settings.userSettings")} value={maven.userSettings} placeholder={defaults ? shortPath(defaults.userSettings) : ""} file={["xml"]} onDone={(userSettings) => changeMaven({ userSettings })} />, t("settings.userSettingsHint"), "settings.xml"),
      explained("localRepository", t("settings.localRepository"), <PathField label={t("settings.localRepository")} value={maven.localRepository} placeholder={defaults ? shortPath(defaults.localRepository) : ""} onDone={(localRepository) => changeMaven({ localRepository })} />, t("settings.localRepositoryHint"), "repository .m2"),
      option("mavenOffline", t("settings.offline"), t("settings.mavenOfflineHint"), maven.offline, (offline) => changeMaven({ offline })),
      option("updateSnapshots", t("settings.updateSnapshots"), t("settings.updateSnapshotsHint"), maven.updateSnapshots, (updateSnapshots) => changeMaven({ updateSnapshots })),
      option("skipTests", t("settings.skipTests"), t("settings.skipTestsHint"), maven.skipTests, (skipTests) => changeMaven({ skipTests })),
      explained("threads", t("settings.threads"), <LazyText label={t("settings.threads")} value={maven.threads} placeholder="1C" onDone={(threads) => changeMaven({ threads })} />, t("settings.threadsHint"), "-T"),
      explained("mavenVm", t("settings.mavenVm"), <LazyText label={t("settings.mavenVm")} value={maven.vmOptions} placeholder="-Xmx2g" onDone={(vmOptions) => changeMaven({ vmOptions })} />, t("settings.mavenVmHint"), "MAVEN_OPTS"),
      ...(project && chosen && isMaven ? [
        heading("mavenProject", t("settings.forProject", { name: project.name })),
        {
          key: "mavenHome", words: `${t("settings.mavenHome")} Maven ${tools.map((m) => m.version).join(" ")}`,
          node: (
            <div className="form-row top" key="mavenHome"><span>{t("settings.mavenHome")}</span>
              <div className="choices">
                <label><input type="radio" name="maven" checked={chosen.maven === null} onChange={() => void configure({ maven: null }).catch(report)} /><span>{t("settings.mavenAuto")}</span></label>
                {tools.filter((m) => m.origin !== "wrapper").map((m) => {
                  const home = folderOf(folderOf(m.launcher));
                  return <label key={m.launcher}><input type="radio" name="maven" checked={chosen.maven === home} onChange={() => void configure({ maven: home }).catch(report)} /><span><b>{m.version}</b> {m.origin === "intelliJ" ? "IntelliJ IDEA" : ""}<small>{shortPath(home)}</small></span></label>;
                })}
              </div>
            </div>
          ),
        },
        {
          key: "profiles", words: `${t("settings.profiles")} profile -P ${profiles.map((p) => p.id).join(" ")}`,
          node: (
            <div className="form-row top" key="profiles"><span>{t("settings.profiles")}</span>
              <div>
                {profiles.length === 0 ? <p className="hint">{t("settings.noProfiles")}</p> : (
                  <div className="profile-list">
                    {profiles.map((p) => {
                      const set = explicit(p.id);
                      return (
                        <label key={p.id} className="profile">
                          <input type="checkbox" checked={set ?? p.active} onChange={(e) => switchProfile(p.id, e.target.checked)} />
                          <span>{p.id}</span>
                          {set === null && <small>{t("settings.profileAuto")}</small>}
                        </label>
                      );
                    })}
                  </div>
                )}
                <p className="hint">{t("settings.profilesHint")}</p>
                {(chosen.mavenProfiles.length ?? 0) > 0 && <button type="button" className="link" onClick={() => void configure({ mavenProfiles: [] }).catch(report)}>{t("settings.profilesReset")}</button>}
              </div>
            </div>
          ),
        },
      ] : []),
    ],
  });

  const gradle = settings.gradle;
  const isGradle = project !== null && project.gradleModules > 0;
  const wrapper = gradleTools?.wrapper;
  sections.push({
    id: "gradle", title: "Gradle", icon: Gradle,
    rows: [
      heading("gradleAll", t("settings.forAll")),
      explained("gradleHome", t("settings.gradleUserHome"), <PathField label={t("settings.gradleUserHome")} value={gradle.userHome} placeholder="~/.gradle" onDone={(userHome) => changeGradle({ userHome })} />, t("settings.gradleUserHomeHint"), "GRADLE_USER_HOME"),
      option("gradleOffline", t("settings.offline"), t("settings.gradleOfflineHint"), gradle.offline, (offline) => changeGradle({ offline })),
      explained("gradleArguments", t("settings.gradleArguments"), <LazyText label={t("settings.gradleArguments")} value={gradle.arguments} placeholder="--stacktrace" onDone={(args) => changeGradle({ arguments: args })} />, t("settings.gradleArgumentsHint")),
      explained("gradleVm", t("settings.gradleVm"), <LazyText label={t("settings.gradleVm")} value={gradle.vmOptions} placeholder="-Xmx2g" onDone={(vmOptions) => changeGradle({ vmOptions })} />, t("settings.gradleVmHint"), "org.gradle.jvmargs"),
      ...(project && chosen && isGradle ? [
        heading("gradleProject", t("settings.forProject", { name: project.name })),
        {
          key: "gradleWith", words: `${t("settings.gradleWith")} wrapper gradlew ${gradleTools?.installations.map((g) => g.version).join(" ") ?? ""}`,
          node: (
            <div className="form-row top" key="gradleWith"><span>{t("settings.gradleWith")}</span>
              <div className="choices">
                <label>
                  <input type="radio" name="gradle" checked={chosen.gradle === null} onChange={() => void configure({ gradle: null }).catch(report)} />
                  <span>{wrapper === null || wrapper === undefined ? t("settings.gradlePath") : wrapper ? t("settings.gradleWrapperOf", { version: wrapper }) : t("settings.gradleWrapper")}</span>
                </label>
                {gradleTools?.installations.map((g) => (
                  <label key={g.home}>
                    <input type="radio" name="gradle" checked={chosen.gradle === g.home} onChange={() => void configure({ gradle: g.home }).catch(report)} />
                    <span><b>{g.version ?? "Gradle"}</b> {g.origin === "manual" ? "" : g.origin === "environment" ? "GRADLE_HOME" : g.origin === "path" ? "PATH" : g.origin === "sdkman" ? "SDKMAN" : g.origin === "homebrew" ? "Homebrew" : "Scoop"}<small>{shortPath(g.home)}</small></span>
                  </label>
                ))}
                {chosen.gradle && !gradleTools?.installations.some((g) => g.home === chosen.gradle) && (
                  <label><input type="radio" name="gradle" checked readOnly /><span>{shortPath(chosen.gradle)}</span></label>
                )}
                {inDesktopApp && (
                  <div className="inline">
                    <button type="button" className="button" onClick={() => void pickFolder(t("settings.gradleFolder")).then((home) => (home ? configure({ gradle: home }) : undefined)).catch(report)}>{t("settings.gradleAdd")}</button>
                  </div>
                )}
              </div>
            </div>
          ),
        },
        jdkChoice("gradleJdk", t("settings.gradleJdk"), chosen.gradleJdk, t("configs.projectJdk"), (gradleJdk) => void configure({ gradleJdk }).catch(report)),
      ] : []),
    ],
  });

  sections.push({
    id: "plugins", title: t("plugins.title"), icon: Puzzle,
    intro: <p className="settings-note">{t("plugins.note")}</p>,
    rows: [
      ...pluginIds.map((id) => option(id, t(`tools.${id}`), t(`plugins.${id}`), !settings.disabledPlugins.includes(id),
        (on) => void enablePlugin(id, on).catch(report))),
      ...(!settings.disabledPlugins.includes("activity") ? [
        heading("agents", t("activity.programs")),
        ...(["codex", "claude"] as const).map((kind) => {
          const label = t(`activity.${kind}`);
          const executable = programs?.[kind];
          const update = (path: string | null) => changeAgents(a => ({ ...a, programs: { ...a.programs, [kind]: path } }));
          return explained(`program-${kind}`, label, <div className="program-field"><PathField label={label}
            value={settings.agents.programs[kind]} placeholder={executable ?? t("activity.autoDetect")} file={isMac ? [] : ["exe", "cmd", "ps1"]}
            onDone={update} />
            {settings.agents.programs[kind] && <button type="button" className="link" onClick={() => update(null)}>{t("activity.resetPath")}</button>}
            </div>, executable === null ? t("activity.notInstalled") : t(settings.agents.programs[kind] ? "activity.pinHint" : "activity.programHint"), "MCP CLI Agent PATH");
        }),
        ...(windowsDesktop && project ? [explained("desktopApp", t("local.custom"), <div className="program-field">
          {settings.desktopApp && <span title={settings.desktopApp}>{settings.desktopApp}</span>}
          <button type="button" className="link" disabled={connected} onClick={() => void chooseDesktop()}>{t(settings.desktopApp ? "local.replace" : "local.choose")}</button>
          {settings.desktopApp && <button type="button" className="link" disabled={connected} onClick={() => void chooseDesktop(true)}>{t("local.remove")}</button>}
        </div>, t(connected ? "local.disconnectFirst" : "local.chooseHint"), "Harness exe")] : []),
        option("keepReview", t("activity.keepReview"), t("activity.keepReviewHint"), settings.agents.keepReview,
          (keepReview) => changeAgents((a) => ({ ...a, keepReview }))),
        option("autoFollow", t("activity.autoFollow"), t("activity.autoFollowHint"), !settings.agents.startPaused,
          (on) => changeAgents((a) => ({ ...a, startPaused: !on }))),
      ] : []),
    ],
  });

  sections.push({
    id: "updates", title: t("update.section"), icon: Download,
    rows: [
      { key: "version", words: `${t("update.current")} ${t("update.check")} GitHub Release`, node: <div className="form-row top" key="version"><span>{t("update.current")}</span><VersionCheck /></div> },
      ...(canUpdate ? [option("automatic", t("update.automatic"), t("update.automaticHint"), settings.updates.automatic, (automatic) => changeUpdates({ automatic }))] : []),
    ],
  });

  const words = query.trim().toLowerCase().split(/\s+/).filter(Boolean);
  const fits = (r: Row) => words.every((w) => r.words.toLowerCase().includes(w));
  const shown = sections.map((s) => ({ ...s, rows: s.title.toLowerCase().includes(words.join(" ")) ? s.rows : s.rows.filter(fits) })).filter((s) => s.rows.length > 0);
  const current = shown.find((s) => s.id === chosenSection) ?? shown[0];
  const page = useRef<HTMLElement>(null);
  useLayoutEffect(() => {
    if (page.current) page.current.scrollTop = 0;
  }, [current?.id]);

  return (
    <Modal title={t("settings.title")} wide="extra" onClose={close} footer={discard && draft ? <>
      <span className="template-warning" role="alert">{t("templates.unsaved")}</span>
      <button type="button" className="button" onClick={closeDialog}>{t("templates.discardClose")}</button>
      <button type="button" className="button primary" onClick={() => askDiscard(false)}>{t("templates.continue")}</button>
    </> : <button type="button" className="button primary" onClick={close}>{t("settings.close")}</button>}>
      <div className="settings">
        <nav>
          <label className="settings-search">
            <Search />
            <input value={query} placeholder={t("settings.search")} aria-label={t("settings.search")} spellCheck={false} onChange={(e) => { askDiscard(false); setQuery(e.target.value); }} />
          </label>
          {shown.map((s) => (
            <button key={s.id} type="button" className={s.id === current?.id ? "active" : ""} onClick={() => { askDiscard(false); choose(s.id); }}>
              <s.icon className={tones[s.id]} /> <span>{s.title}</span>
              {s.id === "templates" && draft && <i className="template-mark" aria-label={t("templates.unsaved")} />}
              {words.length > 0 && <small>{s.rows.length}</small>}
            </button>
          ))}
        </nav>
        <section className="settings-page" ref={page}>
          {current ? (
            <>
              <h2>{current.title}</h2>
              {current.intro}
              <div className={current.id === "keymap" ? "keymap" : "settings-rows"}>{current.rows.map((r) => r.node)}</div>
              {current.id === "appearance" && !words.length && (
                <div className="settings-preview-box">
                  <div className="settings-preview-head">
                    <span className="sample-title"><ClassNode />Order.java <span>{t("settings.preview")}</span></span>
                    <button type="button" className="settings-restore" onClick={() => choose("editor")}>{t("settings.editor")} <ArrowRight size={14} /></button>
                  </div>
                  <Preview sample={THEME_SAMPLE} />
                  <div className="scheme-terminal" aria-label={t("panel.terminal")}><span aria-hidden="true">❯</span> java Order.java <span>·</span> #42 · Sampan</div>
                </div>
              )}
            </>
          ) : <p className="empty">{t("settings.nothingFound")}</p>}
        </section>
      </div>
    </Modal>
  );
}
