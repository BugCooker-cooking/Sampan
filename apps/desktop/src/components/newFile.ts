/** `…/src/main/java/com/acme` to `com.acme`. */
export function packageOf(folder: string): string | null {
  const match = /[\\/]src[\\/](?:main|test)[\\/]java(?:[\\/](.*))?$/.exec(folder);
  return match ? (match[1] ?? "").replace(/[\\/]/g, ".") : null;
}

/** Accepts `Order`, but also `interface Order` or `enum State`. */
export function newJavaFile(typed: string, folder: string): { name: string; text: string } {
  const [, kind = "class", name = ""] = /^\s*(?:(class|interface|enum|record|@interface)\s+)?([\w$]+)/.exec(typed) ?? [];
  const inPackage = packageOf(folder);
  const header = inPackage ? `package ${inPackage};\n\n` : "";
  return { name: `${name}.java`, text: `${header}public ${kind} ${name}${kind === "record" ? "()" : ""} {\n}\n` };
}
