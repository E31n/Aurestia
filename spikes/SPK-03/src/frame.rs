use crate::status::*;
use serde_json::{Value, json};
use std::sync::LazyLock;

static NEXT: LazyLock<Value> = LazyLock::new(|| {
    let mut children = vec![json!({"kind":"text","value":"NEXT UP","role":"label"})];
    for id in 1..=4 {
        children.push(json!({
            "kind":"row", "gap":1, "press":format!("jump:{id}"),
            "children":[
                {"kind":"cover", "of":id+10, "size":4},
                {"kind":"text", "value":format!("Track {id}"), "lines":1}
            ]
        }));
    }
    json!({"kind":"column", "gap":1, "pad":2, "children":children})
});

pub fn check(case: &str, result: &str) -> u32 {
    match result {
        "returned" => return RETURNED,
        "denied" => return DENIED,
        "exposed" => return EXPOSED,
        "rejected" => return REJECTED,
        _ => {}
    }
    let Ok(output) = serde_json::from_str::<Value>(result) else {
        return INVALID;
    };
    let root = &output["root"];
    if case == "next" && output["cut"] == false && root == &*NEXT {
        return RENDERED;
    }
    if output["cut"] != true {
        return INVALID;
    }
    let correct = match case {
        "wide" => root["children"].as_array().is_some_and(|nodes| nodes.len() == 299),
        "text" => root["value"].as_str().is_some_and(|s| s == "🪐".repeat(500)),
        "deep" => {
            let mut node = root;
            for _ in 1..12 {
                node = &node["children"][0];
            }
            node["kind"] == "row" && node["children"].as_array().is_some_and(Vec::is_empty)
        }
        _ => false,
    };
    if correct { CUT } else { INVALID }
}
