//! Resource bundles: `messages.properties`, `messages_zh_CN.properties` and
//! the other files of the same name, side by side as IDEA's editor for them
//! shows them. Values are read and written with the escapes of `.properties`
//! files, and the rest of each file stays as it was.

use crate::error::{HostError, Result};
use crate::files::{self, TextFile};
use serde::Serialize;
use std::path::{Path, PathBuf};
use ts_rs::TS;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Bundle {
    /// `messages` for `messages_zh_CN.properties`.
    pub name: String,
    /// The file without a language first, then the others by their language.
    pub files: Vec<BundleFile>,
    /// In the order of the first file, then those that only others have.
    pub keys: Vec<BundleKey>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct BundleFile {
    pub path: String,
    /// `zh_CN`, `en`, or empty for the file without a language.
    pub locale: String,
    /// Whether characters outside of ASCII are written as `\uXXXX`.
    pub escapes: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct BundleKey {
    pub key: String,
    /// For each file: the value without escapes, `None` where it is missing.
    pub values: Vec<Option<String>>,
    /// For each file: the line of the key, counted from 0.
    pub lines: Vec<Option<u32>>,
}

/// The files of the bundle a file belongs to, if there are at least two.
pub fn files_of(path: &Path) -> Option<(String, Vec<(String, PathBuf)>)> {
    let dir = path.parent()?;
    let name = path.file_name()?.to_str()?;
    let names: Vec<String> = std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| n.ends_with(".properties"))
        .collect();
    // A name can end in a language by chance: only a name that other files
    // share makes a bundle.
    for (base, _) in splits(name) {
        let mut found: Vec<(String, PathBuf)> = names
            .iter()
            .filter_map(|other| {
                let locale = splits(other).into_iter().find(|(b, _)| *b == base)?.1;
                Some((locale.to_owned(), dir.join(other)))
            })
            .collect();
        if found.len() >= 2 {
            found.sort_by(|a, b| (!a.0.is_empty(), &a.0).cmp(&(!b.0.is_empty(), &b.0)));
            return Some((base.to_owned(), found));
        }
    }
    None
}

/// The ways a file name can be a base name and a locale, the shortest base
/// first: `messages_zh_CN.properties` is `messages` in `zh_CN`.
fn splits(file: &str) -> Vec<(&str, &str)> {
    let Some(stem) = file.strip_suffix(".properties") else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for (i, _) in stem.match_indices('_') {
        let (base, locale) = (&stem[..i], &stem[i + 1..]);
        if !base.is_empty() && is_locale(locale) {
            out.push((base, locale));
        }
    }
    out.push((stem, ""));
    out
}

/// The languages of ISO 639-1, the old codes Java still uses, and the few
/// with three letters that Java has bundles for. `my_app.properties` is not
/// `my` in a language `app`.
const LANGUAGES: &str = "aa ab ae af ak am an ar as av ay az ba be bg bh bi bm bn bo br bs ca ce ch co cr cs cu cv cy \
    da de dv dz ee el en eo es et eu fa ff fi fj fo fr fy ga gd gl gn gu gv ha he hi ho hr ht hu hy hz ia id ie ig ii ik \
    in io is it iu iw ja ji jv ka kg ki kj kk kl km kn ko kr ks ku kv kw ky la lb lg li ln lo lt lu lv mg mh mi mk ml mn \
    mr ms mt my na nb nd ne ng nl nn no nr nv ny oc oj om or os pa pi pl ps pt qu rm rn ro ru rw sa sc sd se sg si sk sl \
    sm sn so sq sr ss st su sv sw ta te tg th ti tk tl tn to tr ts tt tw ty ug uk ur uz ve vi vo wa wo xh yi yo za zh zu \
    ast ckb fil gsw haw kab nds yue";

fn is_locale(text: &str) -> bool {
    let mut parts = text.split('_');
    let language = parts.next().unwrap_or("");
    let is_language = !language.is_empty() && LANGUAGES.split_whitespace().any(|l| l == language);
    // Then a script like `Hans`, a country like `CN` or `419`, or a variant.
    is_language
        && parts.all(|p| {
            let script = p.len() == 4 && p.starts_with(|c: char| c.is_ascii_uppercase());
            let country = (p.len() == 2 && p.bytes().all(|b| b.is_ascii_uppercase()))
                || (p.len() == 3 && p.bytes().all(|b| b.is_ascii_digit()));
            let variant = p.len() >= 5 && p.bytes().all(|b| b.is_ascii_alphanumeric());
            script || country || variant
        })
}

/// A key with its value, where it is in the text.
#[derive(Debug, Clone, PartialEq)]
struct Entry {
    key: String,
    value: String,
    /// The key as it is written.
    key_at: std::ops::Range<usize>,
    /// From the start of the value to the end of its last line, without the
    /// line break. Empty at the end of the key if there is no separator.
    value_at: std::ops::Range<usize>,
    /// The start of the first line and the end of the last, with its break.
    line_at: std::ops::Range<usize>,
    line: u32,
    has_separator: bool,
}

const BLANK: [char; 3] = [' ', '\t', '\u{c}'];

fn goes_on(line: &str) -> bool {
    line.bytes().rev().take_while(|b| *b == b'\\').count() % 2 == 1
}

fn entries(text: &str) -> Vec<Entry> {
    let mut lines = Vec::new();
    let mut at = 0;
    for raw in text.split_inclusive('\n') {
        lines.push((at, raw));
        at += raw.len();
    }
    let mut out = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let (start, raw) = lines[i];
        let number = i as u32;
        i += 1;
        let body = raw.trim_end_matches('\n');
        let trimmed = body.trim_start_matches(BLANK);
        if trimmed.is_empty() || trimmed.starts_with(['#', '!']) {
            continue;
        }
        let key_start = start + body.len() - trimmed.len();
        // The key: up to a separator that is not escaped.
        let bytes = trimmed.as_bytes();
        let mut k = 0;
        while k < bytes.len() && !matches!(bytes[k], b'=' | b':' | b' ' | b'\t' | b'\x0c') {
            k += if bytes[k] == b'\\' { 2 } else { 1 };
        }
        // A key whose line goes on, which is rare, ends at the backslash.
        let k = k.min(bytes.len());
        let key_raw = trimmed[..k]
            .strip_suffix('\\')
            .filter(|_| goes_on(body) && k == bytes.len());
        let key_end = key_start + key_raw.map_or(k, str::len);
        let mut v = k;
        while v < bytes.len() && matches!(bytes[v], b' ' | b'\t' | b'\x0c') {
            v += 1;
        }
        let has_separator = k < bytes.len();
        if v < bytes.len() && matches!(bytes[v], b'=' | b':') {
            v += 1;
            while v < bytes.len() && matches!(bytes[v], b' ' | b'\t' | b'\x0c') {
                v += 1;
            }
        }
        let value_start = key_start + v;
        let mut end = start + body.len();
        let mut line_end = start + raw.len();
        let mut continued = goes_on(body);
        while continued && i < lines.len() {
            let (next, raw) = lines[i];
            i += 1;
            let body = raw.trim_end_matches('\n');
            end = next + body.len();
            line_end = next + raw.len();
            continued = goes_on(body);
        }
        let value_at = value_start.min(end)..end;
        out.push(Entry {
            key: unescape(&text[key_start..key_end]),
            value: unescape(&text[value_at.clone()]),
            key_at: key_start..key_end,
            value_at,
            line_at: start..line_end,
            line: number,
            has_separator,
        });
    }
    out
}

/// What a key or value means: escapes replaced, and lines that go on joined.
pub(crate) fn unescape(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars().peekable();
    let mut high: Option<u16> = None;
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        let Some(next) = chars.next() else { break };
        match next {
            // The line goes on: the break and the indentation after it go.
            '\n' => while chars.next_if(|c| BLANK.contains(c)).is_some() {},
            'u' => {
                let hex: String = (0..4)
                    .filter_map(|_| chars.next_if(char::is_ascii_hexdigit))
                    .collect();
                let Ok(unit) = u16::from_str_radix(&hex, 16) else {
                    out.push_str("\\u");
                    out.push_str(&hex);
                    continue;
                };
                match (high.take(), unit) {
                    (Some(h), 0xDC00..=0xDFFF) => out.extend(char::decode_utf16([h, unit]).flatten()),
                    (_, 0xD800..=0xDBFF) => high = Some(unit),
                    (_, unit) => out.extend(char::from_u32(unit.into())),
                }
            }
            't' => out.push('\t'),
            'n' => out.push('\n'),
            'r' => out.push('\r'),
            'f' => out.push('\u{c}'),
            other => out.push(other),
        }
    }
    out
}

/// Writes a key or a value so that it reads back the same.
fn escape(text: &str, is_key: bool, escapes: bool, upper: bool) -> String {
    let mut out = String::with_capacity(text.len());
    for (i, c) in text.chars().enumerate() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{c}' => out.push_str("\\f"),
            ' ' if is_key || i == 0 => out.push_str("\\ "),
            '=' | ':' if is_key => {
                out.push('\\');
                out.push(c);
            }
            '#' | '!' if is_key && i == 0 => {
                out.push('\\');
                out.push(c);
            }
            c if (escapes && !c.is_ascii()) || (c.is_control() && c != '\u{7f}' && (c as u32) < 0x20) => {
                for unit in c.encode_utf16(&mut [0; 2]) {
                    out.push_str(&if upper {
                        format!("\\u{unit:04X}")
                    } else {
                        format!("\\u{unit:04x}")
                    });
                }
            }
            c => out.push(c),
        }
    }
    out
}

/// How a file writes characters outside of ASCII: as it does already, as
/// the other files do, or else escaped where Java 8 reads them as Latin-1.
fn style(text: &str, entries: &[Entry]) -> Option<bool> {
    let raw = |e: &Entry| text[e.key_at.start..e.value_at.end].to_owned();
    if entries.iter().any(|e| !raw(e).is_ascii()) {
        Some(false)
    } else if entries.iter().any(|e| raw(e).contains("\\u")) {
        Some(true)
    } else {
        None
    }
}

/// Whether the hex digits of the escapes in a file are upper case, as those
/// of Java's `Properties.store` are.
fn upper_hex(text: &str) -> bool {
    let found = text.match_indices("\\u").find_map(|(i, _)| {
        let hex = text.get(i + 2..i + 6)?;
        let letters: Vec<char> = hex.chars().filter(|c| c.is_ascii_alphabetic()).collect();
        (hex.chars().all(|c| c.is_ascii_hexdigit()) && !letters.is_empty())
            .then(|| letters.iter().all(char::is_ascii_uppercase))
    });
    found.unwrap_or(true)
}

struct Loaded {
    locale: String,
    path: PathBuf,
    file: TextFile,
    entries: Vec<Entry>,
}

fn load(path: &Path) -> Result<Option<(String, Vec<Loaded>)>> {
    let Some((name, found)) = files_of(path) else {
        return Ok(None);
    };
    let mut loaded = Vec::new();
    for (locale, path) in found {
        let file = files::read(&path)?;
        let entries = entries(&file.text);
        loaded.push(Loaded {
            locale,
            path,
            file,
            entries,
        });
    }
    Ok(Some((name, loaded)))
}

/// The bundle a file belongs to. `old_java`: the project is for Java 8 or
/// older, whose `ResourceBundle` reads these files as Latin-1.
pub fn read(path: &Path, old_java: bool) -> Result<Option<Bundle>> {
    Ok(load(path)?.map(|(name, loaded)| bundle_of(name, &loaded, old_java)))
}

fn bundle_of(name: String, loaded: &[Loaded], old_java: bool) -> Bundle {
    let styles: Vec<Option<bool>> = loaded.iter().map(|l| style(&l.file.text, &l.entries)).collect();
    // What the other files do counts for one that has nothing to go by.
    let shared = styles
        .iter()
        .flatten()
        .find(|s| !**s)
        .or_else(|| styles.iter().flatten().next())
        .copied();
    let files = loaded
        .iter()
        .zip(&styles)
        .map(|(l, own)| BundleFile {
            path: l.path.to_string_lossy().into_owned(),
            locale: l.locale.clone(),
            escapes: own.or(shared).unwrap_or(old_java),
        })
        .collect();
    let mut keys: Vec<BundleKey> = Vec::new();
    let mut known = std::collections::HashMap::new();
    for (n, l) in loaded.iter().enumerate() {
        for e in &l.entries {
            let at = *known.entry(e.key.clone()).or_insert_with(|| {
                keys.push(BundleKey {
                    key: e.key.clone(),
                    values: vec![None; loaded.len()],
                    lines: vec![None; loaded.len()],
                });
                keys.len() - 1
            });
            // As in Java, the last line with a key counts.
            keys[at].values[n] = Some(e.value.clone());
            keys[at].lines[n] = Some(e.line);
        }
    }
    Bundle { name, files, keys }
}

/// What is done to a bundle.
pub enum Change<'a> {
    /// Sets the value in the file of a locale, or removes the key from it.
    Set {
        key: &'a str,
        locale: &'a str,
        value: Option<&'a str>,
    },
    Rename {
        from: &'a str,
        to: &'a str,
    },
    /// Removes the key from all files.
    Remove {
        key: &'a str,
    },
}

/// Changes the files of a bundle and returns it as it is then.
pub fn change(path: &Path, what: Change, old_java: bool) -> Result<Bundle> {
    let (name, mut loaded) =
        load(path)?.ok_or_else(|| HostError::invalid("the file is not part of a resource bundle"))?;
    let bundle = bundle_of(name.clone(), &loaded, old_java);
    if let Change::Rename { to, .. } = &what
        && bundle.keys.iter().any(|k| k.key == *to)
    {
        return Err(HostError::invalid(format!("the key {to} is there already")));
    }
    let order: Vec<&str> = bundle.keys.iter().map(|k| k.key.as_str()).collect();
    for (n, l) in loaded.iter_mut().enumerate() {
        let escapes = bundle.files[n].escapes;
        let text = &l.file.text;
        let changed = match &what {
            Change::Set { key, locale, value } if *locale == l.locale => {
                Some(set(text, &l.entries, &order, key, *value, escapes))
            }
            Change::Set { .. } => None,
            Change::Rename { from, to } => {
                let upper = upper_hex(text);
                let mut out = text.clone();
                // From the end, so that the offsets before stay right.
                for e in l.entries.iter().rev().filter(|e| e.key == *from) {
                    out.replace_range(e.key_at.clone(), &escape(to, true, escapes, upper));
                }
                (out != *text).then_some(out)
            }
            Change::Remove { key } => {
                let mut out = text.clone();
                for e in l.entries.iter().rev().filter(|e| e.key == *key) {
                    out.replace_range(e.line_at.clone(), "");
                }
                (out != *text).then_some(out)
            }
        };
        if let Some(new) = changed.filter(|new| new != text) {
            files::write(
                &l.path,
                &new,
                &l.file.encoding,
                l.file.line_ends,
                Some(&l.file.version),
            )?;
            l.entries = entries(&new);
            l.file.text = new;
        }
    }
    Ok(bundle_of(name, &loaded, old_java))
}

/// The text with a value set, added where the keys around it are, or removed.
fn set(
    text: &str,
    entries: &[Entry],
    order: &[&str],
    key: &str,
    value: Option<&str>,
    escapes: bool,
) -> String {
    let upper = upper_hex(text);
    let mut out = text.to_owned();
    let existing: Vec<&Entry> = entries.iter().filter(|e| e.key == key).collect();
    let Some(value) = value else {
        for e in existing.iter().rev() {
            out.replace_range(e.line_at.clone(), "");
        }
        return out;
    };
    let written = escape(value, false, escapes, upper);
    if let Some(last) = existing.last() {
        if last.has_separator {
            out.replace_range(last.value_at.clone(), &written);
        } else {
            out.replace_range(last.value_at.clone(), &format!("={written}"));
        }
        return out;
    }
    let line = format!("{}={written}\n", escape(key, true, escapes, upper));
    // After the key that comes before it in the bundle, or else before the
    // one that comes after it.
    let at = order.iter().position(|k| *k == key).unwrap_or(order.len());
    let place = |k: &&str| entries.iter().rfind(|e| e.key == *k);
    let before = order[..at].iter().rev().find_map(place).map(|e| e.line_at.end);
    let after = || {
        order
            .get(at + 1..)
            .unwrap_or_default()
            .iter()
            .find_map(place)
            .map(|e| e.line_at.start)
    };
    match before.or_else(after) {
        Some(offset) if offset > 0 && !out[..offset].ends_with('\n') => {
            out.insert_str(offset, &format!("\n{}", line.trim_end()))
        }
        Some(offset) => out.insert_str(offset, &line),
        None => {
            if !out.is_empty() && !out.ends_with('\n') {
                out.push('\n');
            }
            out.push_str(&line);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn values_read_as_java_reads_them() {
        let text = "# 注释\n! also\ngreeting = Hello, \\u4E16\\u754C!\nmultiline=one \\\n    two\nkey\\ with\\:colon : v\nempty=\nbare\ntab\\tkey\\=x\ttabbed\nsmile=\\uD83D\\uDE00\npath=C:\\\\temp\n";
        let all = entries(text);
        let pairs: Vec<(&str, &str)> = all.iter().map(|e| (e.key.as_str(), e.value.as_str())).collect();
        assert_eq!(
            pairs,
            [
                ("greeting", "Hello, 世界!"),
                ("multiline", "one two"),
                ("key with:colon", "v"),
                ("empty", ""),
                ("bare", ""),
                ("tab\tkey=x", "tabbed"),
                ("smile", "😀"),
                ("path", "C:\\temp"),
            ]
        );
        assert_eq!(all[1].line, 3);
        assert_eq!(&text[all[1].line_at.clone()], "multiline=one \\\n    two\n");
    }

    #[test]
    fn what_is_written_reads_back_the_same() {
        for value in [
            " leading space",
            "a\\b",
            "line\nbreak\ttab",
            "中文 😀",
            "=:#!",
            "",
        ] {
            for escapes in [true, false] {
                let text = format!(
                    "{}={}\n",
                    escape("k ey=", true, escapes, true),
                    escape(value, false, escapes, true)
                );
                let read = entries(&text);
                assert_eq!(
                    (read[0].key.as_str(), read[0].value.as_str()),
                    ("k ey=", value),
                    "{text}"
                );
                assert!(!escapes || text.is_ascii(), "{text}");
            }
        }
        assert_eq!(escape("中", false, true, false), "\\u4e2d");
    }

    #[test]
    fn names_of_bundles() {
        assert_eq!(
            splits("messages_zh_CN.properties"),
            [("messages", "zh_CN"), ("messages_zh_CN", "")]
        );
        assert_eq!(splits("my_app.properties"), [("my_app", "")]);
        assert!(is_locale("zh_Hans_CN") && is_locale("es_419") && is_locale("en") && is_locale("fil_PH"));
        assert!(!is_locale("messages") && !is_locale("CN") && !is_locale("zh_cn") && !is_locale("dev"));
    }

    fn bundle_dir(files: &[(&str, &str)]) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        for (name, text) in files {
            fs::write(dir.path().join(name), text).unwrap();
        }
        dir
    }

    #[test]
    fn files_with_the_same_name_are_one_bundle() {
        let dir = bundle_dir(&[
            ("messages.properties", "hello=Hello\nbye=Bye\n"),
            ("messages_zh_CN.properties", "hello=你好\n"),
            ("messages_en.properties", "hello=Hello\nonly.here=x\n"),
            ("my_app.properties", "a=1\n"),
            ("application.properties", "server.port=8080\n"),
        ]);
        let bundle = read(&dir.path().join("messages_en.properties"), false)
            .unwrap()
            .unwrap();
        assert_eq!(bundle.name, "messages");
        let locales: Vec<&str> = bundle.files.iter().map(|f| f.locale.as_str()).collect();
        assert_eq!(locales, ["", "en", "zh_CN"]);
        let keys: Vec<(&str, Vec<Option<&str>>)> = bundle
            .keys
            .iter()
            .map(|k| (k.key.as_str(), k.values.iter().map(Option::as_deref).collect()))
            .collect();
        assert_eq!(
            keys,
            [
                ("hello", vec![Some("Hello"), Some("Hello"), Some("你好")]),
                ("bye", vec![Some("Bye"), None, None]),
                ("only.here", vec![None, Some("x"), None]),
            ]
        );
        // Raw Chinese in one file: the others write it raw as well.
        assert!(bundle.files.iter().all(|f| !f.escapes));
        assert_eq!(read(&dir.path().join("my_app.properties"), false).unwrap(), None);
        assert_eq!(
            read(&dir.path().join("application.properties"), false).unwrap(),
            None
        );
    }

    #[test]
    fn changes_keep_the_rest_of_the_file() {
        let dir = bundle_dir(&[
            (
                "messages.properties",
                "# Shop\r\nhello=Hello\r\nbye : Bye\r\nthanks=Thanks\r\n",
            ),
            (
                "messages_zh.properties",
                "# 商店\nhello=\\u4F60\\u597D\nthanks=\\u8C22\\u8C22",
            ),
        ]);
        let zh = dir.path().join("messages_zh.properties");
        let read_zh = || fs::read_to_string(&zh).unwrap();

        // Added between the keys around it, escaped as the file does it.
        let set = |key, value| Change::Set {
            key,
            locale: "zh",
            value,
        };
        let bundle = change(&zh, set("bye", Some("再见")), false).unwrap();
        assert_eq!(
            read_zh(),
            "# 商店\nhello=\\u4F60\\u597D\nbye=\\u518D\\u89C1\nthanks=\\u8C22\\u8C22"
        );
        assert_eq!(
            bundle.keys[1].values,
            [Some("Bye".to_owned()), Some("再见".to_owned())]
        );

        // Changed where it is; the separator stays.
        change(&zh, set("thanks", Some("多谢 ")), false).unwrap();
        assert!(read_zh().ends_with("thanks=\\u591A\\u8C22 "));
        let base = dir.path().join("messages.properties");
        change(
            &base,
            Change::Set {
                key: "bye",
                locale: "",
                value: Some("See you"),
            },
            false,
        )
        .unwrap();
        assert_eq!(
            fs::read_to_string(&base).unwrap(),
            "# Shop\r\nhello=Hello\r\nbye : See you\r\nthanks=Thanks\r\n"
        );

        // A new name in all files, then gone from all.
        change(
            &zh,
            Change::Rename {
                from: "hello",
                to: "greeting",
            },
            false,
        )
        .unwrap();
        assert!(read_zh().contains("\ngreeting=\\u4F60"));
        assert!(
            fs::read_to_string(&base)
                .unwrap()
                .contains("\ngreeting=Hello\r\n")
        );
        assert!(
            change(
                &zh,
                Change::Rename {
                    from: "bye",
                    to: "thanks"
                },
                false
            )
            .is_err()
        );
        let bundle = change(&zh, Change::Remove { key: "greeting" }, false).unwrap();
        assert_eq!(read_zh(), "# 商店\nbye=\\u518D\\u89C1\nthanks=\\u591A\\u8C22 ");
        assert_eq!(
            bundle.keys.iter().map(|k| k.key.as_str()).collect::<Vec<_>>(),
            ["bye", "thanks"]
        );

        // Removed from one file only.
        change(&zh, set("bye", None), false).unwrap();
        assert_eq!(read_zh(), "# 商店\nthanks=\\u591A\\u8C22 ");
    }

    #[test]
    fn plain_files_escape_for_old_java_only() {
        let dir = bundle_dir(&[("m.properties", "a=x\n"), ("m_de.properties", "a=y\n")]);
        let path = dir.path().join("m_de.properties");
        assert!(
            read(&path, true)
                .unwrap()
                .unwrap()
                .files
                .iter()
                .all(|f| f.escapes)
        );
        assert!(
            read(&path, false)
                .unwrap()
                .unwrap()
                .files
                .iter()
                .all(|f| !f.escapes)
        );
        change(
            &path,
            Change::Set {
                key: "b",
                locale: "de",
                value: Some("Grüße"),
            },
            false,
        )
        .unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "a=y\nb=Grüße\n");
    }
}
