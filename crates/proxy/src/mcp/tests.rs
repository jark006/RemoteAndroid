//! MCP entry regression tests. Offline: remote calls fail fast against an
//! unreachable address, which is enough to prove preflight and batch policy.
use serde_json::{Value, json};

use super::*;
use crate::client::RemoteClient;
use crate::response::ResponseMode;

fn client() -> RemoteClient {
    RemoteClient::new(
        "127.0.0.1:1".parse().unwrap(),
        std::time::Duration::from_millis(200),
        1024 * 1024,
        b"psk".to_vec(),
    )
}

fn call(name: &str, arguments: Value, client: &mut RemoteClient) -> Value {
    let params = json!({"name": name, "arguments": arguments});
    call_tool_with_response_mode(json!(1), Some(&params), client, ResponseMode::default())
}

fn call_full(name: &str, arguments: Value, client: &mut RemoteClient) -> Value {
    let params = json!({"name": name, "arguments": arguments});
    call_tool_with_response_mode(json!(1), Some(&params), client, ResponseMode::Full)
}

#[test]
fn unknown_tool_and_invalid_arguments_are_preflight_rejections() {
    let mut client = client();
    let params = json!({"name": "not_a_tool"});
    let response = call_tool(json!(1), Some(&params), &mut client);
    assert_eq!(response["error"]["code"], -32602);

    let params = json!({"name": "stat", "arguments": {"path": "/a", "extra": true}});
    let response = call_tool(json!(2), Some(&params), &mut client);
    assert_eq!(response["error"]["code"], -32602);
    assert_eq!(response["error"]["data"]["outcome"], "not_sent");
    assert_eq!(response["error"]["data"]["source"], "proxy");

    // Range errors are also preflight rejections, without any device I/O.
    let params = json!({"name": "ui_dump", "arguments": {"max_nodes": 0}});
    let response = call_tool(json!(3), Some(&params), &mut client);
    assert_eq!(response["error"]["code"], -32602);
    let message = response["error"]["message"].as_str().unwrap_or_default();
    assert!(message.contains("max_nodes"), "{message}");
}

#[test]
fn batch_preflight_rejects_the_whole_batch_before_any_execution() {
    let mut client = client();
    let response = call(
        "batch",
        json!({"calls": [
            {"tool": "remote_status"},
            {"tool": "stat", "arguments": {"path": "/a", "invalid_field": 1}}
        ]}),
        &mut client,
    );
    // The invalid second call must fail the batch before the first executes;
    // preflight rejections come back as JSON-RPC errors with error details.
    assert_eq!(response["error"]["code"], -32602);
    assert_eq!(response["error"]["data"]["outcome"], "not_sent");
    assert_eq!(response["error"]["data"]["request_started"], false);
}

#[test]
fn batch_results_keep_input_order_and_error_details() {
    let mut client = client();
    let response = call(
        "batch",
        json!({"calls": [
            {"tool": "remote_status"},
            {"tool": "stat", "arguments": {"path": "/data/local/tmp"}},
            {"tool": "agent_info"}
        ]}),
        &mut client,
    );
    let results = &response["result"]["structuredContent"]["results"];
    assert_eq!(results[0]["ok"], true, "remote_status is local");
    // stat needs the device; against an unreachable agent it fails with a
    // transport error, which halts the workflow.
    assert_eq!(results[1]["ok"], false);
    assert_eq!(results[1]["error"]["source"], "transport");
    assert_eq!(results[2]["ok"], false);
    assert_eq!(results[2]["error"]["kind"], "not_executed");
    assert_eq!(results[2]["error"]["recovery"]["stopped_after"], 2);
}

#[test]
fn compact_and_full_agree_when_nothing_is_omitted() {
    let mut client = client();
    let compact = call("remote_status", json!({}), &mut client);
    let value = &compact["result"]["structuredContent"];
    // Without a probe there is nothing to omit: agent_info stays null and no
    // _response marker is added.
    assert!(value.get("agent_info").is_some());
    assert!(value.get("_response").is_none());

    let full = call_full("remote_status", json!({}), &mut client);
    assert_eq!(full["result"]["structuredContent"], *value);
}

#[test]
fn every_catalog_tool_has_a_definition_with_response_mode() {
    let definitions = tool_definitions();
    assert_eq!(definitions.len(), tool_names().len());
    for definition in &definitions {
        let schema = &definition["inputSchema"];
        assert_eq!(schema["additionalProperties"], false);
        assert!(schema["properties"]["response_mode"].is_object());
        assert!(definition["annotations"]["readOnlyHint"].is_boolean());
    }
    let names: Vec<&str> = definitions
        .iter()
        .map(|definition| definition["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, tool_names());
}

#[test]
fn batch_children_inherit_response_mode_but_can_override() {
    let mut client = client();
    let result = call(
        "batch",
        json!({"calls": [
            {"tool": "remote_status", "arguments": {"response_mode": "full"}}
        ]}),
        &mut client,
    );
    let results = &result["result"]["structuredContent"]["results"];
    assert_eq!(results[0]["ok"], true);
    assert!(results[0]["result"].get("agent_info").is_some());
}

#[test]
fn initialize_explains_response_modes() {
    let mut client = client();
    let response = super::handle_message_with_response_mode(
        json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"test","version":"0"}}}),
        &mut client,
        ResponseMode::Compact,
    )
    .unwrap();
    let instructions = response["result"]["instructions"].as_str().unwrap();
    assert!(instructions.contains("response_mode=full"));
    assert!(instructions.contains("protocol v1"));
}
