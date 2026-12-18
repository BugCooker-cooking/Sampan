//! Works out Java expressions in a frame of a program that stands still.
//!
//! Types are those the values really have. This is more than the compiler
//! knows, so a cast is never needed, and access modifiers do not matter.

use crate::vm::{
    ARRAY, Field, LocalVariable, Method, Target, Type, Vm, modifier, signature_of, split_signature,
};
use crate::wire::{ObjectId, TypeId, Value, tag};
use crate::{Error, Result, TroubleCode};
use parking_lot::Mutex;
use sampan_java::syntax::{self, child_of_kind, children, text_of};
use std::cmp::Ordering;
use std::sync::Arc;
use std::time::Duration;
use tree_sitter::Node;

/// Knows what names mean in the file a frame belongs to.
pub trait Names {
    /// The types a simple or qualified name can stand for, best first, with
    /// dots between all parts.
    fn types(&self, name: &str) -> Vec<String>;

    /// Types from which a static member with this name is imported.
    fn static_imports(&self, member: &str) -> Vec<String>;
}

fn trouble<T>(code: TroubleCode, what: impl Into<String>) -> Result<T> {
    Err(Error::trouble(code, what))
}

// ---- running code ------------------------------------------------------------

/// Objects that only the debugger holds on to. They are kept until the program
/// goes on.
#[derive(Default)]
pub struct Pins(Mutex<Vec<ObjectId>>);

impl Pins {
    fn add(&self, vm: &Vm, value: Value) {
        if let Some(object) = value.object()
            && vm.pin(object, true).is_ok()
        {
            self.0.lock().push(object);
        }
    }

    pub fn release(&self, vm: &Vm) {
        for object in self.0.lock().drain(..) {
            let _ = vm.pin(object, false);
        }
    }
}

/// Runs methods in a thread that an event has stopped.
pub struct Runner<'a> {
    pub vm: &'a Vm,
    pub thread: ObjectId,
    pins: &'a Pins,
    pub patience: Duration,
    /// The thread can be held by several suspensions, but a method only runs
    /// if there is just one. The others are taken back in the meantime.
    lifted: i32,
}

impl<'a> Runner<'a> {
    pub fn new(vm: &'a Vm, thread: ObjectId, pins: &'a Pins, patience: Duration) -> Result<Self> {
        let count = vm.suspend_count(thread)?;
        let mut runner = Runner {
            vm,
            thread,
            pins,
            patience,
            lifted: 0,
        };
        while runner.lifted < count - 1 {
            vm.resume_thread(thread)?;
            runner.lifted += 1;
        }
        Ok(runner)
    }

    pub fn call(&self, class: &Type, method: &Method, target: Target, args: &[Value]) -> Result<Value> {
        let result = self
            .vm
            .invoke(self.thread, class, method.id, target, args, self.patience)
            .inspect_err(|e| {
                if let Error::Thrown(exception) = e {
                    self.keep(Value::Object(tag::OBJECT, *exception));
                }
            })?;
        self.keep(result);
        Ok(result)
    }

    fn keep(&self, value: Value) {
        self.pins.add(self.vm, value);
    }

    pub fn string(&self, text: &str) -> Result<Value> {
        let value = self.vm.new_string(text)?;
        self.keep(value);
        Ok(value)
    }

    /// Finds a class of the JDK, and loads it if nobody has needed it yet.
    pub fn known(&self, name: &str) -> Result<Arc<Type>> {
        if let Some(ty) = self.vm.loaded(&signature_of(name))?.into_iter().next() {
            return Ok(ty);
        }
        let class = self.call_known(
            "java.lang.Class",
            "forName",
            "(Ljava/lang/String;)Ljava/lang/Class;",
            Target::Static,
            &[self.string(name)?],
        )?;
        let id = self.vm.reflected(class.object().ok_or(Error::Malformed)?)?;
        self.vm.type_of(id)
    }

    /// Calls a method of a class of the JDK that is known to be there.
    pub fn call_known(
        &self,
        class: &str,
        name: &str,
        signature: &str,
        target: Target,
        args: &[Value],
    ) -> Result<Value> {
        let missing = || Error::trouble(TroubleCode::NoMethod, format!("{class}.{name}"));
        let ty = self
            .vm
            .loaded(&signature_of(class))?
            .into_iter()
            .next()
            .ok_or_else(missing)?;
        let method = self
            .vm
            .methods(&ty)?
            .iter()
            .find(|m| m.name == name && m.signature == signature)
            .cloned();
        self.call(&ty, &method.ok_or_else(missing)?, target, args)
    }

    pub fn new_array(&self, ty: TypeId, values: &[Value]) -> Result<Value> {
        let array = self.vm.new_array(ty, values.len() as i32)?;
        self.keep(array);
        if let Some(id) = array.object().filter(|_| !values.is_empty()) {
            self.vm.set_array(id, 0, values)?;
        }
        Ok(array)
    }

    pub fn bytes(&self, bytes: &[u8]) -> Result<Value> {
        let ty = self.vm.loaded("[B")?.into_iter().next();
        let values: Vec<Value> = bytes.iter().map(|b| Value::Byte(*b as i8)).collect();
        self.new_array(ty.ok_or(Error::Malformed)?.id, &values)
    }

    /// Finds an array type, which need not be loaded yet.
    pub fn array_type(&self, element: &Type) -> Result<Arc<Type>> {
        let signature = format!("[{}", element.signature);
        let loader = self.vm.class_loader(element.id)?;
        for ty in self.vm.loaded(&signature)? {
            if self.vm.class_loader(ty.id)? == loader {
                return Ok(ty);
            }
        }
        let empty = self.call_known(
            "java.lang.reflect.Array",
            "newInstance",
            "(Ljava/lang/Class;I)Ljava/lang/Object;",
            Target::Static,
            &[self.vm.class_object(element.id)?, Value::Int(0)],
        )?;
        self.vm.class_of(empty.object().ok_or(Error::Malformed)?)
    }

    /// `java.lang.IllegalStateException: Closed` without the package.
    pub fn describe(&self, exception: ObjectId) -> Result<String> {
        let ty = self.vm.class_of(exception)?;
        let name = simple_name(&ty.name).to_owned();
        let message = match find_field(self.vm, &ty, "detailMessage")? {
            Some((_, field)) => self.vm.get_fields(exception, &[field.id])?[0],
            None => Value::NULL,
        };
        Ok(match message.object() {
            Some(text) => format!("{name}: {}", self.vm.text(text)?),
            None => name,
        })
    }

    /// Replaces an exception by its description.
    pub fn explain<T>(&self, result: Result<T>) -> Result<T> {
        result.map_err(|e| match e {
            Error::Thrown(exception) => {
                let text = self.describe(exception).unwrap_or_default();
                Error::trouble(TroubleCode::Thrown, text)
            }
            other => other,
        })
    }
}

impl Drop for Runner<'_> {
    fn drop(&mut self) {
        for _ in 0..self.lifted {
            let _ = self.vm.suspend_thread(self.thread);
        }
    }
}

// ---- what a frame sees --------------------------------------------------------

pub struct FrameView {
    pub thread: ObjectId,
    /// Counted from the innermost frame.
    pub index: i32,
    pub class: Arc<Type>,
    pub method: Method,
    pub this: Option<ObjectId>,
    /// The variables that have a value here, parameters first.
    pub locals: Vec<LocalVariable>,
}

impl FrameView {
    pub fn load(vm: &Vm, thread: ObjectId, index: i32) -> Result<Self> {
        let frame = vm
            .frames(thread, index, 1)?
            .into_iter()
            .next()
            .ok_or(Error::Refused(30))?;
        let class = vm.type_of(frame.at.class)?;
        let method = vm.method(&class, frame.at.method)?.unwrap_or(Method {
            // The code was replaced while it was running.
            id: frame.at.method,
            name: String::new(),
            signature: "()V".into(),
            flags: modifier::STATIC,
        });
        let this = if method.is_static() || method.flags & modifier::NATIVE != 0 {
            None
        } else {
            vm.this(thread, frame.id)?
        };
        let code = vm.code(class.id, method.id)?;
        let mut locals: Vec<_> = code
            .locals
            .iter()
            .filter(|l| l.name != "this" && l.is_visible_at(frame.at.index))
            .cloned()
            .collect();
        locals.sort_by_key(|l| (!l.parameter, l.slot));
        Ok(FrameView {
            thread,
            index,
            class,
            method,
            this,
            locals,
        })
    }

    /// Frames get a new ID whenever the thread has run something.
    fn id(&self, vm: &Vm) -> Result<crate::wire::FrameId> {
        let frame = vm.frames(self.thread, self.index, 1)?.into_iter().next();
        Ok(frame.ok_or(Error::Refused(30))?.id)
    }

    pub fn values(&self, vm: &Vm, locals: &[&LocalVariable]) -> Result<Vec<Value>> {
        vm.get_locals(self.thread, self.id(vm)?, locals)
    }
}

// ---- types and members -----------------------------------------------------------

pub fn simple_name(name: &str) -> &str {
    let short = name.rsplit('.').next().unwrap_or(name);
    // `Outer$Inner` is `Inner`, but `Outer$1` has no name of its own.
    match short.rsplit_once('$') {
        Some((_, inner)) if inner.starts_with(|c: char| c.is_alphabetic()) => inner,
        _ => short,
    }
}

/// Looks for a field in a type and everything above it.
pub fn find_field(vm: &Vm, ty: &Arc<Type>, name: &str) -> Result<Option<(Arc<Type>, Field)>> {
    for owner in vm.lineage(ty)? {
        if let Some(field) = vm.fields(&owner)?.iter().find(|f| f.name == name) {
            return Ok(Some((owner, field.clone())));
        }
    }
    Ok(None)
}

const WRAPPERS: [(&str, u8); 8] = [
    ("java.lang.Integer", tag::INT),
    ("java.lang.Long", tag::LONG),
    ("java.lang.Boolean", tag::BOOLEAN),
    ("java.lang.Double", tag::DOUBLE),
    ("java.lang.Character", tag::CHAR),
    ("java.lang.Float", tag::FLOAT),
    ("java.lang.Short", tag::SHORT),
    ("java.lang.Byte", tag::BYTE),
];

/// The primitive type a class such as `java.lang.Integer` is made for.
pub fn unwrapped(class: &str) -> Option<u8> {
    WRAPPERS.iter().find(|(name, _)| *name == class).map(|(_, t)| *t)
}

fn wrapper(primitive: u8) -> Option<&'static str> {
    WRAPPERS
        .iter()
        .find(|(_, t)| *t == primitive)
        .map(|(name, _)| *name)
}

fn is_primitive(signature: &str) -> bool {
    !signature.starts_with(['L', '['])
}

/// What conversions are possible without a cast.
fn widen(value: Value, to: u8) -> Option<Value> {
    if value.tag() == to {
        return Some(value);
    }
    let order = |t: u8| b"BSIJFD".iter().position(|o| *o == t);
    let from = match value {
        Value::Char(_) if to != tag::SHORT => 1,
        other => order(other.tag())?,
    };
    (from < order(to)?).then(|| cast(value, to)).flatten()
}

/// Any conversion between primitive numbers, with the rules for `(int) x`.
fn cast(value: Value, to: u8) -> Option<Value> {
    enum Number {
        Whole(i64),
        Real(f64),
    }
    let number = match value {
        v if v.tag() == to => return Some(v),
        Value::Byte(v) => Number::Whole(v.into()),
        Value::Short(v) => Number::Whole(v.into()),
        Value::Char(v) => Number::Whole(v.into()),
        Value::Int(v) => Number::Whole(v.into()),
        Value::Long(v) => Number::Whole(v),
        Value::Float(v) => Number::Real(v.into()),
        Value::Double(v) => Number::Real(v),
        _ => return None,
    };
    // Both languages round towards zero and stop at the limits.
    let int = |n: &Number| match n {
        Number::Whole(v) => *v as i32,
        Number::Real(v) => *v as i32,
    };
    Some(match (to, &number) {
        (tag::BYTE, n) => Value::Byte(int(n) as i8),
        (tag::SHORT, n) => Value::Short(int(n) as i16),
        (tag::CHAR, n) => Value::Char(int(n) as u16),
        (tag::INT, n) => Value::Int(int(n)),
        (tag::LONG, Number::Whole(v)) => Value::Long(*v),
        (tag::LONG, Number::Real(v)) => Value::Long(*v as i64),
        (tag::FLOAT, Number::Whole(v)) => Value::Float(*v as f32),
        (tag::FLOAT, Number::Real(v)) => Value::Float(*v as f32),
        (tag::DOUBLE, Number::Whole(v)) => Value::Double(*v as f64),
        (tag::DOUBLE, Number::Real(v)) => Value::Double(*v),
        _ => return None,
    })
}

/// Writes a number the way Java does.
pub fn format_double(v: f64) -> String {
    java_number(v, &format!("{v}"), &format!("{v:e}"))
}

pub fn format_float(v: f32) -> String {
    java_number(v.into(), &format!("{v}"), &format!("{v:e}"))
}

fn java_number(v: f64, plain: &str, scientific: &str) -> String {
    if v.is_nan() {
        return "NaN".into();
    }
    if v.is_infinite() {
        return if v > 0.0 { "Infinity" } else { "-Infinity" }.into();
    }
    let with_point = |s: &str| {
        if s.contains('.') {
            s.to_owned()
        } else {
            format!("{s}.0")
        }
    };
    if v == 0.0 || (1e-3..1e7).contains(&v.abs()) {
        return with_point(plain);
    }
    let (digits, exponent) = scientific.split_once('e').unwrap_or((scientific, "0"));
    format!("{}E{exponent}", with_point(digits))
}

// ---- expressions --------------------------------------------------------------------

/// What an expression stands for. `Order.create()` starts with a type and
/// `java.util.List` with a package.
enum Operand {
    Value(Value),
    Type(Arc<Type>),
    Package(String),
}

/// Where a new value goes, as seen in a list of variables.
pub enum Slot<'a> {
    Variable(&'a str),
    Member(ObjectId, &'a str),
    Static(TypeId, &'a str),
    Element(ObjectId, i32),
}

/// Something that can be assigned to.
enum Place {
    Local(LocalVariable),
    Field(ObjectId, Field),
    Static(TypeId, Field),
    Element(ObjectId, i32, String),
}

impl Place {
    fn signature(&self) -> &str {
        match self {
            Place::Local(local) => &local.signature,
            Place::Field(_, field) | Place::Static(_, field) => &field.signature,
            Place::Element(_, _, signature) => signature,
        }
    }
}

#[derive(Clone, Copy)]
pub struct Evaluator<'a> {
    pub vm: &'a Vm,
    pub frame: &'a FrameView,
    /// Without it, only what needs no running code can be worked out.
    pub runner: Option<&'a Runner<'a>>,
    pub names: &'a dyn Names,
}

impl Evaluator<'_> {
    pub fn evaluate(&self, text: &str) -> Result<Value> {
        let source = format!("{};", text.trim().trim_end_matches(';'));
        let tree = syntax::parse(&source);
        if tree.root_node().has_error() {
            return trouble(TroubleCode::Syntax, "");
        }
        let mut statements = children(tree.root_node()).filter(|n| !n.is_extra());
        let expression = statements
            .next()
            .filter(|s| s.kind() == "expression_statement")
            .and_then(|s| children(s).find(|n| !n.is_extra()));
        match (expression, statements.next()) {
            (Some(expression), None) => self.value(expression, &source),
            _ => trouble(TroubleCode::Unsupported, ""),
        }
    }

    /// Whether all of an expression can be worked out here. What cannot is for
    /// the compiler, and it is better to know that before half of it has run.
    pub fn understands(text: &str) -> bool {
        const KNOWN: &[&str] = &[
            "parenthesized_expression",
            "decimal_integer_literal",
            "hex_integer_literal",
            "octal_integer_literal",
            "binary_integer_literal",
            "decimal_floating_point_literal",
            "true",
            "false",
            "null_literal",
            "character_literal",
            "string_literal",
            "string_fragment",
            "escape_sequence",
            "this",
            "super",
            "identifier",
            "type_identifier",
            "scoped_type_identifier",
            "generic_type",
            "type_arguments",
            "wildcard",
            "integral_type",
            "floating_point_type",
            "boolean_type",
            "void_type",
            "array_type",
            "dimensions",
            "dimensions_expr",
            "array_initializer",
            "field_access",
            "array_access",
            "method_invocation",
            "argument_list",
            "object_creation_expression",
            "array_creation_expression",
            "class_literal",
            "cast_expression",
            "instanceof_expression",
            "unary_expression",
            "binary_expression",
            "ternary_expression",
            "assignment_expression",
            "update_expression",
            "line_comment",
            "block_comment",
        ];
        fn known(node: Node, text: &str) -> bool {
            let fits = match node.kind() {
                // A text block.
                "string_literal" => !text_of(node, text).starts_with("\"\"\""),
                // `o instanceof Order order` declares a variable.
                "instanceof_expression" => node.child_by_field_name("name").is_none(),
                kind => KNOWN.contains(&kind),
            };
            fits && children(node).all(|c| !c.is_named() || known(c, text))
        }
        let source = format!("{};", text.trim().trim_end_matches(';'));
        let tree = syntax::parse(&source);
        let mut statements = children(tree.root_node()).filter(|n| !n.is_extra());
        match (statements.next(), statements.next()) {
            (Some(only), None) if only.kind() == "expression_statement" => {
                children(only).all(|c| !c.is_named() || known(c, &source))
            }
            _ => false,
        }
    }

    /// Gives a variable a new value, as `=` would.
    pub fn assign(&self, slot: Slot, value: Value) -> Result<()> {
        let place = self.slot(slot)?;
        self.write(&place, self.assignable(value, place.signature())?)
    }

    /// The value a variable has now.
    pub fn current(&self, slot: Slot) -> Result<Value> {
        self.read(&self.slot(slot)?)
    }

    fn slot(&self, slot: Slot) -> Result<Place> {
        Ok(match slot {
            Slot::Variable(name) => self
                .variable(name)?
                .ok_or_else(|| Error::trouble(TroubleCode::UnknownName, name))?,
            Slot::Member(object, name) => self.member(object, name)?,
            Slot::Static(ty, name) => {
                let ty = self.vm.type_of(ty)?;
                let (owner, field) = find_field(self.vm, &ty, name)?
                    .ok_or_else(|| Error::trouble(TroubleCode::NoField, name))?;
                Place::Static(owner.id, field)
            }
            Slot::Element(array, index) => {
                let ty = self.vm.class_of(array)?;
                let element = ty.signature.strip_prefix('[').ok_or(Error::Malformed)?;
                Place::Element(array, index, element.to_owned())
            }
        })
    }

    fn runner(&self) -> Result<&Runner<'_>> {
        self.runner
            .ok_or_else(|| Error::trouble(TroubleCode::CannotRun, ""))
    }

    fn value(&self, node: Node, text: &str) -> Result<Value> {
        match self.operand(node, text)? {
            Operand::Value(value) => Ok(value),
            Operand::Type(_) | Operand::Package(_) => trouble(TroubleCode::UnknownName, text_of(node, text)),
        }
    }

    fn operand(&self, node: Node, text: &str) -> Result<Operand> {
        let field = |name: &str| node.child_by_field_name(name).ok_or(Error::Malformed);
        let source = text_of(node, text);
        Ok(Operand::Value(match node.kind() {
            "parenthesized_expression" => {
                let inner = children(node).find(|n| !n.is_extra()).ok_or(Error::Malformed)?;
                self.value(inner, text)?
            }
            "decimal_integer_literal"
            | "hex_integer_literal"
            | "octal_integer_literal"
            | "binary_integer_literal" => integer(source)?,
            "decimal_floating_point_literal" => real(source)?,
            "true" => Value::Boolean(true),
            "false" => Value::Boolean(false),
            "null_literal" => Value::NULL,
            "character_literal" => {
                let units: Vec<u16> = unescape(source.trim_matches('\'')).encode_utf16().collect();
                match (source, units.as_slice()) {
                    (_, [one]) => Value::Char(*one),
                    // Trimming went too far.
                    (r"'\''", _) => Value::Char(b'\''.into()),
                    _ => return trouble(TroubleCode::Syntax, source),
                }
            }
            "string_literal" if source.starts_with("\"\"\"") => {
                return trouble(TroubleCode::Unsupported, "\"\"\"");
            }
            "string_literal" => {
                let inner = source
                    .strip_prefix('"')
                    .and_then(|s| s.strip_suffix('"'))
                    .unwrap_or(source);
                self.runner()?.string(&unescape(inner))?
            }
            "this" => self.this()?,
            "identifier" => return self.name(source),
            "field_access" => return self.select(node, text),
            "array_access" => {
                let place = self.place(node, text)?;
                self.read(&place)?
            }
            "method_invocation" => self.call(node, text)?,
            "object_creation_expression" => self.create(node, text)?,
            "array_creation_expression" => self.create_array(node, text)?,
            "class_literal" => {
                let name = children(node).next().map(|n| text_of(n, text)).unwrap_or("");
                match self.find_type(name)? {
                    Some(ty) => self.vm.class_object(ty.id)?,
                    None => return trouble(TroubleCode::UnknownType, name),
                }
            }
            "cast_expression" => {
                let value = self.value(field("value")?, text)?;
                self.convert(value, text_of(field("type")?, text))?
            }
            "instanceof_expression" => {
                let Some(right) = node.child_by_field_name("right") else {
                    return trouble(TroubleCode::Unsupported, source);
                };
                let value = self.value(field("left")?, text)?;
                Value::Boolean(self.is_instance(value, &erased(text_of(right, text)))?)
            }
            "unary_expression" => {
                let operand = self.unbox(self.value(field("operand")?, text)?)?;
                unary(text_of(field("operator")?, text), operand)?
            }
            "binary_expression" => self.binary(node, text)?,
            "ternary_expression" => {
                let branch = if self.truth(field("condition")?, text)? {
                    "consequence"
                } else {
                    "alternative"
                };
                self.value(field(branch)?, text)?
            }
            "assignment_expression" => {
                let place = self.place(field("left")?, text)?;
                let operator = text_of(field("operator")?, text);
                let right = self.value(field("right")?, text)?;
                let value = match operator.strip_suffix('=') {
                    Some("") | None => self.assignable(right, place.signature())?,
                    Some(operator) => {
                        let result = self.compute(operator, self.read(&place)?, right)?;
                        self.narrowed(result, place.signature())?
                    }
                };
                self.write(&place, value)?;
                value
            }
            "update_expression" => {
                let operand = children(node).next().ok_or(Error::Malformed)?;
                let place = self.place(operand, text)?;
                let before = self.read(&place)?;
                let operator = if source.contains("++") { "+" } else { "-" };
                let result = self.compute(operator, before, Value::Int(1))?;
                let after = self.narrowed(result, place.signature())?;
                self.write(&place, after)?;
                let prefix = source.starts_with(['+', '-']);
                if prefix { after } else { before }
            }
            _ => return trouble(TroubleCode::Unsupported, source),
        }))
    }

    fn truth(&self, node: Node, text: &str) -> Result<bool> {
        match self.unbox(self.value(node, text)?)? {
            Value::Boolean(b) => Ok(b),
            _ => trouble(TroubleCode::Mismatch, text_of(node, text)),
        }
    }

    // ---- names --------------------------------------------------------------

    fn this(&self) -> Result<Value> {
        match self.frame.this {
            Some(this) => Ok(Value::Object(tag::OBJECT, this)),
            None => trouble(TroubleCode::UnknownName, "this"),
        }
    }

    /// The objects whose members can be used without a qualifier: `this` and
    /// the instances around it, each with the class the code was written in.
    fn instances(&self) -> Result<Vec<(ObjectId, Arc<Type>)>> {
        let mut out = Vec::new();
        let mut next = self.frame.this.map(|this| (this, self.frame.class.clone()));
        while let Some((object, class)) = next.take() {
            let fields = self.vm.fields(&class)?;
            let outer = fields.iter().find(|f| f.name.starts_with("this$"));
            if let Some(outer) = outer.filter(|_| out.len() < 20)
                && let Some(around) = self.vm.get_fields(object, &[outer.id])?[0].object()
            {
                let written = self.vm.loaded(&outer.signature)?.into_iter().next();
                let class = written.map_or_else(|| self.vm.class_of(around), Ok)?;
                next = Some((around, class));
            }
            out.push((object, class));
        }
        Ok(out)
    }

    /// The classes around the code, the innermost first.
    fn enclosing(&self) -> Result<Vec<Arc<Type>>> {
        let mut out = vec![self.frame.class.clone()];
        let mut name = self.frame.class.name.as_str();
        while let Some((outer, _)) = name.rsplit_once('$') {
            out.extend(self.vm.loaded(&signature_of(outer))?.into_iter().next());
            name = outer;
        }
        Ok(out)
    }

    fn variable(&self, name: &str) -> Result<Option<Place>> {
        // Of several with the same name, only one is visible at a time.
        if let Some(local) = self.frame.locals.iter().rfind(|l| l.name == name) {
            return Ok(Some(Place::Local(local.clone())));
        }
        let captured = format!("val${name}");
        for (object, class) in self.instances()? {
            for wanted in [name, &captured] {
                if let Some((owner, field)) = find_field(self.vm, &class, wanted)? {
                    return Ok(Some(if field.is_static() {
                        Place::Static(owner.id, field)
                    } else {
                        Place::Field(object, field)
                    }));
                }
            }
        }
        for class in self.enclosing()? {
            if let Some((owner, field)) = find_field(self.vm, &class, name)?.filter(|(_, f)| f.is_static()) {
                return Ok(Some(Place::Static(owner.id, field)));
            }
        }
        for class in self.names.static_imports(name) {
            if let Some(ty) = self.find_type(&class)?
                && let Some((owner, field)) = find_field(self.vm, &ty, name)?
            {
                return Ok(Some(Place::Static(owner.id, field)));
            }
        }
        Ok(None)
    }

    fn name(&self, name: &str) -> Result<Operand> {
        if let Some(place) = self.variable(name)? {
            return self.read(&place).map(Operand::Value);
        }
        Ok(match self.find_type(name)? {
            Some(ty) => Operand::Type(ty),
            None => Operand::Package(name.to_owned()),
        })
    }

    fn select(&self, node: Node, text: &str) -> Result<Operand> {
        let field = |name: &str| node.child_by_field_name(name).ok_or(Error::Malformed);
        let name = text_of(field("field")?, text);
        match self.operand(field("object")?, text)? {
            Operand::Package(package) => {
                let full = format!("{package}.{name}");
                Ok(match self.find_type(&full)? {
                    Some(ty) => Operand::Type(ty),
                    None if package.contains('.') || package.starts_with(|c: char| c.is_lowercase()) => {
                        Operand::Package(full)
                    }
                    None => return trouble(TroubleCode::UnknownName, package),
                })
            }
            Operand::Type(ty) if name == "this" => {
                for (object, class) in self.instances()? {
                    if class.id == ty.id {
                        return Ok(Operand::Value(Value::Object(tag::OBJECT, object)));
                    }
                }
                trouble(TroubleCode::UnknownName, text_of(node, text))
            }
            Operand::Type(ty) => {
                if let Some((owner, field)) = find_field(self.vm, &ty, name)?.filter(|(_, f)| f.is_static()) {
                    return self.read(&Place::Static(owner.id, field)).map(Operand::Value);
                }
                match self.find_type(&format!("{}${name}", ty.name))? {
                    Some(nested) => Ok(Operand::Type(nested)),
                    None => trouble(TroubleCode::NoField, format!("{}.{name}", simple_name(&ty.name))),
                }
            }
            Operand::Value(value) => {
                let Some(object) = value.object() else {
                    return trouble(TroubleCode::Null, text_of(field("object")?, text));
                };
                if value.tag() == tag::ARRAY && name == "length" {
                    return Ok(Operand::Value(Value::Int(self.vm.array_length(object)?)));
                }
                let place = self.member(object, name)?;
                self.read(&place).map(Operand::Value)
            }
        }
    }

    fn member(&self, object: ObjectId, name: &str) -> Result<Place> {
        let ty = self.vm.class_of(object)?;
        match find_field(self.vm, &ty, name)? {
            Some((owner, field)) if field.is_static() => Ok(Place::Static(owner.id, field)),
            Some((_, field)) => Ok(Place::Field(object, field)),
            None => trouble(TroubleCode::NoField, format!("{}.{name}", simple_name(&ty.name))),
        }
    }

    // ---- types ------------------------------------------------------------------

    /// Finds a type by the name it has in the source, and loads it if needed.
    pub fn find_type(&self, name: &str) -> Result<Option<Arc<Type>>> {
        let name = erased(name);
        let element = name.trim_end_matches("[]");
        let dims = "[".repeat((name.len() - element.len()) / 2);
        let primitive = signature_of(element);
        if primitive.len() == 1 {
            if dims.is_empty() {
                return Ok(None);
            }
            return self.load(&format!("{dims}{primitive}"));
        }
        let mut candidates: Vec<String> = Vec::new();
        for canonical in self
            .names
            .types(element)
            .iter()
            .map(String::as_str)
            .chain([element])
        {
            for binary in binary_names(canonical) {
                if !candidates.contains(&binary) {
                    candidates.push(binary);
                }
            }
        }
        for binary in &candidates {
            let signature = format!("{dims}{}", signature_of(binary));
            if let Some(ty) = self.loaded(&signature)? {
                return Ok(Some(ty));
            }
        }
        // A lowercase name without a package is more likely a typing mistake
        // than a class, and looking for classes is slow.
        if !element.contains(|c: char| c.is_uppercase()) {
            return Ok(None);
        }
        for binary in &candidates {
            if let Some(ty) = self.load(&format!("{dims}{}", signature_of(binary)))? {
                return Ok(Some(ty));
            }
        }
        Ok(None)
    }

    /// Of several classes with the same name, the one this code can see.
    fn loaded(&self, signature: &str) -> Result<Option<Arc<Type>>> {
        let mut found = self.vm.loaded(signature)?;
        if found.len() > 1 {
            let own = self.vm.class_loader(self.frame.class.id)?;
            for ty in &found {
                if self.vm.class_loader(ty.id)? == own {
                    return Ok(Some(ty.clone()));
                }
            }
        }
        Ok(if found.is_empty() {
            None
        } else {
            Some(found.remove(0))
        })
    }

    fn load(&self, signature: &str) -> Result<Option<Arc<Type>>> {
        if let Some(known) = self.loaded(signature)? {
            return Ok(Some(known));
        }
        let Some(runner) = self.runner else {
            return Ok(None);
        };
        let loader = self.vm.class_loader(self.frame.class.id)?;
        // `Class.forName` wants `java.util.Map$Entry` and `[Ljava.util.Map;`.
        let name = match signature.strip_prefix('L') {
            Some(class) => class.trim_end_matches(';').replace('/', "."),
            None => signature.replace('/', "."),
        };
        let found = runner.call_known(
            "java.lang.Class",
            "forName",
            "(Ljava/lang/String;ZLjava/lang/ClassLoader;)Ljava/lang/Class;",
            Target::Static,
            &[
                runner.string(&name)?,
                Value::Boolean(true),
                Value::Object(tag::CLASS_LOADER, loader),
            ],
        );
        match found {
            Ok(class) => {
                let id = self.vm.reflected(class.object().ok_or(Error::Malformed)?)?;
                self.vm.type_of(id).map(Some)
            }
            Err(Error::Thrown(_)) => Ok(None),
            Err(e) => Err(e),
        }
    }

    fn is_instance(&self, value: Value, name: &str) -> Result<bool> {
        let Some(object) = value.object() else {
            return Ok(false);
        };
        let Some(wanted) = self.find_type(name)? else {
            return trouble(TroubleCode::UnknownType, name);
        };
        let ty = self.vm.class_of(object)?;
        self.is_subtype(&ty, &wanted.signature)
    }

    fn is_subtype(&self, ty: &Arc<Type>, signature: &str) -> Result<bool> {
        Ok(self.distance(ty, signature)?.is_some())
    }

    /// How far a type is above another one, or `None` if it is not.
    fn distance(&self, ty: &Arc<Type>, signature: &str) -> Result<Option<u32>> {
        if ty.signature == signature {
            return Ok(Some(0));
        }
        if ty.kind == ARRAY {
            let above = [
                "Ljava/lang/Object;",
                "Ljava/lang/Cloneable;",
                "Ljava/io/Serializable;",
            ];
            if above.contains(&signature) {
                return Ok(Some(50));
            }
            let (Some(own), Some(wanted)) = (ty.signature.strip_prefix('['), signature.strip_prefix('['))
            else {
                return Ok(None);
            };
            if is_primitive(own) || is_primitive(wanted) {
                return Ok(None);
            }
            let element = self.loaded(own)?;
            return element.map_or(Ok(None), |e| self.distance(&e, wanted));
        }
        if signature == "Ljava/lang/Object;" {
            return Ok(Some(50));
        }
        let above = self.vm.lineage(ty)?;
        Ok(above
            .iter()
            .position(|t| t.signature == signature)
            .map(|i| i as u32))
    }

    // ---- reading and writing --------------------------------------------------------

    fn place(&self, node: Node, text: &str) -> Result<Place> {
        let field = |name: &str| node.child_by_field_name(name).ok_or(Error::Malformed);
        match node.kind() {
            "parenthesized_expression" => {
                let inner = children(node).find(|n| !n.is_extra()).ok_or(Error::Malformed)?;
                self.place(inner, text)
            }
            "identifier" => {
                let name = text_of(node, text);
                self.variable(name)?
                    .ok_or_else(|| Error::trouble(TroubleCode::UnknownName, name))
            }
            "field_access" => {
                let name = text_of(field("field")?, text);
                match self.operand(field("object")?, text)? {
                    Operand::Value(value) => match value.object() {
                        Some(object) => self.member(object, name),
                        None => trouble(TroubleCode::Null, text_of(field("object")?, text)),
                    },
                    Operand::Type(ty) => match find_field(self.vm, &ty, name)?.filter(|(_, f)| f.is_static())
                    {
                        Some((owner, field)) => Ok(Place::Static(owner.id, field)),
                        None => trouble(TroubleCode::NoField, name),
                    },
                    Operand::Package(package) => trouble(TroubleCode::UnknownName, package),
                }
            }
            "array_access" => {
                let array = self.value(field("array")?, text)?;
                let Some(id) = array.object() else {
                    return trouble(TroubleCode::Null, text_of(field("array")?, text));
                };
                let ty = self.vm.class_of(id)?;
                let Some(element) = ty.signature.strip_prefix('[') else {
                    return trouble(TroubleCode::Mismatch, simple_name(&ty.name));
                };
                let index = self.unbox(self.value(field("index")?, text)?)?;
                let Some(Value::Int(index)) = widen(index, tag::INT) else {
                    return trouble(TroubleCode::Mismatch, text_of(field("index")?, text));
                };
                let length = self.vm.array_length(id)?;
                if !(0..length).contains(&index) {
                    return trouble(TroubleCode::OutOfBounds, format!("{index} / {length}"));
                }
                Ok(Place::Element(id, index, element.to_owned()))
            }
            _ => trouble(TroubleCode::Unsupported, text_of(node, text)),
        }
    }

    fn read(&self, place: &Place) -> Result<Value> {
        let values = match place {
            Place::Local(local) => self.frame.values(self.vm, &[local])?,
            Place::Field(object, field) => self.vm.get_fields(*object, &[field.id])?,
            Place::Static(ty, field) => self.vm.get_static(*ty, &[field.id])?,
            Place::Element(array, index, _) => self.vm.array_values(*array, *index, 1)?,
        };
        values.into_iter().next().ok_or(Error::Malformed)
    }

    fn write(&self, place: &Place, value: Value) -> Result<()> {
        match place {
            Place::Local(local) => {
                self.vm
                    .set_local(self.frame.thread, self.frame.id(self.vm)?, local.slot, value)
            }
            Place::Field(object, field) => self.vm.set_field(*object, field.id, value),
            Place::Static(ty, field) => self.vm.set_static(*ty, field.id, value),
            Place::Element(array, index, _) => self.vm.set_array(*array, *index, &[value]),
        }
    }

    // ---- conversions --------------------------------------------------------------------

    /// Takes a number out of its wrapper. Other values stay as they are.
    pub fn unbox(&self, value: Value) -> Result<Value> {
        let Some(object) = value.object().filter(|_| value.tag() == tag::OBJECT) else {
            return Ok(value);
        };
        let ty = self.vm.class_of(object)?;
        if unwrapped(&ty.name).is_none() {
            return Ok(value);
        }
        match find_field(self.vm, &ty, "value")? {
            Some((_, field)) => Ok(self.vm.get_fields(object, &[field.id])?[0]),
            None => Ok(value),
        }
    }

    fn boxed(&self, value: Value) -> Result<Value> {
        let Some(class) = wrapper(value.tag()) else {
            return Ok(value);
        };
        let primitive = value.tag() as char;
        self.runner()?.call_known(
            class,
            "valueOf",
            &format!("({primitive}){}", signature_of(class)),
            Target::Static,
            &[value],
        )
    }

    /// How well a value fits a parameter; less is better.
    fn fit(&self, value: Value, signature: &str) -> Result<Option<u32>> {
        const BOXING: u32 = 100;
        let to = signature.as_bytes().first().copied().unwrap_or(tag::OBJECT);
        if is_primitive(signature) {
            let plain = self.unbox(value)?;
            let order = |t: u8| b"BSCIJFD".iter().position(|o| *o == t).unwrap_or(0) as u32;
            let boxing = if value.object().is_some() { BOXING } else { 0 };
            return Ok(widen(plain, to).map(|_| boxing + order(to).abs_diff(order(plain.tag()))));
        }
        if value.is_null() {
            // The more specific type wins, as far as that can be told.
            return Ok(Some(u32::from(signature == "Ljava/lang/Object;")));
        }
        if let Some(object) = value.object() {
            let ty = self.vm.class_of(object)?;
            return self.distance(&ty, signature);
        }
        let Some(class) = wrapper(value.tag()) else {
            return Ok(None);
        };
        let Some(ty) = self.vm.loaded(&signature_of(class))?.into_iter().next() else {
            return Ok(None);
        };
        Ok(self.distance(&ty, signature)?.map(|d| BOXING + d))
    }

    /// Converts a value that is known to fit.
    fn pass(&self, value: Value, signature: &str) -> Result<Value> {
        let to = signature.as_bytes().first().copied().unwrap_or(tag::OBJECT);
        if is_primitive(signature) {
            let plain = self.unbox(value)?;
            return widen(plain, to)
                .ok_or_else(|| Error::trouble(TroubleCode::Mismatch, crate::vm::type_name(signature)));
        }
        self.boxed(value)
    }

    /// Converts for `variable = value`, where a constant may also become
    /// narrower: `byte b = 5`.
    fn assignable(&self, value: Value, signature: &str) -> Result<Value> {
        if self.fit(value, signature)?.is_some() {
            return self.pass(value, signature);
        }
        let to = signature.as_bytes().first().copied().unwrap_or(tag::OBJECT);
        if let Value::Int(n) = value
            && let Some(narrow) = cast(value, to).filter(|_| is_primitive(signature))
            && cast(narrow, tag::INT) == Some(Value::Int(n))
        {
            return Ok(narrow);
        }
        trouble(
            TroubleCode::Mismatch,
            simple_name(&crate::vm::type_name(signature)),
        )
    }

    /// `x += 1.5` contains a cast to the type of `x`.
    fn narrowed(&self, value: Value, signature: &str) -> Result<Value> {
        let to = signature.as_bytes().first().copied().unwrap_or(tag::OBJECT);
        let target = match is_primitive(signature) {
            true => Some(to),
            false => unwrapped(&crate::vm::type_name(signature)),
        };
        match target.and_then(|t| cast(value, t)) {
            Some(value) => self.pass(value, signature),
            None => self.assignable(value, signature),
        }
    }

    fn convert(&self, value: Value, name: &str) -> Result<Value> {
        let name = &erased(name);
        let signature = signature_of(name);
        if signature.len() == 1 {
            let plain = self.unbox(value)?;
            return cast(plain, signature.as_bytes()[0])
                .ok_or_else(|| Error::trouble(TroubleCode::Mismatch, name.as_str()));
        }
        let value = self.boxed(value)?;
        if value.is_null() || self.is_instance(value, name)? {
            return Ok(value);
        }
        let ty = self.vm.class_of(value.object().ok_or(Error::Malformed)?)?;
        trouble(
            TroubleCode::Mismatch,
            format!("{} → {name}", simple_name(&ty.name)),
        )
    }

    // ---- operators --------------------------------------------------------------------------

    fn binary(&self, node: Node, text: &str) -> Result<Value> {
        let field = |name: &str| node.child_by_field_name(name).ok_or(Error::Malformed);
        let operator = text_of(field("operator")?, text);
        // The right side is not looked at when the left side decides.
        match operator {
            "&&" => {
                return Ok(Value::Boolean(
                    self.truth(field("left")?, text)? && self.truth(field("right")?, text)?,
                ));
            }
            "||" => {
                return Ok(Value::Boolean(
                    self.truth(field("left")?, text)? || self.truth(field("right")?, text)?,
                ));
            }
            _ => {}
        }
        let left = self.value(field("left")?, text)?;
        let right = self.value(field("right")?, text)?;
        self.compute(operator, left, right)
    }

    fn compute(&self, operator: &str, left: Value, right: Value) -> Result<Value> {
        if operator == "+" && (left.tag() == tag::STRING || right.tag() == tag::STRING) {
            let text = self.to_text(left)? + &self.to_text(right)?;
            return self.runner()?.string(&text);
        }
        let same = matches!(operator, "==" | "!=");
        let references = |v: &Value| matches!(v, Value::Object(..));
        if same && references(&left) && references(&right) {
            return Ok(Value::Boolean(
                (left.object() == right.object()) == (operator == "=="),
            ));
        }
        let (a, b) = (self.unbox(left)?, self.unbox(right)?);
        if a.is_null() || b.is_null() {
            return trouble(TroubleCode::Null, operator);
        }
        arithmetic(operator, a, b)
    }

    /// What string concatenation makes of a value.
    pub fn to_text(&self, value: Value) -> Result<String> {
        Ok(match value {
            Value::Void => String::new(),
            Value::Boolean(v) => v.to_string(),
            Value::Byte(v) => v.to_string(),
            Value::Char(v) => String::from_utf16_lossy(&[v]),
            Value::Short(v) => v.to_string(),
            Value::Int(v) => v.to_string(),
            Value::Long(v) => v.to_string(),
            Value::Float(v) => format_float(v),
            Value::Double(v) => format_double(v),
            Value::Object(tag::STRING, id) if !id.is_null() => self.vm.text(id)?,
            Value::Object(..) => {
                let text = self.runner()?.call_known(
                    "java.lang.String",
                    "valueOf",
                    "(Ljava/lang/Object;)Ljava/lang/String;",
                    Target::Static,
                    &[value],
                )?;
                match text.object() {
                    Some(id) => self.vm.text(id)?,
                    None => "null".to_owned(),
                }
            }
        })
    }

    // ---- calls ------------------------------------------------------------------------------------

    fn arguments(&self, node: Node, text: &str) -> Result<Vec<Value>> {
        let list = node
            .child_by_field_name("arguments")
            .into_iter()
            .flat_map(children);
        list.filter(|a| !a.is_extra())
            .map(|a| self.value(a, text))
            .collect()
    }

    fn call(&self, node: Node, text: &str) -> Result<Value> {
        let name = text_of(node.child_by_field_name("name").ok_or(Error::Malformed)?, text);
        let object = node.child_by_field_name("object");
        if let Some(object) = object.filter(|o| o.kind() == "super") {
            let args = self.arguments(node, text)?;
            let this = self.this()?.object().ok_or(Error::Malformed)?;
            let above = self.vm.superclass(&self.frame.class)?;
            let found = above
                .map(|ty| self.overload(&ty, name, &args, false))
                .transpose()?;
            return match found.flatten() {
                Some(m) => self.run(&m, Target::Exact(this), &args),
                None => trouble(TroubleCode::NoMethod, format!("{}.{name}", text_of(object, text))),
            };
        }
        let Some(object) = object else {
            return self.call_own(name, &self.arguments(node, text)?);
        };
        match self.operand(object, text)? {
            Operand::Value(value) => {
                let args = self.arguments(node, text)?;
                let value = self.boxed(value)?;
                let Some(id) = value.object() else {
                    return trouble(TroubleCode::Null, text_of(object, text));
                };
                self.call_method(id, name, &args)
            }
            Operand::Type(ty) => {
                let args = self.arguments(node, text)?;
                match self.overload(&ty, name, &args, true)? {
                    Some(m) => self.run(&m, Target::Static, &args),
                    None => trouble(TroubleCode::NoMethod, format!("{}.{name}", simple_name(&ty.name))),
                }
            }
            Operand::Package(name) => trouble(TroubleCode::UnknownName, name),
        }
    }

    /// Calls a method of an object by name.
    pub fn call_method(&self, object: ObjectId, name: &str, args: &[Value]) -> Result<Value> {
        let ty = self.vm.class_of(object)?;
        match self.overload(&ty, name, args, false)? {
            Some(m) if m.method.is_static() => self.run(&m, Target::Static, args),
            Some(m) => self.run(&m, Target::Virtual(object), args),
            None => trouble(TroubleCode::NoMethod, format!("{}.{name}", simple_name(&ty.name))),
        }
    }

    /// A call without a qualifier: a method of this object, of one around it,
    /// of a class around the code, or one that is imported.
    fn call_own(&self, name: &str, args: &[Value]) -> Result<Value> {
        for (object, class) in self.instances()? {
            // Private methods of a subclass are not meant, so the search starts
            // at the class the code belongs to. The call itself is virtual.
            if let Some(m) = self.overload(&class, name, args, false)? {
                let target = if m.method.is_static() {
                    Target::Static
                } else {
                    Target::Virtual(object)
                };
                return self.run(&m, target, args);
            }
        }
        for class in self.enclosing()? {
            if let Some(m) = self.overload(&class, name, args, true)? {
                return self.run(&m, Target::Static, args);
            }
        }
        for class in self.names.static_imports(name) {
            if let Some(ty) = self.find_type(&class)?
                && let Some(m) = self.overload(&ty, name, args, true)?
            {
                return self.run(&m, Target::Static, args);
            }
        }
        trouble(TroubleCode::NoMethod, name)
    }

    /// Chooses the method that fits the arguments best.
    fn overload(
        &self,
        ty: &Arc<Type>,
        name: &str,
        args: &[Value],
        only_static: bool,
    ) -> Result<Option<Chosen>> {
        let mut best: Option<(u32, Chosen)> = None;
        let owners = if name == "<init>" {
            vec![ty.clone()]
        } else {
            let mut all = self.vm.lineage(ty)?;
            if ty.kind != crate::vm::CLASS {
                all.extend(self.vm.loaded("Ljava/lang/Object;")?.into_iter().next());
            }
            all
        };
        for class in owners {
            for method in self.vm.methods(&class)?.iter().filter(|m| m.name == name) {
                if only_static && !method.is_static() {
                    continue;
                }
                let (params, _) = split_signature(&method.signature);
                for spread in [false, true] {
                    if spread && method.flags & modifier::VARARGS == 0 {
                        continue;
                    }
                    let Some(mut cost) = self.cost(&params, args, spread)? else {
                        continue;
                    };
                    // Bridges only exist for the JVM.
                    if method.is_synthetic() || method.flags & modifier::BRIDGE != 0 {
                        cost += 5000;
                    }
                    if best.as_ref().is_none_or(|(c, _)| cost < *c) {
                        best = Some((
                            cost,
                            Chosen {
                                class: class.clone(),
                                method: method.clone(),
                                spread,
                            },
                        ));
                    }
                }
            }
        }
        Ok(best.map(|(_, chosen)| chosen))
    }

    fn cost(&self, params: &[&str], args: &[Value], spread: bool) -> Result<Option<u32>> {
        const SPREADING: u32 = 1000;
        let fixed = if spread {
            params.len().saturating_sub(1)
        } else {
            params.len()
        };
        if args.len() < fixed || (!spread && args.len() != fixed) {
            return Ok(None);
        }
        let mut sum = if spread { SPREADING } else { 0 };
        for (i, arg) in args.iter().enumerate() {
            let param = match params.get(i).filter(|_| i < fixed) {
                Some(param) => param,
                None => params.last().and_then(|p| p.strip_prefix('[')).unwrap_or("V"),
            };
            match self.fit(*arg, param)? {
                Some(cost) => sum += cost,
                None => return Ok(None),
            }
        }
        Ok(Some(sum))
    }

    fn run(&self, chosen: &Chosen, target: Target, args: &[Value]) -> Result<Value> {
        let runner = self.runner()?;
        let (params, _) = split_signature(&chosen.method.signature);
        let fixed = params.len() - usize::from(chosen.spread);
        let mut passed = Vec::with_capacity(params.len());
        for (arg, param) in args.iter().zip(&params[..fixed]) {
            passed.push(self.pass(*arg, param)?);
        }
        if let Some(last) = params.last().filter(|_| chosen.spread) {
            let element = last.strip_prefix('[').unwrap_or(last);
            let rest = args[fixed..]
                .iter()
                .map(|a| self.pass(*a, element))
                .collect::<Result<Vec<_>>>()?;
            let Some(ty) = self.load(last)? else {
                return trouble(TroubleCode::UnknownType, crate::vm::type_name(last));
            };
            passed.push(runner.new_array(ty.id, &rest)?);
        }
        runner.call(&chosen.class, &chosen.method, target, &passed)
    }

    fn create(&self, node: Node, text: &str) -> Result<Value> {
        if child_of_kind(node, "class_body").is_some() {
            return trouble(TroubleCode::Unsupported, "new … { }");
        }
        let name = erased(text_of(
            node.child_by_field_name("type").ok_or(Error::Malformed)?,
            text,
        ));
        let Some(ty) = self.find_type(&name)? else {
            return trouble(TroubleCode::UnknownType, name);
        };
        let args = self.arguments(node, text)?;
        match self.overload(&ty, "<init>", &args, false)? {
            Some(m) => self.run(&m, Target::New, &args),
            None => trouble(TroubleCode::NoMethod, format!("new {name}")),
        }
    }

    fn create_array(&self, node: Node, text: &str) -> Result<Value> {
        let runner = self.runner()?;
        let element = erased(text_of(
            node.child_by_field_name("type").ok_or(Error::Malformed)?,
            text,
        ));
        let open = child_of_kind(node, "dimensions").map_or(0, |d| text_of(d, text).matches('[').count());
        let given: Vec<Node> = children(node).filter(|c| c.kind() == "dimensions_expr").collect();
        let name = element + &"[]".repeat(open + given.len());
        let unknown = || Error::trouble(TroubleCode::UnknownType, name.as_str());
        let ty = self.find_type(&name)?.ok_or_else(unknown)?;
        if let Some(values) = node.child_by_field_name("value") {
            return self.array_of(&ty, values, text);
        }
        let mut lengths = Vec::new();
        for d in given {
            let length = self.value(children(d).next().ok_or(Error::Malformed)?, text)?;
            match widen(self.unbox(length)?, tag::INT) {
                Some(Value::Int(n)) if n >= 0 => lengths.push(n),
                _ => return trouble(TroubleCode::Mismatch, text_of(d, text)),
            }
        }
        match lengths.as_slice() {
            [length] => {
                let array = self.vm.new_array(ty.id, *length)?;
                runner.keep(array);
                Ok(array)
            }
            _ => trouble(TroubleCode::Unsupported, text_of(node, text)),
        }
    }

    /// `{1, 2, 3}`, also with such lists inside.
    fn array_of(&self, ty: &Arc<Type>, list: Node, text: &str) -> Result<Value> {
        let element = ty.signature.strip_prefix('[').ok_or(Error::Malformed)?;
        let mut values = Vec::new();
        for item in children(list).filter(|c| !c.is_extra()) {
            values.push(if item.kind() == "array_initializer" {
                let inner = self.load(element)?.ok_or(Error::Malformed)?;
                self.array_of(&inner, item, text)?
            } else {
                self.assignable(self.value(item, text)?, element)?
            });
        }
        self.runner()?.new_array(ty.id, &values)
    }
}

struct Chosen {
    class: Arc<Type>,
    method: Method,
    /// Whether the last arguments go into an array.
    spread: bool,
}

/// `java.util.Map.Entry` can be `java.util.Map$Entry`. The guess that follows
/// the usual spelling comes first.
fn binary_names(canonical: &str) -> Vec<String> {
    let parts: Vec<&str> = canonical.split('.').collect();
    let usual = parts
        .iter()
        .position(|p| p.starts_with(|c: char| c.is_uppercase()))
        .unwrap_or(parts.len() - 1);
    let name = |outermost: usize| {
        let (package, types) = parts.split_at(outermost);
        let types = types.join("$");
        if package.is_empty() {
            types
        } else {
            format!("{}.{types}", package.join("."))
        }
    };
    std::iter::once(usual)
        .chain((0..parts.len()).rev().filter(|i| *i != usual))
        .map(name)
        .collect()
}

/// `Map<String, List<Order>>[]` without the type arguments.
fn erased(name: &str) -> String {
    let mut depth = 0;
    let keep = |c: &char| {
        match c {
            '<' => depth += 1,
            '>' => depth -= 1,
            c => return depth == 0 && !c.is_whitespace(),
        }
        false
    };
    name.chars().filter(keep).collect()
}

fn integer(text: &str) -> Result<Value> {
    let digits = text.replace('_', "").to_lowercase();
    let (digits, long) = match digits.strip_suffix('l') {
        Some(d) => (d, true),
        None => (digits.as_str(), false),
    };
    let (digits, radix) = if let Some(d) = digits.strip_prefix("0x") {
        (d, 16)
    } else if let Some(d) = digits.strip_prefix("0b") {
        (d, 2)
    } else if digits.len() > 1 && digits.starts_with('0') {
        (&digits[1..], 8)
    } else {
        (digits, 10)
    };
    // Read without a sign: `0xFFFFFFFF` is -1, and the minus of the smallest
    // number is an operator.
    let bad = |_| Error::trouble(TroubleCode::Syntax, text);
    Ok(if long {
        Value::Long(u64::from_str_radix(digits, radix).map_err(bad)? as i64)
    } else {
        Value::Int(u32::from_str_radix(digits, radix).map_err(bad)? as i32)
    })
}

fn real(text: &str) -> Result<Value> {
    let digits = text.replace('_', "").to_lowercase();
    let bad = |_| Error::trouble(TroubleCode::Syntax, text);
    Ok(match digits.strip_suffix('f') {
        Some(d) => Value::Float(d.parse().map_err(bad)?),
        None => Value::Double(digits.trim_end_matches('d').parse().map_err(bad)?),
    })
}

/// The characters a literal stands for.
fn unescape(text: &str) -> String {
    let mut units: Vec<u16> = Vec::with_capacity(text.len());
    let mut rest = text.chars().peekable();
    while let Some(c) = rest.next() {
        if c != '\\' {
            units.extend(c.encode_utf16(&mut [0; 2]).iter());
            continue;
        }
        let escaped = rest.next().unwrap_or('\\');
        units.push(match escaped {
            'n' => b'\n'.into(),
            't' => b'\t'.into(),
            'r' => b'\r'.into(),
            'b' => 8,
            'f' => 12,
            's' => b' '.into(),
            'u' => {
                while rest.next_if_eq(&'u').is_some() {}
                let digits: String = rest.by_ref().take(4).collect();
                u16::from_str_radix(&digits, 16).unwrap_or(0xfffd)
            }
            '0'..='7' => {
                let mut value = escaped.to_digit(8).unwrap_or(0);
                while let Some(d) = rest
                    .peek()
                    .and_then(|c| c.to_digit(8))
                    .filter(|d| value * 8 + d < 256)
                {
                    value = value * 8 + d;
                    rest.next();
                }
                value as u16
            }
            other => other as u32 as u16,
        });
    }
    String::from_utf16_lossy(&units)
}

fn unary(operator: &str, value: Value) -> Result<Value> {
    if let (Value::Boolean(b), "!") = (value, operator) {
        return Ok(Value::Boolean(!b));
    }
    let wide = widen(value, tag::INT).unwrap_or(value);
    Ok(match (operator, wide) {
        ("+", Value::Int(_) | Value::Long(_) | Value::Float(_) | Value::Double(_)) => wide,
        ("-", Value::Int(v)) => Value::Int(v.wrapping_neg()),
        ("-", Value::Long(v)) => Value::Long(v.wrapping_neg()),
        ("-", Value::Float(v)) => Value::Float(-v),
        ("-", Value::Double(v)) => Value::Double(-v),
        ("~", Value::Int(v)) => Value::Int(!v),
        ("~", Value::Long(v)) => Value::Long(!v),
        _ => return trouble(TroubleCode::Mismatch, operator),
    })
}

/// Operators on primitive values, with the promotions Java prescribes.
fn arithmetic(operator: &str, left: Value, right: Value) -> Result<Value> {
    let mismatch = || Error::trouble(TroubleCode::Mismatch, operator);
    if let (Value::Boolean(a), Value::Boolean(b)) = (left, right) {
        return Ok(Value::Boolean(match operator {
            "==" => a == b,
            "!=" | "^" => a != b,
            "&" => a & b,
            "|" => a | b,
            _ => return Err(mismatch()),
        }));
    }
    if matches!(operator, "<<" | ">>" | ">>>") {
        let by = match widen(right, tag::LONG) {
            Some(Value::Long(n)) => n as u32,
            _ => return Err(mismatch()),
        };
        return Ok(match (widen(left, tag::INT).unwrap_or(left), operator) {
            (Value::Int(v), "<<") => Value::Int(v.wrapping_shl(by)),
            (Value::Int(v), ">>") => Value::Int(v.wrapping_shr(by)),
            (Value::Int(v), _) => Value::Int((v as u32).wrapping_shr(by) as i32),
            (Value::Long(v), "<<") => Value::Long(v.wrapping_shl(by)),
            (Value::Long(v), ">>") => Value::Long(v.wrapping_shr(by)),
            (Value::Long(v), _) => Value::Long((v as u64).wrapping_shr(by) as i64),
            _ => return Err(mismatch()),
        });
    }
    let wider = [tag::INT, tag::LONG, tag::FLOAT, tag::DOUBLE]
        .into_iter()
        .find_map(|t| Some((widen(left, t)?, widen(right, t)?)))
        .ok_or_else(mismatch)?;
    if matches!(operator, "==" | "!=" | "<" | "<=" | ">" | ">=") {
        let order = match wider {
            (Value::Int(a), Value::Int(b)) => Some(a.cmp(&b)),
            (Value::Long(a), Value::Long(b)) => Some(a.cmp(&b)),
            (Value::Float(a), Value::Float(b)) => a.partial_cmp(&b),
            (Value::Double(a), Value::Double(b)) => a.partial_cmp(&b),
            _ => return Err(mismatch()),
        };
        // Nothing is less than, equal to or greater than NaN.
        return Ok(Value::Boolean(match operator {
            "==" => order == Some(Ordering::Equal),
            "!=" => order != Some(Ordering::Equal),
            "<" => order == Some(Ordering::Less),
            ">" => order == Some(Ordering::Greater),
            "<=" => matches!(order, Some(Ordering::Less | Ordering::Equal)),
            _ => matches!(order, Some(Ordering::Greater | Ordering::Equal)),
        }));
    }
    macro_rules! whole {
        ($kind:ident, $a:expr, $b:expr) => {
            Value::$kind(match operator {
                "+" => $a.wrapping_add($b),
                "-" => $a.wrapping_sub($b),
                "*" => $a.wrapping_mul($b),
                "/" | "%" if $b == 0 => return trouble(TroubleCode::DivisionByZero, ""),
                "/" => $a.wrapping_div($b),
                "%" => $a.wrapping_rem($b),
                "&" => $a & $b,
                "|" => $a | $b,
                "^" => $a ^ $b,
                _ => return Err(mismatch()),
            })
        };
    }
    macro_rules! real {
        ($kind:ident, $a:expr, $b:expr) => {
            Value::$kind(match operator {
                "+" => $a + $b,
                "-" => $a - $b,
                "*" => $a * $b,
                "/" => $a / $b,
                "%" => $a % $b,
                _ => return Err(mismatch()),
            })
        };
    }
    Ok(match wider {
        (Value::Int(a), Value::Int(b)) => whole!(Int, a, b),
        (Value::Long(a), Value::Long(b)) => whole!(Long, a, b),
        (Value::Float(a), Value::Float(b)) => real!(Float, a, b),
        (Value::Double(a), Value::Double(b)) => real!(Double, a, b),
        _ => return Err(mismatch()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_look_like_in_java() {
        let shown = [
            0.0,
            -0.0,
            1.0,
            100.0,
            0.001,
            0.0001,
            1.5e7,
            12345678.9,
            1e21,
            f64::NAN,
            -f64::INFINITY,
        ];
        let text: Vec<_> = shown.iter().map(|v| format_double(*v)).collect();
        assert_eq!(
            text,
            [
                "0.0",
                "-0.0",
                "1.0",
                "100.0",
                "0.001",
                "1.0E-4",
                "1.5E7",
                "1.23456789E7",
                "1.0E21",
                "NaN",
                "-Infinity"
            ]
        );
        assert_eq!(format_float(0.1), "0.1");
    }

    #[test]
    fn literals() {
        assert_eq!(integer("1_000").unwrap(), Value::Int(1000));
        assert_eq!(integer("0xFFFF_FFFF").unwrap(), Value::Int(-1));
        assert_eq!(integer("0b101L").unwrap(), Value::Long(5));
        assert_eq!(integer("017").unwrap(), Value::Int(15));
        assert_eq!(integer("2147483648").unwrap(), Value::Int(i32::MIN));
        assert!(integer("99999999999").is_err());
        assert_eq!(real("1.5f").unwrap(), Value::Float(1.5));
        assert_eq!(real("2d").unwrap(), Value::Double(2.0));
        assert_eq!(real(".5").unwrap(), Value::Double(0.5));
        assert_eq!(unescape(r#"a\tb\u8239\\\"\101\0"#), "a\tb船\\\"A\0");
    }

    #[test]
    fn operators_promote_like_java() {
        let go = |op: &str, a, b| arithmetic(op, a, b);
        assert_eq!(go("/", Value::Int(7), Value::Int(2)).unwrap(), Value::Int(3));
        assert_eq!(
            go("/", Value::Int(7), Value::Double(2.0)).unwrap(),
            Value::Double(3.5)
        );
        assert_eq!(go("+", Value::Char(65), Value::Int(1)).unwrap(), Value::Int(66));
        assert_eq!(
            go("+", Value::Int(i32::MAX), Value::Int(1)).unwrap(),
            Value::Int(i32::MIN)
        );
        assert_eq!(go("*", Value::Int(2), Value::Long(3)).unwrap(), Value::Long(6));
        assert_eq!(go(">>>", Value::Int(-1), Value::Int(28)).unwrap(), Value::Int(15));
        assert_eq!(go("<<", Value::Byte(1), Value::Long(33)).unwrap(), Value::Int(2));
        assert_eq!(
            go("<", Value::Float(1.0), Value::Long(2)).unwrap(),
            Value::Boolean(true)
        );
        assert_eq!(
            go("==", Value::Double(f64::NAN), Value::Double(f64::NAN)).unwrap(),
            Value::Boolean(false)
        );
        assert_eq!(
            go("^", Value::Boolean(true), Value::Boolean(false)).unwrap(),
            Value::Boolean(true)
        );
        assert!(
            matches!(go("%", Value::Int(1), Value::Int(0)), Err(Error::Trouble(t)) if t.code == TroubleCode::DivisionByZero)
        );
        assert!(go("+", Value::Boolean(true), Value::Int(1)).is_err());
    }

    #[test]
    fn conversions() {
        assert_eq!(widen(Value::Int(1), tag::LONG), Some(Value::Long(1)));
        assert_eq!(widen(Value::Long(1), tag::INT), None);
        assert_eq!(widen(Value::Char(1), tag::SHORT), None);
        assert_eq!(widen(Value::Byte(1), tag::CHAR), None);
        assert_eq!(cast(Value::Double(300.7), tag::BYTE), Some(Value::Byte(44)));
        assert_eq!(cast(Value::Double(1e20), tag::INT), Some(Value::Int(i32::MAX)));
        assert_eq!(cast(Value::Int(-1), tag::CHAR), Some(Value::Char(0xffff)));
    }

    #[test]
    fn names_of_types() {
        assert_eq!(
            binary_names("java.util.Map.Entry")[..2],
            ["java.util.Map$Entry", "java.util.Map.Entry"]
        );
        assert_eq!(binary_names("Order"), ["Order"]);
        assert_eq!(erased("Map<String, List<Order>> []"), "Map[]");
        assert_eq!(simple_name("shop.Order$Item"), "Item");
        assert_eq!(simple_name("shop.Order$1"), "Order$1");
    }
}
