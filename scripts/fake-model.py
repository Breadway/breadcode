#!/usr/bin/env python3
"""A model for the window test. It does what a word in the prompt says."""

import http.server
import json
import os
import sys
import time

REPLY = "## Done\n\nThis is **bold** and `code`.\n\n- one\n- two\n\n```sh\necho hi\n```\n\n| a | b |\n|---|---|\n| 1 | 2 |\n"
QUESTION = {
    "questions": [
        {
            "header": "Where",
            "question": "Where should it go?",
            "options": [
                {"label": "Left", "description": "Beside it"},
                {"label": "Right", "description": "Over there"},
            ],
        }
    ]
}
CALLS = {
    "run": ("shell", {"command": "echo hello from the tool"}),
    "question": ("question", QUESTION),
    "picture": ("read", {"path": "picture.png"}),
    "background": ("shell", {"command": "sleep 6; echo finished in the background"}),
    "child approval": ("subagent", {"agent": "general", "description": "Child permission", "prompt": "please run it"}),
    "start a child": ("subagent", {"agent": "general", "description": "Active child", "prompt": "slow 180"}),
    "write a file": ("write", {"path": os.path.join(os.environ.get("RUN", "/tmp"), "work", "created.txt"), "content": "one\ntwo\n"}),
}


class Handler(http.server.BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers["content-length"])))
        messages = body.get("messages", [])
        last = messages[-1] if messages else {}
        said = next((m for m in reversed(messages) if m["role"] == "user"), {}).get(
            "content"
        )
        said = said if isinstance(said, str) else json.dumps(said)
        offered = [t["function"]["name"] for t in body.get("tools", [])]
        self.send_response(200)
        self.send_header("content-type", "text/event-stream")
        self.end_headers()

        def send(delta, finish=None):
            chunk = {
                "id": "x",
                "object": "chat.completion.chunk",
                "created": 1,
                "model": "fake-1",
                "choices": [{"index": 0, "delta": delta, "finish_reason": finish}],
            }
            self.wfile.write(f"data: {json.dumps(chunk)}\n\n".encode())
            self.wfile.flush()

        # What a finished background command says is not a new request.
        called = any(
            m["role"] == "tool"
            for m in messages[
                max(
                    (i for i, m in enumerate(messages) if m["role"] == "user"),
                    default=0,
                ) :
            ]
        )
        word = None if "side question" in said.lower() else next((w for w in CALLS if w in said), None)
        if word == "background" and "start a background one" not in said:
            word = None
        if word == "write a file" and "write a file" not in said:
            word = None
        try:
            if (
                offered
                and word
                and not called
                and CALLS[word][0] in offered
                and "background-result" not in said
            ):
                name, given = CALLS[word]
                send({"role": "assistant", "content": "I will do it."})
                send(
                    {
                        "tool_calls": [
                            {
                                "index": 0,
                                "id": f"call_{len(messages)}",
                                "type": "function",
                                "function": {
                                    "name": name,
                                    "arguments": json.dumps(given),
                                },
                            }
                        ]
                    }
                )
                send({}, "tool_calls")
            elif offered and "slow" in said:
                import re
                found = re.search(r"slow (\d+)", said)
                steps = min(600, int(found.group(1))) if found else 600
                for n in range(steps):
                    send({"content": f"word{n} "})
                    time.sleep(0.05)
                send({}, "stop")
            elif "side question" in said.lower():
                time.sleep(3)
                text = "A side answer.\n\n## Status\n\n1. **Done:** the first step\n2. Next: `cargo test`\n\n```sh\nls -l\n```\n\n| step | state |\n|---|---|\n| one | **done** |"
                for i in range(0, len(text), 5):
                    send({"content": text[i : i + 5]})
                    time.sleep(0.01)
                send({}, "stop")
            else:
                text = REPLY if offered else "A test title"
                for i in range(0, len(text), 7):
                    send({"content": text[i : i + 7]})
                    time.sleep(0.01)
                send({}, "stop")
            self.wfile.write(b"data: [DONE]\n\n")
        except (BrokenPipeError, ConnectionResetError):
            pass


http.server.ThreadingHTTPServer(
    ("127.0.0.1", int(sys.argv[1])), Handler
).serve_forever()
