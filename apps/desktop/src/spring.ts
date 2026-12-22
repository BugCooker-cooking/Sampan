// Only the invocation and editor context live on the startup path.
import { syntaxTree } from "@codemirror/language";
import type { EditorView } from "@codemirror/view";
import { set, type Tab } from "./state";
import { enabled, openTool } from "./tools";

export type SpringPage = "routes" | "beans" | "properties" | "http";
export type SpringFocus = { url?: string; path?: string; line?: number; endLine?: number; page?: SpringPage; route?: string };

export function openSpring(focus: SpringFocus = {}) {
  if (!enabled("spring")) return;
  set({ springFocus: { ...focus } });
  openTool("spring");
}

export function springPage(tab: Tab, view: EditorView): SpringPage | undefined {
  if (tab.libraryType || tab.comparison || !enabled("spring")) return;
  if (/[/\\](application|bootstrap)(-[^/\\]+)?\.(properties|ya?ml)$/i.test(tab.path)) return "properties";
  if (!tab.path.endsWith(".java")) return;
  const text = view.state.doc.sliceString(0, 65536);
  if (/@(?:[\w$.]+\.)?(?:Rest)?Controller\b/.test(text)) return "routes";
  if (/@(?:[\w$.]+\.)?(?:Service|Configuration|ControllerAdvice|RestControllerAdvice|Component|Repository|Named|SpringBootApplication|Mapper|FeignClient)\b/.test(text)) return "beans";
}

export async function showSpringHere(tab: Tab, view: EditorView, offset: number) {
  const page = springPage(tab, view);
  if (!page) return;
  const doc = view.state.doc;
  let node: ReturnType<typeof syntaxTree>["topNode"] | null = syntaxTree(view.state).resolveInner(offset, -1);
  while (node && !["MethodDeclaration", "ConstructorDeclaration"].includes(node.name)) node = node.parent;
  openSpring({ page, path: tab.path, line: doc.lineAt(node?.from ?? offset).number - 1, endLine: doc.lineAt(node?.to ?? offset).number - 1 });
}
