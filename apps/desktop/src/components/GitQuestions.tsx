// Git can ask a question while any other dialog is open.
import { useState } from "react";
import type { GitQuestion } from "../bindings/GitQuestion";
import { answer, useGit } from "../git";
import { isMac } from "../host/platform";
import { useT } from "../i18n";
import { Modal } from "./Modal";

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
