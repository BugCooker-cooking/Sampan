/** Whether the typed letters start the words of a name: `gOI` for `getOrderItems`. */
export function fits(typed: string, name: string): boolean {
  if (name.toLowerCase().startsWith(typed.toLowerCase())) return true;
  const from = (t: number, n: number): boolean => {
    if (t === typed.length) return true;
    const same = (i: number) => name[i]?.toLowerCase() === typed[t]?.toLowerCase();
    if (same(n) && from(t + 1, n + 1)) return true;
    for (let i = n + 1; i < name.length; i++) {
      if (/[A-Z0-9]/.test(name[i] ?? "") && same(i) && from(t + 1, i + 1)) return true;
    }
    return false;
  };
  return typed !== "" && name[0]?.toLowerCase() === typed[0]?.toLowerCase() && from(1, 1);
}
