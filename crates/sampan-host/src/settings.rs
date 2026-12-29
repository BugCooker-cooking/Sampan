//! Settings, kept outside of the projects so that opening one leaves no files
//! behind in it.

use crate::breakpoints::DebugSettings;
use crate::configs::RunConfiguration;
use crate::database::DatabaseSettings;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use ts_rs::TS;

const MAX_RECENT: usize = 20;

/// Built-in extensions have stable ids. No third-party code is discovered
/// or loaded from a project, its settings, or the network.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum Plugin {
    Graph,
    Database,
    Deployment,
    Spring,
    Activity,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct Settings {
    /// `system`, `light` or `dark`. Empty means `system`.
    pub theme: String,
    pub palettes: Palettes,
    /// `zh` or `en`. Empty means the language of the system.
    pub language: String,
    /// JDKs outside of the usual places.
    #[ts(type = "string[]")]
    pub jdks: Vec<PathBuf>,
    /// Newest first.
    #[ts(type = "string[]")]
    pub recent: Vec<PathBuf>,
    /// Keyed by the folder of the project.
    pub projects: BTreeMap<String, ProjectSettings>,
    pub disabled_plugins: Vec<Plugin>,
    /// The keys of actions that do not have their usual ones, by the id of the
    /// action: combinations such as `Mod+Shift+F`, with a space between them.
    pub keymap: BTreeMap<String, String>,
    pub templates: Vec<crate::complete::templates::LiveTemplate>,
    pub editor: EditorSettings,
    pub maven: MavenSettings,
    pub gradle: GradleSettings,
    pub agents: AgentSettings,
    pub waiting: WaitingSettings,
    pub updates: UpdateSettings,
    /// Only a native user selection may set this, never a project or a supplied RPC path.
    pub desktop_app: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct Palettes {
    pub light: Palette,
    pub dark: Palette,
}

// A malformed colour in a hand-edited settings file must not discard the
// user's JDKs, run configurations or other colours. RPC writes deserialize
// the individual Palette directly and reject the entire invalid edit.
impl<'de> Deserialize<'de> for Palettes {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let data = serde_json::Value::deserialize(deserializer)?;
        let read = |mode: &str| {
            let colours = |slot: &str| {
                data[mode][slot]
                    .as_object()
                    .into_iter()
                    .flatten()
                    .filter_map(|(key, value)| {
                        let colour = value.as_str()?;
                        Palette::valid(key, colour).then(|| (key.clone(), colour.to_owned()))
                    })
                    .collect()
            };
            Palette {
                current: colours("current"),
                custom: colours("custom"),
            }
        };
        Ok(Self {
            light: read("light"),
            dark: read("dark"),
        })
    }
}

/// Keep the last custom colours available while trying built-in schemes.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(default)]
#[ts(export)]
pub struct Palette {
    #[ts(type = "Record<string, string>")]
    pub current: BTreeMap<String, String>,
    #[ts(type = "Record<string, string>")]
    pub custom: BTreeMap<String, String>,
}

impl Palette {
    fn valid(key: &str, value: &str) -> bool {
        const TOKENS: &[&str] = &[
            "accent",
            "background",
            "foreground",
            "selection",
            "keyword",
            "string",
            "number",
            "comment",
            "doc",
            "annotation",
            "type",
            "function",
            "property",
            "tag",
            "terminal",
            "terminalText",
        ];
        TOKENS.contains(&key)
            && value.len() == 7
            && value.starts_with('#')
            && value.as_bytes()[1..].iter().all(u8::is_ascii_hexdigit)
    }

    pub fn is_valid(&self) -> bool {
        self.current
            .iter()
            .chain(&self.custom)
            .all(|(k, v)| Self::valid(k, v))
    }
}

/// Machine-local paths. Projects can never supply a command or arguments.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct AgentPrograms {
    pub codex: Option<String>,
    pub claude: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct AgentSettings {
    pub programs: AgentPrograms,
    pub start_paused: bool,
    pub keep_review: bool,
}

/// How one hears about an agent that is at work. None of it changes what the
/// IDE does with a project.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct WaitingSettings {
    /// How long an agent has been at work, and that it has stopped.
    pub status: bool,
    /// A few words now and then during a longer wait.
    pub words: bool,
    /// A soft bell when an agent has stopped.
    pub bell: bool,
    /// Asks for attention in the Dock or the taskbar if the window is not in front.
    pub nudge: bool,
}

impl Default for WaitingSettings {
    fn default() -> Self {
        WaitingSettings {
            status: true,
            words: true,
            bell: false,
            nudge: true,
        }
    }
}

/// How the desktop app keeps itself up to date.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct UpdateSettings {
    /// Asks GitHub for the latest release, once a day at most.
    pub automatic: bool,
    /// A version that one does not want to be reminded of.
    pub skipped: String,
}

impl Default for UpdateSettings {
    fn default() -> Self {
        UpdateSettings {
            automatic: true,
            skipped: String::new(),
        }
    }
}

/// How Maven is used, in every project.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct MavenSettings {
    /// The user's `settings.xml`, if it is not `~/.m2/settings.xml`.
    #[ts(type = "string | null")]
    pub user_settings: Option<PathBuf>,
    /// The local repository, if it is not the one `settings.xml` names.
    #[ts(type = "string | null")]
    pub local_repository: Option<PathBuf>,
    /// Nothing is downloaded: `-o`.
    pub offline: bool,
    /// Snapshots are looked up again: `-U`.
    pub update_snapshots: bool,
    /// `-DskipTests` for the goals that are run.
    pub skip_tests: bool,
    /// `-T`, such as `4` or `1C`. Empty is one thread.
    pub threads: String,
    /// The JVM that runs Maven: `MAVEN_OPTS`.
    pub vm_options: String,
}

/// How Gradle is used, in every project.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct GradleSettings {
    /// Where Gradle keeps its caches, if not `GRADLE_USER_HOME` or `~/.gradle`.
    #[ts(type = "string | null")]
    pub user_home: Option<PathBuf>,
    /// Nothing is downloaded: `--offline`.
    pub offline: bool,
    /// Added to every task that is run, such as `--stacktrace`.
    pub arguments: String,
    /// The JVM of the Gradle daemon: `org.gradle.jvmargs`. Empty leaves `gradle.properties` alone.
    pub vm_options: String,
}

impl MavenSettings {
    pub fn cleaned(mut self) -> Self {
        self.threads = self
            .threads
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '.')
            .collect();
        self.user_settings = self.user_settings.filter(|p| !p.as_os_str().is_empty());
        self.local_repository = self.local_repository.filter(|p| !p.as_os_str().is_empty());
        self
    }
}

impl GradleSettings {
    pub fn cleaned(mut self) -> Self {
        self.user_home = self.user_home.filter(|p| !p.as_os_str().is_empty());
        self
    }
}

/// How code looks, in the editor and in the terminal.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct EditorSettings {
    /// The name of a font family. Empty is the one that comes with Sampan.
    pub font: String,
    /// In pixels.
    pub font_size: f64,
    /// A multiple of the size of the font.
    pub line_height: f64,
    /// `!=` drawn as one sign, if the font has such signs.
    pub ligatures: bool,
    /// Long lines go on in the next row instead of past the edge.
    pub wrap: bool,
    /// Spaces and tabs are drawn as dots and arrows.
    pub whitespace: bool,
    /// A thin line down each level of indentation.
    pub guides: bool,
    /// The names of parameters before arguments that do not say what they are.
    pub parameter_hints: bool,
    /// The types of variables that are declared with `var`.
    pub type_hints: bool,
    /// What each line of a chain of calls returns.
    pub chain_hints: bool,
    /// The class and the method stay in sight while their code is scrolled.
    pub sticky_lines: bool,
    pub local_history: bool,
}

impl Default for EditorSettings {
    fn default() -> Self {
        EditorSettings {
            font: String::new(),
            font_size: 13.0,
            line_height: 1.6,
            ligatures: false,
            wrap: false,
            whitespace: false,
            guides: true,
            parameter_hints: true,
            type_hints: true,
            chain_hints: true,
            sticky_lines: true,
            local_history: true,
        }
    }
}

impl EditorSettings {
    /// Within sensible bounds, and with a name that is only a name.
    pub fn cleaned(mut self) -> Self {
        let standard = Self::default();
        let within = |value: f64, low: f64, high: f64, or: f64| {
            if value.is_finite() {
                value.clamp(low, high)
            } else {
                or
            }
        };
        self.font_size = (within(self.font_size, 8.0, 32.0, standard.font_size) * 2.0).round() / 2.0;
        self.line_height = (within(self.line_height, 1.0, 2.5, standard.line_height) * 10.0).round() / 10.0;
        self.font = self
            .font
            .chars()
            .filter(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_' | '.'))
            .collect::<String>()
            .trim()
            .to_owned();
        self
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct ProjectSettings {
    /// `None` picks the JDK that matches the project.
    #[ts(type = "string | null")]
    pub jdk: Option<PathBuf>,
    #[ts(type = "string | null")]
    pub maven: Option<PathBuf>,
    /// Maven profiles to turn on, or off with a `!` in front, as after `-P`.
    pub maven_profiles: Vec<String>,
    /// A Gradle installation. `None` is the wrapper of the build, or else
    /// Gradle on the `PATH`.
    #[ts(type = "string | null")]
    pub gradle: Option<PathBuf>,
    /// The JDK that runs Gradle. `None` is the one of the project.
    #[ts(type = "string | null")]
    pub gradle_jdk: Option<PathBuf>,
    /// The run and debug configurations, in the order of the list.
    pub configurations: Vec<RunConfiguration>,
    /// The id of the configuration that the run button starts.
    pub selected: Option<String>,
    /// Written by earlier versions: the options of each main class. They
    /// become configurations when the settings are read.
    #[serde(skip_serializing)]
    #[ts(skip)]
    pub runs: BTreeMap<String, RunOptions>,
    pub debug: DebugSettings,
    pub database: DatabaseSettings,
}

/// What a project is built with, as the settings window changes it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct ProjectTools {
    #[ts(type = "string | null")]
    pub jdk: Option<PathBuf>,
    #[ts(type = "string | null")]
    pub maven: Option<PathBuf>,
    pub maven_profiles: Vec<String>,
    #[ts(type = "string | null")]
    pub gradle: Option<PathBuf>,
    #[ts(type = "string | null")]
    pub gradle_jdk: Option<PathBuf>,
}

impl ProjectTools {
    pub fn apply(self, project: &mut ProjectSettings) {
        let some = |p: Option<PathBuf>| p.filter(|p| !p.as_os_str().is_empty());
        let mut profiles: Vec<String> = Vec::new();
        for p in self.maven_profiles {
            let p = p.trim().to_owned();
            if !p.is_empty() && p != "!" && !profiles.contains(&p) {
                profiles.push(p);
            }
        }
        project.jdk = some(self.jdk);
        project.maven = some(self.maven);
        project.maven_profiles = profiles;
        project.gradle = some(self.gradle);
        project.gradle_jdk = some(self.gradle_jdk);
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct RunOptions {
    pub args: String,
    pub vm_args: String,
    /// Active Spring profiles, separated by commas.
    pub profiles: String,
    pub env: BTreeMap<String, String>,
}

impl Settings {
    /// A damaged file is not worth failing the launch for, but it is kept.
    pub fn load(file: &Path) -> Self {
        let Ok(text) = std::fs::read_to_string(file) else {
            return Self::default();
        };
        let mut settings: Self = serde_json::from_str(&text).unwrap_or_else(|_| {
            let _ = std::fs::rename(file, file.with_extension("damaged.json"));
            Self::default()
        });
        for project in settings.projects.values_mut() {
            project.adopt_old_runs();
        }
        settings
    }

    pub fn save(&self, file: &Path) -> std::io::Result<()> {
        let dir = file.parent().unwrap_or(Path::new("."));
        std::fs::create_dir_all(dir)?;
        let mut temp = tempfile::NamedTempFile::new_in(dir)?;
        serde_json::to_writer_pretty(&mut temp, self)?;
        temp.persist(file).map_err(|e| e.error)?;
        Ok(())
    }

    pub fn remember(&mut self, project: &Path) {
        self.recent.retain(|p| p != project);
        self.recent.insert(0, project.to_path_buf());
        self.recent.truncate(MAX_RECENT);
    }

    pub fn project(&self, root: &Path) -> ProjectSettings {
        self.projects
            .get(&*root.to_string_lossy())
            .cloned()
            .unwrap_or_default()
    }
}

impl ProjectSettings {
    /// The options of a main class that an earlier version kept become a
    /// configuration of their own.
    fn adopt_old_runs(&mut self) {
        for (main_class, options) in std::mem::take(&mut self.runs) {
            let taken = self
                .configurations
                .iter()
                .any(|c| c.main_class == main_class && c.kind.starts_a_class());
            if !taken {
                self.configurations
                    .push(RunConfiguration::for_class(&main_class, false, options));
            }
        }
        self.configurations = crate::configs::cleaned(std::mem::take(&mut self.configurations));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn survive_a_round_trip_and_a_damaged_file() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("deep/settings.json");
        let mut s = Settings::load(&file);
        s.remember(Path::new("/a"));
        s.remember(Path::new("/b"));
        s.remember(Path::new("/a"));
        s.save(&file).unwrap();
        assert_eq!(
            Settings::load(&file).recent,
            [PathBuf::from("/a"), PathBuf::from("/b")]
        );

        // Settings written by an older version get what is new.
        std::fs::write(&file, r#"{"theme": "dark"}"#).unwrap();
        let older = Settings::load(&file);
        assert_eq!(
            (older.theme.as_str(), older.editor.font_size, older.editor.guides),
            ("dark", 13.0, true)
        );

        // The options of a class that an earlier version kept become a configuration.
        let old = r#"{"projects": {"/p": {"runs": {"shop.App": {"args": "x", "vmArgs": "", "profiles": "dev", "env": {}}}}}}"#;
        std::fs::write(&file, old).unwrap();
        let adopted = Settings::load(&file).project(Path::new("/p"));
        assert!(adopted.runs.is_empty());
        let config = &adopted.configurations[0];
        assert_eq!(
            (config.name.as_str(), config.main_class.as_str()),
            ("App", "shop.App")
        );
        assert_eq!((config.args.as_str(), config.profiles.as_str()), ("x", "dev"));

        std::fs::write(&file, "{ not json").unwrap();
        assert_eq!(Settings::load(&file), Settings::default());
        assert!(file.with_extension("damaged.json").exists());
    }

    #[test]
    fn keep_known_hex_colours_and_settings_from_older_versions() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("settings.json");
        std::fs::write(&file, r#"{"theme":"system"}"#).unwrap();
        assert_eq!(Settings::load(&file).palettes, Palettes::default());
        std::fs::write(
            &file,
            r##"{"theme":"dark","palettes":{
            "light":{"current":{"background":"#F3f8ff","unknown":"#000000","accent":"#abc","type":42}},
            "dark":{"current":null,"custom":{"tag":"url(bad)","terminal":"#101010"}}
        }}"##,
        )
        .unwrap();
        let settings = Settings::load(&file);
        assert_eq!(settings.theme, "dark");
        assert_eq!(settings.palettes.light.current.len(), 1);
        assert_eq!(settings.palettes.light.current["background"], "#F3f8ff");
        assert_eq!(settings.palettes.dark.custom.len(), 1);
        assert_eq!(settings.palettes.dark.custom["terminal"], "#101010");
        assert!(!file.with_extension("damaged.json").exists());
        settings.save(&file).unwrap();
        assert_eq!(Settings::load(&file), settings);
    }

    #[test]
    fn editor_settings_stay_within_bounds() {
        let wild = EditorSettings {
            font: "\"Fira Code\"; color: red".to_owned(),
            font_size: 200.0,
            line_height: f64::NAN,
            ..EditorSettings::default()
        };
        let clean = wild.cleaned();
        assert_eq!(clean.font, "Fira Code color red");
        assert_eq!(clean.font_size, 32.0);
        assert_eq!(clean.line_height, 1.6);
        let fine = EditorSettings {
            font_size: 13.3,
            line_height: 1.44,
            ..EditorSettings::default()
        }
        .cleaned();
        assert_eq!((fine.font_size, fine.line_height), (13.5, 1.4));
    }
}
