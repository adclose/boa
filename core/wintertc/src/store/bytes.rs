//! Turning a [`JsValueStore`] into bytes and back, for example to keep it in a file.

use super::{JsValueStore, StringStore, ValueStoreInner, unsupported_type};
use boa_engine::JsResult;
use boa_engine::bigint::RawBigInt;
use boa_engine::builtins::array_buffer::AlignedVec;
use boa_engine::builtins::error::ErrorKind;
use boa_engine::builtins::typed_array::TypedArrayKind;
use rustc_hash::FxHashMap;

/// How deep values can be nested. The engine itself allows less.
const MAX_DEPTH: usize = 2_000;

/// The first byte of each value. The numbers can't be changed, as they are saved.
mod tag {
    pub(super) const NULL: u8 = 0;
    pub(super) const UNDEFINED: u8 = 1;
    pub(super) const FALSE: u8 = 2;
    pub(super) const TRUE: u8 = 3;
    pub(super) const FLOAT: u8 = 4;
    /// A number that is a small integer
    pub(super) const INTEGER: u8 = 5;
    /// A string of bytes, which are its code units
    pub(super) const LATIN1: u8 = 6;
    pub(super) const UTF16: u8 = 7;
    pub(super) const BIG_INT: u8 = 8;
    pub(super) const OBJECT: u8 = 9;
    pub(super) const MAP: u8 = 10;
    pub(super) const SET: u8 = 11;
    pub(super) const ARRAY: u8 = 12;
    /// An item that an array doesn't have
    pub(super) const HOLE: u8 = 13;
    pub(super) const DATE: u8 = 14;
    pub(super) const ERROR: u8 = 15;
    pub(super) const REG_EXP: u8 = 16;
    pub(super) const ARRAY_BUFFER: u8 = 17;
    pub(super) const DATA_VIEW: u8 = 18;
    pub(super) const TYPED_ARRAY: u8 = 19;
    pub(super) const PRIMITIVE: u8 = 20;
    /// An object that has been written before
    pub(super) const REFERENCE: u8 = 21;
    /// An array that also has properties, which follow like those of an object
    pub(super) const ARRAY_WITH_FIELDS: u8 = 22;
}

const ARRAY_KINDS: &[(u8, TypedArrayKind)] = &[
    (0, TypedArrayKind::Int8),
    (1, TypedArrayKind::Uint8),
    (2, TypedArrayKind::Uint8Clamped),
    (3, TypedArrayKind::Int16),
    (4, TypedArrayKind::Uint16),
    (5, TypedArrayKind::Int32),
    (6, TypedArrayKind::Uint32),
    (7, TypedArrayKind::BigInt64),
    (8, TypedArrayKind::BigUint64),
    (9, TypedArrayKind::Float32),
    (10, TypedArrayKind::Float64),
    #[cfg(feature = "float16")]
    (11, TypedArrayKind::Float16),
];

const ERROR_KINDS: &[(u8, ErrorKind)] = &[
    (0, ErrorKind::Error),
    (1, ErrorKind::Eval),
    (2, ErrorKind::Type),
    (3, ErrorKind::Range),
    (4, ErrorKind::Reference),
    (5, ErrorKind::Syntax),
    (6, ErrorKind::Uri),
];

#[derive(Default)]
struct Writer {
    bytes: Vec<u8>,
    /// The objects that have been written, by their address
    seen: FxHashMap<usize, u64>,
}

impl Writer {
    /// Small numbers only take a byte.
    fn number(&mut self, mut number: u64) {
        while number >= 0x80 {
            self.bytes.push(number.to_le_bytes()[0] | 0x80);
            number >>= 7;
        }
        self.bytes.push(number.to_le_bytes()[0]);
    }

    fn slice(&mut self, bytes: &[u8]) {
        self.number(bytes.len() as u64);
        self.bytes.extend(bytes);
    }

    fn string(&mut self, StringStore(units): &StringStore) {
        if units.iter().all(|unit| *unit < 0x100) {
            self.bytes.push(tag::LATIN1);
            self.number(units.len() as u64);
            self.bytes
                .extend(units.iter().map(|unit| unit.to_le_bytes()[0]));
        } else {
            self.bytes.push(tag::UTF16);
            self.number(units.len() as u64);
            self.bytes
                .extend(units.iter().flat_map(|unit| unit.to_le_bytes()));
        }
    }

    fn value(&mut self, store: &JsValueStore) -> JsResult<()> {
        let inner = store.0.get().ok_or_else(unsupported_type)?;
        match inner {
            ValueStoreInner::Null => self.bytes.push(tag::NULL),
            ValueStoreInner::Undefined => self.bytes.push(tag::UNDEFINED),
            ValueStoreInner::Boolean(false) => self.bytes.push(tag::FALSE),
            ValueStoreInner::Boolean(true) => self.bytes.push(tag::TRUE),
            ValueStoreInner::Float(number) => {
                // The sign of a negative zero has to be kept.
                #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                let integer = *number as u32;
                if f64::from(integer).to_bits() == number.to_bits() {
                    self.bytes.push(tag::INTEGER);
                    self.number(u64::from(integer));
                } else {
                    self.bytes.push(tag::FLOAT);
                    self.bytes.extend(number.to_le_bytes());
                }
            }
            ValueStoreInner::String(string) => self.string(string),
            ValueStoreInner::BigInt(number) => {
                self.bytes.push(tag::BIG_INT);
                self.slice(&number.to_signed_bytes_le());
            }
            _ => {
                let address = std::ptr::from_ref(store.0.as_ref()).addr();
                if let Some(index) = self.seen.get(&address) {
                    let index = *index;
                    self.bytes.push(tag::REFERENCE);
                    self.number(index);
                    return Ok(());
                }
                self.seen.insert(address, self.seen.len() as u64);
                self.object(inner)?;
            }
        }
        Ok(())
    }

    fn fields(&mut self, fields: &[(StringStore, JsValueStore)]) -> JsResult<()> {
        self.number(fields.len() as u64);
        for (key, value) in fields {
            self.string(key);
            self.value(value)?;
        }
        Ok(())
    }

    fn object(&mut self, inner: &ValueStoreInner) -> JsResult<()> {
        match inner {
            ValueStoreInner::Object(fields) => {
                self.bytes.push(tag::OBJECT);
                self.fields(fields)?;
            }
            ValueStoreInner::Map(entries) => {
                self.bytes.push(tag::MAP);
                self.number(entries.len() as u64);
                for (key, value) in entries {
                    self.value(key)?;
                    self.value(value)?;
                }
            }
            ValueStoreInner::Set(values) => {
                self.bytes.push(tag::SET);
                self.number(values.len() as u64);
                for value in values {
                    self.value(value)?;
                }
            }
            ValueStoreInner::Array { items, fields } => {
                self.bytes.push(if fields.is_empty() {
                    tag::ARRAY
                } else {
                    tag::ARRAY_WITH_FIELDS
                });
                self.number(items.len() as u64);
                for item in items {
                    match item {
                        Some(item) => self.value(item)?,
                        None => self.bytes.push(tag::HOLE),
                    }
                }
                if !fields.is_empty() {
                    self.fields(fields)?;
                }
            }
            ValueStoreInner::Date(time) => {
                self.bytes.push(tag::DATE);
                self.bytes.extend(time.to_le_bytes());
            }
            ValueStoreInner::Error {
                kind,
                message,
                cause,
            } => {
                self.bytes.push(tag::ERROR);
                let known = ERROR_KINDS.iter().find(|(_, other)| other == kind);
                self.bytes.push(known.map_or(0, |(number, _)| *number));
                match message {
                    Some(message) => self.string(message),
                    None => self.bytes.push(tag::HOLE),
                }
                match cause {
                    Some(cause) => self.value(cause)?,
                    None => self.bytes.push(tag::HOLE),
                }
            }
            ValueStoreInner::RegExp { source, flags } => {
                self.bytes.push(tag::REG_EXP);
                self.slice(source.as_bytes());
                self.slice(flags.as_bytes());
            }
            ValueStoreInner::ArrayBuffer(data) => {
                self.bytes.push(tag::ARRAY_BUFFER);
                self.slice(data);
            }
            ValueStoreInner::DataView {
                buffer,
                byte_length,
                byte_offset,
            } => {
                self.bytes.push(tag::DATA_VIEW);
                self.number(*byte_offset);
                self.number(*byte_length);
                self.value(buffer)?;
            }
            ValueStoreInner::TypedArray {
                kind,
                buffer,
                byte_offset,
                length,
            } => {
                let known = ARRAY_KINDS.iter().find(|(_, other)| other == kind);
                let (number, _) = known.ok_or_else(unsupported_type)?;
                self.bytes.extend([tag::TYPED_ARRAY, *number]);
                self.number(*byte_offset);
                self.number(*length);
                self.value(buffer)?;
            }
            ValueStoreInner::Primitive(value) => {
                self.bytes.push(tag::PRIMITIVE);
                self.value(value)?;
            }
            // This is only shared by the threads of a process. The others aren't objects.
            _ => return Err(unsupported_type()),
        }
        Ok(())
    }
}

struct Reader<'a> {
    bytes: &'a [u8],
    seen: Vec<JsValueStore>,
    depth: usize,
}

impl<'a> Reader<'a> {
    fn byte(&mut self) -> Option<u8> {
        self.bytes.split_off_first().copied()
    }

    fn array<const N: usize>(&mut self) -> Option<[u8; N]> {
        self.bytes.split_off(..N)?.try_into().ok()
    }

    fn number(&mut self) -> Option<u64> {
        let mut number = 0;
        for shift in (0..64).step_by(7) {
            let byte = self.byte()?;
            number |= u64::from(byte & 0x7f) << shift;
            if byte < 0x80 {
                return Some(number);
            }
        }
        None
    }

    /// A number of things that follow, which take at least a byte each
    fn count(&mut self) -> Option<usize> {
        let count = usize::try_from(self.number()?).ok()?;
        (count <= self.bytes.len()).then_some(count)
    }

    fn slice(&mut self) -> Option<&'a [u8]> {
        let len = self.count()?;
        self.bytes.split_off(..len)
    }

    fn text(&mut self) -> Option<String> {
        String::from_utf8(self.slice()?.to_vec()).ok()
    }

    fn string(&mut self, tag: u8) -> Option<StringStore> {
        let len = self.count()?;
        match tag {
            tag::LATIN1 => {
                let bytes = self.bytes.split_off(..len)?;
                Some(StringStore(bytes.iter().copied().map(u16::from).collect()))
            }
            tag::UTF16 => {
                let bytes = self.bytes.split_off(..len.checked_mul(2)?)?;
                let units = bytes.as_chunks::<2>().0.iter();
                Some(StringStore(
                    units.map(|unit| u16::from_le_bytes(*unit)).collect(),
                ))
            }
            _ => None,
        }
    }

    fn value(&mut self) -> Option<JsValueStore> {
        let tag = self.byte()?;
        self.value_of(tag)
    }

    /// What a view is for, which can't be the view itself
    fn buffer(&mut self) -> Option<JsValueStore> {
        let is_buffer =
            |value: &JsValueStore| matches!(value.0.get(), Some(ValueStoreInner::ArrayBuffer(_)));
        self.value().filter(is_buffer)
    }

    /// Whether something is missing. Otherwise it follows.
    fn skip_hole(&mut self) -> bool {
        let is_hole = self.bytes.first() == Some(&tag::HOLE);
        if is_hole {
            self.bytes = &self.bytes[1..];
        }
        is_hole
    }

    fn value_of(&mut self, tag: u8) -> Option<JsValueStore> {
        let inner = match tag {
            tag::NULL => ValueStoreInner::Null,
            tag::UNDEFINED => ValueStoreInner::Undefined,
            tag::FALSE => ValueStoreInner::Boolean(false),
            tag::TRUE => ValueStoreInner::Boolean(true),
            tag::FLOAT => ValueStoreInner::Float(f64::from_le_bytes(self.array()?)),
            tag::INTEGER => ValueStoreInner::Float(f64::from(u32::try_from(self.number()?).ok()?)),
            tag::LATIN1 | tag::UTF16 => ValueStoreInner::String(self.string(tag)?),
            tag::BIG_INT => ValueStoreInner::BigInt(RawBigInt::from_signed_bytes_le(self.slice()?)),
            tag::REFERENCE => {
                let index = usize::try_from(self.number()?).ok()?;
                return self.seen.get(index).cloned();
            }
            _ => {
                if self.depth >= MAX_DEPTH {
                    return None;
                }
                // Its content can refer to it.
                let store = JsValueStore::empty();
                self.seen.push(store.clone());
                self.depth += 1;
                let inner = self.object(tag)?;
                self.depth -= 1;
                store.replace(inner);
                return Some(store);
            }
        };
        Some(JsValueStore::new(inner))
    }

    fn fields(&mut self) -> Option<Vec<(StringStore, JsValueStore)>> {
        let mut fields = Vec::new();
        for _ in 0..self.count()? {
            let tag = self.byte()?;
            fields.push((self.string(tag)?, self.value()?));
        }
        Some(fields)
    }

    fn object(&mut self, tag: u8) -> Option<ValueStoreInner> {
        Some(match tag {
            tag::OBJECT => ValueStoreInner::Object(self.fields()?),
            tag::MAP => {
                let mut entries = Vec::new();
                for _ in 0..self.count()? {
                    entries.push((self.value()?, self.value()?));
                }
                ValueStoreInner::Map(entries)
            }
            tag::SET => {
                let mut values = Vec::new();
                for _ in 0..self.count()? {
                    values.push(self.value()?);
                }
                ValueStoreInner::Set(values)
            }
            tag::ARRAY | tag::ARRAY_WITH_FIELDS => {
                let mut items = Vec::new();
                for _ in 0..self.count()? {
                    let is_hole = self.skip_hole();
                    items.push(if is_hole { None } else { Some(self.value()?) });
                }
                let fields = if tag == tag::ARRAY {
                    Vec::new()
                } else {
                    self.fields()?
                };
                ValueStoreInner::Array { items, fields }
            }
            tag::DATE => ValueStoreInner::Date(f64::from_le_bytes(self.array()?)),
            tag::ERROR => {
                let number = self.byte()?;
                let kind = ERROR_KINDS.iter().find(|(other, _)| *other == number)?.1;
                let message = if self.skip_hole() {
                    None
                } else {
                    let tag = self.byte()?;
                    Some(self.string(tag)?)
                };
                let cause = if self.skip_hole() {
                    None
                } else {
                    Some(self.value()?)
                };
                ValueStoreInner::Error {
                    kind,
                    message,
                    cause,
                }
            }
            tag::REG_EXP => ValueStoreInner::RegExp {
                source: self.text()?,
                flags: self.text()?,
            },
            tag::ARRAY_BUFFER => {
                ValueStoreInner::ArrayBuffer(AlignedVec::from_slice(0, self.slice()?))
            }
            tag::DATA_VIEW => {
                let (byte_offset, byte_length) = (self.number()?, self.number()?);
                ValueStoreInner::DataView {
                    buffer: self.buffer()?,
                    byte_length,
                    byte_offset,
                }
            }
            tag::TYPED_ARRAY => {
                let number = self.byte()?;
                let kind = ARRAY_KINDS.iter().find(|(other, _)| *other == number)?.1;
                let (byte_offset, length) = (self.number()?, self.number()?);
                ValueStoreInner::TypedArray {
                    kind,
                    buffer: self.buffer()?,
                    byte_offset,
                    length,
                }
            }
            tag::PRIMITIVE => {
                let tag = self.byte()?;
                // Anything else would be an object, or even this one.
                if !matches!(tag, tag::FALSE..=tag::BIG_INT) {
                    return None;
                }
                ValueStoreInner::Primitive(self.value_of(tag)?)
            }
            _ => return None,
        })
    }
}

impl JsValueStore {
    /// Returns bytes that [`from_bytes`][Self::from_bytes] turns into the same value, also in
    /// later versions.
    ///
    /// # Errors
    /// A `SharedArrayBuffer` can't leave the process.
    pub fn to_bytes(&self) -> JsResult<Vec<u8>> {
        let mut writer = Writer::default();
        writer.value(self)?;
        Ok(writer.bytes)
    }

    /// The value that [`to_bytes`][Self::to_bytes] was called for. The bytes don't have to be
    /// trusted: this is `None` if they are something else.
    #[must_use]
    pub fn from_bytes(bytes: &[u8]) -> Option<Self> {
        let mut reader = Reader {
            bytes,
            seen: Vec::new(),
            depth: 0,
        };
        let value = reader.value()?;
        reader.bytes.is_empty().then_some(value)
    }
}
