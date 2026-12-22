//! What a program gives to a statement of MyBatis: the parameters of the method
//! it belongs to, and everything that can be reached from them.
//!
//! The names follow the rules of MyBatis. Several parameters, and those with a
//! `@Param`, have their names. The only one without a `@Param` has none: what
//! counts then are its properties.

use sampan_database::complete::Given;
use sampan_java::decl::{Flags, Member, MemberKind, Param, TypeKind, TypeRef};
use sampan_java::types::{Found, Graph, Origin};
use std::ops::Range;

/// Parameters that are for MyBatis itself.
const FOR_MYBATIS: [&str; 2] = ["RowBounds", "ResultHandler"];

/// What MyBatis calls the types one needs all the time.
pub(super) const ALIASES: [(&str, &str); 22] = [
    ("string", "java.lang.String"),
    ("long", "java.lang.Long"),
    ("int", "java.lang.Integer"),
    ("integer", "java.lang.Integer"),
    ("map", "java.util.Map"),
    ("hashmap", "java.util.HashMap"),
    ("boolean", "java.lang.Boolean"),
    ("decimal", "java.math.BigDecimal"),
    ("bigdecimal", "java.math.BigDecimal"),
    ("biginteger", "java.math.BigInteger"),
    ("date", "java.util.Date"),
    ("double", "java.lang.Double"),
    ("float", "java.lang.Float"),
    ("short", "java.lang.Short"),
    ("byte", "java.lang.Byte"),
    ("object", "java.lang.Object"),
    ("list", "java.util.List"),
    ("arraylist", "java.util.ArrayList"),
    ("collection", "java.util.Collection"),
    ("_long", "long"),
    ("_int", "int"),
    ("_boolean", "boolean"),
];

/// Where a name comes from.
#[derive(Debug, Clone)]
pub(super) enum Source {
    /// A field or a getter.
    Member(Found),
    /// A parameter of this method.
    Parameter(Found),
    /// A tag, such as `<foreach item>`, and where the name is in the file.
    Tag(Range<usize>),
    /// Another place uses it. That is all there is to know.
    Used,
}

/// Something that can be written between `#{` and `}`.
#[derive(Debug, Clone)]
pub(super) struct Name {
    pub name: String,
    pub ty: TypeRef,
    pub source: Source,
}

/// What MyBatis does with a type.
pub(super) enum Shape {
    /// It is one value.
    Single,
    /// It has several of these.
    List(TypeRef),
    Map(TypeRef, TypeRef),
    /// It has properties.
    Bean,
    Unknown,
}

pub(super) struct Scope<'a> {
    graph: Graph<'a>,
    /// What can be named, the nearest first.
    pub names: Vec<Name>,
}

/// The text of `"id"`, or of a constant that everybody uses.
fn given_name(argument: &str) -> Option<String> {
    let text = argument.trim();
    match text.strip_prefix('"').and_then(|t| t.strip_suffix('"')) {
        Some(name) => Some(name.to_owned()),
        // The one of MyBatis-Plus
        None if matches!(text, "Constants.WRAPPER" | "WRAPPER") => Some("ew".to_owned()),
        None => None,
    }
}

/// The property that a method reads, as MyBatis sees it.
fn property_of(method: &Member) -> Option<String> {
    if !method.params.is_empty() || method.is_static() || method.name == "getClass" {
        return None;
    }
    let is_boolean = || {
        matches!(
            method.ty.name.as_str(),
            "boolean" | "Boolean" | "java.lang.Boolean"
        )
    };
    let rest = method
        .name
        .strip_prefix("get")
        .or_else(|| method.name.strip_prefix("is").filter(|_| is_boolean()))?;
    let mut letters = rest.chars();
    let first = letters.next()?;
    let is_word = letters.next().is_some_and(char::is_uppercase);
    Some(if is_word {
        rest.to_owned()
    } else {
        first.to_lowercase().chain(rest.chars().skip(1)).collect()
    })
}

/// A part of a path, without the `[0]` that takes one of several.
fn without_index(part: &str) -> (&str, bool) {
    let part = part.trim();
    part.split_once('[')
        .map_or((part, false), |(name, _)| (name.trim(), true))
}

impl<'a> Scope<'a> {
    pub fn empty(graph: Graph<'a>) -> Self {
        Scope {
            graph,
            names: Vec::new(),
        }
    }

    /// What a method of a mapper gives to its statement.
    pub fn of_method(graph: Graph<'a>, mapper: &str, method: &str) -> Option<Self> {
        let found = graph.methods(&TypeRef::new(mapper), method).into_iter().next()?;
        Some(Scope::of_found(graph, &found))
    }

    pub fn of_found(graph: Graph<'a>, found: &Found) -> Self {
        let mut scope = Scope::empty(graph);
        let params: Vec<&Param> = found
            .member()
            .params
            .iter()
            .filter(|p| !FOR_MYBATIS.contains(&p.ty.name.rsplit('.').next().unwrap_or("")))
            .collect();
        let source = || Source::Parameter(found.clone());
        let only = match &params[..] {
            [only] if only.annotation("Param").is_none() => Some(*only),
            _ => None,
        };
        for param in params {
            let ty = graph.member_type(found, &param.ty);
            let name = match param.annotation("Param") {
                // A constant that nobody here knows the value of.
                Some(annotation) => annotation.arg("value").and_then(given_name),
                None => Some(param.name.clone()),
            };
            let Some(name) = name.filter(|n| !n.is_empty()) else {
                continue;
            };
            if only.is_none() {
                scope.add(name, ty, source());
                continue;
            }
            match scope.shape(&ty) {
                Shape::Bean => scope.names = scope.properties(&ty),
                // Nobody knows what is in it.
                Shape::Map(..) => {}
                Shape::List(_) => {
                    let others: &[&str] = match () {
                        () if ty.dims > 0 => &["array"],
                        () if ty.name.ends_with("List") => &["list", "collection"],
                        () => &["collection"],
                    };
                    for other in others {
                        scope.add((*other).to_owned(), ty.clone(), source());
                    }
                    if !others.contains(&name.as_str()) {
                        scope.add(name, ty, source());
                    }
                }
                Shape::Single | Shape::Unknown => scope.add(name, ty, source()),
            }
        }
        scope
    }

    /// A diagnostic requires a closed set of names. MyBatis also accepts
    /// arbitrary names for a lone scalar, and maps have no fixed property set.
    pub fn checked(graph: Graph<'a>, method: &Found) -> Option<Self> {
        let params: Vec<_> = method
            .member()
            .params
            .iter()
            .filter(|p| !FOR_MYBATIS.contains(&p.ty.name.rsplit('.').next().unwrap_or("")))
            .collect();
        for param in &params {
            if let Some(annotation) = param.annotation("Param") {
                given_name(annotation.arg("value")?)?;
            }
        }
        let scope = Scope::of_found(graph, method);
        if let [only] = &params[..]
            && only.annotation("Param").is_none()
        {
            let ty = graph.member_type(method, &only.ty);
            if !matches!(scope.shape(&ty), Shape::Bean) || !scope.is_own(&ty) {
                return None;
            }
        }
        (!scope.names.is_empty()).then_some(scope)
    }

    pub fn missing(&self, path: &str) -> bool {
        if path.is_empty()
            || path.len() > 256
            || path.contains('[')
            || !path
                .split('.')
                .all(|p| !p.is_empty() && p.chars().all(|c| c.is_alphanumeric() || matches!(c, '_' | '$')))
        {
            return false;
        }
        let first = path.split('.').next().unwrap_or("");
        let alias = |prefix: &str| {
            first
                .strip_prefix(prefix)
                .is_some_and(|s| s.parse::<usize>().is_ok())
        };
        if matches!(first, "_parameter" | "_databaseId") || alias("param") || alias("arg") || alias("") {
            return false;
        }
        if self.find(path).is_some() {
            return false;
        }
        let mut names = self.names.clone();
        for (i, part) in path.split('.').enumerate() {
            let Some(current) = names.iter().find(|n| n.name == part) else {
                return true;
            };
            if i >= 8 || !self.is_own(&current.ty) || !matches!(self.shape(&current.ty), Shape::Bean) {
                return false;
            }
            names = self.properties(&current.ty);
            if names.is_empty() {
                return false;
            }
        }
        false
    }

    /// What `parameterType` says. It is only needed if there is no method.
    pub fn of_type(graph: Graph<'a>, name: &str) -> Self {
        let mut scope = Scope::empty(graph);
        let ty = TypeRef::new(name.trim());
        if matches!(scope.shape(&ty), Shape::Bean) {
            scope.names = scope.properties(&ty);
        }
        scope
    }

    fn add(&mut self, name: String, ty: TypeRef, source: Source) {
        self.names.push(Name { name, ty, source });
    }

    /// Adds what a tag names. It hides what had the name before.
    pub fn add_tag(&mut self, name: &str, ty: TypeRef, at: Range<usize>) {
        let name = name.trim();
        if name.is_empty() {
            return;
        }
        self.names.retain(|n| n.name != name);
        let source = Source::Tag(at);
        let name = name.to_owned();
        self.names.insert(0, Name { name, ty, source });
    }

    /// Adds a name or a path that nothing is known about, but that is in use.
    pub fn add_used(&mut self, path: &str) {
        self.add(path.to_owned(), TypeRef::unknown(), Source::Used);
    }

    /// Adds what `<foreach collection item index>` names.
    pub fn add_loop(&mut self, collection: &str, item: (&str, Range<usize>), index: (&str, Range<usize>)) {
        let ty = self.find(collection).map(|n| self.shape(&n.ty));
        let (key, one) = match ty {
            Some(Shape::List(one)) => (TypeRef::new("int"), one),
            Some(Shape::Map(key, one)) => (key, one),
            _ => (TypeRef::unknown(), TypeRef::unknown()),
        };
        self.add_tag(index.0, key, index.1);
        self.add_tag(item.0, one, item.1);
    }

    pub fn shape(&self, ty: &TypeRef) -> Shape {
        let argument = |of: &TypeRef, i: usize| of.args.get(i).cloned().unwrap_or_else(TypeRef::unknown);
        if ty.dims > 0 {
            // That is what a file or a picture is in.
            if ty.dims == 1 && matches!(ty.name.as_str(), "byte" | "java.lang.Byte" | "Byte") {
                return Shape::Single;
            }
            return Shape::List(TypeRef {
                dims: ty.dims - 1,
                ..ty.clone()
            });
        }
        if ty.is_unknown() || ty.variable().is_some() || ty.name == "java.lang.Object" {
            return Shape::Unknown;
        }
        if ty.is_primitive() {
            return Shape::Single;
        }
        if let Some(map) = self.graph.as_super(ty, "java.util.Map") {
            return Shape::Map(argument(&map, 0), argument(&map, 1));
        }
        if let Some(list) = self.graph.as_super(ty, "java.lang.Iterable") {
            return Shape::List(argument(&list, 0));
        }
        let Some(entry) = self.graph.types.find(&ty.name) else {
            // Without a JDK, there are only the names.
            let simple = ty.name.strip_prefix("java.util.").unwrap_or("");
            return match () {
                () if simple.ends_with("Map") => Shape::Map(argument(ty, 0), argument(ty, 1)),
                () if simple.ends_with("List") || simple.ends_with("Set") || simple == "Collection" => {
                    Shape::List(argument(ty, 0))
                }
                () if ty.name.starts_with("java.") => Shape::Single,
                () => Shape::Unknown,
            };
        };
        let is_value = entry.decl.kind == TypeKind::Enum
            || ty.name.starts_with("java.")
            || ty.name.starts_with("javax.");
        if is_value { Shape::Single } else { Shape::Bean }
    }

    /// Whether the project has the source code of a type.
    fn is_own(&self, ty: &TypeRef) -> bool {
        let entry = self.graph.types.find(&ty.name);
        entry.is_some_and(|e| matches!(e.origin, Origin::Source { .. }))
    }

    /// The properties of a class, its own ones first.
    pub fn properties(&self, ty: &TypeRef) -> Vec<Name> {
        let mut found: Vec<Name> = Vec::new();
        let members = self.graph.members(ty);
        // Fields first: they are where somebody would look for a property.
        for of_fields in [true, false] {
            for one in &members {
                let member = one.member();
                let name = match member.kind {
                    MemberKind::Field if of_fields && !member.is_static() => {
                        let is_source = matches!(one.owner.origin, Origin::Source { .. });
                        is_source.then(|| member.name.clone())
                    }
                    MemberKind::Method if !of_fields => property_of(member),
                    _ => None,
                };
                let Some(name) = name.filter(|n| !found.iter().any(|f| f.name == *n)) else {
                    continue;
                };
                found.push(Name {
                    name,
                    ty: self.graph.member_type(one, &member.ty),
                    source: Source::Member(one.clone()),
                });
            }
        }
        found
    }

    /// What can follow a path: its properties, or all names if it is empty.
    pub fn below(&self, path: &str) -> Vec<Name> {
        if path.is_empty() {
            return self.names.clone();
        }
        let Some(owner) = self.find(path) else {
            return Vec::new();
        };
        match self.shape(&owner.ty) {
            Shape::Bean => self.properties(&owner.ty),
            _ => Vec::new(),
        }
    }

    /// What `query.user.name` stands for.
    pub fn find(&self, path: &str) -> Option<Name> {
        if let Some(known) = self.names.iter().find(|n| n.name == path) {
            return Some(known.clone());
        }
        let mut parts = path.split('.').map(without_index);
        let one = |mut name: Name, is_indexed: bool| {
            if is_indexed {
                name.ty = match self.shape(&name.ty) {
                    Shape::List(one) | Shape::Map(_, one) => one,
                    _ => return None,
                };
            }
            Some(name)
        };
        let (first, is_indexed) = parts.next()?;
        let known = self.names.iter().find(|n| n.name == first)?;
        let mut at = one(known.clone(), is_indexed)?;
        for (name, is_indexed) in parts {
            let properties = self.properties(&at.ty);
            let next = properties.into_iter().find(|n| n.name == name)?;
            at = one(next, is_indexed)?;
        }
        Some(at)
    }

    /// All that can be given to the database, with the properties of the
    /// objects that the program hands over.
    pub fn given(&self) -> Vec<Given> {
        let mut out = Vec::new();
        let mut add = |name: String, ty: &TypeRef, is_list: bool| {
            out.push(Given {
                name,
                type_name: shown(ty),
                is_list,
            });
        };
        for name in &self.names {
            match self.shape(&name.ty) {
                Shape::Single | Shape::Unknown => add(name.name.clone(), &name.ty, false),
                Shape::List(_) => add(name.name.clone(), &name.ty, true),
                Shape::Map(..) => {}
                // Those of libraries have a lot that nobody wants in a statement.
                Shape::Bean if !self.is_own(&name.ty) => {}
                Shape::Bean => {
                    for property in self.properties(&name.ty) {
                        let path = format!("{}.{}", name.name, property.name);
                        match self.shape(&property.ty) {
                            Shape::Single | Shape::Unknown => add(path, &property.ty, false),
                            Shape::List(_) => add(path, &property.ty, true),
                            Shape::Map(..) | Shape::Bean => {}
                        }
                    }
                }
            }
        }
        out
    }
}

/// A type for people, nothing if it is not known.
pub(super) fn shown(ty: &TypeRef) -> String {
    if ty.is_unknown() || ty.name == "java.lang.Object" {
        String::new()
    } else {
        ty.display()
    }
}

/// The class that a name in a mapper file means.
pub(super) fn class_of(name: &str) -> &str {
    let small = name.to_lowercase();
    ALIASES
        .iter()
        .find(|(alias, _)| *alias == small)
        .map_or(name, |(_, class)| class)
}

/// Whether a method can have a statement in a mapper file.
pub(super) fn needs_statement(method: &Member) -> bool {
    const WRITTEN: [&str; 10] = [
        "Select",
        "Insert",
        "Update",
        "Delete",
        "SelectProvider",
        "InsertProvider",
        "UpdateProvider",
        "DeleteProvider",
        "Flush",
        "Override",
    ];
    method.kind == MemberKind::Method
        && method.flags.contains(Flags::ABSTRACT)
        && !method.is_static()
        && !WRITTEN.iter().any(|name| method.annotation(name).is_some())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn properties_are_called_as_mybatis_calls_them() {
        let unit = sampan_java::syntax::read(
            "class A { String getName() { return null; } boolean isDone() { return true; } String getURL() { return null; }
              String isOdd() { return null; } String get(int i) { return null; } String get() { return null; } }",
        );
        let names: Vec<_> = unit.types[0].members.iter().map(property_of).collect();
        let expected = [Some("name"), Some("done"), Some("URL"), None, None, None];
        assert_eq!(names, expected.map(|e| e.map(str::to_owned)));
    }

    #[test]
    fn names_are_in_quotes() {
        assert_eq!(given_name("\"id\"").as_deref(), Some("id"));
        assert_eq!(given_name("Constants.WRAPPER").as_deref(), Some("ew"));
        assert_eq!(given_name("Names.ID"), None);
        assert_eq!(without_index("items[0]"), ("items", true));
        assert_eq!(class_of("Long"), "java.lang.Long");
        assert_eq!(class_of("com.acme.Order"), "com.acme.Order");
    }
}
