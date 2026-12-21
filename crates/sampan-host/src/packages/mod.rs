//! Direct declarations in build files. The effective dependency graph can
//! include inheritance, substitutions and exclusions, so it is never used
//! as a template to regenerate a build file. The caller applies one edit
//! through the normal editor history, after comparing the file version.

mod gradle;
mod maven;

use crate::files::{self, TextFile};
use crate::project::Project;
use crate::refactor::code::{CodeChange, TextEdit};
use crate::{ErrorCode, HostError, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::ops::Range;
use std::path::Path;
use ts_rs::TS;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct PackageEntry {
    /// group:artifact, or the repository id.
    pub name: String,
    /// Version (empty when managed), or repository URL.
    pub value: String,
    pub scope: String,
    pub repository: bool,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct PackageFile {
    pub file: TextFile,
    pub gradle: bool,
    pub entries: Vec<PackageEntry>,
    /// Declarations we cannot edit without interpreting code.
    pub skipped: usize,
}

#[derive(Debug, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct PackageChange {
    pub version: String,
    /// Index in PackageFile.entries. Empty when adding.
    pub index: Option<usize>,
    pub entry: PackageEntry,
    pub remove: bool,
}

#[derive(Default)]
struct Parsed {
    entries: Vec<(Range<usize>, PackageEntry)>,
    skipped: usize,
}

type Patch = (Range<usize>, String);

fn parse(path: &Path, text: &str) -> Result<Parsed> {
    match path.file_name().and_then(|s| s.to_str()) {
        Some("pom.xml") => maven::read(text),
        Some("build.gradle" | "build.gradle.kts") => gradle::read(text, path.ends_with("build.gradle")),
        _ => Err(HostError::invalid("expected a POM or Gradle build script")),
    }
}

pub fn read(path: &Path) -> Result<PackageFile> {
    let file = files::read(path)?;
    let parsed = parse(path, &file.text)?;
    Ok(PackageFile {
        file,
        gradle: !path.ends_with("pom.xml"),
        entries: parsed.entries.into_iter().map(|(_, entry)| entry).collect(),
        skipped: parsed.skipped,
    })
}

const MAVEN: &[&str] = &["compile", "provided", "runtime", "test"];
const GRADLE: &[&str] = &[
    "implementation",
    "api",
    "compileOnly",
    "runtimeOnly",
    "annotationProcessor",
    "testImplementation",
    "testCompileOnly",
    "testRuntimeOnly",
    "testAnnotationProcessor",
];

fn part(s: &str) -> bool {
    !s.is_empty() && s.len() <= 256 && s.chars().all(|c| c.is_ascii_alphanumeric() || ".-_".contains(c))
}

fn check(e: &PackageEntry, is_gradle: bool) -> Result<()> {
    if e.repository {
        let ok = url::Url::parse(&e.value).is_ok_and(|url| {
            matches!(url.scheme(), "https" | "http")
                && url.host_str().is_some()
                && url.username().is_empty()
                && url.password().is_none()
                && url.query().is_none()
                && url.fragment().is_none()
        });
        // Values are emitted as a literal in both Kotlin and Groovy.
        if !part(&e.name)
            || e.value.len() > 2048
            || !ok
            || e.value
                .chars()
                .any(|c| c.is_control() || c.is_whitespace() || "'\"$\\<>&".contains(c))
        {
            return Err(HostError::invalid(
                "use a repository id and an HTTP(S) URL without credentials, query or fragment",
            ));
        }
    } else {
        let scope = if is_gradle { GRADLE } else { MAVEN };
        let version = &e.value;
        let managed = !is_gradle
            && version
                .strip_prefix("${")
                .and_then(|v| v.strip_suffix('}'))
                .is_some_and(part);
        if !e.name.split_once(':').is_some_and(|(g, a)| part(g) && part(a))
            || !scope.contains(&e.scope.as_str())
            || !(version.is_empty()
                || managed
                || (version.len() <= 256
                    && version
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || ".-+_".contains(c))))
        {
            return Err(HostError::invalid(
                "invalid dependency coordinates, version or scope",
            ));
        }
    }
    Ok(())
}

/// Delete indentation and the newline only if nothing else is on the line.
fn removal(text: &str, range: Range<usize>) -> Patch {
    let start = text[..range.start].rfind('\n').map_or(0, |i| i + 1);
    let end = text[range.end..]
        .find('\n')
        .map_or(text.len(), |i| range.end + i + 1);
    if text[start..range.start].trim().is_empty() && text[range.end..end].trim().is_empty() {
        (start..end, String::new())
    } else {
        (range, String::new())
    }
}

fn indentation(text: &str, at: usize) -> &str {
    let line = text[..at].rsplit('\n').next().unwrap_or_default();
    &line[..line.len() - line.trim_start().len()]
}

fn plan(path: &Path, text: &str, request: &PackageChange) -> Result<Patch> {
    let parsed = parse(path, text)?;
    let original = request
        .index
        .map(|i| {
            parsed
                .entries
                .get(i)
                .ok_or_else(|| HostError::invalid("unknown declaration"))
        })
        .transpose()?;
    if request.remove {
        let (range, _) = original.ok_or_else(|| HostError::invalid("choose a declaration to remove"))?;
        return Ok(removal(text, range.clone()));
    }
    let e = &request.entry;
    let is_gradle = !path.ends_with("pom.xml");
    check(e, is_gradle)?;
    if let Some((_, old)) = original
        && old.repository != e.repository
    {
        return Err(HostError::invalid("the kind of declaration cannot change"));
    }
    for (i, (_, other)) in parsed.entries.iter().enumerate() {
        if Some(i) != request.index
            && other.repository == e.repository
            && (if e.repository {
                other.name == e.name || other.value.trim_end_matches('/') == e.value.trim_end_matches('/')
            } else {
                other.name == e.name && (!is_gradle || other.scope == e.scope)
            })
        {
            return Err(HostError::invalid("this declaration already exists"));
        }
    }
    let range = original.map(|(r, _)| r.clone());
    if is_gradle {
        gradle::edit(text, e, range, path.ends_with("build.gradle"))
    } else {
        maven::edit(text, e, range)
    }
}

pub fn change(path: &Path, request: PackageChange) -> Result<CodeChange> {
    let file = files::read(path)?;
    if file.version != request.version {
        return Err(HostError::new(ErrorCode::Conflict, "the build file has changed"));
    }
    let (range, replacement) = plan(path, &file.text, &request)?;
    let offset = |index| file.text[..index].encode_utf16().count();
    let edit = TextEdit {
        from: offset(range.start),
        to: offset(range.end),
        text: replacement,
    };
    Ok(CodeChange {
        select: vec![(edit.from, edit.from)],
        edits: vec![edit],
        ..CodeChange::default()
    })
}

#[derive(Debug, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct PackageCatalog {
    pub coordinates: Vec<String>,
    pub truncated: bool,
}

impl Project {
    /// Scan the local caches only on demand. Do not follow links or read the
    /// contents of POMs. Cap both the traversal and the answer on large caches.
    pub fn package_catalog(&self) -> PackageCatalog {
        let repo = self.maven_repository().with_gradle(&self.gradle_home());
        let mut items = BTreeSet::new();
        let mut visited = 0;
        let mut truncated = false;
        for (root, gradle) in [(Some(repo.root), false), (repo.gradle, true)] {
            let Some(root) = root else { continue };
            let walker = ignore::WalkBuilder::new(&root)
                .standard_filters(false)
                .follow_links(false)
                .max_depth(Some(24))
                .build();
            for entry in walker.flatten() {
                visited += 1;
                if visited > 250_000 || items.len() >= 20_000 {
                    truncated = true;
                    break;
                }
                let path = entry.path();
                if !entry.file_type().is_some_and(|t| t.is_file())
                    || path.extension().is_none_or(|x| x != "pom" && x != "jar")
                {
                    continue;
                }
                let Ok(relative) = path.strip_prefix(&root) else {
                    continue;
                };
                let parts = relative.iter().map(|p| p.to_string_lossy()).collect::<Vec<_>>();
                let (group, artifact, version) = match parts.as_slice() {
                    [g, a, v, _, _] if gradle => (g.to_string(), a, v),
                    [group @ .., a, v, _] if !gradle && !group.is_empty() => (group.join("."), a, v),
                    _ => continue,
                };
                if part(&group) && part(artifact) && !version.is_empty() {
                    items.insert(format!("{group}:{artifact}:{version}"));
                }
            }
        }
        let mut coordinates: Vec<_> = items.into_iter().collect();
        coordinates.sort_by(|a, b| match (a.rsplit_once(':'), b.rsplit_once(':')) {
            (Some((x, v)), Some((y, w))) => x.cmp(y).then_with(|| sampan_maven::compare_versions(w, v)),
            _ => a.cmp(b),
        });
        PackageCatalog {
            coordinates,
            truncated,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dep(gradle: bool) -> PackageEntry {
        PackageEntry {
            name: "org.example:lib".into(),
            value: "1.2.0".into(),
            scope: if gradle { "implementation" } else { "compile" }.into(),
            repository: false,
        }
    }
    fn repo() -> PackageEntry {
        PackageEntry {
            name: "team".into(),
            value: "https://packages.example.org/maven".into(),
            scope: String::new(),
            repository: true,
        }
    }
    fn apply(path: &str, source: &str, index: Option<usize>, entry: PackageEntry, remove: bool) -> String {
        let mut result = source.to_owned();
        let (range, patch) = plan(
            Path::new(path),
            source,
            &PackageChange {
                version: "".into(),
                index,
                entry,
                remove,
            },
        )
        .unwrap();
        result.replace_range(range, &patch);
        result
    }

    #[test]
    fn maven_keeps_dependency_management_exclusions_and_comments_intact() {
        let before = r#"<project xmlns="http://maven.apache.org/POM/4.0.0">
  <dependencyManagement><dependencies><dependency><artifactId>leave</artifactId></dependency></dependencies></dependencyManagement>
  <dependencies>
    <!-- keep -->
    <dependency>
      <groupId>org.example</groupId>
      <artifactId>lib</artifactId>
      <version>${project.version}</version>
      <exclusions><exclusion><artifactId>one</artifactId></exclusion></exclusions>
    </dependency>
  </dependencies>
</project>"#;
        let path = "pom.xml";
        let mut e = dep(false);
        e.scope = "test".into();
        let updated = apply(path, before, Some(0), e.clone(), false);
        assert!(updated.contains("<scope>test</scope>"));
        assert!(updated.contains("<version>1.2.0</version>"));
        assert!(
            updated.contains("<exclusions><exclusion><artifactId>one</artifactId></exclusion></exclusions>")
        );
        assert!(updated.contains("<!-- keep -->"));
        let repo_added = apply(path, &updated, None, repo(), false);
        assert_eq!(maven::read(&repo_added).unwrap().entries[1].1, repo());
        let removed = apply(path, &repo_added, Some(0), e, true);
        assert!(removed.contains("<artifactId>leave</artifactId>"));
        assert!(!removed.contains("org.example"));
        assert_eq!(maven::read(&removed).unwrap().entries.len(), 1);
    }

    #[test]
    fn supports_empty_maven_sections_and_managed_versions() {
        for sample in [
            "<project><dependencies /></project>",
            "<project>\n</project>",
            "<project><dependencies></dependencies></project>",
        ] {
            let mut entry = dep(false);
            entry.value.clear();
            let after = apply("pom.xml", sample, None, entry.clone(), false);
            assert!(!after.contains("<version>"));
            assert_eq!(maven::read(&after).unwrap().entries[0].1, entry);
        }
    }

    #[test]
    fn gradle_keeps_nested_code_and_matches_both_dialects() {
        for path in ["build.gradle", "build.gradle.kts"] {
            let groovy = path == "build.gradle";
            let sample = "// ⛵ 舢板\nsubprojects { dependencies { api(\"a:b:v\") } }\ndependencies {\n    implementation(libs.abc)\n    api(\"g:a:v\") { exclude(group = \"a\") }\n}\n";
            let after = apply(path, sample, None, dep(true), false);
            assert_eq!(gradle::read(&after, groovy).unwrap().skipped, 2);
            assert_eq!(gradle::read(&after, groovy).unwrap().entries[0].1, dep(true));
            let second = apply(path, &after, None, repo(), false);
            assert_eq!(gradle::read(&second, groovy).unwrap().entries[1].1, repo());
            let updated = apply(
                path,
                &second,
                Some(0),
                PackageEntry {
                    value: "2".into(),
                    ..dep(true)
                },
                false,
            );
            assert!(updated.contains("org.example:lib:2"));
            let gone = apply(path, &updated, Some(0), dep(true), true);
            assert!(gone.starts_with(sample));
        }
    }

    #[test]
    fn rejects_duplicates_script_injection_and_embedded_credentials() {
        let mut e = dep(true);
        e.value = "1\") ; exec {}".into();
        assert!(check(&e, true).is_err());
        for bad in [
            "file:///tmp",
            "https://user:token@example.org",
            "https://example.org/$secret",
            "https://example.org/?token=key",
            "https://example.org/\n",
        ] {
            assert!(
                check(
                    &PackageEntry {
                        value: bad.into(),
                        ..repo()
                    },
                    true
                )
                .is_err()
            );
        }
        let file = apply("pom.xml", "<project></project>", None, dep(false), false);
        let request = PackageChange {
            entry: dep(false),
            version: String::new(),
            index: None,
            remove: false,
        };
        assert!(plan(Path::new("pom.xml"), &file, &request).is_err());
    }
}
