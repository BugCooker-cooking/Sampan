import { useEffect, useMemo, useRef, useState } from "react";
import { Search } from "../icons";
import type { ClassMembers } from "../bindings/ClassMembers";
import type { Generated } from "../bindings/Generated";
import { closeDialog } from "../editor/documents";
import { useT } from "../i18n";
import { optionsFor } from "../memberOptions";
import { KindBadge } from "./common";
import { Modal } from "./Modal";

/** Which fields or methods the new code is for. A constructor may have none. */
export function Members({ what, members, done }: { what: Generated; members: ClassMembers; done: (chosen: string[]) => void }) {
  const t = useT();
  const options = useMemo(() => optionsFor(what, members), [what, members]);
  const [chosen, setChosen] = useState(() => new Set(options.filter((option) => option.on).map((option) => option.id)));
  const [query, setQuery] = useState("");
  const [cursor, setCursor] = useState(0);
  const list = useRef<HTMLDivElement>(null);
  const shown = useMemo(() => options.filter((option) => option.name.toLowerCase().includes(query.trim().toLowerCase())), [options, query]);
  const isMethods = what === "override" || what === "implement";
  useEffect(() => list.current?.focus(), []);
  const canGo = chosen.size > 0 || what === "constructor";

  const toggle = (id: string) =>
    setChosen((now) => {
      const next = new Set(now);
      if (!next.delete(id)) next.add(id);
      return next;
    });
  const accept = () => {
    if (!canGo) return;
    closeDialog();
    // In the order of the class, not of the clicks.
    done(options.filter((option) => chosen.has(option.id)).map((option) => option.id));
  };
  const keyDown = (e: React.KeyboardEvent) => {
    const at = Math.min(cursor, shown.length - 1);
    if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      setCursor(Math.max(0, Math.min(shown.length - 1, at + (e.key === "ArrowDown" ? 1 : -1))));
      list.current?.focus();
    } else if (e.key === " " && e.target === list.current && shown[at]) toggle(shown[at].id);
    else if (e.key === "Enter" && !e.nativeEvent.isComposing) accept();
    else if (e.key === "a" && (e.metaKey || e.ctrlKey) && e.target === list.current) setChosen(new Set(options.map((option) => option.id)));
    else return;
    e.preventDefault();
    e.stopPropagation();
  };

  let lastGroup: string | null = null;
  return (
    <Modal
      title={t(`members.${what}`, { name: members.name })} wide={isMethods}
      footer={
        <>
          <span className="members-all">
            <button type="button" className="link" onClick={() => setChosen(new Set(options.map((option) => option.id)))}>{t("members.all")}</button>
            <button type="button" className="link" onClick={() => setChosen(new Set())}>{t("members.none")}</button>
          </span>
          <button type="button" className="button" onClick={closeDialog}>{t("prompt.cancel")}</button>
          <button type="button" className="button primary" disabled={!canGo} onClick={accept}>{t("prompt.ok")}</button>
        </>
      }
    >
      <div className="members" onKeyDown={keyDown}>
        {options.length > 8 && (
          <label className="members-filter">
            <Search />
            <input className="text" value={query} placeholder={t("members.filter")} spellCheck={false} onChange={(e) => { setQuery(e.target.value); setCursor(0); }} />
          </label>
        )}
        <div ref={list} className="members-list" role="listbox" aria-multiselectable="true" tabIndex={0}>
          {shown.map((option, i) => {
            const header = isMethods && option.group !== lastGroup ? option.group : null;
            lastGroup = option.group;
            return (
              <div key={option.id}>
                {header && <div className="members-group">{header}</div>}
                <label className={`members-row ${i === Math.min(cursor, shown.length - 1) ? "cursor" : ""}`} role="option" aria-selected={chosen.has(option.id)} onMouseDown={() => setCursor(i)}>
                  <input type="checkbox" tabIndex={-1} checked={chosen.has(option.id)} onChange={() => toggle(option.id)} />
                  <KindBadge kind={isMethods ? "method" : "field"} />
                  <span className="mono name">{option.name}</span>
                  <span className="mono type">{option.type}</span>
                  {option.tags.map((tag) => <span key={tag} className="tag">{tag}</span>)}
                </label>
              </div>
            );
          })}
          {shown.length === 0 && <p className="members-empty">{t(options.length === 0 ? "members.empty" : "pick.none")}</p>}
        </div>
        {what === "constructor" && chosen.size === 0 && <p className="members-note">{t("members.noArguments")}</p>}
      </div>
    </Modal>
  );
}
