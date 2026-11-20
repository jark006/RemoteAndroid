#!/usr/bin/env python3
"""Minimal MCP stdio smoke test for remote-android-proxy."""
import base64
import json
import os
import subprocess
import sys
import tempfile
from pathlib import Path

from ra_common import proxy_path

PROXY = proxy_path()
REMOTE = os.environ.get("REMOTE", "127.0.0.1:18022")

proc = subprocess.Popen(
    [PROXY, "--remote", REMOTE],
    stdin=subprocess.PIPE,
    stdout=subprocess.PIPE,
    stderr=subprocess.PIPE,
    text=True,
    encoding="utf-8",
    bufsize=1,
)


def send(message):
    proc.stdin.write(json.dumps(message) + "\n")
    proc.stdin.flush()


def recv():
    line = proc.stdout.readline()
    if not line:
        err = proc.stderr.read()
        raise SystemExit(f"proxy exited: {err}")
    return json.loads(line)


next_id = 0


def request(method, params=None):
    global next_id
    next_id += 1
    message = {"jsonrpc": "2.0", "id": next_id, "method": method}
    if params is not None:
        message["params"] = params
    send(message)
    while True:
        response = recv()
        if response.get("id") == next_id:
            return response


def call(name, arguments=None):
    response = request("tools/call", {"name": name, "arguments": arguments or {}})
    if "error" in response:
        return {"mcp_error": response["error"]}
    result = response["result"]
    if result.get("isError"):
        text = " ".join(
            item.get("text", "") for item in result.get("content", []) if item.get("type") == "text"
        )
        return {"tool_error": text}
    return result


def text_result(result):
    if "tool_error" in result or "mcp_error" in result:
        return result
    content = result.get("content", [])
    text = "\n".join(item.get("text", "") for item in content if item.get("type") == "text")
    return json.loads(text) if text else result


init = request(
    "initialize",
    {
        "protocolVersion": "2025-06-18",
        "capabilities": {},
        "clientInfo": {"name": "smoke", "version": "0.1"},
    },
)
print("initialize:", init.get("result", {}).get("serverInfo"))
send({"jsonrpc": "2.0", "method": "notifications/initialized"})

listing = request("tools/list", {})
tools = listing["result"]["tools"]
print("tools:", len(tools), [tool["name"] for tool in tools[:8]], "...")

if "--local-only" in sys.argv:
    status = text_result(call("remote_status"))
    assert tools and "tool_error" not in status and "mcp_error" not in status, status
    print("remote_status:", json.dumps(status, ensure_ascii=True))

    # Tool schemas advertise the proxy-only response_mode option.
    schema = next(tool for tool in tools if tool["name"] == "agent_info")
    assert "response_mode" in schema["inputSchema"]["properties"], schema
    assert schema["inputSchema"]["properties"]["response_mode"]["default"] == "compact"
    print("response_mode schema: ok")

    # Unknown tool and invalid arguments are preflight JSON-RPC rejections
    # with structured error details; no device round trip happens.
    preflight = request(
        "tools/call", {"name": "stat", "arguments": {"path": "/a", "extra": 1}}
    )
    assert preflight["error"]["code"] == -32602, preflight
    assert preflight["error"]["data"]["outcome"] == "not_sent", preflight
    unknown = request("tools/call", {"name": "not_a_tool", "arguments": {}})
    assert unknown["error"]["code"] == -32602, unknown
    print("preflight rejections: ok")

    # A batch whose second call is invalid is rejected as a whole; the first
    # call must not have executed.
    batch = call(
        "batch",
        {"calls": [
            {"tool": "remote_status"},
            {"tool": "stat", "arguments": {"path": "/a", "invalid_field": 1}},
        ]},
    )
    assert batch.get("mcp_error", {}).get("code") == -32602, batch
    assert batch["mcp_error"]["data"]["request_started"] is False, batch
    print("batch preflight: ok")

    # Offline, the second batch item fails with a transport error and the
    # remaining items are reported as not_executed instead of being sent.
    ordered = text_result(
        call(
            "batch",
            {"calls": [
                {"tool": "remote_status"},
                {"tool": "stat", "arguments": {"path": "/data/local/tmp"}},
                {"tool": "agent_info"},
            ]},
        )
    )
    results = ordered["results"]
    assert results[0]["ok"] is True, results
    assert results[1]["ok"] is False and results[1]["error"]["source"] == "transport", results
    assert results[2]["error"]["kind"] == "not_executed", results
    print("batch not_executed: ok")

    # An oversized stdio message is drained; the following message still works.
    huge = {"jsonrpc": "2.0", "id": "big", "method": "tools/call",
            "params": {"name": "remote_status", "arguments": {"pad": "x" * (41 * 1024 * 1024)}}}
    send(json.dumps(huge))
    drained = json.loads(proc.stdout.readline())
    assert drained["id"] is None and drained["error"]["code"] == -32600, drained
    ping = request("ping", None)
    assert ping["id"] == next_id and "result" in ping, ping
    print("oversized input drained: ok")

    proc.terminate()
    proc.wait(timeout=5)
    raise SystemExit(0)

for name, arguments in [
    ("agent_info", {}),
    ("device_info", {}),
    ("screen_info", {}),
    ("current_app", {}),
    ("app_list", {"limit": 5}),
    ("settings_get", {"namespace": "system", "key": "screen_brightness"}),
    ("ui_dump", {"max_nodes": 15}),
    ("ui_find", {"selector": {"clickable": True}, "limit": 5}),
    ("logcat", {"lines": 3}),
]:
    result = call(name, arguments)
    value = text_result(result)
    if isinstance(value, dict):
        keys = list(value.keys())[:8]
        print(f"{name}: ok keys={keys}")
    else:
        print(f"{name}: {value}")

shot = call("screen_capture", {"max_width": 540, "quality": 75})
content = shot.get("content", [])
image = next((item for item in content if item.get("type") == "image"), None)
if image:
    raw = base64.b64decode(image["data"])
    path = str(Path(tempfile.gettempdir()) / "remote-android-shot.jpg")
    with open(path, "wb") as handle:
        handle.write(raw)
    meta = json.loads(
        "\n".join(item.get("text", "") for item in content if item.get("type") == "text")
    )
    print("screen_capture:", meta.get("width"), "x", meta.get("height"), len(raw), "bytes ->", path)
else:
    print("screen_capture failed:", shot)

proc.terminate()
try:
    proc.wait(timeout=5)
except subprocess.TimeoutExpired:
    proc.kill()
print("stderr:", proc.stderr.read()[-2000:])
