//! Reads the declarations in a class file. Code is skipped, except for the
//! tables that hold parameter names and line numbers.

use crate::decl::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Malformed;

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Reader { bytes, at: 0 }
    }

    fn take(&mut self, n: usize) -> Result<&'a [u8], Malformed> {
        let end = self.at.checked_add(n).ok_or(Malformed)?;
        let part = self.bytes.get(self.at..end).ok_or(Malformed)?;
        self.at = end;
        Ok(part)
    }

    fn u1(&mut self) -> Result<u8, Malformed> {
        Ok(self.take(1)?[0])
    }

    fn u2(&mut self) -> Result<u16, Malformed> {
        let b = self.take(2)?;
        Ok(u16::from_be_bytes([b[0], b[1]]))
    }

    fn u4(&mut self) -> Result<u32, Malformed> {
        let b = self.take(4)?;
        Ok(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }
}

#[derive(Debug, Clone, Copy)]
enum Constant<'a> {
    Utf8(&'a [u8]),
    Class(u16),
    String(u16),
    NameAndType(u16),
    Number(&'a [u8]),
    Other,
}

struct Pool<'a>(Vec<Constant<'a>>);

impl<'a> Pool<'a> {
    fn read(r: &mut Reader<'a>) -> Result<Self, Malformed> {
        let count = r.u2()? as usize;
        let mut entries = vec![Constant::Other];
        while entries.len() < count {
            let entry = match r.u1()? {
                1 => {
                    let length = r.u2()? as usize;
                    Constant::Utf8(r.take(length)?)
                }
                3 | 4 => Constant::Number(r.take(4)?),
                5 | 6 => {
                    entries.push(Constant::Number(r.take(8)?));
                    // Long and double take up two slots.
                    Constant::Other
                }
                7 => Constant::Class(r.u2()?),
                8 => Constant::String(r.u2()?),
                9..=11 | 17 | 18 => {
                    r.take(4)?;
                    Constant::Other
                }
                12 => {
                    r.u2()?;
                    Constant::NameAndType(r.u2()?)
                }
                15 => {
                    r.take(3)?;
                    Constant::Other
                }
                16 | 19 | 20 => {
                    r.take(2)?;
                    Constant::Other
                }
                _ => return Err(Malformed),
            };
            entries.push(entry);
        }
        Ok(Pool(entries))
    }

    fn text(&self, i: u16) -> &'a str {
        match self.0.get(i as usize) {
            Some(Constant::Utf8(b)) => std::str::from_utf8(b).unwrap_or(""),
            _ => "",
        }
    }

    fn class(&self, i: u16) -> &'a str {
        match self.0.get(i as usize) {
            Some(Constant::Class(name)) => self.text(*name),
            _ => "",
        }
    }
}

/// The parts of a class file the build needs to work incrementally.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Footprint {
    /// `com/acme/Order$Item`
    pub name: String,
    /// `Order.java`
    pub source: Option<String>,
    /// Changes whenever code that uses this class may have to be recompiled.
    pub interface_hash: u64,
    /// Constants are copied into the classes that use them, without a trace.
    /// 0 if there are none that other classes can see.
    pub constants_hash: u64,
    /// Internal names of all classes that are mentioned.
    pub uses: Vec<String>,
}

const ACC_PUBLIC: u16 = 0x1;
const ACC_PRIVATE: u16 = 0x2;
const ACC_PROTECTED: u16 = 0x4;
const ACC_STATIC: u16 = 0x8;
const ACC_FINAL: u16 = 0x10;
const ACC_BRIDGE_OR_VOLATILE: u16 = 0x40;
const ACC_VARARGS: u16 = 0x80;
const ACC_INTERFACE: u16 = 0x200;
const ACC_ABSTRACT: u16 = 0x400;
const ACC_SYNTHETIC: u16 = 0x1000;
const ACC_ANNOTATION: u16 = 0x2000;
const ACC_ENUM: u16 = 0x4000;

fn flags(access: u16) -> Flags {
    let mut out = Flags::empty();
    for (bit, flag) in [
        (ACC_PUBLIC, Flags::PUBLIC),
        (ACC_PRIVATE, Flags::PRIVATE),
        (ACC_PROTECTED, Flags::PROTECTED),
        (ACC_STATIC, Flags::STATIC),
        (ACC_FINAL, Flags::FINAL),
        (ACC_ABSTRACT, Flags::ABSTRACT),
    ] {
        if access & bit != 0 {
            out |= flag;
        }
    }
    out
}

/// `java/util/Map$Entry` to `java.util.Map.Entry`.
pub fn canonical(internal: &str) -> String {
    // A `$` at the start of a name part belongs to the name itself.
    let mut out = String::with_capacity(internal.len());
    let mut previous = '/';
    for c in internal.chars() {
        out.push(match c {
            '/' => '.',
            '$' if previous != '/' && previous != '$' => '.',
            c => c,
        });
        previous = c;
    }
    if out.ends_with('.') {
        out.pop();
        out.push('$');
    }
    out
}

struct Attributes<'a>(Vec<(&'a str, &'a [u8])>);

impl<'a> Attributes<'a> {
    fn read(r: &mut Reader<'a>, pool: &Pool<'a>) -> Result<Self, Malformed> {
        let count = r.u2()?;
        let mut list = Vec::with_capacity(count as usize);
        for _ in 0..count {
            let name = pool.text(r.u2()?);
            let length = r.u4()? as usize;
            list.push((name, r.take(length)?));
        }
        Ok(Attributes(list))
    }

    fn get(&self, name: &str) -> Option<Reader<'a>> {
        self.0
            .iter()
            .find(|(n, _)| *n == name)
            .map(|(_, b)| Reader::new(b))
    }

    fn signature(&self, pool: &Pool<'a>) -> Option<&'a str> {
        self.get("Signature")
            .and_then(|mut r| r.u2().ok())
            .map(|i| pool.text(i))
    }
}

/// Reads a class. Synthetic members, which no source can refer to, are left out.
pub fn read(bytes: &[u8]) -> Result<TypeDecl, Malformed> {
    let mut r = Reader::new(bytes);
    if r.u4()? != 0xCAFE_BABE {
        return Err(Malformed);
    }
    r.u4()?;
    let pool = Pool::read(&mut r)?;
    let access = r.u2()?;
    let internal = pool.class(r.u2()?);
    let superclass = pool.class(r.u2()?);
    let interfaces: Vec<&str> = (0..r.u2()?)
        .map(|_| Ok(pool.class(r.u2()?)))
        .collect::<Result<_, Malformed>>()?;

    let kind = if access & ACC_ANNOTATION != 0 {
        TypeKind::Annotation
    } else if access & ACC_INTERFACE != 0 {
        TypeKind::Interface
    } else if access & ACC_ENUM != 0 {
        TypeKind::Enum
    } else if superclass == "java/lang/Record" {
        TypeKind::Record
    } else {
        TypeKind::Class
    };
    let name = canonical(internal);
    let mut members = Vec::new();
    for callable in [false, true] {
        for _ in 0..r.u2()? {
            members.extend(read_member(&mut r, &pool, &name, kind, callable)?);
        }
    }
    let attributes = Attributes::read(&mut r, &pool)?;

    let mut decl = TypeDecl {
        kind,
        flags: flags(access),
        type_params: Vec::new(),
        superclass: (!superclass.is_empty() && kind != TypeKind::Interface)
            .then(|| TypeRef::new(canonical(superclass))),
        interfaces: interfaces.iter().map(|i| TypeRef::new(canonical(i))).collect(),
        annotations: annotations(&attributes, &pool),
        members,
        span: Span::default(),
        name,
    };
    if let Some(signature) = attributes.signature(&pool) {
        let mut s = Signature::new(signature);
        decl.type_params = s.type_params();
        let declared = s.ty();
        if decl.superclass.is_some() {
            decl.superclass = Some(declared);
        }
        decl.interfaces.clear();
        while !s.rest.is_empty() {
            decl.interfaces.push(s.ty());
        }
    }
    // Nested types have their real modifiers in this table.
    if let Some(mut inner) = attributes.get("InnerClasses") {
        for _ in 0..inner.u2()? {
            let (this, _outer, _name, access) = (inner.u2()?, inner.u2()?, inner.u2()?, inner.u2()?);
            if pool.class(this) == internal {
                decl.flags = flags(access);
            }
        }
    }
    Ok(decl)
}

fn read_member<'a>(
    r: &mut Reader<'a>,
    pool: &Pool<'a>,
    owner: &str,
    owner_kind: TypeKind,
    callable: bool,
) -> Result<Option<Member>, Malformed> {
    let access = r.u2()?;
    let name = pool.text(r.u2()?);
    let descriptor = pool.text(r.u2()?);
    let attributes = Attributes::read(r, pool)?;
    let bridge = callable && access & ACC_BRIDGE_OR_VOLATILE != 0;
    if access & ACC_SYNTHETIC != 0 || bridge || name == "<clinit>" {
        return Ok(None);
    }
    let mut flags = flags(access);
    let signature = attributes.signature(pool);
    let mut s = Signature::new(signature.unwrap_or(descriptor));
    if !callable {
        let kind = if access & ACC_ENUM != 0 {
            MemberKind::EnumConstant
        } else {
            MemberKind::Field
        };
        return Ok(Some(Member {
            name: name.to_owned(),
            kind,
            flags,
            ty: s.ty(),
            params: Vec::new(),
            type_params: Vec::new(),
            throws: Vec::new(),
            annotations: annotations(&attributes, pool),
            span: Span::default(),
        }));
    }

    if access & ACC_VARARGS != 0 {
        flags |= Flags::VARARGS;
    }
    if owner_kind == TypeKind::Interface && access & (ACC_ABSTRACT | ACC_STATIC | ACC_PRIVATE) == 0 {
        flags |= Flags::DEFAULT;
    }
    let type_params = s.type_params();
    let mut types = s.params();
    let ty = s.ty();
    let constructor = name == "<init>";
    // The constructors of enums and inner classes have hidden parameters that
    // only the descriptor lists.
    if constructor && signature.is_none() && owner_kind == TypeKind::Enum {
        types.drain(..types.len().min(2));
    }
    let names = param_names(&attributes, pool, &types, access & ACC_STATIC != 0);
    if names.is_none() {
        flags |= Flags::UNNAMED;
    }
    let names = names.unwrap_or_else(|| invented_names(&types));
    let params = types
        .into_iter()
        .zip(names)
        .map(|(ty, name)| Param::new(name, ty))
        .collect();
    Ok(Some(Member {
        name: if constructor {
            owner.rsplit('.').next().unwrap_or(owner).to_owned()
        } else {
            name.to_owned()
        },
        kind: if constructor {
            MemberKind::Constructor
        } else {
            MemberKind::Method
        },
        flags,
        ty: if constructor { TypeRef::new(owner) } else { ty },
        params,
        type_params,
        throws: thrown(&attributes, pool),
        annotations: annotations(&attributes, pool),
        span: Span::default(),
    }))
}

/// The annotations that are still there when a program runs, without their
/// arguments.
fn annotations(attributes: &Attributes, pool: &Pool) -> Vec<Annotation> {
    fn name(r: &mut Reader, pool: &Pool) -> Result<String, Malformed> {
        let descriptor = pool.text(r.u2()?);
        for _ in 0..r.u2()? {
            r.u2()?;
            skip_value(r, pool)?;
        }
        Ok(canonical(
            descriptor.trim_start_matches('L').trim_end_matches(';'),
        ))
    }
    fn skip_value(r: &mut Reader, pool: &Pool) -> Result<(), Malformed> {
        match r.u1()? {
            b'e' => r.take(4).map(|_| ()),
            b'@' => name(r, pool).map(|_| ()),
            b'[' => (0..r.u2()?).try_for_each(|_| skip_value(r, pool)),
            _ => r.take(2).map(|_| ()),
        }
    }
    let read = || {
        let mut r = attributes.get("RuntimeVisibleAnnotations").ok_or(Malformed)?;
        (0..r.u2()?)
            .map(|_| name(&mut r, pool))
            .collect::<Result<Vec<_>, _>>()
    };
    let names = read().unwrap_or_default().into_iter();
    names
        .map(|name| Annotation {
            name,
            args: String::new(),
        })
        .collect()
}

fn param_names(
    attributes: &Attributes,
    pool: &Pool,
    types: &[TypeRef],
    is_static: bool,
) -> Option<Vec<String>> {
    let listed = || -> Option<Vec<String>> {
        let mut r = attributes.get("MethodParameters")?;
        let count = r.u1().ok()?;
        let all: Vec<String> = (0..count)
            .filter_map(|_| Some((r.u2().ok()?, r.u2().ok()?)))
            .map(|(n, _)| pool.text(n).to_owned())
            .collect();
        (all.len() == types.len() && all.iter().all(|n| !n.is_empty())).then_some(all)
    };
    let debug = || -> Option<Vec<String>> {
        let mut code = attributes.get("Code")?;
        code.take(4).ok()?;
        let length = code.u4().ok()? as usize;
        code.take(length).ok()?;
        let handlers = code.u2().ok()? as usize;
        code.take(handlers * 8).ok()?;
        let inner = Attributes::read(&mut code, pool).ok()?;
        let mut table = inner.get("LocalVariableTable")?;
        let mut by_slot = std::collections::HashMap::new();
        for _ in 0..table.u2().ok()? {
            let (start, _, name, _, slot) = (
                table.u2().ok()?,
                table.u2().ok()?,
                table.u2().ok()?,
                table.u2().ok()?,
                table.u2().ok()?,
            );
            if start == 0 {
                by_slot.entry(slot).or_insert_with(|| pool.text(name).to_owned());
            }
        }
        let mut slot = u16::from(!is_static);
        types
            .iter()
            .map(|t| {
                let name = by_slot.get(&slot).cloned();
                slot += if t.dims == 0 && matches!(t.name.as_str(), "long" | "double") {
                    2
                } else {
                    1
                };
                name
            })
            .collect()
    };
    listed().or_else(debug)
}

/// `(String, List<Order>)` to `(string, list)`, numbered where they repeat.
fn invented_names(types: &[TypeRef]) -> Vec<String> {
    let base: Vec<String> = types
        .iter()
        .map(|t| {
            let simple = t.display();
            let simple = simple.split(['<', '[']).next().unwrap_or("");
            let mut chars = simple.chars();
            let first = chars.next().map(|c| c.to_ascii_lowercase()).unwrap_or('a');
            if t.is_primitive() || simple.len() < 2 {
                first.to_string()
            } else {
                first.to_string() + chars.as_str()
            }
        })
        .collect();
    base.iter()
        .enumerate()
        .map(
            |(i, name)| match base[..i].iter().filter(|n| *n == name).count() {
                0 => name.clone(),
                n => format!("{name}{}", n + 1),
            },
        )
        .collect()
}

fn thrown(attributes: &Attributes, pool: &Pool) -> Vec<TypeRef> {
    let mut out = Vec::new();
    let mut add = || {
        let mut list = attributes.get("Exceptions")?;
        for _ in 0..list.u2().ok()? {
            out.push(TypeRef::new(canonical(pool.class(list.u2().ok()?))));
        }
        Some(())
    };
    add();
    out
}

/// Reads descriptors and generic signatures, which share their syntax.
struct Signature<'a> {
    rest: &'a str,
}

impl<'a> Signature<'a> {
    fn new(text: &'a str) -> Self {
        Signature { rest: text }
    }

    fn eat(&mut self, c: char) -> bool {
        match self.rest.strip_prefix(c) {
            Some(rest) => {
                self.rest = rest;
                true
            }
            None => false,
        }
    }

    fn until(&mut self, stop: &[char]) -> &'a str {
        let end = self.rest.find(stop).unwrap_or(self.rest.len());
        let (part, rest) = self.rest.split_at(end);
        self.rest = rest;
        part
    }

    /// `<T:Ljava/lang/Object;U::Ljava/lang/Runnable;>`
    fn type_params(&mut self) -> Vec<TypeParam> {
        let mut out = Vec::new();
        if !self.eat('<') {
            return out;
        }
        while !self.rest.is_empty() && !self.eat('>') {
            let name = self.until(&[':']).to_owned();
            let mut bound = None;
            while self.eat(':') {
                if !self.rest.starts_with([':', '>']) {
                    let ty = self.ty();
                    bound = bound.or(Some(ty).filter(|t| t.name != "java.lang.Object"));
                }
            }
            out.push(TypeParam { name, bound });
        }
        out
    }

    fn params(&mut self) -> Vec<TypeRef> {
        let mut out = Vec::new();
        if self.eat('(') {
            while !self.rest.is_empty() && !self.eat(')') {
                out.push(self.ty());
            }
        }
        out
    }

    fn ty(&mut self) -> TypeRef {
        let Some(first) = self.rest.chars().next() else {
            return TypeRef::unknown();
        };
        self.rest = &self.rest[first.len_utf8()..];
        match first {
            '[' => {
                let mut element = self.ty();
                element.dims += 1;
                element
            }
            'L' => self.class(),
            'T' => {
                let name = self.until(&[';']);
                self.eat(';');
                TypeRef::new(format!("#{name}"))
            }
            '+' | '-' => TypeRef {
                wild: if first == '+' { Wild::Extends } else { Wild::Super },
                ..self.ty()
            },
            '*' => TypeRef::unknown(),
            primitive => TypeRef::new(match primitive {
                'I' => "int",
                'J' => "long",
                'Z' => "boolean",
                'D' => "double",
                'F' => "float",
                'C' => "char",
                'B' => "byte",
                'S' => "short",
                'V' => "void",
                _ => "?",
            }),
        }
    }

    fn class(&mut self) -> TypeRef {
        let mut name = self.until(&['<', ';', '.']).to_owned();
        let mut args = Vec::new();
        // An inner class can use the parameters of the class around it. Their
        // values follow its own arguments.
        let mut outer = Vec::new();
        loop {
            if self.eat('<') {
                args.clear();
                while !self.rest.is_empty() && !self.eat('>') {
                    args.push(self.ty());
                }
            } else if self.eat('.') {
                name = format!("{name}${}", self.until(&['<', ';', '.']));
                args.append(&mut outer);
                outer = std::mem::take(&mut args);
            } else {
                self.eat(';');
                args.append(&mut outer);
                return TypeRef {
                    name: canonical(&name),
                    args,
                    ..Default::default()
                };
            }
        }
    }
}

/// The lines of the source that have code in this class, counted from 0.
pub fn lines(bytes: &[u8]) -> Result<std::collections::BTreeSet<u32>, Malformed> {
    let mut r = Reader::new(bytes);
    if r.u4()? != 0xCAFE_BABE {
        return Err(Malformed);
    }
    r.u4()?;
    let pool = Pool::read(&mut r)?;
    r.take(6)?;
    let interfaces = r.u2()? as usize;
    r.take(interfaces * 2)?;
    let mut lines = std::collections::BTreeSet::new();
    for _ in 0..2 {
        for _ in 0..r.u2()? {
            let (access, name) = (r.u2()?, pool.text(r.u2()?));
            r.u2()?;
            let attributes = Attributes::read(&mut r, &pool)?;
            // The compiler gives its own methods the line of the class.
            let Some(mut code) = attributes
                .get("Code")
                .filter(|_| access & ACC_SYNTHETIC == 0 || name.starts_with("lambda$"))
            else {
                continue;
            };
            code.take(4)?;
            let length = code.u4()? as usize;
            code.take(length)?;
            let handlers = code.u2()? as usize;
            code.take(handlers * 8)?;
            for (_, table) in Attributes::read(&mut code, &pool)?
                .0
                .iter()
                .filter(|(n, _)| *n == "LineNumberTable")
            {
                let mut table = Reader::new(table);
                for _ in 0..table.u2()? {
                    table.u2()?;
                    lines.insert(u32::from(table.u2()?).saturating_sub(1));
                }
            }
        }
    }
    Ok(lines)
}

/// Extracts what incremental builds compare.
pub fn footprint(bytes: &[u8]) -> Result<Footprint, Malformed> {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut r = Reader::new(bytes);
    if r.u4()? != 0xCAFE_BABE {
        return Err(Malformed);
    }
    r.u4()?;
    let pool = Pool::read(&mut r)?;
    let mut api = DefaultHasher::new();
    let access = r.u2()?;
    let name = pool.class(r.u2()?).to_owned();
    (access, &name, pool.class(r.u2()?)).hash(&mut api);
    for _ in 0..r.u2()? {
        pool.class(r.u2()?).hash(&mut api);
    }
    // Members are hashed one by one and added up, so their order is irrelevant.
    let (mut members, mut values) = (0u64, 0u64);
    for _ in 0..2 {
        for _ in 0..r.u2()? {
            let (access, name, descriptor) = (r.u2()?, pool.text(r.u2()?), pool.text(r.u2()?));
            let attributes = Attributes::read(&mut r, &pool)?;
            if access & (ACC_PRIVATE | ACC_SYNTHETIC) != 0 {
                continue;
            }
            let mut h = DefaultHasher::new();
            (access, name, descriptor, attributes.signature(&pool)).hash(&mut h);
            attributes.get("AnnotationDefault").is_some().hash(&mut h);
            if let Some(mut thrown) = attributes.get("Exceptions") {
                for _ in 0..thrown.u2()? {
                    pool.class(thrown.u2()?).hash(&mut h);
                }
            }
            members = members.wrapping_add(h.finish());
            if let Some(index) = attributes.get("ConstantValue").and_then(|mut a| a.u2().ok()) {
                let mut h = DefaultHasher::new();
                name.hash(&mut h);
                match pool.0.get(index as usize) {
                    Some(Constant::String(s)) => pool.text(*s).hash(&mut h),
                    Some(Constant::Number(n)) => n.hash(&mut h),
                    _ => {}
                }
                values = values.wrapping_add(h.finish());
            }
        }
    }
    let attributes = Attributes::read(&mut r, &pool)?;
    attributes.signature(&pool).hash(&mut api);
    // Whether a `switch` covers everything depends on these.
    if let Some(mut permitted) = attributes.get("PermittedSubclasses") {
        for _ in 0..permitted.u2()? {
            pool.class(permitted.u2()?).hash(&mut api);
        }
    }
    members.hash(&mut api);

    let mut uses = std::collections::BTreeSet::new();
    let mut mention = |text: &str| {
        for part in text.split(['(', ')', '[', ';', '<', '>', ':', '*', '+', '-']) {
            if let Some(class) = part.strip_prefix('L').filter(|c| !c.is_empty()) {
                uses.insert(class.to_owned());
            }
        }
    };
    for constant in &pool.0 {
        match constant {
            Constant::Class(n) => {
                let class = pool.text(*n);
                if class.starts_with('[') {
                    mention(class)
                } else {
                    mention(&format!("L{class}"))
                }
            }
            Constant::NameAndType(descriptor) => mention(pool.text(*descriptor)),
            // Descriptors and signatures of members are plain strings.
            Constant::Utf8(b) if b.contains(&b'L') && b.contains(&b';') => {
                mention(std::str::from_utf8(b).unwrap_or(""))
            }
            _ => {}
        }
    }
    uses.remove(&name);
    let source = attributes
        .get("SourceFile")
        .and_then(|mut a| a.u2().ok())
        .map(|i| pool.text(i).to_owned());
    Ok(Footprint {
        name,
        source,
        interface_hash: api.finish(),
        constants_hash: values,
        uses: uses.into_iter().collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nested_names() {
        assert_eq!(canonical("java/util/Map$Entry"), "java.util.Map.Entry");
        assert_eq!(canonical("com/acme/$Proxy"), "com.acme.$Proxy");
        assert_eq!(canonical("com/acme/Weird$"), "com.acme.Weird$");
    }

    #[test]
    fn generic_signatures() {
        let mut s = Signature::new(
            "<K:Ljava/lang/Object;V::Ljava/lang/Runnable;>(Ljava/util/Map<TK;+TV;>.Entry<TK;>;[[I*)Ljava/util/List<-TK;>;",
        );
        let params = s.type_params();
        assert_eq!(
            params[0],
            TypeParam {
                name: "K".into(),
                bound: None
            }
        );
        assert_eq!(params[1].bound.as_ref().unwrap().name, "java.lang.Runnable");
        let types: Vec<_> = s.params().iter().map(TypeRef::display).collect();
        assert_eq!(types, ["Entry<K, K, V>", "int[][]", "?"]);
        assert_eq!(s.ty().display(), "List<K>");
    }

    #[test]
    fn invented_parameter_names_do_not_repeat() {
        let types = ["java.lang.String", "int", "java.lang.String", "#T"].map(TypeRef::new);
        assert_eq!(invented_names(&types), ["string", "i", "string2", "t"]);
    }

    #[test]
    fn garbage_is_rejected() {
        assert!(read(b"not a class").is_err());
        assert!(lines(b"not a class").is_err());
        assert!(read(&[0xCA, 0xFE, 0xBA, 0xBE, 0, 0, 0, 52, 0, 9, 1]).is_err());
    }
}
