// Values of a program that has stopped, as a tree.

import { useEffect, useMemo, useRef, useState } from "react";
import { ChevronRight, Equal, Glasses, LoaderCircle, X, Zap } from "lucide-react";
import type { Children } from "../bindings/Children";
import type { Role } from "../bindings/Role";
import type { Variable } from "../bindings/Variable";
import { assign, type At, explainTrouble, isStill, Memory, reportUnlessGone, unfold, watch } from "../debugging";
import { call } from "../host/api";
import { useT } from "../i18n";
import { type MenuItem, set } from "../state";
import { Rows } from "./common";
import { ExpressionField, type Scope } from "./ExpressionField";

export interface Root {
  key: string;
  /** `null` while the answer is on its way. */
  value: Variable | null;
  /** For watches and answers: what was asked. */
  expression?: string;
  /** Only watches can be removed. */
  remove?: () => void;
  change?: (expression: string) => void;
}

interface Row {
  key: string;
  parent: string | null;
  depth: number;
  name: string;
  value: Variable | null;
  root: Root;
  /** What it is a part of. */
  inside: Children | null;
  /** Java code for it, if it can be written. */
  code: string | null;
}

const letters: Partial<Record<Role, string>> = { this: "t", parameter: "p", local: "v", field: "f", static: "s", statics: "S" };

function Icon({ row }: { row: Row }) {
  if (row.depth === 0 && row.root.remove) return <Glasses className="icon tone-blue" size={14} />;
  const role = row.value?.role;
  if (role === "exception") return <Zap className="icon tone-red" size={14} />;
  if (row.depth === 0 && row.root.expression) return <Equal className="icon tone-plain" size={14} />;
  const letter = role && letters[role];
  return letter ? <span className={`badge badge-${role}`}>{letter}</span> : null;
}

/** How a part of a value is written in Java. */
function codeOf(parent: Row, child: Variable): string | null {
  if (child.role === "static") return `${parent.value?.typeName}.${child.name}`;
  if (!parent.code) return null;
  if (child.role === "field") return parent.code === "this" ? child.name : `${parent.code}.${child.name}`;
  if (child.role !== "element") return null;
  if (parent.value?.kind === "array") return `${parent.code}[${child.name}]`;
  return /List/.test(parent.value?.typeName ?? "") ? `${parent.code}.get(${child.name})` : null;
}

/** Children with keys that are the same at the next stop. Names may repeat. */
function keyed(parent: string, list: readonly Variable[]): [string, Variable][] {
  const used = new Set<string>();
  return list.map((child, i) => {
    const name = child.role === "inside" ? "*" : child.role === "more" ? "+" : child.name;
    const key = used.has(name) ? `${name}#${i}` : name;
    used.add(name);
    return [`${parent}/${key}`, child];
  });
}

const said = (v: Variable | null) => (v ? `${v.text}|${v.typeName}|${v.object}|${v.trouble?.code ?? ""}` : "");

export function Values({ roots, at, where, scope = null, fit, empty }: {
  roots: readonly Root[];
  at: At;
  /** The call the values are from, to see what has changed in it. */
  where: string;
  /** Where new values are written. */
  scope?: Scope | null;
  /** As high as its rows, up to this number. */
  fit?: number;
  empty?: React.ReactNode;
}) {
  const t = useT();
  const [open, setOpen] = useState<ReadonlySet<string>>(new Set());
  const [parts, setParts] = useState<Record<string, Variable[]>>({});
  const [selected, setSelected] = useState<string | null>(null);
  const [editing, setEditing] = useState<string | null>(null);
  const memory = useRef(new Memory());

  // At every stop, what was unfolded before is read again.
  useEffect(() => {
    let alive = true;
    const read = async () => {
      const next: Record<string, Variable[]> = {};
      const visit = async (key: string, value: Variable | null): Promise<void> => {
        if (!value?.children || !open.has(key) || !alive || !isStill(at)) return;
        const list = await unfold(at, value.children);
        next[key] = list;
        for (const [childKey, child] of keyed(key, list)) await visit(childKey, child);
      };
      for (const root of roots) await visit(root.key, root.value);
      if (alive && isStill(at)) setParts(next);
    };
    if (open.size > 0) void read().catch(reportUnlessGone);
    return () => {
      alive = false;
    };
    // What is unfolded by hand is read there.
  }, [roots, at.run, at.stop, at.thread, at.frame]);

  const rows = useMemo(() => {
    const list: Row[] = [];
    const add = (row: Row) => {
      list.push(row);
      if (!open.has(row.key)) return;
      for (const [key, child] of keyed(row.key, parts[row.key] ?? [])) {
        const name = child.role === "inside" ? t("debug.fields") : child.name;
        // The group of fields stands for the object itself.
        const code = child.role === "inside" ? row.code : codeOf(row, child);
        add({ key, parent: row.key, depth: row.depth + 1, name, value: child, root: row.root, inside: row.value?.children ?? null, code });
      }
    };
    for (const root of roots) {
      const { value } = root;
      const name = root.expression ?? (value?.role === "exception" ? t("debug.exception") : value?.role === "statics" ? "static" : (value?.name ?? ""));
      const isNamed = value && ["this", "parameter", "local"].includes(value.role);
      add({ key: root.key, parent: null, depth: 0, name, value, root, inside: null, code: root.expression ?? (isNamed ? value.name : null) });
    }
    return list;
  }, [roots, open, parts, t]);

  const changed = useMemo(() => memory.current.changes(at.stop, where, new Map(rows.map((r) => [r.key, said(r.value)]))), [rows, at.stop, where]);

  const toggle = async (row: Row) => {
    const children = row.value?.children;
    if (!children) return;
    if (row.value?.role === "more" && row.parent !== null) {
      const { parent } = row;
      const more = await unfold(at, children);
      setParts((all) => ({ ...all, [parent]: [...(all[parent] ?? []).filter((v) => v !== row.value), ...more] }));
      return;
    }
    const isOpen = open.has(row.key);
    setOpen((all) => {
      const next = new Set(all);
      if (isOpen) next.delete(row.key);
      else next.add(row.key);
      return next;
    });
    if (!isOpen && !parts[row.key]) {
      const list = await unfold(at, children);
      setParts((all) => ({ ...all, [row.key]: list }));
    }
  };

  const canAssign = ({ value, inside, depth, root }: Row) => {
    if (!value) return false;
    if (depth === 0) return !root.expression && ["parameter", "local"].includes(value.role);
    return ["field", "static"].includes(value.role) || (value.role === "element" && inside?.of === "best");
  };

  const showAll = async (row: Row) => {
    if (row.value) set({ dialog: { kind: "text", title: row.name, text: await call("debug.text", { ...at, object: row.value.object }) } });
  };

  const menu = (row: Row, e: React.MouseEvent) => {
    e.preventDefault();
    setSelected(row.key);
    const { value, code, root } = row;
    const items: (MenuItem | false)[] = [
      { label: t("debug.copyValue"), hint: "", run: () => void navigator.clipboard.writeText(value?.text || value?.typeName || "") },
      value?.cut === true && { label: t("debug.showAll"), run: () => void showAll(row).catch(reportUnlessGone) },
      canAssign(row) && { label: t("debug.setValue"), hint: "F2", run: () => setEditing(row.key) },
      root.change !== undefined && row.depth === 0 && { label: t("debug.editWatch"), hint: "F2", run: () => setEditing(row.key) },
      code !== null && !(row.depth === 0 && root.remove) && { label: t("debug.addWatch"), run: () => void watch(code).catch(reportUnlessGone) },
    ];
    set({ dialog: { kind: "menu", x: e.clientX, y: e.clientY, items: items.filter((item) => item !== false) } });
  };

  const index = rows.findIndex((r) => r.key === selected);
  const onKeyDown = (e: React.KeyboardEvent) => {
    if (e.target !== e.currentTarget) return;
    const row = rows[index];
    const isOpen = row && open.has(row.key);
    const move = (by: number) => setSelected(rows[Math.min(rows.length - 1, Math.max(0, index + by))]?.key ?? null);
    if (e.key === "ArrowDown") move(1);
    else if (e.key === "ArrowUp") move(-1);
    else if (row && e.key === "ArrowRight") void (isOpen ? move(1) : toggle(row)?.catch(reportUnlessGone));
    else if (row && e.key === "ArrowLeft" && isOpen) void toggle(row);
    else if (row && e.key === "ArrowLeft" && row.parent !== null) setSelected(row.parent);
    else if (row && e.key === "Enter") void toggle(row).catch(reportUnlessGone);
    else if (row && e.key === "F2" && (canAssign(row) || (row.depth === 0 && row.root.change))) setEditing(row.key);
    else if (row && (e.key === "Delete" || e.key === "Backspace") && row.depth === 0) row.root.remove?.();
    else if (row && e.key === "c" && (e.metaKey || e.ctrlKey)) void navigator.clipboard.writeText(row.value?.text ?? "");
    else return;
    e.preventDefault();
  };

  const accept = async (row: Row, text: string) => {
    if (row.depth === 0 && row.root.change) {
      if (text.trim() && text !== row.root.expression) row.root.change(text.trim());
      return null;
    }
    const trouble = await assign(at, row.depth === 0 ? null : row.inside, row.value?.name ?? "", text);
    return trouble && explainTrouble(trouble);
  };

  return (
    <Rows
      items={rows} selected={index} className="values" style={fit ? { height: 24 * Math.min(rows.length, fit) } : undefined} tabIndex={0} role="tree" onKeyDown={onKeyDown} empty={empty}
      render={(row, _, rowStyle) => (
        <div
          key={row.key} role="treeitem" aria-level={row.depth + 1} className={`row value ${row.key === selected ? "selected" : ""} ${changed.has(row.key) ? "changed" : ""}`}
          style={{ ...rowStyle, paddingLeft: 6 + row.depth * 15 }}
          onClick={() => setSelected(row.key)}
          onDoubleClick={() => (canAssign(row) && !row.value?.children) || (row.depth === 0 && row.root.change) ? setEditing(row.key) : void toggle(row).catch(reportUnlessGone)}
          onContextMenu={(e) => menu(row, e)}
        >
          <span className={`chevron ${open.has(row.key) ? "open" : ""}`} onClick={() => void toggle(row).catch(reportUnlessGone)}>
            {row.value?.children && row.value.role !== "more" && <ChevronRight size={13} />}
          </span>
          {editing === row.key ? (
            <Field
              row={row} scope={scope} label={row.depth === 0 && row.root.change ? null : row.name}
              done={() => setEditing(null)} accept={(text) => accept(row, text)}
            />
          ) : row.value?.role === "more" ? (
            <button type="button" className="more" onClick={() => void toggle(row).catch(reportUnlessGone)}>{t("debug.more", { count: row.value.text })}</button>
          ) : (
            <>
              <Icon row={row} />
              <ValueText name={row.name} value={row.value} />
              {row.value?.cut && <button type="button" className="show-all" onClick={() => void showAll(row).catch(reportUnlessGone)}>{t("debug.showAll")}</button>}
              {row.depth === 0 && row.root.remove && <button type="button" className="row-action remove" aria-label={t("debug.removeWatch")} onClick={row.root.remove}><X size={13} /></button>}
            </>
          )}
        </div>
      )}
    />
  );
}

/** A name and what it stands for: `order = {Order} Order 1`. */
export function ValueText({ name, value }: { name: string; value: Variable | null }) {
  const t = useT();
  if (!value) return <><span className="value-name">{name}</span><LoaderCircle className="spin tone-plain" size={12} /></>;
  const { kind, text, typeName, trouble } = value;
  const isPlain = ["number", "boolean", "null"].includes(kind) || (kind === "text" && typeName !== "");
  const isGroup = value.role === "inside" || value.role === "statics";
  return (
    <>
      <span className="value-name">{name}</span>
      {!isGroup && kind !== "void" && <span className="value-is">=</span>}
      {value.role === "statics" && <span className="value-type">{typeName}</span>}
      {!isPlain && !isGroup && typeName && kind !== "void" && <span className="value-type">{typeName}</span>}
      {kind === "void" ? <span className="value-type">{t("debug.noResult")}</span> : text && <span className={`value-text kind-${kind}`}>{text}</span>}
      {trouble && <span className="value-trouble">{explainTrouble(trouble)}</span>}
    </>
  );
}

function Field({ row, scope, label, accept, done }: {
  row: Row;
  scope: Scope | null;
  label: string | null;
  accept: (text: string) => Promise<string | null>;
  done: () => void;
}) {
  const t = useT();
  const value = label === null ? (row.root.expression ?? "") : row.value?.kind === "object" || row.value?.kind === "enum" ? "" : (row.value?.text ?? "");
  const [trouble, setTrouble] = useState<string | null>(null);
  const isOver = useRef(false);
  const finish = async (text: string | null) => {
    if (isOver.current) return;
    isOver.current = true;
    const refused = text?.trim() ? await accept(text).catch((e: unknown) => void reportUnlessGone(e)) : null;
    if (!refused) return done();
    isOver.current = false;
    setTrouble(refused);
  };
  return (
    <span className="value-field">
      {label !== null && <><span className="value-name">{label}</span><span className="value-is">=</span></>}
      <ExpressionField
        autoFocus value={value} scope={scope} label={label ?? t("debug.editWatch")} onChange={() => setTrouble(null)}
        onEnter={(text) => void finish(text)} onEscape={() => void finish(null)} onBlur={() => void finish(null)}
      />
      {trouble && <span className="value-trouble">{trouble}</span>}
    </span>
  );
}
