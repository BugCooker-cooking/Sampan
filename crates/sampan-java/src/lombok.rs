//! The members Lombok adds. They are derived from the annotations, so code
//! that calls a generated getter resolves without running the processor.

use crate::decl::*;

/// Adds everything Lombok would generate to the types of a file.
pub fn expand(unit: &mut SourceUnit) {
    let mut builders = Vec::new();
    for decl in &mut unit.types {
        builders.extend(builder_type(decl));
        let generated = generated_members(decl);
        decl.members.extend(generated);
    }
    unit.types.extend(builders);
}

/// The name of the builder class Lombok nests in a type.
pub fn builder_name(decl: &TypeDecl) -> Option<String> {
    let builder = decl
        .annotation("Builder")
        .or_else(|| decl.annotation("SuperBuilder"))?;
    let named = builder
        .arg("builderClassName")
        .map(|n| n.trim_matches('"').to_owned());
    Some(named.unwrap_or_else(|| format!("{}Builder", decl.simple_name())))
}

pub fn generated_members(decl: &TypeDecl) -> Vec<Member> {
    if decl.is_interface() {
        return Vec::new();
    }
    let has = |name: &str| decl.annotation(name).is_some();
    let data = has("Data");
    let value = has("Value")
        && !decl
            .annotation("Value")
            .is_some_and(|a| !a.args.is_empty() && !a.args.contains("staticConstructor"));
    let accessors = decl.annotation("Accessors");
    let chain = accessors.is_some_and(|a| a.arg("chain") == Some("true") || a.arg("fluent") == Some("true"));
    let fluent = accessors.is_some_and(|a| a.arg("fluent") == Some("true"));

    let written = |name: &str, params: usize| {
        decl.members.iter().any(|m| {
            m.kind == MemberKind::Method && m.name.eq_ignore_ascii_case(name) && m.params.len() == params
        })
    };
    let method = |name: String, ty: TypeRef, span: Span| Member {
        name,
        kind: MemberKind::Method,
        flags: Flags::PUBLIC | Flags::GENERATED,
        ty,
        params: Vec::new(),
        type_params: Vec::new(),
        throws: Vec::new(),
        annotations: Vec::new(),
        span,
    };
    let this = this_type(decl);
    let fields: Vec<&Member> = decl
        .members
        .iter()
        .filter(|m| m.kind == MemberKind::Field && !m.is_static())
        .collect();
    let mut out = Vec::new();

    for field in &fields {
        let hidden = |a: Option<&Annotation>| a.is_some_and(|a| a.args.contains("NONE"));
        let is_final = field.flags.contains(Flags::FINAL) || value;
        let boolean = field.ty.dims == 0 && field.ty.name == "boolean";
        let property = property_name(&field.name, boolean);

        let getter = field.annotation("Getter").or_else(|| decl.annotation("Getter"));
        if (getter.is_some() || data || value) && !hidden(getter) {
            let name = match (fluent, boolean) {
                (true, _) => field.name.clone(),
                (false, true) => format!("is{property}"),
                (false, false) => format!("get{property}"),
            };
            if !written(&name, 0) {
                out.push(method(name, field.ty.clone(), field.span));
            }
        }
        let setter = field.annotation("Setter").or_else(|| decl.annotation("Setter"));
        if (setter.is_some() || data) && !is_final && !hidden(setter) {
            let name = if fluent {
                field.name.clone()
            } else {
                format!("set{property}")
            };
            if !written(&name, 1) {
                let ty = if chain { this.clone() } else { TypeRef::new("void") };
                let mut m = method(name, ty, field.span);
                m.params.push(Param {
                    name: field.name.clone(),
                    ty: field.ty.clone(),
                });
                out.push(m);
            }
        }
        if field.annotation("With").is_some() || has("With") {
            let mut m = method(format!("with{property}"), this.clone(), field.span);
            m.params.push(Param {
                name: field.name.clone(),
                ty: field.ty.clone(),
            });
            out.push(m);
        }
    }

    let constructor = |params: Vec<&&Member>| {
        let mut m = method(decl.simple_name().to_owned(), this.clone(), decl.span);
        m.kind = MemberKind::Constructor;
        m.params = params
            .iter()
            .map(|f| Param {
                name: f.name.clone(),
                ty: f.ty.clone(),
            })
            .collect();
        m
    };
    let required = |f: &&&Member| f.flags.contains(Flags::FINAL) || f.annotation("NonNull").is_some();
    if has("NoArgsConstructor") {
        out.push(constructor(Vec::new()));
    }
    if has("AllArgsConstructor") || value {
        out.push(constructor(fields.iter().collect()));
    }
    let explicit = decl.members.iter().any(|m| m.kind == MemberKind::Constructor);
    if has("RequiredArgsConstructor")
        || data && !explicit && !has("NoArgsConstructor") && !has("AllArgsConstructor")
    {
        out.push(constructor(fields.iter().filter(required).collect()));
    }

    let loggers = [
        ("Slf4j", "org.slf4j.Logger"),
        ("Log4j2", "org.apache.logging.log4j.Logger"),
        ("CommonsLog", "org.apache.commons.logging.Log"),
        ("Log", "java.util.logging.Logger"),
    ];
    if let Some((_, logger)) = loggers.iter().find(|(annotation, _)| has(annotation)) {
        let mut log = method("log".into(), TypeRef::new(*logger), decl.span);
        log.kind = MemberKind::Field;
        log.flags = Flags::PRIVATE | Flags::STATIC | Flags::FINAL | Flags::GENERATED;
        out.push(log);
    }
    if let Some(builder) = builder_name(decl) {
        let mut m = method(
            "builder".into(),
            TypeRef::new(format!("{}.{builder}", decl.name)),
            decl.span,
        );
        m.flags |= Flags::STATIC;
        out.push(m);
    }
    out
}

/// The builder as a type of its own: one method per field, then `build`.
pub fn builder_type(decl: &TypeDecl) -> Option<TypeDecl> {
    let name = format!("{}.{}", decl.name, builder_name(decl)?);
    let this = TypeRef::new(name.clone());
    let method = |name: &str, ty: TypeRef, params: Vec<Param>, span: Span| Member {
        name: name.to_owned(),
        kind: MemberKind::Method,
        flags: Flags::PUBLIC | Flags::GENERATED,
        ty,
        params,
        type_params: Vec::new(),
        throws: Vec::new(),
        annotations: Vec::new(),
        span,
    };
    let mut members: Vec<Member> = decl
        .members
        .iter()
        .filter(|m| m.kind == MemberKind::Field && !m.is_static())
        .map(|f| {
            let param = Param {
                name: f.name.clone(),
                ty: f.ty.clone(),
            };
            method(&f.name, this.clone(), vec![param], f.span)
        })
        .collect();
    members.push(method("build", this_type(decl), Vec::new(), decl.span));
    Some(TypeDecl {
        name,
        kind: TypeKind::Class,
        flags: Flags::PUBLIC | Flags::STATIC | Flags::GENERATED,
        type_params: Vec::new(),
        superclass: None,
        interfaces: Vec::new(),
        annotations: Vec::new(),
        members,
        span: decl.span,
    })
}

fn this_type(decl: &TypeDecl) -> TypeRef {
    let args = decl
        .type_params
        .iter()
        .map(|p| TypeRef::new(p.name.clone()))
        .collect();
    TypeRef {
        name: decl.name.clone(),
        args,
        dims: 0,
        ..Default::default()
    }
}

/// `name` to `Name`. A `boolean isActive` is the property `Active`.
fn property_name(field: &str, boolean: bool) -> String {
    let base = match field.strip_prefix("is") {
        Some(rest) if boolean && rest.starts_with(|c: char| !c.is_lowercase()) => rest,
        _ => field,
    };
    let mut chars = base.chars();
    chars
        .next()
        .map(|c| c.to_uppercase().collect::<String>() + chars.as_str())
        .unwrap_or_default()
}

/// The fields a generated accessor may stand for: `getName` for `name`.
pub fn field_of_accessor(method: &str) -> Vec<String> {
    let lower_first = |text: &str| {
        let mut chars = text.chars();
        chars
            .next()
            .map(|c| c.to_lowercase().collect::<String>() + chars.as_str())
            .unwrap_or_default()
    };
    ["get", "set", "is", "with"]
        .iter()
        .filter_map(|p| method.strip_prefix(p))
        .filter(|rest| rest.starts_with(|c: char| !c.is_lowercase()))
        .flat_map(|rest| [lower_first(rest), format!("is{rest}")])
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::syntax::read;

    fn generated(source: &str) -> Vec<String> {
        generated_members(&read(source).types[0])
            .iter()
            .map(|m| format!("{} {}", m.ty.display(), m.signature()))
            .collect()
    }

    #[test]
    fn data_classes() {
        let code = "@Data class User { static int N; private Long id; private final String name; boolean isActive; \
                    @Getter(AccessLevel.NONE) private String secret; public String getName() { return name; } }";
        assert_eq!(
            generated(code),
            [
                "Long getId()",
                "void setId(Long id)",
                "boolean isActive()",
                "void setActive(boolean isActive)",
                "void setSecret(String secret)",
                "User User(String name)",
            ]
        );
    }

    #[test]
    fn chained_setters_loggers_and_builders() {
        let code = "@Setter @Accessors(chain = true) @Slf4j @Builder class A { int x; }";
        assert_eq!(
            generated(code),
            ["A setX(int x)", "Logger log", "ABuilder builder()"]
        );
        let builder = builder_type(&read(code).types[0]).unwrap();
        assert_eq!(builder.name, "A.ABuilder");
        let methods: Vec<_> = builder
            .members
            .iter()
            .map(|m| format!("{} {}", m.ty.display(), m.signature()))
            .collect();
        assert_eq!(methods, ["ABuilder x(int x)", "A build()"]);
    }

    #[test]
    fn springs_value_annotation_is_not_lomboks() {
        assert!(generated("@Value(\"${x}\") class A { int x; }").is_empty());
    }

    #[test]
    fn accessors_lead_back_to_fields() {
        assert_eq!(field_of_accessor("getName"), ["name", "isName"]);
        assert!(field_of_accessor("settle").is_empty());
    }
}
