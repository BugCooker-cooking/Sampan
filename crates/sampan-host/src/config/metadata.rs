//! What is known about configuration properties: the metadata that Spring
//! Boot puts into its jars, and what the project's own code reads.

use serde::Deserialize;
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

/// Where a property is declared, so that one can go there.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Source {
    /// A class, in a library or in the project.
    Type(String),
    /// A field or an `@Value` in the project.
    Code {
        path: Arc<Path>,
        offset: usize,
        length: usize,
    },
    /// Only a metadata file says so.
    Unknown,
}

#[derive(Debug, Clone)]
pub struct Property {
    /// As Spring writes it: `spring.datasource.driver-class-name`.
    pub name: String,
    /// The Java type as the metadata writes it, nested classes with `$`.
    /// Empty if it is not known.
    pub ty: String,
    pub description: String,
    pub default: Option<String>,
    pub deprecation: Option<Deprecation>,
    pub source: Source,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Deprecation {
    /// It no longer has any effect.
    pub is_error: bool,
    pub reason: String,
    pub replacement: String,
}

#[derive(Debug, Clone, Default)]
pub struct Hint {
    /// With a description each, which may be empty.
    pub values: Vec<(String, String)>,
    /// Such as `logger-name` or `class-reference`, with the `target` if it has one.
    pub providers: Vec<(String, Option<String>)>,
}

#[derive(Debug, Clone)]
pub struct Group {
    pub name: String,
    pub source: Source,
    /// All its properties are listed, so another key in it is a mistake.
    pub is_closed: bool,
}

/// The metadata of one jar or of the project.
#[derive(Debug, Clone, Default)]
pub struct Metadata {
    pub properties: Vec<Property>,
    pub groups: Vec<Group>,
    pub hints: HashMap<String, Hint>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Json {
    #[serde(default)]
    groups: Vec<JsonGroup>,
    #[serde(default)]
    properties: Vec<JsonProperty>,
    #[serde(default)]
    hints: Vec<JsonHint>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct JsonGroup {
    name: String,
    #[serde(rename = "type")]
    ty: Option<String>,
    source_type: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct JsonProperty {
    name: String,
    #[serde(rename = "type")]
    ty: Option<String>,
    description: Option<String>,
    source_type: Option<String>,
    default_value: Option<serde_json::Value>,
    #[serde(default)]
    deprecated: bool,
    deprecation: Option<JsonDeprecation>,
}

#[derive(Deserialize)]
struct JsonDeprecation {
    level: Option<String>,
    reason: Option<String>,
    replacement: Option<String>,
}

#[derive(Deserialize)]
struct JsonHint {
    name: String,
    #[serde(default)]
    values: Vec<JsonValue>,
    #[serde(default)]
    providers: Vec<JsonProvider>,
}

#[derive(Deserialize)]
struct JsonValue {
    value: serde_json::Value,
    description: Option<String>,
}

#[derive(Deserialize)]
struct JsonProvider {
    name: String,
    #[serde(default)]
    parameters: HashMap<String, serde_json::Value>,
}

/// A value as one would write it in a configuration file.
fn shown(value: &serde_json::Value) -> Option<String> {
    match value {
        serde_json::Value::String(s) => Some(s.clone()),
        serde_json::Value::Bool(_) | serde_json::Value::Number(_) => Some(value.to_string()),
        serde_json::Value::Array(items) => {
            let items: Option<Vec<_>> = items.iter().map(shown).collect();
            Some(items?.join(","))
        }
        _ => None,
    }
}

impl Metadata {
    /// Reads `spring-configuration-metadata.json`; `None` if it is not that.
    pub fn parse(bytes: &[u8]) -> Option<Self> {
        let json: Json = serde_json::from_slice(bytes).ok()?;
        let source = |ty: Option<String>| ty.map_or(Source::Unknown, |t| Source::Type(t.replace('$', ".")));
        let properties = json
            .properties
            .into_iter()
            .map(|p| Property {
                name: p.name,
                ty: p.ty.unwrap_or_default(),
                description: p.description.unwrap_or_default(),
                default: p.default_value.as_ref().and_then(shown),
                deprecation: (p.deprecated || p.deprecation.is_some()).then(|| {
                    let d = p.deprecation.unwrap_or(JsonDeprecation {
                        level: None,
                        reason: None,
                        replacement: None,
                    });
                    Deprecation {
                        is_error: d.level.as_deref() == Some("error"),
                        reason: d.reason.unwrap_or_default(),
                        replacement: d.replacement.unwrap_or_default(),
                    }
                }),
                source: source(p.source_type),
            })
            .collect();
        // A group made from a class lists everything that class has.
        let groups = json
            .groups
            .into_iter()
            .map(|g| Group {
                is_closed: g.ty.is_some() && g.source_type.is_some(),
                source: source(g.source_type.or(g.ty)),
                name: g.name,
            })
            .collect();
        let hints = json
            .hints
            .into_iter()
            .map(|h| {
                let values = h
                    .values
                    .iter()
                    .filter_map(|v| Some((shown(&v.value)?, v.description.clone().unwrap_or_default())))
                    .collect();
                let providers = h
                    .providers
                    .into_iter()
                    .map(|p| {
                        let target = p
                            .parameters
                            .get("target")
                            .and_then(|t| t.as_str())
                            .map(str::to_owned);
                        (p.name, target)
                    })
                    .collect();
                (h.name, Hint { values, providers })
            })
            .collect();
        Some(Metadata {
            properties,
            groups,
            hints,
        })
    }
}

/// How Spring compares names: `driverClassName`, `driver-class-name` and
/// `driver_class_name` are the same. Indexes of lists do not count.
pub fn relaxed(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    let mut chars = name.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '-' | '_' => {}
            '[' => {
                let inside: String = chars.by_ref().take_while(|c| *c != ']').collect();
                if !inside.chars().all(|c| c.is_ascii_digit()) {
                    out.push('.');
                    out.push_str(&inside.to_lowercase());
                }
            }
            _ => out.extend(c.to_lowercase()),
        }
    }
    out
}

/// Everything that is known for one module, from all its jars and its code.
#[derive(Debug, Default)]
pub struct Known {
    /// Sorted by their relaxed names, which are in `names`.
    pub properties: Vec<Property>,
    names: Vec<String>,
    groups: HashMap<String, Group>,
    hints: HashMap<String, Hint>,
}

impl Known {
    /// Earlier sources win over later ones with the same names.
    pub fn new(sources: &[Arc<Metadata>]) -> Self {
        let mut seen = HashMap::new();
        let mut properties = Vec::new();
        let mut groups: HashMap<String, Group> = HashMap::new();
        let mut hints: HashMap<String, Hint> = HashMap::new();
        for metadata in sources {
            for p in &metadata.properties {
                let key = relaxed(&p.name);
                if !seen.contains_key(&key) {
                    seen.insert(key.clone(), properties.len());
                    properties.push((key, p.clone()));
                }
            }
            for g in &metadata.groups {
                let key = relaxed(&g.name);
                match groups.get_mut(&key) {
                    // Two classes with the same prefix: both have to know a key.
                    Some(known) => known.is_closed &= g.is_closed,
                    None => {
                        groups.insert(key, g.clone());
                    }
                }
            }
            for (name, h) in &metadata.hints {
                hints.entry(relaxed(name)).or_insert_with(|| h.clone());
            }
        }
        properties.sort_by(|a, b| a.0.cmp(&b.0));
        let (names, properties) = properties.into_iter().unzip();
        Known {
            properties,
            names,
            groups,
            hints,
        }
    }

    pub fn property(&self, name: &str) -> Option<&Property> {
        let key = relaxed(name);
        self.names.binary_search(&key).ok().map(|i| &self.properties[i])
    }

    /// The properties below a prefix, which may be empty.
    pub fn below<'k>(&'k self, prefix: &str) -> impl Iterator<Item = &'k Property> + 'k {
        let key = relaxed(prefix);
        let start = if key.is_empty() {
            0
        } else {
            self.names.partition_point(|n| n.as_str() <= key.as_str())
        };
        let prefix = if key.is_empty() {
            String::new()
        } else {
            format!("{key}.")
        };
        self.names[start..]
            .iter()
            .zip(&self.properties[start..])
            .take_while(move |(n, _)| n.starts_with(&prefix))
            .map(|(_, p)| p)
    }

    /// Whether some property is below this name.
    pub fn has_below(&self, name: &str) -> bool {
        self.below(name).next().is_some()
    }

    /// The map property that this is a key of, as `logging.level` is for
    /// `logging.level.com.acme`.
    pub fn map_of(&self, name: &str) -> Option<&Property> {
        let mut rest = name;
        while let Some((before, _)) = rest.rsplit_once('.') {
            rest = before;
            if let Some(p) = self.property(rest) {
                return is_map(&p.ty).then_some(p);
            }
        }
        None
    }

    pub fn group(&self, name: &str) -> Option<&Group> {
        self.groups.get(&relaxed(name))
    }

    pub fn hint(&self, name: &str) -> Option<&Hint> {
        self.hints.get(&relaxed(name))
    }
}

pub fn is_map(ty: &str) -> bool {
    ty.starts_with("java.util.Map<")
        || ty.starts_with("java.util.Properties")
        || ty.starts_with("java.util.HashMap<")
        || ty.starts_with("java.util.LinkedHashMap<")
        || ty.starts_with("java.util.TreeMap<")
}

/// The type of what a list, a set or an array holds.
pub fn element(ty: &str) -> Option<&str> {
    if let Some(inner) = ty.strip_suffix("[]") {
        return Some(inner);
    }
    let (outer, rest) = ty.split_once('<')?;
    let is_collection = matches!(
        outer,
        "java.util.List"
            | "java.util.Set"
            | "java.util.Collection"
            | "java.util.ArrayList"
            | "java.util.LinkedHashSet"
    );
    is_collection.then(|| rest.strip_suffix('>').unwrap_or(rest))
}

/// The type of the values of a map.
pub fn map_value(ty: &str) -> Option<&str> {
    let inner = ty.split_once('<')?.1.strip_suffix('>')?;
    let mut depth = 0;
    for (i, c) in inner.char_indices() {
        match c {
            '<' => depth += 1,
            '>' => depth -= 1,
            ',' if depth == 0 => return Some(inner[i + 1..].trim()),
            _ => {}
        }
    }
    None
}

/// `Integer` for `java.lang.Integer`, `List<String>` for a list of strings.
pub fn short_type(ty: &str) -> String {
    let mut out = String::new();
    let mut word = String::new();
    let flush = |word: &mut String, out: &mut String| {
        let simple = word.rsplit(['.', '$']).next().unwrap_or(word);
        out.push_str(simple);
        word.clear();
    };
    for c in ty.chars() {
        if c.is_alphanumeric() || matches!(c, '.' | '$' | '_') {
            word.push(c);
        } else {
            flush(&mut word, &mut out);
            out.push(c);
            if c == ',' {
                out.push(' ');
            }
        }
    }
    flush(&mut word, &mut out);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const JSON: &str = r#"{
      "groups": [
        {"name": "server", "type": "org.acme.ServerProperties", "sourceType": "org.acme.ServerProperties"},
        {"name": "spring.datasource.druid"}
      ],
      "properties": [
        {"name": "server.port", "type": "java.lang.Integer", "description": "Server HTTP port.", "sourceType": "org.acme.ServerProperties", "defaultValue": 8080},
        {"name": "logging.level", "type": "java.util.Map<java.lang.String,java.lang.String>"},
        {"name": "spring.main.banner-mode", "type": "org.acme.Banner$Mode", "defaultValue": "console"},
        {"name": "logging.file", "type": "java.lang.String", "deprecated": true, "deprecation": {"level": "error", "replacement": "logging.file.name"}},
        {"name": "spring.profiles.active", "type": "java.util.List<java.lang.String>", "defaultValue": ["a", "b"]}
      ],
      "hints": [
        {"name": "logging.level.values", "values": [{"value": "trace"}, {"value": "debug", "description": "More."}], "providers": [{"name": "any"}]},
        {"name": "spring.datasource.driver-class-name", "providers": [{"name": "class-reference", "parameters": {"target": "java.sql.Driver"}}]}
      ]
    }"#;

    #[test]
    fn metadata_is_read() {
        let m = Metadata::parse(JSON.as_bytes()).unwrap();
        assert_eq!(m.properties.len(), 5);
        assert_eq!(m.properties[0].default.as_deref(), Some("8080"));
        assert_eq!(m.properties[2].source, Source::Unknown);
        assert_eq!(m.properties[4].default.as_deref(), Some("a,b"));
        let deprecation = m.properties[3].deprecation.clone().unwrap();
        assert!(deprecation.is_error && deprecation.replacement == "logging.file.name");
        assert!(m.groups[0].is_closed && !m.groups[1].is_closed);
        let hint = &m.hints["spring.datasource.driver-class-name"];
        assert_eq!(
            hint.providers,
            [("class-reference".to_owned(), Some("java.sql.Driver".to_owned()))]
        );
        assert_eq!(
            m.hints["logging.level.values"].values[1],
            ("debug".into(), "More.".into())
        );
        assert!(Metadata::parse(b"<xml/>").is_none());
    }

    #[test]
    fn names_are_compared_the_way_spring_does() {
        assert_eq!(
            relaxed("spring.datasource.driverClassName"),
            "spring.datasource.driverclassname"
        );
        assert_eq!(
            relaxed("spring.datasource.driver-class-name"),
            "spring.datasource.driverclassname"
        );
        assert_eq!(relaxed("spring.profiles.include[0]"), "spring.profiles.include");
        assert_eq!(
            relaxed("logging.level[com.acme.Shop]"),
            "logging.level.com.acme.shop"
        );
        let known = Known::new(&[Arc::new(Metadata::parse(JSON.as_bytes()).unwrap())]);
        assert_eq!(known.property("server.PORT").unwrap().name, "server.port");
        assert_eq!(
            known.map_of("logging.level.com.acme").unwrap().name,
            "logging.level"
        );
        assert!(known.map_of("server.port.x").is_none());
        let below: Vec<_> = known.below("spring").map(|p| p.name.as_str()).collect();
        assert_eq!(below, ["spring.main.banner-mode", "spring.profiles.active"]);
        assert_eq!(known.below("").count(), 5);
        assert!(known.has_below("spring.main") && !known.has_below("spring.mai"));
        assert!(known.group("SERVER").unwrap().is_closed);
        assert_eq!(known.hint("logging.level.values").unwrap().values.len(), 2);
    }

    #[test]
    fn types_are_taken_apart() {
        assert_eq!(
            short_type("java.util.Map<java.lang.String,org.acme.Banner$Mode>"),
            "Map<String, Mode>"
        );
        assert_eq!(
            element("java.util.List<java.lang.String>"),
            Some("java.lang.String")
        );
        assert_eq!(element("java.lang.String[]"), Some("java.lang.String"));
        assert_eq!(
            map_value("java.util.Map<java.lang.String,java.util.List<java.lang.String>>"),
            Some("java.util.List<java.lang.String>")
        );
        assert!(is_map("java.util.Map<java.lang.String,java.lang.String>") && !is_map("java.lang.String"));
    }
}
