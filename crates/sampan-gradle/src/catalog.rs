//! Version catalogs: `gradle/libs.versions.toml` and catalogs that the
//! settings script builds.

use std::collections::HashMap;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Library {
    pub group: String,
    pub name: String,
    pub version: Option<String>,
}

/// One catalog. Aliases are kept the way accessors name them: `boot-web`,
/// `boot_web` and `boot.web` all become `boot.web`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Catalog {
    pub versions: HashMap<String, String>,
    pub libraries: HashMap<String, Library>,
    pub bundles: HashMap<String, Vec<String>>,
    pub plugins: HashMap<String, (String, Option<String>)>,
}

/// What an accessor such as `libs.boot.web` stands for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Entry<'a> {
    Library(&'a Library),
    Bundle(Vec<&'a Library>),
    Version(&'a str),
    Plugin(&'a str, Option<&'a str>),
}

pub fn alias(text: &str) -> String {
    text.replace(['-', '_'], ".")
}

impl Catalog {
    pub fn read(text: &str) -> Result<Catalog, String> {
        let table: toml::Table = text
            .parse()
            .map_err(|e: toml::de::Error| e.message().to_owned())?;
        let mut catalog = Catalog::default();
        let section = |name: &str| table.get(name).and_then(toml::Value::as_table);
        for (name, value) in section("versions").into_iter().flatten() {
            if let Some(version) = rich_version(value) {
                catalog.versions.insert(alias(name), version);
            }
        }
        for (name, value) in section("libraries").into_iter().flatten() {
            if let Some(library) = catalog.library(value) {
                catalog.libraries.insert(alias(name), library);
            }
        }
        for (name, value) in section("bundles").into_iter().flatten() {
            let members = value.as_array().into_iter().flatten();
            let members = members.filter_map(toml::Value::as_str).map(alias).collect();
            catalog.bundles.insert(alias(name), members);
        }
        for (name, value) in section("plugins").into_iter().flatten() {
            let plugin = match value {
                toml::Value::String(text) => match text.split_once(':') {
                    Some((id, version)) => (id.to_owned(), Some(version.to_owned())),
                    None => (text.clone(), None),
                },
                toml::Value::Table(t) => {
                    let Some(id) = t.get("id").and_then(toml::Value::as_str) else {
                        continue;
                    };
                    (id.to_owned(), catalog.version_of(t))
                }
                _ => continue,
            };
            catalog.plugins.insert(alias(name), plugin);
        }
        Ok(catalog)
    }

    fn library(&self, value: &toml::Value) -> Option<Library> {
        match value {
            toml::Value::String(text) => {
                let mut parts = text.splitn(3, ':');
                Some(Library {
                    group: parts.next()?.to_owned(),
                    name: parts.next()?.to_owned(),
                    version: parts.next().map(str::to_owned),
                })
            }
            toml::Value::Table(t) => {
                let text = |key: &str| t.get(key).and_then(toml::Value::as_str);
                let (group, name) = match text("module") {
                    Some(module) => module.split_once(':')?,
                    None => (text("group")?, text("name")?),
                };
                Some(Library {
                    group: group.to_owned(),
                    name: name.to_owned(),
                    version: self.version_of(t),
                })
            }
            _ => None,
        }
    }

    /// `version = "1"`, `version.ref = "x"` and rich versions.
    fn version_of(&self, table: &toml::Table) -> Option<String> {
        match table.get("version")? {
            toml::Value::Table(v) if v.contains_key("ref") => {
                let name = v.get("ref")?.as_str()?;
                self.versions.get(&alias(name)).cloned()
            }
            other => rich_version(other),
        }
    }

    pub fn entry(&self, path: &[String]) -> Option<Entry<'_>> {
        let (first, rest) = path.split_first()?;
        let key = |parts: &[String]| parts.join(".");
        Some(match first.as_str() {
            "versions" => Entry::Version(self.versions.get(&key(rest))?),
            "bundles" => {
                let members = self.bundles.get(&key(rest))?;
                Entry::Bundle(members.iter().filter_map(|m| self.libraries.get(m)).collect())
            }
            "plugins" => {
                let (id, version) = self.plugins.get(&key(rest))?;
                Entry::Plugin(id, version.as_deref())
            }
            _ => Entry::Library(self.libraries.get(&key(path))?),
        })
    }
}

/// `"1.0"`, or the version a rich version settles on.
fn rich_version(value: &toml::Value) -> Option<String> {
    match value {
        toml::Value::String(text) => Some(text.clone()),
        toml::Value::Table(t) => ["strictly", "require", "prefer"]
            .iter()
            .find_map(|key| t.get(*key)?.as_str())
            .map(gradle_range),
        _ => None,
    }
}

/// Gradle also writes ranges with brackets that point outwards: `[1.0,2.0[`.
pub fn gradle_range(text: &str) -> String {
    let text = text.trim();
    let Some(last) = text.chars().last() else {
        return String::new();
    };
    if !text.contains(',') || !matches!(text.chars().next(), Some('[' | ']' | '(')) {
        return text.to_owned();
    }
    let open = match text.chars().next() {
        Some(']') => '(',
        Some(c) => c,
        None => '[',
    };
    let close = if last == '[' { ')' } else { last };
    format!("{open}{}{close}", &text[1..text.len() - 1])
}

#[cfg(test)]
mod tests {
    use super::*;

    const TOML: &str = r#"
[versions]
boot = "3.2.0"
guava = { strictly = "[32.0,33.0[", prefer = "32.1.3-jre" }

[libraries]
boot-web = { module = "org.springframework.boot:spring-boot-starter-web", version.ref = "boot" }
boot_test = { group = "org.springframework.boot", name = "spring-boot-starter-test", version = "3.2.0" }
lombok = { module = "org.projectlombok:lombok" }
commons-lang3 = "org.apache.commons:commons-lang3:3.14.0"
guava = { module = "com.google.guava:guava", version.ref = "guava" }

[bundles]
web = ["boot-web", "commons-lang3"]

[plugins]
boot = { id = "org.springframework.boot", version.ref = "boot" }
dm = "io.spring.dependency-management:1.1.4"
"#;

    #[test]
    fn reads_every_part() {
        let catalog = Catalog::read(TOML).unwrap();
        let path = |text: &str| text.split('.').map(str::to_owned).collect::<Vec<_>>();
        let web = Library {
            group: "org.springframework.boot".into(),
            name: "spring-boot-starter-web".into(),
            version: Some("3.2.0".into()),
        };
        assert_eq!(catalog.entry(&path("boot.web")), Some(Entry::Library(&web)));
        let Some(Entry::Library(test)) = catalog.entry(&path("boot.test")) else {
            panic!();
        };
        assert_eq!(test.version.as_deref(), Some("3.2.0"));
        let Some(Entry::Library(lombok)) = catalog.entry(&path("lombok")) else {
            panic!();
        };
        assert_eq!(lombok.version, None);
        let Some(Entry::Bundle(bundle)) = catalog.entry(&path("bundles.web")) else {
            panic!();
        };
        assert_eq!(bundle.len(), 2);
        assert_eq!(
            catalog.entry(&path("versions.boot")),
            Some(Entry::Version("3.2.0"))
        );
        assert_eq!(
            catalog.entry(&path("plugins.boot")),
            Some(Entry::Plugin("org.springframework.boot", Some("3.2.0")))
        );
        assert_eq!(
            catalog.entry(&path("plugins.dm")),
            Some(Entry::Plugin("io.spring.dependency-management", Some("1.1.4")))
        );
        let Some(Entry::Library(guava)) = catalog.entry(&path("guava")) else {
            panic!();
        };
        assert_eq!(guava.version.as_deref(), Some("[32.0,33.0)"));
        assert_eq!(catalog.entry(&path("nothing")), None);
    }

    #[test]
    fn says_what_is_wrong() {
        assert!(Catalog::read("[libraries\n").is_err());
        assert_eq!(gradle_range("]1.0,2.0]"), "(1.0,2.0]");
        assert_eq!(gradle_range("1.0"), "1.0");
    }
}
