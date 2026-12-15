//! Prefabricated SECS message catalog (SMD import + per-message AutoReply).
//! 预制 SECS 消息目录（SMD 导入 + 按消息 AutoReply）。

mod body_tree;
mod data_item;
mod smd;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use secs4rs::hsms::HsmsMessage;
use secs4rs::hsms_ss::HsmsSsCommunicator;
use secs4rs::secs2::Secs2;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::error::AppResult;
use crate::session::config::Role;
pub use body_tree::{interpolate_text, leaf_text, secs2_to_body_tree};
use body_tree::{body_tree_to_secs2, interpolate_tree, set_leaf, BodyItem};
use data_item::body_tree_to_sml;
pub use smd::export_smd_xml;
use smd::parse_smd_xml;

/// Bundled example dictionary. New sessions load this by default.
pub const DEFAULT_SMD_XML: &str = include_str!("../../../default.SMD");
pub const DEFAULT_SMD_SOURCE: &str = "default.SMD";

/// Shared live catalog for open runtime (hot-updatable).
/// Live copy the receive path reads: cloning it is a pointer bump, so no lock is
/// held while replying and nothing is copied per message.
pub type SharedCatalog = Arc<Mutex<Arc<MessageCatalog>>>;

pub fn new_shared_catalog(catalog: MessageCatalog) -> SharedCatalog {
    Arc::new(Mutex::new(Arc::new(catalog)))
}

pub fn default_catalog() -> MessageCatalog {
    let mut cat = MessageCatalog::default();
    cat.import_smd(DEFAULT_SMD_XML, DEFAULT_SMD_SOURCE)
        .expect("bundled default.SMD");
    cat
}

/// One prefabricated message (from SMD or hand-edited).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PrefabMessage {
    pub id: String,
    pub message_name: String,
    pub description: String,
    /// Pair group, e.g. `S1F1` / `S1F13`.
    pub pair_name: String,
    pub stream: i32,
    pub function: i32,
    /// `H->E` or `H<-E`.
    pub direction: String,
    pub wait: bool,
    pub auto_reply: bool,
    pub no_logging: bool,
    /// SML-style body (legacy / fallback). Empty string = empty body.
    pub body_sml: String,
    /// Structured body tree (preferred for UI editor; preserves ItemName).
    #[serde(default)]
    pub body_tree: Vec<BodyItem>,
}

impl PrefabMessage {
    pub fn sx_fy(&self) -> String {
        format!("S{}F{}", self.stream, self.function)
    }

    pub fn is_host_to_equip(&self) -> bool {
        self.direction.contains("H->E") || self.direction.contains("H-&gt;E")
    }

    pub fn is_equip_to_host(&self) -> bool {
        self.direction.contains("H<-E") || self.direction.contains("H-&lt;E")
    }

    /// Direction this role **receives**.
    pub fn is_inbound_for(&self, role: &Role) -> bool {
        match role {
            Role::Equipment => self.is_host_to_equip(),
            Role::Host => self.is_equip_to_host(),
        }
    }

    /// Direction this role **sends**.
    pub fn is_outbound_for(&self, role: &Role) -> bool {
        match role {
            Role::Equipment => self.is_equip_to_host(),
            Role::Host => self.is_host_to_equip(),
        }
    }

    /// The body with some leaf values replaced, as `(path, value)`.
    pub fn body_secs2_with(&self, values: &[(&str, &str)]) -> AppResult<Secs2> {
        let empty = HashMap::new();
        self.body_secs2_with_vars(values, &empty)
    }

    /// The body with leaf overrides and `{{var}}` interpolation using session variables.
    pub fn body_secs2_with_vars(
        &self,
        values: &[(&str, &str)],
        vars: &HashMap<String, String>,
    ) -> AppResult<Secs2> {
        if values.is_empty() && vars.is_empty() {
            return self.body_secs2();
        }
        if !self.body_tree.is_empty() {
            let mut tree = self.body_tree.clone();
            for (path, value) in values {
                set_leaf(&mut tree, path, value)?;
            }
            interpolate_tree(&mut tree, vars);
            return body_tree_to_secs2(&tree);
        }
        if values.is_empty() {
            let interpolated = interpolate_text(&self.body_sml, vars);
            return parse_body_sml(&interpolated);
        }
        // Fallback: parse SML into tree so leaf overrides still work
        let base = parse_body_sml(&self.body_sml)?;
        let mut tree = secs2_to_body_tree(&base);
        for (path, value) in values {
            set_leaf(&mut tree, path, value)?;
        }
        interpolate_tree(&mut tree, vars);
        body_tree_to_secs2(&tree)
    }

    /// Build an editable prefab message from an SML string (e.g. captured in log).
    pub fn from_sml(sml: &str, direction: String, name: Option<String>) -> AppResult<Self> {
        let parsed = crate::sml_bridge::parse_sml(sml)?;
        let stream = parsed.get_stream();
        let function = parsed.get_function();
        let wait = parsed.wbit();
        let body_tree = secs2_to_body_tree(parsed.secs2());
        let body_sml = body_tree_to_sml(&body_tree);
        let pair_fn = if function > 0 && function % 2 == 0 {
            function - 1
        } else {
            function
        };
        let sx = format!("S{stream}F{function}");
        let message_name = name
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| format!("{sx}_Log"));
        Ok(Self {
            id: Uuid::new_v4().to_string(),
            message_name,
            description: String::new(),
            pair_name: format!("S{stream}F{pair_fn}"),
            stream,
            function,
            direction,
            wait,
            auto_reply: false,
            no_logging: false,
            body_sml,
            body_tree,
        })
    }

    /// Prefer structured tree; fall back to SML.
    pub fn body_secs2(&self) -> AppResult<Secs2> {
        if !self.body_tree.is_empty() {
            return body_tree_to_secs2(&self.body_tree);
        }
        parse_body_sml(&self.body_sml)
    }

    /// Sync `body_sml` from tree (call after UI tree edits).
    pub fn sync_body_sml_from_tree(&mut self) {
        if self.body_tree.is_empty() {
            if self.body_sml.trim().is_empty() {
                return;
            }
            // Keep sml-only messages as-is.
            return;
        }
        self.body_sml = body_tree_to_sml(&self.body_tree);
    }
}

/// Per-session message library.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct MessageCatalog {
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub messages: Vec<PrefabMessage>,
}

impl MessageCatalog {
    pub fn len(&self) -> usize {
        self.messages.len()
    }

    pub fn is_empty(&self) -> bool {
        self.messages.is_empty()
    }

    pub fn get(&self, id: &str) -> Option<&PrefabMessage> {
        self.messages.iter().find(|m| m.id == id)
    }

    pub fn get_mut(&mut self, id: &str) -> Option<&mut PrefabMessage> {
        self.messages.iter_mut().find(|m| m.id == id)
    }

    pub fn upsert(&mut self, msg: PrefabMessage) {
        if let Some(slot) = self.messages.iter_mut().find(|m| m.id == msg.id) {
            *slot = msg;
        } else {
            self.messages.push(msg);
        }
    }

    pub fn remove(&mut self, id: &str) -> bool {
        let before = self.messages.len();
        self.messages.retain(|m| m.id != id);
        self.messages.len() != before
    }

    /// Replace entire catalog from SMD XML text.
    pub fn import_smd(&mut self, xml: &str, source: impl Into<String>) -> AppResult<usize> {
        let parsed = parse_smd_xml(xml)?;
        let n = parsed.len();
        self.source = source.into();
        self.messages = parsed;
        Ok(n)
    }

    /// Export entire catalog to GWGEM-style `.SMD` XML text.
    pub fn export_smd(&self) -> String {
        export_smd_xml(&self.messages)
    }

    /// Whether logging should be suppressed for a DATA message based on catalog `no_logging`.
    pub fn should_suppress_log(&self, role: &Role, stream: i32, function: i32, is_tx: bool) -> bool {
        self.messages.iter().any(|m| {
            m.stream == stream
                && m.function == function
                && m.no_logging
                && if is_tx {
                    m.is_outbound_for(role)
                } else {
                    m.is_inbound_for(role)
                }
        })
    }

    /// Find inbound primary with AutoReply for received SxFy.
    pub fn find_auto_reply_primary(
        &self,
        role: &Role,
        stream: i32,
        function: i32,
    ) -> Option<&PrefabMessage> {
        self.messages.iter().find(|m| {
            m.stream == stream
                && m.function == function
                && m.auto_reply
                && m.is_inbound_for(role)
        })
    }

    /// Find secondary reply for a primary (same pair + variant description, outbound).
    ///
    /// SMD reuses PairName for many S6F11 events; Description (ALARM_SET, …) is the
    /// variant key that pairs each S6F11 with its S6F12.
    pub fn find_reply_for(&self, role: &Role, primary: &PrefabMessage) -> Option<&PrefabMessage> {
        let reply_fn = if primary.function % 2 == 1 {
            primary.function + 1
        } else {
            return None;
        };
        let desc = primary.description.trim();
        // 1) Same pair + same Description (event variant) + outbound
        if !desc.is_empty() {
            if let Some(m) = self.messages.iter().find(|m| {
                m.pair_name == primary.pair_name
                    && m.stream == primary.stream
                    && m.function == reply_fn
                    && m.description.trim() == desc
                    && m.is_outbound_for(role)
            }) {
                return Some(m);
            }
        }
        // 2) Same pair + reply function + outbound
        self.messages
            .iter()
            .find(|m| {
                m.pair_name == primary.pair_name
                    && m.stream == primary.stream
                    && m.function == reply_fn
                    && m.is_outbound_for(role)
            })
            .or_else(|| {
                self.messages.iter().find(|m| {
                    m.stream == primary.stream
                        && m.function == reply_fn
                        && m.is_outbound_for(role)
                })
            })
    }
}

/// Parse body SML fragment into Secs2.
/// Accepts empty, full SML message, or bare body (`<L ...>` / `L:0` style from our formatter).
pub fn parse_body_sml(body: &str) -> AppResult<Secs2> {
    let t = body.trim();
    if t.is_empty() || t == "." {
        return Ok(Secs2::empty());
    }
    // Full message: SxFy ...
    if t.starts_with('S') || t.starts_with('s') {
        let msg = crate::sml_bridge::parse_sml(t)?;
        return Ok(msg.secs2().clone());
    }
    // Wrap bare body as S0F0 for secs4rs SML parser.
    let wrapped = if t.ends_with('.') {
        format!("S0F0 {t}")
    } else {
        format!("S0F0 {t}.")
    };
    let msg = crate::sml_bridge::parse_sml(&wrapped)?;
    Ok(msg.secs2().clone())
}

/// Resolve catalog auto-reply for an inbound DATA primary (protocol-agnostic).
pub fn resolve_catalog_auto_reply(
    stream: i32,
    function: i32,
    wbit: bool,
    catalog: &MessageCatalog,
    role: &Role,
    vars: &HashMap<String, String>,
) -> Option<(i32, i32, String, Secs2)> {
    // Only reply to W-bit primaries (or odd functions that expect reply).
    if !wbit && function % 2 == 0 {
        return None;
    }
    let req = catalog.find_auto_reply_primary(role, stream, function)?;
    let reply = catalog.find_reply_for(role, req)?;
    let body = reply.body_secs2_with_vars(&[], vars).ok()?;
    let note = format!(
        "auto-reply {} → {} ({})",
        req.sx_fy(),
        reply.sx_fy(),
        reply.message_name
    );
    Some((reply.stream, reply.function, note, body))
}

/// Try catalog auto-reply for a received DATA primary.
pub fn try_catalog_auto_reply(
    comm: &HsmsSsCommunicator,
    primary: &HsmsMessage,
    catalog: &MessageCatalog,
    role: &Role,
) -> Option<String> {
    if !primary.is_data_message() {
        return None;
    }
    let vars = HashMap::new();
    let (stream, function, note, body) = resolve_catalog_auto_reply(
        primary.get_stream(),
        primary.get_function(),
        primary.wbit(),
        catalog,
        role,
        &vars,
    )?;
    match comm.send_data_reply(primary, stream, function, false, body) {
        Ok(()) => Some(note),
        Err(_) => None,
    }
}

/// Build a new empty editable message.
pub fn new_blank_message() -> PrefabMessage {
    PrefabMessage {
        id: Uuid::new_v4().to_string(),
        message_name: "NewMessage".into(),
        description: String::new(),
        pair_name: "S1F1".into(),
        stream: 1,
        function: 1,
        direction: "H->E".into(),
        wait: true,
        auto_reply: false,
        no_logging: false,
        body_sml: String::new(),
        body_tree: vec![],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_smd_sample_header() {
        let xml = r#"<?xml version="1.0"?>
<SECSMessage>
  <AreYouThere>
    <Header>
      <MessageName>AreYouThere</MessageName>
      <Description PairName="S1F1">Are You There Request</Description>
      <Stream>1</Stream>
      <Function>1</Function>
      <Direction>H-&gt;E</Direction>
      <Wait>True</Wait>
      <AutoReply>True</AutoReply>
      <NoLogging>False</NoLogging>
    </Header>
    <DataItem />
  </AreYouThere>
  <OnLineData>
    <Header>
      <MessageName>OnLineData</MessageName>
      <Description PairName="S1F1">Are You There Request</Description>
      <Stream>1</Stream>
      <Function>2</Function>
      <Direction>H&lt;-E</Direction>
      <Wait>False</Wait>
      <AutoReply>False</AutoReply>
      <NoLogging>False</NoLogging>
    </Header>
    <DataItem>
      <L Count="2" Fixed="True" ItemName="">
        <A Count="6" Fixed="True" ItemName="MDLN">AIMFAb</A>
        <A Count="6" Fixed="True" ItemName="SOFTREV">V01R01</A>
      </L>
    </DataItem>
  </OnLineData>
</SECSMessage>"#;
        let mut cat = MessageCatalog::default();
        let n = cat.import_smd(xml, "test.smd").unwrap();
        assert_eq!(n, 2);
        assert!(cat.messages[0].auto_reply);
        assert!(cat.messages[0].wait);
        assert_eq!(cat.messages[0].stream, 1);
        assert_eq!(cat.messages[0].function, 1);
        assert!(cat.messages[0].is_host_to_equip());

        let reply = cat.find_reply_for(&Role::Equipment, &cat.messages[0]).unwrap();
        assert_eq!(reply.function, 2);
        assert!(reply.is_equip_to_host());
        assert!(!reply.body_tree.is_empty());
        assert_eq!(reply.body_tree[0].item_type, "L");
        assert_eq!(reply.body_tree[0].children[0].name, "MDLN");
        assert_eq!(reply.body_tree[0].children[0].value, "AIMFAb");
        let body = reply.body_secs2().unwrap();
        assert_eq!(body.get_ascii_at(&[0]).unwrap(), "AIMFAb");
        assert_eq!(body.get_ascii_at(&[1]).unwrap(), "V01R01");
    }

    #[test]
    fn import_default_smd() {
        let cat = default_catalog();
        assert!(cat.messages.len() > 10, "expected many messages, got {}", cat.messages.len());
        let p = cat
            .find_auto_reply_primary(&Role::Equipment, 1, 13)
            .expect("S1F13 auto primary for equip");
        let r = cat.find_reply_for(&Role::Equipment, p).unwrap();
        assert_eq!(r.function, 14);
    }

    #[test]
    fn default_smd_s6f11_empty_ascii_encodes() {
        let cat = default_catalog();
        let m = cat
            .messages
            .iter()
            .find(|m| m.stream == 6 && m.function == 11)
            .expect("S6F11");
        let body = m.body_secs2().expect("empty <A Count=0> must encode");
        assert!(!body.is_empty_item());
        // Equip catalog must not AR this primary (H<-E); Host can.
        assert!(cat
            .find_auto_reply_primary(&Role::Equipment, 6, 11)
            .is_none());
        assert!(cat.find_auto_reply_primary(&Role::Host, 6, 11).is_some());
    }
}
