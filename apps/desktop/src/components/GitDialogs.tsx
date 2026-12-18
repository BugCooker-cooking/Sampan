// Dialogs for what git needs to know: where to push to, what to clone, and
// passwords.

import { useEffect, useMemo, useRef, useState } from "react";
import { LoaderCircle, TriangleAlert } from "lucide-react";
import type { GitDetails } from "../bindings/GitDetails";
import type { GitOutgoing } from "../bindings/GitOutgoing";
import type { GitQuestion } from "../bindings/GitQuestion";
import type { GitTarget } from "../bindings/GitTarget";
import { when } from "../dates";
import { closeDialog } from "../editor/documents";
import { act, addRemote, answer, cancelWork, checkName, clone, showChange, showPush, useGit } from "../git";
import { call, HostFailure } from "../host/api";
import { folderOf, homeFolder, isMac, joinPath, pickFolder } from "../host/platform";
import { explain, useT } from "../i18n";
import { get, projectId, report } from "../state";
import { openProject } from "../sync";
import { ChangeList } from "./Changes";
import { Rows } from "./common";
import { Modal } from "./Modal";

// ---- pushing ------------------------------------------------------------------

export function PushDialog({ root }: { root: string }) {
  const t = useT();
  const repo = useGit((s) => s.state?.repositories.find((r) => r.root === root));
  const [outgoing, setOutgoing] = useState<GitOutgoing | null>(null);
  const [to, setTo] = useState<GitTarget | null>(null);
  const [trouble, setTrouble] = useState<string | null>(null);
  const [selected, setSelected] = useState<string | null>(null);
  const [details, setDetails] = useState<GitDetails | null>(null);
  const [force, setForce] = useState(false);

  useEffect(() => {
    let current = true;
    const timer = setTimeout(() => {
      call("git.outgoing", { project: projectId(), repo: root, to }).then((found) => {
        if (!current) return;
        setOutgoing(found);
        setTrouble(null);
        if (!to) setTo(found.targets[0] ?? null);
        setSelected((old) => (found.commits.some((commit) => commit.id === old) ? old : (found.commits[0]?.id ?? null)));
      }, (e) => {
        if (!current) return;
        if (e instanceof HostFailure && e.why === "noRemote") return void addRemote(root).then((added) => added && showPush(root)).catch(report);
        setTrouble(explain(e));
      });
    }, outgoing ? 200 : 0);
    return () => {
      current = false;
      clearTimeout(timer);
    };
  }, [root, to?.remote, to?.name, repo?.refs, repo?.status.commit]);
  useEffect(() => {
    if (!selected) return setDetails(null);
    let current = true;
    call("git.details", { project: projectId(), repo: root, id: selected }).then((found) => current && setDetails(found), report);
    return () => void (current = false);
  }, [root, selected]);

  const push = () => {
    closeDialog();
    void act(root, { kind: "push", to, force }).catch(report);
  };
  const remotes = useMemo(() => [...new Set(outgoing?.targets.map((target) => target.remote) ?? [])], [outgoing?.targets]);
  const commits = outgoing?.commits ?? [];
  const isWrong = to !== null && checkName(to.name) !== null;
  const canPush = outgoing !== null && to !== null && !isWrong && (commits.length > 0 || !outgoing.exists || force);
  return (
    <Modal
      title={t("git.pushTitle")} wide="extra"
      footer={<>
        <label className="check"><input type="checkbox" checked={force} onChange={(e) => setForce(e.target.checked)} /> {t("git.forceWithLease")}</label>
        <button type="button" className="button" onClick={closeDialog}>{t("prompt.cancel")}</button>
        <button type="button" className={`button ${force ? "danger" : "primary"}`} disabled={!canPush} autoFocus onClick={push}>{t(force ? "git.forcePush" : "git.push")}</button>
      </>}
    >
      {trouble && <p className="reason bad"><TriangleAlert size={13} /> {trouble}</p>}
      {outgoing && to && (
        <div className="push-to">
          <b>{outgoing.branch}</b> <span className="faint">→</span>
          {remotes.length > 1 ? (
            <select value={to.remote} aria-label={t("git.remoteName")} onChange={(e) => setTo({ ...to, remote: e.target.value })}>{remotes.map((remote) => <option key={remote}>{remote}</option>)}</select>
          ) : <span>{to.remote}</span>}
          <span className="faint">/</span>
          <input className={`text ${isWrong ? "wrong" : ""}`} value={to.name} aria-label={t("git.branchName")} spellCheck={false} onChange={(e) => setTo({ ...to, name: e.target.value })} />
          {!outgoing.exists && !isWrong && <span className="label label-local">{t("git.newOnServer")}</span>}
        </div>
      )}
      {outgoing && outgoing.behind > 0 && <p className="reason"><TriangleAlert size={13} /> <span>{t("git.behindServer", { count: outgoing.behind })}</span></p>}
      {outgoing && (
        <div className="push-commits">
          <Rows
            items={commits} selected={commits.findIndex((commit) => commit.id === selected)} empty={<p className="empty">{t(outgoing.exists ? "git.nothingToPush" : "git.noNewCommits")}</p>}
            render={(commit, _, style) => (
              <div key={commit.id} className={`row ${commit.id === selected ? "selected" : ""}`} style={{ ...style, paddingLeft: 12 }} title={commit.subject} onClick={() => setSelected(commit.id)}>
                <span className="name">{commit.subject}</span><span className="detail faint">{when(commit.time, t)}</span>
              </div>
            )}
          />
          <ChangeList
            changes={details?.files ?? []}
            onShow={() => {}}
            onOpen={(change) => {
              if (!details) return;
              closeDialog();
              void showChange(root, change, { from: `${details.commit.id}^`, to: details.commit.id }, details.files, { calm: false }).catch(report);
            }}
          />
        </div>
      )}
    </Modal>
  );
}

// ---- cloning ------------------------------------------------------------------

/** What git would call the folder. */
export const folderNameOf = (url: string) => url.trim().replace(/[\\/]+$/, "").replace(/\.git$/, "").split(/[\\/:]/).pop() ?? "";

export function CloneDialog() {
  const t = useT();
  const [url, setUrl] = useState("");
  const [parent, setParent] = useState("");
  const [name, setName] = useState<string | null>(null);
  const [trouble, setTrouble] = useState<string | null>(null);
  const work = useGit((s) => s.works.find((w) => w.kind === "clone"));
  const isOpen = useRef(true);
  useEffect(() => {
    isOpen.current = true;
    const [last] = get().settings.recent;
    if (last) setParent(folderOf(last));
    else void homeFolder().then(setParent, report);
    // Most people come here with the address copied.
    navigator.clipboard?.readText().then((text) => /^(https?:\/\/|ssh:\/\/|git@)\S+$/.test(text.trim()) && setUrl((old) => old || text.trim()), () => {});
    return () => void (isOpen.current = false);
  }, []);
  const folder = name ?? folderNameOf(url);
  const go = async () => {
    setTrouble(null);
    try {
      const made = await clone(url, joinPath(parent, folder));
      if (!made || !isOpen.current) return;
      closeDialog();
      await openProject(made);
    } catch (e) {
      if (isOpen.current) setTrouble(explain(e) + (e instanceof HostFailure && e.why && e.why !== "other" ? `\n${e.message}` : ""));
      else report(e);
    }
  };
  const choose = async () => {
    const path = await pickFolder(t("git.cloneInto"));
    if (path) setParent(path);
  };
  const canStart = url.trim() !== "" && folder !== "" && parent !== "" && !work;
  return (
    <Modal
      title={t("git.cloneTitle")} wide
      footer={<>
        {work && <span className="clone-progress"><LoaderCircle className="spin" size={13} /> <span>{work.said || t("git.doing.clone")}</span></span>}
        <button type="button" className="button" onClick={() => (work ? cancelWork(work.task) : closeDialog())}>{t("prompt.cancel")}</button>
        <button type="button" className="button primary" disabled={!canStart} onClick={() => void go()}>{t("git.clone")}</button>
      </>}
    >
      <label className="form-row"><span>{t("git.remoteUrl")}</span><input className="text" autoFocus value={url} placeholder="https://github.com/…/….git" spellCheck={false} disabled={!!work} onChange={(e) => setUrl(e.target.value)} /></label>
      <div className="form-row"><span>{t("git.cloneInto")}</span>
        <div className="with-button"><input className="text" value={parent} spellCheck={false} disabled={!!work} onChange={(e) => setParent(e.target.value)} /><button type="button" className="button" disabled={!!work} onClick={() => void choose().catch(report)}>{t("git.choose")}</button></div>
      </div>
      <label className="form-row"><span>{t("git.folderName")}</span><input className="text" value={folder} spellCheck={false} disabled={!!work} onChange={(e) => setName(e.target.value)} /></label>
      {trouble && <pre className="reason bad">{trouble}</pre>}
    </Modal>
  );
}

// ---- questions ------------------------------------------------------------------

/** What git or ssh want to know while they work. Comes before everything else. */
export function Questions() {
  const question = useGit((s) => s.questions[0]);
  return question ? <Question key={question.id} question={question} /> : null;
}

function Question({ question }: { question: GitQuestion }) {
  const t = useT();
  const [text, setText] = useState("");
  const { kind } = question;
  const isSecret = kind === "secret";
  const server = /'(?:https?:\/\/)?(?:[^@'/]*@)?([^'/]+)/.exec(question.text)?.[1] ?? "";
  const wantsToken = isSecret && /^Password/.test(question.text) && /github|gitlab|gitee|bitbucket/i.test(server);
  const title = kind === "confirm" ? t("git.askTrust") : isSecret ? (/passphrase/i.test(question.text) ? t("git.askPassphrase") : t("git.askPassword", { server })) : t("git.askUser", { server });
  const cancel = () => answer(question, null);
  const accept = () => answer(question, kind === "confirm" ? "yes" : text);
  return (
    <Modal
      title={title} onClose={cancel}
      footer={<><button type="button" className="button" onClick={cancel}>{t("prompt.cancel")}</button><button type="button" className="button primary" autoFocus={kind === "confirm"} onClick={accept}>{t(kind === "confirm" ? "git.trustServer" : "prompt.ok")}</button></>}
    >
      {kind === "confirm" ? <pre className="whole-text mono">{question.text}</pre> : (
        <>
          <input
            className="text" type={isSecret ? "password" : "text"} autoFocus autoComplete="off" value={text} spellCheck={false} aria-label={title}
            onChange={(e) => setText(e.target.value)}
          />
          <p className="hint">{wantsToken ? t("git.tokenHint") : isSecret ? t(isMac ? "git.passwordHintMac" : "git.passwordHint") : question.text}</p>
        </>
      )}
    </Modal>
  );
}
