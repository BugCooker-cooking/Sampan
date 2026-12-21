import { Minus } from "../icons";
import { useT } from "../i18n";
import { set } from "../state";
import { IconButton } from "./common";

/** Closes a panel. */
export function Hide({ side = "bottom" }: { side?: "left" | "right" | "bottom" }) {
  const t = useT();
  return <IconButton icon={Minus} label={t("panel.hide")} onClick={() => set({ [side]: null, focused: "editor" })} />;
}
