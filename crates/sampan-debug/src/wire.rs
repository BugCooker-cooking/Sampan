//! The Java Debug Wire Protocol: packets, and the data inside of them.
//!
//! <https://docs.oracle.com/en/java/javase/21/docs/specs/jdwp/jdwp-protocol.html>

use crate::{Error, Result};
use std::io::{self, Read, Write};

pub const HANDSHAKE: &[u8; 14] = b"JDWP-Handshake";
const HEADER: usize = 11;
const IS_REPLY: u8 = 0x80;
/// No honest packet is larger. A wrong length would otherwise eat all memory.
const MAX_PACKET: usize = 256 * 1024 * 1024;

macro_rules! ids {
    ($($(#[$doc:meta])* $name:ident),*) => {$(
        $(#[$doc])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
        pub struct $name(pub u64);
    )*};
}

ids! {
    /// Anything on the heap, also threads, strings and class loaders. 0 is null.
    ObjectId,
    /// A loaded class, interface or array type.
    TypeId,
    MethodId,
    FieldId,
    /// Only valid until the thread runs again, even if just for a moment.
    FrameId
}

impl ObjectId {
    pub fn is_null(self) -> bool {
        self.0 == 0
    }
}

impl MethodId {
    /// What a frame says whose code was replaced while it was running.
    pub fn is_obsolete(self) -> bool {
        self.0 == 0
    }
}

/// How many bytes the other side uses for each kind of ID.
#[derive(Debug, Clone, Copy)]
pub struct Sizes {
    pub field: u8,
    pub method: u8,
    pub object: u8,
    pub reference: u8,
    pub frame: u8,
}

impl Default for Sizes {
    fn default() -> Self {
        Sizes {
            field: 8,
            method: 8,
            object: 8,
            reference: 8,
            frame: 8,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Value {
    Void,
    Boolean(bool),
    Byte(i8),
    /// A UTF-16 unit, which need not be a character.
    Char(u16),
    Short(i16),
    Int(i32),
    Long(i64),
    Float(f32),
    Double(f64),
    /// The tag tells arrays, strings, threads and others apart.
    Object(u8, ObjectId),
}

impl Value {
    pub const NULL: Value = Value::Object(tag::OBJECT, ObjectId(0));

    pub fn tag(&self) -> u8 {
        match self {
            Value::Void => tag::VOID,
            Value::Boolean(_) => tag::BOOLEAN,
            Value::Byte(_) => tag::BYTE,
            Value::Char(_) => tag::CHAR,
            Value::Short(_) => tag::SHORT,
            Value::Int(_) => tag::INT,
            Value::Long(_) => tag::LONG,
            Value::Float(_) => tag::FLOAT,
            Value::Double(_) => tag::DOUBLE,
            Value::Object(tag, _) => *tag,
        }
    }

    /// The object, unless this is a primitive value or null.
    pub fn object(&self) -> Option<ObjectId> {
        match self {
            Value::Object(_, id) if !id.is_null() => Some(*id),
            _ => None,
        }
    }

    pub fn is_null(&self) -> bool {
        matches!(self, Value::Object(_, id) if id.is_null())
    }
}

pub mod tag {
    pub const ARRAY: u8 = b'[';
    pub const BYTE: u8 = b'B';
    pub const CHAR: u8 = b'C';
    pub const OBJECT: u8 = b'L';
    pub const FLOAT: u8 = b'F';
    pub const DOUBLE: u8 = b'D';
    pub const INT: u8 = b'I';
    pub const LONG: u8 = b'J';
    pub const SHORT: u8 = b'S';
    pub const VOID: u8 = b'V';
    pub const BOOLEAN: u8 = b'Z';
    pub const STRING: u8 = b's';
    pub const THREAD: u8 = b't';
    pub const THREAD_GROUP: u8 = b'g';
    pub const CLASS_LOADER: u8 = b'l';
    pub const CLASS_OBJECT: u8 = b'c';
}

/// A position in the code of a method.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct CodeLocation {
    pub type_tag: u8,
    pub class: TypeId,
    pub method: MethodId,
    pub index: u64,
}

// ---- packets ---------------------------------------------------------------

#[derive(Debug, PartialEq)]
pub enum Packet {
    Command { set: u8, command: u8, data: Vec<u8> },
    Reply { id: u32, error: u16, data: Vec<u8> },
}

impl Packet {
    pub fn read(from: &mut impl Read) -> io::Result<Packet> {
        let mut header = [0u8; HEADER];
        from.read_exact(&mut header)?;
        let length = u32::from_be_bytes([header[0], header[1], header[2], header[3]]) as usize;
        if !(HEADER..=MAX_PACKET).contains(&length) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "a packet with a wrong length",
            ));
        }
        let mut data = vec![0u8; length - HEADER];
        from.read_exact(&mut data)?;
        Ok(if header[8] & IS_REPLY != 0 {
            Packet::Reply {
                id: u32::from_be_bytes([header[4], header[5], header[6], header[7]]),
                error: u16::from_be_bytes([header[9], header[10]]),
                data,
            }
        } else {
            Packet::Command {
                set: header[9],
                command: header[10],
                data,
            }
        })
    }
}

pub fn write_command(to: &mut impl Write, id: u32, set: u8, command: u8, data: &[u8]) -> io::Result<()> {
    let mut packet = Vec::with_capacity(HEADER + data.len());
    packet.extend(((HEADER + data.len()) as u32).to_be_bytes());
    packet.extend(id.to_be_bytes());
    packet.extend([0, set, command]);
    packet.extend(data);
    to.write_all(&packet)
}

// ---- the data inside --------------------------------------------------------

/// Takes the data of a packet apart.
pub struct Reader {
    data: Vec<u8>,
    at: usize,
    sizes: Sizes,
}

impl Reader {
    pub fn new(data: Vec<u8>, sizes: Sizes) -> Self {
        Reader { data, at: 0, sizes }
    }

    fn take(&mut self, n: usize) -> Result<&[u8]> {
        let end = self.at.checked_add(n).ok_or(Error::Malformed)?;
        let part = self.data.get(self.at..end).ok_or(Error::Malformed)?;
        self.at = end;
        Ok(part)
    }

    fn number(&mut self, size: u8) -> Result<u64> {
        Ok(self
            .take(size as usize)?
            .iter()
            .fold(0, |all, b| all << 8 | *b as u64))
    }

    pub fn byte(&mut self) -> Result<u8> {
        Ok(self.take(1)?[0])
    }

    pub fn boolean(&mut self) -> Result<bool> {
        Ok(self.byte()? != 0)
    }

    pub fn int(&mut self) -> Result<i32> {
        Ok(self.number(4)? as u32 as i32)
    }

    pub fn long(&mut self) -> Result<i64> {
        Ok(self.number(8)? as i64)
    }

    /// The length of a list. It comes from outside, so it is not trusted
    /// enough to reserve memory for it.
    pub fn count(&mut self) -> Result<usize> {
        usize::try_from(self.int()?).map_err(|_| Error::Malformed)
    }

    pub fn text(&mut self) -> Result<String> {
        let length = self.count()?;
        Ok(decode_modified_utf8(self.take(length)?))
    }

    pub fn object(&mut self) -> Result<ObjectId> {
        self.number(self.sizes.object).map(ObjectId)
    }

    pub fn reference(&mut self) -> Result<TypeId> {
        self.number(self.sizes.reference).map(TypeId)
    }

    pub fn method(&mut self) -> Result<MethodId> {
        self.number(self.sizes.method).map(MethodId)
    }

    pub fn field(&mut self) -> Result<FieldId> {
        self.number(self.sizes.field).map(FieldId)
    }

    pub fn frame(&mut self) -> Result<FrameId> {
        self.number(self.sizes.frame).map(FrameId)
    }

    pub fn location(&mut self) -> Result<CodeLocation> {
        Ok(CodeLocation {
            type_tag: self.byte()?,
            class: self.reference()?,
            method: self.method()?,
            index: self.number(8)?,
        })
    }

    /// A value that starts with its tag.
    pub fn value(&mut self) -> Result<Value> {
        let tag = self.byte()?;
        self.untagged(tag)
    }

    pub fn untagged(&mut self, tag: u8) -> Result<Value> {
        Ok(match tag {
            tag::VOID => Value::Void,
            tag::BOOLEAN => Value::Boolean(self.boolean()?),
            tag::BYTE => Value::Byte(self.byte()? as i8),
            tag::CHAR => Value::Char(self.number(2)? as u16),
            tag::SHORT => Value::Short(self.number(2)? as u16 as i16),
            tag::INT => Value::Int(self.int()?),
            tag::LONG => Value::Long(self.long()?),
            tag::FLOAT => Value::Float(f32::from_bits(self.number(4)? as u32)),
            tag::DOUBLE => Value::Double(f64::from_bits(self.number(8)?)),
            other => Value::Object(other, self.object()?),
        })
    }

    pub fn list<T>(&mut self, mut read: impl FnMut(&mut Self) -> Result<T>) -> Result<Vec<T>> {
        (0..self.count()?).map(|_| read(self)).collect()
    }
}

/// Puts the data of a packet together.
#[derive(Clone)]
pub struct Writer {
    data: Vec<u8>,
    sizes: Sizes,
}

impl Writer {
    pub fn new(sizes: Sizes) -> Self {
        Writer {
            data: Vec::new(),
            sizes,
        }
    }

    pub fn into_bytes(self) -> Vec<u8> {
        self.data
    }

    fn number(mut self, value: u64, size: u8) -> Self {
        self.data
            .extend(&value.to_be_bytes()[8usize.saturating_sub(size as usize)..]);
        self
    }

    pub fn byte(self, value: u8) -> Self {
        self.number(value as u64, 1)
    }

    pub fn boolean(self, value: bool) -> Self {
        self.byte(value as u8)
    }

    pub fn int(self, value: i32) -> Self {
        self.number(value as u32 as u64, 4)
    }

    pub fn text(self, value: &str) -> Self {
        let bytes = encode_modified_utf8(value);
        let mut out = self.int(bytes.len() as i32);
        out.data.extend(bytes);
        out
    }

    pub fn bytes(mut self, value: &[u8]) -> Self {
        self.data.extend(value);
        self
    }

    pub fn object(self, id: ObjectId) -> Self {
        let size = self.sizes.object;
        self.number(id.0, size)
    }

    pub fn reference(self, id: TypeId) -> Self {
        let size = self.sizes.reference;
        self.number(id.0, size)
    }

    pub fn method(self, id: MethodId) -> Self {
        let size = self.sizes.method;
        self.number(id.0, size)
    }

    pub fn field(self, id: FieldId) -> Self {
        let size = self.sizes.field;
        self.number(id.0, size)
    }

    pub fn frame(self, id: FrameId) -> Self {
        let size = self.sizes.frame;
        self.number(id.0, size)
    }

    pub fn location(self, at: CodeLocation) -> Self {
        self.byte(at.type_tag)
            .reference(at.class)
            .method(at.method)
            .number(at.index, 8)
    }

    pub fn value(self, value: Value) -> Self {
        self.byte(value.tag()).untagged(value)
    }

    pub fn untagged(self, value: Value) -> Self {
        match value {
            Value::Void => self,
            Value::Boolean(v) => self.boolean(v),
            Value::Byte(v) => self.byte(v as u8),
            Value::Char(v) => self.number(v as u64, 2),
            Value::Short(v) => self.number(v as u16 as u64, 2),
            Value::Int(v) => self.int(v),
            Value::Long(v) => self.number(v as u64, 8),
            Value::Float(v) => self.number(v.to_bits() as u64, 4),
            Value::Double(v) => self.number(v.to_bits(), 8),
            Value::Object(_, id) => self.object(id),
        }
    }
}

// ---- text --------------------------------------------------------------------

/// The JVM writes characters outside of the basic plane as two surrogates of
/// three bytes each, and a zero as two bytes. Other programs send plain UTF-8.
fn decode_modified_utf8(bytes: &[u8]) -> String {
    if let Ok(text) = std::str::from_utf8(bytes) {
        return text.to_owned();
    }
    let mut units: Vec<u16> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let next = |n: usize| bytes.get(i + n).map_or(0, |b| (b & 0x3f) as u32);
        let first = bytes[i] as u32;
        let (point, length) = match bytes[i] {
            0x00..=0x7f => (first, 1),
            0xc0..=0xdf => ((first & 0x1f) << 6 | next(1), 2),
            0xe0..=0xef => ((first & 0x0f) << 12 | next(1) << 6 | next(2), 3),
            0xf0..=0xf7 => ((first & 0x07) << 18 | next(1) << 12 | next(2) << 6 | next(3), 4),
            _ => (0xfffd, 1),
        };
        match char::from_u32(point).filter(|_| point > 0xffff) {
            Some(c) => units.extend(c.encode_utf16(&mut [0; 2]).iter()),
            None => units.push(point as u16),
        }
        i += length;
    }
    String::from_utf16_lossy(&units)
}

fn encode_modified_utf8(text: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '\0' => out.extend([0xc0, 0x80]),
            c if (c as u32) > 0xffff => {
                for unit in c.encode_utf16(&mut [0; 2]) {
                    let u = *unit as u32;
                    out.extend([
                        (0xe0 | u >> 12) as u8,
                        (0x80 | u >> 6 & 0x3f) as u8,
                        (0x80 | u & 0x3f) as u8,
                    ]);
                }
            }
            c => out.extend(c.encode_utf8(&mut [0; 4]).as_bytes()),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packets_survive_the_way() {
        let mut sent = Vec::new();
        write_command(&mut sent, 7, 1, 2, b"abc").unwrap();
        assert_eq!(sent.len(), 14);
        let packet = Packet::read(&mut sent.as_slice()).unwrap();
        assert_eq!(
            packet,
            Packet::Command {
                set: 1,
                command: 2,
                data: b"abc".to_vec()
            }
        );
        let reply = [0, 0, 0, 12, 0, 0, 0, 7, 0x80, 0, 20, 9];
        assert_eq!(
            Packet::read(&mut reply.as_slice()).unwrap(),
            Packet::Reply {
                id: 7,
                error: 20,
                data: vec![9]
            }
        );
        let short = [0, 0, 0, 3, 0, 0, 0, 7, 0x80, 0, 20];
        assert!(Packet::read(&mut short.as_slice()).is_err());
    }

    #[test]
    fn values_and_ids() {
        let sizes = Sizes {
            object: 4,
            ..Sizes::default()
        };
        let at = CodeLocation {
            type_tag: 1,
            class: TypeId(5),
            method: MethodId(6),
            index: 7,
        };
        let values = [
            Value::Boolean(true),
            Value::Byte(-1),
            Value::Char(0x8239),
            Value::Short(-2),
            Value::Int(i32::MIN),
            Value::Long(-3),
            Value::Float(1.5),
            Value::Double(-0.25),
            Value::Object(tag::STRING, ObjectId(9)),
            Value::NULL,
        ];
        let mut w = Writer::new(sizes).location(at).text("舢板 🛶\0");
        for v in values {
            w = w.value(v);
        }
        let mut r = Reader::new(w.into_bytes(), sizes);
        assert_eq!(r.location().unwrap(), at);
        assert_eq!(r.text().unwrap(), "舢板 🛶\0");
        for v in values {
            assert_eq!(r.value().unwrap(), v);
        }
        assert!(matches!(r.byte(), Err(Error::Malformed)), "nothing is left");
    }

    #[test]
    fn a_list_that_claims_to_be_endless() {
        let mut r = Reader::new(vec![0x7f, 0xff, 0xff, 0xff, 1], Sizes::default());
        assert!(matches!(r.list(Reader::byte), Err(Error::Malformed)));
        let mut r = Reader::new(vec![0xff, 0xff, 0xff, 0xff], Sizes::default());
        assert!(r.count().is_err());
    }
}
