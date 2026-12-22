import { useEffect, useMemo, useRef, useState } from "react";
import type { SpringRequest } from "../bindings/SpringRequest";
import type { SpringResponse } from "../bindings/SpringResponse";
import type { SpringRoute } from "../bindings/SpringRoute";
import { call } from "../host/api";
import { explain, useT } from "../i18n";
import { Copy, Eraser, Send, Spinner } from "../icons";
import { canBody, isSensitive, localUrl, methods, prepare, prettyResponse, privateFields, requestFields, requestOrigin } from "../springHttp";
import { ask, projectId, report, toast } from "../state";
import { IconButton } from "./common";
import { Segments } from "./Modal";

type RequestPage = "params" | "headers" | "body";

// Only a few unfinished forms, scoped to this tool tab. Nothing is written
// to disk and responses are never cached.
export type RequestDrafts = Map<string, { draft: Omit<SpringRequest, "confirmed">; values: string[]; page: RequestPage }>;

export default function SpringHttp({ route, url, id, drafts }: { route?: SpringRoute; url?: string; id: string; drafts: RequestDrafts }) {
  const t = useT();
  const inputs = useMemo(() => requestFields(route), [route]);
  const body = route?.inputs.find((p) => p.kind === "body");
  const site = url ?? localUrl();
  const endpoint = route ? site.replace(/\/+$/, "") + route.url : site;
  const method = route?.method && route.method !== "ANY" ? route.method : "GET";
  const initial = () => ({
    method, url: endpoint, body: "",
    headers: route?.consumes ? "Content-Type: " + route.consumes : body ? "Content-Type: application/json" : "",
  });
  const [draft, edit] = useState(() => drafts.get(id)?.draft ?? initial());
  const [values, fill] = useState<string[]>(() => drafts.get(id)?.values ?? []);
  const origin = useRef(requestOrigin(draft.url));
  const sensitive = useMemo(() => privateFields(draft, inputs, values), [draft, inputs, values]);
  const first = inputs.length ? "params" : body ? "body" : "headers";
  const [page, show] = useState<RequestPage>(() => drafts.get(id)?.page ?? first);
  useEffect(() => {
    drafts.delete(id);
    if (sensitive || draft.url.length + draft.body.length + draft.headers.length + values.join("").length > 256 * 1024) return;
    if (drafts.size >= 6) drafts.delete(drafts.keys().next().value!);
    drafts.set(id, { draft, values, page });
  }, [drafts, id, draft, values, page, sensitive]);
  const [pending, busy] = useState(false);
  const [problem, fail] = useState("");
  const [response, receive] = useState<SpringResponse>();
  const [formatted, format] = useState(true);
  const [output, switchOutput] = useState<"body" | "headers">("body");
  const prepared = useMemo(() => prepare(draft, inputs, values), [draft, inputs, values]);
  // An external refresh can replace a controller while its prompt is open.
  const currentRequest = useRef<typeof prepared | undefined>(prepared);
  useEffect(() => {
    currentRequest.current = prepared;
    return () => { currentRequest.current = undefined; };
  }, [prepared]);
  const choices: [RequestPage, string][] = [];
  if (inputs.length) choices.push(["params", t("spring.params") + " · " + inputs.length]);
  choices.push(["headers", t("spring.headers")]);
  if (canBody(draft.method)) choices.push(["body", t("spring.body") + (body?.required ? " *" : "")]);
  const current = choices.some(([name]) => name === page) ? page : choices[0]![0];
  const send = async () => {
    if (pending) return;
    if ("error" in prepared) {
      if (prepared.error === "required") show("params");
      return fail(t(prepared.error === "required" ? "spring.required" : `spring.httpError.${prepared.error}`));
    }
    if (body?.required && canBody(draft.method) && !draft.body.trim()) {
      show("body");
      return fail(t("spring.required"));
    }
    const { request, confirm } = prepared;
    const project = projectId();
    if (confirm) {
      const answer = await ask<string>((done) => ({
        kind: "choice", done, title: t("spring.confirm", { method: request.method }),
        text: t(canBody(request.method) ? "spring.confirmWrite" : "spring.confirmRemote"),
        details: sensitive ? new URL(request.url).origin + "/…" : request.url, choices: [{ id: "send", label: t("spring.send"), look: canBody(request.method) ? "danger" : "primary" }],
      }));
      if (answer !== "send" || project !== projectId() || currentRequest.current !== prepared) return;
    }
    busy(true);
    receive(undefined);
    fail("");
    switchOutput("body");
    try {
      const result = await call("spring.request", { project, request: { ...request, confirmed: confirm } });
      if (project === projectId()) receive(result);
    } catch (e) {
      fail(explain(e));
    } finally {
      busy(false);
    }
  };
  const clear = () => {
    origin.current = requestOrigin(endpoint);
    edit(initial()); fill([]); receive(undefined); fail(""); show(first);
  };
  const change = (key: keyof typeof draft, value: string) => {
    const next = { ...draft, [key]: value };
    const target = key === "url" ? requestOrigin(value) : undefined;
    // Compare with the last valid origin. Clearing the URL while typing must
    // not leave credentials around for the next service, even on localhost.
    if (target && target !== origin.current) {
      origin.current = target;
      next.headers = initial().headers;
      const fields = values.map((v, i) => inputs[i]?.kind === "header" || isSensitive(inputs[i]?.name ?? "") ? "" : v);
      if (next.headers !== draft.headers || fields.some((v, i) => v !== values[i])) toast(t("spring.originChanged"));
      fill(fields);
    }
    edit(next); fail(""); receive(undefined);
  };
  const result = response?.result;
  const pretty = useMemo(() => result?.kind === "received" && !result.truncated ? prettyResponse(result.body) : undefined, [result]);
  const outputText = result?.kind === "received" && (output === "body" && formatted && pretty ? pretty : result[output]);
  const urlPreview = "request" in prepared && !sensitive &&
    prepared.request.url !== draft.url && prepared.request.url;
  return <div className="spring-http">
    <div className="spring-request">
      <select className="text" aria-label={t("spring.verb")} disabled={pending} value={draft.method}
        onChange={(e) => change("method", e.target.value)}>
        {!methods.includes(method) && <option value={method}>{method}</option>}
        {methods.map((m) => <option key={m}>{m}</option>)}
      </select>
      <input type="text" autoComplete="off" spellCheck={false} className="text spring-url" disabled={pending} value={draft.url}
        aria-label={t("spring.address")} onChange={(e) => change("url", e.target.value)} />
      <button className="button primary spring-send" type="button" disabled={pending} onClick={() => void send().catch(report)}>
        {pending ? <Spinner className="spin" /> : <Send />}{t("spring.send")}
      </button>
      <IconButton icon={Eraser} label={t("spring.httpClear")} disabled={pending} onClick={clear} />
    </div>
    {urlPreview && <code className="spring-preview" title={t("spring.requestPreview")}>{urlPreview}</code>}
    <div className="spring-request-tabs">
      <Segments label={t("spring.http")} choices={choices} value={current} onChange={show} />
      {body && current === "body" && <small>{body.ty} {body.name}</small>}
    </div>
    {current === "params" ? <div className="spring-params">
      {inputs.map((input, index) =>
        <label key={index}>
          <small>{t(`spring.field.${input.kind}`)}</small>
          <span title={input.name}>{input.name}{input.required && " *"}</span>
          <input className="text" type={isSensitive(input.name) ? "password" : "text"} autoComplete="off"
            value={values[index] ?? ""} placeholder={input.defaultValue ?? input.ty} disabled={pending}
            aria-label={input.name} onChange={(e) => {
              const next = [...values]; next[index] = e.target.value;
              fill(next); fail(""); receive(undefined);
            }} />
        </label>)}
    </div> :
      <textarea key={current} aria-label={t(current === "headers" ? "spring.headers" : "spring.body")}
        className="text spring-payload" autoComplete="off" spellCheck={false} disabled={pending}
        value={draft[current]} onChange={(e) => change(current, e.target.value)}
        placeholder={current === "headers" ? t("spring.headerHint") : body?.ty} />}
    <div className="spring-response">
      <div className="spring-response-tabs">
        <Segments label={t("spring.output")} value={output} onChange={switchOutput}
          choices={[["body", t("spring.response")], ["headers", t("spring.responseHeaders")]]} />
        {result?.kind === "received" && <strong className={result.status >= 400 ? "bad" : result.status >= 300 ? "warn" : "tone-green"}>HTTP {result.status}</strong>}
        {response && <small>{t("spring.elapsed", { time: response.elapsedMs })}</small>}
        <span className="space" />
        {output === "body" && pretty && <button type="button" className="link" onClick={() => format(!formatted)}>{t(formatted ? "spring.raw" : "spring.pretty")}</button>}
        {outputText && <IconButton icon={Copy} label={t("text.copy")}
          onClick={() => void navigator.clipboard.writeText(outputText).then(() => toast(t("spring.copied")), report)} />}
      </div>
      {problem || result?.kind === "failed" ? <p className="bad" role="alert">{problem || (result?.kind === "failed" && t(`spring.httpError.${result.reason}`))}</p>
        : result?.kind === "received" ? <>
          {result.truncated && <p className="warn">{t("spring.truncated")}</p>}
          {output === "body" && result.binary ? <p>{t("spring.binary")}</p> :
            outputText ? <pre tabIndex={0}>{outputText}</pre> : <p>{t("spring.emptyBody")}</p>}
        </> : <p>{pending ? <Spinner className="spin" /> : t("spring.direct")}</p>}
    </div>
  </div>;
}
