#!/usr/bin/env python3
"""Call one RemoteAndroid MCP tool, print its JSON result (images summarized)."""
import json
import os
import subprocess
import sys

from ra_common import proxy_path

proxy = proxy_path()
remote = os.environ.get("REMOTE", "127.0.0.1:18022")
if len(sys.argv) < 2:
    raise SystemExit("usage: ra.py TOOL [JSON_ARGS]")
tool = sys.argv[1]
args = json.loads(sys.argv[2]) if len(sys.argv) > 2 else {}
proc = subprocess.Popen([proxy, "--remote", remote], stdin=subprocess.PIPE,
                        stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True, encoding="utf-8", bufsize=1)
def send(msg):
    proc.stdin.write(json.dumps(msg) + "\n"); proc.stdin.flush()
def recv():
    line = proc.stdout.readline()
    if not line: raise SystemExit("proxy closed")
    return json.loads(line)
send({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"ra","version":"0"}}})
recv()
send({"jsonrpc":"2.0","method":"notifications/initialized"})
send({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":tool,"arguments":args}})
response = recv()
result = response.get("result", response)
for item in result.get("content", []):
    if item.get("type") == "image":
        print(f"[image {item.get('mimeType')} {len(item.get('data',''))} base64 chars]")
    else:
        print(item.get("text", ""))
if response.get("error"):
    print(json.dumps(response["error"], indent=2))
proc.terminate()
