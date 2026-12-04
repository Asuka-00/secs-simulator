//! SML parse / format helpers around `secs4rs::sml`.

use secs4rs::hsms::HsmsMessage;
use secs4rs::secs2::Secs2;
use secs4rs::sml::SmlMessage;
use serde::{Deserialize, Serialize};

use crate::error::{AppError, AppResult};
use crate::session::log::LogEntry;

/// Parsed SML header + body snapshot for UI.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ParsedSml {
    pub stream: i32,
    pub function: i32,
    pub wbit: bool,
    pub summary: String,
}

/// Result of sending an SML primary.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SendSmlResult {
    pub stream: i32,
    pub function: i32,
    pub wbit: bool,
    pub summary: String,
    /// Present when W-bit and a reply arrived within T3 (sync send only).
    pub reply: Option<ReplyInfo>,
    /// W-bit primary: reply will arrive later via `session-event` (`send_done` / `error`).
    #[serde(default)]
    pub waiting: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReplyInfo {
    pub stream: i32,
    pub function: i32,
    pub summary: String,
    pub sml: Option<String>,
    pub hex: Option<String>,
}

pub fn parse_sml(text: &str) -> AppResult<SmlMessage> {
    let msg = SmlMessage::of(text.trim()).map_err(|e| AppError::Message(format!("SML: {e}")))?;
    check_ranges(text)?;
    Ok(msg)
}

/// The vendored parser wraps numbers that do not fit (`<U1 300>` would send 44); reject them.
/// Runs after a successful parse, so the text is known to be well formed.
fn check_ranges(text: &str) -> AppResult<()> {
    // every second piece is inside quotes; the parser has no escaped quotes
    let bare = text.split('"').step_by(2).collect::<Vec<_>>().join(" ");
    for item in bare.split('<').skip(1) {
        let item = item.split('>').next().unwrap_or("").trim_start();
        let end = item.find(|c: char| !c.is_ascii_alphanumeric()).unwrap_or(item.len());
        let ty = item[..end].to_ascii_uppercase();
        let mut values = item[end..].trim_start();
        if values.starts_with('[') {
            values = values.split_once(']').map_or("", |(_, rest)| rest);
        }
        let (min, max): (i128, i128) = match ty.as_str() {
            "A" | "B" | "BOOLEAN" | "U1" => (0, u8::MAX.into()),
            "U2" => (0, u16::MAX.into()),
            "U4" => (0, u32::MAX.into()),
            "U8" => (0, u64::MAX.into()),
            "I1" => (i8::MIN.into(), i8::MAX.into()),
            "I2" => (i16::MIN.into(), i16::MAX.into()),
            "I4" => (i32::MIN.into(), i32::MAX.into()),
            "I8" => (i64::MIN.into(), i64::MAX.into()),
            _ => continue,
        };
        for token in values.split_whitespace() {
            let value = match token.strip_prefix("0x").or_else(|| token.strip_prefix("0X")) {
                Some(hex) => i128::from_str_radix(hex, 16),
                None => token.parse(),
            };
            // not a number (T, F): the parser has already judged it
            if value.is_ok_and(|v| v < min || v > max) {
                return Err(AppError::Message(format!("SML: {token} does not fit in {ty}")));
            }
        }
    }
    Ok(())
}

/// SML that [`parse_sml`] reads back to the same message. `None` for the item types it
/// cannot read (J, 2-byte characters).
pub fn to_sml(stream: i32, function: i32, wbit: bool, body: &Secs2) -> Option<String> {
    let w = if wbit { " W" } else { "" };
    let body = match body {
        Secs2::Empty => String::new(),
        item => format!("\n{}", sml_item(item, 0)?),
    };
    Some(format!("S{stream}F{function}{w}{body}."))
}

fn sml_item(item: &Secs2, indent: usize) -> Option<String> {
    let pad = "  ".repeat(indent);
    fn all<T: ToString>(ty: &str, values: &[T]) -> String {
        values.iter().fold(ty.to_string(), |s, v| s + " " + &v.to_string())
    }
    let inner = match item {
        Secs2::List(items) => {
            let mut s = String::from("L");
            for child in items {
                s.push('\n');
                s.push_str(&sml_item(child, indent + 1)?);
            }
            if !items.is_empty() {
                s.push_str(&format!("\n{pad}"));
            }
            s
        }
        Secs2::Ascii(text) => {
            // quotes and control characters go outside the quoted parts, as bytes
            let (mut s, mut quoted) = (String::from("A \""), true);
            for c in text.chars() {
                let escape = c == '"' || c.is_ascii_control();
                if escape == quoted {
                    s.push_str(if escape { "\"" } else { " \"" });
                    quoted = !escape;
                }
                if escape {
                    s.push_str(&format!(" 0x{:02X}", c as u32));
                } else {
                    s.push(c);
                }
            }
            if quoted {
                s.push('"');
            }
            s
        }
        Secs2::Binary(v) => v.iter().fold("B".into(), |s: String, b| s + &format!(" 0x{b:02X}")),
        Secs2::Boolean(v) => v.iter().fold("BOOLEAN".into(), |s: String, b| s + if *b { " T" } else { " F" }),
        Secs2::Int1(v) => all("I1", v),
        Secs2::Int2(v) => all("I2", v),
        Secs2::Int4(v) => all("I4", v),
        Secs2::Int8(v) => all("I8", v),
        Secs2::Uint1(v) => all("U1", v),
        Secs2::Uint2(v) => all("U2", v),
        Secs2::Uint4(v) => all("U4", v),
        Secs2::Uint8(v) => all("U8", v),
        Secs2::Float4(v) => all("F4", v),
        Secs2::Float8(v) => all("F8", v),
        _ => return None,
    };
    Some(format!("{pad}<{inner}>"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_that_do_not_fit_are_rejected_not_wrapped() {
        for bad in ["<U1 300>", "<U4 -5>", "<B 300>", "<I1 200>", "<I2[2] 1 40000>", "<L <U1 0x100>>", "<A 0400>"] {
            assert!(parse_sml(&format!("S1F1 {bad}.")).is_err(), "{bad}");
        }
        // limits, hex, size brackets, and numbers inside quotes are fine
        parse_sml(r#"S1F1 <L <U1[2] 0 255> <I1 -128 127> <B 0xFF> <A "<U1 999>"> <BOOLEAN T F>>."#).unwrap();
    }

    #[test]
    fn written_sml_reads_back_unchanged() {
        let list = |items| Secs2::list(items).unwrap();
        let body = list(vec![
            Secs2::ascii("say \"hi\"\r\n<中> .").unwrap(),
            Secs2::ascii("\"").unwrap(),
            Secs2::ascii("").unwrap(),
            Secs2::binary(vec![0, 9, 16, 255]).unwrap(),
            Secs2::bool_values(vec![true, false]).unwrap(),
            Secs2::uint4(vec![1, u32::MAX]).unwrap(),
            Secs2::int8(vec![i64::MIN]).unwrap(),
            Secs2::float8(vec![-0.25, 3.0]).unwrap(),
            list(vec![]),
            list(vec![list(vec![Secs2::uint1(vec![]).unwrap()])]),
        ]);
        let text = to_sml(6, 11, true, &body).unwrap();
        let back = parse_sml(&text).unwrap_or_else(|e| panic!("{e}\n{text}"));
        assert_eq!((back.get_stream(), back.get_function(), back.wbit()), (6, 11, true));
        assert_eq!(back.secs2(), &body, "{text}");
        assert_eq!(to_sml(1, 1, true, &Secs2::empty()).unwrap(), "S1F1 W.");
    }
}

pub fn parsed_preview(text: &str) -> AppResult<ParsedSml> {
    let m = parse_sml(text)?;
    let w = if m.wbit() { " W" } else { "" };
    Ok(ParsedSml {
        stream: m.get_stream(),
        function: m.get_function(),
        wbit: m.wbit(),
        summary: format!("S{}F{}{w}", m.get_stream(), m.get_function()),
    })
}

pub fn reply_info(msg: &HsmsMessage) -> ReplyInfo {
    let entry = LogEntry::from_hsms(msg, crate::session::log::LogDirection::Rx);
    ReplyInfo {
        stream: msg.get_stream(),
        function: msg.get_function(),
        summary: entry.summary,
        sml: entry.sml,
        hex: entry.hex,
    }
}
