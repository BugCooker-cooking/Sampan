import type { SpringBean } from "../bindings/SpringBean";
import type { SpringProperty } from "../bindings/SpringProperty";
import type { Span } from "../bindings/Span";
import { open } from "../editor/documents";
import { relativePath } from "../host/platform";
import { useT } from "../i18n";
import { ArrowDownLeft, ArrowRight, ArrowUpRight, Copy, Leaf, Lock } from "../icons";
import { report, set, toast, useStore } from "../state";
import { IconButton } from "./common";

const reveal = (path: string, span: Span) => void open({ path, libraryType: null, span }).catch(report);

export function BeanDetails({ bean, beans, select }: { bean: SpringBean; beans: SpringBean[]; select: (target: SpringBean) => void }) {
  const t = useT();
  const index = beans.indexOf(bean);
  const incoming = beans.filter((other) => other.dependencies.some((d) => d.targets.includes(index)));
  const link = (other: SpringBean) => (
    <button type="button" className="spring-bean-link" key={beans.indexOf(other)} onClick={() => select(other)} title={other.ty}>
      <ArrowRight size={13} /><span>{other.name}</span><small>{other.ty}</small>
    </button>
  );
  return <article className="spring-info">
    <h3><Leaf />{bean.name}</h3>
    <div className="spring-annotation">@{bean.stereotype} {bean.primary && <span>{t("spring.primary")}</span>}
      {bean.conditional && <span>{t("spring.conditional")}</span>}</div>
    <button type="button" className="link spring-source" title={t("spring.source")} onClick={() => reveal(bean.path, bean.span)}>
      {bean.owner}{bean.factory && "." + bean.factory + "()"}<ArrowUpRight size={14} />
    </button>
    <h4><ArrowUpRight size={14} />{t("spring.dependencies")} · {bean.dependencies.length}</h4>
    {bean.dependencies.map((dep, i) => (
      <div key={i} className="spring-dependency">
        <button type="button" className="link spring-source" title={t("spring.source")} onClick={() => reveal(bean.path, dep.span)}>
          {dep.ty} {dep.name}<ArrowUpRight size={13} />
        </button>
        <small>{t(`spring.kind.${dep.kind}`)}{dep.qualifier && " · " + dep.qualifier}{dep.optional && " · " + t("spring.optional")}
          {dep.targets.length > 1 && !dep.multiple && " · " + t("spring.candidates")}</small>
        {dep.targets.length ? dep.targets.map((i) => link(beans[i]!)) : <p>{t("spring.unresolvedBean")}</p>}
      </div>
    ))}
    {!bean.dependencies.length && <p>{t("spring.noDependencies")}</p>}
    <h4><ArrowDownLeft size={14} />{t("spring.usedBy")} · {incoming.length}</h4>
    {incoming.length ? incoming.map(link) : <p>{t("spring.noUsers")}</p>}
  </article>;
}

export function PropertyDetails({ property, config }: { property: SpringProperty; config: string | null }) {
  const t = useT();
  const root = useStore((s) => s.project?.root ?? "");
  const value = (v: string | null) => v === null ? <span className="spring-hidden"><Lock size={13} /> {t("spring.concealed")}</span>
    : v ? <code>{v}</code> : <em>{t("spring.noValue")}</em>;
  return <article className="spring-info">
    <h3>{property.name}</h3>
    <div className="spring-effective">{value(property.value)}
      {property.value && <IconButton icon={Copy} label={t("spring.copyValue")} onClick={() => void navigator.clipboard.writeText(property.value!).then(() => toast(t("spring.copied")), report)} />}
    </div>
    {property.unresolved && <span className="warn">{t("spring.unresolved")}</span>}
    <h4>{t("spring.origins")}</h4>
    <ol className="spring-origins">
      {property.sources.map((source, i) => (
        <li key={i}>
          <div className="spring-origin">
            <small>{t(i === 0 ? "spring.effective" : "spring.overridden")}</small>
            {source.path ? <button type="button" className="link spring-source" title={source.path}
              onClick={() => reveal(source.path!, { line: source.line, column: 0, endColumn: 0 })}>
              {relativePath(root, source.path)}:{source.line + 1}<ArrowUpRight size={13} />
            </button> : source.kind === "preview" || !config ? <span>{t(`spring.origin.${source.kind}`)}</span> :
              <button type="button" className="link spring-source" onClick={() => set({ dialog: { kind: "configurations", focus: config } })}>
                {t(`spring.origin.${source.kind}`)}<ArrowUpRight size={13} />
              </button>}
          </div>
          <div>{value(source.value)}</div>
        </li>
      ))}
    </ol>
    <p>{t("spring.local")}</p>
  </article>;
}
