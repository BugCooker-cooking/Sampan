//! Explicit, on-demand inspection. Reuse the Java index, never launch an
//! application, resolve a remote import or read the machine's environment.
mod beans;
mod http;
mod profiles;
mod properties;
mod routes;

use crate::configs::RunConfiguration;
use crate::index::source_path;
use crate::project::{Project, Snapshot};
use crate::settings::Plugin;
use crate::{ErrorCode, HostError, Result, files};
use beans::SpringBean;
pub(crate) use http::{SpringRequest, SpringResponse};
use properties::SpringEnvironment;
use routes::SpringRoute;
pub(crate) use routes::{SpringMark, markers};
use sampan_java::types::TypeEntry;
use sampan_maven::{Artifact, ClasspathKind};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::Path;
use ts_rs::TS;

#[derive(Debug, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub(crate) struct SpringQuery {
    config: Option<String>,
    module: Option<String>,
    profiles: Option<String>,
    path: Option<String>,
    /// The current Java buffer, if the controller has not yet been saved.
    #[ts(optional)]
    text: Option<String>,
}

#[derive(Debug, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub(crate) struct SpringReport {
    modules: Vec<SpringModule>,
    selected_module: Option<String>,
    environment: SpringEnvironment,
    routes: Vec<SpringRoute>,
    beans: Vec<SpringBean>,
    partial: bool,
}

#[derive(Debug, Serialize, TS)]
#[ts(export)]
struct SpringModule {
    name: String,
    dir: String,
}

impl Project {
    pub(crate) fn spring_enabled(&self) -> Result<()> {
        if self
            .shared
            .settings
            .lock()
            .disabled_plugins
            .contains(&Plugin::Spring)
        {
            return Err(HostError::new(ErrorCode::Forbidden, "Spring is disabled"));
        }
        Ok(())
    }

    pub(crate) fn spring_request(&self, request: SpringRequest) -> Result<SpringResponse> {
        self.spring_enabled()?;
        Ok(request.send())
    }

    pub(crate) fn spring_inspect(&self, query: SpringQuery) -> Result<SpringReport> {
        self.spring_enabled()?;
        let snapshot = self.snapshot();
        let config = query
            .config
            .as_deref()
            .map(|id| {
                self.configurations()
                    .list
                    .into_iter()
                    .find(|c| c.id == id && c.kind.starts_a_class())
                    .ok_or_else(|| HostError::not_found("the run configuration"))
            })
            .transpose()?;
        inspect(&self.root, &snapshot, config.as_ref(), &query)
    }
}

/// An annotation argument must be a literal, not an expression or constant.
fn literal(raw: &str) -> Option<&str> {
    let value = raw.trim().strip_prefix('"')?.strip_suffix('"')?;
    (!value.contains(['"', '\\']) && !value.contains("${") && !value.contains("#{")).then_some(value)
}

fn inspect(
    root: &Path,
    snapshot: &Snapshot,
    config: Option<&RunConfiguration>,
    query: &SpringQuery,
) -> Result<SpringReport> {
    let reactor = &snapshot.reactor;
    let resolve = |path: &str| files::resolve(root, path);
    let module = query.module.as_deref().map(resolve).transpose()?;
    let path = query.path.as_deref().map(resolve).transpose()?;
    let main = config
        .and_then(|c| c.main_file.as_deref())
        .map(resolve)
        .transpose()?;
    let target = config.and_then(|c| snapshot.run_target(c.main_class.trim(), main.as_deref()).ok());
    let chosen = if let Some(module) = module {
        Some(
            reactor
                .modules
                .iter()
                .find(|m| m.dir == module)
                .ok_or_else(|| HostError::not_found("the module"))?,
        )
    } else if let Some(target) = &target {
        reactor.module_of(Path::new(&target.path))
    } else if config.is_none() {
        path.as_deref().and_then(|p| reactor.module_of(p))
    } else {
        None
    };
    // Without a runtime class path, do not merge unrelated applications.
    let mut available: Vec<_> = reactor
        .modules
        .iter()
        .filter(|m| m.packaging != "pom" || chosen.is_some_and(|c| c.id == m.id))
        .filter(|m| m.dir.starts_with(root))
        .collect();
    available.sort_by_key(|m| &m.dir);
    let chosen = chosen.or(match available.as_slice() {
        [one] => Some(*one),
        _ => None,
    });
    let modules = available
        .iter()
        .map(|m| SpringModule {
            name: m.coordinates.artifact_id.clone(),
            dir: m.dir.to_string_lossy().into_owned(),
        })
        .collect();
    if chosen.is_none() && available.len() > 1 {
        return Ok(SpringReport {
            modules,
            selected_module: None,
            environment: SpringEnvironment::default(),
            routes: Vec::new(),
            beans: Vec::new(),
            partial: false,
        });
    }
    let mut partial = config.is_some() && target.is_none();
    let mut visible = HashSet::new();
    if let Some(module) = chosen {
        visible.insert(module.id);
        for dep in reactor.classpath(module.id, ClasspathKind::Runtime) {
            if let Artifact::Module { id, .. } = dep.artifact {
                visible.insert(id);
            }
        }
    }
    // Replace just this unit, without cloning the project index or requiring
    // a save when a declaration is opened via its gutter marker.
    let edited = match (query.text.as_deref(), path.as_deref()) {
        (Some(text), Some(path))
            if text.len() <= 2 * 1024 * 1024
                && path.extension().is_some_and(|e| e == "java")
                && snapshot.index.unit(path).is_some() =>
        {
            Some(crate::nav::Document::new(snapshot, path, text.to_owned(), true))
        }
        (Some(_), _) => return Err(HostError::invalid("invalid Java editor buffer")),
        _ => None,
    };
    let mut entries: Vec<&TypeEntry> = snapshot
        .index
        .types()
        .filter(|entry| edited.is_none() || source_path(entry) != path.as_deref())
        .chain(edited.iter().flat_map(|doc| doc.view.unsaved.values()))
        .filter(|entry| {
            let Some(path) = source_path(entry) else {
                return false;
            };
            if !path.starts_with(root) {
                return false;
            }
            if let Some(module) = reactor.module_of(path) {
                (visible.is_empty() || visible.contains(&module.id))
                    && !module.test_sources.iter().any(|dir| path.starts_with(dir))
            } else {
                chosen.is_none() && !path.starts_with(root.join("src/test"))
            }
        })
        .collect();
    entries.sort_by(|a, b| (&a.decl.name, source_path(a)).cmp(&(&b.decl.name, source_path(b))));
    let environment = properties::inspect(
        root,
        snapshot,
        chosen,
        config,
        query.profiles.as_deref(),
        &mut partial,
    );
    let routes = routes::list(&entries, &environment.profiles, &mut partial);
    let beans = beans::list(snapshot, &entries, &environment.profiles, &mut partial);
    Ok(SpringReport {
        modules,
        selected_module: chosen.map(|m| m.dir.to_string_lossy().into_owned()),
        environment,
        routes,
        beans,
        partial,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::index::Index;
    use serde_json::{Value, json};

    #[test]
    fn only_server_handlers_and_active_beans_are_linked() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let java = root.join("Shop.java");
        std::fs::write(&java, r#"package shop;
            import java.util.List;
            interface Payment {}
            @Service("prod") @Profile("prod") class Prod implements Payment {}
            @Service @Primary class Local implements Payment {}
            @Service @Qualifier("offline") class Cache implements Payment {}
            @Service class Audit {
                @Autowired @Qualifier("offline") private Payment backup;
                @Autowired private List<Payment> all;
                @Autowired @Qualifier("missing") private Payment unknown;
                @Value("${name}") private String label;
            }
            @Configuration class Services {
                @Bean("receipt") Receipt create(Payment payment) { return null; }
            }
            class Receipt {}
            @FeignClient("other") interface Remote {
                @GetMapping("/remote") Object remote();
            }
            @RestController @RequestMapping("/api") class Shop {
                Shop(Audit audit, Receipt receipt, Payment chosen) {}
                @GetMapping("/shopping/{id}") String get(@PathVariable("id") String number,
                     @RequestParam(name = "sort", defaultValue = "asc") String direction,
                     @RequestHeader("Authorization") String auth) { return ""; }
                @PostMapping(value = "/shopping", consumes = "application/json") void post(@RequestBody Receipt body) {}
                @GetMapping(PREFIX) String uncertain() { return ""; }
                @Profile("prod") @GetMapping("/other") String other() { return ""; }
            }"#).unwrap();
        let snapshot = Snapshot {
            index: Index::scan(root).into(),
            ..Default::default()
        };
        let query = SpringQuery {
            config: None,
            module: None,
            profiles: Some("dev".into()),
            path: None,
            text: None,
        };
        let model = serde_json::to_value(inspect(root, &snapshot, None, &query).unwrap()).unwrap();
        assert_eq!(model["routes"].as_array().unwrap().len(), 2);
        assert_eq!(model["routes"][0]["url"], "/api/shopping");
        assert_eq!(model["routes"][0]["consumes"], "application/json");
        let route = &model["routes"][1];
        assert_eq!(route["inputs"][0]["name"], "id");
        assert_eq!(route["inputs"][1]["name"], "sort");
        assert_eq!(route["inputs"][1]["defaultValue"], "asc");
        assert_eq!(route["inputs"][1]["required"], false);
        assert_eq!(route["inputs"][2]["kind"], "header");
        assert_eq!(model["partial"], true);
        let beans = model["beans"].as_array().unwrap();
        let id_of = |name: &str| beans.iter().position(|bean| bean["name"] == name).unwrap();
        let deps = |name: &str| -> &Vec<Value> { beans[id_of(name)]["dependencies"].as_array().unwrap() };
        assert!(beans.iter().all(|bean| bean["name"] != "prod"));
        assert_eq!(deps("audit").len(), 3);
        assert_eq!(deps("audit")[0]["targets"], json!([id_of("cache")]));
        assert_eq!(
            deps("audit")[1]["targets"],
            json!([id_of("cache"), id_of("local")])
        );
        assert_eq!(deps("audit")[2]["targets"], json!([]));
        assert_eq!(deps("shop")[0]["targets"], json!([id_of("audit")]));
        assert_eq!(deps("shop")[1]["targets"], json!([id_of("receipt")]));
        assert_eq!(deps("shop")[2]["targets"], json!([id_of("local")]));
        assert_eq!(deps("receipt")[0]["targets"], json!([id_of("local")]));
    }

    #[test]
    fn an_unsaved_controller_is_inspected_without_touching_disk_or_the_index() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let java = root.join("C.java");
        let source = r#"@RestController class C { @GetMapping("/old") String get() { return ""; } }"#;
        std::fs::write(&java, source).unwrap();
        let snapshot = Snapshot {
            index: Index::scan(root).into(),
            ..Default::default()
        };
        let changed = source.replace("/old", "/new");
        let mut query = SpringQuery {
            config: None,
            module: None,
            profiles: None,
            path: Some(java.to_string_lossy().into_owned()),
            text: Some(changed.clone()),
        };
        let model = inspect(root, &snapshot, None, &query).unwrap();
        assert_eq!(model.routes.len(), 1);
        assert_eq!(model.routes[0].url, "/new");
        assert_eq!(std::fs::read_to_string(&java).unwrap(), source);
        let marks = markers(&sampan_java::syntax::read(&changed)).unwrap();
        assert_eq!(serde_json::to_value(marks).unwrap()[0]["url"], "/new");
        query.text = None;
        let model = inspect(root, &snapshot, None, &query).unwrap();
        assert_eq!(model.routes[0].url, "/old");
    }

    #[test]
    fn unrelated_modules_and_test_sources_do_not_mix() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        for name in ["north", "south"] {
            let dir = root.join(name);
            std::fs::create_dir_all(dir.join("src/test/java")).unwrap();
            std::fs::create_dir_all(dir.join("src/main/resources")).unwrap();
            std::fs::write(
                dir.join("Application.java"),
                format!("@Service class {name} {{}}"),
            )
            .unwrap();
            std::fs::write(dir.join("src/test/java/Fake.java"), "@Service class Fake {}").unwrap();
            std::fs::write(
                dir.join("src/main/resources/application.properties"),
                format!("name={name}"),
            )
            .unwrap();
        }
        let mut snapshot = Snapshot {
            index: Index::scan(root).into(),
            ..Default::default()
        };
        let roots = ["north","south"].map(|name| {
            let pom = root.join(name).join("pom.xml");
            std::fs::write(&pom, format!("<project><modelVersion>4.0.0</modelVersion><groupId>shop</groupId><artifactId>{name}</artifactId><version>1.0</version></project>")).unwrap();
            pom
        });
        let repo = sampan_maven::Repository::for_user(root);
        let env = sampan_maven::Environment::new("17", None, root.to_owned());
        let mut store = sampan_maven::ModelStore::new(repo, env);
        snapshot.reactor = sampan_maven::Reactor::load(&roots, &mut store).into();
        let mut query = SpringQuery {
            config: None,
            module: None,
            profiles: None,
            path: None,
            text: None,
        };
        assert!(inspect(root, &snapshot, None, &query).unwrap().beans.is_empty());
        query.module = Some(root.join("north").to_string_lossy().to_string());
        let model = serde_json::to_value(inspect(root, &snapshot, None, &query).unwrap()).unwrap();
        assert_eq!(model["beans"].as_array().unwrap().len(), 1);
        assert_eq!(model["beans"][0]["name"], "north");
        assert_eq!(model["environment"]["properties"][0]["value"], "north");
        query.module = Some(root.join("../elsewhere").to_string_lossy().to_string());
        assert!(inspect(root, &snapshot, None, &query).is_err());
    }
}
