//! Minimaler, verlustfreier NBT-Leser/-Schreiber (unkomprimiert, Java Edition).
//!
//! Wird für `servers.dat` genutzt: Beim Bearbeiten der Serverliste bleiben alle Felder
//! erhalten, die der Launcher selbst nicht kennt (`acceptTextures`, `hidden`, Icons, …).
//! Strings werden als rohe Bytes gespeichert, damit Javas "Modified UTF-8" unverändert
//! zurückgeschrieben wird.

use anyhow::{bail, Result};

/// Schutz gegen kaputte Dateien mit absurd tiefer Verschachtelung.
const MAX_DEPTH: usize = 512;

#[derive(Debug, Clone, PartialEq)]
pub enum Tag {
    Byte(i8),
    Short(i16),
    Int(i32),
    Long(i64),
    Float(f32),
    Double(f64),
    ByteArray(Vec<i8>),
    /// Rohe Bytes in Javas "Modified UTF-8"
    String(Vec<u8>),
    /// Element-Typ-ID + Elemente
    List(u8, Vec<Tag>),
    Compound(Vec<(Vec<u8>, Tag)>),
    IntArray(Vec<i32>),
    LongArray(Vec<i64>),
}

impl Tag {
    pub fn string(value: &str) -> Tag {
        Tag::String(encode_java_utf8(value))
    }

    pub fn as_string(&self) -> Option<String> {
        match self {
            Tag::String(raw) => Some(decode_java_utf8(raw)),
            _ => None,
        }
    }

    fn type_id(&self) -> u8 {
        match self {
            Tag::Byte(_) => 1,
            Tag::Short(_) => 2,
            Tag::Int(_) => 3,
            Tag::Long(_) => 4,
            Tag::Float(_) => 5,
            Tag::Double(_) => 6,
            Tag::ByteArray(_) => 7,
            Tag::String(_) => 8,
            Tag::List(..) => 9,
            Tag::Compound(_) => 10,
            Tag::IntArray(_) => 11,
            Tag::LongArray(_) => 12,
        }
    }

    /// Wert eines Compound-Eintrags (nur bei `Tag::Compound`).
    pub fn get(&self, key: &str) -> Option<&Tag> {
        match self {
            Tag::Compound(entries) => entries
                .iter()
                .find(|(name, _)| name.as_slice() == key.as_bytes())
                .map(|(_, tag)| tag),
            _ => None,
        }
    }

    /// Veränderbarer Wert eines Compound-Eintrags (nur bei `Tag::Compound`).
    pub fn get_mut(&mut self, key: &str) -> Option<&mut Tag> {
        match self {
            Tag::Compound(entries) => entries
                .iter_mut()
                .find(|(name, _)| name.as_slice() == key.as_bytes())
                .map(|(_, tag)| tag),
            _ => None,
        }
    }

    /// Setzt einen Compound-Eintrag (ersetzt einen vorhandenen mit gleichem Namen).
    pub fn insert(&mut self, key: &str, value: Tag) {
        if let Tag::Compound(entries) = self {
            if let Some(entry) = entries.iter_mut().find(|(name, _)| name.as_slice() == key.as_bytes()) {
                entry.1 = value;
            } else {
                entries.push((key.as_bytes().to_vec(), value));
            }
        }
    }
}

/// Liest eine unkomprimierte NBT-Datei. Gibt Namen und Inhalt des Wurzel-Tags zurück.
pub fn read(data: &[u8]) -> Result<(Vec<u8>, Tag)> {
    let mut reader = Reader { data, pos: 0 };
    let type_id = reader.u8()?;
    if type_id != 10 {
        bail!("NBT-Wurzel ist kein Compound (Typ {})", type_id);
    }
    let name = reader.name()?;
    let root = reader.payload(type_id, 0)?;
    Ok((name, root))
}

/// Schreibt einen Wurzel-Compound als unkomprimiertes NBT.
pub fn write(name: &[u8], root: &Tag) -> Vec<u8> {
    let mut out = Vec::new();
    out.push(root.type_id());
    write_name(&mut out, name);
    write_payload(&mut out, root);
    out
}

struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl Reader<'_> {
    fn take(&mut self, len: usize) -> Result<&[u8]> {
        let end = self
            .pos
            .checked_add(len)
            .filter(|end| *end <= self.data.len())
            .ok_or_else(|| anyhow::anyhow!("NBT-Daten enden unerwartet"))?;
        let slice = &self.data[self.pos..end];
        self.pos = end;
        Ok(slice)
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N]> {
        let mut buf = [0u8; N];
        buf.copy_from_slice(self.take(N)?);
        Ok(buf)
    }

    fn u8(&mut self) -> Result<u8> {
        Ok(self.take(1)?[0])
    }

    fn len(&mut self) -> Result<usize> {
        let len = i32::from_be_bytes(self.array()?);
        if len < 0 {
            bail!("Negative Länge in NBT-Daten");
        }
        Ok(len as usize)
    }

    fn name(&mut self) -> Result<Vec<u8>> {
        let len = u16::from_be_bytes(self.array()?) as usize;
        Ok(self.take(len)?.to_vec())
    }

    fn payload(&mut self, type_id: u8, depth: usize) -> Result<Tag> {
        if depth > MAX_DEPTH {
            bail!("NBT-Daten zu tief verschachtelt");
        }
        Ok(match type_id {
            1 => Tag::Byte(self.u8()? as i8),
            2 => Tag::Short(i16::from_be_bytes(self.array()?)),
            3 => Tag::Int(i32::from_be_bytes(self.array()?)),
            4 => Tag::Long(i64::from_be_bytes(self.array()?)),
            5 => Tag::Float(f32::from_be_bytes(self.array()?)),
            6 => Tag::Double(f64::from_be_bytes(self.array()?)),
            7 => {
                let len = self.len()?;
                Tag::ByteArray(self.take(len)?.iter().map(|b| *b as i8).collect())
            }
            8 => Tag::String(self.name()?),
            9 => {
                let element_type = self.u8()?;
                let len = self.len()?;
                if element_type == 0 && len > 0 {
                    bail!("NBT-Liste mit Elementen vom Typ TAG_End");
                }
                // Kapazität nicht blind aus der Datei übernehmen (kaputte Längen)
                let mut items = Vec::with_capacity(len.min(1024));
                for _ in 0..len {
                    items.push(self.payload(element_type, depth + 1)?);
                }
                Tag::List(element_type, items)
            }
            10 => {
                let mut entries = Vec::new();
                loop {
                    let child_type = self.u8()?;
                    if child_type == 0 {
                        break;
                    }
                    let name = self.name()?;
                    entries.push((name, self.payload(child_type, depth + 1)?));
                }
                Tag::Compound(entries)
            }
            11 => {
                let len = self.len()?;
                let bytes = self.take(len.checked_mul(4).ok_or_else(|| anyhow::anyhow!("NBT-Array zu groß"))?)?;
                Tag::IntArray(
                    bytes
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .map(|c| i32::from_be_bytes(*c))
                        .collect(),
                )
            }
            12 => {
                let len = self.len()?;
                let bytes = self.take(len.checked_mul(8).ok_or_else(|| anyhow::anyhow!("NBT-Array zu groß"))?)?;
                Tag::LongArray(
                    bytes
                        .as_chunks::<8>()
                        .0
                        .iter()
                        .map(|c| i64::from_be_bytes(*c))
                        .collect(),
                )
            }
            other => bail!("Unbekannter NBT-Typ {}", other),
        })
    }
}

fn write_name(out: &mut Vec<u8>, name: &[u8]) {
    let len = name.len().min(u16::MAX as usize);
    out.extend_from_slice(&(len as u16).to_be_bytes());
    out.extend_from_slice(&name[..len]);
}

fn write_payload(out: &mut Vec<u8>, tag: &Tag) {
    match tag {
        Tag::Byte(v) => out.push(*v as u8),
        Tag::Short(v) => out.extend_from_slice(&v.to_be_bytes()),
        Tag::Int(v) => out.extend_from_slice(&v.to_be_bytes()),
        Tag::Long(v) => out.extend_from_slice(&v.to_be_bytes()),
        Tag::Float(v) => out.extend_from_slice(&v.to_be_bytes()),
        Tag::Double(v) => out.extend_from_slice(&v.to_be_bytes()),
        Tag::ByteArray(values) => {
            out.extend_from_slice(&(values.len() as i32).to_be_bytes());
            out.extend(values.iter().map(|v| *v as u8));
        }
        Tag::String(raw) => write_name(out, raw),
        Tag::List(element_type, items) => {
            // Leere Listen dürfen Typ 0 haben; sonst muss der Typ zu den Elementen passen
            let element_type = items.first().map(Tag::type_id).unwrap_or(*element_type);
            out.push(element_type);
            out.extend_from_slice(&(items.len() as i32).to_be_bytes());
            for item in items {
                write_payload(out, item);
            }
        }
        Tag::Compound(entries) => {
            for (name, value) in entries {
                out.push(value.type_id());
                write_name(out, name);
                write_payload(out, value);
            }
            out.push(0);
        }
        Tag::IntArray(values) => {
            out.extend_from_slice(&(values.len() as i32).to_be_bytes());
            for v in values {
                out.extend_from_slice(&v.to_be_bytes());
            }
        }
        Tag::LongArray(values) => {
            out.extend_from_slice(&(values.len() as i32).to_be_bytes());
            for v in values {
                out.extend_from_slice(&v.to_be_bytes());
            }
        }
    }
}

/// Kodiert einen String wie Javas `DataOutput.writeUTF` (NUL und Emojis anders als UTF-8).
pub fn encode_java_utf8(value: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(value.len());
    for unit in value.encode_utf16() {
        match unit {
            0x0001..=0x007F => out.push(unit as u8),
            0x0000 | 0x0080..=0x07FF => {
                out.push(0xC0 | (unit >> 6) as u8);
                out.push(0x80 | (unit & 0x3F) as u8);
            }
            _ => {
                out.push(0xE0 | (unit >> 12) as u8);
                out.push(0x80 | ((unit >> 6) & 0x3F) as u8);
                out.push(0x80 | (unit & 0x3F) as u8);
            }
        }
    }
    out
}

/// Dekodiert Javas "Modified UTF-8" (fehlerhafte Bytes werden zu U+FFFD).
pub fn decode_java_utf8(raw: &[u8]) -> String {
    let mut units = Vec::with_capacity(raw.len());
    let mut i = 0;
    while i < raw.len() {
        let b = raw[i];
        let continuation = |offset: usize| raw.get(i + offset).filter(|c| *c & 0xC0 == 0x80).map(|c| (*c & 0x3F) as u16);
        if b < 0x80 {
            units.push(b as u16);
            i += 1;
        } else if b & 0xE0 == 0xC0 {
            match continuation(1) {
                Some(c1) => {
                    units.push(((b & 0x1F) as u16) << 6 | c1);
                    i += 2;
                }
                None => {
                    units.push(0xFFFD);
                    i += 1;
                }
            }
        } else if b & 0xF0 == 0xE0 {
            match (continuation(1), continuation(2)) {
                (Some(c1), Some(c2)) => {
                    units.push(((b & 0x0F) as u16) << 12 | c1 << 6 | c2);
                    i += 3;
                }
                _ => {
                    units.push(0xFFFD);
                    i += 1;
                }
            }
        } else if b & 0xF8 == 0xF0 {
            // Echtes 4-Byte-UTF-8 (von alten Launcher-Versionen geschrieben)
            let end = (i + 4).min(raw.len());
            match std::str::from_utf8(&raw[i..end]).ok().and_then(|s| s.chars().next()) {
                Some(ch) => {
                    let mut buf = [0u16; 2];
                    units.extend_from_slice(ch.encode_utf16(&mut buf));
                    i += 4;
                }
                None => {
                    units.push(0xFFFD);
                    i += 1;
                }
            }
        } else {
            units.push(0xFFFD);
            i += 1;
        }
    }
    String::from_utf16_lossy(&units)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Tag {
        Tag::Compound(vec![(
            b"servers".to_vec(),
            Tag::List(
                10,
                vec![Tag::Compound(vec![
                    (b"name".to_vec(), Tag::string("Mein Server 🦁")),
                    (b"ip".to_vec(), Tag::string("play.example.net")),
                    (b"acceptTextures".to_vec(), Tag::Byte(1)),
                    (b"hidden".to_vec(), Tag::Byte(0)),
                    (b"misc".to_vec(), Tag::IntArray(vec![1, -2, 3])),
                    (b"longs".to_vec(), Tag::LongArray(vec![i64::MAX])),
                    (b"pos".to_vec(), Tag::List(6, vec![Tag::Double(1.5), Tag::Double(-2.0)])),
                ])],
            ),
        )])
    }

    #[test]
    fn roundtrip_keeps_every_byte() {
        let bytes = write(b"", &sample());
        let (name, parsed) = read(&bytes).unwrap();
        assert!(name.is_empty());
        assert_eq!(parsed, sample());
        assert_eq!(write(&name, &parsed), bytes);
    }

    #[test]
    fn java_utf8_matches_java_encoding() {
        // NUL wird als C0 80 geschrieben, Emojis als zwei 3-Byte-Surrogate
        assert_eq!(encode_java_utf8("a\0"), vec![b'a', 0xC0, 0x80]);
        let lion = encode_java_utf8("🦁");
        assert_eq!(lion.len(), 6);
        assert_eq!(decode_java_utf8(&lion), "🦁");
        assert_eq!(decode_java_utf8("Grüße".as_bytes()), "Grüße");
        // Von früheren Versionen geschriebenes echtes UTF-8 bleibt lesbar
        assert_eq!(decode_java_utf8("🦁".as_bytes()), "🦁");
    }

    #[test]
    fn rejects_truncated_data() {
        let bytes = write(b"", &sample());
        assert!(read(&bytes[..bytes.len() - 3]).is_err());
        assert!(read(&[]).is_err());
    }
}
