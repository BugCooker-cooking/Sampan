import { useState } from "react";
import type { RunConfiguration } from "../bindings/RunConfiguration";
import type { RunInfo } from "../bindings/RunInfo";
import { useT } from "../i18n";
import { ArrowUpRight, Bug, CircleDot, Copy, Gear, Play, Send, Plus, Rerun, Spinner, Stop, X } from "../icons";
import { openSpring } from "../spring";
import { forgetRun, runAgain, runConfiguration, showConsole, stopRun } from "../running";
import { report, set, toast, useStore } from "../state";
import { Empty, IconButton } from "./common";
import { ConfigIcon, kinds } from "./ConfigIcon";
import { Hide } from "./Hide";
import { RunOutput } from "./RunOutput";
import "./services.css";

type Item = { id: string; title: string; run?: RunInfo; config?: RunConfiguration };

function entries(runs: RunInfo[], configs: RunConfiguration[]): Item[] {
  const items: Item[] = runs.filter((r) => !r.tests).map((run) => ({
    id: "r" + run.id, title: run.title, run, config: configs.find((c) => c.id === run.config),
  }));
  for (const config of configs) {
    if (!config.temporary && config.kind !== "junit" && !items.some((i) => i.config === config)) {
      items.push({ id: "c" + config.id, title: config.name, config });
    }
  }
  const order = (item: Item) => !item.run ? 1 : item.run.state === "exited" ? 2 : 0;
  return items.sort((a,b) => order(a) - order(b));
}

export default function Services() {
  const t = useT();
  const spring = useStore((s) => !s.settings.disabledPlugins.includes("spring"));
  const configs = useStore((s) => s.configurations.list);
  const runs = useStore((s) => s.runs);
  const active = useStore((s) => s.activeRun);
  const [idle, select] = useState<string>();
  const items = entries(runs, configs);
  const count = items.filter((item) => item.run && item.run.state !== "exited").length;
  const current = items.find((item) => item.id === (active === null ? idle : "r" + active)) ?? items[0];
  const { run, config } = current ?? {};
  const waiting = run?.state === "stopping";
  const canStart = config || run && !run.config;
  const edit = (focus?: string) => set({ dialog: { kind: "configurations", focus } });
  const status = (r?: RunInfo) => !r ? t("services.offline") :
    r.state === "exited" && r.exitCode !== null ? t("run.exitCode", { code: r.exitCode }) : t(`run.${r.state}`);
  const choose = (item: Item) => {
    set({ activeRun: item.run?.id ?? null });
    select(item.id);
  };
  const copy = (url: string) => void navigator.clipboard.writeText(url).then(() => toast(t("services.copied")), report);
  return <section className="panel services">
    <header className="panel-header">
      <h2>{t("panel.services")}</h2>
      <span className="run-status">{t("services.live", { count })}</span>
      <IconButton icon={Plus} label={t("configs.add")} onClick={() => edit()} />
      <span className="space" />
      {run?.endpoint && run.state === "running" && <button type="button" className="service-url" title={t("services.copy")} onClick={() => copy(run.endpoint!)}>
        <span>{run.endpoint}</span><Copy size={13} />
      </button>}
      <div className="tools">
        {spring && run?.endpoint && run.state === "running" && <IconButton icon={Send} label={t("services.request")}
          onClick={() => openSpring({ page: "http", url: run.endpoint })} />}
        {config && <IconButton icon={Gear} label={t("configs.edit")} onClick={() => edit(config.id)} />}
        {canStart && <IconButton icon={run ? Rerun : Play} disabled={waiting || (!run && config?.kind === "remote")} label={t(run ? "run.again" : "title.run")}
          onClick={() => void (run ? runAgain(run) : runConfiguration(config!.id)).catch(report)} />}
        {config && !run?.debug && <IconButton icon={Bug} label={t("title.debug")} disabled={waiting} onClick={() => void runConfiguration(config.id, true).catch(report)} />}
        {run && run.state !== "exited" && <IconButton icon={Stop} label={t(waiting ? "run.kill" : "title.stop")} onClick={() => void stopRun(run.id).catch(report)} />}
        {run && <IconButton icon={ArrowUpRight} label={t("services.console")} onClick={() => showConsole(run)} />}
        {run?.state === "exited" && <IconButton icon={X} label={t("actions.closeTab")} onClick={() => forgetRun(run.id)} />}
        <Hide />
      </div>
    </header>
    {!current ? <Empty icon={Play} action={<button type="button" className="link" onClick={() => edit()}>{t("configs.add")}</button>}>
      {t("services.empty")}
    </Empty> :
      <div className="service-layout">
        <div className="service-list" role="listbox" aria-label={t("panel.services")}>
          {items.map((item) => {
            const r = item.run;
            return <button key={item.id} type="button" className="service-row" role="option" aria-selected={current === item}
              title={item.title} onClick={() => choose(item)} onDoubleClick={() => r ? showConsole(r) : edit(item.config?.id)}
              onKeyDown={(e) => {
                if (e.key !== "ArrowDown" && e.key !== "ArrowUp") return;
                e.preventDefault();
                const next = e.key === "ArrowDown" ? e.currentTarget.nextElementSibling : e.currentTarget.previousElementSibling;
                if (next instanceof HTMLButtonElement) { next.focus(); next.click(); }
              }}>
              {r?.state === "building" || r?.state === "stopping" ? <Spinner className="spin" /> :
                r ? <CircleDot className={r.state === "running" ? "tone-green" : r.exitCode ? "tone-red" : ""} /> :
                  <ConfigIcon kind={item.config!.kind} />}
              <span><strong>{item.title}</strong><small>{status(r)}{r?.pid && r.state === "running" ? " · PID " + r.pid : ""}</small></span>
              {r?.debug && <Bug size={13} />}
              {r?.endpoint && r.state === "running" && <code>{new URL(r.endpoint).port || (r.endpoint.startsWith("https:") ? "443" : "80")}</code>}
            </button>;
          })}
        </div>
        <div className="service-detail">
          {run ? <RunOutput key={run.id} id={run.id} calm /> : config && <div className="service-idle">
            <strong><ConfigIcon kind={config.kind} /> {t(kinds[config.kind].title)} · {config.name}</strong>
            <code>{config.mainClass || config.artifact || config.command || config.host}</code>
            <button type="button" className="link" onClick={() => edit(config.id)}>{t("configs.modify")}</button>
          </div>}
        </div>
      </div>}
  </section>;
}
