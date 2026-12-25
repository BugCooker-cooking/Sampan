/** Tab IDs are document identities, not view identities. A file can belong to both groups. */
export type Pane = "first" | "second";
export type Split = {
  first: string;
  second: string;
  axis: "right" | "down";
  focus: Pane;
  groups: Record<Pane, string[]>;
};
export const opposite = (pane: Pane): Pane => pane === "first" ? "second" : "first";

/** Validate the local workspace, including the old two-filename format. */
export function restoreGroups(saved: Split, ids: string[], active: string | null): Split | null {
  const { first, second } = saved;
  if (!ids.includes(first) || !ids.includes(second)) return null;
  const read = (pane: Pane) => {
    const list = saved.groups?.[pane];
    const valid = Array.isArray(list) ? list.filter(id => ids.includes(id)) : [];
    return [...new Set([...valid, saved[pane]])];
  };
  const groups = { first: read("first"), second: read("second") };
  for (const id of ids) if (!groups.first.includes(id) && !groups.second.includes(id)) groups.first.push(id);
  if (!saved.groups) groups.first = ids.filter(id => id === first || id !== second);
  const focus = active === second && (first !== second || saved.focus === "second") ? "second" : "first";
  return { first, second, groups, focus, axis: saved.axis === "down" ? "down" : "right" };
}

export function selectTab(split: Split, id: string, target?: Pane): Split {
  const { groups, focus } = split;
  const pane = target ?? (groups[focus].includes(id) || !groups[opposite(focus)].includes(id) ? focus : opposite(focus));
  if (pane === focus && split[pane] === id) return split;
  const tabs = groups[pane];
  const next = tabs.includes(id) ? groups : { ...groups, [pane]: reorder(tabs, id, tabs[tabs.indexOf(split[pane]) + 1]) };
  return { ...split, groups: next, focus: pane, [pane]: id };
}

export function removeTab(split: Split, id: string, pane: Pane, eligible: (id: string) => boolean): Split | null {
  const tabs = split.groups[pane];
  const index = tabs.indexOf(id);
  if (index < 0) return split;
  const rest = tabs.filter(other => other !== id);
  const next = split[pane] !== id ? split[pane] : [...rest.slice(index), ...rest.slice(0, index).reverse()].find(eligible);
  if (!next) return null;
  return { ...split, [pane]: next, groups: { ...split.groups, [pane]: rest } };
}

export function reorder(ids: string[], id: string, before?: string) {
  if (id === before) return ids;
  const list = ids.filter(item => item !== id);
  const index = before ? list.indexOf(before) : -1;
  list.splice(index < 0 ? list.length : index, 0, id);
  return list;
}
