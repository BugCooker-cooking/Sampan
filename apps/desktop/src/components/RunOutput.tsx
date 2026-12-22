import { useEffect, useRef } from "react";
import { mount, runConsole } from "../consoles";
import { useT } from "../i18n";
import { TriangleAlert } from "../icons";
import { report, set, useStore } from "../state";

/** What a program has printed, or one of its tests. `calm` leaves the focus where it is. */
export function RunOutput({ id, node = 0, calm }: { id: number; node?: number; calm?: boolean }) {
  const box = useRef<HTMLDivElement>(null);
  useEffect(() => {
    let unmount: (() => void) | undefined;
    let gone = false;
    void runConsole(id, node).then((console) => {
      if (!gone && box.current) unmount = mount(console, box.current, calm);
    }, report);
    return () => {
      gone = true;
      unmount?.();
    };
  }, [id, node, calm]);
  const issue = useStore((s) => !node && s.runs.find((r) => r.id === id && r.exitCode !== 0)?.issue);
  const config = useStore((s) => s.runs.find((r) => r.id === id)?.config);
  const services = useStore((s) => s.bottom === "services");
  const t = useT();
  const jdk = issue === "javaVersion";
  const build = issue === "dependencies" || (issue === "classPath" && !config);
  const ports = issue === "addressInUse" && !services;
  return <>
    {issue && <div className="run-issue" role="status">
      <TriangleAlert size={14} /><span>{t(`run.${issue}`)}</span>
      <button type="button" className="link" onClick={() => {
        if (jdk) set({ dialog: { kind: "settings", section: "jdk" } });
        else if (ports) set({ bottom: "services", activeRun: id });
        else if (build) set({ right: "maven" });
        else set({ dialog: { kind: "configurations", focus: config } });
      }}>{jdk ? "JDK" : t(ports ? "panel.services" : build ? "panel.build" : "configs.edit")}</button>
    </div>}
    <div className="console-box" ref={box} />
  </>;
}
