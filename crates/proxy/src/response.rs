//! MCP presentation policy. Remote requests and lifecycle decisions always use
//! the complete wire result; projection only happens at the MCP boundary.

use serde_json::{Value, json};

use crate::client::ClientError;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ResponseMode {
    #[default]
    Compact,
    Full,
}

impl ResponseMode {
    pub fn parse(value: &str) -> Result<Self, String> {
        match value {
            "compact" => Ok(Self::Compact),
            "full" => Ok(Self::Full),
            _ => Err("response_mode must be compact or full".to_string()),
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Compact => "compact",
            Self::Full => "full",
        }
    }

    /// Consume the proxy-only option before decoding or forwarding arguments.
    pub(crate) fn take(arguments: &mut Value) -> Result<Option<Self>, ClientError> {
        let Some(value) = arguments
            .as_object_mut()
            .and_then(|args| args.remove("response_mode"))
        else {
            return Ok(None);
        };
        value
            .as_str()
            .ok_or_else(|| "response_mode must be compact or full".to_string())
            .and_then(Self::parse)
            .map(Some)
            .map_err(|message| ClientError::local("invalid_params", message))
    }
}

pub(crate) fn mode_schema(default: ResponseMode) -> Value {
    json!({
        "type":"string", "enum":["compact","full"], "default":default.name(),
        "description":"Proxy detail: compact reports omitted diagnostic fields in _response; full keeps all fields. Batch children inherit."
    })
}

pub(crate) fn failed_result(error: &ClientError) -> Value {
    let details = error.details();
    json!({"content":[{"type":"text","text":serde_json::to_string(&json!({"error":details})).expect("serializable error")}],"isError":true})
}

// A deliberately small allowlist: never generically remove null/false/empty
// values, since those can carry essential outcome and continuation information.
fn omitted_paths(name: &str) -> &'static [&'static str] {
    match name {
        "agent_info" => &["/supported_operations", "/limits"],
        "remote_probe" => &["/agent_info/supported_operations", "/agent_info/limits"],
        "remote_status" | "set_remote" => &[
            "/agent_info/supported_operations",
            "/agent_info/limits",
            "/last_probe/agent_info/supported_operations",
            "/last_probe/agent_info/limits",
        ],
        "wait_remote" => &[
            "/agent_info/supported_operations",
            "/agent_info/limits",
            "/last_probe/agent_info/supported_operations",
            "/last_probe/agent_info/limits",
        ],
        "reboot" => &[
            "/wait/agent_info/supported_operations",
            "/wait/agent_info/limits",
            "/wait/last_probe/agent_info/supported_operations",
            "/wait/last_probe/agent_info/limits",
        ],
        _ => &[],
    }
}

pub(crate) fn project(name: &str, mut value: Value, mode: ResponseMode) -> Value {
    if mode == ResponseMode::Full {
        return value;
    }
    let mut omitted = Vec::new();
    for path in omitted_paths(name) {
        let (parent, key) = path.rsplit_once('/').expect("static JSON pointer");
        if value
            .pointer_mut(parent)
            .and_then(Value::as_object_mut)
            .and_then(|object| object.remove(key))
            .is_some()
        {
            omitted.push(*path);
        }
    }
    if !omitted.is_empty() {
        value["_response"] = json!({"mode":"compact", "omitted_fields":omitted});
    }
    value
}

pub(crate) fn render_result(
    name: &str,
    value: Value,
    mode: ResponseMode,
) -> Result<Value, ClientError> {
    if matches!(name, "read_text" | "read_file_lines" | "tail_text") {
        let text = value
            .get("text")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let metadata = value.get("metadata").cloned().unwrap_or_else(|| json!({}));
        return Ok(
            json!({"content":[{"type":"text","text":text}], "structuredContent":metadata, "isError":false}),
        );
    }
    if name == "screen_capture" {
        let mut metadata = value.clone();
        if let Some(object) = metadata.as_object_mut() {
            object.remove("image_base64");
        }
        let mut content = Vec::new();
        if let Some(data) = value.get("image_base64").and_then(Value::as_str)
            && !data.is_empty()
        {
            content.push(json!({
                "type": "image",
                "data": data,
                "mimeType": value.get("mime_type").and_then(Value::as_str).unwrap_or("image/jpeg")
            }));
        }
        let text = to_result_text(&metadata, mode)?;
        content.push(json!({"type": "text", "text": text}));
        return Ok(json!({"content": content, "isError": false}));
    }
    let value = project(name, value, mode);
    let text = to_result_text(&value, mode)?;
    Ok(json!({"content":[{"type":"text","text":text}], "structuredContent":value, "isError":false}))
}

fn to_result_text(value: &Value, mode: ResponseMode) -> Result<String, ClientError> {
    let limit = crate::stdio::MAX_MCP_RESPONSE_BYTES / 2;
    let encoded = match mode {
        ResponseMode::Compact => remote_android_protocol::encoding::to_vec_bounded(value, limit),
        ResponseMode::Full => {
            remote_android_protocol::encoding::to_vec_pretty_bounded(value, limit)
        }
    }
    .map_err(|error| {
        ClientError::response_limited(format!(
            "tool finished but its formatted result is unavailable: {error}; reduce the requested output; do not replay a command based on this error"
        ))
    })?;
    Ok(String::from_utf8(encoded).expect("JSON is UTF-8"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compact_diagnostics_are_explicit_and_full_is_lossless() {
        let original = json!({
            "name":"remote-android-agent",
            "runtime":{"instance_id":"x"},
            "supported_operations":vec!["a"; 200],
            "limits":{"max_control_bytes":1}
        });
        let compact = project("agent_info", original.clone(), ResponseMode::Compact);
        assert_eq!(compact["runtime"]["instance_id"], "x");
        assert_eq!(
            compact["_response"]["omitted_fields"],
            json!(["/supported_operations", "/limits"])
        );
        assert!(compact.get("supported_operations").is_none());
        let full = project("agent_info", original.clone(), ResponseMode::Full);
        assert_eq!(full, original);
        assert!(compact.to_string().len() * 4 < full.to_string().len());
    }

    #[test]
    fn nested_lifecycle_results_keep_outcomes_and_strip_diagnostics() {
        let info =
            json!({"runtime":{"instance_id":"unique"},"supported_operations":[],"limits":{}});
        let original = json!({
            "wait_for":"online",
            "reached":true,
            "last_probe":{"reachable":true,"error":null,"agent_info":info},
            "agent_info":info
        });
        let compact = project("wait_remote", original.clone(), ResponseMode::Compact);
        assert_eq!(compact["reached"], true);
        assert_eq!(compact["last_probe"]["error"], json!(null));
        assert_eq!(compact["agent_info"]["runtime"]["instance_id"], "unique");
        assert_eq!(
            compact["_response"]["omitted_fields"]
                .as_array()
                .unwrap()
                .len(),
            4
        );
        assert_eq!(
            project(
                "wait_remote",
                json!({"agent_info":null,"last_probe":null}),
                ResponseMode::Compact
            ),
            json!({"agent_info":null,"last_probe":null})
        );

        let reboot = json!({"accepted":true,"wait":{"reached":true,"agent_info":info}});
        let compact_reboot = project("reboot", reboot.clone(), ResponseMode::Compact);
        assert_eq!(compact_reboot["accepted"], true);
        assert_eq!(compact_reboot["wait"]["reached"], true);
        assert!(
            compact_reboot["wait"]["agent_info"]
                .get("supported_operations")
                .is_none()
        );
    }

    #[test]
    fn screen_capture_keeps_image_content_and_reports_metadata() {
        let value = json!({
            "image_base64":"QUJD",
            "mime_type":"image/jpeg",
            "width":720
        });
        let result = render_result("screen_capture", value, ResponseMode::Compact).unwrap();
        assert_eq!(result["content"][0]["type"], "image");
        assert_eq!(result["content"][0]["data"], "QUJD");
        let metadata: Value =
            serde_json::from_str(result["content"][1]["text"].as_str().unwrap()).unwrap();
        assert_eq!(metadata["width"], 720);
        assert!(metadata.get("image_base64").is_none());
        assert_eq!(result["isError"], false);
    }

    #[test]
    fn text_tools_pass_content_through_in_both_modes() {
        for mode in [ResponseMode::Compact, ResponseMode::Full] {
            let text = "line\r\n中文";
            let metadata = json!({"truncated":true,"next_offset":42});
            let result =
                render_result("read_text", json!({"text":text,"metadata":metadata}), mode).unwrap();
            assert_eq!(result["content"][0]["text"], text);
            assert_eq!(result["structuredContent"], metadata);
        }
    }
}
