//! What goes over the socket: frames of a big-endian length, a big-endian
//! message id and a protobuf body, both ways.
//!
//! Protobuf is read here by hand, and only what this crate uses of it. A
//! message is walked field by field over the bytes it arrived in, so a
//! tick costs no allocation, and a field this crate does not know is
//! stepped over: a newer gateway adds fields and nothing here notices.

/// Added to a message's id when its body is protobuf.
const PROTOBUF: u32 = 200;
/// The longest frame taken for one: past this the stream is not a gateway's.
const LONGEST: usize = 64 << 20;

/// A field's value, still in the bytes it came in.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Value<'a> {
    Varint(u64),
    Fixed64(u64),
    Bytes(&'a [u8]),
    Fixed32(u32),
}

impl<'a> Value<'a> {
    pub fn int(self) -> i64 {
        match self {
            Value::Varint(n) | Value::Fixed64(n) => n as i64,
            Value::Fixed32(n) => n as i64,
            Value::Bytes(_) => 0,
        }
    }

    /// A double, unless it is one of the values IB sends for "not set".
    pub fn double(self) -> Option<f64> {
        match self {
            Value::Fixed64(bits) => Some(f64::from_bits(bits)).filter(|n| n.is_finite() && *n != f64::MAX),
            _ => None,
        }
    }

    pub fn text(self) -> &'a str {
        std::str::from_utf8(self.bytes()).unwrap_or("")
    }

    /// A number IB writes as text, as it does every quantity.
    pub fn decimal(self) -> Option<f64> {
        self.text().parse().ok().filter(|n: &f64| n.is_finite() && n.abs() < 1e300)
    }

    pub fn bytes(self) -> &'a [u8] {
        match self {
            Value::Bytes(bytes) => bytes,
            _ => &[],
        }
    }

    /// A message within the message.
    pub fn fields(self) -> Fields<'a> {
        Fields(self.bytes())
    }
}

/// The fields of a message, in the order they were written. Ends at the
/// first byte that is not protobuf.
#[derive(Clone, Copy, Debug)]
pub struct Fields<'a>(pub &'a [u8]);

impl<'a> Fields<'a> {
    fn varint(&mut self) -> Option<u64> {
        let mut value = 0u64;
        for (at, byte) in self.0.iter().take(10).enumerate() {
            value |= u64::from(byte & 0x7f) << (7 * at);
            if byte & 0x80 == 0 {
                self.0 = &self.0[at + 1..];
                return Some(value);
            }
        }
        None
    }

    fn take(&mut self, count: usize) -> Option<&'a [u8]> {
        let (taken, rest) = self.0.split_at_checked(count)?;
        self.0 = rest;
        Some(taken)
    }

    /// The first field tagged `tag`.
    pub fn get(self, tag: u32) -> Option<Value<'a>> {
        let mut fields = self;
        fields.find_map(|(at, value)| (at == tag).then_some(value))
    }
}

impl<'a> Iterator for Fields<'a> {
    type Item = (u32, Value<'a>);

    fn next(&mut self) -> Option<Self::Item> {
        let key = self.varint()?;
        let value = match key & 7 {
            0 => Value::Varint(self.varint()?),
            1 => Value::Fixed64(u64::from_le_bytes(self.take(8)?.try_into().ok()?)),
            2 => {
                let length = usize::try_from(self.varint()?).ok()?;
                Value::Bytes(self.take(length)?)
            }
            5 => Value::Fixed32(u32::from_le_bytes(self.take(4)?.try_into().ok()?)),
            _ => return None,
        };
        Some((u32::try_from(key >> 3).ok()?, value))
    }
}

/// A message being written. Fields go in only when they are set: the
/// gateway reads an absent field as its default.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Body(Vec<u8>);

impl From<&[u8]> for Body {
    fn from(bytes: &[u8]) -> Body {
        Body(bytes.to_vec())
    }
}

impl Body {
    pub fn new() -> Body {
        Body::default()
    }

    fn varint(&mut self, mut value: u64) {
        while value >= 0x80 {
            self.0.push(value as u8 | 0x80);
            value >>= 7;
        }
        self.0.push(value as u8);
    }

    fn key(&mut self, tag: u32, kind: u64) {
        self.varint(u64::from(tag) << 3 | kind);
    }

    pub fn int(mut self, tag: u32, value: i64) -> Body {
        self.key(tag, 0);
        self.varint(value as u64);
        self
    }

    pub fn flag(self, tag: u32, value: bool) -> Body {
        self.int(tag, value.into())
    }

    pub fn double(mut self, tag: u32, value: f64) -> Body {
        self.key(tag, 1);
        self.0.extend(value.to_le_bytes());
        self
    }

    /// Nothing at all when `value` is empty.
    pub fn text(self, tag: u32, value: &str) -> Body {
        match value.is_empty() {
            true => self,
            false => self.raw(tag, value.as_bytes()),
        }
    }

    pub fn message(self, tag: u32, value: &Body) -> Body {
        self.raw(tag, &value.0)
    }

    fn raw(mut self, tag: u32, value: &[u8]) -> Body {
        self.key(tag, 2);
        self.varint(value.len() as u64);
        self.0.extend(value);
        self
    }

    pub fn fields(&self) -> Fields<'_> {
        Fields(&self.0)
    }

    /// The whole frame, as message `id`.
    pub fn frame(&self, id: u32) -> Vec<u8> {
        let mut frame = Vec::with_capacity(8 + self.0.len());
        frame.extend((4 + self.0.len() as u32).to_be_bytes());
        frame.extend((id + PROTOBUF).to_be_bytes());
        frame.extend(&self.0);
        frame
    }
}

/// A message as it arrived: its id, and its body.
#[derive(Clone, Copy, Debug)]
pub struct Message<'a> {
    pub id: u32,
    pub fields: Fields<'a>,
}

impl<'a> Message<'a> {
    /// What a frame holds: `None` for one that is not protobuf, which this
    /// crate never asks for.
    pub fn of(frame: &'a [u8]) -> Option<Message<'a>> {
        let (id, body) = frame.split_first_chunk::<4>()?;
        Some(Message { id: u32::from_be_bytes(*id).checked_sub(PROTOBUF)?, fields: Fields(body) })
    }
}

/// Cuts what the socket gives into frames. The buffer is kept from one
/// read to the next, so a stream of ticks settles into no allocation.
#[derive(Debug, Default)]
pub struct Framer {
    held: Vec<u8>,
    read: usize,
}

/// The stream is not a gateway's: a length no message has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NotFrames;

impl Framer {
    pub fn push(&mut self, bytes: &[u8]) {
        if self.read > 0 {
            self.held.drain(..self.read);
            self.read = 0;
        }
        self.held.extend_from_slice(bytes);
    }

    /// The next whole frame, without its length.
    pub fn cut(&mut self) -> Result<Option<&[u8]>, NotFrames> {
        let rest = &self.held[self.read..];
        let Some((length, rest)) = rest.split_first_chunk::<4>() else { return Ok(None) };
        let length = u32::from_be_bytes(*length) as usize;
        if length > LONGEST {
            return Err(NotFrames);
        }
        if rest.len() < length {
            return Ok(None);
        }
        let start = self.read + 4;
        self.read = start + length;
        Ok(Some(&self.held[start..start + length]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_written_reads_back() {
        let inner = Body::new().text(2, "EUR").double(7, 125_000.0);
        let body = Body::new().int(1, -1).message(2, &inner).flag(6, true).text(9, "");
        let fields = body.fields();
        assert_eq!(fields.get(1).unwrap().int(), -1);
        assert_eq!(fields.get(2).unwrap().fields().get(2).unwrap().text(), "EUR");
        assert_eq!(fields.get(2).unwrap().fields().get(7).unwrap().double(), Some(125_000.0));
        assert_eq!(fields.get(6).unwrap().int(), 1);
        assert!(fields.get(9).is_none(), "an empty text is not sent");
    }

    #[test]
    fn a_double_that_is_not_set_is_none() {
        assert_eq!(Value::Fixed64(f64::MAX.to_bits()).double(), None);
        assert_eq!(Value::Fixed64(f64::NAN.to_bits()).double(), None);
        assert_eq!(Value::Bytes(b"0.25").decimal(), Some(0.25));
        assert_eq!(Value::Bytes(b"").decimal(), None);
    }

    /// Frames come out whole however the socket cuts them.
    #[test]
    fn frames_survive_any_cut() {
        let mut stream = Body::new().int(1, 7).frame(9);
        stream.extend(Body::new().text(4, "a notice").frame(4));
        for cut in 1..stream.len() {
            let (mut framer, mut ids) = (Framer::default(), Vec::new());
            for part in stream.chunks(cut) {
                framer.push(part);
                while let Some(frame) = framer.cut().unwrap() {
                    ids.push(Message::of(frame).unwrap().id);
                }
            }
            assert_eq!(ids, [9, 4], "cut every {cut}");
        }
    }

    #[test]
    fn nonsense_ends_and_never_panics() {
        let mut framer = Framer::default();
        framer.push(b"HTTP/1.1 400");
        assert_eq!(framer.cut(), Err(NotFrames));
        for bytes in [&[0xff; 12][..], &[0x0a, 0x7f, 1], &[0x0b], &[0x09, 1, 2]] {
            assert_eq!(Fields(bytes).count(), 0);
        }
        assert!(Message::of(&[0, 0, 0, 9]).is_none(), "a text message is not read as protobuf");
    }
}
