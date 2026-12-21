// The sign in front of everything that has a name: declarations, suggestions,
// variables and files.

import {
  AnnotationNode, ArchiveFile, BinaryFile, BundleFile, ClassNode, ColumnNode, ConditionNode, ConfigFile, ConstantNode, CssFile, CsvFile, DockerFile, EndpointNode, EnumNode, ExceptionNode, FieldNode,
  FolderPackage, FunctionNode, GitFile, Gradle, GroovyFile, HtmlFile, HttpFile, type Icon, ImageFile, InterfaceNode, JavaFile, JsFile, JsonFile, KeyFile, KotlinFile, LicenseFile, Log, MapperFile, MarkdownFile, Maven,
  MethodNode, ParameterNode, PdfFile, PropertyNode, RecordNode, SchemaNode, ScssFile, ShellFile, SnippetNode, SpringFile, SqlFile, StaticNode, TableNode, TextFile, TsFile, ValueNode, VariableNode, ViewNode,
  VueFile, XmlFile, YamlFile,
} from "./icons";
import { extensionOf } from "./host/platform";

/** `keyword` has none: it only keeps its place in a list. */
export const signs = {
  class: ClassNode, interface: InterfaceNode, enum: EnumNode, record: RecordNode, annotation: AnnotationNode, exception: ExceptionNode,
  method: MethodNode, field: FieldNode, constant: ConstantNode, endpoint: EndpointNode, package: FolderPackage, property: PropertyNode,
  variable: VariableNode, parameter: ParameterNode, static: StaticNode,
  table: TableNode, view: ViewNode, column: ColumnNode, schema: SchemaNode, function: FunctionNode, condition: ConditionNode,
  snippet: SnippetNode, value: ValueNode, keyword: null,
} satisfies Record<string, Icon | null>;

export type Sign = keyof typeof signs;

/** The sign as an element, for lists that are not made with React. */
export function signElement(sign: Sign): HTMLElement {
  const element = document.createElement("span");
  element.className = "sign";
  element.innerHTML = signs[sign]?.markup() ?? "";
  return element;
}

const byEnd: Record<string, Icon> = {
  java: JavaFile, kt: KotlinFile, kts: KotlinFile, groovy: GroovyFile, gradle: Gradle, jar: ArchiveFile, war: ArchiveFile, zip: ArchiveFile, gz: ArchiveFile, tar: ArchiveFile,
  xml: XmlFile, xsd: XmlFile, html: HtmlFile, htm: HtmlFile, ftl: HtmlFile, jsp: HtmlFile, vue: VueFile,
  yml: YamlFile, yaml: YamlFile, properties: ConfigFile, toml: ConfigFile, conf: ConfigFile, ini: ConfigFile, env: ConfigFile, imports: ConfigFile, factories: ConfigFile,
  json: JsonFile, sql: SqlFile, md: MarkdownFile, http: HttpFile, rest: HttpFile, csv: CsvFile, xls: CsvFile, xlsx: CsvFile, pdf: PdfFile, log: Log,
  js: JsFile, mjs: JsFile, cjs: JsFile, jsx: JsFile, ts: TsFile, tsx: TsFile, css: CssFile, scss: ScssFile, less: ScssFile,
  sh: ShellFile, bash: ShellFile, zsh: ShellFile, bat: ShellFile, cmd: ShellFile, ps1: ShellFile,
  png: ImageFile, jpg: ImageFile, jpeg: ImageFile, gif: ImageFile, svg: ImageFile, webp: ImageFile, ico: ImageFile, bmp: ImageFile,
  pem: KeyFile, key: KeyFile, jks: KeyFile, p12: KeyFile, crt: KeyFile, cer: KeyFile, class: BinaryFile, bin: BinaryFile, so: BinaryFile, dll: BinaryFile, dylib: BinaryFile,
};

/** Files that are known by more than how their name ends. The first that fits counts. */
const byName: [RegExp, Icon][] = [
  [/^pom\.xml$|^maven-wrapper\.properties$/, Maven],
  [/\.gradle(\.kts)?$|^gradle(-wrapper)?\.properties$/, Gradle],
  [/^(mvnw|gradlew)$/, ShellFile],
  [/^(application|bootstrap)([-.].*)?\.(ya?ml|properties)$/, SpringFile],
  [/^messages(_.*)?\.properties$|_[a-z]{2}(_[A-Z]{2})?\.properties$/, BundleFile],
  [/(mapper|dao)\.xml$/i, MapperFile],
  [/^(dockerfile|containerfile)(\..*)?$|^(docker-)?compose([-.].*)?\.ya?ml$|^\.dockerignore$/i, DockerFile],
  [/^\.git(ignore|attributes|modules|keep)$/, GitFile],
  [/^(license|notice|copying)(\..*)?$/i, LicenseFile],
  [/^\.env(\..*)?$|^\.editorconfig$/, ConfigFile],
];

/** What stands for a file, by its name alone. */
export function fileSign(name: string): Icon {
  const base = name.split(/[\\/]/).pop() ?? name;
  return byName.find(([pattern]) => pattern.test(base))?.[1] ?? byEnd[extensionOf(base)] ?? TextFile;
}
