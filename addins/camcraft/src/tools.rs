//! The CamCraft tools this add-in uses, with every argument it sends. The start check compares this
//! list with what the installed CamCraft offers, and the client refuses to send anything outside it.

use craft_addin::Value;

pub struct Need {
    pub tool: &'static str,
    pub args: &'static [&'static str],
}

const fn need(tool: &'static str, args: &'static [&'static str]) -> Need {
    Need { tool, args }
}

pub const NEEDED: &[Need] = &[
    need("new_document", &[]),
    need("open_project", &["path"]),
    need("save_project", &["path"]),
    need("get_job", &[]),
    need("import_model", &["path", "name"]),
    need("load_machine", &["builtin"]),
    need("fit_stock", &["sides"]),
    need("set_wcs", &["stock_point"]),
    need("set_work_offset", &["index"]),
    need("list_tool_catalog", &["kind", "min_diameter", "max_diameter", "compact"]),
    need("add_tool", &["catalog"]),
    need("list_features", &["model", "kinds", "limit"]),
    need("add_operation", &["kind", "tool", "name", "source", "params"]),
    need("set_operation_geometry", &["operation", "picks"]),
    need("edit_operation", &["name", "params"]),
    need("generate", &["name"]),
    need("verify", &[]),
    need("export_sim_job", &["directory"]),
    need("list_posts", &[]),
    need("post", &["output", "post"]),
];

/// Tools that stand for a person's own judgment, or that change what a post writes. Never called.
pub const NEVER: &[&str] =
    &["vouch_model_fidelity", "mark_operation_reviewed", "confirm_fixture_gap", "set_fixture_clearance_threshold", "save_post_script"];

/// What a `tools/list` answer lacks, in plain words; empty when everything is there.
pub fn missing(list: &Value) -> Vec<String> {
    let offered = list.get("tools").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
    let mut out = Vec::new();
    for n in NEEDED {
        let Some(tool) = offered.iter().find(|t| t.get("name").and_then(Value::as_str) == Some(n.tool)) else {
            out.push(format!("the tool {}", n.tool));
            continue;
        };
        let properties = tool.get("inputSchema").and_then(|s| s.get("properties"));
        for a in n.args {
            if properties.and_then(|p| p.get(a)).is_none() {
                out.push(format!("the argument {a} of {}", n.tool));
            }
        }
    }
    out
}

/// Whether a call stays inside [`NEEDED`]. An error here is a bug of ours.
pub fn allowed(tool: &str, args: &Value) -> Result<(), String> {
    let Some(n) = NEEDED.iter().find(|n| n.tool == tool) else {
        return Err(format!("The add-in may not call the CamCraft tool {tool}."));
    };
    match args.as_object().and_then(|o| o.keys().find(|k| !n.args.contains(&k.as_str()))) {
        Some(k) => Err(format!("The add-in may not send the argument {k} to the CamCraft tool {tool}.")),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use craft_addin::json;

    #[test]
    fn the_tools_that_stand_for_a_persons_judgment_are_not_in_our_list() {
        for never in ["vouch_model_fidelity", "mark_operation_reviewed", "confirm_fixture_gap", "set_fixture_clearance_threshold", "save_post_script"]
        {
            assert!(NEVER.contains(&never));
            assert!(!NEEDED.iter().any(|n| n.tool == never), "{never} must not be used");
            assert!(allowed(never, &json!({})).is_err(), "{never} must not be sent");
        }
    }

    #[test]
    fn an_argument_outside_the_list_is_not_sent() {
        assert!(allowed("post", &json!({"output": "a.nc"})).is_ok());
        assert!(allowed("post", &json!({"output": "a.nc", "between_setups": "stop"})).is_err());
    }

    #[test]
    fn a_missing_tool_and_a_missing_argument_are_named() {
        let mut tools: Vec<Value> = NEEDED
            .iter()
            .filter(|n| n.tool != "verify")
            .map(|n| {
                let props: serde_json::Map<String, Value> = n.args.iter().map(|a| ((*a).to_owned(), json!({}))).collect();
                json!({"name": n.tool, "inputSchema": {"properties": props}})
            })
            .collect();
        for t in &mut tools {
            if t["name"] == "fit_stock" {
                t["inputSchema"] = json!({"properties": {}});
            }
        }
        assert_eq!(missing(&json!({ "tools": tools })), ["the argument sides of fit_stock", "the tool verify"]);
        assert_eq!(missing(&json!({})).len(), NEEDED.len());
    }
}
