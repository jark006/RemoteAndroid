#!/usr/bin/env python3
import base64, json, os, subprocess, sys
import tempfile
from pathlib import Path
from ra_common import proxy_path

proxy = proxy_path()
remote = os.environ.get("REMOTE", "127.0.0.1:18022")
max_width = int(sys.argv[1]) if len(sys.argv) > 1 else 540
out = sys.argv[2] if len(sys.argv) > 2 else str(Path(tempfile.gettempdir()) / "ra-shot.png")
fmt = "png" if out.endswith(".png") else "jpeg"
p = subprocess.Popen([proxy,"--remote",remote],stdin=subprocess.PIPE,stdout=subprocess.PIPE,stderr=subprocess.DEVNULL,text=True,encoding="utf-8",bufsize=1)
def send(m): p.stdin.write(json.dumps(m)+"\n"); p.stdin.flush()
def recv(): return json.loads(p.stdout.readline())
send({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"shot","version":"0"}}}); recv()
send({"jsonrpc":"2.0","method":"notifications/initialized"})
send({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"screen_capture","arguments":{"max_width":max_width,"quality":80,"format":fmt}}})
r=recv()["result"]
for item in r["content"]:
    if item.get("type")=="image":
        raw=base64.b64decode(item["data"]); open(out,"wb").write(raw); print(out, len(raw), "bytes")
    else:
        meta=json.loads(item["text"]); print(meta["width"], "x", meta["height"], meta["mime_type"])
p.terminate()
