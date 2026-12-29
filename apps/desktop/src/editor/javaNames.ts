// Java with more colours than its grammar gives: classes, what a file declares,
// fields, constants and documentation. All of it is told from the text alone,
// by where a name stands and how it is written, and only for what can be seen.

import { javaLanguage } from "@codemirror/lang-java";
import { LanguageSupport, syntaxTree } from "@codemirror/language";
import { type EditorState, RangeSetBuilder } from "@codemirror/state";
import { Decoration, type DecorationSet, type EditorView, ViewPlugin, type ViewUpdate } from "@codemirror/view";

type Node = ReturnType<typeof syntaxTree>["topNode"];
type Look = "type" | "method" | "field" | "constant" | "doc" | "keyword";

/** `MAX_SIZE`, or `NEW`. */
const isConstant = (name: string) => /^[A-Z][A-Z\d]*(_[A-Z\d]+)*$/.test(name) && name.length > 1;
/** `BigDecimal`. */
const isType = (name: string) => /^[A-Z]/.test(name) && /[a-z]/.test(name);

const declarations: Record<string, Look> = {
  ClassDeclaration: "type", InterfaceDeclaration: "type", EnumDeclaration: "type", RecordDeclaration: "type", AnnotationTypeDeclaration: "type", TypeParameter: "type",
  MethodDeclaration: "method", ConstructorDeclaration: "method", CompactConstructorDeclaration: "method", AnnotationTypeElementDeclaration: "method",
  EnumConstant: "constant", RecordComponent: "field",
};

/** Words that are keywords only in some places. The grammar finds them and gives them no colour. */
const contextual = new Set(["record", "sealed", "permits"]);

/** Names in these have the colour that the grammar gives them, or none. */
const others = new Set(["MethodName", "Annotation", "MarkerAnnotation", "ScopedIdentifier", "ElementValuePair"]);

function lookOf(node: Node, name: string): Look | null {
  const { parent } = node;
  if (!parent || others.has(parent.name)) return null;
  const declared = declarations[parent.name];
  if (declared) return declared;
  if (parent.name === "VariableDeclarator" && node.name === "Definition") {
    const isField = parent.parent?.name === "FieldDeclaration" || parent.parent?.name === "ConstantDeclaration";
    return isField ? (isConstant(name) ? "constant" : "field") : null;
  }
  if (node.name !== "Identifier") return null;
  const isLast = node.nextSibling === null;
  if (parent.name === "MethodReference" && isLast) return "method";
  if (isType(name)) return "type";
  if (parent.name === "FieldAccess" && isLast) return isConstant(name) ? "constant" : "field";
  // `URL.of()` starts with a class, and `LIMITS.get()` with a constant.
  const isBeforeDot = !isLast && (parent.name === "FieldAccess" || parent.name === "MethodInvocation");
  return isConstant(name) && (!isBeforeDot || name.includes("_")) ? "constant" : null;
}

/** The class that is imported, and the constant if it is one. */
function* imported(node: Node): Iterable<[Node, Look]> {
  const path = node.getChild("ScopedIdentifier");
  const last = path?.lastChild;
  if (!path || !last) return;
  const isStatic = node.getChild("static") !== null;
  const isAll = node.getChild("Asterisk") !== null;
  if (isStatic !== isAll) {
    if (isAll) return;
    const owner = path.firstChild?.name === "ScopedIdentifier" ? path.firstChild.lastChild : path.firstChild;
    if (owner) yield [owner, "type"];
  } else yield [last, "type"];
}

/** The names between two places that get a colour, in their order. */
export function javaNames(state: EditorState, from: number, to: number): { from: number; to: number; look: Look }[] {
  const found: { from: number; to: number; look: Look }[] = [];
  const add = (node: { from: number; to: number }, look: Look | null) => void (look && found.push({ from: node.from, to: node.to, look }));
  syntaxTree(state).iterate({
    from, to,
    enter(ref) {
      if (contextual.has(ref.name)) return add(ref, "keyword");
      switch (ref.name) {
        case "PackageDeclaration": return false;
        case "ImportDeclaration": {
          for (const [node, look] of imported(ref.node)) add(node, look);
          return false;
        }
        case "BlockComment":
          if (ref.to - ref.from > 4 && state.sliceDoc(ref.from, ref.from + 3) === "/**") add(ref, "doc");
          return;
        case "Definition":
        case "Identifier":
          add(ref, lookOf(ref.node, state.sliceDoc(ref.from, ref.to)));
      }
    },
  });
  return found;
}

const marks = Object.fromEntries((["type", "method", "field", "constant", "doc", "keyword"] as const).map((look) => [look, Decoration.mark({ class: `cm-java-${look}` })])) as Record<Look, Decoration>;

function decorate(view: EditorView): DecorationSet {
  const builder = new RangeSetBuilder<Decoration>();
  let done = 0;
  for (const range of view.visibleRanges) {
    for (const { from, to, look } of javaNames(view.state, range.from, range.to)) {
      // A comment may reach from one visible part into the next.
      if (from < done) continue;
      builder.add(from, to, marks[look]);
      done = to;
    }
  }
  return builder.finish();
}

const names = ViewPlugin.fromClass(
  class {
    tree;
    decorations: DecorationSet;
    constructor(view: EditorView) {
      this.tree = syntaxTree(view.state);
      this.decorations = decorate(view);
    }
    update({ view, docChanged, viewportChanged }: ViewUpdate) {
      const tree = syntaxTree(view.state);
      if (!docChanged && !viewportChanged && tree === this.tree) return;
      this.tree = tree;
      this.decorations = decorate(view);
    }
  },
  { decorations: (plugin) => plugin.decorations },
);

export const java = () => new LanguageSupport(javaLanguage, [names]);
