//! Effective models: a POM with its parents, profiles, properties and imported
//! BOMs applied, the way `mvn help:effective-pom` would print it.

use crate::pom::{Config, PomError, RawBase, RawDependency, RawPom, RawProfile};
use crate::version;
use indexmap::IndexMap;
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use ts_rs::TS;

const MAX_DEPTH: usize = 40;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum Scope {
    Compile,
    Runtime,
    Provided,
    Test,
    System,
    Import,
}

impl Scope {
    fn parse(text: &str) -> Option<Self> {
        Some(match text {
            "compile" => Scope::Compile,
            "runtime" => Scope::Runtime,
            "provided" => Scope::Provided,
            "test" => Scope::Test,
            "system" => Scope::System,
            "import" => Scope::Import,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Coordinates {
    pub group_id: String,
    pub artifact_id: String,
    pub version: String,
    pub extension: String,
    pub classifier: Option<String>,
}

impl std::fmt::Display for Coordinates {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}:{}:{}", self.group_id, self.artifact_id, self.version)?;
        match &self.classifier {
            Some(c) => write!(f, ":{c}"),
            None => Ok(()),
        }
    }
}

/// The facts about this computer that profiles and properties can refer to.
#[derive(Debug, Clone)]
pub struct Environment {
    pub java_version: String,
    pub java_home: Option<PathBuf>,
    pub user_home: PathBuf,
    /// Profiles turned on by name, or off with `!` in front, as after `-P`.
    pub profiles: Vec<String>,
    pub os_name: &'static str,
    pub os_arch: &'static str,
}

impl Environment {
    pub fn new(java_version: impl Into<String>, java_home: Option<PathBuf>, user_home: PathBuf) -> Self {
        Environment {
            java_version: java_version.into(),
            java_home,
            user_home,
            profiles: Vec::new(),
            os_name: if cfg!(target_os = "macos") {
                "mac os x"
            } else if cfg!(windows) {
                "windows"
            } else {
                "linux"
            },
            os_arch: match std::env::consts::ARCH {
                "x86_64" => "amd64",
                other => other,
            },
        }
    }

    fn property(&self, name: &str) -> Option<String> {
        Some(match name {
            "java.version" => self.java_version.clone(),
            "java.home" => self.java_home.as_ref()?.display().to_string(),
            "java.specification.version" => {
                let major = self.java_version.split('.').next()?;
                if major == "1" { "1.8".into() } else { major.into() }
            }
            "user.home" => self.user_home.display().to_string(),
            "os.name" => self.os_name.to_owned(),
            "os.arch" => self.os_arch.to_owned(),
            "file.separator" => std::path::MAIN_SEPARATOR.to_string(),
            _ => return std::env::var(name.strip_prefix("env.")?).ok(),
        })
    }

    fn is_family(&self, family: &str) -> bool {
        match family {
            "mac" => self.os_name.contains("mac"),
            "windows" => self.os_name.contains("windows"),
            "unix" => !self.os_name.contains("windows"),
            other => self.os_name.contains(other),
        }
    }
}

/// The local repository, normally `~/.m2/repository`, and for Gradle projects
/// also Gradle's cache.
#[derive(Debug, Clone)]
pub struct Repository {
    pub root: PathBuf,
    /// Gradle's cache of downloaded files, `caches/modules-2/files-2.1`. It is
    /// searched first.
    pub gradle: Option<PathBuf>,
}

impl Repository {
    /// Honours `<localRepository>` in the user's `settings.xml`.
    pub fn for_user(home: &Path) -> Self {
        Self::configured(home, None, None)
    }

    /// The repository a chosen `settings.xml` names, or the one that was
    /// chosen itself.
    pub fn configured(home: &Path, settings: Option<&Path>, chosen: Option<&Path>) -> Self {
        let root = match chosen {
            Some(dir) => dir.to_path_buf(),
            None => Self::named_in(home, settings).unwrap_or_else(|| home.join(".m2/repository")),
        };
        Repository { root, gradle: None }
    }

    /// The `<localRepository>` of a `settings.xml`, normally `~/.m2/settings.xml`.
    pub fn named_in(home: &Path, settings: Option<&Path>) -> Option<PathBuf> {
        let file = settings.map_or_else(|| home.join(".m2/settings.xml"), Path::to_path_buf);
        std::fs::read_to_string(file).ok().and_then(|text| {
            let doc = roxmltree::Document::parse(&text).ok()?;
            let node = doc
                .root_element()
                .children()
                .find(|c| c.tag_name().name() == "localRepository")?;
            let path = node
                .text()?
                .trim()
                .replace("${user.home}", &home.to_string_lossy());
            (!path.is_empty()).then(|| PathBuf::from(path))
        })
    }

    /// Also searches the cache in the Gradle user home, normally `~/.gradle`.
    pub fn with_gradle(mut self, gradle_home: &Path) -> Self {
        self.gradle = Some(gradle_home.join("caches/modules-2/files-2.1"));
        self
    }

    /// Gradle keeps each file of a version in a folder named after its hash.
    fn gradle_dirs(&self, c: &Coordinates) -> Vec<PathBuf> {
        let Some(cache) = &self.gradle else {
            return Vec::new();
        };
        let version = cache.join(&c.group_id).join(&c.artifact_id).join(&c.version);
        let mut dirs: Vec<PathBuf> = std::fs::read_dir(version)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_dir())
            .collect();
        // A file that was downloaded again is in the newest folder.
        dirs.sort_by_key(|d| std::cmp::Reverse(d.metadata().and_then(|m| m.modified()).ok()));
        dirs
    }

    fn dir(&self, group: &str, artifact: &str) -> PathBuf {
        group
            .split('.')
            .fold(self.root.clone(), |dir, part| dir.join(part))
            .join(artifact)
    }

    pub fn pom(&self, group: &str, artifact: &str, version: &str) -> Option<PathBuf> {
        self.existing(&Coordinates {
            group_id: group.into(),
            artifact_id: artifact.into(),
            version: version.into(),
            extension: "pom".into(),
            classifier: None,
        })
    }

    /// Where the artifact is stored, if it has been downloaded.
    pub fn existing(&self, c: &Coordinates) -> Option<PathBuf> {
        let mut dirs = self.gradle_dirs(c);
        dirs.push(self.dir(&c.group_id, &c.artifact_id).join(&c.version));
        dirs.into_iter().find_map(|dir| Self::stored_in(&dir, c))
    }

    fn stored_in(dir: &Path, c: &Coordinates) -> Option<PathBuf> {
        let tail = match &c.classifier {
            Some(classifier) => format!("-{classifier}.{}", c.extension),
            None => format!(".{}", c.extension),
        };
        let file = dir.join(format!("{}-{}{tail}", c.artifact_id, c.version));
        if file.is_file() {
            return Some(file);
        }
        // Snapshots from a remote repository are stored with a timestamp.
        let base = format!("{}-{}-", c.artifact_id, c.version.strip_suffix("-SNAPSHOT")?);
        std::fs::read_dir(dir)
            .ok()?
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.file_name().and_then(|n| n.to_str()).is_some_and(|n| {
                    n.strip_prefix(&base)
                        .and_then(|n| n.strip_suffix(&tail))
                        .is_some_and(|stamp| {
                            stamp.starts_with(|c: char| c.is_ascii_digit())
                                && !stamp.contains(char::is_alphabetic)
                        })
                })
            })
            .max()
    }

    /// RELEASE and LATEST refer to repository metadata, not necessarily the
    /// highest folder on disk. Never substitute an older jar for a missing one.
    fn marker(&self, group: &str, artifact: &str, marker: &str) -> Option<String> {
        let entries = std::fs::read_dir(self.dir(group, artifact)).ok()?;
        let mut best = None;
        for entry in entries.flatten() {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if !name.starts_with("maven-metadata-")
                || !name.ends_with(".xml")
                || !entry.file_type().is_ok_and(|t| t.is_file())
            {
                continue;
            }
            let Ok(xml) = std::fs::read_to_string(entry.path()) else {
                continue;
            };
            let Ok(doc) = roxmltree::Document::parse(&xml) else {
                continue;
            };
            let root = doc.root_element();
            if !root.has_tag_name("metadata") {
                continue;
            }
            let Some(info) = root.children().find(|n| n.has_tag_name("versioning")) else {
                continue;
            };
            let value = |tag: &str| {
                info.children()
                    .find(|n| n.has_tag_name(tag))
                    .and_then(|n| n.text())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
            };
            let date = value("lastUpdated").unwrap_or("");
            for tag in ["release", "latest"] {
                if tag == "latest" && marker != "LATEST" {
                    continue;
                }
                let Some(v) = value(tag) else { continue };
                if matches!(v, "." | ".." | "RELEASE" | "LATEST")
                    || v.contains(['/', '\\', ':'])
                    || (tag == "release" && v.ends_with("-SNAPSHOT"))
                {
                    continue;
                }
                // Prefer an explicit latest to the release fallback, then the
                // freshest mirror. Equal timestamps must not depend on readdir.
                let key = (tag == "latest", date.to_owned(), v.to_owned());
                if best.as_ref().is_none_or(|old| key > *old) {
                    best = Some(key);
                }
            }
        }
        best.map(|(_, _, version)| version)
    }

    /// The version named by cached metadata, or the newest downloaded version inside a range.
    pub fn newest_in(&self, group: &str, artifact: &str, range: &str) -> Option<String> {
        if matches!(range, "RELEASE" | "LATEST") {
            return self.marker(group, artifact, range);
        }
        self.versions(group, artifact)
            .into_iter()
            .find(|v| version::in_range(range, v))
    }

    /// All versions that were downloaded, the newest first. Of some there may
    /// only be the POM.
    pub fn versions(&self, group: &str, artifact: &str) -> Vec<String> {
        let gradle = self.gradle.as_ref().map(|cache| cache.join(group).join(artifact));
        let mut all: Vec<String> = [Some(self.dir(group, artifact)), gradle]
            .into_iter()
            .flatten()
            .flat_map(|dir| std::fs::read_dir(dir).into_iter().flatten().flatten())
            .filter(|e| e.path().is_dir())
            .filter_map(|e| e.file_name().into_string().ok())
            .collect();
        all.sort_by(|a, b| version::compare(b, a));
        all.dedup();
        all
    }
}

pub type Exclusions = Arc<[(String, String)]>;

/// A dependency with all properties filled in.
#[derive(Debug, Clone)]
pub struct Declared {
    pub group_id: String,
    pub artifact_id: String,
    pub version: Option<String>,
    pub kind: String,
    pub classifier: Option<String>,
    pub scope: Option<Scope>,
    pub optional: bool,
    pub system_path: Option<String>,
    pub exclusions: Exclusions,
}

/// Group, artifact, type and classifier: what dependency management matches on.
pub type Key = (String, String, String, Option<String>);

impl Declared {
    pub fn key(&self) -> Key {
        (
            self.group_id.clone(),
            self.artifact_id.clone(),
            self.kind.clone(),
            self.classifier.clone(),
        )
    }

    pub fn coordinates(&self, version: &str) -> Coordinates {
        let (extension, implied) = match self.kind.as_str() {
            "jar" | "bundle" | "ejb" | "maven-plugin" | "eclipse-plugin" => ("jar", None),
            "test-jar" => ("jar", Some("tests")),
            "java-source" => ("jar", Some("sources")),
            "ejb-client" => ("jar", Some("client")),
            other => (other, None),
        };
        Coordinates {
            group_id: self.group_id.clone(),
            artifact_id: self.artifact_id.clone(),
            version: version.to_owned(),
            extension: extension.to_owned(),
            classifier: self.classifier.clone().or_else(|| implied.map(str::to_owned)),
        }
    }
}

/// A POM with its ancestors. Enough to name it and to fill in properties.
#[derive(Debug)]
pub struct Lineage {
    pub group_id: String,
    pub artifact_id: String,
    pub version: String,
    /// The POM itself first, the oldest ancestor last.
    pub layers: Vec<Arc<RawPom>>,
    properties: HashMap<String, String>,
    environment: Arc<Environment>,
    /// Parents that are not in the local repository.
    pub missing: Vec<Coordinates>,
}

impl Lineage {
    pub fn path(&self) -> &Path {
        &self.layers[0].path
    }

    pub fn dir(&self) -> &Path {
        self.path().parent().unwrap_or(Path::new(""))
    }

    pub fn property(&self, name: &str) -> Option<String> {
        let value = self.lookup(name)?;
        Some(self.expand(&value))
    }

    pub fn expand(&self, text: &str) -> String {
        expand(text, &|name| self.lookup(name), 0)
    }

    fn lookup(&self, name: &str) -> Option<String> {
        let own = name
            .strip_prefix("project.")
            .or_else(|| name.strip_prefix("pom."));
        own.and_then(|field| self.field(field))
            .or_else(|| self.properties.get(name).cloned())
            .or_else(|| self.environment.property(name))
            .or_else(|| self.field(name))
    }

    fn field(&self, field: &str) -> Option<String> {
        let build = |tail: &str| self.dir().join("target").join(tail).display().to_string();
        Some(match field {
            "groupId" => self.group_id.clone(),
            "artifactId" => self.artifact_id.clone(),
            "version" => self.version.clone(),
            "packaging" => self.layers[0].packaging.clone().unwrap_or_else(|| "jar".into()),
            "name" => self.layers[0]
                .name
                .clone()
                .unwrap_or_else(|| self.artifact_id.clone()),
            "parent.groupId" => self.layers[0].parent.as_ref()?.group_id.clone(),
            "parent.artifactId" => self.layers[0].parent.as_ref()?.artifact_id.clone(),
            "parent.version" => self.layers[0].parent.as_ref()?.version.clone(),
            "basedir" => self.dir().display().to_string(),
            "build.directory" => build("").trim_end_matches(['/', '\\']).to_owned(),
            "build.outputDirectory" => build("classes"),
            "build.testOutputDirectory" => build("test-classes"),
            "build.sourceDirectory" => self.dir().join("src/main/java").display().to_string(),
            "build.finalName" => format!("{}-{}", self.artifact_id, self.version),
            _ => return None,
        })
    }

    /// Configuration blocks of a plugin, the most specific first.
    pub fn plugin_configs(&self, artifact_id: &str) -> Vec<&Config> {
        let direct = self.layers.iter().flat_map(|l| &l.base.build.plugins);
        let managed = self.layers.iter().flat_map(|l| &l.base.build.managed_plugins);
        direct
            .chain(managed)
            .filter(|p| p.artifact_id == artifact_id)
            .flat_map(|p| {
                p.config
                    .iter()
                    .chain(p.executions.iter().filter_map(|(_, c)| c.as_ref()))
            })
            .collect()
    }

    /// The first value any block gives for `name`.
    pub fn plugin_value(&self, artifact_id: &str, name: &str) -> Option<String> {
        self.plugin_configs(artifact_id)
            .into_iter()
            .find_map(|c| c.get(name))
            .map(|c| self.expand(&c.text))
            .filter(|v| !v.is_empty())
    }
}

#[derive(Debug)]
pub struct Effective {
    pub lineage: Arc<Lineage>,
    pub dependencies: Vec<Declared>,
    pub managed: IndexMap<Key, Declared>,
    /// Parents and BOMs that are not in the local repository.
    pub missing: Vec<Coordinates>,
}

/// Loads and caches models during one import.
pub struct ModelStore {
    pub repository: Repository,
    pub environment: Arc<Environment>,
    reactor: HashMap<(String, String), PathBuf>,
    raw: Mutex<HashMap<PathBuf, Result<Arc<RawPom>, PomError>>>,
    lineages: Mutex<HashMap<PathBuf, Arc<Lineage>>>,
    effective: Mutex<HashMap<PathBuf, Arc<Effective>>>,
}

impl ModelStore {
    pub fn new(repository: Repository, environment: Environment) -> Self {
        ModelStore {
            repository,
            environment: Arc::new(environment),
            reactor: HashMap::new(),
            raw: Mutex::default(),
            lineages: Mutex::default(),
            effective: Mutex::default(),
        }
    }

    /// Makes the modules of the project win over released copies of them.
    pub(crate) fn set_reactor(&mut self, modules: HashMap<(String, String), PathBuf>) {
        self.reactor = modules;
        self.lineages.lock().clear();
        self.effective.lock().clear();
    }

    pub(crate) fn module(&self, group: &str, artifact: &str) -> Option<&PathBuf> {
        self.reactor.get(&(group.to_owned(), artifact.to_owned()))
    }

    /// Finds the POM of an artifact in the project or the local repository.
    pub fn find(&self, group: &str, artifact: &str, version: &str) -> Option<PathBuf> {
        if let Some(path) = self.module(group, artifact)
            && self.lineage(path).is_ok_and(|l| l.version == version)
        {
            return Some(path.clone());
        }
        self.repository.pom(group, artifact, version)
    }

    /// The parsed file with its active profiles merged in.
    pub fn raw(&self, path: &Path) -> Result<Arc<RawPom>, PomError> {
        if let Some(known) = self.raw.lock().get(path) {
            return known.clone();
        }
        let loaded = RawPom::read(path).map(|mut pom| {
            self.apply_profiles(&mut pom);
            Arc::new(pom)
        });
        self.raw.lock().insert(path.to_path_buf(), loaded.clone());
        loaded
    }

    fn apply_profiles(&self, pom: &mut RawPom) {
        let dir = pom.path.parent().unwrap_or(Path::new("")).to_path_buf();
        let named = |id: &str| {
            let wanted = self.environment.profiles.iter().map(|p| p.trim());
            let mut on = None;
            for p in wanted {
                match p.strip_prefix(['!', '-']) {
                    Some(off) if off == id => on = Some(false),
                    None if p == id => on = Some(true),
                    _ => {}
                }
            }
            on
        };
        // As Maven does: a profile that is on for a reason turns off those
        // that are only on by default.
        let (active, ids): (Vec<RawBase>, Vec<String>) = {
            let for_a_reason: Vec<&RawProfile> = pom
                .profiles
                .iter()
                .filter(|p| named(&p.id).unwrap_or_else(|| self.is_active(p, pom, &dir)))
                .collect();
            let chosen = if for_a_reason.is_empty() {
                let by_default = |p: &&RawProfile| p.active_by_default && named(&p.id) != Some(false);
                pom.profiles.iter().filter(by_default).collect()
            } else {
                for_a_reason
            };
            chosen.into_iter().map(|p| (p.base.clone(), p.id.clone())).unzip()
        };
        pom.active_profiles = ids;
        for profile in active {
            pom.base.modules.extend(profile.modules);
            pom.base.properties.extend(profile.properties);
            overlay(&mut pom.base.dependencies, profile.dependencies);
            overlay(&mut pom.base.managed, profile.managed);
            let build = &mut pom.base.build;
            // Plugin blocks are searched in order, so the profile goes first.
            build.plugins.splice(0..0, profile.build.plugins);
            build.managed_plugins.splice(0..0, profile.build.managed_plugins);
            build.resources = profile.build.resources.or(build.resources.take());
        }
    }

    fn is_active(&self, profile: &RawProfile, pom: &RawPom, dir: &Path) -> bool {
        let env = &self.environment;
        let mut conditions = Vec::new();
        if let Some(jdk) = &profile.jdk {
            let wanted = jdk.strip_prefix('!').unwrap_or(jdk);
            let matches = if version::is_range(wanted) {
                version::in_range(wanted, &env.java_version)
            } else {
                env.java_version.starts_with(wanted)
            };
            conditions.push(matches != jdk.starts_with('!'));
        }
        if let Some(os) = &profile.os {
            let check = |condition: &Option<String>, test: &dyn Fn(&str) -> bool| {
                condition.as_ref().is_none_or(|c| {
                    let c = c.to_lowercase();
                    test(c.trim_start_matches('!')) != c.starts_with('!')
                })
            };
            conditions.push(
                check(&os.family, &|f| env.is_family(f))
                    && check(&os.name, &|n| env.os_name == n)
                    && check(&os.arch, &|a| env.os_arch == a),
            );
        }
        if let Some((name, value)) = &profile.property {
            let actual = env.property(name.trim_start_matches('!'));
            conditions.push(match value {
                None => actual.is_some() != name.starts_with('!'),
                Some(v) => (actual.as_deref() == Some(v.trim_start_matches('!'))) != v.starts_with('!'),
            });
        }
        let exists = |text: &str| {
            let path = text
                .replace("${project.basedir}", "${basedir}")
                .replace("${basedir}", &dir.to_string_lossy());
            let path = expand(&path, &|name| pom.base.properties.get(name).cloned(), 0);
            dir.join(path).exists()
        };
        conditions.extend(profile.file_exists.as_deref().map(exists));
        conditions.extend(profile.file_missing.as_deref().map(|f| !exists(f)));
        !conditions.is_empty() && conditions.into_iter().all(|c| c)
    }

    pub fn lineage(&self, path: &Path) -> Result<Arc<Lineage>, PomError> {
        if let Some(known) = self.lineages.lock().get(path) {
            return Ok(known.clone());
        }
        let mut layers = vec![self.raw(path)?];
        let mut missing = Vec::new();
        while let Some(parent) = layers[layers.len() - 1]
            .parent
            .clone()
            .filter(|_| layers.len() < MAX_DEPTH)
        {
            let child = &layers[layers.len() - 1];
            let found = self
                .local_parent(child)
                .or_else(|| self.find_parent(&parent.group_id, &parent.artifact_id, &parent.version));
            match found.and_then(|p| self.raw(&p).ok()) {
                Some(raw) => layers.push(raw),
                None => {
                    missing.push(Coordinates {
                        group_id: parent.group_id,
                        artifact_id: parent.artifact_id,
                        version: parent.version,
                        extension: "pom".into(),
                        classifier: None,
                    });
                    break;
                }
            }
        }

        let mut properties = HashMap::new();
        for layer in layers.iter().rev() {
            properties.extend(layer.base.properties.iter().map(|(k, v)| (k.clone(), v.clone())));
        }
        let own = &layers[0];
        let inherited = |own: Option<&String>, of_parent: fn(&crate::pom::ParentRef) -> &String| {
            own.or_else(|| layers[0].parent.as_ref().map(of_parent))
                .cloned()
                .unwrap_or_default()
        };
        let mut lineage = Lineage {
            group_id: inherited(own.group_id.as_ref(), |p| &p.group_id),
            artifact_id: own.artifact_id.clone().unwrap_or_default(),
            version: inherited(own.version.as_ref(), |p| &p.version),
            layers,
            properties,
            environment: self.environment.clone(),
            missing,
        };
        lineage.group_id = lineage.expand(&lineage.group_id.clone());
        lineage.version = lineage.expand(&lineage.version.clone());
        let lineage = Arc::new(lineage);
        self.lineages.lock().insert(path.to_path_buf(), lineage.clone());
        Ok(lineage)
    }

    /// A parent is looked up by file before `lineage` can be used, so the
    /// reactor is matched by name only. Using `find` here would recurse.
    fn find_parent(&self, group: &str, artifact: &str, version: &str) -> Option<PathBuf> {
        self.repository
            .pom(group, artifact, version)
            .or_else(|| self.module(group, artifact).cloned())
    }

    fn local_parent(&self, child: &RawPom) -> Option<PathBuf> {
        let parent = child.parent.as_ref()?;
        let mut path = child.path.parent()?.join(parent.relative_path.as_ref()?);
        if path.is_dir() {
            path = path.join("pom.xml");
        }
        let path = normalize(&path);
        let raw = path.is_file().then(|| self.raw(&path).ok())??;
        let group = raw
            .group_id
            .as_ref()
            .or(raw.parent.as_ref().map(|p| &p.group_id))?;
        let version = raw.version.as_ref().or(raw.parent.as_ref().map(|p| &p.version))?;
        let same_version =
            *version == parent.version || version.contains("${") || parent.version.contains("${");
        (raw.artifact_id.as_ref() == Some(&parent.artifact_id) && *group == parent.group_id && same_version)
            .then_some(path)
    }

    pub fn effective(&self, path: &Path) -> Result<Arc<Effective>, PomError> {
        self.effective_at(path, 0)
    }

    fn effective_at(&self, path: &Path, depth: usize) -> Result<Arc<Effective>, PomError> {
        if let Some(known) = self.effective.lock().get(path) {
            return Ok(known.clone());
        }
        let lineage = self.lineage(path)?;
        let mut missing = lineage.missing.clone();

        // Children come first: their entries replace those of their parents.
        let mut dependencies: IndexMap<Key, Declared> = IndexMap::new();
        let mut managed: IndexMap<Key, Declared> = IndexMap::new();
        let mut imports = Vec::new();
        for layer in &lineage.layers {
            for raw in &layer.base.dependencies {
                let d = declare(raw, &lineage);
                dependencies.entry(d.key()).or_insert(d);
            }
            for raw in &layer.base.managed {
                let d = declare(raw, &lineage);
                if d.scope == Some(Scope::Import) && d.kind == "pom" {
                    imports.push(d);
                } else {
                    managed.entry(d.key()).or_insert(d);
                }
            }
        }
        for bom in imports.into_iter().filter(|_| depth < MAX_DEPTH) {
            let version = bom.version.clone().unwrap_or_default();
            let found = self.find(&bom.group_id, &bom.artifact_id, &version);
            match found.and_then(|p| self.effective_at(&p, depth + 1).ok()) {
                Some(model) => {
                    missing.extend(model.missing.iter().cloned());
                    for (key, entry) in &model.managed {
                        managed.entry(key.clone()).or_insert_with(|| entry.clone());
                    }
                }
                None => missing.push(bom.coordinates(&version)),
            }
        }
        for (key, dependency) in &mut dependencies {
            if let Some(m) = managed.get(key) {
                dependency.version = dependency.version.take().or_else(|| m.version.clone());
                dependency.scope = dependency.scope.or(m.scope);
                dependency.system_path = dependency.system_path.take().or_else(|| m.system_path.clone());
                if dependency.exclusions.is_empty() {
                    dependency.exclusions = m.exclusions.clone();
                }
            }
        }

        let effective = Arc::new(Effective {
            lineage,
            dependencies: dependencies.into_values().collect(),
            managed,
            missing,
        });
        self.effective
            .lock()
            .insert(path.to_path_buf(), effective.clone());
        Ok(effective)
    }
}

fn declare(raw: &RawDependency, lineage: &Lineage) -> Declared {
    let fill = |text: &Option<String>| text.as_ref().map(|t| lineage.expand(t)).filter(|t| !t.is_empty());
    Declared {
        group_id: lineage.expand(&raw.group_id),
        artifact_id: lineage.expand(&raw.artifact_id),
        version: fill(&raw.version),
        kind: fill(&raw.kind).unwrap_or_else(|| "jar".into()),
        classifier: fill(&raw.classifier),
        scope: fill(&raw.scope).and_then(|s| Scope::parse(&s)),
        optional: fill(&raw.optional).is_some_and(|o| o == "true"),
        system_path: fill(&raw.system_path),
        exclusions: raw
            .exclusions
            .iter()
            .map(|(g, a)| (lineage.expand(g), lineage.expand(a)))
            .collect(),
    }
}

/// Replaces entries with the same key and appends the others.
fn overlay(into: &mut Vec<RawDependency>, from: Vec<RawDependency>) {
    for d in from {
        let same = |o: &RawDependency| {
            o.group_id == d.group_id
                && o.artifact_id == d.artifact_id
                && o.kind == d.kind
                && o.classifier == d.classifier
        };
        match into.iter_mut().find(|o| same(o)) {
            Some(existing) => *existing = d,
            None => into.push(d),
        }
    }
}

fn expand(text: &str, lookup: &dyn Fn(&str) -> Option<String>, depth: usize) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find("${") {
        let Some(end) = rest[start..].find('}').map(|e| start + e) else {
            break;
        };
        out.push_str(&rest[..start]);
        match lookup(&rest[start + 2..end]).filter(|_| depth < 20) {
            Some(value) => out.push_str(&expand(&value, lookup, depth + 1)),
            None => out.push_str(&rest[start..=end]),
        }
        rest = &rest[end + 1..];
    }
    out.push_str(rest);
    out
}

/// Resolves `..` without touching the file system.
pub(crate) fn normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            std::path::Component::ParentDir => {
                out.pop();
            }
            std::path::Component::CurDir => {}
            other => out.push(other),
        }
    }
    out
}
