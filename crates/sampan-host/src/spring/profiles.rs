//! Spring profile predicates. A mixed operator expression without parentheses
//! is ambiguous. Unknown/malformed expressions never activate a document.
use sampan_java::decl::Annotation;

pub(super) fn matches(expr: &str, active: &[String]) -> Option<bool> {
    fn group(expr: &str, active: &[String], level: usize) -> Option<bool> {
        let expr = expr.trim();
        if level > 16 || expr.is_empty() {
            return None;
        }
        let mut from = 0;
        let mut depth = 0u32;
        let mut chain = None;
        let mut value = false;
        for (i, c) in expr.char_indices() {
            match c {
                '(' => depth += 1,
                ')' => depth = depth.checked_sub(1)?,
                '|' | ',' | '&' if depth == 0 => {
                    let and = c == '&';
                    if chain.is_some_and(|was| was != and) {
                        return None;
                    }
                    let term = group(&expr[from..i], active, level + 1)?;
                    value = match chain {
                        None => term,
                        Some(true) => value && term,
                        Some(false) => value || term,
                    };
                    from = i + 1;
                    chain = Some(and);
                }
                _ => {}
            }
        }
        if depth != 0 {
            return None;
        }
        if let Some(and) = chain {
            let term = group(&expr[from..], active, level + 1)?;
            return Some(if and { value && term } else { value || term });
        }
        if let Some(without) = expr.strip_prefix('!') {
            return Some(!group(without, active, level + 1)?);
        }
        if let Some(inside) = expr.strip_prefix('(').and_then(|e| e.strip_suffix(')')) {
            return group(inside, active, level + 1);
        }
        if !valid_name(expr) {
            return None;
        }
        Some(active.iter().any(|name| name == expr))
    }
    if expr.len() > 2048 {
        return None;
    }
    group(expr, active, 0)
}

pub(super) fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 128
        && name
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | '.' | '+' | '@'))
}

pub(super) fn applies(profile: Option<&Annotation>, active: &[String], partial: &mut bool) -> bool {
    let Some(profile) = profile else { return true };
    if active.is_empty() {
        *partial = true;
        return false;
    }
    let value = profile.arg("value").unwrap_or("");
    let profiles = value
        .strip_prefix('{')
        .and_then(|v| v.strip_suffix('}'))
        .unwrap_or(value);
    let mut any = false;
    for item in profiles.split(',') {
        let Some(applies) = super::literal(item.trim()).and_then(|expr| matches(expr, active)) else {
            *partial = true;
            return false;
        };
        any |= applies;
    }
    any
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expressions_avoid_guessing_mixed_operators() {
        let names = ["dev".to_owned(), "db".to_owned()];
        assert_eq!(matches("dev & (db | csv) & !prod", &names), Some(true));
        assert_eq!(matches("prod | !(db & dev)", &names), Some(false));
        assert_eq!(matches("prod, test", &names), Some(false));
        for expr in ["dev | db & !prod", "()", "dev &", "(", "dev prod", "${env}"] {
            assert_eq!(matches(expr, &names), None);
        }
    }
}
