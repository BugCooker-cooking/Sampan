//! Names for variables, made from what they hold.

use crate::decl::{TypeRef, is_primitive};
use crate::syntax::{children, is_name, text_of};
use tree_sitter::Node;

/// `OrderService` to `["Order", "Service"]`, `URLParser` to `["URL", "Parser"]`.
pub fn words(name: &str) -> Vec<&str> {
    let chars: Vec<(usize, char)> = name.char_indices().collect();
    let mut starts = vec![0];
    for i in 1..chars.len() {
        let (before, c) = (chars[i - 1].1, chars[i].1);
        let next_is_small = chars.get(i + 1).is_some_and(|n| n.1.is_lowercase());
        if c.is_uppercase() && (!before.is_uppercase() || next_is_small) || before == '_' && c != '_' {
            starts.push(chars[i].0);
        }
    }
    let ends = starts.iter().skip(1).copied().chain([name.len()]);
    let parts = starts.iter().copied().zip(ends);
    parts
        .map(|(a, b)| name[a..b].trim_end_matches('_'))
        .filter(|w| !w.is_empty())
        .collect()
}

/// `OrderService` to `orderService`, `URLParser` to `urlParser`.
pub fn small(name: &str) -> String {
    let first = words(name).first().map_or(0, |w| w.len());
    format!("{}{}", name[..first].to_lowercase(), &name[first..])
}

/// `name` to `Name`.
pub fn capital(name: &str) -> String {
    let mut chars = name.chars();
    chars.next().map_or_else(String::new, |c| {
        c.to_uppercase().collect::<String>() + chars.as_str()
    })
}

/// `order` to `orders`.
pub fn plural(name: &str) -> String {
    let vowel_before = |n: usize| {
        name.chars()
            .rev()
            .nth(n)
            .is_some_and(|c| "aeiouAEIOU".contains(c))
    };
    if name.ends_with(['s', 'x', 'z']) || name.ends_with("ch") || name.ends_with("sh") {
        format!("{name}es")
    } else if name.ends_with('y') && !vowel_before(1) {
        format!("{}ies", &name[..name.len() - 1])
    } else {
        format!("{name}s")
    }
}

const COLLECTIONS: [&str; 12] = [
    "List",
    "Set",
    "Collection",
    "Iterable",
    "Stream",
    "Queue",
    "Deque",
    "ArrayList",
    "LinkedList",
    "HashSet",
    "LinkedHashSet",
    "TreeSet",
];

/// Names for a variable of a type, the best one first.
pub fn for_type(ty: &TypeRef) -> Vec<String> {
    let name = ty.name.trim_start_matches('#');
    let simple = name.rsplit('.').next().unwrap_or(name);
    if ty.is_unknown() || name == "void" {
        return Vec::new();
    }
    if ty.dims > 0 {
        let element = TypeRef {
            dims: ty.dims - 1,
            ..ty.clone()
        };
        return if element.is_primitive() {
            vec!["values".into(), "array".into()]
        } else {
            for_type(&element).iter().map(|n| plural(n)).collect()
        };
    }
    if is_primitive(name) {
        let names: &[&str] = match name {
            "int" => &["i", "n", "count"],
            "long" => &["l", "id"],
            "boolean" => &["flag", "b"],
            "double" | "float" => &["value", "d"],
            "char" => &["c"],
            _ => &["b"],
        };
        return names.iter().map(|n| (*n).to_owned()).collect();
    }
    let mut out: Vec<String> = Vec::new();
    if let (true, [element]) = (COLLECTIONS.contains(&simple), ty.args.as_slice()) {
        if element.name.rsplit('.').next() == Some("String") {
            out.push("strings".into());
        }
        let long = for_type(element).into_iter().filter(|n| n.len() > 1);
        out.extend(long.map(|n| plural(&n)));
    }
    if let ("Optional", [inner]) = (simple, ty.args.as_slice()) {
        out.extend(for_type(inner));
    }
    match simple {
        "String" => out.extend(["s".into(), "text".into(), "name".into()]),
        "Class" => out.extend(["type".into(), "clazz".into()]),
        "Object" => out.extend(["o".into(), "value".into()]),
        "Integer" | "Long" | "Short" | "Byte" | "Double" | "Float" | "BigDecimal" | "BigInteger" => {
            out.push("value".into())
        }
        _ => {
            let parts = words(simple);
            // `OrderServiceImpl`: what it is called by those who use it.
            let is_decoration =
                |w: &&str| matches!(*w, "Impl" | "DTO" | "Dto" | "VO" | "Vo" | "PO" | "Entity");
            if parts.len() > 1 && parts.last().is_some_and(is_decoration) {
                let cut = simple.len() - parts[parts.len() - 1].len();
                out.push(small(&simple[..cut]));
            }
            let mut from = 0;
            for part in &parts {
                out.push(small(&simple[from..]));
                from += part.len();
            }
        }
    }
    distinct(out)
}

/// Names for what an expression gives: `order.getTotalPrice()` is a
/// `totalPrice` or a `price`.
pub fn for_expression(node: Node, text: &str) -> Vec<String> {
    let named = |field: &str| {
        node.child_by_field_name(field)
            .map(|n| text_of(n, text).to_owned())
    };
    let name = match node.kind() {
        "method_invocation" => named("name").map(|name| {
            let parts = words(&name);
            let is_verb = [
                "get", "is", "has", "find", "create", "load", "build", "to", "of", "new", "query", "select",
                "list",
            ]
            .contains(&parts[0]);
            let rest = if is_verb { &name[parts[0].len()..] } else { &name };
            // `findOrderById`: by what it was found does not matter.
            let cut = rest.find("By").filter(|i| *i > 0).unwrap_or(rest.len());
            rest[..cut].to_owned()
        }),
        "field_access" => named("field"),
        "parenthesized_expression" | "cast_expression" => {
            return children(node)
                .last()
                .map_or_else(Vec::new, |n| for_expression(n, text));
        }
        "string_literal" => {
            let inner: String = text_of(node, text).trim_matches('"').chars().take(30).collect();
            let words: Vec<_> = inner
                .split(|c: char| !c.is_alphanumeric())
                .filter(|w| !w.is_empty())
                .collect();
            let is_short = (1..=3).contains(&words.len()) && inner.is_ascii();
            is_short.then(|| words.iter().map(|w| capital(&w.to_lowercase())).collect())
        }
        _ => None,
    };
    let Some(name) = name else { return Vec::new() };
    let parts = words(&name);
    let mut out = Vec::new();
    let mut from = 0;
    for part in &parts {
        out.push(small(&name[from..]));
        from += part.len();
    }
    distinct(out)
}

fn distinct(names: Vec<String>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for name in names {
        if is_name(&name) && !out.contains(&name) {
            out.push(name);
        }
    }
    out
}

/// A name that is not taken yet: `order`, `order1`, `order2`.
pub fn free(wanted: &str, is_taken: impl Fn(&str) -> bool) -> String {
    if !is_taken(wanted) {
        return wanted.to_owned();
    }
    (1..)
        .map(|i| format!("{wanted}{i}"))
        .find(|n| !is_taken(n))
        .expect("there are enough numbers")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::syntax::parse;

    #[test]
    fn names_are_split_into_words() {
        assert_eq!(words("OrderService"), ["Order", "Service"]);
        assert_eq!(words("URLParser"), ["URL", "Parser"]);
        assert_eq!(words("MAX_SIZE"), ["MAX", "SIZE"]);
        assert_eq!(words("order"), ["order"]);
        assert_eq!(small("URLParser"), "urlParser");
        assert_eq!(small("SKU"), "sku");
        assert_eq!(small("Order"), "order");
        assert_eq!(capital("price"), "Price");
        assert_eq!(
            ["box", "category", "key", "order"].map(plural),
            ["boxes", "categories", "keys", "orders"]
        );
    }

    #[test]
    fn variables_are_named_after_their_type() {
        let of = |name: &str, args: Vec<TypeRef>| TypeRef {
            name: name.into(),
            args,
            dims: 0,
            ..Default::default()
        };
        assert_eq!(
            for_type(&of("shop.OrderService", vec![])),
            ["orderService", "service"]
        );
        assert_eq!(
            for_type(&of("OrderServiceImpl", vec![])),
            ["orderService", "orderServiceImpl", "serviceImpl", "impl"]
        );
        let orders = of("java.util.List", vec![of("shop.Order", vec![])]);
        assert_eq!(for_type(&orders), ["orders", "list"]);
        assert_eq!(
            for_type(&TypeRef {
                dims: 1,
                ..of("shop.Order", vec![])
            }),
            ["orders"]
        );
        assert!(
            for_type(&of("java.lang.Package", vec![])).is_empty(),
            "`package` is a keyword"
        );
        assert!(for_type(&TypeRef::unknown()).is_empty());
    }

    #[test]
    fn variables_are_named_after_what_they_are_set_to() {
        let names = |expression: &str| {
            let text = format!("class A {{ Object o = {expression}; }}");
            let tree = parse(&text);
            let at = text.find('=').unwrap() + 2;
            let node = tree
                .root_node()
                .named_descendant_for_byte_range(at, at + expression.len())
                .unwrap();
            for_expression(node, &text)
        };
        assert_eq!(names("order.getTotalPrice()"), ["totalPrice", "price"]);
        assert_eq!(names("mapper.selectOrderById(id)"), ["order"]);
        assert_eq!(names("(order.items)"), ["items"]);
        assert_eq!(names("\"not found\""), ["notFound", "found"]);
        assert!(names("a + b").is_empty());
    }

    #[test]
    fn taken_names_get_a_number() {
        assert_eq!(free("order", |n| n == "order" || n == "order1"), "order2");
        assert_eq!(free("order", |_| false), "order");
    }
}
