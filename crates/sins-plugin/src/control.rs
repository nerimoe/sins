//! Control descriptors attached to service members.
//!
//! The bus treats member descriptors as opaque bytes. Standard controls use a compact binary
//! format (`"SINS\x01"`) so UI panels, input mappers, and CLI inspectors can discover controls,
//! payload formats, grouping, ordering, visibility levels, and i18n labels without hard-coding
//! game tables. A control is what plugins set for the game to read, a button or a lever; what
//! the game sets for plugins to read, a lamp or the colors of lights, is described the same way,
//! and its kind says that it is one of these, see [`ControlKind::is_output`]. What a later version says more comes after what is here, and whoever does not
//! know it leaves it; what is here stays as it is:
//!
//! ```text
//! offset  size   field
//! 0       4      magic = b"SINS"
//! 4       1      version = 1
//! 5       1      kind: 0=Button(u8 0/1), 1=Pressure(u8 0..=255), 2=Axis(i16 LE),
//!                      3=Analog(u16 LE); and of what the game sets, for plugins to read:
//!                      4=Lamp(u8 0/1), 5=Colors(R, G, B of each light)
//! 6       1      level: 0=Normal, 1=Advanced, 2=Hidden
//! 7       2      order: u16 LE
//! 9       1      group_len: u8, followed by UTF-8 group bytes
//! ..      1      text_count: u8, followed by text_count entries:
//!                  lang_len: u8, lang UTF-8
//!                  name_len: u16 LE, name UTF-8
//!                  doc_len: u16 LE, doc UTF-8
//! ..      1      group_text_count: u8, followed by group_text_count entries (same layout)
//! ..      1      key_len: u8, 1 and how long the key is, which follows in UTF-8; 0 or the end for none
//! ```

pub use crate::settings::{Level, Text};

const MAGIC: &[u8; 4] = b"SINS";
const VERSION: u8 = 1;

/// Payload format and interaction model of a control.
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ControlKind {
    /// `State`: `u8` `0` or `1`.
    Button = 0,
    /// `State`: `u8` `0..=255`.
    Pressure = 1,
    /// `State`: `i16` little-endian (`-32768..=32767`).
    Axis = 2,
    /// `State`: `u16` little-endian (`0..=65535`).
    Analog = 3,
    /// `State` that the game sets: `u8`, `1` while it is on and `0` while it is off. A lamp, or
    /// whatever else the game switches.
    Lamp = 4,
    /// `State` that the game sets: R, G and B of each light, a byte each.
    Colors = 5,
}

impl ControlKind {
    fn from_u8(v: u8) -> Option<Self> {
        match v {
            0 => Some(Self::Button),
            1 => Some(Self::Pressure),
            2 => Some(Self::Axis),
            3 => Some(Self::Analog),
            4 => Some(Self::Lamp),
            5 => Some(Self::Colors),
            _ => None,
        }
    }

    /// Whether it is what the game sets, for plugins to read, and not what plugins set for the
    /// game: nobody but who has it sets it.
    pub fn is_output(self) -> bool {
        matches!(self, Self::Lamp | Self::Colors)
    }
}

/// Self-describing metadata for a physical pin, logical game control, or trigger.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Control {
    pub kind: ControlKind,
    pub level: Level,
    pub group: String,
    pub order: u16,
    pub texts: Vec<Text>,
    pub group_texts: Vec<Text>,
    /// See [`Control::key`].
    pub key: Option<String>,
}

impl Control {
    pub fn new(kind: ControlKind) -> Self {
        Self {
            kind,
            level: Level::Normal,
            group: String::new(),
            order: 0,
            texts: Vec::new(),
            group_texts: Vec::new(),
            key: None,
        }
    }

    pub fn button() -> Self {
        Self::new(ControlKind::Button)
    }

    pub fn pressure() -> Self {
        Self::new(ControlKind::Pressure)
    }

    pub fn axis() -> Self {
        Self::new(ControlKind::Axis)
    }

    pub fn analog() -> Self {
        Self::new(ControlKind::Analog)
    }

    pub fn lamp() -> Self {
        Self::new(ControlKind::Lamp)
    }

    pub fn colors() -> Self {
        Self::new(ControlKind::Colors)
    }

    pub fn text(mut self, lang: &str, name: &str, doc: &str) -> Self {
        self.texts.push(Text { lang: lang.into(), name: name.into(), doc: doc.into() });
        self
    }

    pub fn level(mut self, level: Level) -> Self {
        self.level = level;
        self
    }

    pub fn advanced(self) -> Self {
        self.level(Level::Advanced)
    }

    pub fn hidden(self) -> Self {
        self.level(Level::Hidden)
    }

    pub fn group(mut self, group: &str) -> Self {
        self.group = group.into();
        self
    }

    pub fn group_text(mut self, lang: &str, name: &str) -> Self {
        self.group_texts.push(Text { lang: lang.into(), name: name.into(), doc: String::new() });
        self
    }

    pub fn group_texts(mut self, texts: &[(&str, &str)]) -> Self {
        for &(lang, name) in texts {
            self.group_texts.push(Text {
                lang: lang.into(),
                name: name.into(),
                doc: String::new(),
            });
        }
        self
    }

    pub fn order(mut self, order: u16) -> Self {
        self.order = order;
        self
    }

    /// What of the keyboard it has unless the user says another, as `[keyboard]` has it: `F9`,
    /// `Numpad8`, or `Mouse` for an axis. With `""` it has none, and the user is told that it can
    /// have one. Nothing is said of a control that does not say this, such as a pin of a board
    /// that another control stands for, and the user can give it a key all the same.
    pub fn key(mut self, key: &str) -> Self {
        self.key = Some(key.into());
        self
    }

    /// Best matching `(name, doc)` for `lang`, falling back to `"en"` then the first text.
    pub fn pick_text(&self, lang: &str) -> Option<&Text> {
        pick_from(&self.texts, lang)
    }

    /// Best matching localized group display text for `lang`.
    pub fn pick_group_text(&self, lang: &str) -> Option<&Text> {
        pick_from(&self.group_texts, lang)
    }

    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(64);
        out.extend_from_slice(MAGIC);
        out.push(VERSION);
        out.push(self.kind as u8);
        out.push(match self.level {
            Level::Normal => 0,
            Level::Advanced => 1,
            Level::Hidden => 2,
        });
        out.extend_from_slice(&self.order.to_le_bytes());

        let group_bytes = self.group.as_bytes();
        let group_len = group_bytes.len().min(u8::MAX as usize);
        out.push(group_len as u8);
        out.extend_from_slice(&group_bytes[..group_len]);

        encode_texts(&mut out, &self.texts);
        encode_texts(&mut out, &self.group_texts);
        let key = self.key.as_ref().filter(|key| key.len() < u8::MAX as usize);
        if let Some(key) = key {
            out.push(key.len() as u8 + 1);
            out.extend_from_slice(key.as_bytes());
        }
        out
    }

    pub fn decode(data: &[u8]) -> Option<Self> {
        let (magic, rest) = data.split_first_chunk::<4>()?;
        if magic != MAGIC {
            return None;
        }
        let (&ver, rest) = rest.split_first()?;
        if ver != VERSION {
            return None;
        }
        let (&kind_b, rest) = rest.split_first()?;
        let kind = ControlKind::from_u8(kind_b)?;
        let (&level_b, rest) = rest.split_first()?;
        let level = match level_b {
            0 => Level::Normal,
            1 => Level::Advanced,
            2 => Level::Hidden,
            _ => return None,
        };
        let (order_b, rest) = rest.split_first_chunk::<2>()?;
        let order = u16::from_le_bytes(*order_b);

        let (&group_len, rest) = rest.split_first()?;
        let (group_b, rest) = rest.split_at_checked(group_len as usize)?;
        let group = std::str::from_utf8(group_b).ok()?.to_string();

        let (texts, rest) = decode_texts(rest)?;
        let (group_texts, rest) = decode_texts(rest)?;
        let key = match rest.split_first() {
            None | Some((0, _)) => None,
            Some((&len, rest)) => {
                let key = rest.get(..len as usize - 1)?;
                Some(std::str::from_utf8(key).ok()?.to_string())
            }
        };
        Some(Self { kind, level, group, order, texts, group_texts, key })
    }
}

fn pick_from<'a>(texts: &'a [Text], lang: &str) -> Option<&'a Text> {
    texts
        .iter()
        .find(|t| t.lang == lang)
        .or_else(|| texts.iter().find(|t| t.lang == "en"))
        .or_else(|| texts.first())
}

fn encode_texts(out: &mut Vec<u8>, texts: &[Text]) {
    let text_count = texts.len().min(u8::MAX as usize);
    out.push(text_count as u8);
    for t in &texts[..text_count] {
        let lang_b = t.lang.as_bytes();
        let lang_len = lang_b.len().min(u8::MAX as usize);
        out.push(lang_len as u8);
        out.extend_from_slice(&lang_b[..lang_len]);

        let name_b = t.name.as_bytes();
        let name_len = name_b.len().min(u16::MAX as usize);
        out.extend_from_slice(&(name_len as u16).to_le_bytes());
        out.extend_from_slice(&name_b[..name_len]);

        let doc_b = t.doc.as_bytes();
        let doc_len = doc_b.len().min(u16::MAX as usize);
        out.extend_from_slice(&(doc_len as u16).to_le_bytes());
        out.extend_from_slice(&doc_b[..doc_len]);
    }
}

fn decode_texts(mut rest: &[u8]) -> Option<(Vec<Text>, &[u8])> {
    let (&count, more) = rest.split_first()?;
    rest = more;
    let mut texts = Vec::with_capacity(count as usize);
    for _ in 0..count {
        let (&lang_len, more) = rest.split_first()?;
        let (lang_b, more) = more.split_at_checked(lang_len as usize)?;
        let (name_len_b, more) = more.split_first_chunk::<2>()?;
        let (name_b, more) = more.split_at_checked(u16::from_le_bytes(*name_len_b) as usize)?;
        let (doc_len_b, more) = more.split_first_chunk::<2>()?;
        let (doc_b, more) = more.split_at_checked(u16::from_le_bytes(*doc_len_b) as usize)?;
        texts.push(Text {
            lang: std::str::from_utf8(lang_b).ok()?.to_string(),
            name: std::str::from_utf8(name_b).ok()?.to_string(),
            doc: std::str::from_utf8(doc_b).ok()?.to_string(),
        });
        rest = more;
    }
    Some((texts, rest))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_through_binary_encoding() {
        let orig = Control::axis()
            .group("1P")
            .order(3)
            .level(Level::Normal)
            .text("en", "Lever", "Cabinet lever")
            .text("zh", "摇杆", "机台摇杆");
        let bytes = orig.encode();
        assert_eq!(&bytes[..5], b"SINS\x01");
        assert_eq!(Control::decode(&bytes), Some(orig.clone()));
        assert_eq!(Control::decode(b"bad"), None);

        let with_group_texts = Control::button()
            .group("ir")
            .group_text("en", "AIR Sensors")
            .group_text("zh", "红外感应")
            .key("4")
            .text("en", "AIR 1", "");
        let mut bytes = with_group_texts.encode();
        assert_eq!(&bytes[..5], b"SINS\x01");
        assert_eq!(Control::decode(&bytes), Some(with_group_texts.clone()));
        // What a later one says more is after it.
        bytes.extend([7, 7, 7]);
        assert_eq!(Control::decode(&bytes), Some(with_group_texts));

        // None is not the same as one that the user may choose.
        let none = Control::button().key("");
        assert_eq!(Control::decode(&none.encode()), Some(none));
        assert_eq!(Control::decode(&Control::button().encode()).unwrap().key, None);

        // What the game sets is described the same way, and told from what plugins set.
        let lamp = Control::lamp().group("lights").text("en", "Camera ring light", "");
        assert_eq!(Control::decode(&lamp.encode()), Some(lamp.clone()));
        assert!(lamp.kind.is_output() && Control::colors().kind.is_output());
        assert!(!orig.kind.is_output() && !Control::button().kind.is_output());
    }
}
