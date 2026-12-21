//! Splits a build script into tokens. Groovy and Kotlin share enough of their
//! syntax that one lexer reads both; the few differences are in strings.

#[derive(Debug, Clone, PartialEq)]
pub enum Token {
    Name(String),
    /// A string, in pieces. Groovy's single quoted strings have no code in them.
    Text(Vec<Piece>),
    Number(String),
    /// Punctuation and operators.
    Sign(&'static str),
    /// The end of a line, which can end a statement.
    Newline,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Piece {
    Plain(String),
    /// The source of `${…}`, or the name after a bare `$`.
    Code(String),
}

/// Longest first, so that `<<=` is not read as `<` and `<=`.
const SIGNS: [&str; 44] = [
    "<<=", "===", "!==", "...", "?.", "*.", "::", "->", "<<", ">>", "+=", "-=", "*=", "/=", "==", "!=", "<=",
    ">=", "&&", "||", "?:", "..", "!!", "=~", "{", "}", "(", ")", "[", "]", ",", ".", ";", ":", "=", "+",
    "-", "*", "/", "%", "<", ">", "!", "?",
];
const OTHER_SIGNS: [&str; 4] = ["&", "|", "@", "#"];

/// `groovy` decides what `$a.b` means in a string: a property in Groovy, a
/// name followed by text in Kotlin.
pub fn tokens(source: &str, groovy: bool) -> Vec<Token> {
    lex(source, groovy, |_, _| {})
}

/// As in `tokens`, with byte ranges for edits. Keep locations out of the
/// normal Gradle import, where only the values are needed.
pub fn spanned(source: &str, groovy: bool) -> Vec<(Token, std::ops::Range<usize>)> {
    let mut spans = Vec::new();
    let mut bytes = source
        .char_indices()
        .map(|(i, _)| i)
        .chain([source.len()])
        .peekable();
    let mut cursor = 0;
    let mut offset = |index: usize| {
        while cursor < index {
            bytes.next();
            cursor += 1;
        }
        bytes.peek().copied().unwrap_or(source.len())
    };
    let tokens = lex(source, groovy, |start, end| {
        spans.push(offset(start)..offset(end))
    });
    tokens.into_iter().zip(spans).collect()
}

fn lex(source: &str, groovy: bool, mut span: impl FnMut(usize, usize)) -> Vec<Token> {
    let chars: Vec<char> = source.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    if source.starts_with("#!") {
        while i < chars.len() && chars[i] != '\n' {
            i += 1;
        }
    }
    while i < chars.len() {
        let c = chars[i];
        let (start, count) = (i, out.len());
        match c {
            '\n' => {
                if out.last() != Some(&Token::Newline) {
                    out.push(Token::Newline);
                }
                i += 1;
            }
            c if c.is_whitespace() => i += 1,
            // A line that ends in a backslash goes on in the next one.
            '\\' if chars.get(i + 1) == Some(&'\n') => i += 2,
            '/' if chars.get(i + 1) == Some(&'/') => {
                while i < chars.len() && chars[i] != '\n' {
                    i += 1;
                }
            }
            '/' if chars.get(i + 1) == Some(&'*') => {
                // Kotlin's comments nest, Groovy's do not; nesting is rare enough.
                let mut depth = 0;
                while i < chars.len() {
                    if chars[i] == '/' && chars.get(i + 1) == Some(&'*') {
                        depth += 1;
                        i += 2;
                    } else if chars[i] == '*' && chars.get(i + 1) == Some(&'/') {
                        depth -= 1;
                        i += 2;
                        if depth == 0 {
                            break;
                        }
                    } else {
                        i += 1;
                    }
                }
            }
            '\'' | '"' => {
                let (token, next) = string(&chars, i, groovy);
                out.push(token);
                i = next;
            }
            '`' => {
                // Kotlin's quoted names, such as `java-library`.
                let end = (i + 1..chars.len()).find(|&j| chars[j] == '`' || chars[j] == '\n');
                let end = end.unwrap_or(chars.len());
                out.push(Token::Name(chars[i + 1..end].iter().collect()));
                i = end + 1;
            }
            c if c.is_ascii_digit() => {
                let start = i;
                while i < chars.len()
                    && (chars[i].is_ascii_alphanumeric()
                        || chars[i] == '_'
                        || (chars[i] == '.' && chars.get(i + 1).is_some_and(char::is_ascii_digit)))
                {
                    i += 1;
                }
                out.push(Token::Number(chars[start..i].iter().collect()));
            }
            c if c.is_alphabetic() || c == '_' || c == '$' => {
                let start = i;
                while i < chars.len() && (chars[i].is_alphanumeric() || chars[i] == '_' || chars[i] == '$') {
                    i += 1;
                }
                out.push(Token::Name(chars[start..i].iter().collect()));
            }
            _ => {
                let rest: String = chars[i..chars.len().min(i + 3)].iter().collect();
                let sign = SIGNS
                    .iter()
                    .chain(OTHER_SIGNS.iter())
                    .find(|s| rest.starts_with(**s));
                match sign {
                    Some(s) => {
                        out.push(Token::Sign(s));
                        i += s.chars().count();
                    }
                    None => i += 1,
                }
            }
        }
        if out.len() > count {
            span(start, i);
        }
    }
    out
}

/// Reads the string that starts at `start`, returning it and where it ends.
fn string(chars: &[char], start: usize, groovy: bool) -> (Token, usize) {
    let quote = chars[start];
    let triple = chars.get(start + 1) == Some(&quote) && chars.get(start + 2) == Some(&quote);
    let mut i = start + if triple { 3 } else { 1 };
    // Only Groovy's single quotes leave `$` alone.
    let code = !(groovy && quote == '\'');
    let mut pieces = Vec::new();
    let mut plain = String::new();
    while i < chars.len() {
        let c = chars[i];
        if triple && c == quote && chars.get(i + 1) == Some(&quote) && chars.get(i + 2) == Some(&quote) {
            i += 3;
            break;
        }
        if !triple && c == quote {
            i += 1;
            break;
        }
        if !triple && c == '\n' {
            break;
        }
        if c == '\\' && !(triple && !groovy) {
            let next = chars.get(i + 1).copied().unwrap_or('\\');
            plain.push(match next {
                'n' => '\n',
                't' => '\t',
                'r' => '\r',
                other => other,
            });
            i += 2;
            continue;
        }
        if code && c == '$' && chars.get(i + 1) == Some(&'{') {
            let mut depth = 0;
            let mut j = i + 1;
            while j < chars.len() {
                match chars[j] {
                    '{' => depth += 1,
                    '}' => {
                        depth -= 1;
                        if depth == 0 {
                            break;
                        }
                    }
                    _ => {}
                }
                j += 1;
            }
            if !plain.is_empty() {
                pieces.push(Piece::Plain(std::mem::take(&mut plain)));
            }
            pieces.push(Piece::Code(chars[i + 2..j.min(chars.len())].iter().collect()));
            i = j + 1;
            continue;
        }
        if code && c == '$' && chars.get(i + 1).is_some_and(|n| n.is_alphabetic() || *n == '_') {
            let mut j = i + 1;
            loop {
                while j < chars.len() && (chars[j].is_alphanumeric() || chars[j] == '_') {
                    j += 1;
                }
                // `$project.version` is a property in Groovy.
                let more = groovy
                    && chars.get(j) == Some(&'.')
                    && chars.get(j + 1).is_some_and(|n| n.is_alphabetic() || *n == '_');
                if !more {
                    break;
                }
                j += 1;
            }
            if !plain.is_empty() {
                pieces.push(Piece::Plain(std::mem::take(&mut plain)));
            }
            pieces.push(Piece::Code(chars[i + 1..j].iter().collect()));
            i = j;
            continue;
        }
        plain.push(c);
        i += 1;
    }
    if !plain.is_empty() || pieces.is_empty() {
        pieces.push(Piece::Plain(plain));
    }
    (Token::Text(pieces), i)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plain(text: &str) -> Token {
        Token::Text(vec![Piece::Plain(text.into())])
    }

    #[test]
    fn reads_names_strings_and_signs() {
        let found = tokens(
            "implementation 'a:b:1.0' // why\nid(\"java\") version \"1\"",
            true,
        );
        assert_eq!(
            found,
            vec![
                Token::Name("implementation".into()),
                plain("a:b:1.0"),
                Token::Newline,
                Token::Name("id".into()),
                Token::Sign("("),
                plain("java"),
                Token::Sign(")"),
                Token::Name("version".into()),
                plain("1"),
            ]
        );
    }

    #[test]
    fn strings_carry_their_code() {
        let found = tokens(r#""g:a:${v.boot}" "$x.y" '$z'"#, true);
        assert_eq!(
            found,
            vec![
                Token::Text(vec![Piece::Plain("g:a:".into()), Piece::Code("v.boot".into())]),
                Token::Text(vec![Piece::Code("x.y".into())]),
                plain("$z"),
            ]
        );
        // In Kotlin a dot after a name is text, and single quotes are characters.
        let kotlin = tokens(r#""$x.y""#, false);
        assert_eq!(
            kotlin,
            vec![Token::Text(vec![
                Piece::Code("x".into()),
                Piece::Plain(".y".into())
            ])]
        );
    }

    #[test]
    fn skips_comments_and_reads_quoted_names() {
        let found = tokens("/* a /* b */ c */ `java-library`\n\n\nx<<'-p'", false);
        assert_eq!(
            found,
            vec![
                Token::Name("java-library".into()),
                Token::Newline,
                Token::Name("x".into()),
                Token::Sign("<<"),
                Token::Text(vec![Piece::Plain("-p".into())]),
            ]
        );
        assert_eq!(
            tokens("1.8 17L 0x1F", true),
            vec![
                Token::Number("1.8".into()),
                Token::Number("17L".into()),
                Token::Number("0x1F".into()),
            ]
        );
    }

    #[test]
    fn triple_quotes_span_lines() {
        let found = tokens("\"\"\"a\nb\"\"\" x", true);
        assert_eq!(found, vec![plain("a\nb"), Token::Name("x".into())]);
    }
}
