//! Parse GWGEM-style `.SMD` (SECSMessage XML) into prefab messages.
//! 解析 GWGEM 风格 `.SMD`（SECSMessage XML）为预制消息。

use roxmltree::{Document, Node};
use uuid::Uuid;

use super::data_item::{body_tree_to_sml, data_item_node_to_tree};
use super::PrefabMessage;
use crate::error::{AppError, AppResult};

pub fn parse_smd_file(path: &std::path::Path) -> AppResult<Vec<PrefabMessage>> {
    let xml = std::fs::read_to_string(path)
        .map_err(|e| AppError::Message(format!("read SMD failed: {e}")))?;
    parse_smd_xml(&xml)
}

pub fn parse_smd_xml(xml: &str) -> AppResult<Vec<PrefabMessage>> {
    let doc = Document::parse(xml)
        .map_err(|e| AppError::Message(format!("SMD XML parse error: {e}")))?;
    let root = doc.root_element();
    if root.tag_name().name() != "SECSMessage" {
        return Err(AppError::Message(format!(
            "expected root <SECSMessage>, got <{}>",
            root.tag_name().name()
        )));
    }

    let mut out = Vec::new();
    for child in root.children().filter(|n| n.is_element()) {
        if let Some(msg) = parse_message_element(child)? {
            out.push(msg);
        }
    }
    Ok(out)
}

fn parse_message_element(node: Node<'_, '_>) -> AppResult<Option<PrefabMessage>> {
    let header = match node.children().find(|n| n.is_element() && n.tag_name().name() == "Header")
    {
        Some(h) => h,
        None => return Ok(None),
    };

    let raw_message_name = text_of(header, "MessageName")
        .unwrap_or_else(|| node.tag_name().name().to_string());
    let desc_node = header
        .children()
        .find(|n| n.is_element() && n.tag_name().name() == "Description");
    let description = desc_node
        .and_then(|n| n.text())
        .unwrap_or("")
        .trim()
        .to_string();
    let pair_name = desc_node
        .and_then(|n| n.attribute("PairName"))
        .map(|s| s.to_string())
        .unwrap_or_else(|| {
            let s = text_of(header, "Stream").unwrap_or_else(|| "0".into());
            let f = text_of(header, "Function").unwrap_or_else(|| "0".into());
            format!("S{s}F{f}")
        });
    // SMD often sets MessageName to bare "S6F11" and puts the real title in
    // Description (ALARM_SET, CARRIER_ID_ERROR, …). Prefer Description for UI name.
    let message_name = {
        let sx_like = raw_message_name.eq_ignore_ascii_case(&pair_name)
            || {
                let re_ok = raw_message_name
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric())
                    && raw_message_name.to_ascii_uppercase().starts_with('S')
                    && raw_message_name.contains('F');
                re_ok && description.len() > 0 && description != raw_message_name
            };
        if sx_like && !description.is_empty() {
            description.clone()
        } else {
            raw_message_name
        }
    };

    let stream: i32 = text_of(header, "Stream")
        .ok_or_else(|| AppError::Message("missing Stream".into()))?
        .parse()
        .map_err(|_| AppError::Message("invalid Stream".into()))?;
    let function: i32 = text_of(header, "Function")
        .ok_or_else(|| AppError::Message("missing Function".into()))?
        .parse()
        .map_err(|_| AppError::Message("invalid Function".into()))?;

    let direction_raw = text_of(header, "Direction").unwrap_or_default();
    let direction = normalize_direction(&direction_raw);
    let wait = parse_bool(&text_of(header, "Wait").unwrap_or_else(|| "False".into()));
    let auto_reply = parse_bool(&text_of(header, "AutoReply").unwrap_or_else(|| "False".into()));
    let no_logging = parse_bool(&text_of(header, "NoLogging").unwrap_or_else(|| "False".into()));

    let (body_tree, body_sml) = if let Some(di) = node
        .children()
        .find(|n| n.is_element() && n.tag_name().name() == "DataItem")
    {
        let tree = data_item_node_to_tree(di)?;
        let sml = body_tree_to_sml(&tree);
        (tree, sml)
    } else {
        (vec![], String::new())
    };

    Ok(Some(PrefabMessage {
        id: Uuid::new_v4().to_string(),
        message_name,
        description,
        pair_name,
        stream,
        function,
        direction,
        wait,
        auto_reply,
        no_logging,
        body_sml,
        body_tree,
    }))
}

fn text_of(parent: Node<'_, '_>, tag: &str) -> Option<String> {
    parent
        .children()
        .find(|n| n.is_element() && n.tag_name().name() == tag)
        .and_then(|n| n.text())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

fn parse_bool(s: &str) -> bool {
    matches!(s.trim().to_ascii_lowercase().as_str(), "true" | "1" | "yes")
}

fn normalize_direction(raw: &str) -> String {
    // XML may decode entities already; keep compact form.
    let s = raw
        .replace("&gt;", ">")
        .replace("&lt;", "<")
        .replace(" ", "");
    if s.contains("H->E") || s == "H->E" {
        "H->E".into()
    } else if s.contains("H<-E") || s == "H<-E" {
        "H<-E".into()
    } else {
        raw.trim().to_string()
    }
}

/// Export prefabricated messages back to GWGEM-compatible `.SMD` XML.
pub fn export_smd_xml(messages: &[PrefabMessage]) -> String {
    let mut out = String::from("<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<SECSMessage>\n");
    for (idx, msg) in messages.iter().enumerate() {
        let tag = xml_tag_name(&msg.message_name, msg.stream, msg.function, idx);
        let dir = if msg.is_host_to_equip() {
            "H-&gt;E"
        } else if msg.is_equip_to_host() {
            "H&lt;-E"
        } else {
            &xml_escape(&msg.direction)
        };
        let pair = if msg.pair_name.trim().is_empty() {
            msg.sx_fy()
        } else {
            msg.pair_name.clone()
        };
        let desc = if msg.description.trim().is_empty() {
            msg.message_name.clone()
        } else {
            msg.description.clone()
        };
        out.push_str(&format!("  <{tag}>\n"));
        out.push_str("    <Header>\n");
        out.push_str(&format!(
            "      <MessageName>{}</MessageName>\n",
            xml_escape(&msg.message_name)
        ));
        out.push_str(&format!(
            "      <Description PairName=\"{}\">{}</Description>\n",
            xml_escape(&pair),
            xml_escape(&desc)
        ));
        out.push_str(&format!("      <Stream>{}</Stream>\n", msg.stream));
        out.push_str(&format!("      <Function>{}</Function>\n", msg.function));
        out.push_str(&format!("      <Direction>{dir}</Direction>\n"));
        out.push_str(&format!("      <Wait>{}</Wait>\n", if msg.wait { "True" } else { "False" }));
        out.push_str(&format!(
            "      <AutoReply>{}</AutoReply>\n",
            if msg.auto_reply { "True" } else { "False" }
        ));
        out.push_str(&format!(
            "      <NoLogging>{}</NoLogging>\n",
            if msg.no_logging { "True" } else { "False" }
        ));
        out.push_str("    </Header>\n");

        let tree = if !msg.body_tree.is_empty() {
            msg.body_tree.clone()
        } else if let Ok(secs2) = msg.body_secs2() {
            super::body_tree::secs2_to_body_tree(&secs2)
        } else {
            vec![]
        };

        if tree.is_empty() {
            out.push_str("    <DataItem />\n");
        } else {
            out.push_str("    <DataItem>\n");
            for item in &tree {
                write_body_item(&mut out, item, 3);
            }
            out.push_str("    </DataItem>\n");
        }
        out.push_str(&format!("  </{tag}>\n"));
    }
    out.push_str("</SECSMessage>\n");
    out
}

fn write_body_item(out: &mut String, item: &super::body_tree::BodyItem, indent: usize) {
    let pad = "  ".repeat(indent);
    let ty = item.item_type.to_ascii_uppercase();
    let tag = match ty.as_str() {
        "BOOLEAN" | "BOOL" => "Boolean",
        "L" => "L",
        "A" => "A",
        "B" => "B",
        "J" => "J",
        "U1" => "U1",
        "U2" => "U2",
        "U4" => "U4",
        "U8" => "U8",
        "I1" => "I1",
        "I2" => "I2",
        "I4" => "I4",
        "I8" => "I8",
        "F4" => "F4",
        "F8" => "F8",
        _ => "A",
    };
    let name_attr = xml_escape(&item.name);
    if tag == "L" {
        let count = item.children.len();
        if count == 0 {
            out.push_str(&format!(
                "{pad}<L Count=\"0\" Fixed=\"True\" ItemName=\"{name_attr}\" />\n"
            ));
        } else {
            out.push_str(&format!(
                "{pad}<L Count=\"{count}\" Fixed=\"True\" ItemName=\"{name_attr}\">\n"
            ));
            for child in &item.children {
                write_body_item(out, child, indent + 1);
            }
            out.push_str(&format!("{pad}</L>\n"));
        }
        return;
    }
    let count = if tag == "A" || tag == "J" {
        item.value.len()
    } else {
        item.value.split_whitespace().count()
    };
    let content = if (tag == "A" || tag == "J") && (item.value.starts_with(' ') || item.value.ends_with(' ')) {
        format!("\"{}\"", xml_escape(&item.value))
    } else {
        xml_escape(&item.value)
    };
    if content.is_empty() {
        out.push_str(&format!(
            "{pad}<{tag} Count=\"{count}\" Fixed=\"True\" ItemName=\"{name_attr}\" />\n"
        ));
    } else {
        out.push_str(&format!(
            "{pad}<{tag} Count=\"{count}\" Fixed=\"True\" ItemName=\"{name_attr}\">{content}</{tag}>\n"
        ));
    }
}

fn xml_tag_name(name: &str, stream: i32, function: i32, idx: usize) -> String {
    let mut s = String::new();
    for c in name.chars() {
        if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
            s.push(c);
        } else if !s.ends_with('_') && !s.is_empty() {
            s.push('_');
        }
    }
    let s = s.trim_matches('_');
    if s.is_empty() || !s.chars().next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_') {
        format!("S{stream}F{function}_{idx}")
    } else {
        s.to_string()
    }
}

fn xml_escape(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for c in raw.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod smd_export_tests {
    use super::*;

    #[test]
    fn default_smd_roundtrips_through_export() {
        let cat = crate::catalog::default_catalog();
        let xml = export_smd_xml(&cat.messages);
        let parsed = parse_smd_xml(&xml).expect("exported SMD must parse");
        assert_eq!(parsed.len(), cat.messages.len());
        for (orig, back) in cat.messages.iter().zip(parsed.iter()) {
            assert_eq!(orig.stream, back.stream);
            assert_eq!(orig.function, back.function);
            assert_eq!(orig.direction, back.direction);
            assert_eq!(orig.wait, back.wait);
            assert_eq!(orig.auto_reply, back.auto_reply);
            assert_eq!(orig.no_logging, back.no_logging);
            assert_eq!(
                orig.body_secs2().unwrap(),
                back.body_secs2().unwrap(),
                "body mismatch on S{}F{} {}",
                orig.stream,
                orig.function,
                orig.message_name
            );
        }
    }
}
