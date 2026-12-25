//! Maven's version order and version ranges.

use std::cmp::Ordering;

#[derive(Debug, Clone, PartialEq, Eq)]
enum Part {
    Number(u64),
    Text(String),
}

impl Part {
    /// Qualifiers in the order Maven gives them. A release ("") is newer than
    /// its snapshots and older than its service packs.
    fn rank(&self) -> (u8, &str) {
        match self {
            Part::Number(_) => (9, ""),
            Part::Text(t) => match t.as_str() {
                "alpha" | "a" => (0, ""),
                "beta" | "b" => (1, ""),
                "milestone" | "m" => (2, ""),
                "rc" | "cr" => (3, ""),
                "snapshot" => (4, ""),
                "" | "final" | "ga" | "release" => (5, ""),
                "sp" => (6, ""),
                other => (7, other),
            },
        }
    }
}

fn parts(version: &str) -> Vec<Part> {
    let mut parts: Vec<Part> = Vec::new();
    let mut current = String::new();
    let mut push = |current: &mut String| {
        if !current.is_empty() {
            parts.push(match current.parse() {
                Ok(n) => Part::Number(n),
                Err(_) => Part::Text(current.to_lowercase()),
            });
            current.clear();
        }
    };
    let mut was_digit = None;
    for c in version.chars() {
        if matches!(c, '.' | '-' | '_' | '+') {
            push(&mut current);
            was_digit = None;
            continue;
        }
        if was_digit.is_some_and(|d| d != c.is_ascii_digit()) {
            push(&mut current);
        }
        was_digit = Some(c.is_ascii_digit());
        current.push(c);
    }
    push(&mut current);
    // `1.0` and `1.0.0.Final` are the same release.
    while parts
        .last()
        .is_some_and(|p| *p == Part::Number(0) || matches!(p, Part::Text(_)) && p.rank().0 == 5)
    {
        parts.pop();
    }
    parts
}

pub fn compare(a: &str, b: &str) -> Ordering {
    let (a, b) = (parts(a), parts(b));
    for i in 0..a.len().max(b.len()) {
        let order = match (a.get(i), b.get(i)) {
            (Some(Part::Number(x)), Some(Part::Number(y))) => x.cmp(y),
            (Some(Part::Number(0)), None) | (None, Some(Part::Number(0))) => Ordering::Equal,
            (x, y) => {
                let release = Part::Text(String::new());
                x.unwrap_or(&release).rank().cmp(&y.unwrap_or(&release).rank())
            }
        };
        if order.is_ne() {
            return order;
        }
    }
    Ordering::Equal
}

pub fn is_range(version: &str) -> bool {
    version.starts_with(['[', '('])
}

/// A Maven version marker, a range, or what Gradle also asks for: `1.+`, `+` and `latest.release`.
pub fn is_dynamic(version: &str) -> bool {
    matches!(version, "RELEASE" | "LATEST")
        || is_range(version)
        || version.ends_with('+')
        || version.starts_with("latest.")
}

/// Checks `version` against a range such as `[1.0,2.0)` or `[1.5],[2.0,)`,
/// or against Gradle's `1.+` and `latest.*`.
pub fn in_range(range: &str, version: &str) -> bool {
    if let Some(prefix) = range.strip_suffix('+') {
        return version.starts_with(prefix);
    }
    match range {
        "latest.release" => return !version.ends_with("-SNAPSHOT"),
        "latest.integration" => return true,
        _ => {}
    }
    let mut rest = range.trim();
    while let Some(end) = rest.find([']', ')']) {
        let (set, tail) = rest.split_at(end + 1);
        rest = tail.trim_start_matches([',', ' ']);
        let (open, close) = (set.starts_with('['), set.ends_with(']'));
        let body = &set[1..set.len() - 1];
        let (low, high) = body.split_once(',').unwrap_or((body, body));
        let above = low.trim().is_empty()
            || matches!(
                (compare(version, low.trim()), open),
                (Ordering::Greater, _) | (Ordering::Equal, true)
            );
        let below = high.trim().is_empty()
            || matches!(
                (compare(version, high.trim()), close),
                (Ordering::Less, _) | (Ordering::Equal, true)
            );
        if above && below {
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn follows_mavens_order() {
        let ascending = [
            "1.0-alpha-1",
            "1.0-beta",
            "1.0-M2",
            "1.0-RC1",
            "1.0-SNAPSHOT",
            "1.0",
            "1.0-sp1",
            "1.0.1",
            "1.9",
            "1.10",
            "2",
        ];
        for pair in ascending.windows(2) {
            assert_eq!(
                compare(pair[0], pair[1]),
                Ordering::Less,
                "{} < {}",
                pair[0],
                pair[1]
            );
        }
        assert_eq!(compare("1.0", "1.0.0.Final"), Ordering::Equal);
        assert_eq!(compare("5.0.0.RELEASE", "5.0.0"), Ordering::Equal);
    }

    #[test]
    fn ranges() {
        assert!(in_range("[1.0,2.0)", "1.5"));
        assert!(!in_range("[1.0,2.0)", "2.0"));
        assert!(in_range("[1.5]", "1.5") && !in_range("[1.5]", "1.6"));
        assert!(in_range("(,1.0],[1.2,)", "3") && !in_range("(,1.0],[1.2,)", "1.1"));
    }

    #[test]
    fn gradles_dynamic_versions() {
        assert!(is_dynamic("1.+") && is_dynamic("+") && is_dynamic("latest.release") && !is_dynamic("1.0"));
        assert!(in_range("1.+", "1.9") && !in_range("1.+", "2.0") && in_range("+", "7"));
        assert!(in_range("latest.release", "2.0") && !in_range("latest.release", "2.1-SNAPSHOT"));
    }
}
