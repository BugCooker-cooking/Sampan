import { useEffect, useRef } from "react";
import { mount, runConsole } from "../consoles";
import { report } from "../state";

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
  }, [id, node]);
  return <div className="console-box" ref={box} />;
}
