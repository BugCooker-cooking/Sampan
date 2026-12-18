import type { CSSProperties } from "react";
import { FolderOpen, GitBranch, X } from "lucide-react";
import { call } from "../host/api";
import { folderOf, pickFolder } from "../host/platform";
import { useT } from "../i18n";
import { report, set, useStore } from "../state";
import { openProject } from "../sync";
import { IconButton, Logo } from "./common";
import { projectName, shortPath } from "./Dialogs";

export async function chooseProject(title: string): Promise<void> {
  const path = await pickFolder(title);
  if (path) await openProject(path);
  else if (path === undefined) set({ dialog: { kind: "folder", title, done: (chosen) => void openProject(chosen).catch(report) } });
}

/** A project is known by its first letter, in a colour of its own that stays the same. */
function Monogram({ name }: { name: string }) {
  const letter = [...name].find((c) => /[\p{L}\p{N}]/u.test(c))?.toUpperCase() ?? "?";
  const lane = [...name].reduce((sum, c) => (sum * 31 + (c.codePointAt(0) ?? 0)) % 997, 7) % 7;
  return <span className="monogram" style={{ "--tone": `var(--lane-${lane})` } as CSSProperties}>{letter}</span>;
}

/** Water under the boat, as in the logo. It does not move. */
function River() {
  return (
    <div className="river" aria-hidden="true">
      <i />
      <i />
      <i />
    </div>
  );
}

export function Welcome() {
  const t = useT();
  const recent = useStore((s) => s.settings.recent);
  return (
    <main className="welcome" data-tauri-drag-region>
      <div className="welcome-box">
        <Logo size={64} />
        <h1>Sampan</h1>
        <p className="tagline">{t("app.tagline")}</p>
        <div className="welcome-actions">
          <button type="button" className="button primary big" onClick={() => void chooseProject(t("app.choose")).catch(report)}><FolderOpen size={16} /> {t("app.open")}</button>
          <button type="button" className="button big" onClick={() => set({ dialog: { kind: "clone" } })}><GitBranch size={15} /> {t("git.cloneDots")}</button>
        </div>
        {recent.length > 0 && (
          <section className="welcome-recent">
            <h2>{t("app.recent")}</h2>
            <ul>
              {recent.map((path) => (
                <li key={path}>
                  <button type="button" className="recent" title={path} onClick={() => void openProject(path).catch(report)}>
                    <Monogram name={projectName(path)} />
                    <span className="recent-text"><strong>{projectName(path)}</strong><small>{shortPath(folderOf(path))}</small></span>
                  </button>
                  <IconButton icon={X} label={t("app.remove")} onClick={() => void call("settings.forgetRecent", { path }).then((settings) => set({ settings }), report)} />
                </li>
              ))}
            </ul>
          </section>
        )}
      </div>
      <River />
    </main>
  );
}
