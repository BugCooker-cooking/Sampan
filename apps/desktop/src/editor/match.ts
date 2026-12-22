/** Mirrors the host's Java name matcher. Only whole names outrank a prefix. */
export function score(typed: string, name: string): number {
  if (!typed) return 0;
  if (name.startsWith(typed)) return typed === name ? 110 : 100;
  const lower = name.toLowerCase(), query = typed.toLowerCase();
  if (lower.startsWith(query)) return 80;
  const word = Array.from(typed);
  if (initials(word, name)) return 60;
  return word.length >= 3 && lower.includes(query) ? 20 : -1;
}

function initials(word: string[], name: string): boolean {
  if (!name || word.length < 2 || word.length > name.length) return false;
  const chars = Array.from(name);
  if (word.length > chars.length || chars[0]?.toLowerCase() !== word[0]?.toLowerCase()) return false;
  // Keep the most recent match of each prefix. The next character can be
  // adjacent or a word boundary. Backtracking through constants is exponential.
  const last = new Uint32Array(word.length);
  last[0] = 1;
  for (let i = 1; i < chars.length; i++) {
    const ch = chars[i]!;
    const jump = chars[i - 1] === "_" || /[\p{Uppercase}0-9]/u.test(ch);
    for (let j = Math.min(i, word.length - 1); j > 0; j--) {
      const prev = last[j - 1];
      if (prev && (jump || prev === i) && ch.toLowerCase() === word[j]!.toLowerCase()) {
        if (j === word.length - 1) return true;
        last[j] = i + 1;
      }
    }
  }
  return false;
}

/** Prefix/initials matches are also available for library class names. */
export const fits = (typed: string, name: string) => !typed || score(typed, name) >= 60;

/** If the host originally filtered on one or two letters, results at
 * three may also include substrings absent from that first response. */
export function refine<T extends { label: string }>(all: readonly T[], original: string, typed: string): T[] | null {
  if (!typed.startsWith(original) || !/^[\p{ID_Continue}\p{Sc}$]*$/u.test(typed)) return null;
  if (original && Array.from(original).length < 3 && Array.from(typed).length >= 3) return null;
  const remaining = all.map((item) => ({ item, rank: score(typed, item.label) })).filter((x) => x.rank >= 0);
  // Ties retain the host's order, which includes expected types and context.
  return remaining.length ? remaining.sort((a, b) => b.rank - a.rank).map((x) => x.item) : null;
}
