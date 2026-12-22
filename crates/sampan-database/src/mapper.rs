//! The SQL in the mapper files of MyBatis. It is written in pieces between the
//! tags of an XML file, and MyBatis puts them together when the program runs.
//! Here they are put together as well, as far as that is possible without
//! running anything, so that somebody who is in one of the pieces is in a whole
//! statement.
//!
//! Such a file is in the middle of being written. Nothing here fails because a
//! tag is not closed yet, or because of a `<` that should have been a `&lt;`.

pub mod inspect;
pub mod preview;

use std::collections::HashMap;
use std::ops::Range;

/// The elements with a statement in them, or with a part of one.
const STATEMENTS: [&str; 5] = ["select", "insert", "update", "delete", "sql"];

/// All that MyBatis knows.
const KNOWN: [&str; 33] = [
    "mapper",
    "cache",
    "cache-ref",
    "resultMap",
    "parameterMap",
    "parameter",
    "sql",
    "select",
    "insert",
    "update",
    "delete",
    "selectKey",
    "constructor",
    "idArg",
    "arg",
    "id",
    "result",
    "association",
    "collection",
    "discriminator",
    "case",
    "property",
    "include",
    "trim",
    "where",
    "set",
    "foreach",
    "choose",
    "when",
    "otherwise",
    "if",
    "bind",
    "script",
];

/// Nobody writes tags that are so deep in others.
const DEEPEST: usize = 100;

/// The text of another mapper, by its namespace.
pub type Others<'o> = &'o dyn Fn(&str) -> Option<String>;

// ---- the file --------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Sort {
    Text,
    /// In `<![CDATA[ … ]]>`, where `&lt;` is just that.
    Raw,
    Element,
}

#[derive(Debug, Clone)]
pub struct Attribute {
    pub name: Range<usize>,
    /// Without its quotes. Nothing as long as there is only a name.
    pub value: Option<Range<usize>>,
}

#[derive(Debug, Clone)]
pub struct Node {
    sort: Sort,
    /// With its tags.
    pub at: Range<usize>,
    /// What is between its tags. At the end of it if there is only one tag.
    pub inner: Range<usize>,
    pub name: Range<usize>,
    pub attributes: Vec<Attribute>,
    pub children: Vec<Node>,
    /// The `>` of its first tag is missing.
    is_open: bool,
}

impl Node {
    fn piece(sort: Sort, at: Range<usize>) -> Self {
        Node {
            sort,
            inner: at.clone(),
            name: at.start..at.start,
            at,
            attributes: Vec::new(),
            children: Vec::new(),
            is_open: false,
        }
    }

    /// The elements in it.
    pub fn elements(&self) -> impl Iterator<Item = &Node> {
        self.children.iter().filter(|c| c.sort == Sort::Element)
    }

    /// Whether a cursor there is in it. At its edges it is in it as well.
    fn holds(&self, offset: usize) -> bool {
        self.inner.start <= offset && offset <= self.inner.end
    }
}

/// The value of an attribute that somebody is in.
#[derive(Debug)]
pub struct Inside<'m, 't> {
    /// The element with the attribute.
    pub node: &'m Node,
    /// The ones around it, from the outside to the inside.
    pub around: Vec<&'m Node>,
    pub name: &'t str,
    /// Where the value is, without its quotes.
    pub value: Range<usize>,
}

/// What begins with a `<`.
enum Markup {
    /// A comment and the like.
    Nothing,
    Raw(Range<usize>),
    Open {
        node: Node,
        is_closed: bool,
    },
    Close(Range<usize>),
}

struct Scanner<'t> {
    text: &'t str,
    bytes: &'t [u8],
}

fn is_name(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b'.' | b':') || byte >= 0x80
}

impl Scanner<'_> {
    fn byte(&self, at: usize) -> u8 {
        self.bytes.get(at).copied().unwrap_or(0)
    }

    fn starts(&self, at: usize, what: &str) -> bool {
        self.bytes[at..].starts_with(what.as_bytes())
    }

    fn line_end(&self, from: usize) -> usize {
        self.text[from..]
            .find(['\n', '\r'])
            .map_or(self.text.len(), |i| from + i)
    }

    /// Where `what` begins. Without it, the rest of the line is all there is.
    fn find(&self, from: usize, what: &str) -> Option<usize> {
        self.text[from..].find(what).map(|i| from + i)
    }

    fn name(&self, from: usize) -> Range<usize> {
        let length = self.bytes[from..].iter().take_while(|b| is_name(**b)).count();
        from..from + length
    }

    fn blank(&self, mut at: usize) -> usize {
        while self.byte(at).is_ascii_whitespace() {
            at += 1;
        }
        at
    }

    /// What begins here, and where it ends. A `<` that is only a sign is none.
    fn markup(&self, at: usize) -> Option<(Markup, usize)> {
        let nothing = |end| Some((Markup::Nothing, end));
        let up_to = |from: usize, what: &str| {
            self.find(from, what)
                .map_or(self.line_end(at), |i| i + what.len())
        };
        if self.starts(at, "<!--") {
            return nothing(up_to(at + 4, "-->"));
        }
        if self.starts(at, "<![CDATA[") {
            let start = at + 9;
            let Some(end) = self.find(start, "]]>") else {
                let end = self.find(start, "</").unwrap_or(self.text.len());
                return Some((Markup::Raw(start..end), end));
            };
            return Some((Markup::Raw(start..end), end + 3));
        }
        if self.starts(at, "<?") {
            return nothing(up_to(at + 2, "?>"));
        }
        if self.starts(at, "<!") && self.byte(at + 2).is_ascii_alphabetic() {
            return nothing(up_to(at + 2, ">"));
        }
        if self.starts(at, "</") {
            let name = self.name(at + 2);
            let end = self.blank(name.end);
            let end = if self.byte(end) == b'>' { end + 1 } else { name.end };
            return Some((Markup::Close(name), end));
        }
        self.tag(at)
    }

    fn tag(&self, at: usize) -> Option<(Markup, usize)> {
        let name = self.name(at + 1);
        if name.is_empty() || self.byte(at + 1).is_ascii_digit() {
            return None;
        }
        let is_known = KNOWN.contains(&&self.text[name.clone()]);
        let mut node = Node {
            sort: Sort::Element,
            at: at..name.end,
            inner: name.end..name.end,
            name: name.clone(),
            attributes: Vec::new(),
            children: Vec::new(),
            is_open: false,
        };
        let mut i = name.end;
        let (end, is_closed) = loop {
            i = self.blank(i);
            match self.byte(i) {
                b'>' => break (i + 1, false),
                b'/' if self.byte(i + 1) == b'>' => break (i + 2, true),
                // It is being written.
                0 | b'<' if is_known => {
                    node.is_open = true;
                    break (self.line_end(at).min(i), false);
                }
                0 | b'<' => return None,
                b if is_name(b) => {
                    let name = self.name(i);
                    i = self.blank(name.end);
                    let mut value = None;
                    if self.byte(i) == b'=' {
                        i = self.blank(i + 1);
                        let quote = self.byte(i);
                        if matches!(quote, b'"' | b'\'') {
                            let start = i + 1;
                            let end = self.text[start..].find([quote as char, '<']);
                            let end = end.map_or(self.text.len(), |e| start + e);
                            if self.byte(end) != quote {
                                // The quote is still missing.
                                let end = self.line_end(start);
                                node.attributes.push(Attribute {
                                    name,
                                    value: Some(start..end),
                                });
                                if is_known {
                                    node.is_open = true;
                                    break (end, false);
                                }
                                return None;
                            }
                            value = Some(start..end);
                            i = end + 1;
                        }
                    } else if !is_known {
                        // `a <b and c> d`
                        return None;
                    } else {
                        i = name.end;
                    }
                    node.attributes.push(Attribute { name, value });
                }
                _ => i += 1,
            }
        };
        node.at.end = end;
        node.inner = end..end;
        Some((Markup::Open { node, is_closed }, end))
    }
}

/// A mapper file, taken apart.
#[derive(Debug, Clone)]
pub struct Mapper<'t> {
    pub text: &'t str,
    /// `<mapper>`, or all there is.
    pub root: Node,
}

impl<'t> Mapper<'t> {
    /// Nothing if the text is no mapper.
    pub fn read(text: &'t str) -> Option<Self> {
        if !text.contains("<mapper") {
            return None;
        }
        let all = Mapper::parts(text);
        let root = all
            .elements()
            .find(|n| &text[n.name.clone()] == "mapper")?
            .clone();
        Some(Mapper { text, root })
    }

    /// What somebody has written into `@Select("<script>…</script>")`.
    pub fn script(text: &'t str) -> Self {
        Mapper {
            text,
            root: Mapper::parts(text),
        }
    }

    fn parts(text: &str) -> Node {
        let scanner = Scanner {
            text,
            bytes: text.as_bytes(),
        };
        let mut open = vec![Node::piece(Sort::Element, 0..text.len())];
        let (mut at, mut done) = (0, 0);
        let add = |open: &mut Vec<Node>, node: Node| {
            if let Some(parent) = open.last_mut() {
                parent.children.push(node);
            }
        };
        // Closes everything that is in the element with this number, and itself.
        let close = |open: &mut Vec<Node>, number: usize, at: usize, end: usize| {
            while open.len() > number {
                let is_meant = open.len() == number + 1;
                let Some(mut node) = open.pop() else { return };
                node.inner.end = at;
                node.at.end = if is_meant { end } else { at };
                add(open, node);
            }
        };
        while let Some(found) = text[at..].find('<') {
            at += found;
            let Some((markup, end)) = scanner.markup(at) else {
                at += 1;
                continue;
            };
            if done < at {
                add(&mut open, Node::piece(Sort::Text, done..at));
            }
            match markup {
                Markup::Nothing => {}
                Markup::Raw(inner) => {
                    let node = Node {
                        at: at..end,
                        ..Node::piece(Sort::Raw, inner)
                    };
                    add(&mut open, node);
                }
                Markup::Open { node, is_closed } => {
                    let is_border = |n: &Node| {
                        let name = &text[n.name.clone()];
                        STATEMENTS.contains(&name) || name == "resultMap"
                    };
                    // One statement is never in another, so its end tag is missing.
                    if is_border(&node)
                        && let Some(number) = open.iter().position(is_border)
                    {
                        close(&mut open, number, at, at);
                    }
                    if is_closed || open.len() >= DEEPEST {
                        add(&mut open, node);
                    } else {
                        open.push(node);
                    }
                }
                Markup::Close(name) => {
                    let is_it = |n: &Node| text[n.name.clone()] == text[name.clone()];
                    if let Some(number) = open.iter().rposition(is_it).filter(|n| *n > 0) {
                        close(&mut open, number, at, end);
                    }
                }
            }
            (at, done) = (end, end);
        }
        if done < text.len() {
            add(&mut open, Node::piece(Sort::Text, done..text.len()));
        }
        close(&mut open, 1, text.len(), text.len());
        open.swap_remove(0)
    }

    pub fn name(&self, node: &Node) -> &'t str {
        &self.text[node.name.clone()]
    }

    /// What an attribute says, as it is written.
    pub fn attribute(&self, node: &Node, name: &str) -> Option<&'t str> {
        let found = node
            .attributes
            .iter()
            .find(|a| &self.text[a.name.clone()] == name);
        found.and_then(|a| self.text.get(a.value.clone()?))
    }

    /// The same, with the place where it is written.
    pub fn value(&self, node: &Node, name: &str) -> Option<(&'t str, Range<usize>)> {
        let named = |a: &&Attribute| self.text.get(a.name.clone()) == Some(name);
        let at = node.attributes.iter().find(named)?.value.clone()?;
        Some((self.text.get(at.clone())?, at))
    }

    pub fn namespace(&self) -> &'t str {
        self.attribute(&self.root, "namespace").unwrap_or("")
    }

    /// The elements of the mapper with this name.
    pub fn named(&self, name: &str) -> impl Iterator<Item = &Node> {
        self.root.elements().filter(move |n| self.name(n) == name)
    }

    /// A `<sql>`, by its id.
    pub fn fragment(&self, id: &str) -> Option<&Node> {
        self.named("sql").find(|n| self.attribute(n, "id") == Some(id))
    }

    /// The elements around a place, from the outside to the inside.
    pub fn around(&self, offset: usize) -> Vec<&Node> {
        let mut found = vec![&self.root];
        while let Some(node) = found.last().and_then(|n| n.elements().find(|c| c.holds(offset))) {
            found.push(node);
        }
        found
    }

    /// The attribute whose value somebody is in.
    pub fn attribute_at(&self, offset: usize) -> Option<Inside<'_, 't>> {
        let mut around = self.around(offset);
        let last = *around.last()?;
        // A tag that is not finished is an element that one is in already.
        let mut near = std::iter::once(last).chain(last.elements());
        let value_of = |n: &Node| {
            let holds = |v: &Range<usize>| v.start <= offset && offset <= v.end;
            let attribute = n
                .attributes
                .iter()
                .find(|a| a.value.as_ref().is_some_and(holds))?;
            Some((self.text.get(attribute.name.clone())?, attribute.value.clone()?))
        };
        let (node, (name, value)) = near.find_map(|n| Some((n, value_of(n)?)))?;
        if std::ptr::eq(node, last) {
            around.pop();
        }
        Some(Inside {
            node,
            around,
            name,
            value,
        })
    }

    /// The element that begins and ends there.
    pub fn element(&self, at: &Range<usize>) -> Option<&Node> {
        let mut node = &self.root;
        while node.at != *at {
            let holds = |n: &&Node| n.at.start <= at.start && at.end <= n.at.end;
            node = node.elements().find(holds)?;
        }
        Some(node)
    }

    /// All elements below this one, in their order.
    pub fn below<'m>(&self, node: &'m Node) -> Vec<&'m Node> {
        let mut found = Vec::new();
        let mut open: Vec<&Node> = node.elements().collect();
        open.reverse();
        while let Some(node) = open.pop() {
            found.push(node);
            let children = open.len();
            open.extend(node.elements());
            open[children..].reverse();
        }
        found
    }

    /// The statement somebody is in the middle of, put together. Nothing in
    /// tags, in comments, and wherever there is no SQL.
    pub fn statement_at(&self, offset: usize, others: Others) -> Option<Piece> {
        let is_statement = |n: &&Node| STATEMENTS.contains(&self.name(n));
        let around = self.around(offset);
        let node = around.iter().find(|n| is_statement(n))?;
        // The key is read before or after the row is written, with a statement of its own.
        if let Some(key) = around.iter().find(|n| self.name(n) == "selectKey") {
            let piece = self.put_together(key, offset, others)?;
            return Some(Piece {
                statement: node.at.clone(),
                ..piece
            });
        }
        if self.name(node) == "sql" {
            // A fragment alone does not say much. Where it is included, one
            // knows which tables there are.
            let users = self.root.elements().filter(is_statement);
            let users =
                users.filter(|n| self.name(n) != "sql" && self.text[n.inner.clone()].contains("<include"));
            for user in users {
                let piece = self.put_together(user, offset, others);
                if piece.is_some() {
                    return piece;
                }
            }
        }
        self.put_together(node, offset, others)
    }

    /// The same for what is all SQL, as in an annotation.
    pub fn script_at(&self, offset: usize, others: Others) -> Option<Piece> {
        self.put_together(&self.root, offset, others)
    }

    fn put_together(&self, node: &Node, offset: usize, others: Others) -> Option<Piece> {
        let page = Page {
            mapper: self,
            is_here: true,
        };
        // Only one of the choices is ever taken. Somebody can be in a fragment
        // that another one includes, though.
        [false, true].into_iter().find_map(|takes_all| {
            let mut builder = Builder {
                offset,
                cursor: None,
                takes_all,
                others,
                trail: Vec::new(),
                piece: Piece::default(),
            };
            builder.content(&page, node, &HashMap::new());
            let cursor = builder.cursor?;
            let piece = Piece {
                cursor,
                statement: node.at.clone(),
                ..builder.piece
            };
            (piece.is_raw() || !self.is_in_tag(offset)).then_some(piece)
        })
    }

    /// Whether somebody is writing a tag or a comment there.
    fn is_in_tag(&self, offset: usize) -> bool {
        let is_here = |n: &&Node| n.is_open && n.at.start < offset && offset <= n.inner.start;
        if self.below(&self.root).iter().any(is_here) {
            return true;
        }
        // The first letters of a name are not known to be one.
        let before = self.text.as_bytes().get(..offset).unwrap_or_default();
        let length = before.iter().rev().take_while(|b| is_name(**b)).count();
        let before = &before[..offset - length];
        if before.ends_with(b"<") || before.ends_with(b"</") {
            return true;
        }
        let line = self.text.get(..offset).and_then(|t| t.lines().next_back());
        let comment = line.and_then(|l| Some(&l[l.rfind("<!--")?..]));
        comment.is_some_and(|c| !c.contains("-->"))
    }
}

// ---- putting it together ---------------------------------------------------

/// A statement as it would be sent, and where its parts are in the file.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Piece {
    pub text: String,
    /// The place that was asked for.
    pub cursor: usize,
    /// The element whose statement it is. A fragment is in the one that includes
    /// it, and is there on its own if there is none.
    pub statement: Range<usize>,
    parts: Vec<Part>,
}

/// A part of a text that is put together somewhere else.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Bit {
    /// It is in the file like this.
    Here(Range<usize>),
    /// There, it is written in another way.
    Other(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Part {
    at: usize,
    from: usize,
    length: usize,
    /// `&lt;` is just that in it.
    is_raw: bool,
}

impl Piece {
    /// Puts bits of a file together. Nothing if the cursor is in none of them.
    pub fn of_bits(file: &str, bits: &[Bit], offset: usize) -> Option<Self> {
        let mut piece = Piece::default();
        let mut cursor = None;
        for bit in bits {
            let at = piece.text.len();
            match bit {
                Bit::Other(text) => piece.text.push_str(text),
                Bit::Here(range) => {
                    piece.text.push_str(&file[range.clone()]);
                    if cursor.is_none() && range.start <= offset && offset <= range.end {
                        cursor = Some(at + offset - range.start);
                    }
                    piece.parts.push(Part {
                        at,
                        from: range.start,
                        length: range.len(),
                        is_raw: true,
                    });
                }
            }
        }
        piece.cursor = cursor?;
        Some(piece)
    }

    fn part(&self, range: &Range<usize>) -> Option<&Part> {
        let holds = |p: &&Part| p.at <= range.start && range.end <= p.at + p.length;
        let is_under = |p: &&Part| p.at <= self.cursor && self.cursor <= p.at + p.length;
        let mut fitting = self.parts.iter().filter(holds);
        // At a border there are two. The one somebody types in is the one that is meant.
        fitting
            .clone()
            .find(|p| range.start <= self.cursor && self.cursor <= range.end && is_under(p))
            .or_else(|| fitting.next())
    }

    /// Where a part of the statement is in the file. Nothing if it is not
    /// written there as it is.
    pub fn origin(&self, range: &Range<usize>) -> Option<Range<usize>> {
        let part = self.part(range)?;
        let start = part.from + (range.start - part.at);
        Some(start..start + range.len())
    }

    /// Whether a `<` at the cursor can be written as it is.
    pub fn is_raw(&self) -> bool {
        self.part(&(self.cursor..self.cursor)).is_some_and(|p| p.is_raw)
    }
}

struct Page<'a, 't> {
    mapper: &'a Mapper<'t>,
    /// It is the file somebody is in.
    is_here: bool,
}

struct Builder<'o> {
    offset: usize,
    cursor: Option<usize>,
    /// Takes all the branches of a `<choose>`.
    takes_all: bool,
    others: Others<'o>,
    /// The fragments that one is in. Some include themselves by mistake.
    trail: Vec<String>,
    piece: Piece,
}

type Properties = HashMap<String, String>;

impl Builder<'_> {
    /// Adds what is not in the file like this.
    fn add(&mut self, text: &str) {
        self.piece.text.push_str(text);
    }

    /// Between two tags, words end.
    fn separate(&mut self) {
        self.add("\n");
    }

    /// Adds a part of the file just as it is.
    fn copy(&mut self, page: &Page, range: Range<usize>, is_raw: bool) {
        let at = self.piece.text.len();
        self.piece.text.push_str(&page.mapper.text[range.clone()]);
        if !page.is_here {
            return;
        }
        if self.cursor.is_none() && range.start <= self.offset && self.offset <= range.end {
            self.cursor = Some(at + self.offset - range.start);
        }
        self.piece.parts.push(Part {
            at,
            from: range.start,
            length: range.len(),
            is_raw,
        });
    }

    fn text(&mut self, page: &Page, range: Range<usize>, properties: &Properties, is_raw: bool) {
        let text = page.mapper.text;
        let (mut done, mut at) = (range.start, range.start);
        while let Some(found) = text[at..range.end].find(['&', '$']) {
            at += found;
            let replaced = if text[at..].starts_with('&') {
                if is_raw {
                    None
                } else {
                    entity(&text[at..range.end])
                }
            } else {
                property(&text[at..range.end], properties)
            };
            let Some((value, length)) = replaced else {
                at += 1;
                continue;
            };
            self.copy(page, done..at, is_raw);
            self.add(&value);
            at += length;
            done = at;
        }
        self.copy(page, done..range.end, is_raw);
    }

    /// Adds what is between the tags of an element.
    fn content(&mut self, page: &Page, node: &Node, properties: &Properties) {
        // Somebody can be there before there is anything.
        self.copy(page, node.inner.start..node.inner.start, false);
        for child in &node.children {
            match child.sort {
                Sort::Text => self.text(page, child.inner.clone(), properties, false),
                Sort::Raw => self.text(page, child.inner.clone(), properties, true),
                Sort::Element => {
                    self.separate();
                    self.element(page, child, properties);
                    self.separate();
                }
            }
            self.copy(page, child.at.end..child.at.end, false);
        }
    }

    fn element(&mut self, page: &Page, node: &Node, properties: &Properties) {
        let mapper = page.mapper;
        let wrapped = |name: &str| {
            let value = mapper.attribute(node, name).unwrap_or("");
            plain(value)
        };
        let (before, after) = match mapper.name(node) {
            // They are no part of the statement.
            "selectKey" | "bind" | "property" => return,
            "include" => return self.include(page, node, properties),
            "choose" => return self.choose(page, node, properties),
            "where" => ("WHERE".to_owned(), String::new()),
            "set" => ("SET".to_owned(), String::new()),
            "trim" => (wrapped("prefix"), wrapped("suffix")),
            "foreach" => (wrapped("open"), wrapped("close")),
            _ => (String::new(), String::new()),
        };
        self.add(&before);
        self.separate();
        self.content(page, node, properties);
        self.separate();
        self.add(&after);
    }

    fn choose(&mut self, page: &Page, node: &Node, properties: &Properties) {
        let is_under = |n: &&Node| page.is_here && n.holds(self.offset);
        let chosen = node.elements().find(is_under).or_else(|| node.elements().next());
        if self.takes_all {
            return self.content(page, node, properties);
        }
        // One can be between the branches, where nothing is offered.
        if let Some(branch) = chosen {
            self.element(page, branch, properties);
        }
    }

    fn include(&mut self, page: &Page, node: &Node, properties: &Properties) {
        let mapper = page.mapper;
        let Some(id) = mapper.attribute(node, "refid") else {
            return;
        };
        let id = with_properties(id, properties);
        let namespace = mapper.namespace();
        let full = if id.contains('.') {
            id.clone()
        } else {
            format!("{namespace}.{id}")
        };
        if self.trail.contains(&full) {
            return;
        }
        let mut given = properties.clone();
        for property in node.elements().filter(|n| mapper.name(n) == "property") {
            if let (Some(name), Some(value)) = (
                mapper.attribute(property, "name"),
                mapper.attribute(property, "value"),
            ) {
                given.insert(name.to_owned(), plain(&with_properties(value, properties)));
            }
        }
        self.trail.push(full.clone());
        let (other, name) = full.rsplit_once('.').unwrap_or(("", &full));
        if other == namespace {
            if let Some(fragment) = mapper.fragment(name) {
                self.content(page, fragment, &given);
            }
        } else if let Some(text) = (self.others)(other)
            && let Some(mapper) = Mapper::read(&text)
            && let Some(fragment) = mapper.fragment(name)
        {
            let page = Page {
                mapper: &mapper,
                is_here: false,
            };
            self.content(&page, fragment, &given);
        }
        self.trail.pop();
    }
}

/// The character that `&lt;` and the like stand for, and how long that is.
fn entity(text: &str) -> Option<(String, usize)> {
    let end = text.bytes().take(10).position(|b| b == b';')?;
    let name = &text[1..end];
    let found = match name {
        "lt" => '<',
        "gt" => '>',
        "amp" => '&',
        "quot" => '"',
        "apos" => '\'',
        _ => {
            let number = name.strip_prefix('#')?;
            let code = match number.strip_prefix(['x', 'X']) {
                Some(hex) => u32::from_str_radix(hex, 16).ok()?,
                None => number.parse().ok()?,
            };
            char::from_u32(code)?
        }
    };
    Some((found.to_string(), end + 1))
}

/// What an `<include>` has given for a `${name}`.
fn property(text: &str, properties: &Properties) -> Option<(String, usize)> {
    let inner = text.strip_prefix("${")?;
    let end = inner.find('}')?;
    let value = properties.get(inner[..end].trim())?;
    Some((value.clone(), end + 3))
}

fn with_properties(text: &str, properties: &Properties) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find("${") {
        out.push_str(&rest[..at]);
        let (value, length) = property(&rest[at..], properties).unwrap_or_else(|| ("${".to_owned(), 2));
        out.push_str(&value);
        rest = &rest[at + length..];
    }
    out + rest
}

/// How a text is written between the tags of an XML file.
pub fn escaped(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;")
}

/// What the value of an attribute says without `&lt;` and the like.
pub fn plain(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        let (value, length) = entity(&rest[at..]).unwrap_or_else(|| ("&".to_owned(), 1));
        out.push_str(&value);
        rest = &rest[at + length..];
    }
    out + rest
}

#[cfg(test)]
mod tests {
    use super::*;

    fn nobody(_: &str) -> Option<String> {
        None
    }

    /// The statement at the bar, in one line, with the bar where it is in it.
    fn put(text: &str) -> String {
        let text = format!("<mapper namespace=\"shop.Orders\">{text}</mapper>");
        let offset = text.find('|').unwrap();
        let text = text.replacen('|', "", 1);
        let mapper = Mapper::read(&text).unwrap();
        let Some(piece) = mapper.statement_at(offset, &nobody) else {
            return "nothing".to_owned();
        };
        let (before, after) = piece.text.split_at(piece.cursor);
        let spaces = format!("{before}|{after}");
        spaces.split_whitespace().collect::<Vec<_>>().join(" ")
    }

    #[test]
    fn tags_are_no_part_of_the_statement() {
        assert_eq!(
            put(
                "<select id=\"a\">SELECT * FROM t_order <where><if test=\"id != null\">AND id = #{id} |</if></where> LIMIT 1</select>"
            ),
            "SELECT * FROM t_order WHERE AND id = #{id} | LIMIT 1"
        );
        assert_eq!(
            put("<update id=\"a\">UPDATE t <set><if test=\"a\">a = 1,</if> |</set> WHERE id = 1</update>"),
            "UPDATE t SET a = 1, | WHERE id = 1"
        );
        // There is nothing between the tags yet.
        assert_eq!(
            put("<select id=\"a\">SELECT 1 FROM t <where>|</where></select>"),
            "SELECT 1 FROM t WHERE |"
        );
        assert_eq!(put("<select id=\"a\">|</select>"), "|");
        assert_eq!(
            put("<select id=\"a\">SELECT a<!-- b -->|, c</select>"),
            "SELECT a|, c"
        );
    }

    #[test]
    fn some_tags_write_something() {
        assert_eq!(
            put(
                "<insert id=\"a\">INSERT INTO t <trim prefix=\"(\" suffix=\")\" suffixOverrides=\",\"><if test=\"a\">a, |</if></trim>
                 VALUES <foreach collection=\"list\" item=\"i\" open=\"(\" close=\")\" separator=\",\">#{i}</foreach></insert>"
            ),
            "INSERT INTO t ( a, | ) VALUES ( #{i} )"
        );
    }

    #[test]
    fn only_one_branch_is_taken() {
        let choose = |at: &str| {
            let branches = "<choose><when test=\"a\">ORDER BY a[1]</when><when test=\"b\">ORDER BY b[2]</when><otherwise>ORDER BY c[3]</otherwise></choose>";
            let branches = branches.replace(at, "|");
            let branches = ["[1]", "[2]", "[3]"]
                .iter()
                .fold(branches, |b, m| b.replace(m, ""));
            put(&format!(
                "<select id=\"a\">SELECT * FROM t {branches} LIMIT 1</select>"
            ))
        };
        assert_eq!(choose("[1]"), "SELECT * FROM t ORDER BY a| LIMIT 1");
        assert_eq!(choose("[2]"), "SELECT * FROM t ORDER BY b| LIMIT 1");
        assert_eq!(choose("[3]"), "SELECT * FROM t ORDER BY c| LIMIT 1");
        assert_eq!(
            put(
                "<select id=\"a\">SELECT | FROM <choose><when test=\"a\">t_a</when><otherwise>t_b</otherwise></choose> t</select>"
            ),
            "SELECT | FROM t_a t"
        );
    }

    #[test]
    fn signs_are_what_they_stand_for() {
        assert_eq!(
            put("<select id=\"a\">SELECT 1 FROM t WHERE a &lt; 3 AND b &gt;= 2 AND |</select>"),
            "SELECT 1 FROM t WHERE a < 3 AND b >= 2 AND |"
        );
        assert_eq!(
            put("<select id=\"a\">SELECT 1 FROM t WHERE <![CDATA[ a < 3 AND b <> '&lt;' AND | ]]></select>"),
            "SELECT 1 FROM t WHERE a < 3 AND b <> '&lt;' AND |"
        );
        // It should have been written differently, and that happens all the time.
        assert_eq!(
            put("<select id=\"a\">SELECT 1 FROM t WHERE a < 3 AND b <> 2 AND c <d AND |</select>"),
            "SELECT 1 FROM t WHERE a < 3 AND b <> 2 AND c <d AND |"
        );
    }

    #[test]
    fn fragments_are_put_in() {
        let columns = "<sql id=\"Columns\">${alias}.id, ${alias}.amount</sql>";
        assert_eq!(
            put(&format!(
                "{columns}<select id=\"a\">SELECT <include refid=\"Columns\"><property name=\"alias\" value=\"o\"/></include> FROM t_order o WHERE |</select>"
            )),
            "SELECT o.id, o.amount FROM t_order o WHERE |"
        );
        // Somebody who writes one is in the statement that has it.
        assert_eq!(
            put("<sql id=\"Columns\">id, |</sql><sql id=\"Other\">x</sql>
                 <select id=\"a\">SELECT 1</select>
                 <select id=\"b\">SELECT <include refid=\"shop.Orders.Columns\"/> FROM t_order</select>"),
            "SELECT id, | FROM t_order"
        );
        assert_eq!(
            put(
                "<sql id=\"Where\">${a}.|</sql>
                 <select id=\"a\">SELECT 1 FROM t_order o <choose><when test=\"x\">x</when><otherwise>WHERE <include refid=\"Where\"><property name=\"a\" value=\"o\"/></include></otherwise></choose></select>"
            ),
            "SELECT 1 FROM t_order o x WHERE o.|"
        );
        assert_eq!(put("<sql id=\"Alone\">id, |</sql>"), "id, |");
        assert_eq!(
            put(
                "<sql id=\"A\">a <include refid=\"B\"/></sql><sql id=\"B\">b <include refid=\"A\"/></sql><select id=\"s\">SELECT <include refid=\"A\"/> |</select>"
            ),
            "SELECT a b |"
        );
    }

    #[test]
    fn fragments_of_other_files_are_put_in_too() {
        let base = "<mapper namespace=\"shop.Base\"><sql id=\"From\">FROM t_order o</sql></mapper>";
        let others = |name: &str| (name == "shop.Base").then(|| base.to_owned());
        let text = "<mapper namespace=\"shop.Orders\"><select id=\"a\">SELECT  <include refid=\"shop.Base.From\"/></select></mapper>";
        let mapper = Mapper::read(text).unwrap();
        let offset = text.find("SELECT ").unwrap() + 7;
        let piece = mapper.statement_at(offset, &others).unwrap();
        assert_eq!(
            piece.text.split_whitespace().collect::<Vec<_>>(),
            ["SELECT", "FROM", "t_order", "o"]
        );
        assert_eq!(piece.cursor, 7);
        let from = piece.text.find("FROM").unwrap();
        assert_eq!(piece.origin(&(from..from + 4)), None);
    }

    #[test]
    fn keys_have_a_statement_of_their_own() {
        let insert = "<insert id=\"a\"><selectKey keyProperty=\"id\">SELECT MAX(id)[1] FROM t_key</selectKey>INSERT INTO t_order (id[2])</insert>";
        let at = |mark: &str| put(&insert.replace(mark, "|").replace("[1]", "").replace("[2]", ""));
        assert_eq!(at("[1]"), "SELECT MAX(id)| FROM t_key");
        assert_eq!(at("[2]"), "INSERT INTO t_order (id|)");
    }

    #[test]
    fn outside_of_the_sql_there_is_nothing() {
        assert_eq!(put("<select id=\"a|\">SELECT 1</select>"), "nothing");
        assert_eq!(put("<select id=\"a\">SELECT 1 <!-- | --></select>"), "nothing");
        assert_eq!(
            put("<select id=\"a\">SELECT 1 <if test=\"|\">a</if></select>"),
            "nothing"
        );
        assert_eq!(put("<resultMap id=\"a\">|</resultMap>"), "nothing");
        assert_eq!(put(" | "), "nothing");
        assert_eq!(put("<select id=\"a\">a &l|t; b</select>"), "nothing");
        assert!(Mapper::read("<project><select>a</select></project>").is_none());
    }

    #[test]
    fn attributes_are_found_by_their_values() {
        let find = |text: &str| {
            let text = format!("<mapper namespace=\"shop.Orders\">{text}</mapper>");
            let offset = text.find('|').unwrap();
            let text = text.replacen('|', "", 1);
            let mapper = Mapper::read(&text).unwrap();
            mapper.attribute_at(offset).map(|found| {
                let names: Vec<&str> = found.around.iter().map(|n| mapper.name(n)).collect();
                let path = format!("{}/{}", names.join("/"), mapper.name(found.node));
                format!("{path} {}={}", found.name, &text[found.value])
            })
        };
        let is = |text: &str, expected: &str| assert_eq!(find(text).as_deref(), Some(expected), "{text}");
        is(
            "<select id=\"a\"><where><if test=\"a != |null\">b</if></where></select>",
            "mapper/select/where/if test=a != null",
        );
        is("<include refid=\"|\"/>", "mapper/include refid=");
        is("<select id=\"a|\" resultType=\"b\"/>", "mapper/select id=a");
        // The quote is still missing.
        is(
            "<select id=\"a\">x <if test=\"id|\n AND b</select>",
            "mapper/select/if test=id",
        );
        assert_eq!(find("<select id=\"a\" |resultType=\"b\"/>"), None);
        assert_eq!(find("<select id=\"a\">|</select>"), None);
        let text = "<mapper namespace=\"shop\">";
        let mapper = Mapper::read(text).unwrap();
        let found = mapper.attribute_at(text.len() - 2).unwrap();
        assert_eq!((found.name, found.around.len()), ("namespace", 0));
    }

    #[test]
    fn a_fragment_belongs_to_the_statement_that_includes_it() {
        let statement = |text: &str| {
            let text = format!("<mapper namespace=\"shop.Orders\">{text}</mapper>");
            let offset = text.find('|').unwrap();
            let text = text.replacen('|', "", 1);
            let mapper = Mapper::read(&text).unwrap();
            let piece = mapper.statement_at(offset, &nobody).unwrap();
            let node = mapper.element(&piece.statement).unwrap();
            mapper.attribute(node, "id").unwrap().to_owned()
        };
        let select = "<select id=\"list\">SELECT <include refid=\"Columns\"/> FROM t</select>";
        assert_eq!(
            statement(&format!("<sql id=\"Columns\">a, |</sql>{select}")),
            "list"
        );
        assert_eq!(statement("<sql id=\"Alone\">a, |</sql>"), "Alone");
        assert_eq!(
            statement("<insert id=\"add\"><selectKey>SELECT |</selectKey>INSERT</insert>"),
            "add"
        );
    }

    #[test]
    fn bits_lead_back_to_the_file() {
        let file = r#"@Select({"SELECT \"a\",", "b FROM t"})"#;
        let at = |text: &str| file.find(text).map(|i| i..i + text.len()).unwrap();
        let bits = [
            Bit::Here(at("SELECT ")),
            Bit::Other("\"".into()),
            Bit::Here(at("a")),
            Bit::Other("\"".into()),
            Bit::Here(at(",")),
            Bit::Other(" ".into()),
            Bit::Here(at("b FROM t")),
        ];
        let offset = at("FROM").start;
        let piece = Piece::of_bits(file, &bits, offset).unwrap();
        assert_eq!(piece.text, "SELECT \"a\", b FROM t");
        assert_eq!(&piece.text[piece.cursor..], "FROM t");
        assert_eq!(piece.origin(&(piece.cursor..piece.cursor + 4)), Some(at("FROM")));
        // A part with an escape in it is not in the file like this.
        assert_eq!(piece.origin(&(7..10)), None);
        assert_eq!(Piece::of_bits(file, &bits, 2), None);
    }

    #[test]
    fn what_is_not_finished_does_no_harm() {
        // Without its end tag
        assert_eq!(
            put(
                "<select id=\"a\">SELECT * FROM t <if test=\"a\">WHERE |</select><select id=\"b\">SELECT 2</select>"
            ),
            "SELECT * FROM t WHERE |"
        );
        assert_eq!(
            put("<select id=\"a\">SELECT * FROM |<select id=\"b\">SELECT 2</select>"),
            "SELECT * FROM |"
        );
        // In the middle of a tag
        assert_eq!(
            put("<select id=\"a\">SELECT * FROM t\n<if test=\"a != null\nAND b = 1\n WHERE |</select>"),
            "SELECT * FROM t AND b = 1 WHERE |"
        );
        assert_eq!(
            put("<select id=\"a\">SELECT * FROM t <if\nWHERE |\n<if test=\"a\">x</if></select>"),
            "SELECT * FROM t WHERE | x"
        );
        assert_eq!(
            put("<select id=\"a\">SELECT * FROM t WHERE | </wher> AND <![CDATA[ a < 1</select>"),
            "SELECT * FROM t WHERE | AND a < 1"
        );
        assert_eq!(put("<select id=\"a\">SELECT |<"), "SELECT |<");
    }

    #[test]
    fn every_place_leads_back_to_the_file() {
        let text = "<mapper namespace=\"shop.Orders\">
  <sql id=\"列\">o.编号, o.`总额`</sql>
  <select id=\"a\">
    SELECT <include refid=\"列\"/>, 1 &lt; 2
    FROM t_order o <where><if test=\"x\">AND o.id = #{id}</if></where>
  </select>
</mapper>";
        let mapper = Mapper::read(text).unwrap();
        let select = text.find("SELECT").unwrap();
        for offset in (select..text.len()).filter(|i| text.is_char_boundary(*i)) {
            let Some(piece) = mapper.statement_at(offset, &nobody) else {
                continue;
            };
            assert_eq!(
                piece.origin(&(piece.cursor..piece.cursor)),
                Some(offset..offset),
                "at {offset}"
            );
        }
        let piece = mapper.statement_at(select, &nobody).unwrap();
        for word in ["SELECT", "编号", "`总额`", "t_order", "#{id}"] {
            let at = piece.text.find(word).unwrap();
            let origin = piece.origin(&(at..at + word.len())).unwrap();
            assert_eq!(&text[origin], word);
        }
        // `<` is not in the file like this, and `WHERE` is not there at all.
        let at = piece.text.find('<').unwrap();
        assert_eq!(piece.origin(&(at..at + 1)), None);
        assert!(
            piece
                .origin(&(piece.text.find("WHERE").map(|i| i..i + 5).unwrap()))
                .is_none()
        );
    }

    #[test]
    fn any_text_can_be_read() {
        let text = "<?xml version=\"1.0\"?><!DOCTYPE mapper><mapper namespace='x'><!-- a --><sql id=\"c\">a, b</sql><select id=\"s\">SELECT <include refid=\"c\"/> FROM t WHERE <![CDATA[ a < 1 ]]> &amp; <choose><when test=\"a\">b</when></choose></select></mapper>";
        for end in 0..=text.len() {
            let part = &text[..end];
            if let Some(mapper) = Mapper::read(part) {
                for offset in 0..=end {
                    let _ = mapper.statement_at(offset, &nobody);
                    let _ = mapper.attribute_at(offset);
                }
            }
        }
        for skipped in 0..text.len() {
            let part = format!("{}{}", &text[..skipped], &text[skipped + 1..]);
            if let Some(mapper) = Mapper::read(&part) {
                let _ = mapper.statement_at(part.len() / 2, &nobody);
            }
        }
        let deep = format!("<mapper><select>{}", "<if test=\"a\">".repeat(5000));
        assert!(Mapper::read(&deep).is_some());
    }
}
