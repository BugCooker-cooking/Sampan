// CodeMirror always puts numbered tab stops (including ${0}) before
// unnumbered ones. Keep our named fields linked and the final stop last.
export function tabStops(body: string) {
  // A postfix completion may also replace a trailing semicolon. Without
  // an explicit selection the original cursor maps to the start of the edit.
  if (!/[#$]\{/.test(body)) return body + "${0}";
  if (!body.includes("${0}")) return body;
  let n = 0;
  for (const match of body.matchAll(/[$#]\{(\d+)(?=[:}])/g)) n = Math.max(n, Number(match[1]));
  const names = new Map<string, number>();
  return body.replace(/[$#]\{([^{}\n]*)\}/g, (field: string, name: string) => {
    if (/^\d+(?:$|:)/.test(name)) return field;
    if (!name || !names.has(name)) names.set(name, ++n);
    return "${" + names.get(name) + (name ? ":" + name : "") + "}";
  });
}
