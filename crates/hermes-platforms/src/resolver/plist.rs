//! Plist reader for the app resolver's `plist` version source.
//!
//! PARITY SCOPE: part of `hermes_platform/resolver/app.py` @ `a6d60ed`
//! (upstream calls `plistlib.load`). No plist crate is allowed, so this is a
//! real reader for the two plist formats, restricted to what an `Info.plist`
//! version lookup can observe:
//!
//! - Errors carry the upstream Python exception class name; the caller turns
//!   them into `CheckState::Error` observations with that detail.
//! - Scalar renders follow Python `str()`: `True`/`False`, decimal integers,
//!   `1.0`-style floats; data renders as `b'...'`.
//! - Divergences: date values render as their raw text (XML) or seconds
//!   (binary) instead of a Python datetime repr; UID and container values
//!   render as Rust `Debug`; dict keys that are not strings are skipped
//!   (upstream keeps them, but string `.get` never finds them); integers
//!   beyond 128 bits saturate; XML plists are read as UTF-8 only.

fn be_uint(bytes: &[u8]) -> u128 {
    let mut value: u128 = 0;
    for &b in bytes {
        value = (value << 8) | b as u128;
    }
    value
}

/// A parsed plist value.
#[derive(Debug, Clone, PartialEq)]
pub enum PlistValue {
    Null,
    Boolean(bool),
    Integer(i128),
    Real(f64),
    Date(String),
    Data(Vec<u8>),
    Uid(u64),
    String(String),
    Array(Vec<PlistValue>),
    Dict(Vec<(String, PlistValue)>),
}

impl PlistValue {
    pub fn is_truthy(&self) -> bool {
        match self {
            PlistValue::Null => false,
            PlistValue::Boolean(b) => *b,
            PlistValue::Integer(i) => *i != 0,
            PlistValue::Real(f) => *f != 0.0,
            PlistValue::String(s) => !s.is_empty(),
            PlistValue::Data(d) => !d.is_empty(),
            PlistValue::Date(_) | PlistValue::Uid(_) => true,
            PlistValue::Array(a) => !a.is_empty(),
            PlistValue::Dict(d) => !d.is_empty(),
        }
    }

    /// Python `str(value)` for the scalar kinds; container, date and UID
    /// values render as Rust `Debug` (a documented divergence).
    pub fn to_py_string(&self) -> String {
        match self {
            PlistValue::Null => "None".to_string(),
            PlistValue::Boolean(true) => "True".to_string(),
            PlistValue::Boolean(false) => "False".to_string(),
            PlistValue::Integer(i) => i.to_string(),
            PlistValue::Real(f) if f.is_finite() && *f == f.trunc() && f.abs() < 1e16 => {
                format!("{f:.1}")
            }
            PlistValue::Real(f) => format!("{f}"),
            PlistValue::String(s) => s.clone(),
            PlistValue::Data(d) => {
                let text: String = d.iter().map(|&b| b as char).collect();
                format!("b'{text}'")
            }
            PlistValue::Date(text) => text.clone(),
            PlistValue::Uid(n) => format!("Uid({n})"),
            other => format!("{other:?}"),
        }
    }
}

/// Parse a plist document: binary (`bplist0...`) or XML (`<?xml...`), like
/// `plistlib.load`. The error is the upstream exception class name.
pub fn parse(data: &[u8]) -> Result<PlistValue, &'static str> {
    if data.starts_with(b"bplist0") {
        parse_binary(data)
    } else if data.starts_with(b"<?xml") {
        let text = std::str::from_utf8(data).map_err(|_| "ExpatError")?;
        parse_xml(text)
    } else {
        Err("InvalidFileException")
    }
}

// ---- XML plists -----------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
enum Tok {
    Text(String),
    Open(String),
    Close(String),
}

fn xml_tokens(data: &str) -> Result<Vec<Tok>, &'static str> {
    let mut toks = Vec::new();
    let mut i = 0;
    let mut text_start = 0;
    while i < data.len() {
        if !data[i..].starts_with('<') {
            i += 1;
            continue;
        }
        if i > text_start {
            toks.push(Tok::Text(decode_entities(&data[text_start..i])?));
        }
        if data[i..].starts_with("<!--") {
            let end = data[i..].find("-->").ok_or("ExpatError")? + i;
            i = end + 3;
        } else if data[i..].starts_with("<![CDATA[") {
            let end = data[i..].find("]]>").ok_or("ExpatError")? + i;
            toks.push(Tok::Text(data[i + 9..end].to_string()));
            i = end + 3;
        } else if data[i..].starts_with("<?") {
            let end = data[i..].find("?>").ok_or("ExpatError")? + i;
            i = end + 2;
        } else if data[i..].starts_with("<!") {
            let end = data[i..].find('>').ok_or("ExpatError")? + i;
            i = end + 1;
        } else if data[i..].starts_with("</") {
            let end = data[i..].find('>').ok_or("ExpatError")? + i;
            toks.push(Tok::Close(data[i + 2..end].to_string()));
            i = end + 1;
        } else {
            let end = data[i..].find('>').ok_or("ExpatError")? + i;
            let inner = &data[i + 1..end];
            if let Some(name) = inner.strip_suffix('/') {
                toks.push(Tok::Open(tag_name(name)?));
                toks.push(Tok::Close(tag_name(name)?));
            } else {
                toks.push(Tok::Open(tag_name(inner)?));
            }
            i = end + 1;
        }
        text_start = i;
    }
    if text_start < data.len() {
        toks.push(Tok::Text(decode_entities(&data[text_start..])?));
    }
    Ok(toks)
}

fn tag_name(inner: &str) -> Result<String, &'static str> {
    let name = inner
        .split(|c: char| c.is_ascii_whitespace())
        .next()
        .unwrap_or("");
    if name.is_empty() {
        return Err("ExpatError");
    }
    Ok(name.to_string())
}

fn decode_entities(s: &str) -> Result<String, &'static str> {
    if !s.contains('&') {
        return Ok(s.to_string());
    }
    let mut out = String::new();
    let mut rest = s;
    while let Some(pos) = rest.find('&') {
        out.push_str(&rest[..pos]);
        let after = &rest[pos + 1..];
        let semi = after.find(';').ok_or("ExpatError")?;
        let (entity, tail) = (&after[..semi], &after[semi + 1..]);
        match entity {
            "amp" => out.push('&'),
            "lt" => out.push('<'),
            "gt" => out.push('>'),
            "quot" => out.push('"'),
            "apos" => out.push('\''),
            _ => {
                if let Some(hex) = entity
                    .strip_prefix("#x")
                    .or_else(|| entity.strip_prefix("#X"))
                {
                    let cp = u32::from_str_radix(hex, 16).map_err(|_| "ExpatError")?;
                    out.push(char::from_u32(cp).ok_or("ExpatError")?);
                } else if let Some(dec) = entity.strip_prefix('#') {
                    let cp: u32 = dec.parse().map_err(|_| "ExpatError")?;
                    out.push(char::from_u32(cp).ok_or("ExpatError")?);
                } else {
                    return Err("ExpatError");
                }
            }
        }
        rest = tail;
    }
    out.push_str(rest);
    Ok(out)
}

fn parse_int_text(text: &str) -> Option<i128> {
    let trimmed = text.trim();
    let (neg, digits) = match trimmed.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, trimmed.strip_prefix('+').unwrap_or(trimmed)),
    };
    if digits.is_empty() {
        return None;
    }
    if digits.contains('_') {
        if digits
            .split('_')
            .any(|part| part.is_empty() || !part.bytes().all(|b| b.is_ascii_digit()))
        {
            return None;
        }
    } else if !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let mut value: i128 = 0;
    for b in digits.replace('_', "").bytes() {
        value = value.saturating_mul(10).saturating_add((b - b'0') as i128);
    }
    Some(if neg { -value } else { value })
}

/// Lenient like upstream's `binascii.a2b_base64`: whitespace and unknown
/// bytes are skipped, padding ends the payload.
fn b64_decode(text: &str) -> Result<Vec<u8>, &'static str> {
    let mut out = Vec::new();
    let mut acc: u32 = 0;
    let mut bits = 0;
    let mut padding = false;
    for b in text.bytes() {
        if b.is_ascii_whitespace() {
            continue;
        }
        if b == b'=' {
            padding = true;
            continue;
        }
        let value = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => continue,
        };
        if padding {
            return Err("ValueError");
        }
        acc = (acc << 6) | value as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    Ok(out)
}

struct XmlParser<'a> {
    toks: &'a [Tok],
    pos: usize,
}

impl XmlParser<'_> {
    fn skip_text(&mut self) {
        while matches!(self.toks.get(self.pos), Some(Tok::Text(_))) {
            self.pos += 1;
        }
    }

    fn expect_close(&mut self, name: &str) -> Result<(), &'static str> {
        match self.toks.get(self.pos) {
            Some(Tok::Close(n)) if n == name => {
                self.pos += 1;
                Ok(())
            }
            _ => Err("ExpatError"),
        }
    }

    fn text_until_close(&mut self, name: &str) -> Result<String, &'static str> {
        let mut out = String::new();
        loop {
            match self.toks.get(self.pos) {
                Some(Tok::Text(t)) => {
                    out.push_str(t);
                    self.pos += 1;
                }
                Some(Tok::Close(n)) if n == name => {
                    self.pos += 1;
                    return Ok(out);
                }
                _ => return Err("ExpatError"),
            }
        }
    }

    fn parse_value(&mut self) -> Result<PlistValue, &'static str> {
        self.skip_text();
        let name = match self.toks.get(self.pos) {
            Some(Tok::Open(n)) => n.clone(),
            _ => return Err("ExpatError"),
        };
        self.pos += 1;
        match name.as_str() {
            "plist" => {
                let value = self.parse_value()?;
                self.skip_text();
                self.expect_close("plist")?;
                Ok(value)
            }
            "dict" => {
                let mut entries: Vec<(String, PlistValue)> = Vec::new();
                loop {
                    self.skip_text();
                    match self.toks.get(self.pos) {
                        Some(Tok::Close(n)) if n == "dict" => {
                            self.pos += 1;
                            break;
                        }
                        Some(Tok::Open(n)) if n == "key" => {
                            self.pos += 1;
                            let key = self.text_until_close("key")?;
                            let value = self.parse_value()?;
                            entries.push((key, value));
                        }
                        _ => return Err("ExpatError"),
                    }
                }
                Ok(PlistValue::Dict(entries))
            }
            "array" => {
                let mut items = Vec::new();
                loop {
                    self.skip_text();
                    match self.toks.get(self.pos) {
                        Some(Tok::Close(n)) if n == "array" => {
                            self.pos += 1;
                            break;
                        }
                        Some(Tok::Open(_)) => items.push(self.parse_value()?),
                        _ => return Err("ExpatError"),
                    }
                }
                Ok(PlistValue::Array(items))
            }
            "string" => Ok(PlistValue::String(self.text_until_close("string")?)),
            "integer" => {
                let text = self.text_until_close("integer")?;
                Ok(PlistValue::Integer(
                    parse_int_text(&text).ok_or("ValueError")?,
                ))
            }
            "real" => {
                let text = self.text_until_close("real")?;
                Ok(PlistValue::Real(
                    text.trim().parse::<f64>().map_err(|_| "ValueError")?,
                ))
            }
            "true" => {
                self.text_until_close("true")?;
                Ok(PlistValue::Boolean(true))
            }
            "false" => {
                self.text_until_close("false")?;
                Ok(PlistValue::Boolean(false))
            }
            "data" => Ok(PlistValue::Data(b64_decode(
                &self.text_until_close("data")?,
            )?)),
            "date" => Ok(PlistValue::Date(self.text_until_close("date")?)),
            _ => Err("ValueError"),
        }
    }
}

fn parse_xml(data: &str) -> Result<PlistValue, &'static str> {
    let toks = xml_tokens(data)?;
    let mut parser = XmlParser {
        toks: &toks,
        pos: 0,
    };
    let value = parser.parse_value()?;
    parser.skip_text();
    if parser.pos != toks.len() {
        return Err("ExpatError");
    }
    Ok(value)
}

// ---- binary plists --------------------------------------------------------------------

fn parse_binary(data: &[u8]) -> Result<PlistValue, &'static str> {
    if data.len() < 8 + 32 {
        return Err("ValueError");
    }
    let trailer = &data[data.len() - 32..];
    let offset_size = trailer[6] as usize;
    let ref_size = trailer[7] as usize;
    let num_objects = be_uint(&trailer[8..16]) as usize;
    let top_object = be_uint(&trailer[16..24]) as usize;
    let table_offset = be_uint(&trailer[24..32]) as usize;
    if !(1..=8).contains(&offset_size) || !(1..=8).contains(&ref_size) {
        return Err("ValueError");
    }
    let table_len = num_objects.checked_mul(offset_size).ok_or("ValueError")?;
    let table_end = table_offset.checked_add(table_len).ok_or("ValueError")?;
    if table_end > data.len() {
        return Err("ValueError");
    }
    let reader = BinaryReader {
        data,
        offset_size,
        ref_size,
        num_objects,
        table_offset,
    };
    // Upstream indexes `objects[top_object]`: resolve the top object's table
    // index to its offset before reading it.
    reader.object(reader.object_offset(top_object)?)
}

struct BinaryReader<'a> {
    data: &'a [u8],
    offset_size: usize,
    ref_size: usize,
    num_objects: usize,
    table_offset: usize,
}

impl BinaryReader<'_> {
    fn object_offset(&self, index: usize) -> Result<usize, &'static str> {
        if index >= self.num_objects {
            return Err("ValueError");
        }
        let start = self.table_offset + index * self.offset_size;
        if start + self.offset_size > self.data.len() {
            return Err("ValueError");
        }
        Ok(be_uint(&self.data[start..start + self.offset_size]) as usize)
    }

    fn element_length(&self, offset: usize) -> Result<(u64, usize), &'static str> {
        if offset >= self.data.len() {
            return Err("ValueError");
        }
        let marker = self.data[offset];
        if marker >> 4 != 0x1 {
            return Err("ValueError");
        }
        let size = 1usize << (marker & 0x0F);
        if size > 8 || offset + 1 + size > self.data.len() {
            return Err("ValueError");
        }
        Ok((
            be_uint(&self.data[offset + 1..offset + 1 + size]) as u64,
            offset + 1 + size,
        ))
    }

    fn refs(&self, start: usize, count: u64) -> Result<Vec<usize>, &'static str> {
        let count = count as usize;
        let end = start
            .checked_add(count.checked_mul(self.ref_size).ok_or("ValueError")?)
            .ok_or("ValueError")?;
        if end > self.data.len() {
            return Err("ValueError");
        }
        (0..count)
            .map(|i| {
                let slice = &self.data[start + i * self.ref_size..start + (i + 1) * self.ref_size];
                self.object_offset(be_uint(slice) as usize)
            })
            .collect()
    }

    fn object(&self, offset: usize) -> Result<PlistValue, &'static str> {
        if offset >= self.data.len() {
            return Err("ValueError");
        }
        let marker = self.data[offset];
        let (top, bottom) = (marker >> 4, marker & 0x0F);
        let after = offset + 1;
        match top {
            0x0 => match bottom {
                0x0 => Ok(PlistValue::Null),
                0x8 => Ok(PlistValue::Boolean(false)),
                0x9 => Ok(PlistValue::Boolean(true)),
                _ => Err("ValueError"),
            },
            0x1 => {
                let size = 1usize << bottom;
                if size > 16 || after.checked_add(size).ok_or("ValueError")? > self.data.len() {
                    return Err("ValueError");
                }
                Ok(PlistValue::Integer(
                    be_uint(&self.data[after..after + size]) as i128,
                ))
            }
            0x2 => {
                let size = 1usize << bottom;
                if (size != 4 && size != 8) || after + size > self.data.len() {
                    return Err("ValueError");
                }
                let bytes = &self.data[after..after + size];
                if size == 4 {
                    Ok(PlistValue::Real(
                        f32::from_be_bytes(bytes.try_into().unwrap()) as f64,
                    ))
                } else {
                    Ok(PlistValue::Real(f64::from_be_bytes(
                        bytes.try_into().unwrap(),
                    )))
                }
            }
            0x3 => {
                if after + 8 > self.data.len() {
                    return Err("ValueError");
                }
                let seconds = f64::from_be_bytes(self.data[after..after + 8].try_into().unwrap());
                // Divergence: upstream renders a datetime; the seconds text is
                // the observable stand-in (no version key is ever a date).
                Ok(PlistValue::Date(format!("{seconds}")))
            }
            0x4 | 0x5 | 0x6 | 0x8 => {
                let (count, start) = if bottom == 0x0F {
                    self.element_length(after)?
                } else {
                    (bottom as u64, after)
                };
                let count = count as usize;
                // UTF-16BE lengths are in code units; everything else is bytes.
                let byte_len = match top {
                    0x6 => count.checked_mul(2).ok_or("ValueError")?,
                    _ => count,
                };
                let end = start.checked_add(byte_len).ok_or("ValueError")?;
                if end > self.data.len() {
                    return Err("ValueError");
                }
                match top {
                    0x4 => Ok(PlistValue::Data(self.data[start..end].to_vec())),
                    0x5 => match std::str::from_utf8(&self.data[start..end]) {
                        Ok(text) if text.bytes().all(|b| b.is_ascii()) => {
                            Ok(PlistValue::String(text.to_string()))
                        }
                        _ => Err("UnicodeDecodeError"),
                    },
                    0x6 => {
                        let units: Vec<u16> = self.data[start..end]
                            .as_chunks::<2>()
                            .0
                            .iter()
                            .map(|c| u16::from_be_bytes([c[0], c[1]]))
                            .collect();
                        match String::from_utf16(&units) {
                            Ok(text) => Ok(PlistValue::String(text)),
                            Err(_) => Err("UnicodeDecodeError"),
                        }
                    }
                    _ => Ok(PlistValue::Uid(be_uint(&self.data[start..end]) as u64)),
                }
            }
            0xA => {
                let (count, start) = if bottom == 0x0F {
                    self.element_length(after)?
                } else {
                    (bottom as u64, after)
                };
                let refs = self.refs(start, count)?;
                refs.iter()
                    .map(|&r| self.object(r))
                    .collect::<Result<Vec<_>, _>>()
                    .map(PlistValue::Array)
            }
            0xD => {
                let (count, start) = if bottom == 0x0F {
                    self.element_length(after)?
                } else {
                    (bottom as u64, after)
                };
                let key_refs = self.refs(start, count)?;
                let value_refs = self.refs(start + count as usize * self.ref_size, count)?;
                let mut entries = Vec::new();
                for (key_ref, value_ref) in key_refs.into_iter().zip(value_refs) {
                    // Non-string keys cannot collide with the string lookups
                    // upstream performs; they are skipped (a documented
                    // divergence from plistlib's dicts).
                    if let PlistValue::String(key) = self.object(key_ref)? {
                        entries.push((key, self.object(value_ref)?));
                    }
                }
                Ok(PlistValue::Dict(entries))
            }
            _ => Err("ValueError"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xml_plist_parses_dicts_strings_and_entities() {
        let doc = concat!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n",
            "<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" ",
            "\"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n",
            "<plist version=\"1.0\">\n",
            "<dict>\n",
            "  <key>a&lt;b</key>\n",
            "  <string>1&amp;2</string>\n",
            "  <key>count</key>\n",
            "  <integer> 42 </integer>\n",
            "  <key>empty-string</key>\n",
            "  <string></string>\n",
            "  <key>flag</key>\n",
            "  <true/>\n",
            "</dict>\n",
            "</plist>\n"
        );
        let value = parse(doc.as_bytes()).unwrap();
        let PlistValue::Dict(entries) = value else {
            panic!("dict expected")
        };
        assert_eq!(entries[0].0, "a<b");
        assert_eq!(entries[0].1, PlistValue::String("1&2".to_string()));
        assert_eq!(entries[1].1, PlistValue::Integer(42));
        assert_eq!(entries[2].1, PlistValue::String(String::new()));
        assert_eq!(entries[3].1, PlistValue::Boolean(true));
    }

    #[test]
    fn binary_plist_parses_utf16_and_long_data() {
        // bplist00 with one dict {key -> UTF-16 string}; offsets/ref sizes
        // chosen by hand: object 0 is the dict, 1 the ASCII key, 2 the
        // UTF-16BE value "v".
        let key = b"CFBundleVersion";
        let units = [0x0076u16]; // "v"
        let mut data: Vec<u8> = b"bplist00".to_vec();
        data.push(0xD1); // dict, 1 entry
        data.push(0x01);
        data.push(0x02);
        let key_offset = data.len() as u8;
        data.push(0x5F); // ASCII string, length follows as an int object (15 >= 15)
        data.push(0x10); // int, 1 byte
        data.push(key.len() as u8);
        data.extend_from_slice(key);
        let value_offset = data.len() as u8;
        data.push(0x61); // UTF-16BE, 1 code unit
        data.extend_from_slice(&units[0].to_be_bytes());
        let table_offset = data.len() as u64; // the offset table sits right before the trailer
        data.push(8); // dict at offset 8
        data.push(key_offset);
        data.push(value_offset);
        let mut trailer = vec![0u8; 6];
        trailer.push(1);
        trailer.push(1);
        trailer.extend_from_slice(&3u64.to_be_bytes());
        trailer.extend_from_slice(&0u64.to_be_bytes());
        trailer.extend_from_slice(&table_offset.to_be_bytes());
        data.extend_from_slice(&trailer);
        let value = parse(&data).unwrap();
        let PlistValue::Dict(entries) = value else {
            panic!("dict expected")
        };
        assert_eq!(entries[0].0, "CFBundleVersion");
        assert_eq!(entries[0].1, PlistValue::String("v".to_string()));
    }

    #[test]
    fn garbage_documents_raise_invalid_file() {
        assert_eq!(parse(b"not a plist"), Err("InvalidFileException"));
        assert_eq!(parse(b""), Err("InvalidFileException"));
        assert_eq!(
            parse(b"<?xml version=\"1.0\"?><plist><dict><key>x</key></dict></plist>"),
            Err("ExpatError")
        );
        assert_eq!(parse(b"<?xml version=\"1.0\"?><plist><dict><key>x</key><string>1</string></junk></plist>"), Err("ExpatError"));
        assert_eq!(parse(b"<?xml version=\"1.0\"?><plist><dict><key>x</key><integer>1_2</integer></dict></plist>").unwrap(), PlistValue::Dict(vec![("x".to_string(), PlistValue::Integer(12))]));
    }

    #[test]
    fn binary_plist_rejects_truncated_documents() {
        assert_eq!(parse(b"bplist0"), Err("ValueError"));
        assert_eq!(parse(b"bplist00short"), Err("ValueError"));
    }
}
