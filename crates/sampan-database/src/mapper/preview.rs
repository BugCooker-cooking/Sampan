//! An explicit, local preview of a mapper. The caller picks branches and
//! collection sizes. Never evaluate OGNL, load classes or splice raw SQL.
use super::{Builder, Mapper, Node, Others, Page, Part, Piece, Properties, Sort, plain, with_properties};
use crate::{Kind, sql};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::ops::Range;
use ts_rs::TS;

const MAX_SQL: usize = 128 * 1024;
const MAX_ITEMS: usize = 20;
const MAX_PARAMETERS: usize = 256;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum MapperLimit {
    Incomplete,
    Unsupported,
    Raw,
    Multiple,
    Large,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum MapperControl {
    Condition,
    Branch,
    Count,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct MapperChoice {
    pub key: String,
    pub kind: MapperControl,
    pub label: String,
    pub branches: Vec<String>,
    pub value: u32,
}

#[derive(Debug, Clone, Default, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct MapperInput {
    #[serde(default)]
    pub choices: BTreeMap<String, u32>,
    /// Absent means unfilled. An empty string is a value.
    #[serde(default)]
    pub values: HashMap<String, String>,
    #[serde(default)]
    pub as_text: Vec<String>,
}

#[derive(Debug, Default)]
pub struct Rendered {
    pub piece: Piece,
    pub choices: Vec<MapperChoice>,
    pub limit: Option<MapperLimit>,
}

pub struct Bound {
    pub sql: String,
    pub names: Vec<String>,
    pub ready: bool,
    pub limit: Option<MapperLimit>,
}

impl Rendered {
    /// Unlike a general SQL console, a value is always data. Quotes typed as
    /// part of it belong to the text. Raw placeholders are displayed only.
    pub fn bind(&self, input: &MapperInput, kind: Kind) -> Bound {
        let text = &self.piece.text;
        let mut bound = Bound {
            sql: text.trim().to_owned(),
            names: Vec::new(),
            ready: false,
            limit: self.limit,
        };
        let mut block = |why| {
            bound.limit.get_or_insert(why);
        };
        if text.len() > MAX_SQL {
            block(MapperLimit::Large);
            return bound;
        }
        if text.contains("${") {
            block(MapperLimit::Raw);
        }
        let all = sql::statements(text, kind);
        let [statement] = all.as_slice() else {
            block(if all.is_empty() {
                MapperLimit::Incomplete
            } else {
                MapperLimit::Multiple
            });
            return bound;
        };
        if statement.tokens.iter().any(|t| t.is_open) {
            block(MapperLimit::Incomplete);
        }
        let mut filled = String::new();
        let mut previous = 0;
        let mut missing = false;
        let mut seen = HashSet::new();
        let mut matched = 0;
        for p in sql::parameters(text, statement, kind) {
            if p.is_raw {
                continue;
            }
            let token = &text[p.at.clone()];
            if !token.starts_with("#{") || !token.ends_with('}') || p.name.is_empty() {
                block(MapperLimit::Unsupported);
                continue;
            }
            matched += 1;
            if seen.insert(p.name.clone()) {
                if seen.len() > MAX_PARAMETERS {
                    block(MapperLimit::Large);
                    return bound;
                }
                bound.names.push(p.name.clone());
            }
            let Some(value) = input.values.get(&p.name) else {
                missing = true;
                continue;
            };
            if value.len() > 16 * 1024 || value.contains('\0') || filled.len() + value.len() > MAX_SQL {
                block(MapperLimit::Large);
                return bound;
            }
            filled.push_str(&text[previous..p.at.start]);
            let literal = ["true", "false", "null"]
                .iter()
                .any(|v| value.eq_ignore_ascii_case(v));
            if (literal || sql::is_number(value)) && !input.as_text.contains(&p.name) {
                filled.push_str(value);
            } else {
                filled.push_str(&sql::text_literal(value, kind));
            }
            previous = p.at.end;
        }
        if text.matches("#{").count() != matched {
            block(MapperLimit::Unsupported);
        }
        filled.push_str(&text[previous..]);
        bound.sql = filled.trim().to_owned();
        // Use the same checked, whitespace-only layout as the SQL console.
        // Building a fresh string avoids shifting long statements per gap.
        if bound.sql.len() <= 32 * 1024 {
            let edits = crate::format::format(&bound.sql, kind, &(0..bound.sql.len()));
            if !edits.is_empty() {
                let mut formatted = String::with_capacity(bound.sql.len());
                let mut at = 0;
                for edit in edits {
                    formatted.push_str(&bound.sql[at..edit.at.start]);
                    formatted.push_str(&edit.text);
                    at = edit.at.end;
                }
                formatted.push_str(&bound.sql[at..]);
                bound.sql = formatted;
            }
        }
        if !missing && bound.limit.is_none() {
            let checked = sql::statements(&bound.sql, kind);
            if checked.len() == 1 && sql::parameters(&bound.sql, &checked[0], kind).is_empty() {
                bound.ready = true;
            } else {
                bound.limit = Some(MapperLimit::Unsupported);
            }
        }
        bound
    }
}

impl Piece {
    /// Keep source ranges for spans that have not been substituted.
    fn append(&mut self, piece: &Piece, range: Range<usize>) {
        let offset = self.text.len();
        self.text.push_str(&piece.text[range.clone()]);
        for part in &piece.parts {
            let lo = part.at.max(range.start);
            let hi = (part.at + part.length).min(range.end);
            if lo < hi {
                self.parts.push(Part {
                    at: offset + lo - range.start,
                    length: hi - lo,
                    from: part.from + lo - part.at,
                    is_raw: part.is_raw,
                });
            }
        }
    }
}

struct Renderer<'a> {
    kind: Kind,
    others: Others<'a>,
    input: &'a MapperInput,
    result: Rendered,
    trail: Vec<String>,
    visits: usize,
}

fn trim(text: &str, prefixes: &str, suffixes: &str) -> Range<usize> {
    let mut content = text.trim_start();
    let mut start = text.len() - content.len();
    content = content.trim_end();
    for word in prefixes.split('|').filter(|s| !s.is_empty()) {
        if content
            .get(..word.len())
            .is_some_and(|s| s.eq_ignore_ascii_case(word))
        {
            let next = content[word.len()..].trim_start();
            start += content.len() - next.len();
            content = next;
            break;
        }
    }
    for word in suffixes.split('|').map(str::trim).filter(|s| !s.is_empty()) {
        let Some(end) = content.len().checked_sub(word.len()) else {
            continue;
        };
        if content.get(end..).is_some_and(|s| s.eq_ignore_ascii_case(word)) {
            content = content[..end].trim_end();
            break;
        }
    }
    start..start + content.len()
}

// Completion deliberately accepts unfinished XML. An executable preview
// must not silently drop part of a predicate when a tag is missing.
fn complete(mapper: &Mapper, node: &Node) -> bool {
    let raw = &mapper.text[node.at.clone()];
    match node.sort {
        Sort::Text => true,
        Sort::Raw => raw.ends_with("]]>"),
        Sort::Element => {
            !node.is_open
                && (node.inner.end < node.at.end && raw.ends_with('>')
                    || node.inner.is_empty() && raw.ends_with("/>"))
                && node.attributes.iter().all(|a| a.value.is_some())
                && node.children.iter().all(|n| complete(mapper, n))
        }
    }
}

pub fn render(mapper: &Mapper, node: &Node, kind: Kind, input: &MapperInput, others: Others) -> Rendered {
    let page = Page {
        mapper,
        is_here: true,
    };
    let mut renderer = Renderer {
        kind,
        others,
        input,
        result: Rendered::default(),
        trail: vec![],
        visits: 0,
    };
    if !complete(mapper, node) {
        renderer.stop(MapperLimit::Incomplete);
    }
    renderer.result.piece = renderer.content(&page, node, "", &Properties::new());
    renderer.result.piece.statement = node.at.clone();
    renderer.result
}

impl Renderer<'_> {
    fn stop(&mut self, why: MapperLimit) {
        self.result.limit.get_or_insert(why);
    }

    fn choice(
        &mut self,
        key: &str,
        kind: MapperControl,
        label: String,
        branches: Vec<String>,
        default: u32,
        max: u32,
    ) -> usize {
        let value = self.input.choices.get(key).copied().unwrap_or(default).min(max);
        self.result.choices.push(MapperChoice {
            key: key.into(),
            kind,
            label,
            branches,
            value,
        });
        value as usize
    }

    fn content(&mut self, page: &Page, node: &Node, key: &str, props: &Properties) -> Piece {
        let mut out = Piece::default();
        for (i, child) in node.children.iter().enumerate() {
            self.visits += 1;
            if self.visits > 4096
                || self.result.choices.len() > 128
                || key.len() > 256
                || out.text.len() > MAX_SQL
            {
                self.stop(MapperLimit::Large);
                break;
            }
            if child.sort == Sort::Element {
                let part = self.element(page, child, &format!("{key}.{i}"), props);
                out.text.push('\n');
                out.append(&part, 0..part.text.len());
                out.text.push('\n');
            } else {
                let max_value = props.values().map(String::len).max().unwrap_or_default();
                if child.inner.len() > MAX_SQL
                    || max_value > 0
                        && page.mapper.text[child.inner.clone()]
                            .matches("${")
                            .count()
                            .saturating_mul(max_value)
                            > MAX_SQL
                {
                    self.stop(MapperLimit::Large);
                    break;
                }
                // Share entity parsing, include properties and source mapping
                // with completion and navigation.
                let mut b = Builder {
                    offset: usize::MAX,
                    cursor: None,
                    takes_all: false,
                    others: self.others,
                    trail: Vec::new(),
                    piece: out,
                };
                b.text(page, child.inner.clone(), props, child.sort == Sort::Raw);
                out = b.piece;
            }
        }
        if out.text.len() > MAX_SQL {
            self.stop(MapperLimit::Large);
            return Piece::default();
        }
        out
    }

    fn element(&mut self, page: &Page, node: &Node, key: &str, props: &Properties) -> Piece {
        let mapper = page.mapper;
        let attr = |name| plain(mapper.attribute(node, name).unwrap_or(""));
        let tag = mapper.name(node);
        let mut out = Piece::default();
        match tag {
            "include" => return self.include(page, node, key, props),
            "if" => {
                let test = attr("test");
                if test.is_empty() {
                    self.stop(MapperLimit::Incomplete);
                }
                if self.choice(key, MapperControl::Condition, test, vec![], 1, 1) == 0 {
                    return out;
                }
            }
            "choose" => {
                let options: Vec<_> = node
                    .elements()
                    .filter(|n| matches!(mapper.name(n), "when" | "otherwise"))
                    .collect();
                if options.is_empty()
                    || options.len() != node.elements().count()
                    || options.iter().any(|n| {
                        mapper.name(n) == "when"
                            && mapper.attribute(n, "test").is_none_or(|v| v.trim().is_empty())
                    })
                    || options.iter().filter(|n| mapper.name(n) == "otherwise").count() > 1
                {
                    self.stop(MapperLimit::Incomplete);
                }
                let mut branches: Vec<_> = options
                    .iter()
                    .map(|n| plain(mapper.attribute(n, "test").unwrap_or("")))
                    .collect();
                if !options.iter().any(|n| mapper.name(n) == "otherwise") {
                    branches.push(String::new());
                }
                let max = branches.len() as u32 - 1;
                let picked = self.choice(key, MapperControl::Branch, String::new(), branches, 0, max);
                if let Some(branch) = options.get(picked) {
                    return self.content(page, branch, &format!("{key}.{picked}"), props);
                }
                return out;
            }
            "foreach" => {
                let collection = attr("collection");
                let item = attr("item");
                let index = attr("index");
                if collection.is_empty() || item.is_empty() {
                    self.stop(MapperLimit::Unsupported);
                }
                let count = self.choice(
                    key,
                    MapperControl::Count,
                    collection.clone(),
                    vec![],
                    1,
                    MAX_ITEMS as u32,
                );
                if count == 0 {
                    return out;
                }
                out.text.push_str(&attr("open"));
                for i in 0..count {
                    if i > 0 {
                        out.text.push_str(&attr("separator"));
                    }
                    let body = self.content(page, node, &format!("{key}.{i}"), props);
                    let mut at = 0;
                    for token in sql::tokens(&body.text, self.kind) {
                        if token.sort != sql::Sort::Parameter {
                            continue;
                        }
                        let Some(inner) = token
                            .of(&body.text)
                            .strip_prefix("#{")
                            .and_then(|v| v.strip_suffix('}'))
                        else {
                            continue;
                        };
                        let name = inner.split(',').next().unwrap_or("").trim();
                        let base = name.split(['.', '[']).next().unwrap_or("");
                        if base.is_empty() || (base != item && base != index) {
                            continue;
                        }
                        out.append(&body, at..token.at.start);
                        if base == item {
                            out.text.push_str(&format!(
                                "#{{{collection}[{i}]{}",
                                &inner.trim_start()[base.len()..]
                            ));
                            out.text.push('}');
                        } else {
                            out.text.push_str(&i.to_string());
                        }
                        at = token.at.end;
                    }
                    out.append(&body, at..body.text.len());
                    if out.text.len() > MAX_SQL {
                        self.stop(MapperLimit::Large);
                        return Piece::default();
                    }
                }
                out.text.push_str(&attr("close"));
                return out;
            }
            "where" | "set" | "trim" => {
                let (before, after, prefixes, suffixes) = match tag {
                    "where" => (
                        "WHERE".into(),
                        String::new(),
                        "AND |OR |AND\t|OR\t|AND\n|OR\n|AND\r|OR\r".into(),
                        String::new(),
                    ),
                    "set" => ("SET".into(), String::new(), ",".into(), ",".into()),
                    _ => (
                        attr("prefix"),
                        attr("suffix"),
                        attr("prefixOverrides"),
                        attr("suffixOverrides"),
                    ),
                };
                let body = self.content(page, node, key, props);
                let range = trim(&body.text, &prefixes, &suffixes);
                if !range.is_empty() {
                    out.text.push_str(&before);
                    out.text.push(' ');
                    out.append(&body, range);
                    out.text.push(' ');
                    out.text.push_str(&after);
                }
                return out;
            }
            _ => {
                self.stop(MapperLimit::Unsupported);
                return out;
            }
        }
        self.content(page, node, key, props)
    }

    fn include(&mut self, page: &Page, node: &Node, key: &str, props: &Properties) -> Piece {
        let mapper = page.mapper;
        let id = mapper.attribute(node, "refid").unwrap_or("");
        if id.len() > 4096 || id.matches("${").count() > 16 {
            self.stop(MapperLimit::Large);
            return Piece::default();
        }
        let id = with_properties(id, props);
        let (namespace, name) = id.rsplit_once('.').unwrap_or((mapper.namespace(), &id));
        let full = format!("{namespace}.{name}");
        if self.trail.contains(&full) || self.trail.len() >= 12 || id.is_empty() {
            self.stop(MapperLimit::Incomplete);
            return Piece::default();
        }
        let mut passed = props.clone();
        for prop in node.elements().filter(|p| mapper.name(p) == "property") {
            if let (Some(name), Some(value)) =
                (mapper.attribute(prop, "name"), mapper.attribute(prop, "value"))
            {
                if value.len() > 4096 || value.matches("${").count() > 16 {
                    self.stop(MapperLimit::Large);
                    return Piece::default();
                }
                let value = plain(&with_properties(value, props));
                if value.len() > 4096 || passed.len() >= 64 {
                    self.stop(MapperLimit::Large);
                    return Piece::default();
                }
                passed.insert(name.to_owned(), value);
            }
        }
        self.trail.push(full);
        let other = if namespace == mapper.namespace() {
            None
        } else {
            (self.others)(namespace)
        };
        let found = other.as_deref().and_then(Mapper::read);
        let page = if namespace == mapper.namespace() {
            Some(Page {
                mapper,
                is_here: page.is_here,
            })
        } else {
            found
                .as_ref()
                .filter(|m| m.namespace() == namespace)
                .map(|mapper| Page {
                    mapper,
                    is_here: false,
                })
        };
        let part = page.and_then(|page| {
            let mut candidates = page
                .mapper
                .named("sql")
                .filter(|node| page.mapper.attribute(node, "id") == Some(name));
            let node = candidates.next()?;
            if candidates.next().is_some() || !complete(page.mapper, node) {
                return None;
            }
            Some(self.content(&page, node, key, &passed))
        });
        self.trail.pop();
        part.unwrap_or_else(|| {
            self.stop(MapperLimit::Incomplete);
            Piece::default()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn preview(text: &str, input: &MapperInput) -> Rendered {
        let file = Mapper::read(text).unwrap();
        let node = file.root.elements().find(|n| file.name(n) != "sql").unwrap();
        render(&file, node, Kind::Sqlite, input, &|_| None)
    }

    fn flat(text: &str) -> String {
        text.split_whitespace().collect::<Vec<_>>().join(" ")
    }

    #[test]
    fn choices_control_composition_and_never_evaluate_code() {
        let xml = r#"<mapper namespace="shop.User">
            <sql id="columns">${alias}.id, name</sql>
            <select id="find">
                SELECT <include refid="columns"><property name="alias" value="u"/></include>
                FROM user u
                <where>
                  <if test="name != null"> AND name = #{name, jdbcType=VARCHAR} </if>
                  <choose>
                    <when test="id != null"> OR id = #{id} </when>
                    <otherwise> AND active = true </otherwise>
                  </choose>
                </where>
            </select>
        </mapper>"#;
        let mut input = MapperInput::default();
        let shown = preview(xml, &input);
        assert_eq!(
            flat(&shown.piece.text),
            "SELECT u.id, name FROM user u WHERE name = #{name, jdbcType=VARCHAR} OR id = #{id}"
        );
        let at = shown.piece.text.find("active");
        assert!(at.is_none());
        let column = shown.piece.text.find("name").unwrap();
        let original = shown.piece.origin(&(column..column + 4)).unwrap();
        assert_eq!(&xml[original], "name");
        let unfilled = shown.bind(&input, Kind::Sqlite);
        assert!(!unfilled.ready);
        assert_eq!(unfilled.names, ["name", "id"]);
        input.values.insert("name".into(), "O'Neil".into());
        input.values.insert("id".into(), "12".into());
        let ready = shown.bind(&input, Kind::Sqlite);
        assert!(ready.ready);
        assert!(flat(&ready.sql).ends_with("WHERE name = 'O''Neil' OR id = 12"));
        input.as_text.push("id".into());
        assert!(flat(&shown.bind(&input, Kind::Sqlite).sql).ends_with("id = '12'"));
        input.choices.insert(shown.choices[0].key.clone(), 0);
        input.choices.insert(shown.choices[1].key.clone(), 1);
        let other = preview(xml, &input);
        let ready = other.bind(&input, Kind::Sqlite);
        assert!(ready.ready && ready.names.is_empty());
        assert!(flat(&ready.sql).ends_with("WHERE active = true"));
    }

    #[test]
    fn loops_and_trailing_commas() {
        let xml = r#"<mapper><update>UPDATE t <set>name = #{name},</set> WHERE id IN <foreach item="x" collection="items" separator="," open="(" close=")">#{x.id}</foreach></update></mapper>"#;
        let mut input = MapperInput::default();
        let one = preview(xml, &input);
        input.choices.insert(one.choices[0].key.clone(), 3);
        let shown = preview(xml, &input);
        assert_eq!(
            flat(&shown.piece.text),
            "UPDATE t SET name = #{name} WHERE id IN (#{items[0].id},#{items[1].id},#{items[2].id})"
        );
        for (key, value) in [
            ("name", "A"),
            ("items[0].id", "1"),
            ("items[1].id", "2"),
            ("items[2].id", "3"),
        ] {
            input.values.insert(key.to_owned(), value.to_owned());
        }
        let ready = shown.bind(&input, Kind::Sqlite);
        assert!(ready.ready);
        assert_eq!(flat(&ready.sql), "UPDATE t SET name = 'A' WHERE id IN (1, 2, 3)");
    }

    #[test]
    fn placeholders_cannot_inject_and_unresolved_templates_do_not_run() {
        let mut input = MapperInput::default();
        input
            .values
            .insert("column".into(), "'; delete from t; --'".into());
        let safe = preview(
            "<mapper><select>SELECT #{column} FROM t</select></mapper>",
            &input,
        )
        .bind(&input, Kind::Sqlite);
        assert!(safe.ready);
        assert_eq!(flat(&safe.sql), "SELECT '''; delete from t; --''' FROM t");
        for (body, why) in [
            ("SELECT ${column} FROM t", MapperLimit::Raw),
            ("SELECT '${column}'", MapperLimit::Raw),
            ("SELECT 1; DELETE FROM x", MapperLimit::Multiple),
            ("SELECT ? FROM t", MapperLimit::Unsupported),
            ("SELECT '<bad>' FROM t", MapperLimit::Incomplete),
            (
                "SELECT '&lt;bad&gt;' FROM t WHERE x='#{name}'",
                MapperLimit::Unsupported,
            ),
            (
                "SELECT <include refid=\"nope\" /> FROM t",
                MapperLimit::Incomplete,
            ),
            (
                "SELECT <bind name=\"value\" value=\"x + 1\"/> x",
                MapperLimit::Unsupported,
            ),
            ("SELECT 'abc", MapperLimit::Incomplete),
            (
                "SELECT 1 <where><if test=\"active\"> AND active = 1</where>",
                MapperLimit::Incomplete,
            ),
            ("SELECT 1 <![CDATA[AND x = 1", MapperLimit::Incomplete),
            (
                "SELECT 1 <choose><when>AND x = 2</when></choose>",
                MapperLimit::Incomplete,
            ),
        ] {
            let xml = format!("<mapper><select>{body}</select></mapper>");
            let shown = preview(&xml, &input).bind(&input, Kind::Sqlite);
            assert!(!shown.ready);
            assert_eq!(shown.limit, Some(why), "{body}");
        }
    }
}
