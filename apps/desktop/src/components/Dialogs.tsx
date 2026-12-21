import { useEffect, useRef, useState } from "react";
import { Copy, Folder, FolderUp } from "../icons";
import type { DatabaseKind } from "../bindings/DatabaseKind";
import type { DirEntry } from "../bindings/DirEntry";
import { shortcut } from "../shortcuts";
import { closeDialog } from "../editor/documents";
import { call } from "../host/api";
import { baseName, folderOf, homeFolder, isMac } from "../host/platform";
import { useT } from "../i18n";
import { type Answers, type Choice, type Field, get, type MenuItem, report, useStore } from "../state";
import { AttachDialog, BreakpointPopover, BreakpointsDialog } from "./Breakpoints";
import { CodeView } from "./CodeView";
import { IconButton, Menu } from "./common";
import { ConfigurationsDialog } from "./Configurations";
import { EntityDialog, PasswordDialog, SchemasDialog, SourceDialog } from "./DatabaseDialogs";
import { CloneDialog, PushDialog } from "./GitDialogs";
import { ExportDialog, ValueDialog } from "./GridDialogs";
import { Modal } from "./Modal";
import { Members } from "./Members";
import { Packages } from "./Packages";
import { SettingsDialog } from "./Settings";
import { NewTest } from "./NewTest";
import { Peek } from "./Peek";
import { PickPopup } from "./Pick";
import { Rename } from "./Rename";
import { Locations, RecentFiles, SearchEverywhere, StructurePicker } from "./Search";

export function Dialogs() {
  const dialog = useStore((s) => s.dialog);
  switch (dialog?.kind) {
    case "search":
      return <SearchEverywhere scope={dialog.scope} />;
    case "recentFiles":
      return <RecentFiles />;
    case "structure":
      return <StructurePicker />;
    case "locations":
      return <Locations {...dialog} />;
    case "newTest":
      return <NewTest key={dialog.path} path={dialog.path} proposal={dialog.proposal} />;
    case "packages":
      return <Packages initial={dialog.module} />;
    case "settings":
      return <SettingsDialog plugins={dialog.plugins} />;
    case "configurations":
      return <ConfigurationsDialog focus={dialog.focus} add={dialog.add} />;
    case "folder":
      return <FolderDialog title={dialog.title} done={dialog.done} />;
    case "prompt":
      return <Prompt key={dialog.title} {...dialog} />;
    case "confirm":
      return <Confirm title={dialog.title} done={dialog.done} />;
    case "choice":
      return <ChoiceDialog {...dialog} />;
    case "form":
      return <FormDialog key={dialog.title} {...dialog} />;
    case "rename":
      return <Rename key={dialog.start.id} {...dialog} />;
    case "push":
      return <PushDialog key={dialog.repo} root={dialog.repo} />;
    case "clone":
      return <CloneDialog />;
    case "menu":
      return <Menu key={`${dialog.x},${dialog.y}`} x={dialog.x} y={dialog.y} items={dialog.items.map(withShortcut)} onClose={closeMenu} />;
    case "pick":
      return <PickPopup key={keyOf(dialog)} {...dialog} />;
    case "peek":
      return <Peek key={keyOf(dialog)} {...dialog} />;
    case "members":
      return <Members key={keyOf(dialog)} {...dialog} />;
    case "breakpoint":
      return <BreakpointPopover key={dialog.id} {...dialog} />;
    case "breakpoints":
      return <BreakpointsDialog id={dialog.id} />;
    case "attach":
      return <AttachDialog />;
    case "text":
      return <TextDialog {...dialog} />;
    case "source":
      return <SourceDialog key={dialog.source?.id} source={dialog.source} trouble={dialog.trouble} />;
    case "password":
      return <PasswordDialog key={keyOf(dialog)} {...dialog} />;
    case "schemas":
      return <SchemasDialog source={dialog.source} />;
    case "entity":
      return <EntityDialog place={dialog.place} />;
    case "value":
      return <ValueDialog key={keyOf(dialog)} {...dialog} />;
    case "export":
      return <ExportDialog key={keyOf(dialog)} sheet={dialog.sheet} />;
    default:
      return null;
  }
}

const keys = new WeakMap<object, number>();
let lastKey = 0;
/** Another dialog of the same kind starts afresh. */
const keyOf = (dialog: object) => keys.get(dialog) ?? (keys.set(dialog, ++lastKey), lastKey);

const withShortcut = (item: MenuItem): MenuItem => (item.action ? { ...item, hint: shortcut(item.action) } : item);

/** A menu goes before its entry does something, which may open another dialog. */
const closeMenu = () => {
  if (get().dialog?.kind === "menu") closeDialog();
};

function TextDialog({ title, text, language, database, accept }: { title: string; text: string; language?: string; database?: DatabaseKind; accept?: { label: string; run: () => void } }) {
  const t = useT();
  const go = () => {
    closeDialog();
    accept?.run();
  };
  return (
    <Modal
      title={title} wide="extra"
      footer={<><button type="button" className="button" onClick={() => void navigator.clipboard.writeText(text)}><Copy /> {t("text.copy")}</button><button type="button" className={`button ${accept ? "" : "primary"}`} autoFocus={!accept} onClick={closeDialog}>{t("settings.close")}</button>{accept && <button type="button" className="button primary" autoFocus onClick={go}>{accept.label}</button>}</>}
    >
      {language ? <CodeView text={text} name={`text.${language}`} database={database} className="whole-text" /> : <pre className="whole-text mono">{text}</pre>}
    </Modal>
  );
}

function Prompt({ title, value, select, done }: { title: string; value: string; select?: number; done: (value: string) => void }) {
  const t = useT();
  const [text, setText] = useState(value);
  const input = useRef<HTMLInputElement>(null);
  useEffect(() => {
    input.current?.focus();
    input.current?.setSelectionRange(0, select ?? value.length);
  }, [select, value]);
  const accept = () => {
    if (!text.trim()) return;
    closeDialog();
    done(text);
  };
  return (
    <Modal title={title} footer={<><button type="button" className="button" onClick={closeDialog}>{t("prompt.cancel")}</button><button type="button" className="button primary" onClick={accept}>{t("prompt.ok")}</button></>}>
      <input ref={input} className="text" value={text} spellCheck={false} onChange={(e) => setText(e.target.value)} />
    </Modal>
  );
}

function Confirm({ title, done }: { title: string; done: () => void }) {
  const t = useT();
  const accept = () => {
    closeDialog();
    done();
  };
  return <Modal title={title} footer={<><button type="button" className="button" onClick={closeDialog}>{t("prompt.cancel")}</button><button type="button" className="button primary" autoFocus onClick={accept}>{t("prompt.ok")}</button></>}>{null}</Modal>;
}

/** Asks what to do next. Closing it means nothing is done. */
function ChoiceDialog({ title, text, details, choices, done }: { title: string; text?: string; details?: string; choices: Choice[]; done: (id: string) => void }) {
  const t = useT();
  const choose = (id: string) => {
    closeDialog();
    done(id);
  };
  return (
    <Modal
      title={title} wide={choices.length > 1 || details !== undefined}
      footer={<>
        <button type="button" className="button" onClick={closeDialog}>{t("prompt.cancel")}</button>
        {choices.map(({ id, label, look = "" }) => <button key={id} type="button" className={`button ${look}`} autoFocus={look === "primary"} onClick={() => choose(id)}>{label}</button>)}
      </>}
    >
      {text && <p className="dialog-text">{text}</p>}
      {details && <pre className="whole-text mono">{details}</pre>}
    </Modal>
  );
}

function FormDialog({ title, text, fields, accept, done }: { title: string; text?: string; fields: Field[]; accept: string; done: (answers: Answers) => void }) {
  const t = useT();
  const [answers, setAnswers] = useState<Answers>(() => Object.fromEntries(fields.map((field) => [field.name, field.value])));
  const [tried, setTried] = useState(false);
  const first = useRef<HTMLInputElement>(null);
  useEffect(() => {
    first.current?.focus();
    first.current?.select();
  }, []);
  const wrong = (field: Field) => {
    const value = answers[field.name];
    if (typeof value !== "string" || (field.optional && !value.trim())) return null;
    return field.check ? field.check(value) : value.trim() ? null : "";
  };
  const isComplete = fields.every((field) => wrong(field) === null);
  const go = () => {
    setTried(true);
    if (!isComplete) return;
    closeDialog();
    done(answers);
  };
  const change = (name: string, value: string | boolean) => setAnswers((all) => ({ ...all, [name]: value }));
  return (
    <Modal title={title} wide={fields.length > 2} footer={<><button type="button" className="button" onClick={closeDialog}>{t("prompt.cancel")}</button><button type="button" className="button primary" onClick={go}>{accept}</button></>}>
      {text && <p className="dialog-text">{text}</p>}
      {fields.map((field, i) => {
        const value = answers[field.name];
        if (typeof value === "boolean") return <label key={field.name} className="check alone"><input type="checkbox" checked={value} onChange={(e) => change(field.name, e.target.checked)} /> {field.label}</label>;
        const problem = wrong(field);
        // While someone is typing, only what cannot become right is marked.
        const isShown = problem !== null && (tried || (problem !== "" && value !== ""));
        return (
          <label key={field.name} className="form-field">
            <span>{field.label}</span>
            <input
              ref={i === 0 ? first : undefined} className={`text ${isShown ? "wrong" : ""}`} value={value} placeholder={field.hint} spellCheck={false}
              onChange={(e) => change(field.name, e.target.value)}
            />
            {isShown && problem && <small className="bad">{problem}</small>}
          </label>
        );
      })}
    </Modal>
  );
}

/** Chooses a folder where the system's dialog is not available. */
function FolderDialog({ title, done }: { title: string; done: (path: string) => void }) {
  const t = useT();
  const [path, setPath] = useState("");
  const [folders, setFolders] = useState<DirEntry[]>([]);
  const go = async (to: string) => {
    setFolders(await call("folder.list", { path: to }));
    setPath(to);
  };
  useEffect(() => void homeFolder().then(go).catch(report), []);
  const accept = () => {
    closeDialog();
    done(path);
  };
  return (
    <Modal title={title} wide footer={<><button type="button" className="button" onClick={closeDialog}>{t("prompt.cancel")}</button><button type="button" className="button primary" onClick={accept}>{t("app.openThis")}</button></>}>
      <div className="folder-path">
        <IconButton icon={FolderUp} label=".." onClick={() => void go(folderOf(path) || "/").catch(report)} />
        <input
          className="text" value={path} spellCheck={false} onChange={(e) => setPath(e.target.value)}
          onKeyDown={(e) => {
            if (e.key !== "Enter") return;
            e.preventDefault();
            void go(path).catch(report);
          }}
        />
      </div>
      <div className="folder-list">
        {folders.map((f) => (
          <div key={f.path} className="row" onClick={() => void go(f.path).catch(report)}><Folder className="icon tone-folder" /><span className="name">{f.name}</span></div>
        ))}
      </div>
    </Modal>
  );
}

const tidy = (path: string) => path.replace(/^\/Users\/[^/]+|^\/home\/[^/]+|^[A-Za-z]:\\Users\\[^\\]+/, "~");

export const projectName = (path: string) => baseName(path) || path;
export const shortPath = tidy;
export const closeHint = isMac ? "⌘W" : "Ctrl+F4";
