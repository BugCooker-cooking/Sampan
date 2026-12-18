//! Turns values into something a person can read and unfold.

use crate::eval::{Evaluator, FrameView, find_field, format_double, format_float, simple_name, unwrapped};
use crate::vm::{ARRAY, Field, Type, modifier, split_signature, type_name};
use crate::wire::{ObjectId, TypeId, Value, tag};
use crate::{Error, Result, Trouble, TroubleCode};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use ts_rs::TS;

/// More of a text is only shown on request.
const MAX_TEXT: usize = 400;
/// Elements that are listed at once.
pub const PAGE: u32 = 100;
/// Elements of an array that fit into one line.
const PREVIEW: i32 = 12;

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Variable {
    pub name: String,
    pub role: Role,
    pub kind: ValueKind,
    /// The simple name of the type the value really has.
    pub type_name: String,
    pub text: String,
    /// There is more text than this.
    pub cut: bool,
    pub children: Option<Children>,
    /// The object, to tell equal objects from the same one. 0 for others.
    #[ts(type = "number")]
    pub object: u64,
    /// Why there is no value, or no text for it.
    pub trouble: Option<Trouble>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum Role {
    This,
    Parameter,
    Local,
    Field,
    /// A static field.
    Static,
    /// The static fields of a class, to be unfolded.
    Statics,
    /// An element of an array or a collection.
    Element,
    /// The value for a key of a map.
    Entry,
    /// The fields of an object that shows its elements at first.
    Inside,
    /// The elements after those that are listed.
    More,
    /// What an expression results in.
    Result,
    /// The exception that stopped the program.
    Exception,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum ValueKind {
    Void,
    Null,
    Boolean,
    Number,
    Text,
    Enum,
    Array,
    Object,
    /// Not a value of its own: a group or an error.
    None,
}

/// What can be unfolded, for asking later.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Children {
    pub of: Part,
    /// An object, or a type for static fields.
    #[ts(type = "number")]
    pub id: u64,
    pub from: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum Part {
    /// The elements of collections, the fields of everything else.
    Best,
    Fields,
    Statics,
}

impl Variable {
    /// For a sentence: the text, or the type if there is none.
    pub fn brief(self) -> String {
        if self.text.is_empty() {
            self.type_name
        } else {
            self.text
        }
    }
}

pub struct Display<'a> {
    pub eval: Evaluator<'a>,
    /// Asking every object for its text may take long. After this moment, the
    /// rest is shown without.
    pub until: Instant,
    /// Set when the user does not want to wait for it.
    pub hurry: &'a AtomicBool,
}

impl Display<'_> {
    fn may_run(&self) -> bool {
        self.eval.runner.is_some() && Instant::now() < self.until && !self.hurry.load(Ordering::Relaxed)
    }

    fn empty(name: &str, role: Role) -> Variable {
        Variable {
            name: name.to_owned(),
            role,
            kind: ValueKind::None,
            type_name: String::new(),
            text: String::new(),
            cut: false,
            children: None,
            object: 0,
            trouble: None,
        }
    }

    pub fn failed(name: &str, role: Role, trouble: Trouble) -> Variable {
        Variable {
            trouble: Some(trouble),
            ..Self::empty(name, role)
        }
    }

    /// Everything that is visible in a frame.
    pub fn frame(&self, frame: &FrameView, exception: Option<Value>) -> Result<Vec<Variable>> {
        let vm = self.eval.vm;
        let mut out = Vec::new();
        if let Some(exception) = exception {
            out.push(self.variable("", Role::Exception, exception));
        }
        // Read before anything runs, while the values are those of the stop.
        let locals: Vec<_> = frame.locals.iter().collect();
        let values = frame.values(vm, &locals)?;
        match frame.this {
            Some(this) => out.push(self.variable("this", Role::This, Value::Object(tag::OBJECT, this))),
            None => {
                let fields = vm.fields(&frame.class)?;
                if fields.iter().any(|f| f.is_static() && is_interesting(f)) {
                    out.push(self.statics(&frame.class));
                }
            }
        }
        for (local, value) in locals.iter().zip(values) {
            let role = if local.parameter {
                Role::Parameter
            } else {
                Role::Local
            };
            out.push(self.variable(&local.name, role, value));
        }
        Ok(out)
    }

    fn statics(&self, class: &Type) -> Variable {
        Variable {
            type_name: simple_name(&class.name).to_owned(),
            children: Some(Children {
                of: Part::Statics,
                id: class.id.0,
                from: 0,
            }),
            ..Self::empty("", Role::Statics)
        }
    }

    pub fn variable(&self, name: &str, role: Role, value: Value) -> Variable {
        match self.describe(value) {
            Ok(variable) => Variable {
                name: name.to_owned(),
                role,
                ..variable
            },
            Err(e) => Self::failed(name, role, e.into_trouble()),
        }
    }

    fn describe(&self, value: Value) -> Result<Variable> {
        let plain = |kind: ValueKind, type_name: &str, text: String| Variable {
            kind,
            type_name: type_name.to_owned(),
            text,
            ..Self::empty("", Role::Result)
        };
        Ok(match value {
            Value::Void => plain(ValueKind::Void, "void", String::new()),
            Value::Boolean(v) => plain(ValueKind::Boolean, "boolean", v.to_string()),
            Value::Char(v) => plain(ValueKind::Text, "char", quoted_char(v)),
            Value::Byte(v) => plain(ValueKind::Number, "byte", v.to_string()),
            Value::Short(v) => plain(ValueKind::Number, "short", v.to_string()),
            Value::Int(v) => plain(ValueKind::Number, "int", v.to_string()),
            Value::Long(v) => plain(ValueKind::Number, "long", v.to_string()),
            Value::Float(v) => plain(ValueKind::Number, "float", format_float(v)),
            Value::Double(v) => plain(ValueKind::Number, "double", format_double(v)),
            Value::Object(_, id) if id.is_null() => plain(ValueKind::Null, "", "null".to_owned()),
            Value::Object(..) => self.object(value)?,
        })
    }

    fn object(&self, value: Value) -> Result<Variable> {
        let vm = self.eval.vm;
        let id = value.object().ok_or(Error::Malformed)?;
        let ty = vm.class_of(id)?;
        let children = |of| {
            Some(Children {
                of,
                id: id.0,
                from: 0,
            })
        };
        let mut out = Variable {
            kind: ValueKind::Object,
            type_name: simple_name(&ty.name).to_owned(),
            children: children(Part::Best),
            object: id.0,
            ..Self::empty("", Role::Result)
        };
        if value.tag() == tag::STRING {
            let text = vm.text(id)?;
            let (short, cut) = shorten(&text);
            out.kind = ValueKind::Text;
            out.text = quoted(short);
            out.cut = cut;
            out.children = None;
            return Ok(out);
        }
        if ty.kind == ARRAY {
            return self.array(out, id, &ty);
        }
        if unwrapped(&ty.name).is_some() {
            let inner = self.describe(self.eval.unbox(value)?)?;
            return Ok(Variable {
                type_name: out.type_name,
                object: out.object,
                ..inner
            });
        }
        if value.tag() == tag::CLASS_OBJECT {
            out.text = type_name(&vm.type_of(vm.reflected(id)?)?.signature);
            return Ok(out);
        }
        if value.tag() == tag::THREAD {
            out.text = quoted(&vm.thread_name(id)?);
            return Ok(out);
        }
        let lineage = vm.lineage(&ty)?;
        let is = |name: &str| lineage.iter().any(|t| t.name == name);
        if is("java.lang.Enum") {
            let (_, field) = find_field(vm, &ty, "name")?.ok_or(Error::Malformed)?;
            if let Some(name) = vm.get_fields(id, &[field.id])?[0].object() {
                out.kind = ValueKind::Enum;
                out.text = vm.text(name)?;
            }
            // A constant with a body of its own has a class of its own.
            if let Some(declared) = lineage.iter().rev().find(|t| {
                t.name != "java.lang.Enum" && {
                    lineage.iter().any(|above| above.name == "java.lang.Enum")
                        && t.kind == crate::vm::CLASS
                        && t.name != "java.lang.Object"
                }
            }) {
                out.type_name = simple_name(&declared.name).to_owned();
            }
            return Ok(out);
        }
        if is("java.util.Collection") || is("java.util.Map") {
            if let Some(Value::Int(size)) = self.size(id, &ty)? {
                out.text = format!("size = {size}");
                if size == 0 {
                    out.children = None;
                }
            } else {
                // Nothing can run, so the elements cannot be asked for.
                out.children = children(Part::Fields);
            }
            return Ok(out);
        }
        if self.may_run() && has_own_text(&self.eval, &lineage)? {
            match self.eval.to_text(value) {
                Ok(text) => {
                    let (short, cut) = shorten(&text);
                    out.text = short.to_owned();
                    out.cut = cut;
                }
                Err(e) => out.trouble = Some(self.explain(e)),
            }
        }
        Ok(out)
    }

    fn explain(&self, e: Error) -> Trouble {
        let result: Result<()> = Err(e);
        let error = match self.eval.runner {
            Some(runner) => runner.explain(result),
            None => result,
        };
        error.map_or_else(Error::into_trouble, |()| Trouble {
            code: TroubleCode::Internal,
            what: String::new(),
        })
    }

    fn size(&self, id: ObjectId, ty: &Arc<Type>) -> Result<Option<Value>> {
        if self.may_run() {
            return match self.eval.call_method(id, "size", &[]) {
                Ok(size) => Ok(Some(size)),
                // A lazy collection whose connection is gone, for example.
                Err(Error::Thrown(_)) => Ok(None),
                Err(e) => Err(e),
            };
        }
        // Most collections of the JDK keep it in a field.
        match find_field(self.eval.vm, ty, "size")? {
            Some((_, field)) => Ok(self.eval.vm.get_fields(id, &[field.id])?.first().copied()),
            None => Ok(None),
        }
    }

    fn array(&self, mut out: Variable, id: ObjectId, ty: &Type) -> Result<Variable> {
        let vm = self.eval.vm;
        let length = vm.array_length(id)?;
        let element = type_name(ty.signature.strip_prefix('[').unwrap_or(""));
        let brackets = element.find('[').unwrap_or(element.len());
        let (name, inner) = element.split_at(brackets);
        out.kind = ValueKind::Array;
        out.type_name = format!("{}[{length}]{inner}", simple_name(name));
        if length == 0 {
            out.children = None;
        }
        let primitive = ty.signature.len() == 2;
        if primitive || ty.signature == "[Ljava/lang/String;" {
            let values = vm.array_values(id, 0, length.min(PREVIEW))?;
            let mut shown: Vec<String> = Vec::with_capacity(values.len());
            for value in values {
                let text = self.describe(value)?.text;
                let (short, cut) = shorten_to(&text, 40);
                shown.push(if cut {
                    format!("{short}…")
                } else {
                    short.to_owned()
                });
            }
            if length > PREVIEW {
                shown.push("…".to_owned());
            }
            out.text = format!("[{}]", shown.join(", "));
        }
        Ok(out)
    }

    // ---- unfolding ------------------------------------------------------------

    pub fn unfold(&self, what: Children) -> Result<Vec<Variable>> {
        let vm = self.eval.vm;
        if what.of == Part::Statics {
            let ty = vm.type_of(TypeId(what.id))?;
            let fields: Vec<Field> = vm
                .fields(&ty)?
                .iter()
                .filter(|f| f.is_static() && is_interesting(f))
                .cloned()
                .collect();
            let values = vm.get_static(ty.id, &fields.iter().map(|f| f.id).collect::<Vec<_>>())?;
            let list = fields.iter().zip(values);
            return Ok(list
                .map(|(f, v)| self.variable(&f.name, Role::Static, v))
                .collect());
        }
        let id = ObjectId(what.id);
        let ty = vm.class_of(id)?;
        if ty.kind == ARRAY {
            return self.elements(id, what);
        }
        if what.of == Part::Best && self.eval.runner.is_some() {
            let lineage = vm.lineage(&ty)?;
            let is = |name: &str| lineage.iter().any(|t| t.name == name);
            let elements = if is("java.util.Collection") {
                Some(self.eval.call_method(id, "toArray", &[])?)
            } else if is("java.util.Map") {
                let entries = self.eval.call_method(id, "entrySet", &[])?;
                let entries = entries.object().ok_or(Error::Malformed)?;
                Some(self.eval.call_method(entries, "toArray", &[])?)
            } else {
                None
            };
            if let Some(array) = elements.and_then(|e| e.object()) {
                let mut list = if is("java.util.Map") {
                    self.entries(array, what)?
                } else {
                    self.elements(array, what)?
                };
                if what.from == 0 {
                    list.push(Variable {
                        children: Some(Children {
                            of: Part::Fields,
                            ..what
                        }),
                        ..Self::empty("", Role::Inside)
                    });
                }
                // The rest is asked for at the collection, not at the copy.
                for more in list.iter_mut().filter(|v| v.role == Role::More) {
                    if let Some(children) = &mut more.children {
                        children.id = what.id;
                    }
                }
                return Ok(list);
            }
        }
        self.fields(id, &ty)
    }

    fn fields(&self, id: ObjectId, ty: &Arc<Type>) -> Result<Vec<Variable>> {
        let vm = self.eval.vm;
        let mut fields: Vec<Field> = Vec::new();
        for class in vm.lineage(ty)? {
            let own = vm.fields(&class)?;
            fields.extend(
                own.iter()
                    .filter(|f| !f.is_static() && is_interesting(f))
                    .cloned(),
            );
        }
        let values = vm.get_fields(id, &fields.iter().map(|f| f.id).collect::<Vec<_>>())?;
        let list = fields.iter().zip(values);
        Ok(list
            .map(|(f, v)| self.variable(&f.name, Role::Field, v))
            .collect())
    }

    fn elements(&self, array: ObjectId, what: Children) -> Result<Vec<Variable>> {
        let length = self.eval.vm.array_length(array)? as u32;
        let count = length.saturating_sub(what.from).min(PAGE);
        let values = self.eval.vm.array_values(array, what.from as i32, count as i32)?;
        let mut list: Vec<Variable> = values
            .into_iter()
            .enumerate()
            .map(|(i, v)| self.variable(&(what.from as usize + i).to_string(), Role::Element, v))
            .collect();
        list.extend(more(array, what, length));
        Ok(list)
    }

    fn entries(&self, array: ObjectId, what: Children) -> Result<Vec<Variable>> {
        let length = self.eval.vm.array_length(array)? as u32;
        let count = length.saturating_sub(what.from).min(PAGE);
        let entries = self.eval.vm.array_values(array, what.from as i32, count as i32)?;
        let mut list = Vec::with_capacity(entries.len());
        for entry in entries.iter().filter_map(Value::object) {
            let key = self.eval.call_method(entry, "getKey", &[])?;
            let value = self.eval.call_method(entry, "getValue", &[])?;
            let key = self.describe(key)?;
            let name = if key.text.is_empty() {
                key.type_name
            } else {
                key.text
            };
            list.push(self.variable(&name, Role::Entry, value));
        }
        list.extend(more(array, what, length));
        Ok(list)
    }
}

/// An entry for the elements that are not listed yet. Its text is their number.
fn more(array: ObjectId, what: Children, length: u32) -> Option<Variable> {
    let next = what.from + PAGE;
    (next < length).then(|| Variable {
        text: (length - next).to_string(),
        children: Some(Children {
            id: array.0,
            from: next,
            ..what
        }),
        ..Display::empty("", Role::More)
    })
}

/// Fields the compiler or a tool has added say nothing about the program. What
/// a lambda or an inner class has captured does.
fn is_interesting(field: &Field) -> bool {
    field.flags & modifier::SYNTHETIC == 0
        || field.name.starts_with("val$")
        || field.name.starts_with("this$")
}

/// `toString()` of `Object` only repeats the class.
fn has_own_text(eval: &Evaluator, lineage: &[Arc<Type>]) -> Result<bool> {
    for ty in lineage.iter().filter(|t| t.kind == crate::vm::CLASS) {
        let methods = eval.vm.methods(ty)?;
        let own = methods
            .iter()
            .any(|m| m.name == "toString" && split_signature(&m.signature).0.is_empty());
        if own {
            return Ok(ty.name != "java.lang.Object");
        }
    }
    Ok(false)
}

fn shorten(text: &str) -> (&str, bool) {
    shorten_to(text, MAX_TEXT)
}

fn shorten_to(text: &str, limit: usize) -> (&str, bool) {
    match text.char_indices().nth(limit) {
        Some((end, _)) => (&text[..end], true),
        None => (text, false),
    }
}

/// As it would be written in Java, so that it fits into one line.
pub fn quoted(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for c in text.chars() {
        escape(c, '"', &mut out);
    }
    out.push('"');
    out
}

fn quoted_char(unit: u16) -> String {
    let mut out = String::from("'");
    match char::from_u32(unit.into()) {
        Some(c) => escape(c, '\'', &mut out),
        None => out.push_str(&format!("\\u{unit:04x}")),
    }
    out.push('\'');
    out
}

fn escape(c: char, quote: char, out: &mut String) {
    match c {
        '\n' => out.push_str("\\n"),
        '\r' => out.push_str("\\r"),
        '\t' => out.push_str("\\t"),
        '\\' => out.push_str("\\\\"),
        c if c == quote => {
            out.push('\\');
            out.push(c);
        }
        c if c.is_control() => out.push_str(&format!("\\u{:04x}", c as u32)),
        c => out.push(c),
    }
}

/// How long the text of one object may take.
pub const TEXT_PATIENCE: Duration = Duration::from_secs(2);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_fits_into_one_line() {
        assert_eq!(quoted("a\n\"b\"\\\u{1}船"), r#""a\n\"b\"\\\u0001船""#);
        assert_eq!(quoted_char(b'\''.into()), r"'\''");
        assert_eq!(quoted_char(0xd83d), r"'\ud83d'");
        assert_eq!(shorten_to("舢板船", 2), ("舢板", true));
        assert_eq!(shorten_to("舢板", 2), ("舢板", false));
    }
}
