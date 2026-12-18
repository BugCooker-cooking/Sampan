// The run box in the title bar, as in IDEA's new interface: the chosen
// configuration, and buttons that start it.

import { Bug, ChevronDown, Play, Settings, Square } from "lucide-react";
import { useState } from "react";
import { shortcut } from "../actions";
import { useT } from "../i18n";
import { chooseConfiguration, chooseTarget, runSelected, stopCurrent } from "../running";
import { type MenuItem, report, set, useStore } from "../state";
import { IconButton, KindBadge, Menu } from "./common";
import { ConfigIcon } from "./Configurations";

export function RunWidget() {
  const t = useT();
  const targets = useStore((s) => s.targets);
  const { list, selected } = useStore((s) => s.configurations);
  const runs = useStore((s) => s.runs);
  const [menu, setMenu] = useState<{ x: number; y: number } | null>(null);
  const chosen = list.find((c) => c.id === selected) ?? null;
  // Without a configuration, the first class is started, which makes one.
  const first = chosen ? undefined : targets[0];
  const canRun = chosen ? chosen.kind !== "remote" : first !== undefined;
  const canDebug = chosen !== null || first !== undefined;
  const isRunning = runs.some((r) => r.state !== "exited");
  const isDebugging = runs.some((r) => r.debug && r.state !== "exited");

  const configured = new Set(list.filter((c) => c.kind === "application" || c.kind === "springBoot").map((c) => c.mainClass));
  const others = targets.filter((x) => !configured.has(x.mainClass));
  const items: MenuItem[] = [
    ...list.map((c) => ({ label: c.name, icon: <ConfigIcon kind={c.kind} />, checked: c.id === selected, run: () => void chooseConfiguration(c.id).catch(report) })),
    ...others.map((x, i) => ({ label: x.name, hint: x.module, icon: <KindBadge kind="class" />, separated: i === 0 && list.length > 0, run: () => void chooseTarget(x).catch(report) })),
    { label: t("configs.edit"), separated: list.length + others.length > 0, run: () => set({ dialog: { kind: "configurations", focus: chosen?.id ?? null } }) },
    { label: t("title.attach"), run: () => set({ dialog: { kind: "attach" } }) },
  ];

  return (
    <div className={`run-box ${isDebugging ? "debugging" : isRunning ? "running" : ""}`}>
      <button
        type="button" className="chooser" title={chosen ? `${chosen.name}${chosen.mainClass ? ` · ${chosen.mainClass}` : ""}` : first?.mainClass}
        onClick={(e) => {
          const box = e.currentTarget.getBoundingClientRect();
          setMenu({ x: box.left, y: box.bottom + 4 });
        }}
      >
        {chosen ? <><ConfigIcon kind={chosen.kind} /> <span>{chosen.name}</span></>
          : first ? <><KindBadge kind="class" /> <span>{first.name}</span></>
          : <span className="faint">{t("title.noTarget")}</span>}
        <ChevronDown size={13} />
      </button>
      <button type="button" className="run-button" disabled={!canRun} title={`${t("title.run")} ${shortcut("run")}`} aria-label={t("title.run")} onClick={() => void runSelected().catch(report)}><Play size={15} fill="currentColor" /></button>
      <button type="button" className="run-button debug-button" disabled={!canDebug} title={`${t("title.debug")} ${shortcut("debug")}`} aria-label={t("title.debug")} onClick={() => void runSelected(true).catch(report)}><Bug size={16} /></button>
      <button type="button" className="stop-button" disabled={!isRunning} title={`${t("title.stop")} ${shortcut("stop")}`} aria-label={t("title.stop")} onClick={() => void stopCurrent().catch(report)}><Square size={13} fill="currentColor" /></button>
      <IconButton icon={Settings} label={`${t("title.settings")} ${shortcut("settings")}`} onClick={() => set({ dialog: { kind: "settings" } })} />
      {menu && <Menu x={menu.x} y={menu.y} items={items} onClose={() => setMenu(null)} />}
    </div>
  );
}
