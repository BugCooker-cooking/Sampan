//! The databases of a project: those its configuration names, with what was
//! changed about them here, and those that were added by hand.

use super::found::{self, Found, Outside};
use crate::error::{HostError, Result};
use crate::project::Project;
use crate::run::split_args;
use sampan_database::kind::without_login;
use sampan_database::{Address, Kind};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use ts_rs::TS;

/// What the settings of a project say about its databases.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct DatabaseSettings {
    /// Added by hand, or found in the configuration and changed here.
    pub sources: Vec<SourceSettings>,
    /// Found ones that nobody wants to see.
    pub hidden: Vec<String>,
    /// Which database the statements in a file are for, by its path.
    pub files: BTreeMap<String, FileTarget>,
}

/// What is empty is as it was found.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct SourceSettings {
    pub id: String,
    pub name: String,
    /// Without a user and a password in it.
    pub url: String,
    pub user: Option<String>,
    /// The class of the driver.
    pub driver: String,
    #[ts(type = "string[]")]
    pub jars: Vec<PathBuf>,
    pub read_only: Option<bool>,
    /// The name of a colour, or nothing.
    pub color: String,
    /// What the driver is told besides the address.
    pub properties: BTreeMap<String, String>,
    /// The schemas that are shown, if not only the one that is connected to.
    pub schemas: Vec<String>,
    /// The system remembers the password.
    pub keeps_password: bool,
}

/// Where statements are sent.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct FileTarget {
    pub source: String,
    /// What names without a schema mean. Empty is where one is after connecting.
    pub schema: String,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum PasswordState {
    /// Nobody has said one.
    #[default]
    Unknown,
    /// It is in the configuration of the project.
    Configured,
    /// It is in there, but only the program can read it.
    Encrypted,
    /// Somebody has typed it, and it is known until the program ends.
    Typed,
    /// The system remembers it.
    Kept,
}

/// The line of a configuration file that names a database.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SourceOrigin {
    #[ts(type = "string")]
    pub path: PathBuf,
    /// Counted from 0.
    pub line: u32,
    pub key: String,
    /// The profiles it takes, separated by commas.
    pub profile: String,
    /// The program uses it when it is started without any options.
    pub is_active: bool,
    pub is_for_tests: bool,
}

/// A database that one can connect to.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct DatabaseSource {
    pub id: String,
    /// Different for all databases of a project.
    pub name: String,
    pub kind: Kind,
    /// What its makers call the product.
    pub product: String,
    pub url: String,
    pub address: Address,
    pub user: String,
    pub password: PasswordState,
    pub driver: String,
    #[ts(type = "string[]")]
    pub jars: Vec<PathBuf>,
    pub read_only: bool,
    pub color: String,
    pub properties: BTreeMap<String, String>,
    pub schemas: Vec<String>,
    /// `null` if it was added by hand.
    pub origin: Option<SourceOrigin>,
    /// Something is different from what the configuration says.
    pub is_changed: bool,
    /// Names in the address that have no value.
    pub missing: Vec<String>,
    /// Its data only exist inside of one program.
    pub is_in_memory: bool,
    /// Who answers, while one is connected.
    pub connection: Option<DatabaseAbout>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct DatabaseList {
    pub sources: Vec<DatabaseSource>,
    /// How many of the configuration nobody wants to see.
    pub hidden: u32,
    /// The system can remember passwords.
    pub keeps_passwords: bool,
    /// Where files for the user go.
    pub downloads: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct DatabaseAbout {
    pub product: String,
    pub version: String,
    pub driver: String,
    pub driver_version: String,
    pub user: String,
    /// Where names without a schema are looked up.
    pub home: String,
}

/// A database with what is not for everybody's eyes.
#[derive(Debug, Clone, Default)]
pub(super) struct Source {
    pub view: DatabaseSource,
    pub password: Option<String>,
    pub module: Option<usize>,
}

/// Profiles and names that say: this one is in use.
fn is_serious(found: &Found) -> bool {
    const NAMES: [&str; 8] = [
        "prod",
        "prd",
        "pro",
        "product",
        "production",
        "online",
        "release",
        "live",
    ];
    found
        .profile
        .split([',', '-', '_'])
        .any(|p| NAMES.contains(&p.trim().to_lowercase().as_str()))
}

/// What to call a database: after its schema or its file.
fn name_of(address: &Address, user: &str, key: &str) -> String {
    let database = address.database.rsplit(['/', '\\']).next().unwrap_or("");
    let database = database.rsplit(':').next().unwrap_or(database);
    let by_key = key.rsplit('.').nth(1).unwrap_or("");
    [database, user, address.host.as_str(), by_key, address.kind.name()]
        .into_iter()
        .find(|n| !n.is_empty())
        .unwrap_or_default()
        .to_owned()
}

impl Source {
    fn found(found: Found) -> Self {
        let is_serious = is_serious(&found);
        let user = found.user.clone().unwrap_or_default();
        let mut source = Source {
            view: DatabaseSource {
                id: found.id,
                user,
                password: match &found.password {
                    _ if found.is_encrypted => PasswordState::Encrypted,
                    Some(_) => PasswordState::Configured,
                    None => PasswordState::Unknown,
                },
                driver: found.driver,
                read_only: is_serious,
                origin: Some(SourceOrigin {
                    path: found.path,
                    line: found.line,
                    key: found.key,
                    profile: found.profile,
                    is_active: found.is_active,
                    is_for_tests: found.is_for_tests,
                }),
                missing: found.missing,
                ..DatabaseSource::default()
            },
            password: found.password,
            module: found.module,
        };
        source.point_to(&found.url);
        source
    }

    fn point_to(&mut self, url: &str) {
        let view = &mut self.view;
        view.address = Address::parse(url);
        view.kind = view.address.kind;
        view.product = view.kind.name().to_owned();
        view.is_in_memory = view.address.is_in_memory();
        view.url = url.to_owned();
    }

    /// Changes what somebody has changed.
    pub fn apply(&mut self, settings: &SourceSettings) {
        if !settings.url.is_empty() {
            self.view.missing.clear();
            self.point_to(&settings.url);
        }
        if let Some(user) = &settings.user {
            self.view.user.clone_from(user);
        }
        if !settings.driver.is_empty() {
            self.view.driver.clone_from(&settings.driver);
        }
        let view = &mut self.view;
        view.name.clone_from(&settings.name);
        view.jars.clone_from(&settings.jars);
        view.read_only = settings.read_only.unwrap_or(view.read_only);
        view.color.clone_from(&settings.color);
        view.properties.clone_from(&settings.properties);
        view.schemas.clone_from(&settings.schemas);
        view.is_changed = view.origin.is_some()
            && SourceSettings {
                id: String::new(),
                schemas: Vec::new(),
                keeps_password: false,
                ..settings.clone()
            } != SourceSettings::default();
    }
}

/// Gives every database a name of its own.
fn name_all(sources: &mut [Source]) {
    let mut taken: HashMap<String, usize> = HashMap::new();
    for source in &mut *sources {
        let key = source.view.origin.as_ref().map_or("", |o| o.key.as_str());
        if source.view.name.is_empty() {
            source.view.name = name_of(&source.view.address, &source.view.user, key);
        }
        *taken.entry(source.view.name.clone()).or_default() += 1;
    }
    let mut used: Vec<String> = Vec::new();
    for source in sources {
        let view = &mut source.view;
        let name = view.name.clone();
        if taken[&name] > 1 {
            let profile = view.origin.as_ref().map_or("", |o| o.profile.as_str());
            let place = view.address.place();
            let with = |more: &str| (!more.is_empty()).then(|| format!("{name} ({more})"));
            let choices = with(profile).into_iter().chain(with(&place));
            let choices = choices.chain((2..).map(|n| format!("{name} {n}")));
            let is_first = profile.is_empty() && !used.contains(&name);
            view.name = is_first
                .then(|| name.clone())
                .into_iter()
                .chain(choices)
                .find(|n| !used.contains(n))
                .unwrap_or(name);
        }
        used.push(view.name.clone());
    }
}

impl Project {
    pub(super) fn database_settings(&self) -> DatabaseSettings {
        self.shared.settings.lock().project(&self.root).database
    }

    /// The name under which the password of a database is remembered.
    pub(super) fn account(&self, id: &str) -> String {
        format!("{}/{id}", crate::compile::folder_name(&self.root))
    }

    /// All databases, those the program uses first.
    pub(super) fn sources(&self) -> Vec<Source> {
        self.sources_with(&self.database_settings())
    }

    fn sources_with(&self, settings: &DatabaseSettings) -> Vec<Source> {
        let snapshot = self.snapshot();
        let project = self.shared.settings.lock().project(&self.root);
        let chosen = project.selected.as_deref();
        let mut runs: Vec<_> = project.configurations.iter().collect();
        runs.sort_by_key(|c| Some(c.id.as_str()) != chosen);
        let given = runs.iter().flat_map(|c| {
            let vm = split_args(&c.vm_args)
                .into_iter()
                .filter_map(|a| a.strip_prefix("-D").map(str::to_owned));
            let args = split_args(&c.args)
                .into_iter()
                .filter_map(|a| a.strip_prefix("--").map(str::to_owned));
            vm.chain(args).collect::<Vec<_>>()
        });
        let given = given
            .filter_map(|a| a.split_once('=').map(|(n, v)| (n.to_owned(), v.to_owned())))
            .collect();
        let of_runs = |name: &str| runs.iter().find_map(|c| c.env.get(name).cloned());
        let machine = self.shared.machine();
        let of_machine = |name: &str| machine.var(name).map(str::to_owned);
        let outside = Outside {
            given,
            variables: vec![&of_runs, &of_machine],
            root: &self.root,
        };
        let found = found::search(&snapshot.index, &snapshot.reactor, &outside);
        let mut sources: Vec<Source> = found.into_iter().map(Source::found).collect();
        sources.retain(|s| !settings.hidden.contains(&s.view.id));
        for saved in &settings.sources {
            match sources.iter_mut().find(|s| s.view.id == saved.id) {
                Some(source) => source.apply(saved),
                // Found ones that are no longer there have nothing to show.
                None if saved.url.is_empty() => {}
                None => {
                    let mut source = Source::default();
                    source.view.id.clone_from(&saved.id);
                    source.apply(saved);
                    sources.push(source);
                }
            }
        }
        let open = self.databases.connected();
        for source in &mut sources {
            let account = self.account(&source.view.id);
            let keeps = settings
                .sources
                .iter()
                .any(|s| s.id == source.view.id && s.keeps_password);
            if self.shared.vault.is_typed(&account) && !keeps {
                source.view.password = PasswordState::Typed;
            } else if keeps {
                source.view.password = PasswordState::Kept;
            }
            source.view.connection = open.get(&source.view.id).cloned();
        }
        sources.sort_by_key(|s| s.view.origin.as_ref().is_some_and(|o| o.is_for_tests));
        name_all(&mut sources);
        sources
    }

    pub(super) fn source(&self, id: &str) -> Result<Source> {
        self.sources()
            .into_iter()
            .find(|s| s.view.id == id)
            .ok_or_else(|| HostError::not_found("the database"))
    }

    pub fn database_list(&self) -> DatabaseList {
        let downloads = dirs::download_dir().or_else(dirs::home_dir).unwrap_or_default();
        DatabaseList {
            sources: self.sources().into_iter().map(|s| s.view).collect(),
            hidden: self.database_settings().hidden.len() as u32,
            keeps_passwords: self.shared.vault.can_keep(),
            downloads: downloads.to_string_lossy().into_owned(),
        }
    }

    /// The password, from wherever it is known.
    pub(super) fn password_of(&self, source: &Source) -> Option<String> {
        let is_kept = source.view.password == PasswordState::Kept;
        self.shared
            .vault
            .get(&self.account(&source.view.id), is_kept)
            .or_else(|| source.password.clone())
    }
}

/// How a database was changed in the dialog.
#[derive(Debug, Clone, Default, Deserialize, TS)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct SourceDraft {
    /// Empty for a new one.
    pub id: String,
    pub name: String,
    pub url: String,
    pub user: String,
    /// `null` leaves it as it was.
    pub password: Option<String>,
    /// The system should remember it.
    pub keep_password: bool,
    pub driver: String,
    #[ts(type = "string[]")]
    pub jars: Vec<PathBuf>,
    pub read_only: bool,
    pub color: String,
    pub properties: BTreeMap<String, String>,
}

impl SourceDraft {
    /// Takes a password out of the address, where others could see it.
    pub(super) fn tidy(mut self) -> Self {
        let (url, user, password) = without_login(&self.url);
        self.url = url;
        if let Some(user) = user.filter(|_| self.user.is_empty()) {
            self.user = user;
        }
        self.password = self.password.or(password);
        self.properties.retain(|name, _| !name.trim().is_empty());
        self.jars.retain(|j| !j.as_os_str().is_empty());
        self
    }

    /// The database it describes, on top of what was found about it.
    pub(super) fn over(&self, before: Option<Source>) -> Source {
        let mut source = before.unwrap_or_default();
        source.view.id.clone_from(&self.id);
        source.apply(&SourceSettings {
            url: self.url.clone(),
            user: Some(self.user.clone()),
            driver: self.driver.clone(),
            jars: self.jars.clone(),
            read_only: Some(self.read_only),
            properties: self.properties.clone(),
            ..SourceSettings::default()
        });
        if self.password.is_some() {
            source.password.clone_from(&self.password);
        }
        source
    }
}

impl Project {
    /// Stores what was changed, and returns the id.
    pub fn save_database(&self, draft: SourceDraft) -> Result<String> {
        let draft = draft.tidy();
        let is_new = draft.id.is_empty();
        let before = self.source_as_found(&draft.id);
        if draft.url.is_empty() {
            return Err(HostError::invalid("a database needs an address"));
        }
        let settings = self.database_settings();
        let id = if is_new {
            let taken = |id: &String| settings.sources.iter().any(|s| s.id == *id);
            (1..)
                .map(|n| format!("db{n}"))
                .find(|id| !taken(id))
                .unwrap_or_default()
        } else {
            draft.id.clone()
        };
        let old = settings.sources.iter().find(|s| s.id == id);
        // Only what is different from the configuration is kept, so that the
        // rest goes on following it.
        let found = before.as_ref().map(|s| &s.view);
        let unless = |value: &str, found: Option<&String>| {
            if found.is_some_and(|f| f == value) {
                String::new()
            } else {
                value.to_owned()
            }
        };
        let name = draft.name.trim();
        let saved = SourceSettings {
            id: id.clone(),
            name: if found.is_some() && self.is_given_name(&id, name) {
                String::new()
            } else {
                name.to_owned()
            },
            url: unless(&draft.url, found.map(|f| &f.url)),
            user: Some(draft.user.clone()).filter(|u| found.is_none_or(|f| f.user != *u)),
            driver: unless(&draft.driver, found.map(|f| &f.driver)),
            jars: draft.jars.clone(),
            read_only: Some(draft.read_only).filter(|r| found.is_none_or(|f| f.read_only != *r)),
            color: draft.color.clone(),
            properties: draft.properties.clone(),
            schemas: old.map(|o| o.schemas.clone()).unwrap_or_default(),
            keeps_password: old.is_some_and(|o| o.keeps_password),
        };
        let keeps = match &draft.password {
            None if saved.keeps_password && !draft.keep_password => {
                self.shared.vault.forget(&self.account(&id), true);
                false
            }
            None => saved.keeps_password,
            Some(password) => {
                let account = self.account(&id);
                self.shared.vault.put(&account, password, draft.keep_password)
            }
        };
        let saved = SourceSettings {
            keeps_password: keeps,
            ..saved
        };
        let is_as_found = before.is_some()
            && saved
                == SourceSettings {
                    id: id.clone(),
                    ..SourceSettings::default()
                };
        self.change_databases(|d| {
            d.hidden.retain(|h| *h != id);
            match d.sources.iter().position(|s| s.id == id) {
                Some(i) if is_as_found => drop(d.sources.remove(i)),
                Some(i) => d.sources[i] = saved,
                None if is_as_found => {}
                None => d.sources.push(saved),
            }
        })?;
        self.databases.close(&id);
        Ok(id)
    }

    /// Whether a name is the one a database has without being asked.
    fn is_given_name(&self, id: &str, name: &str) -> bool {
        let mut sources = self.sources();
        for source in &mut sources {
            if source.view.id == id {
                source.view.name.clear();
            }
        }
        name_all(&mut sources);
        name.is_empty() || sources.iter().any(|s| s.view.id == id && s.view.name == name)
    }

    /// A database of the configuration without what was changed about it here.
    fn source_as_found(&self, id: &str) -> Option<Source> {
        let sources = self.sources_with(&DatabaseSettings::default());
        sources.into_iter().find(|s| s.view.id == id)
    }

    pub(super) fn change_databases<T>(&self, change: impl FnOnce(&mut DatabaseSettings) -> T) -> Result<T> {
        let root = self.root.to_string_lossy().into_owned();
        let changed = self
            .shared
            .change_settings(|s| change(&mut s.projects.entry(root).or_default().database));
        self.databases.mappers.forget();
        changed
    }

    /// Forgets a database that was added by hand. One of the configuration goes
    /// back to what it says there, or is hidden if nothing was changed.
    pub fn remove_database(&self, id: &str) -> Result<()> {
        let source = self.source(id)?;
        self.databases.close(id);
        let kept = source.view.password == PasswordState::Kept;
        self.shared.vault.forget(&self.account(id), kept);
        self.forget_tables(id);
        self.change_databases(|d| {
            let before = d.sources.len();
            d.sources.retain(|s| s.id != id);
            if source.view.origin.is_some() && (d.sources.len() == before || !source.view.is_changed) {
                d.hidden.push(id.to_owned());
            }
        })
    }

    /// Shows the databases of the configuration again that were hidden.
    pub fn show_databases_again(&self) -> Result<()> {
        self.change_databases(|d| d.hidden.clear())
    }
}
