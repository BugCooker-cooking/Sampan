// Writes JSON in another shape. The values stay as they are written: numbers
// that are too long for JavaScript keep all of their digits.

const token = /\s+|"(?:[^"\\]|\\.)*"|[{}[\]:,]|[^\s"{}[\]:,]+/g;

const isJson = (text: string): boolean => {
  try {
    JSON.parse(text);
    return true;
  } catch {
    return false;
  }
};

/** With a line for every value, or `null` if it is no JSON. */
export function prettyJson(text: string, indent = "  "): string | null {
  if (!isJson(text)) return null;
  let out = "";
  let depth = 0;
  const parts = (text.match(token) ?? []).filter((part) => /\S/.test(part));
  parts.forEach((part, i) => {
    const line = () => `\n${indent.repeat(depth)}`;
    if (part === "{" || part === "[") {
      const isEmpty = parts[i + 1] === "}" || parts[i + 1] === "]";
      out += part;
      depth++;
      if (!isEmpty) out += line();
    } else if (part === "}" || part === "]") {
      depth--;
      const isEmpty = parts[i - 1] === "{" || parts[i - 1] === "[";
      out += isEmpty ? part : line() + part;
    } else if (part === ",") out += `,${line()}`;
    else out += part === ":" ? ": " : part;
  });
  return out;
}

/** Without any space that says nothing, or `null` if it is no JSON. */
export const compactJson = (text: string): string | null => (isJson(text) ? (text.match(token) ?? []).filter((part) => /\S/.test(part)).join("") : null);

/** Whether a text looks like an object or a list, and is one. */
export const holdsJson = (text: string): boolean => /^\s*[{[]/.test(text) && isJson(text);
