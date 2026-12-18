//! A forgiving reader of build scripts. It knows the shapes build scripts are
//! made of, in Groovy and in Kotlin: calls with closures, Groovy's calls
//! without parentheses, Kotlin's infix calls, assignments, declarations,
//! strings, lists and maps. Conditions, loops, functions and classes are
//! skipped, and so is anything else it does not understand.

use crate::lexer::{Piece, Token, tokens};

#[derive(Debug, Clone, PartialEq)]
pub enum Expr {
    /// A string, with the code in it already read.
    Text(Vec<Part>),
    Number(String),
    Name(String),
    /// `a.b`, `a?.b` and `a*.b`.
    Member(Box<Expr>, String),
    /// `a[b]`.
    Index(Box<Expr>, Box<Expr>),
    /// `a(b, c: d) { … }`, `a b, c` and `a { … }`.
    Call(Box<Expr>, Vec<Arg>, Option<Vec<Stmt>>),
    List(Vec<Expr>),
    Map(Vec<(String, Expr)>),
    Closure(Vec<Stmt>),
    Binary(Box<Expr>, &'static str, Box<Expr>),
    /// What could not be understood.
    Other,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Part {
    Plain(String),
    Code(Expr),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Arg {
    pub name: Option<String>,
    pub value: Expr,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Stmt {
    Expr(Expr),
    /// `a = b`, `a += b`, `a -= b` and `a << b`.
    Assign(Expr, &'static str, Expr),
    /// `val a = b`, `def a = b` and `String a = b`.
    Let(String, Expr),
    /// `val a by extra("b")`, or `val a: String by project` without a value.
    Delegate(String, Option<Expr>),
}

pub fn parse(source: &str, groovy: bool) -> Vec<Stmt> {
    let mut parser = Parser {
        tokens: tokens(source, groovy),
        at: 0,
        groovy,
    };
    let mut out = Vec::new();
    loop {
        out.extend(parser.block());
        // A `}` too many: go on after it.
        if parser.at >= parser.tokens.len() {
            break;
        }
        parser.at += 1;
    }
    out
}

/// Words that start something this reader skips as a whole.
const SKIPPED: [&str; 26] = [
    "if",
    "else",
    "for",
    "while",
    "do",
    "try",
    "catch",
    "finally",
    "switch",
    "when",
    "return",
    "throw",
    "fun",
    "class",
    "object",
    "interface",
    "enum",
    "private",
    "internal",
    "protected",
    "abstract",
    "open",
    "data",
    "sealed",
    "static",
    "assert",
];

struct Parser {
    tokens: Vec<Token>,
    at: usize,
    groovy: bool,
}

impl Parser {
    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.at)
    }

    fn peek_at(&self, ahead: usize) -> Option<&Token> {
        self.tokens.get(self.at + ahead)
    }

    fn is_sign(&self, sign: &str) -> bool {
        matches!(self.peek(), Some(Token::Sign(s)) if *s == sign)
    }

    fn sign_at(&self, ahead: usize, sign: &str) -> bool {
        matches!(self.peek_at(ahead), Some(Token::Sign(s)) if *s == sign)
    }

    fn eat(&mut self, sign: &str) -> bool {
        let found = self.is_sign(sign);
        if found {
            self.at += 1;
        }
        found
    }

    fn skip_newlines(&mut self) {
        while matches!(self.peek(), Some(Token::Newline)) || self.is_sign(";") {
            self.at += 1;
        }
    }

    /// Statements up to a `}`, which is left for the caller.
    fn block(&mut self) -> Vec<Stmt> {
        let mut out = Vec::new();
        loop {
            self.skip_newlines();
            if self.peek().is_none() || self.is_sign("}") {
                return out;
            }
            let start = self.at;
            if let Some(stmt) = self.statement() {
                out.push(stmt);
            }
            // Whatever is left of the statement was not understood.
            if !self.at_end_of_statement() {
                self.skip_statement();
            }
            if self.at == start {
                self.at += 1;
            }
        }
    }

    fn at_end_of_statement(&self) -> bool {
        matches!(self.peek(), None | Some(Token::Newline)) || self.is_sign(";") || self.is_sign("}")
    }

    /// Up to the end of the line, or the `}` of the block, at this depth.
    fn skip_statement(&mut self) {
        let mut depth = 0usize;
        while let Some(token) = self.peek() {
            match token {
                Token::Sign("(" | "[" | "{") => depth += 1,
                Token::Sign(")" | "]" | "}") => {
                    if depth == 0 {
                        return;
                    }
                    depth -= 1;
                }
                Token::Newline | Token::Sign(";") if depth == 0 => return,
                _ => {}
            }
            self.at += 1;
        }
    }

    fn statement(&mut self) -> Option<Stmt> {
        match self.peek()? {
            Token::Name(word) if word == "import" || word == "package" => return None,
            Token::Name(word) if SKIPPED.contains(&word.as_str()) => return None,
            Token::Sign("@") => {
                // An annotation: what it is on comes after it, maybe in the next line.
                self.at += 1;
                self.postfix();
                self.skip_newlines();
                if self.peek().is_none() || self.is_sign("}") {
                    return None;
                }
                return self.statement();
            }
            Token::Name(word) if word == "val" || word == "var" => {
                self.at += 1;
                return self.kotlin_declaration();
            }
            Token::Name(word) if word == "def" || word == "final" => {
                self.at += 1;
                // `final String a = …` has a type as well.
                if matches!(
                    (self.peek(), self.peek_at(1)),
                    (Some(Token::Name(_)), Some(Token::Name(_)))
                ) {
                    self.at += 1;
                }
                return self.groovy_declaration();
            }
            // `String a = …`
            Token::Name(kind)
                if self.groovy
                    && kind.starts_with(char::is_uppercase)
                    && matches!(self.peek_at(1), Some(Token::Name(_)))
                    && self.sign_at(2, "=") =>
            {
                self.at += 1;
                return self.groovy_declaration();
            }
            _ => {}
        }
        let target = self.command();
        for op in ["=", "+=", "-=", "<<"] {
            if self.eat(op) {
                self.skip_line_breaks();
                let value = self.expression();
                return Some(Stmt::Assign(target, op, value));
            }
        }
        Some(Stmt::Expr(target))
    }

    fn kotlin_declaration(&mut self) -> Option<Stmt> {
        let Some(Token::Name(name)) = self.peek().cloned() else {
            return None;
        };
        self.at += 1;
        if self.eat(":") {
            // The type, which may be generic.
            while let Some(token) = self.peek() {
                match token {
                    Token::Name(word) if word == "by" => break,
                    Token::Sign("=") | Token::Newline | Token::Sign(";") => break,
                    _ => self.at += 1,
                }
            }
        }
        if matches!(self.peek(), Some(Token::Name(word)) if word == "by") {
            self.at += 1;
            let source = self.postfix();
            let value = match source {
                Expr::Call(callee, mut args, _)
                    if *callee == Expr::Name("extra".into()) && args.len() == 1 =>
                {
                    Some(args.remove(0).value)
                }
                _ => None,
            };
            return Some(Stmt::Delegate(name, value));
        }
        if self.eat("=") {
            self.skip_line_breaks();
            return Some(Stmt::Let(name, self.expression()));
        }
        None
    }

    fn groovy_declaration(&mut self) -> Option<Stmt> {
        let Some(Token::Name(name)) = self.peek().cloned() else {
            return None;
        };
        self.at += 1;
        if self.eat("=") {
            self.skip_line_breaks();
            return Some(Stmt::Let(name, self.expression()));
        }
        // A method: `def name(…) { … }`.
        None
    }

    fn skip_line_breaks(&mut self) {
        while matches!(self.peek(), Some(Token::Newline)) {
            self.at += 1;
        }
    }

    /// An expression at the start of a statement, where Groovy's calls without
    /// parentheses and Kotlin's infix calls are allowed.
    fn command(&mut self) -> Expr {
        let mut expr = self.expression();
        loop {
            if matches!(expr, Expr::Name(_) | Expr::Member(..)) && self.starts_argument(0) {
                let args = self.command_args();
                let closure = self.trailing_closure();
                expr = Expr::Call(Box::new(expr), args, closure);
                continue;
            }
            // `id 'a' version '1' apply false`, or `id("a") version "1"`.
            if matches!(expr, Expr::Call(..))
                && let Some(Token::Name(name)) = self.peek().cloned()
                && self.starts_argument(1)
            {
                self.at += 1;
                let args = self.command_args();
                expr = Expr::Call(Box::new(Expr::Member(Box::new(expr), name)), args, None);
                continue;
            }
            return expr;
        }
    }

    /// Whether the token `ahead` can start the argument of a call without parentheses.
    fn starts_argument(&self, ahead: usize) -> bool {
        match self.peek_at(ahead) {
            Some(Token::Text(_) | Token::Number(_)) => true,
            Some(Token::Name(word)) => {
                !matches!(word.as_str(), "as" | "in" | "is" | "instanceof" | "to" | "by")
            }
            Some(Token::Sign("[")) => true,
            _ => false,
        }
    }

    fn command_args(&mut self) -> Vec<Arg> {
        let mut args = Vec::new();
        loop {
            args.push(self.argument());
            if !self.eat(",") {
                return args;
            }
            self.skip_line_breaks();
        }
    }

    /// `name: value` in Groovy, `name = value` in Kotlin, or just a value.
    fn argument(&mut self) -> Arg {
        let named = match (self.peek(), self.peek_at(1)) {
            (Some(Token::Name(name)), Some(Token::Sign(":" | "="))) => Some(name.clone()),
            (Some(Token::Text(pieces)), Some(Token::Sign(":"))) => Some(plain(pieces)),
            _ => None,
        };
        if named.is_some() {
            self.at += 2;
            self.skip_line_breaks();
        }
        Arg {
            name: named,
            value: self.expression(),
        }
    }

    fn trailing_closure(&mut self) -> Option<Vec<Stmt>> {
        if self.eat("{") {
            Some(self.closure_rest())
        } else {
            None
        }
    }

    /// After a `{`: parameters, if any, statements and the `}`. The first
    /// parameter becomes a variable that holds `it`.
    fn closure_rest(&mut self) -> Vec<Stmt> {
        let mut ahead = self.at;
        let mut parameter = None;
        while let Some(token) = self.tokens.get(ahead) {
            match token {
                Token::Name(name) => {
                    parameter.get_or_insert_with(|| name.clone());
                    ahead += 1;
                }
                Token::Sign("," | ":" | "<" | ">" | "?" | ".") | Token::Newline => ahead += 1,
                Token::Sign("->") => {
                    self.at = ahead + 1;
                    break;
                }
                _ => {
                    parameter = None;
                    break;
                }
            }
        }
        if self.tokens.get(ahead) != Some(&Token::Sign("->")) {
            parameter = None;
        }
        let mut body: Vec<Stmt> = parameter
            .map(|name| Stmt::Let(name, Expr::Name("it".into())))
            .into_iter()
            .collect();
        body.extend(self.block());
        self.eat("}");
        body
    }

    fn expression(&mut self) -> Expr {
        self.binary(0)
    }

    fn binary(&mut self, lowest: u8) -> Expr {
        let mut left = self.unary();
        loop {
            let Some((op, rank)) = self.operator() else {
                return left;
            };
            if rank < lowest {
                return left;
            }
            self.at += 1;
            self.skip_line_breaks();
            if op == "?" {
                // Groovy's `a ? b : c`.
                let _ = self.expression();
                self.eat(":");
                self.skip_line_breaks();
                let _ = self.binary(rank);
                left = Expr::Other;
                continue;
            }
            let right = self.binary(rank + 1);
            left = Expr::Binary(Box::new(left), op, Box::new(right));
        }
    }

    fn operator(&self) -> Option<(&'static str, u8)> {
        let op = match self.peek()? {
            Token::Sign(s) => *s,
            Token::Name(word) => match word.as_str() {
                "to" => "to",
                "as" => "as",
                "in" => "in",
                "instanceof" => "instanceof",
                _ => return None,
            },
            _ => return None,
        };
        let rank = match op {
            "?" => 1,
            "?:" => 2,
            "to" => 3,
            "||" => 4,
            "&&" => 5,
            "==" | "!=" | "===" | "!==" | "=~" => 6,
            "<" | ">" | "<=" | ">=" | "in" | "instanceof" => 7,
            ".." => 8,
            "+" | "-" => 9,
            "*" | "/" | "%" => 10,
            "as" => 11,
            _ => return None,
        };
        Some((op, rank))
    }

    fn unary(&mut self) -> Expr {
        if self.eat("-") || self.eat("!") || self.eat("+") {
            let _ = self.unary();
            return Expr::Other;
        }
        self.postfix()
    }

    fn postfix(&mut self) -> Expr {
        let mut expr = self.primary();
        loop {
            match self.peek() {
                Some(Token::Sign("." | "?." | "*.")) => {
                    self.at += 1;
                    self.skip_line_breaks();
                    match self.peek().cloned() {
                        Some(Token::Name(name)) => {
                            self.at += 1;
                            expr = Expr::Member(Box::new(expr), name);
                        }
                        Some(Token::Text(pieces)) => {
                            self.at += 1;
                            expr = Expr::Member(Box::new(expr), plain(&pieces));
                        }
                        _ => return Expr::Other,
                    }
                }
                Some(Token::Sign("::")) => {
                    self.at += 2;
                    expr = Expr::Other;
                }
                Some(Token::Sign("!!")) => self.at += 1,
                Some(Token::Sign("(")) if callable(&expr) => {
                    self.at += 1;
                    let args = self.paren_args();
                    let closure = self.trailing_closure();
                    expr = Expr::Call(Box::new(expr), args, closure);
                }
                Some(Token::Sign("{")) if callable(&expr) && !matches!(expr, Expr::Call(_, _, Some(_))) => {
                    self.at += 1;
                    let closure = self.closure_rest();
                    expr = Expr::Call(Box::new(expr), Vec::new(), Some(closure));
                }
                Some(Token::Sign("[")) if callable(&expr) => {
                    self.at += 1;
                    self.skip_line_breaks();
                    let index = self.expression();
                    self.skip_line_breaks();
                    self.eat("]");
                    expr = Expr::Index(Box::new(expr), Box::new(index));
                }
                // Kotlin's type arguments: `withType<JavaCompile> { … }`. They
                // are kept with the name: `withType<JavaCompile>`.
                Some(Token::Sign("<")) if callable(&expr) => match self.type_arguments_end() {
                    Some(end) => {
                        let types: Vec<&str> = self.tokens[self.at..end]
                            .iter()
                            .filter_map(|t| match t {
                                Token::Name(name) => Some(name.as_str()),
                                _ => None,
                            })
                            .collect();
                        let types = format!("<{}>", types.join(","));
                        self.at = end;
                        expr = match expr {
                            Expr::Name(name) => Expr::Name(name + &types),
                            Expr::Member(of, name) => Expr::Member(of, name + &types),
                            other => other,
                        };
                    }
                    None => return expr,
                },
                // A chain of calls goes on in the next line.
                Some(Token::Newline) => {
                    let mut ahead = self.at;
                    while matches!(self.tokens.get(ahead), Some(Token::Newline)) {
                        ahead += 1;
                    }
                    if matches!(self.tokens.get(ahead), Some(Token::Sign("." | "?."))) {
                        self.at = ahead;
                    } else {
                        return expr;
                    }
                }
                _ => return expr,
            }
        }
    }

    /// Where `<…>` ends, if it is a list of types followed by `(` or `{`.
    fn type_arguments_end(&self) -> Option<usize> {
        let mut depth = 0;
        let mut ahead = self.at;
        while let Some(token) = self.tokens.get(ahead) {
            match token {
                Token::Sign("<") => depth += 1,
                Token::Sign(">") => {
                    depth -= 1;
                    if depth == 0 {
                        let next = self.tokens.get(ahead + 1);
                        return matches!(next, Some(Token::Sign("(" | "{"))).then_some(ahead + 1);
                    }
                }
                Token::Sign(">>") if depth >= 2 => {
                    depth -= 2;
                    if depth == 0 {
                        let next = self.tokens.get(ahead + 1);
                        return matches!(next, Some(Token::Sign("(" | "{"))).then_some(ahead + 1);
                    }
                }
                Token::Name(_) | Token::Sign("." | "," | "?" | "*") => {}
                _ => return None,
            }
            ahead += 1;
        }
        None
    }

    /// After a `(`: the arguments and the `)`.
    fn paren_args(&mut self) -> Vec<Arg> {
        let mut args = Vec::new();
        loop {
            self.skip_line_breaks();
            if self.eat(")") || self.peek().is_none() {
                return args;
            }
            let start = self.at;
            args.push(self.argument());
            self.skip_line_breaks();
            if !self.eat(",") && !self.is_sign(")") {
                // Not understood: on to the end of the parentheses.
                self.skip_to_closing(")");
                return args;
            }
            if self.at == start {
                self.at += 1;
            }
        }
    }

    fn skip_to_closing(&mut self, close: &str) {
        let mut depth = 0usize;
        while let Some(token) = self.peek() {
            match token {
                Token::Sign("(" | "[" | "{") => depth += 1,
                Token::Sign(s @ (")" | "]" | "}")) => {
                    if depth == 0 {
                        if *s == close {
                            self.at += 1;
                        }
                        return;
                    }
                    depth -= 1;
                }
                _ => {}
            }
            self.at += 1;
        }
    }

    fn primary(&mut self) -> Expr {
        let Some(token) = self.peek().cloned() else {
            return Expr::Other;
        };
        self.at += 1;
        match token {
            Token::Text(pieces) => Expr::Text(
                pieces
                    .into_iter()
                    .map(|piece| match piece {
                        Piece::Plain(text) => Part::Plain(text),
                        Piece::Code(code) => {
                            let mut inner = Parser {
                                tokens: tokens(&code, self.groovy),
                                at: 0,
                                groovy: self.groovy,
                            };
                            Part::Code(inner.expression())
                        }
                    })
                    .collect(),
            ),
            Token::Number(number) => Expr::Number(number),
            Token::Name(word) if word == "new" => self.postfix(),
            Token::Name(word) => Expr::Name(word),
            Token::Sign("(") => {
                self.skip_line_breaks();
                let inner = self.expression();
                self.skip_line_breaks();
                if !self.eat(")") {
                    self.skip_to_closing(")");
                    return Expr::Other;
                }
                inner
            }
            Token::Sign("[") => self.list_or_map(),
            Token::Sign("{") => Expr::Closure(self.closure_rest()),
            _ => {
                self.at -= 1;
                Expr::Other
            }
        }
    }

    /// After a `[`: Groovy's `[a, b]`, `[a: b]` and `[:]`.
    fn list_or_map(&mut self) -> Expr {
        self.skip_line_breaks();
        if self.eat(":") {
            self.skip_line_breaks();
            self.eat("]");
            return Expr::Map(Vec::new());
        }
        let mut items = Vec::new();
        let mut entries = Vec::new();
        loop {
            self.skip_line_breaks();
            if self.eat("]") || self.peek().is_none() {
                break;
            }
            let start = self.at;
            let arg = self.argument();
            match arg.name {
                Some(name) => entries.push((name, arg.value)),
                None => items.push(arg.value),
            }
            self.skip_line_breaks();
            if !self.eat(",") && !self.is_sign("]") {
                self.skip_to_closing("]");
                break;
            }
            if self.at == start {
                self.at += 1;
            }
        }
        if entries.is_empty() {
            Expr::List(items)
        } else {
            Expr::Map(entries)
        }
    }
}

fn callable(expr: &Expr) -> bool {
    matches!(
        expr,
        Expr::Name(_) | Expr::Member(..) | Expr::Call(..) | Expr::Text(_) | Expr::Index(..)
    )
}

fn plain(pieces: &[Piece]) -> String {
    pieces
        .iter()
        .map(|piece| match piece {
            Piece::Plain(text) => text.as_str(),
            Piece::Code(_) => "",
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn name(n: &str) -> Expr {
        Expr::Name(n.into())
    }

    fn text(t: &str) -> Expr {
        Expr::Text(vec![Part::Plain(t.into())])
    }

    fn call(callee: Expr, args: Vec<Expr>) -> Expr {
        Expr::Call(
            Box::new(callee),
            args.into_iter().map(|value| Arg { name: None, value }).collect(),
            None,
        )
    }

    fn member(of: Expr, n: &str) -> Expr {
        Expr::Member(Box::new(of), n.into())
    }

    #[test]
    fn groovy_calls_without_parentheses() {
        let found = parse(
            "plugins {\n  id 'java'\n  id 'org.springframework.boot' version '3.2.0' apply false\n}\n",
            true,
        );
        let Stmt::Expr(Expr::Call(callee, args, Some(body))) = &found[0] else {
            panic!("{found:?}");
        };
        assert_eq!((callee.as_ref(), args.len()), (&name("plugins"), 0));
        assert_eq!(body[0], Stmt::Expr(call(name("id"), vec![text("java")])));
        let boot = call(name("id"), vec![text("org.springframework.boot")]);
        let versioned = call(member(boot, "version"), vec![text("3.2.0")]);
        assert_eq!(
            body[1],
            Stmt::Expr(call(member(versioned, "apply"), vec![name("false")]))
        );
    }

    #[test]
    fn kotlin_infix_calls_and_trailing_closures() {
        let found = parse(
            "plugins {\n    java\n    id(\"io.spring.dependency-management\") version \"1.1.4\"\n}\ntasks.withType<Test> {\n    useJUnitPlatform()\n}",
            false,
        );
        let Stmt::Expr(Expr::Call(_, _, Some(body))) = &found[0] else {
            panic!("{found:?}");
        };
        assert_eq!(body[0], Stmt::Expr(name("java")));
        let id = call(name("id"), vec![text("io.spring.dependency-management")]);
        assert_eq!(
            body[1],
            Stmt::Expr(call(member(id, "version"), vec![text("1.1.4")]))
        );
        let Stmt::Expr(Expr::Call(callee, _, Some(inner))) = &found[1] else {
            panic!("{found:?}");
        };
        assert_eq!(callee.as_ref(), &member(name("tasks"), "withType<Test>"));
        assert_eq!(inner[0], Stmt::Expr(call(name("useJUnitPlatform"), vec![])));
    }

    #[test]
    fn dependencies_in_every_form() {
        let found = parse(
            "dependencies {\n implementation 'a:b:1'\n implementation group: 'c', name: 'd', version: '2'\n implementation(project(\":core\"))\n testImplementation(\"e:f\") { exclude(group = \"g\") }\n compileOnly libs.lombok\n}",
            true,
        );
        let Stmt::Expr(Expr::Call(_, _, Some(body))) = &found[0] else {
            panic!("{found:?}");
        };
        assert_eq!(body.len(), 5);
        assert_eq!(
            body[0],
            Stmt::Expr(call(name("implementation"), vec![text("a:b:1")]))
        );
        let Stmt::Expr(Expr::Call(_, named, None)) = &body[1] else {
            panic!("{body:?}");
        };
        let names: Vec<_> = named.iter().map(|a| a.name.clone().unwrap()).collect();
        assert_eq!(names, ["group", "name", "version"]);
        assert_eq!(
            body[2],
            Stmt::Expr(call(
                name("implementation"),
                vec![call(name("project"), vec![text(":core")])]
            ))
        );
        let Stmt::Expr(Expr::Call(_, _, Some(closure))) = &body[3] else {
            panic!("{body:?}");
        };
        let Stmt::Expr(Expr::Call(_, exclusion, None)) = &closure[0] else {
            panic!("{closure:?}");
        };
        assert_eq!(exclusion[0].name.as_deref(), Some("group"));
        assert_eq!(
            body[4],
            Stmt::Expr(call(name("compileOnly"), vec![member(name("libs"), "lombok")]))
        );
    }

    #[test]
    fn assignments_and_declarations() {
        let found = parse(
            "group = 'shop'\njava.sourceCompatibility = JavaVersion.VERSION_17\noptions.compilerArgs << '-parameters'\ndef boot = '3.2.0'\nString cloud = \"2023\"\next {\n  lombok = '1.18.30'\n}",
            true,
        );
        assert_eq!(found[0], Stmt::Assign(name("group"), "=", text("shop")));
        assert_eq!(
            found[1],
            Stmt::Assign(
                member(name("java"), "sourceCompatibility"),
                "=",
                member(name("JavaVersion"), "VERSION_17")
            )
        );
        assert_eq!(
            found[2],
            Stmt::Assign(member(name("options"), "compilerArgs"), "<<", text("-parameters"))
        );
        assert_eq!(found[3], Stmt::Let("boot".into(), text("3.2.0")));
        assert_eq!(found[4], Stmt::Let("cloud".into(), text("2023")));
        let kotlin = parse(
            "val cloud by extra(\"2023.0.0\")\nval token: String by project\nval x: Int = 1\nextra[\"y\"] = \"2\"",
            false,
        );
        assert_eq!(kotlin[0], Stmt::Delegate("cloud".into(), Some(text("2023.0.0"))));
        assert_eq!(kotlin[1], Stmt::Delegate("token".into(), None));
        assert_eq!(kotlin[2], Stmt::Let("x".into(), Expr::Number("1".into())));
        assert_eq!(
            kotlin[3],
            Stmt::Assign(
                Expr::Index(Box::new(name("extra")), Box::new(text("y"))),
                "=",
                text("2")
            )
        );
    }

    #[test]
    fn code_in_strings_is_read() {
        let found = parse("implementation \"g:a:${versions.boot}\"", true);
        let Stmt::Expr(Expr::Call(_, args, _)) = &found[0] else {
            panic!("{found:?}");
        };
        assert_eq!(
            args[0].value,
            Expr::Text(vec![
                Part::Plain("g:a:".into()),
                Part::Code(member(name("versions"), "boot"))
            ])
        );
    }

    #[test]
    fn skips_what_it_does_not_understand() {
        let found = parse(
            "import org.x.Y\nif (a) {\n  group = 'no'\n} else {\n  group = 'no'\n}\nfun f(): Int { return 1 }\ngroup = 'yes'\n}}\nversion = '1'\n@Suppress(\"x\")\nval z = 2",
            false,
        );
        assert_eq!(
            found,
            vec![
                Stmt::Assign(name("group"), "=", text("yes")),
                Stmt::Assign(name("version"), "=", text("1")),
                Stmt::Let("z".into(), Expr::Number("2".into())),
            ]
        );
    }

    #[test]
    fn chains_go_on_in_the_next_line_and_maps_are_read() {
        let found = parse(
            "tasks.withType(JavaCompile)\n    .configureEach { options.encoding = 'UTF-8' }\next.libs = [guava: 'g:guava:1', list: ['a', 'b']]\nsubprojects { p ->\n  apply plugin: 'java'\n}",
            true,
        );
        let Stmt::Expr(Expr::Call(callee, _, Some(body))) = &found[0] else {
            panic!("{found:?}");
        };
        assert!(matches!(callee.as_ref(), Expr::Member(_, n) if n == "configureEach"));
        assert!(matches!(&body[0], Stmt::Assign(_, "=", _)));
        let Stmt::Assign(_, _, Expr::Map(entries)) = &found[1] else {
            panic!("{found:?}");
        };
        assert_eq!(entries[0], ("guava".into(), text("g:guava:1")));
        assert_eq!(entries[1].1, Expr::List(vec![text("a"), text("b")]));
        let Stmt::Expr(Expr::Call(_, _, Some(body))) = &found[2] else {
            panic!("{found:?}");
        };
        // The parameter holds what the closure is called with.
        assert_eq!(body[0], Stmt::Let("p".into(), name("it")));
        let Stmt::Expr(Expr::Call(_, args, None)) = &body[1] else {
            panic!("{body:?}");
        };
        assert_eq!(args[0].name.as_deref(), Some("plugin"));
    }
}
