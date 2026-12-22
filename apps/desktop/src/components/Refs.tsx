import { useEffect, useState } from "react";
import type { GitRefs } from "../bindings/GitRefs";
import type { GitRepository } from "../bindings/GitRepository";
import { call } from "../host/api";
import { useT } from "../i18n";
import { projectId, report } from "../state";

/** Branches, tags and servers. They are read again whenever one has changed. */
export function useRefs(repo: GitRepository | undefined): GitRefs | null {
  const [refs, setRefs] = useState<GitRefs | null>(null);
  const root = repo?.root;
  useEffect(() => {
    if (!root) return;
    let current = true;
    call("git.refs", { project: projectId(), repo: root }).then((found) => current && setRefs(found), report);
    return () => void (current = false);
  }, [root, repo?.refs, repo?.status.branch, repo?.status.upstream?.ahead, repo?.status.upstream?.behind]);
  return refs;
}

/** How many commits a branch is ahead of the one on the server, and behind. */
export function Distance({ branch: { ahead, behind } }: { branch: { ahead: number; behind: number } }) {
  const t = useT();
  if (ahead === 0 && behind === 0) return null;
  return <span className="distance" title={t("git.distance", { ahead, behind })}>{behind > 0 && `↓${behind}`}{behind > 0 && ahead > 0 && " "}{ahead > 0 && `↑${ahead}`}</span>;
}
