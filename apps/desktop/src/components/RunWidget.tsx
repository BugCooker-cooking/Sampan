// The run box in the title bar, as in IDEA's new interface: the chosen
// configuration, and buttons that start it.

import { Bug, ChevronDown, Pencil, Play, Plug, Stop } from "../icons";
import { useCallback, useState } from "react";
import type { RunTarget } from "../bindings/RunTarget";
import { runChoices, runFile } from "../runChoices";
import { shortcut } from "../shortcuts";
import { useT } from "../i18n";
import { chooseConfiguration, chooseTarget, runConfiguration, runSelected, runTarget, stopCurrent } from "../running";
import { type MenuItem, report, set, useStore } from "../state";
import { KindBadge, Menu } from "./common";
import { ConfigIcon } from "./ConfigIcon";

const targetIcon = (target: RunTarget) => target.springBoot ? <ConfigIcon kind="springBoot" /> : <KindBadge kind="class" />;

export function RunWidget({ projectTargets }: { projectTargets?: RunTarget[] }) {
  const t = useT();
  const tab = useStore(runFile);
  const { configs, targets, chosen, target, focus, canRun, canDebug } = runChoices(useStore((s) => s.configurations), tab, projectTargets);
  const runs = useStore((s) => s.runs);
  const [menu, setMenu] = useState<{ x: number; y: number; initialFocus?: "first" | "last" } | null>(null);
  const openMenu = (button: HTMLButtonElement, initialFocus?: "first" | "last") => {
    const box = button.getBoundingClientRect();
    setMenu({ x: box.left, y: box.bottom + 4, initialFocus });
  };
  const closeMenu = useCallback(() => setMenu(null), []);
  const alive = runs.filter((r) => r.state !== "exited");
  const isRunning = alive.length > 0;
  const stopHint = alive.length === 1 ? t("run.stopNamed", { name: alive[0]!.title })
    : isRunning ? t("run.stopChoose") : t("title.stop");
  const isDebugging = runs.some((r) => r.debug && r.state !== "exited");
  const name = chosen?.name ?? target?.name;
  const runHint = name ? `${t("tests.runNamed", { name })} ${shortcut("run")}` : t("title.noTargetHint");
  const debugHint = name ? `${t("tests.debugNamed", { name })} ${shortcut("debug")}` : t("title.noTargetHint");
  const currentFile = target && [!projectTargets && t("title.currentFile"), (projectTargets || target.ambiguous) && target.module, target.mainClass].filter(Boolean).join(" · ");

  function run() {
    if (projectTargets && chosen) return runConfiguration(chosen.id);
    if (projectTargets && target) return runTarget(target);
    return runSelected();
  }
  const items: MenuItem[] = menu ? [
    ...configs.map((c) => ({ label: c.name, icon: <ConfigIcon kind={c.kind} />, checked: c === chosen, run: () => void chooseConfiguration(c.id).catch(report) })),
    ...targets.map((x, i) => ({
      label: x.name, hint: projectTargets ? x.module : t("title.currentFile"), icon: targetIcon(x), checked: x === target, separated: i === 0 && configs.length > 0,
      run: () => void chooseTarget(x).catch(report),
    })),
    { label: t("configs.edit"), icon: <Pencil />, separated: configs.length + targets.length > 0, run: () => set({ dialog: { kind: "configurations", focus } }) },
    { label: t("title.attach"), icon: <Plug />, run: () => set({ dialog: { kind: "attach" } }) },
  ] : [];

  return (
    <div className={`run-box ${isDebugging ? "debugging" : isRunning ? "running" : ""}`}>
      <button
        type="button" className="chooser" aria-haspopup="menu" aria-expanded={!!menu}
        title={chosen ? [chosen.name, chosen.mainClass, chosen.mainFile].filter(Boolean).join(" · ") : currentFile ?? t("title.noTargetHint")}
        onClick={(e) => openMenu(e.currentTarget)}
        onKeyDown={(e) => {
          if (e.key !== "ArrowDown" && e.key !== "ArrowUp") return;
          e.preventDefault();
          openMenu(e.currentTarget, e.key === "ArrowDown" ? "first" : "last");
        }}
      >
        {chosen ? <><ConfigIcon kind={chosen.kind} /> <span>{chosen.name}</span></>
          : target ? <>{targetIcon(target)} <span>{target.name}</span></>
          : <span className="faint">{t("title.noTarget")}</span>}
        <ChevronDown />
      </button>
      <button type="button" className="run-button" disabled={!canRun} title={chosen?.kind === "remote" ? t("configs.remote") : runHint} aria-label={t("title.run")} onClick={() => void run().catch(report)}><Play /></button>
      <button type="button" className="run-button debug-button" disabled={!canDebug} title={debugHint} aria-label={t("title.debug")} onClick={() => void runSelected(true).catch(report)}><Bug /></button>
      <button type="button" className="stop-button" disabled={!isRunning} title={`${stopHint} ${shortcut("stop")}`} aria-label={stopHint} aria-haspopup={alive.length > 1 ? "menu" : undefined} onClick={() => void stopCurrent().catch(report)}><Stop /></button>
      {menu && <Menu {...menu} items={items} onClose={closeMenu} />}
    </div>
  );
}
