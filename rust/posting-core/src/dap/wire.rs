//! One DAP request per frame. Never send input or parser diagnostics to stderr.
use serde::de::{self, DeserializeSeed, Deserializer, MapAccess, SeqAccess, Visitor};
use serde_json::{Map, Value};
use std::fmt;
use std::io::{self, BufRead, Read, Write};

const MAX_HEADER: usize = 1024;
const MAX_BODY: usize = 64 * 1024;
const INVALID_FRAME: &str = "DAP_INVALID_FRAME";
const INVALID_REQUEST: &str = "DAP_INVALID_REQUEST";
const LIMIT: &str = "DAP_LIMIT";
const IO: &str = "DAP_IO";

pub(super) struct Request {
    pub(super) seq: u32,
    pub(super) command: String,
    pub(super) arguments: Value,
}

fn read_error(error: io::Error) -> &'static str {
    match error.kind() {
        io::ErrorKind::UnexpectedEof => INVALID_FRAME,
        _ => IO,
    }
}

pub(super) fn read(reader: &mut impl BufRead) -> Result<Option<Request>, &'static str> {
    // Reserve two bytes for the empty line after the sole supported header.
    let mut header = Vec::new();
    let n = reader
        .by_ref()
        .take((MAX_HEADER - 2) as u64)
        .read_until(b'\n', &mut header)
        .map_err(read_error)?;
    if n == 0 {
        return Ok(None);
    }
    if n == MAX_HEADER - 2 && !header.ends_with(b"\n") {
        return Err(LIMIT);
    }
    let (name, value) = std::str::from_utf8(&header)
        .ok()
        .and_then(|line| line.strip_suffix("\r\n"))
        .and_then(|line| line.split_once(':'))
        .ok_or(INVALID_FRAME)?;
    let value = value.trim_matches([' ', '\t']);
    if !name.eq_ignore_ascii_case("Content-Length")
        || value.is_empty()
        || value.starts_with('0')
        || !value.bytes().all(|b| b.is_ascii_digit())
    {
        return Err(INVALID_FRAME);
    }
    let len = value
        .parse::<usize>()
        .ok()
        .filter(|&len| len <= MAX_BODY)
        .ok_or(LIMIT)?;
    let mut separator = [0; 2];
    reader.read_exact(&mut separator).map_err(read_error)?;
    if separator != *b"\r\n" {
        return Err(INVALID_FRAME);
    }
    let mut body = vec![0; len];
    reader.read_exact(&mut body).map_err(read_error)?;
    request(&body).map(Some)
}

fn request(body: &[u8]) -> Result<Request, &'static str> {
    let mut decoder = serde_json::Deserializer::from_slice(body);
    let Value::Object(mut fields) = UniqueJson
        .deserialize(&mut decoder)
        .map_err(|_| INVALID_REQUEST)?
    else {
        return Err(INVALID_REQUEST);
    };
    decoder.end().map_err(|_| INVALID_REQUEST)?;
    let seq = fields
        .remove("seq")
        .and_then(|v| v.as_u64())
        .filter(|n| (1..=i32::MAX as u64).contains(n))
        .ok_or(INVALID_REQUEST)?;
    let Some(Value::String(command)) = fields.remove("command") else {
        return Err(INVALID_REQUEST);
    };
    let arguments = fields
        .remove("arguments")
        .unwrap_or_else(|| Value::Object(Map::new()));
    if fields.len() != 1
        || !fields.get("type").is_some_and(|kind| kind == "request")
        || !arguments.is_object()
        || !(1..=64).contains(&command.len())
        || command.as_bytes()[0].is_ascii_digit()
        || !command
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_')
    {
        return Err(INVALID_REQUEST);
    }
    Ok(Request {
        seq: seq as u32,
        command,
        arguments,
    })
}

// Deserializing directly into Value would silently replace duplicate keys.
// Apply the same check inside arrays and compare keys after JSON unescaping.
struct UniqueJson;

impl<'de> DeserializeSeed<'de> for UniqueJson {
    type Value = Value;

    fn deserialize<D: Deserializer<'de>>(self, decoder: D) -> Result<Value, D::Error> {
        decoder.deserialize_any(self)
    }
}

impl<'de> Visitor<'de> for UniqueJson {
    type Value = Value;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("JSON with unique keys")
    }

    fn visit_unit<E>(self) -> Result<Value, E> {
        Ok(Value::Null)
    }

    fn visit_bool<E>(self, v: bool) -> Result<Value, E> {
        Ok(v.into())
    }

    fn visit_i64<E>(self, v: i64) -> Result<Value, E> {
        Ok(v.into())
    }

    fn visit_u64<E>(self, v: u64) -> Result<Value, E> {
        Ok(v.into())
    }

    fn visit_f64<E>(self, v: f64) -> Result<Value, E> {
        Ok(v.into())
    }

    fn visit_str<E>(self, v: &str) -> Result<Value, E> {
        Ok(v.into())
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut items: A) -> Result<Value, A::Error> {
        let mut array = Vec::new();
        while let Some(item) = items.next_element_seed(UniqueJson)? {
            array.push(item);
        }
        Ok(Value::Array(array))
    }

    fn visit_map<A: MapAccess<'de>>(self, mut entries: A) -> Result<Value, A::Error> {
        let mut object = Map::new();
        while let Some(key) = entries.next_key::<String>()? {
            if object.contains_key(&key) {
                return Err(de::Error::custom("duplicate key"));
            }
            object.insert(key, entries.next_value_seed(UniqueJson)?);
        }
        Ok(Value::Object(object))
    }
}

pub(super) fn write(writer: &mut impl Write, message: &Value) -> Result<(), &'static str> {
    // A fixed slice bounds serialization and prevents sending a partial oversized frame.
    let mut body = vec![0; MAX_BODY];
    let mut cursor = io::Cursor::new(body.as_mut_slice());
    serde_json::to_writer(&mut cursor, message).map_err(|_| LIMIT)?;
    let len = cursor.position() as usize;
    write!(writer, "Content-Length: {len}\r\n\r\n").map_err(|_| IO)?;
    publish(writer, &body[..len])
}

pub(super) fn publish(writer: &mut impl Write, bytes: &[u8]) -> Result<(), &'static str> {
    writer.write_all(bytes).map_err(|_| IO)?;
    loop {
        match writer.flush() {
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            result => return result.map_err(|_| IO),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::io::BufReader;

    const FIRST: &str = r#"{"seq":1,"type":"request","command":"initialize"}"#;

    fn frame(body: impl AsRef<[u8]>) -> Vec<u8> {
        let body = body.as_ref();
        let mut bytes = format!("Content-Length: {}\r\n\r\n", body.len()).into_bytes();
        bytes.extend_from_slice(body);
        bytes
    }

    // Interrupt the first attempt at each byte and at flushing.
    struct Choppy<T> {
        inner: T,
        interrupted: bool,
        flushes: usize,
    }

    impl<T> Choppy<T> {
        fn new(inner: T) -> Self {
            Self {
                inner,
                interrupted: false,
                flushes: 0,
            }
        }

        fn step(&mut self) -> io::Result<()> {
            self.interrupted = !self.interrupted;
            if self.interrupted {
                return Err(io::ErrorKind::Interrupted.into());
            }
            Ok(())
        }
    }

    impl<T: Read> Read for Choppy<T> {
        fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
            self.step()?;
            let n = bytes.len().min(1);
            self.inner.read(&mut bytes[..n])
        }
    }

    impl<T: Write> Write for Choppy<T> {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.step()?;
            self.inner.write(&bytes[..bytes.len().min(1)])
        }

        fn flush(&mut self) -> io::Result<()> {
            self.flushes += 1;
            self.step()?;
            self.inner.flush()
        }
    }

    #[test]
    fn two_frames_with_unicode_one_byte_io_and_clean_eof() {
        let arguments = json!({"путь": "📄 Накладная.bsl\r\n", "data": [null, true, -1, 1.5]});
        let second = json!({
            "seq": i32::MAX, "type": "request", "command": "setBreakpoints",
            "arguments": arguments
        });
        let mut output = Choppy::new(Vec::new());
        write(&mut output, &second).unwrap();
        assert_eq!(output.inner, frame(second.to_string()));
        assert_eq!(output.flushes, 2);

        let bytes = [frame(FIRST), output.inner].concat();
        let mut input = BufReader::with_capacity(1, Choppy::new(bytes.as_slice()));
        let first = read(&mut input).unwrap().unwrap();
        assert_eq!(first.seq, 1);
        assert_eq!(first.command, "initialize");
        assert_eq!(first.arguments, json!({}));
        let next = read(&mut input).unwrap().unwrap();
        assert_eq!(next.seq, i32::MAX as u32);
        assert_eq!(next.command, "setBreakpoints");
        assert_eq!(next.arguments, arguments);
        assert!(read(&mut input).unwrap().is_none());
    }

    #[test]
    fn only_eof_between_frames_is_clean() {
        let bytes = frame(FIRST);
        assert!(read(&mut &bytes[..0]).unwrap().is_none());
        for end in 1..bytes.len() {
            assert_eq!(read(&mut &bytes[..end]).err(), Some(INVALID_FRAME));
        }
    }

    #[test]
    fn rejects_missing_malformed_and_repeated_headers() {
        for input in [
            "\r\n",
            "Content-Length: 2\n\n{}",
            "Content-Length: 2\r\n\n{}",
            "Length: 2\r\n\r\n{}",
            "Content-Length: 2\r\ncontent-length: 2\r\n\r\n{}",
            "Content-Length: 2\r\nX: 1\r\n\r\n{}",
            "Content-Length: \r\n\r\n",
            "Content-Length: -1\r\n\r\n",
            "Content-Length: +2\r\n\r\n{}",
            "Content-Length: 0\r\n\r\n",
            "Content-Length: 02\r\n\r\n{}",
            "Content-Length: 2 2\r\n\r\n{}",
        ] {
            assert_eq!(read(&mut input.as_bytes()).err(), Some(INVALID_FRAME));
        }
    }

    #[test]
    fn bounded_header_and_body_in_both_directions() {
        let padding = MAX_HEADER - (frame(FIRST).len() - FIRST.len());
        let exact = format!(
            "Content-Length: {}{}\r\n\r\n{FIRST}",
            " ".repeat(padding),
            FIRST.len()
        );
        assert!(read(&mut exact.as_bytes()).unwrap().is_some());
        for input in [
            "x".repeat(MAX_HEADER),
            format!("Content-Length: {}\r\n\r\n", MAX_BODY + 1),
            "Content-Length: 18446744073709551616\r\n\r\n".to_owned(),
        ] {
            assert_eq!(read(&mut input.as_bytes()).err(), Some(LIMIT));
        }
        let mut message = json!({"seq":1,"type":"request","command":"launch","arguments":{"s":""}});
        let size = MAX_BODY - message.to_string().len();
        message["arguments"]["s"] = Value::String("x".repeat(size));
        let mut output = Vec::new();
        write(&mut output, &message).unwrap();
        assert_eq!(output, frame(message.to_string()));
        assert!(read(&mut output.as_slice()).unwrap().is_some());
        message["arguments"]["s"] = Value::String("x".repeat(size + 1));
        output.clear();
        assert_eq!(write(&mut output, &message), Err(LIMIT));
        assert!(output.is_empty());
        assert_eq!(write(&mut &mut [0u8; 4][..], &message["seq"]), Err(IO));
    }

    #[test]
    fn rejects_invalid_envelopes_and_duplicate_decoded_keys() {
        for body in [
            "null",
            r#"[1,"request","next",{}]"#,
            r#"{"seq":1,"command":"next"}"#,
            r#"{"seq":1,"type":"response","command":"next"}"#,
            r#"{"seq":1,"type":"request","command":"next","extra":1}"#,
            r#"{"seq":1,"type":"request","command":"next","arguments":null}"#,
            r#"{"seq":1,"type":"request","command":"next","arguments":[]}"#,
            r#"{"seq":1,"seq":2,"type":"request","command":"next"}"#,
            r#"{"seq":1,"type":"request","command":"next","\u0063ommand":"next"}"#,
            r#"{"seq":1,"type":"request","command":"next","arguments":{"a":1,"a":1}}"#,
            r#"{"seq":1,"type":"request","command":"next","arguments":{"x":[{"k":null,"\u006b":2}]}}"#,
        ] {
            assert_eq!(
                read(&mut frame(body).as_slice()).err(),
                Some(INVALID_REQUEST)
            );
        }
        for seq in ["0", "-1", "1.0", "1e0", "2147483648", r#""1""#, "true"] {
            let body = FIRST.replace(":1,", &format!(":{seq},"));
            assert_eq!(
                read(&mut frame(body).as_slice()).err(),
                Some(INVALID_REQUEST)
            );
        }
        for command in ["", "1next", "шаг", "a-b", "a b", &"a".repeat(65)] {
            let body = FIRST.replace("initialize", command);
            assert_eq!(
                read(&mut frame(body).as_slice()).err(),
                Some(INVALID_REQUEST)
            );
        }
    }

    #[test]
    fn malformed_json_stops_at_the_declared_byte_count() {
        for bad in [frame([0xff]), frame("{"), frame(format!("{FIRST}{{}}"))] {
            let bytes = [bad, frame(FIRST)].concat();
            let mut input = bytes.as_slice();
            assert_eq!(read(&mut input).err(), Some(INVALID_REQUEST));
            assert_eq!(input, frame(FIRST));
            assert!(read(&mut input).unwrap().is_some());
            assert!(input.is_empty());
        }
    }
}
