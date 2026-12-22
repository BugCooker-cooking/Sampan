import type { Problem } from "../bindings/Problem";
import type { TestNode } from "../bindings/TestNode";
import { relativePath } from "../host/platform";
import { t } from "../i18n";

/** A draft for manual review, never raw process output, environment or
 * terminal input. Redactions are best-effort. Users may edit before copying. */
export function failureDraft(root: string, problems: readonly Problem[], nodes: readonly TestNode[]): string {
  const place = (path: string, line: number) => {
    if (!path) return "";
    const relative = relativePath(root, path);
    return (relative !== path ? relative : path.split(/[\\/]/).pop()) + ":" + (line + 1);
  };
  const errors = problems.filter((p) => p.severity === "error").slice(0, 20).map((p) => {
    const location = place(p.path, p.span.line);
    return (location ? location + ":" + (p.span.column + 1) + " " : "") + p.message.slice(0, 1400);
  });
  const failures = nodes.filter((n) => (n.state === "failed" || n.state === "broken") && (n.isTest || n.message)).slice(0, 12).map((n) => {
    const location = n.place ? place(n.place.path, n.place.line) : "";
    return [n.className && n.method ? n.className + "." + n.method : n.name, location, n.message.slice(0,1400)].filter(Boolean).join(" ");
  });
  const clean = [errors.length && [t("review.errors"), ...errors].join("\n"), failures.length && [t("review.failures"), ...failures].join("\n")].filter(Boolean).join("\n\n");
  return clean.replaceAll(root || "\0", ".")
    .replace(/(bearer\s+)[^\s,;"']+/gi, "$1***")
    .replace(/((?:secret|password|passwd|access[_-]?token|api[_-]?key|token)\s*["']?\s*[:=]\s*)(?:"[^"\n]*"|'[^'\n]*'|[^\s,;]+)/gi, "$1***")
    .replace(/(:\/\/)[^/\s]+@/g, "$1***@").slice(0, 12000);
}
