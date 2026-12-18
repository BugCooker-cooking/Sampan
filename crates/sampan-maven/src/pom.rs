//! A POM file as written, before inheritance and interpolation.

use indexmap::IndexMap;
use roxmltree::{Document, Node};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, thiserror::Error)]
pub enum PomError {
    #[error("cannot read {0}: {1}")]
    Read(PathBuf, String),
    #[error("{0} is not valid XML: {1}")]
    Xml(PathBuf, String),
    #[error("{0} is not a Maven POM")]
    NotAPom(PathBuf),
}

#[derive(Debug, Clone, Default)]
pub struct RawPom {
    pub path: PathBuf,
    pub group_id: Option<String>,
    pub artifact_id: Option<String>,
    pub version: Option<String>,
    pub packaging: Option<String>,
    pub name: Option<String>,
    pub parent: Option<ParentRef>,
    pub relocation: Option<Relocation>,
    pub profiles: Vec<RawProfile>,
    /// The ids of the profiles that were merged in.
    pub active_profiles: Vec<String>,
    /// What a profile can contribute as well.
    pub base: RawBase,
}

#[derive(Debug, Clone, Default)]
pub struct RawBase {
    pub modules: Vec<String>,
    pub properties: IndexMap<String, String>,
    pub dependencies: Vec<RawDependency>,
    pub managed: Vec<RawDependency>,
    pub build: RawBuild,
}

#[derive(Debug, Clone)]
pub struct ParentRef {
    pub group_id: String,
    pub artifact_id: String,
    pub version: String,
    /// `None` when the element is empty, which means "only the repository".
    pub relative_path: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct Relocation {
    pub group_id: Option<String>,
    pub artifact_id: Option<String>,
    pub version: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct RawDependency {
    pub group_id: String,
    pub artifact_id: String,
    pub version: Option<String>,
    pub kind: Option<String>,
    pub classifier: Option<String>,
    pub scope: Option<String>,
    pub optional: Option<String>,
    pub system_path: Option<String>,
    pub exclusions: Vec<(String, String)>,
}

#[derive(Debug, Clone, Default)]
pub struct RawProfile {
    pub id: String,
    pub active_by_default: bool,
    pub jdk: Option<String>,
    pub os: Option<OsCondition>,
    pub property: Option<(String, Option<String>)>,
    pub file_exists: Option<String>,
    pub file_missing: Option<String>,
    pub base: RawBase,
}

#[derive(Debug, Clone, Default)]
pub struct OsCondition {
    pub name: Option<String>,
    pub family: Option<String>,
    pub arch: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct RawBuild {
    pub source_directory: Option<String>,
    pub test_source_directory: Option<String>,
    pub final_name: Option<String>,
    pub resources: Option<Vec<RawResource>>,
    pub test_resources: Option<Vec<RawResource>>,
    pub plugins: Vec<RawPlugin>,
    pub managed_plugins: Vec<RawPlugin>,
}

#[derive(Debug, Clone, Default)]
pub struct RawResource {
    pub directory: String,
    pub target_path: Option<String>,
    pub filtering: Option<String>,
    pub includes: Vec<String>,
    pub excludes: Vec<String>,
}

#[derive(Debug, Clone, Default)]
pub struct RawPlugin {
    pub artifact_id: String,
    pub config: Option<Config>,
    pub executions: Vec<(Vec<String>, Option<Config>)>,
}

/// Free-form plugin configuration.
#[derive(Debug, Clone, Default)]
pub struct Config {
    pub name: String,
    pub text: String,
    pub children: Vec<Config>,
}

impl Config {
    pub fn get(&self, name: &str) -> Option<&Config> {
        self.children.iter().find(|c| c.name == name)
    }
}

impl RawPom {
    pub fn read(path: &Path) -> Result<Self, PomError> {
        let bytes = std::fs::read(path).map_err(|e| PomError::Read(path.to_path_buf(), e.to_string()))?;
        Self::parse(&decode(&bytes), path)
    }

    pub fn parse(text: &str, path: &Path) -> Result<Self, PomError> {
        // Some old POMs use HTML entities such as `&oslash;` without declaring
        // them. Maven tolerates that; they only occur in names of people.
        let cleaned;
        let doc = match Document::parse(text) {
            Ok(doc) => doc,
            Err(roxmltree::Error::UnknownEntityReference(..)) => {
                cleaned = drop_unknown_entities(text);
                Document::parse(&cleaned).map_err(|e| PomError::Xml(path.to_path_buf(), e.to_string()))?
            }
            Err(e) => return Err(PomError::Xml(path.to_path_buf(), e.to_string())),
        };
        let project = doc.root_element();
        if project.tag_name().name() != "project" {
            return Err(PomError::NotAPom(path.to_path_buf()));
        }
        let parent = child(project, "parent").map(|p| ParentRef {
            group_id: text_of(p, "groupId").unwrap_or_default(),
            artifact_id: text_of(p, "artifactId").unwrap_or_default(),
            version: text_of(p, "version").unwrap_or_default(),
            relative_path: match child(p, "relativePath") {
                None => Some("../pom.xml".to_owned()),
                Some(node) => Some(content(node)).filter(|t| !t.is_empty()),
            },
        });
        let relocation = child(project, "distributionManagement")
            .and_then(|d| child(d, "relocation"))
            .map(|r| Relocation {
                group_id: text_of(r, "groupId"),
                artifact_id: text_of(r, "artifactId"),
                version: text_of(r, "version"),
            });
        Ok(RawPom {
            path: path.to_path_buf(),
            group_id: text_of(project, "groupId"),
            artifact_id: text_of(project, "artifactId"),
            version: text_of(project, "version"),
            packaging: text_of(project, "packaging"),
            name: text_of(project, "name"),
            parent,
            relocation,
            profiles: list(project, "profiles", "profile").map(profile).collect(),
            active_profiles: Vec::new(),
            base: base(project),
        })
    }
}

/// Honours the encoding in the XML declaration. Everything that is not UTF-8
/// and names no encoding is read as GB18030 if possible, then as Latin-1.
fn decode(bytes: &[u8]) -> String {
    let head = String::from_utf8_lossy(&bytes[..bytes.len().min(200)]).into_owned();
    let declared = head
        .split_once("encoding=")
        .and_then(|(_, rest)| rest.get(1..)?.split(['"', '\'']).next().map(str::to_owned))
        .and_then(|label| encoding_rs::Encoding::for_label(label.as_bytes()));
    let text = match (std::str::from_utf8(bytes), declared) {
        (Ok(text), _) => text.to_owned(),
        (Err(_), Some(encoding)) if encoding != encoding_rs::UTF_8 => encoding.decode(bytes).0.into_owned(),
        (Err(_), _) => {
            match encoding_rs::GB18030.decode_without_bom_handling_and_without_replacement(bytes) {
                Some(text) => text.into_owned(),
                None => bytes.iter().map(|&b| b as char).collect(),
            }
        }
    };
    text.trim_start_matches('\u{feff}').trim_start().to_owned()
}

fn drop_unknown_entities(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find('&') {
        out.push_str(&rest[..start]);
        rest = &rest[start..];
        let end = rest
            .find(';')
            .filter(|&e| rest[1..e].chars().all(|c| c.is_ascii_alphanumeric()));
        match end {
            Some(end) if !matches!(&rest[1..end], "amp" | "lt" | "gt" | "quot" | "apos") => {
                rest = &rest[end + 1..]
            }
            _ => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

fn child<'a, 'i>(node: Node<'a, 'i>, name: &str) -> Option<Node<'a, 'i>> {
    node.children()
        .find(|c| c.is_element() && c.tag_name().name() == name)
}

/// The text of an element without surrounding space. Comments split text into
/// several nodes, so all of them are joined.
fn content(node: Node) -> String {
    node.children()
        .filter(|c| c.is_text())
        .filter_map(|c| c.text())
        .collect::<String>()
        .trim()
        .to_owned()
}

fn text_of(node: Node, name: &str) -> Option<String> {
    child(node, name).map(content).filter(|t| !t.is_empty())
}

fn list<'a, 'i: 'a>(node: Node<'a, 'i>, outer: &str, inner: &'a str) -> impl Iterator<Item = Node<'a, 'i>> {
    child(node, outer)
        .into_iter()
        .flat_map(|n| n.children())
        .filter(move |c| c.is_element() && c.tag_name().name() == inner)
}

fn texts(node: Node, outer: &str, inner: &str) -> Vec<String> {
    list(node, outer, inner)
        .map(content)
        .filter(|t| !t.is_empty())
        .collect()
}

fn base(node: Node) -> RawBase {
    RawBase {
        modules: texts(node, "modules", "module"),
        properties: child(node, "properties")
            .into_iter()
            .flat_map(|p| p.children())
            .filter(|c| c.is_element())
            .map(|c| (c.tag_name().name().to_owned(), content(c)))
            .collect(),
        dependencies: list(node, "dependencies", "dependency").map(dependency).collect(),
        managed: child(node, "dependencyManagement")
            .into_iter()
            .flat_map(|m| list(m, "dependencies", "dependency"))
            .map(dependency)
            .collect(),
        build: child(node, "build").map(build).unwrap_or_default(),
    }
}

fn dependency(node: Node) -> RawDependency {
    RawDependency {
        group_id: text_of(node, "groupId").unwrap_or_default(),
        artifact_id: text_of(node, "artifactId").unwrap_or_default(),
        version: text_of(node, "version"),
        kind: text_of(node, "type"),
        classifier: text_of(node, "classifier"),
        scope: text_of(node, "scope"),
        optional: text_of(node, "optional"),
        system_path: text_of(node, "systemPath"),
        exclusions: list(node, "exclusions", "exclusion")
            .map(|e| {
                let part = |name| text_of(e, name).unwrap_or_else(|| "*".to_owned());
                (part("groupId"), part("artifactId"))
            })
            .collect(),
    }
}

fn build(node: Node) -> RawBuild {
    let resources = |outer: &str, inner: &str| {
        child(node, outer).map(|_| {
            list(node, outer, inner)
                .map(|r| RawResource {
                    directory: text_of(r, "directory").unwrap_or_default(),
                    target_path: text_of(r, "targetPath"),
                    filtering: text_of(r, "filtering"),
                    includes: texts(r, "includes", "include"),
                    excludes: texts(r, "excludes", "exclude"),
                })
                .collect()
        })
    };
    RawBuild {
        source_directory: text_of(node, "sourceDirectory"),
        test_source_directory: text_of(node, "testSourceDirectory"),
        final_name: text_of(node, "finalName"),
        resources: resources("resources", "resource"),
        test_resources: resources("testResources", "testResource"),
        plugins: list(node, "plugins", "plugin").map(plugin).collect(),
        managed_plugins: child(node, "pluginManagement")
            .into_iter()
            .flat_map(|m| list(m, "plugins", "plugin"))
            .map(plugin)
            .collect(),
    }
}

fn plugin(node: Node) -> RawPlugin {
    RawPlugin {
        artifact_id: text_of(node, "artifactId").unwrap_or_default(),
        config: child(node, "configuration").map(config),
        executions: list(node, "executions", "execution")
            .map(|e| (texts(e, "goals", "goal"), child(e, "configuration").map(config)))
            .collect(),
    }
}

fn config(node: Node) -> Config {
    Config {
        name: node.tag_name().name().to_owned(),
        text: content(node),
        children: node.children().filter(|c| c.is_element()).map(config).collect(),
    }
}

fn profile(node: Node) -> RawProfile {
    let activation = child(node, "activation");
    let nested = |name: &str| activation.and_then(|a| child(a, name));
    RawProfile {
        id: text_of(node, "id").unwrap_or_default(),
        active_by_default: activation
            .and_then(|a| text_of(a, "activeByDefault"))
            .is_some_and(|v| v == "true"),
        jdk: activation.and_then(|a| text_of(a, "jdk")),
        os: nested("os").map(|o| OsCondition {
            name: text_of(o, "name"),
            family: text_of(o, "family"),
            arch: text_of(o, "arch"),
        }),
        property: nested("property").and_then(|p| Some((text_of(p, "name")?, text_of(p, "value")))),
        file_exists: nested("file").and_then(|f| text_of(f, "exists")),
        file_missing: nested("file").and_then(|f| text_of(f, "missing")),
        base: base(node),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_what_a_spring_boot_module_declares() {
        let pom = RawPom::parse(
            r#"<?xml version="1.0"?>
            <project xmlns="http://maven.apache.org/POM/4.0.0">
              <parent><groupId>g</groupId><artifactId>p</artifactId><version>1</version><relativePath/></parent>
              <artifactId>app</artifactId>
              <properties><java.version>17</java.version><empty/></properties>
              <dependencies>
                <dependency><groupId>a</groupId><artifactId>b</artifactId>
                  <version>1.<!-- split -->2</version>
                  <exclusions><exclusion><groupId>x</groupId><artifactId>*</artifactId></exclusion></exclusions>
                </dependency>
              </dependencies>
              <build><plugins><plugin><artifactId>maven-compiler-plugin</artifactId>
                <configuration><compilerArgs><arg>-Xlint</arg></compilerArgs></configuration>
              </plugin></plugins></build>
            </project>"#,
            Path::new("pom.xml"),
        )
        .unwrap();
        assert_eq!(pom.parent.unwrap().relative_path, None);
        assert_eq!(pom.base.properties["java.version"], "17");
        assert_eq!(pom.base.properties["empty"], "");
        assert_eq!(pom.base.dependencies[0].version.as_deref(), Some("1.2"));
        assert_eq!(
            pom.base.dependencies[0].exclusions,
            [("x".to_owned(), "*".to_owned())]
        );
        let config = pom.base.build.plugins[0].config.as_ref().unwrap();
        assert_eq!(config.get("compilerArgs").unwrap().children[0].text, "-Xlint");
    }

    #[test]
    fn undeclared_html_entities_do_not_break_old_poms() {
        let text = "<project><name>S&oslash;ren &amp; co</name><artifactId>x</artifactId></project>";
        let pom = RawPom::parse(text, Path::new("pom.xml")).unwrap();
        assert_eq!(pom.name.as_deref(), Some("Sren & co"));
    }

    #[test]
    fn decodes_the_declared_encoding() {
        let (bytes, _, _) = encoding_rs::GBK
            .encode("<?xml version=\"1.0\" encoding=\"GBK\"?><project><name>商城</name></project>");
        assert!(decode(&bytes).contains("商城"));
    }
}
