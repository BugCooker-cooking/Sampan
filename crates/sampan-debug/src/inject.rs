//! Runs code the compiler has translated, for everything that is too much for
//! [`crate::eval`]: lambdas, streams, loops.
//!
//! The expression is compiled as a method of the class the frame belongs to,
//! so names, generics and private members mean what they mean there. A JVM does
//! not accept new methods for a loaded class, though. So the method and its
//! lambdas are cut out of the class file and put into a class of their own,
//! where the former `this` is simply the first parameter. Every version of the
//! JVM has some way to let such a class use the private members of another one.

use crate::eval::Runner;
use crate::vm::{Target, Type, Vm, signature_of};
use crate::wire::{ObjectId, Value, tag};
use crate::{Error, Result, TroubleCode};
use std::sync::Arc;

/// The name of the method that holds the expression.
pub const METHOD: &str = "sampan$eval";
/// What javac calls the bodies of lambdas in it.
const LAMBDAS: &str = "lambda$sampan$eval$";

/// A class that has to be in the program for the sake of lambdas.
pub struct Helper {
    /// Lies in the same package as the code, so that it can be used there.
    pub name: String,
    pub source: String,
}

impl Helper {
    const SIMPLE_NAME: &str = "Sampan$Lambdas";

    /// The helper for expressions in a class.
    pub fn for_class(class: &str) -> Self {
        let source = include_str!("Lambdas.java").replace("Lambdas", Self::SIMPLE_NAME);
        match class.rsplit_once('.') {
            Some((package, _)) => Helper {
                name: format!("{package}.{}", Self::SIMPLE_NAME),
                source: format!("package {package}; {source}"),
            },
            None => Helper {
                name: Self::SIMPLE_NAME.to_owned(),
                source,
            },
        }
    }
}

/// Puts the method into the program. Returns the class it is in now, which
/// can be called any number of times. The helper is only compiled if there is
/// a lambda, and only once for each package.
pub fn define(
    runner: &Runner,
    host: &Arc<Type>,
    class_file: &[u8],
    number: u32,
    compile: impl FnOnce(&Helper) -> Result<Vec<u8>>,
) -> Result<Arc<Type>> {
    let vm = runner.vm;
    let helper = Helper::for_class(&host.name);
    let name = format!("{}$sampan${number}", host.name);
    let extracted = extract(class_file, &internal(&name), &internal(&helper.name)).ok_or(Error::Malformed)?;
    if extracted.needs_helper {
        define_helper(runner, host, &helper, compile)?;
    }
    let lookup = runner.known(LOOKUP)?;
    let methods = vm.methods(&lookup)?;
    let class = if methods.iter().any(|m| m.name == "defineHiddenClass") {
        define_hidden(runner, host, &extracted.class_file)?
    } else {
        define_anonymous(runner, host, &extracted.class_file)?
    };
    let id = class.object().ok_or(Error::Malformed)?;
    // The program itself has no use for the class and could forget it.
    vm.pin(id, true)?;
    vm.type_of(vm.reflected(id)?)
}

fn internal(name: &str) -> String {
    name.replace('.', "/")
}

const LOOKUP: &str = "java.lang.invoke.MethodHandles$Lookup";

fn constant(vm: &Vm, class: &Arc<Type>, field: &str) -> Result<Value> {
    let fields = vm.fields(class)?;
    let field = fields.iter().find(|f| f.name == field).ok_or(Error::Malformed)?;
    Ok(vm.get_static(class.id, &[field.id])?[0])
}

/// The lookup object that may use everything.
fn trusted(runner: &Runner) -> Result<Value> {
    constant(runner.vm, &runner.known(LOOKUP)?, "IMPL_LOOKUP")
}

/// Since Java 15: a class without a name that belongs to the same nest.
fn define_hidden(runner: &Runner, host: &Arc<Type>, class_file: &[u8]) -> Result<Value> {
    const OPTION: &str = "java.lang.invoke.MethodHandles$Lookup$ClassOption";
    let vm = runner.vm;
    let lookup = runner.call_known(
        LOOKUP,
        "in",
        "(Ljava/lang/Class;)Ljava/lang/invoke/MethodHandles$Lookup;",
        Target::Virtual(trusted(runner)?.object().ok_or(Error::Malformed)?),
        &[vm.class_object(host.id)?],
    )?;
    let option = runner.known(OPTION)?;
    let options = runner.array_type(&option)?;
    let inside = runner.call_known(
        LOOKUP,
        "defineHiddenClass",
        "([BZ[Ljava/lang/invoke/MethodHandles$Lookup$ClassOption;)Ljava/lang/invoke/MethodHandles$Lookup;",
        Target::Virtual(lookup.object().ok_or(Error::Malformed)?),
        &[
            runner.bytes(class_file)?,
            Value::Boolean(true),
            runner.new_array(options.id, &[constant(vm, &option, "NESTMATE")?])?,
        ],
    )?;
    runner.call_known(
        LOOKUP,
        "lookupClass",
        "()Ljava/lang/Class;",
        Target::Virtual(inside.object().ok_or(Error::Malformed)?),
        &[],
    )
}

/// Before that: what lambdas themselves were made of.
fn define_anonymous(runner: &Runner, host: &Arc<Type>, class_file: &[u8]) -> Result<Value> {
    const UNSAFE: &str = "sun.misc.Unsafe";
    let vm = runner.vm;
    let the_unsafe = constant(vm, &runner.known(UNSAFE)?, "theUnsafe")?
        .object()
        .ok_or(Error::Malformed)?;
    let class = runner.call_known(
        UNSAFE,
        "defineAnonymousClass",
        "(Ljava/lang/Class;[B[Ljava/lang/Object;)Ljava/lang/Class;",
        Target::Virtual(the_unsafe),
        &[vm.class_object(host.id)?, runner.bytes(class_file)?, Value::NULL],
    )?;
    // Nothing can be found out about a class before it is initialized.
    runner.call_known(
        UNSAFE,
        "ensureClassInitialized",
        "(Ljava/lang/Class;)V",
        Target::Virtual(the_unsafe),
        &[class],
    )?;
    Ok(class)
}

fn define_helper(
    runner: &Runner,
    host: &Arc<Type>,
    helper: &Helper,
    compile: impl FnOnce(&Helper) -> Result<Vec<u8>>,
) -> Result<()> {
    let vm = runner.vm;
    let loader = vm.class_loader(host.id)?;
    for known in vm.loaded(&signature_of(&helper.name))? {
        if vm.class_loader(known.id)? == loader {
            return Ok(());
        }
    }
    if loader.is_null() {
        return Err(Error::trouble(TroubleCode::Unsupported, &*host.name));
    }
    let class_file = compile(helper)?;
    runner.call_known(
        "java.lang.ClassLoader",
        "defineClass",
        "(Ljava/lang/String;[BII)Ljava/lang/Class;",
        Target::Virtual(loader),
        &[
            runner.string(&helper.name)?,
            runner.bytes(&class_file)?,
            Value::Int(0),
            Value::Int(class_file.len() as i32),
        ],
    )?;
    let class = runner.call_known(
        "java.lang.Class",
        "forName",
        "(Ljava/lang/String;ZLjava/lang/ClassLoader;)Ljava/lang/Class;",
        Target::Static,
        &[
            runner.string(&helper.name)?,
            Value::Boolean(true),
            Value::Object(tag::CLASS_LOADER, loader),
        ],
    )?;
    let ty = vm.type_of(vm.reflected(class.object().ok_or(Error::Malformed)?)?)?;
    let fields = vm.fields(&ty)?;
    let field = fields
        .iter()
        .find(|f| f.name == "trusted")
        .ok_or(Error::Malformed)?;
    vm.set_static(ty.id, field.id, trusted(runner)?)
}

/// Calls the method with the former `this`, if there was one, and the locals.
pub fn call(runner: &Runner, class: &Arc<Type>, this: Option<ObjectId>, locals: &[Value]) -> Result<Value> {
    let methods = runner.vm.methods(class)?;
    let method = methods
        .iter()
        .find(|m| m.name == METHOD)
        .ok_or(Error::Malformed)?;
    let this = this.map(|this| Value::Object(tag::OBJECT, this));
    let args: Vec<Value> = this.into_iter().chain(locals.iter().copied()).collect();
    runner.call(class, method, Target::Static, &args)
}

// ---- the class file --------------------------------------------------------------

const UTF8: u8 = 1;
const CLASS: u8 = 7;
const METHOD_REF: u8 = 10;
const INTERFACE_METHOD_REF: u8 = 11;
const NAME_AND_TYPE: u8 = 12;
const METHOD_HANDLE: u8 = 15;
const INVOKE_STATIC: u8 = 6;

const IS_STATIC: u16 = 0x8;

struct Input<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Input<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let part = self.bytes.get(self.at..self.at.checked_add(n)?)?;
        self.at += n;
        Some(part)
    }

    fn u1(&mut self) -> Option<u8> {
        self.take(1).map(|b| b[0])
    }

    fn u2(&mut self) -> Option<u16> {
        self.take(2).map(|b| u16::from_be_bytes([b[0], b[1]]))
    }

    fn u4(&mut self) -> Option<u32> {
        self.take(4).map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn attributes(&mut self) -> Option<Vec<(u16, &'a [u8])>> {
        (0..self.u2()?)
            .map(|_| {
                let name = self.u2()?;
                let length = self.u4()? as usize;
                Some((name, self.take(length)?))
            })
            .collect()
    }
}

/// The constant pool. Entries keep their numbers; new ones go to the end.
struct Constants {
    /// Each entry with its tag. Long and double take up two places, the second
    /// of which is empty.
    entries: Vec<Vec<u8>>,
}

impl Constants {
    fn read(input: &mut Input) -> Option<Self> {
        let count = input.u2()? as usize;
        let mut entries: Vec<Vec<u8>> = vec![Vec::new()];
        while entries.len() < count {
            let tag = input.u1()?;
            let mut entry = vec![tag];
            let length = match tag {
                UTF8 => {
                    let length = input.u2()?;
                    entry.extend(length.to_be_bytes());
                    length as usize
                }
                5 | 6 => 8,
                3 | 4 | 9..=12 | 17 | 18 => 4,
                METHOD_HANDLE => 3,
                CLASS | 8 | 16 | 19 | 20 => 2,
                _ => return None,
            };
            entry.extend(input.take(length)?);
            entries.push(entry);
            if matches!(tag, 5 | 6) {
                entries.push(Vec::new());
            }
        }
        Some(Constants { entries })
    }

    fn entry(&self, index: u16, tag: u8) -> Option<&[u8]> {
        let entry = self.entries.get(index as usize)?;
        (entry.first() == Some(&tag)).then(|| &entry[1..])
    }

    fn text(&self, index: u16) -> &str {
        self.entry(index, UTF8)
            .and_then(|e| std::str::from_utf8(&e[2..]).ok())
            .unwrap_or("")
    }

    fn class(&self, index: u16) -> &str {
        self.entry(index, CLASS)
            .map_or("", |e| self.text(u16::from_be_bytes([e[0], e[1]])))
    }

    fn add(&mut self, tag: u8, data: &[u8]) -> u16 {
        let entry: Vec<u8> = std::iter::once(tag).chain(data.iter().copied()).collect();
        let found = self.entries.iter().position(|e| *e == entry);
        found.unwrap_or_else(|| {
            self.entries.push(entry);
            self.entries.len() - 1
        }) as u16
    }

    fn add_text(&mut self, text: &str) -> u16 {
        let mut data = (text.len() as u16).to_be_bytes().to_vec();
        data.extend(text.as_bytes());
        self.add(UTF8, &data)
    }

    fn add_class(&mut self, name: &str) -> u16 {
        let name = self.add_text(name);
        self.add(CLASS, &name.to_be_bytes())
    }

    fn add_pair(&mut self, tag: u8, a: u16, b: u16) -> u16 {
        let [a, b] = [a.to_be_bytes(), b.to_be_bytes()];
        self.add(tag, &[a[0], a[1], b[0], b[1]])
    }

    /// Class, name and descriptor of a method reference.
    fn method(&self, index: u16) -> Option<(&str, &str, &str)> {
        let entry = self
            .entry(index, METHOD_REF)
            .or_else(|| self.entry(index, INTERFACE_METHOD_REF))?;
        let pair = self.entry(u16::from_be_bytes([entry[2], entry[3]]), NAME_AND_TYPE)?;
        Some((
            self.class(u16::from_be_bytes([entry[0], entry[1]])),
            self.text(u16::from_be_bytes([pair[0], pair[1]])),
            self.text(u16::from_be_bytes([pair[2], pair[3]])),
        ))
    }
}

fn is_ours(method: &str) -> bool {
    method == METHOD || method.starts_with(LAMBDAS)
}

/// Writes `this` down as the first parameter.
fn with_this(descriptor: &str, host: &str) -> String {
    format!("(L{host};{}", descriptor.trim_start_matches('('))
}

struct Extracted {
    class_file: Vec<u8>,
    needs_helper: bool,
}

/// Cuts the method and its lambdas out of a class file. The helper takes the
/// place of the JDK's factory for lambdas.
fn extract(class_file: &[u8], name: &str, helper: &str) -> Option<Extracted> {
    const FACTORY: &str = "java/lang/invoke/LambdaMetafactory";
    let mut input = Input {
        bytes: class_file,
        at: 0,
    };
    let head = input.take(8)?;
    let mut constants = Constants::read(&mut input)?;
    input.u2()?;
    let host = constants.class(input.u2()?).to_owned();
    input.u2()?;
    for _ in 0..input.u2()? {
        input.u2()?;
    }
    // Fields.
    for _ in 0..input.u2()? {
        input.take(6)?;
        input.attributes()?;
    }
    let mut methods = Vec::new();
    let mut private = Vec::new();
    for _ in 0..input.u2()? {
        const PRIVATE: u16 = 0x2;
        let (flags, method, descriptor) = (input.u2()?, input.u2()?, input.u2()?);
        let attributes = input.attributes()?;
        let method_name = constants.text(method).to_owned();
        let descriptor = constants.text(descriptor).to_owned();
        if is_ours(&method_name) {
            let code = attributes.iter().find(|(n, _)| constants.text(*n) == "Code")?.1;
            methods.push((flags, method_name, descriptor, code));
        } else if flags & PRIVATE != 0 && !method_name.starts_with('<') {
            private.push((method_name, descriptor));
        }
    }
    let bootstrap = input
        .attributes()?
        .into_iter()
        .find(|(n, _)| constants.text(*n) == "BootstrapMethods");

    let this_class = constants.add_class(name);
    let super_class = constants.add_class("java/lang/Object");
    let is_static = |wanted: &str| {
        methods
            .iter()
            .find(|(_, n, _, _)| n == wanted)
            .is_none_or(|(flags, _, _, _)| flags & IS_STATIC != 0)
    };

    // Lambdas are found through method handles.
    let mut needs_helper = false;
    for i in 1..constants.entries.len() {
        let Some(handle) = constants.entry(i as u16, METHOD_HANDLE) else {
            continue;
        };
        let Some((class, method, descriptor)) = constants.method(u16::from_be_bytes([handle[1], handle[2]]))
        else {
            continue;
        };
        let (new_class, descriptor) = if class == FACTORY {
            needs_helper = true;
            (helper, descriptor.to_owned())
        } else if class != host || !method.starts_with(LAMBDAS) {
            continue;
        } else if is_static(method) {
            (name, descriptor.to_owned())
        } else {
            (name, with_this(descriptor, &host))
        };
        let method = method.to_owned();
        let class = constants.add_class(new_class);
        let (method, descriptor) = (constants.add_text(&method), constants.add_text(&descriptor));
        let pair = constants.add_pair(NAME_AND_TYPE, method, descriptor);
        let [a, b] = constants.add_pair(METHOD_REF, class, pair).to_be_bytes();
        constants.entries[i] = vec![METHOD_HANDLE, INVOKE_STATIC, a, b];
    }

    let code_name = constants.add_text("Code");
    let frames_name = constants.add_text("StackMapTable");
    let mut body: Vec<u8> = Vec::new();
    for (flags, method, descriptor, code) in &methods {
        const PUBLIC: u16 = 0x1;
        let descriptor = if flags & IS_STATIC != 0 {
            descriptor.clone()
        } else {
            with_this(descriptor, &host)
        };
        let (method, descriptor) = (constants.add_text(method), constants.add_text(&descriptor));
        let code = copy_code(code, &constants, &host, &private, frames_name)?;
        for n in [PUBLIC | IS_STATIC, method, descriptor, 1, code_name] {
            body.extend(n.to_be_bytes());
        }
        body.extend((code.len() as u32).to_be_bytes());
        body.extend(code);
    }

    let mut out = head.to_vec();
    out.extend(u16::try_from(constants.entries.len()).ok()?.to_be_bytes());
    out.extend(constants.entries.iter().flatten());
    const FLAGS: u16 = 0x31; // public, final, super
    let no_interfaces_or_fields = [0u16; 2];
    for n in [FLAGS, this_class, super_class]
        .into_iter()
        .chain(no_interfaces_or_fields)
    {
        out.extend(n.to_be_bytes());
    }
    out.extend((methods.len() as u16).to_be_bytes());
    out.extend(body);
    out.extend((bootstrap.is_some() as u16).to_be_bytes());
    if let Some((name, data)) = bootstrap {
        out.extend(name.to_be_bytes());
        out.extend((data.len() as u32).to_be_bytes());
        out.extend(data);
    }
    Some(Extracted {
        class_file: out,
        needs_helper,
    })
}

/// Copies the code of a method. Of its tables only the one for the verifier is
/// needed.
fn copy_code(
    code: &[u8],
    constants: &Constants,
    host: &str,
    private: &[(String, String)],
    frames_name: u16,
) -> Option<Vec<u8>> {
    const INVOKE_VIRTUAL: u8 = 0xb6;
    const INVOKE_SPECIAL: u8 = 0xb7;
    let mut input = Input { bytes: code, at: 0 };
    let mut out = input.take(4)?.to_vec();
    let length = input.u4()? as usize;
    let mut instructions = input.take(length)?.to_vec();
    // Up to Java 10 private methods are called in a way that only their own
    // class may use.
    let mut at = 0;
    while at < instructions.len() {
        if instructions[at] == INVOKE_SPECIAL {
            let index = u16::from_be_bytes([*instructions.get(at + 1)?, *instructions.get(at + 2)?]);
            if let Some((class, name, descriptor)) = constants.method(index)
                && class == host
                && private.iter().any(|(n, d)| n == name && d == descriptor)
            {
                instructions[at] = INVOKE_VIRTUAL;
            }
        }
        at += instruction_length(&instructions, at)?;
    }
    out.extend((length as u32).to_be_bytes());
    out.extend(instructions);
    let handlers = input.u2()?;
    out.extend(handlers.to_be_bytes());
    out.extend(input.take(handlers as usize * 8)?);
    let frames = input
        .attributes()?
        .into_iter()
        .find(|(n, _)| constants.text(*n) == "StackMapTable");
    out.extend((frames.is_some() as u16).to_be_bytes());
    if let Some((_, data)) = frames {
        out.extend(frames_name.to_be_bytes());
        out.extend((data.len() as u32).to_be_bytes());
        out.extend(data);
    }
    Some(out)
}

/// The instruction at a position together with its operands.
fn instruction_length(code: &[u8], at: usize) -> Option<usize> {
    let word = |at: usize| -> Option<i64> {
        let b = code.get(at..at + 4)?;
        Some(i32::from_be_bytes([b[0], b[1], b[2], b[3]]).into())
    };
    Some(match code[at] {
        // bipush, ldc, loads, stores, ret, newarray
        0x10 | 0x12 | 0x15..=0x19 | 0x36..=0x3a | 0xa9 | 0xbc => 2,
        // sipush, ldc_w, iinc, jumps, fields, calls, new, anewarray, casts
        0x11 | 0x13 | 0x14 | 0x84 | 0x99..=0xa8 | 0xb2..=0xb8 | 0xbb | 0xbd | 0xc0 | 0xc1 | 0xc6 | 0xc7 => 3,
        0xc5 => 4,
        0xb9 | 0xba | 0xc8 | 0xc9 => 5,
        // tableswitch and lookupswitch are padded to a multiple of four.
        0xaa => {
            let start = (at + 4) & !3;
            let (low, high) = (word(start + 4)?, word(start + 8)?);
            start - at + 12 + usize::try_from(high - low + 1).ok()? * 4
        }
        0xab => {
            let start = (at + 4) & !3;
            start - at + 8 + usize::try_from(word(start + 4)?).ok()? * 8
        }
        0xc4 => match code.get(at + 1)? {
            0x84 => 6,
            _ => 4,
        },
        _ => 1,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn instructions_with_operands() {
        // At 0 the switch starts behind three bytes of padding.
        let mut table = vec![0xaa, 0, 0, 0];
        for n in [0i32, 1, 3, 10, 20, 30] {
            table.extend(n.to_be_bytes());
        }
        assert_eq!(instruction_length(&table, 0), Some(table.len()));
        let mut lookup = vec![0, 0xab, 0, 0];
        for n in [0i32, 2, 1, 10, 2, 20] {
            lookup.extend(n.to_be_bytes());
        }
        assert_eq!(instruction_length(&lookup, 1), Some(lookup.len() - 1));
        assert_eq!(instruction_length(&[0xc4, 0x84, 0, 1, 0, 2], 0), Some(6));
        assert_eq!(instruction_length(&[0x2a], 0), Some(1));
    }

    #[test]
    fn the_helper_lies_next_to_the_class() {
        let helper = Helper::for_class("shop.Order$Item");
        assert_eq!(helper.name, "shop.Sampan$Lambdas");
        assert!(helper.source.starts_with("package shop; import "));
        assert!(helper.source.contains("public final class Sampan$Lambdas "));
        assert_eq!(Helper::for_class("Main").name, "Sampan$Lambdas");
    }

    #[test]
    fn the_former_object_becomes_a_parameter() {
        assert_eq!(with_this("(I)V", "shop/Order"), "(Lshop/Order;I)V");
        assert!(is_ours("lambda$sampan$eval$0") && is_ours(METHOD) && !is_ours("lambda$main$0"));
    }
}
