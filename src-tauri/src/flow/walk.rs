//! Single-token graph walker (no I/O).

use std::collections::HashMap;

use crate::error::{AppError, AppResult};

use super::eval::{eval_branch, resolve_copies, NodeResult};
use super::model::{
    BranchData, DelayData, Flow, SendData, WaitData, MAX_WALK_STEPS,
};

pub fn walk(
    flow: &Flow,
    start: Option<NodeResult>,
    mut send: impl FnMut(&SendData) -> AppResult<Option<NodeResult>>,
    mut wait: impl FnMut(&WaitData) -> AppResult<NodeResult>,
    mut delay: impl FnMut(u64),
    stopped: impl Fn() -> bool,
    mut progress: impl FnMut(&str, &str),
    mut log: impl FnMut(String),
) -> AppResult<()> {
    let trigger = flow
        .trigger_node()
        .ok_or_else(|| AppError::Message("flow has no trigger".into()))?;
    let mut ctx: HashMap<String, NodeResult> = HashMap::new();
    let mut last_id: Option<String> = None;
    if let Some(r) = start {
        last_id = Some(trigger.id.clone());
        ctx.insert(trigger.id.clone(), r);
    }
    progress(&trigger.id, "ok");

    let mut current = flow
        .outgoing(&trigger.id, None)
        .map(|e| e.target.clone());
    let mut steps = 0u32;

    while let Some(id) = current {
        if stopped() {
            return Err(AppError::Message("flow stopped".into()));
        }
        steps += 1;
        if steps > MAX_WALK_STEPS {
            // ponytail: 128-step cap; raise if retry loops need more
            return Err(AppError::Message(format!(
                "flow exceeded {MAX_WALK_STEPS} steps"
            )));
        }
        let node = flow
            .node(&id)
            .ok_or_else(|| AppError::Message(format!("missing node {id}")))?;
        progress(&id, "running");

        match node.node_type.as_str() {
            "trigger" => {
                progress(&id, "ok");
                current = flow.outgoing(&id, None).map(|e| e.target.clone());
            }
            "send" | "wait" => {
                let outcome = if node.node_type == "send" {
                    let mut data = node.parse::<SendData>()?;
                    resolve_copies(&mut data.sets, &ctx)?;
                    send(&data)
                } else {
                    wait(&node.parse::<WaitData>()?).map(Some)
                };
                current = match outcome {
                    Ok(result) => {
                        // None: no reply expected, so the previous result stays current
                        if let Some(r) = result {
                            last_id = Some(id.clone());
                            ctx.insert(id.clone(), r);
                        }
                        progress(&id, "ok");
                        flow.outgoing(&id, None).map(|e| e.target.clone())
                    }
                    Err(AppError::ReplyTimeout(why)) => {
                        let Some(edge) = flow.outgoing(&id, Some("timeout")) else {
                            return Err(AppError::ReplyTimeout(why));
                        };
                        // nothing arrived: later branches must not judge an older reply
                        last_id = None;
                        ctx.remove(&id);
                        log(format!("{why} -> timeout outlet"));
                        progress(&id, "else");
                        Some(edge.target.clone())
                    }
                    Err(e) => return Err(e),
                };
            }
            "delay" => {
                let data: DelayData = node.parse().unwrap_or(DelayData { ms: 0 });
                delay(data.ms);
                progress(&id, "ok");
                current = flow.outgoing(&id, None).map(|e| e.target.clone());
            }
            "branch" => {
                let data: BranchData = node.parse()?;
                let (handle, why) = eval_branch(&data, last_id.as_deref(), &ctx);
                log(format!("branch: {why}"));
                progress(&id, if handle == "else" { "else" } else { "then" });
                current = flow.outgoing(&id, Some(&handle)).map(|e| e.target.clone());
            }
            other => {
                return Err(AppError::Message(format!("unknown node type {other}")));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::flow::eval::first_ack_value;
    use crate::flow::model::{Flow, FlowEdge, FlowNode, FlowPos};
    use secs4rs::secs2::Secs2;

    fn node(id: &str, ty: &str, data: serde_json::Value) -> FlowNode {
        FlowNode {
            id: id.into(),
            node_type: ty.into(),
            position: FlowPos::default(),
            data,
        }
    }

    fn edge(id: &str, source: &str, target: &str, handle: Option<&str>) -> FlowEdge {
        FlowEdge {
            id: id.into(),
            source: source.into(),
            target: target.into(),
            source_handle: handle.map(|s| s.into()),
            target_handle: None,
        }
    }

    fn commack(v: u8) -> NodeResult {
        NodeResult {
            stream: 1,
            function: 14,
            body: Secs2::binary(vec![v]).unwrap(),
            sml: String::new(),
        }
    }

    fn online_flow() -> Flow {
        Flow {
            id: "f".into(),
            name: "online".into(),
            enabled: true,
            nodes: vec![
                node("t1", "trigger", serde_json::json!({"kind":"manual"})),
                node(
                    "s13",
                    "send",
                    serde_json::json!({"stream":1,"function":13}),
                ),
                node(
                    "br",
                    "branch",
                    serde_json::json!({
                        "combinator":"and",
                        "clauses":[{"field":"ack","op":"eq","value":"0"}]
                    }),
                ),
                node(
                    "s17",
                    "send",
                    serde_json::json!({"stream":1,"function":17}),
                ),
            ],
            edges: vec![
                edge("e1", "t1", "s13", None),
                edge("e2", "s13", "br", None),
                edge("e3", "br", "s17", Some("then")),
            ],
        }
    }

    #[test]
    fn send_copies_a_received_field_or_stops() {
        let flow = |source: &str| Flow {
            id: "f".into(),
            name: "copy".into(),
            enabled: true,
            nodes: vec![
                node("t1", "trigger", serde_json::json!({"kind":"onInbound"})),
                node("s", "send", serde_json::json!({"stream":2,"function":42,"sets":[
                    {"path":"0","nodeId":source,"fromPath":"."},
                    {"path":"1","value":"fixed"}
                ]})),
            ],
            edges: vec![edge("e1", "t1", "s", None)],
        };
        let mut sent = Vec::new();
        let mut run = |flow: &Flow| {
            walk(
                flow,
                Some(commack(7)),
                |data| {
                    sent.push(data.sets.iter().map(|s| s.value.clone()).collect::<Vec<_>>());
                    Ok(None)
                },
                |_| unreachable!(),
                |_| {},
                || false,
                |_, _| {},
                |_| {},
            )
        };
        run(&flow("t1")).unwrap();
        assert!(run(&flow("gone")).is_err());
        assert_eq!(sent, vec![vec!["0x07".to_string(), "fixed".to_string()]]);
    }

    #[test]
    fn walk_branch_then_sends_s1f17() {
        let flow = online_flow();
        let mut sent = Vec::new();
        walk(
            &flow,
            None,
            |s| {
                sent.push(s.function.unwrap());
                Ok(Some(commack(0)))
            },
            |_| unreachable!(),
            |_| {},
            || false,
            |_, _| {},
            |_| {},
        )
        .unwrap();
        assert_eq!(sent, vec![13, 17]);
    }

    #[test]
    fn walk_branch_else_skips_s1f17() {
        let flow = online_flow();
        let mut sent = Vec::new();
        walk(
            &flow,
            None,
            |s| {
                sent.push(s.function.unwrap());
                Ok(Some(commack(1)))
            },
            |_| unreachable!(),
            |_| {},
            || false,
            |_, _| {},
            |_| {},
        )
        .unwrap();
        assert_eq!(sent, vec![13]);
    }

    #[test]
    fn walk_step_cap() {
        let flow = Flow {
            id: "loop".into(),
            name: "loop".into(),
            enabled: true,
            nodes: vec![
                node("t1", "trigger", serde_json::json!({"kind":"manual"})),
                node("d1", "delay", serde_json::json!({"ms":0})),
            ],
            edges: vec![
                edge("e1", "t1", "d1", None),
                edge("e2", "d1", "d1", None),
            ],
        };
        let err = walk(
            &flow,
            None,
            |_| Ok(None),
            |_| unreachable!(),
            |_| {},
            || false,
            |_, _| {},
            |_| {},
        )
        .unwrap_err();
        assert!(err.to_string().contains("128"), "{err}");
    }

    fn run(flow: &Flow, reply: impl Fn(i32) -> AppResult<Option<NodeResult>>) -> (AppResult<()>, Vec<i32>, Vec<String>) {
        let (mut sent, mut logs) = (Vec::new(), Vec::new());
        let result = walk(
            flow,
            None,
            |s| {
                sent.push(s.function.unwrap());
                reply(s.function.unwrap())
            },
            |_| Err(AppError::ReplyTimeout("wait S6F11 timeout".into())),
            |_| {},
            || false,
            |_, _| {},
            |line| logs.push(line),
        );
        (result, sent, logs)
    }

    #[test]
    fn timeout_takes_its_outlet_or_fails() {
        let timed_out = |f: i32| match f {
            13 => Err(AppError::ReplyTimeout("T3".into())),
            _ => Ok(None),
        };
        let mut flow = online_flow();
        let (result, sent, _) = run(&flow, timed_out);
        assert!(matches!(result, Err(AppError::ReplyTimeout(_))));
        assert_eq!(sent, vec![13]);

        flow.nodes.push(node("s1", "send", serde_json::json!({"stream":1,"function":1})));
        flow.edges.push(edge("e4", "s13", "s1", Some("timeout")));
        let (result, sent, logs) = run(&flow, timed_out);
        result.unwrap();
        assert_eq!(sent, vec![13, 1]);
        assert!(logs[0].contains("timeout outlet"), "{logs:?}");
    }

    #[test]
    fn wait_timeout_takes_its_outlet() {
        let mut flow = online_flow();
        flow.nodes = vec![
            node("t1", "trigger", serde_json::json!({"kind":"manual"})),
            node("w", "wait", serde_json::json!({"stream":6,"function":11})),
            node("s", "send", serde_json::json!({"stream":1,"function":1})),
        ];
        flow.edges = vec![edge("e1", "t1", "w", None), edge("e2", "w", "s", Some("timeout"))];
        let (result, sent, _) = run(&flow, |_| Ok(None));
        result.unwrap();
        assert_eq!(sent, vec![1]);
    }

    #[test]
    fn multiway_branch_routes_by_case() {
        let mut flow = online_flow();
        let case = |id: &str, v: &str| serde_json::json!({"id":id,"clauses":[{"field":"bodyPath","path":".","op":"eq","value":v}]});
        flow.nodes[2] = node("br", "branch", serde_json::json!({"cases":[case("then","0"), case("c2","1")]}));
        flow.nodes.push(node("s1", "send", serde_json::json!({"stream":1,"function":1})));
        flow.edges.push(edge("e4", "br", "s1", Some("c2")));
        let (result, sent, logs) = run(&flow, |_| Ok(Some(commack(1))));
        result.unwrap();
        assert_eq!(sent, vec![13, 1]);
        assert!(logs.iter().any(|l| l.ends_with("-> #2")), "{logs:?}");
    }

    #[test]
    fn ack_helper() {
        assert_eq!(first_ack_value(&Secs2::binary(vec![0]).unwrap()).as_deref(), Some("0"));
    }
}
