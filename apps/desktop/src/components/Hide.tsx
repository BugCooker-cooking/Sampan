import { Minus } from "lucide-react";
import { useT } from "../i18n";
import { set } from "../state";
import { IconButton } from "./common";

/** Closes the panel at the bottom. */
export function Hide() {
  const t = useT();
  return <IconButton icon={Minus} label={t("panel.hide")} onClick={() => set({ bottom: null })} />;
}
