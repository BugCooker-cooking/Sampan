// The dialogs of the databases: where one is and how to get in, which of its
// schemas are shown, and a class for a table.

import { Box, ChevronDown, ChevronRight, CircleAlert, CircleCheck, Download, Key, PageSearch, Plus, Spinner, TriangleAlert, X } from "../icons";
import { type ReactNode, useEffect, useMemo, useRef, useState } from "react";
import type { DatabaseAddress } from "../bindings/DatabaseAddress";
import type { DatabaseKind } from "../bindings/DatabaseKind";
import type { DatabaseSource } from "../bindings/DatabaseSource";
import type { DriverStatus } from "../bindings/DriverStatus";
import type { EntityDefaults } from "../bindings/EntityDefaults";
import type { EntityDraft } from "../bindings/EntityDraft";
import type { EntityMapping } from "../bindings/EntityMapping";
import type { EntityStyle } from "../bindings/EntityStyle";
import type { SourceDraft } from "../bindings/SourceDraft";
import { chooseSchemas, colours, downloadDriver, draftOf, isFile, kinds, openSource, productOf, saveSource, useDatabase } from "../database";
import { closeDialog, open } from "../editor/documents";
import { call, inDesktopApp } from "../host/api";
import { baseName, isMac, pickFile, relativePath } from "../host/platform";
import { explain, useT } from "../i18n";
import { projectId, report, type TablePlace, useStore } from "../state";
import { CodeView } from "./CodeView";
import { IconButton } from "./common";
import { Modal, Segments } from "./Modal";

const emptyAddress: DatabaseAddress = { kind: "mysql", host: "localhost", port: null, database: "", options: "" };

/** What nearly everybody needs who connects to MySQL on their own computer. */
const usualOptions: Partial<Record<DatabaseKind, string>> = { mysql: "?useSSL=false&allowPublicKeyRetrieval=true" };

const addressOf = (kind: DatabaseKind): DatabaseAddress => ({ ...emptyAddress, kind, host: isFile(kind) ? "" : "localhost", options: usualOptions[kind] ?? "" });

const newDraft: SourceDraft = { id: "", name: "", url: "", user: "", password: null, keepPassword: false, driver: "", jars: [], readOnly: false, color: "", properties: {} };

/** `name=value` in each line. */
const written = (properties: SourceDraft["properties"]) => Object.entries(properties).map(([name, value]) => `${name}=${value}`).join("\n");
const readProperties = (text: string): SourceDraft["properties"] =>
  Object.fromEntries(text.split("\n").map((line) => [line.split("=")[0]?.trim() ?? "", line.slice(line.indexOf("=") + 1).trim()] as const).filter(([name, value]) => name && value !== name));

type Tried = { state: "trying" } | { state: "good"; text: string } | { state: "bad"; text: string } | null;

function Row({ label, top, children }: { label: string; top?: boolean; children: ReactNode }) {
  return <div className={`form-row ${top ? "top" : ""}`}><span>{label}</span><div className="db-field">{children}</div></div>;
}

/** Changes where a database is and how to get in, or describes a new one. */
export function SourceDialog({ source, trouble }: { source: DatabaseSource | null; trouble?: string }) {
  const t = useT();
  const keepsPasswords = useDatabase((s) => s.list?.keepsPasswords ?? false);
  const [address, setAddress] = useState<DatabaseAddress>(source?.address ?? addressOf("mysql"));
  const [draft, setDraft] = useState<SourceDraft>(source ? draftOf(source) : newDraft);
  const [properties, setProperties] = useState(written(draft.properties));
  const [typedPort, setTypedPort] = useState(address.port === null ? "" : String(address.port));
  const [standardDriver, setStandardDriver] = useState("");
  const [driver, setDriver] = useState<DriverStatus | null>(null);
  const [tried, setTried] = useState<Tried>(trouble ? { state: "bad", text: trouble } : null);
  const [isBusy, setIsBusy] = useState(false);
  const [showsMore, setShowsMore] = useState(draft.jars.length > 0 || properties !== "" || source?.kind === "other");
  const download = useStore((s) => s.download);
  const turn = useRef(0);
  const { kind } = address;
  const change = (patch: Partial<SourceDraft>) => {
    setDraft((d) => ({ ...d, ...patch }));
    setTried(null);
  };

  /** The address is there twice, in one piece and in parts, and both say the same. */
  const changeAddress = async (next: Partial<DatabaseAddress>) => {
    const whole = { ...address, ...next };
    setAddress(whole);
    setTried(null);
    if (whole.kind === "other") return;
    const now = ++turn.current;
    const parts = await call("database.address", { project: projectId(), address: whole });
    if (now !== turn.current) return;
    setDraft((d) => ({ ...d, url: parts.url }));
    setStandardDriver(parts.driver);
  };
  const changeUrl = async (url: string) => {
    change({ url });
    const now = ++turn.current;
    const parts = await call("database.address", { project: projectId(), url });
    if (now !== turn.current) return;
    setAddress(parts.address);
    setTypedPort(parts.address.port === null ? "" : String(parts.address.port));
    setStandardDriver(parts.driver);
  };
  useEffect(() => void (source ? changeUrl(source.url) : changeAddress({})).catch(report), []);
  useEffect(() => {
    if (trouble) setTried({ state: "bad", text: trouble });
  }, [trouble]);

  const full = (): SourceDraft => ({ ...draft, properties: readProperties(properties), driver: draft.driver === standardDriver ? "" : draft.driver });
  // Looked for again whenever something changes that can lead to another one.
  // Of the address, that is the beginning. It follows the kind a moment later.
  const jars = draft.jars.join("\n");
  const product = /^jdbc:(p6spy:)?[^:]*/.exec(draft.url)?.[0] ?? "";
  const findDriver = () => call("database.driver", { project: projectId(), draft: full() });
  useEffect(() => {
    if (!draft.url && kind !== "other") return;
    let isOver = false;
    const timer = setTimeout(() => void findDriver().catch(() => null).then((found) => !isOver && setDriver(found)), 120);
    return () => {
      isOver = true;
      clearTimeout(timer);
    };
  }, [kind, product, jars, draft.driver, draft.url === ""]);

  const test = async () => {
    setTried({ state: "trying" });
    try {
      const { product, version, driver: name, driverVersion } = await call("database.test", { project: projectId(), draft: full() });
      setTried({ state: "good", text: t("database.testGood", { product: `${product} ${version}`, driver: `${name} ${driverVersion}` }) });
    } catch (e) {
      setTried({ state: "bad", text: explain(e) });
    }
  };
  const save = async (then: boolean) => {
    setIsBusy(true);
    try {
      const id = await saveSource(full());
      if (!id) return;
      closeDialog();
      if (then) await openSource(id);
    } finally {
      setIsBusy(false);
    }
  };
  const getDriver = async () => {
    setIsBusy(true);
    try {
      await downloadDriver(kind);
      setDriver(await findDriver());
    } finally {
      setIsBusy(false);
    }
  };
  const addJar = async () => {
    const picked = await pickFile(t("database.pickJar"), ["jar"]);
    if (picked && !draft.jars.includes(picked)) change({ jars: [...draft.jars, picked] });
  };
  const pickDatabase = async () => {
    const picked = await pickFile(t("database.file"), kind === "sqlite" ? ["db", "sqlite", "sqlite3", "db3"] : ["db", "script"]);
    // H2 adds the end of the name by itself.
    if (picked) await changeAddress({ database: picked.replace(/\.(mv|h2)\.db$|\.script$/, "") });
  };

  const canBeFile = isFile(kind);
  const isServer = !canBeFile || address.host !== "";
  const passwordHint = source && ({ configured: t("database.passwordConfigured"), encrypted: t("database.passwordEncrypted"), kept: t("database.passwordKept"), typed: t("database.passwordTyped"), unknown: "" })[source.password];
  const percent = download?.total ? ` ${Math.round((100 * download.received) / download.total)}%` : "";
  const canSave = draft.url.trim() !== "" && !isBusy;
  const databaseLabel = t(!isServer ? "database.file" : kind === "dameng" ? "database.schema" : kind === "oracle" ? "database.service" : "database.database");
  const text = (label: string, value: string, onChange: (value: string) => void, more: { placeholder?: string; className?: string } = {}) => (
    <input className={`text ${more.className ?? ""}`} aria-label={label} value={value} placeholder={more.placeholder} spellCheck={false} onChange={(e) => onChange(e.target.value)} />
  );

  return (
    <Modal
      title={source ? t("database.editTitle", { name: source.name }) : t("database.addTitle")} wide
      footer={<>
        <button type="button" className="button db-test" disabled={!draft.url.trim() || tried?.state === "trying"} onClick={() => void test()}>{tried?.state === "trying" && <Spinner className="spin" />} {t("database.test")}</button>
        <button type="button" className="button" onClick={closeDialog}>{t("prompt.cancel")}</button>
        <button type="button" className="button" disabled={!canSave} onClick={() => void save(false).catch(report)}>{t("database.save")}</button>
        <button type="button" className="button primary" disabled={!canSave} onClick={() => void save(true).catch(report)}>{t("database.saveAndConnect")}</button>
      </>}
    >
      <div className="db-form">
        {source?.origin && <p className="db-origin">{t(source.isChanged ? "database.originChanged" : "database.origin", { file: baseName(source.origin.path), key: source.origin.key })}</p>}
        {source && source.missing.length > 0 && <p className="reason"><TriangleAlert /><span>{t("error.noValue", { message: source.missing.join(", ") })}</span></p>}
        <Row label={t("database.kind")}>
          <select
            className="text" aria-label={t("database.kind")} value={kind} onChange={(e) => {
              const next = e.target.value as DatabaseKind;
              if (next === kind) return;
              const start = addressOf(next);
              setTypedPort("");
              // What was chosen for another database does not fit this one.
              change({ driver: "", jars: [] });
              setDriver(null);
              // The name of a file is no name for a database, and the other way round.
              void changeAddress({ ...start, host: isFile(next) ? "" : address.host || start.host, database: isFile(next) === canBeFile ? address.database : "" }).catch(report);
            }}
          >
            {kinds.map((k) => <option key={k} value={k}>{productOf(k)}</option>)}
          </select>
          <span className="db-colours" role="radiogroup" aria-label={t("database.color")}>
            {["", ...colours].map((color) => (
              <button
                key={color} type="button" role="radio" aria-checked={draft.color === color} className={`db-colour ${color ? `tint-${color}` : ""}`}
                title={color ? t(`database.color.${color as (typeof colours)[number]}`) : t("database.color.none")} onClick={() => change({ color })}
              />
            ))}
          </span>
        </Row>
        {canBeFile && kind !== "sqlite" && (
          <Row label={t("database.place")}>
            <Segments
              label={t("database.place")} value={isServer ? "server" : "file"} choices={[["file", t("database.inFile")], ["server", t("database.onServer")]]}
              onChange={(place) => void changeAddress({ host: place === "server" ? "localhost" : "", database: "" }).catch(report)}
            />
          </Row>
        )}
        {kind !== "other" && isServer && (
          <Row label={t("database.host")}>
            {text(t("database.host"), address.host, (host) => void changeAddress({ host }).catch(report), { placeholder: "localhost" })}
            <label className="db-port"><span>{t("database.port")}</span>{text(t("database.port"), typedPort, (port) => {
              const digits = port.replace(/\D/g, "").slice(0, 5);
              setTypedPort(digits);
              void changeAddress({ port: digits ? Math.min(65535, Number(digits)) : null }).catch(report);
            }, { placeholder: t("database.usualPort") })}</label>
          </Row>
        )}
        {kind !== "other" && (
          <Row label={databaseLabel}>
            {text(databaseLabel, address.database, (database) => void changeAddress({ database }).catch(report), { placeholder: isServer ? "" : t("database.filePath") })}
            {!isServer && inDesktopApp && <IconButton icon={PageSearch} label={t("settings.chooseFile")} onClick={() => void pickDatabase().catch(report)} />}
          </Row>
        )}
        {kind !== "sqlite" && (
          <>
            <Row label={t("database.user")}>{text(t("database.user"), draft.user, (user) => change({ user }))}</Row>
            <Row label={t("database.password")}>
              <input
                className="text" type="password" autoComplete="off" aria-label={t("database.password")} value={draft.password ?? ""} placeholder={passwordHint || ""}
                onChange={(e) => change({ password: e.target.value || null })}
              />
              {keepsPasswords && <label className="check db-keep" title={t(isMac ? "database.keepMac" : "database.keepWindows")}><input type="checkbox" checked={draft.keepPassword} onChange={(e) => change({ keepPassword: e.target.checked })} /> {t("database.keep")}</label>}
            </Row>
          </>
        )}
        <Row label={t("database.address")}>
          <input className="text mono" aria-label={t("database.address")} value={draft.url} placeholder="jdbc:" spellCheck={false} onChange={(e) => void changeUrl(e.target.value).catch(report)} />
        </Row>
        <Row label={t("database.name")}>{text(t("database.name"), draft.name, (name) => change({ name }), { placeholder: t("database.nameHint") })}</Row>
        <Row label={t("database.driver")}>
          <div className="db-driver">
            {driver?.driver ? (
              <><Box className="icon tone-orange" /><span className="db-jar" title={driver.driver.jars.join("\n")}>{driver.driver.name}</span><span className="faint">{t(`database.driver.${driver.driver.origin}`)}</span></>
            ) : driver && (
              <>
                <CircleAlert className="icon tone-yellow" /><span className="warn">{t("database.driverMissing")}</span>
                {driver.download && <button type="button" className="button small" title={t("database.fromCentral")} disabled={isBusy} onClick={() => void getDriver().catch(report)}>{isBusy ? <Spinner className="spin" size={14} /> : <Download size={14} />} {driver.download}{isBusy && percent}</button>}
              </>
            )}
            {inDesktopApp && <button type="button" className="link" onClick={() => void addJar().catch(report)}>{t("database.pickJar")}</button>}
          </div>
        </Row>
        <div className="form-row"><span /><label className="check"><input type="checkbox" checked={draft.readOnly} onChange={(e) => change({ readOnly: e.target.checked })} /> {t("database.readOnlyHint")}</label></div>
        <button type="button" className="db-more" aria-expanded={showsMore} onClick={() => setShowsMore(!showsMore)}>{showsMore ? <ChevronDown /> : <ChevronRight />} {t("database.more")}</button>
        {showsMore && (
          <>
            <Row label={t("database.driverClass")}>{text(t("database.driverClass"), draft.driver, (driver) => change({ driver }), { placeholder: standardDriver, className: "mono" })}</Row>
            <Row label={t("database.jars")} top>
              <div className="db-jars">
                {draft.jars.map((jar) => <span key={jar} title={jar}><span>{baseName(jar)}</span><button type="button" aria-label={t("database.removeJar")} onClick={() => change({ jars: draft.jars.filter((j) => j !== jar) })}><X size={14} /></button></span>)}
                {inDesktopApp ? <button type="button" className="button small" onClick={() => void addJar().catch(report)}><Plus size={14} /> {t("database.addJar")}</button>
                  : <JarField onAdd={(jar) => change({ jars: [...draft.jars, jar] })} />}
              </div>
            </Row>
            <Row label={t("database.properties")} top>
              <textarea className="text mono" aria-label={t("database.properties")} rows={3} value={properties} placeholder={"characterEncoding=UTF-8"} spellCheck={false} onChange={(e) => { setProperties(e.target.value); setTried(null); }} />
            </Row>
          </>
        )}
        {tried?.state === "good" && <p className="reason good"><CircleCheck /><span>{tried.text}</span></p>}
        {tried?.state === "bad" && <p className="reason bad"><CircleAlert /><span>{tried.text}</span></p>}
      </div>
    </Modal>
  );
}

/** In a browser there is no dialog for files, so their path is typed. */
function JarField({ onAdd }: { onAdd: (jar: string) => void }) {
  const t = useT();
  const [path, setPath] = useState("");
  const add = () => {
    if (!path.trim()) return;
    onAdd(path.trim());
    setPath("");
  };
  return <input className="text mono" aria-label={t("database.addJar")} value={path} placeholder={t("database.jarPath")} spellCheck={false} onChange={(e) => setPath(e.target.value)} onBlur={add} onKeyDown={(e) => e.key === "Enter" && (e.preventDefault(), add())} />;
}

/** Asks for the password of a database. */
export function PasswordDialog({ source, trouble, done }: { source: DatabaseSource; trouble: string; done: (answer: { password: string; keep: boolean }) => void }) {
  const t = useT();
  const keepsPasswords = useDatabase((s) => s.list?.keepsPasswords ?? false);
  const [password, setPassword] = useState("");
  const [keep, setKeep] = useState(source.password === "kept");
  const accept = () => {
    closeDialog();
    done({ password, keep });
  };
  return (
    <Modal
      title={t("database.passwordTitle", { name: source.name })}
      footer={<>
        {keepsPasswords && <label className="check" title={t(isMac ? "database.keepMac" : "database.keepWindows")}><input type="checkbox" checked={keep} onChange={(e) => setKeep(e.target.checked)} /> {t("database.keep")}</label>}
        <button type="button" className="button" onClick={closeDialog}>{t("prompt.cancel")}</button>
        <button type="button" className="button primary" onClick={accept}>{t("database.connect")}</button>
      </>}
    >
      {trouble && <p className="reason bad"><CircleAlert /><span>{trouble}</span></p>}
      <label className="db-password"><span><Key /> {source.user || t("database.noUser")}@{source.address.host || source.name}</span>
        <input className="text" type="password" autoComplete="off" autoFocus aria-label={t("database.password")} value={password} onChange={(e) => setPassword(e.target.value)} />
      </label>
    </Modal>
  );
}

/** Which schemas of a database are in the tree. */
export function SchemasDialog({ source }: { source: DatabaseSource }) {
  const t = useT();
  const schemas = useDatabase((s) => s.inside[source.id]?.schemas) ?? [];
  const [chosen, setChosen] = useState<ReadonlySet<string>>(() => new Set(schemas.filter((s) => s.isShown).map((s) => s.name)));
  const [filter, setFilter] = useState("");
  const found = schemas.filter((s) => s.name && s.name.toLowerCase().includes(filter.trim().toLowerCase()));
  const order = [...found.filter((s) => !s.isSystem), ...found.filter((s) => s.isSystem)];
  const toggle = (name: string) => setChosen((all) => {
    const next = new Set(all);
    if (!next.delete(name)) next.add(name);
    return next;
  });
  const accept = () => {
    closeDialog();
    void chooseSchemas(source.id, [...chosen]).catch(report);
  };
  const own = found.filter((s) => !s.isSystem).map((s) => s.name);
  const hasAll = own.length > 0 && own.every((name) => chosen.has(name));
  return (
    <Modal
      title={t("database.schemasTitle", { name: source.name })}
      footer={<>
        <button type="button" className="link members-all" onClick={() => setChosen(hasAll ? new Set() : new Set([...chosen, ...own]))}>{t(hasAll ? "database.chooseNone" : "database.chooseAll")}</button>
        <button type="button" className="button" onClick={closeDialog}>{t("prompt.cancel")}</button>
        <button type="button" className="button primary" disabled={chosen.size === 0} onClick={accept}>{t("prompt.ok")}</button>
      </>}
    >
      <input className="text" autoFocus aria-label={t("database.filterSchemas")} placeholder={t("database.filterSchemas")} value={filter} spellCheck={false} onChange={(e) => setFilter(e.target.value)} />
      <div className="db-schemas">
        {order.map((s) => (
          <label key={s.name} className={s.isSystem ? "faint" : ""}><input type="checkbox" checked={chosen.has(s.name)} onChange={() => toggle(s.name)} /> <span>{s.name}</span>{s.isHome && <span className="tag good">{t("database.home")}</span>}</label>
        ))}
      </div>
    </Modal>
  );
}

const mappings: readonly EntityMapping[] = ["mybatisPlus", "jakarta", "javax", "none"];

/** Writes a class for the rows of a table into the project. */
export function EntityDialog({ place }: { place: TablePlace }) {
  const t = useT();
  const root = useStore((s) => s.project?.root ?? "");
  const [defaults, setDefaults] = useState<EntityDefaults | null>(null);
  const [style, setStyle] = useState<EntityStyle | null>(null);
  const [folder, setFolder] = useState("");
  const [draft, setDraft] = useState<EntityDraft | null>(null);
  const [trouble, setTrouble] = useState("");
  const { source, schema, name } = place;
  useEffect(() => {
    void call("database.entityDefaults", { project: projectId(), source, table: name }).then((found) => {
      setDefaults(found);
      setStyle(found.style);
      setFolder(found.folder);
    }, (e) => setTrouble(explain(e)));
  }, [source, name]);
  useEffect(() => {
    if (!style || !folder) return;
    let isNow = true;
    void call("database.entity", { project: projectId(), source, schema, table: name, style, folder }).then((next) => {
      if (!isNow) return;
      setDraft(next);
      setTrouble("");
    }, (e) => isNow && setTrouble(explain(e)));
    return () => void (isNow = false);
  }, [source, schema, name, style, folder]);
  const packages = useMemo(() => defaults?.folders.find((f) => f.path === folder)?.packages ?? [], [defaults, folder]);
  const change = (patch: Partial<EntityStyle>) => setStyle((s) => s && { ...s, ...patch });
  const accept = async () => {
    if (!draft) return;
    await call("fs.create", { project: projectId(), path: draft.path, what: "file", text: draft.text });
    closeDialog();
    await open({ path: draft.path, libraryType: null });
  };
  const names: Record<EntityMapping, string> = { mybatisPlus: "MyBatis-Plus", jakarta: "JPA (jakarta)", javax: "JPA (javax)", none: t("database.noMapping") };
  const isGood = draft !== null && !draft.exists && !trouble && style !== null && style.name !== "";
  return (
    <Modal
      title={t("database.entityTitle", { name })} wide="extra"
      footer={<><button type="button" className="button" onClick={closeDialog}>{t("prompt.cancel")}</button><button type="button" className="button primary" disabled={!isGood} onClick={() => void accept().catch(report)}>{t("database.create")}</button></>}
    >
      {style && (
        <div className="db-entity">
          <div>
            <label className="form-field"><span>{t("database.className")}</span><input className="text mono" autoFocus value={style.name} spellCheck={false} onChange={(e) => change({ name: e.target.value.trim() })} /></label>
            <label className="form-field"><span>{t("database.package")}</span>
              <input className="text mono" list="packages" value={style.package} spellCheck={false} onChange={(e) => change({ package: e.target.value.trim() })} />
              <datalist id="packages">{packages.filter(Boolean).map((p) => <option key={p} value={p} />)}</datalist>
            </label>
            {(defaults?.folders.length ?? 0) > 1 && (
              <label className="form-field"><span>{t("database.folder")}</span>
                <select className="text" value={folder} onChange={(e) => setFolder(e.target.value)}>{defaults?.folders.map((f) => <option key={f.path} value={f.path}>{f.name}</option>)}</select>
              </label>
            )}
            <label className="form-field"><span>{t("database.mapping")}</span>
              <select className="text" value={style.mapping} onChange={(e) => change({ mapping: e.target.value as EntityMapping })}>{mappings.map((m) => <option key={m} value={m}>{names[m]}</option>)}</select>
            </label>
            <label className="check"><input type="checkbox" checked={style.lombok} onChange={(e) => change({ lombok: e.target.checked })} /> {t("database.lombok")}</label>
          </div>
          <div className="db-code">
            {draft && <div className="db-path" title={draft.path}>{relativePath(root, draft.path)}{draft.exists && <span className="bad">{t("database.fileExists")}</span>}</div>}
            <CodeView text={draft?.text ?? ""} name="Entity.java" />
          </div>
        </div>
      )}
      {trouble && <p className="reason bad"><CircleAlert /><span>{trouble}</span></p>}
    </Modal>
  );
}
