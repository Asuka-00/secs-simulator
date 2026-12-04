//! Branch compare + SECS-II body path extract.

use secs4rs::hsms::HsmsMessage;
use secs4rs::secs2::Secs2;

use crate::catalog::leaf_text;
use crate::error::{AppError, AppResult};

use super::model::{BranchCase, BranchClause, BranchData, FieldSet};

#[derive(Debug, Clone)]
pub struct NodeResult {
    pub stream: i32,
    pub function: i32,
    pub body: Secs2,
    pub sml: String,
}

impl NodeResult {
    pub fn sx_fy(&self) -> String {
        format!("S{}F{}", self.stream, self.function)
    }

    pub fn from_hsms(msg: &HsmsMessage) -> Self {
        let body = msg.secs2().clone();
        Self {
            stream: msg.get_stream(),
            function: msg.get_function(),
            sml: compact_sml(msg.get_stream(), msg.get_function(), &body),
            body,
        }
    }
}

pub fn parse_path(path: &str) -> Vec<usize> {
    path.split('.')
        .filter(|p| !p.is_empty())
        .filter_map(|p| p.parse().ok())
        .collect()
}

/// First numeric / binary / bool / ascii leaf (GEM ACK-style).
pub fn first_ack_value(item: &Secs2) -> Option<String> {
    match item {
        Secs2::List(xs) => xs.iter().find_map(first_ack_value),
        Secs2::Binary(b) if !b.is_empty() => Some(b[0].to_string()),
        Secs2::Uint1(v) if !v.is_empty() => Some(v[0].to_string()),
        Secs2::Uint2(v) if !v.is_empty() => Some(v[0].to_string()),
        Secs2::Uint4(v) if !v.is_empty() => Some(v[0].to_string()),
        Secs2::Uint8(v) if !v.is_empty() => Some(v[0].to_string()),
        Secs2::Int1(v) if !v.is_empty() => Some(v[0].to_string()),
        Secs2::Int2(v) if !v.is_empty() => Some(v[0].to_string()),
        Secs2::Int4(v) if !v.is_empty() => Some(v[0].to_string()),
        Secs2::Int8(v) if !v.is_empty() => Some(v[0].to_string()),
        Secs2::Float4(v) if !v.is_empty() => Some(v[0].to_string()),
        Secs2::Float8(v) if !v.is_empty() => Some(v[0].to_string()),
        Secs2::Boolean(v) if !v.is_empty() => Some(if v[0] { "1".into() } else { "0".into() }),
        Secs2::Ascii(s) => Some(s.clone()),
        Secs2::Empty => None,
        _ => None,
    }
}

pub fn item_at_path(body: &Secs2, path: &str) -> Option<Secs2> {
    body.get_item(&parse_path(path)).ok().cloned()
}

pub fn field_value(result: &NodeResult, field: &str, path: Option<&str>) -> Option<String> {
    match field {
        "sxFy" => Some(result.sx_fy()),
        "sml" => Some(result.sml.clone()),
        "bodyPath" => {
            let item = item_at_path(&result.body, path.unwrap_or(""))?;
            first_ack_value(&item)
        }
        _ => first_ack_value(&result.body),
    }
}

/// Decimal or `0x` hex, since dictionaries write binary ACKs both ways.
fn number(s: &str) -> Option<f64> {
    let t = s.trim();
    match t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        Some(hex) => u64::from_str_radix(hex, 16).ok().map(|v| v as f64),
        None => t.parse().ok(),
    }
}

pub fn compare(op: &str, left: &str, right: &str) -> bool {
    let ln = number(left);
    let rn = number(right);
    match op {
        "ne" => {
            if let (Some(a), Some(b)) = (ln, rn) {
                a != b
            } else {
                left != right
            }
        }
        "gt" => match (ln, rn) {
            (Some(a), Some(b)) => a > b,
            _ => left > right,
        },
        "lt" => match (ln, rn) {
            (Some(a), Some(b)) => a < b,
            _ => left < right,
        },
        "contains" => left.contains(right),
        _ => {
            if let (Some(a), Some(b)) = (ln, rn) {
                a == b
            } else {
                left == right
            }
        }
    }
}

/// Turn copied fields into the received values, so sending only deals with fixed text.
pub fn resolve_copies(
    sets: &mut [FieldSet],
    ctx: &std::collections::HashMap<String, NodeResult>,
) -> AppResult<()> {
    for set in sets {
        let Some(id) = set.node_id.take().filter(|s| !s.is_empty()) else {
            continue;
        };
        let from = set.from_path.as_deref().unwrap_or("");
        set.value = ctx
            .get(&id)
            .and_then(|r| item_at_path(&r.body, from))
            .and_then(|item| leaf_text(&item))
            .ok_or_else(|| {
                let name = set.label.as_deref().unwrap_or(&set.path);
                // better to stop than to send a blank the peer would take as real
                AppError::Message(format!("cannot copy into {name}: no received value there"))
            })?;
    }
    Ok(())
}

/// Result of one condition plus a short explanation for the log.
pub fn eval_clause(
    clause: &BranchClause,
    last_id: Option<&str>,
    ctx: &std::collections::HashMap<String, NodeResult>,
) -> (bool, String) {
    let id = clause
        .node_id
        .as_deref()
        .filter(|s| !s.is_empty())
        .or(last_id);
    let Some(result) = id.and_then(|id| ctx.get(id)) else {
        return (false, "no reply to check".into());
    };
    let sx = result.sx_fy();
    let name = clause
        .label
        .as_deref()
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| match (clause.field.as_str(), clause.path.as_deref().unwrap_or("")) {
            ("ack", _) | ("bodyPath", "") => "first value".to_string(),
            ("bodyPath", path) => format!("[{path}]"),
            (other, _) => other.to_string(),
        });
    let Some(left) = field_value(result, &clause.field, clause.path.as_deref()) else {
        return (false, format!("{sx} {name} not found"));
    };
    let ok = compare(&clause.op, &left, &clause.value);
    let op = match clause.op.as_str() {
        "ne" => "!=",
        "gt" => ">",
        "lt" => "<",
        "contains" => "contains",
        _ => "==",
    };
    let shown: String = left.chars().take(40).collect();
    let mark = if ok { "yes" } else { "no" };
    (ok, format!("{sx} {name}={shown} (want {op} {}: {mark})", clause.value))
}

/// All or any of the conditions (`combinator`); no conditions always holds.
fn eval_all(
    combinator: &str,
    clauses: &[BranchClause],
    last_id: Option<&str>,
    ctx: &std::collections::HashMap<String, NodeResult>,
) -> (bool, Vec<String>) {
    let results: Vec<(bool, String)> = clauses
        .iter()
        .map(|c| eval_clause(c, last_id, ctx))
        .collect();
    let hit = if results.is_empty() {
        true
    } else if combinator.eq_ignore_ascii_case("or") {
        results.iter().any(|r| r.0)
    } else {
        results.iter().all(|r| r.0)
    };
    (hit, results.into_iter().map(|r| r.1).collect())
}

/// Whether a received message meets the inbound trigger's conditions, and why.
pub fn eval_trigger(combinator: &str, clauses: &[BranchClause], received: &NodeResult) -> (bool, String) {
    let ctx = std::collections::HashMap::from([("in".to_string(), received.clone())]);
    let (hit, why) = eval_all(combinator, clauses, Some("in"), &ctx);
    (hit, why.join(", "))
}

/// First matching route wins. Returns the outlet handle and why it was taken.
pub fn eval_branch(
    data: &BranchData,
    last_id: Option<&str>,
    ctx: &std::collections::HashMap<String, NodeResult>,
) -> (String, String) {
    let legacy;
    let cases: &[BranchCase] = if data.cases.is_empty() {
        legacy = [BranchCase {
            id: "then".into(),
            combinator: data.combinator.clone(),
            clauses: data.clauses.clone(),
        }];
        &legacy
    } else {
        &data.cases
    };
    let mut tried = Vec::new();
    for (index, case) in cases.iter().enumerate() {
        let (hit, why) = eval_all(&case.combinator, &case.clauses, last_id, ctx);
        if hit {
            return (case.id.clone(), format!("{} -> #{}", why.join(", "), index + 1));
        }
        tried.extend(why);
    }
    ("else".into(), format!("{} -> else", tried.join(", ")))
}

pub fn compact_sml(stream: i32, function: i32, body: &Secs2) -> String {
    format!("S{stream}F{function} {}", compact_item(body))
}

fn compact_item(item: &Secs2) -> String {
    match item {
        Secs2::List(xs) => {
            let inner: Vec<String> = xs.iter().map(compact_item).collect();
            format!("<L {}>", inner.join(" "))
        }
        Secs2::Ascii(s) => format!("<A \"{}\">", s),
        Secs2::Binary(b) if !b.is_empty() => format!("<B 0x{:02X}>", b[0]),
        Secs2::Binary(_) => "<B>".into(),
        Secs2::Uint1(v) if !v.is_empty() => format!("<U1 {}>", v[0]),
        Secs2::Int1(v) if !v.is_empty() => format!("<I1 {}>", v[0]),
        Secs2::Empty => String::new(),
        other => format!("<{other:?}>"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::flow::model::BranchClause;

    fn commack(v: u8) -> NodeResult {
        NodeResult {
            stream: 1,
            function: 14,
            body: Secs2::list([
                Secs2::binary(vec![v]).unwrap(),
                Secs2::list_empty(),
            ])
            .unwrap(),
            sml: format!("S1F14 COMMACK={v}"),
        }
    }

    #[test]
    fn ack_eq_zero() {
        let r = commack(0);
        assert_eq!(first_ack_value(&r.body).as_deref(), Some("0"));
        assert!(compare("eq", "0", "0"));
        assert!(!compare("eq", "1", "0"));
    }

    #[test]
    fn body_path_nested() {
        let body = Secs2::list([
            Secs2::binary(vec![0]).unwrap(),
            Secs2::list([Secs2::ascii("SIM").unwrap()]).unwrap(),
        ])
        .unwrap();
        let item = item_at_path(&body, "1.0").unwrap();
        assert_eq!(first_ack_value(&item).as_deref(), Some("SIM"));
    }

    fn clause(op: &str, value: &str) -> BranchClause {
        BranchClause {
            node_id: Some("s1".into()),
            field: "ack".into(),
            path: None,
            op: op.into(),
            value: value.into(),
            label: Some("COMMACK".into()),
        }
    }

    fn two_way(combinator: &str, clauses: Vec<BranchClause>) -> BranchData {
        BranchData {
            combinator: combinator.into(),
            clauses,
            cases: vec![],
        }
    }

    #[test]
    fn branch_and_or() {
        let mut ctx = std::collections::HashMap::new();
        ctx.insert("s1".into(), commack(0));
        let (ok, bad) = (clause("eq", "0"), clause("eq", "1"));
        assert_eq!(eval_branch(&two_way("and", vec![ok.clone()]), None, &ctx).0, "then");
        assert_eq!(eval_branch(&two_way("and", vec![ok.clone(), bad.clone()]), None, &ctx).0, "else");
        assert_eq!(eval_branch(&two_way("or", vec![ok, bad]), None, &ctx).0, "then");
    }

    #[test]
    fn branch_multiway_takes_first_match_and_explains() {
        let mut ctx = std::collections::HashMap::new();
        ctx.insert("s1".into(), commack(2));
        let case = |id: &str, value: &str| BranchCase {
            id: id.into(),
            combinator: "and".into(),
            clauses: vec![clause("eq", value)],
        };
        let mut data = two_way("and", vec![]);
        data.cases = vec![case("a", "0"), case("b", "0x02"), case("c", "2")];
        let (handle, why) = eval_branch(&data, None, &ctx);
        assert_eq!(handle, "b");
        assert!(why.contains("COMMACK=2") && why.ends_with("-> #2"), "{why}");
        data.cases = vec![case("a", "0")];
        assert_eq!(eval_branch(&data, None, &ctx).0, "else");
        let mut unnamed = clause("eq", "2");
        unnamed.label = None;
        assert!(eval_clause(&unnamed, None, &ctx).1.contains("first value=2"));
        // nothing received yet: say so instead of silently taking else
        let (handle, why) = eval_branch(&data, None, &std::collections::HashMap::new());
        assert_eq!(handle, "else");
        assert!(why.contains("no reply to check"), "{why}");
    }

    #[test]
    fn body_path_root_and_missing() {
        let r = commack(0);
        assert_eq!(field_value(&r, "bodyPath", Some(".")).as_deref(), Some("0"));
        assert_eq!(field_value(&r, "bodyPath", Some("9.9")), None);
    }
}
