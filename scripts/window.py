#!/usr/bin/env python3
"""Uses breadcode with real key events. Run test-window.sh."""

import array
import base64
import json
import os
import socket
import struct
import subprocess
import sys
import time
import urllib.request

RUN = os.environ["RUN"]
# This drives a window and a server, so it must never be the live ones.
assert RUN.startswith("/tmp/bc."), RUN
SHOTS = os.environ.get("SHOTS")
WIDTH, HEIGHT = map(int, os.environ["SIZE"].split("x"))
SCREEN = {**os.environ, "XDG_RUNTIME_DIR": f"{RUN}/r", "WAYLAND_DISPLAY": "wayland-1"}
SERVER = f"http://127.0.0.1:{os.environ['SERVER_PORT']}"
STATE = f"{RUN}/state.json"
WORK = f"{RUN}/work"

CTRL, SHIFT, ALT = (29, 4), (42, 1), (56, 8)
CODES = dict(zip("qwertyuiop", range(16, 26))) | dict(zip("asdfghjkl", range(30, 39)))
CODES |= dict(zip("zxcvbnm", range(44, 51))) | dict(zip("1234567890", range(2, 12)))
CODES |= {
    " ": 57,
    "enter": 28,
    ";": 39,
    "-": 12,
    "`": 41,
    "tab": 15,
    "esc": 1,
    "down": 108,
    "up": 103,
    "left": 105,
    "right": 106,
    ".": 52,
    "/": 53,
    "home": 102,
    "end": 107,
    "pageup": 104,
    "pagedown": 109,
}
SHIFTED = {"!": "1", "@": "2", "*": "8", ":": ";"}


class Keyboard:
    """A virtual keyboard, speaking Wayland to the hidden Sway."""

    def __init__(self):
        self.sock = socket.socket(socket.AF_UNIX)
        self.sock.connect(f"{SCREEN['XDG_RUNTIME_DIR']}/{SCREEN['WAYLAND_DISPLAY']}")
        self.next = 2
        registry = self.new()
        self.send(1, 1, struct.pack("I", registry))
        names = self.globals(registry)
        ids = {}
        for wanted in ("wl_seat", "zwp_virtual_keyboard_manager_v1", "zwlr_virtual_pointer_manager_v1"):
            ids[wanted] = self.new()
            text = wanted.encode() + b"\0"
            text += b"\0" * (-len(text) % 4)
            body = struct.pack("II", names[wanted], len(wanted) + 1) + text
            self.send(registry, 0, body + struct.pack("II", 1, ids[wanted]))
        self.keyboard, self.pointer = self.new(), self.new()
        self.send(
            ids["zwp_virtual_keyboard_manager_v1"],
            0,
            struct.pack("II", ids["wl_seat"], self.keyboard),
        )
        self.send(
            ids["zwlr_virtual_pointer_manager_v1"],
            0,
            struct.pack("II", ids["wl_seat"], self.pointer),
        )
        keymap = (
            subprocess.check_output(["xkbcli", "compile-keymap", "--layout", "us"])
            + b"\0"
        )
        fd = os.memfd_create("keymap")
        os.write(fd, keymap)
        self.send(self.keyboard, 0, struct.pack("II", 1, len(keymap)), fd)
        time.sleep(0.3)

    def new(self):
        self.next += 1
        return self.next - 1

    def send(self, target, opcode, body, fd=None):
        message = struct.pack("II", target, (len(body) + 8) << 16 | opcode) + body
        extra = (
            []
            if fd is None
            else [(socket.SOL_SOCKET, socket.SCM_RIGHTS, array.array("i", [fd]))]
        )
        self.sock.sendmsg([message], extra)

    def globals(self, registry):
        done = self.new()
        self.send(1, 0, struct.pack("I", done))
        data, names = b"", {}
        while True:
            data += self.sock.recv(65536)
            while len(data) >= 8:
                target, word = struct.unpack_from("II", data)
                size = word >> 16
                if len(data) < size:
                    break
                if target == done:
                    return names
                if target == registry:
                    name, length = struct.unpack_from("II", data, 8)
                    names[data[16 : 15 + length].decode()] = name
                data = data[size:]

    def key(self, code, down):
        now = int(time.monotonic() * 1000) & 0xFFFFFFFF
        self.send(self.keyboard, 1, struct.pack("III", now, code, down))

    def tap(self, key, *mods):
        if key in SHIFTED:
            key, mods = SHIFTED[key], (*mods, SHIFT)
        for code, _ in mods:
            self.key(code, 1)
        self.send(
            self.keyboard, 2, struct.pack("IIII", sum(m for _, m in mods), 0, 0, 0)
        )
        self.key(CODES[key], 1)
        self.key(CODES[key], 0)
        self.send(self.keyboard, 2, struct.pack("IIII", 0, 0, 0, 0))
        for code, _ in reversed(mods):
            self.key(code, 0)
        time.sleep(0.03)

    def move(self, x, y):
        now = int(time.monotonic() * 1000) & 0xFFFFFFFF
        self.send(self.pointer, 1, struct.pack("IIIII", now, x, y, WIDTH, HEIGHT))
        self.send(self.pointer, 4, b"")
        time.sleep(0.05)

    def wheel(self, notches):
        """Turns the mouse wheel; positive is down, towards newer rows."""
        step = 1 if notches > 0 else -1
        for _ in range(abs(notches)):
            now = int(time.monotonic() * 1000) & 0xFFFFFFFF
            self.send(self.pointer, 5, struct.pack("I", 0))
            self.send(self.pointer, 7, struct.pack("IIii", now, 0, 15 * 256 * step, step))
            self.send(self.pointer, 4, b"")
            time.sleep(0.03)

    def click(self, x, y):
        self.move(x, y)
        now = int(time.monotonic() * 1000) & 0xFFFFFFFF
        for down in (1, 0):
            self.send(self.pointer, 2, struct.pack("III", now, 272, down))
            self.send(self.pointer, 4, b"")
            time.sleep(0.01)

    def type(self, text):
        for c in text:
            self.tap(c)
        time.sleep(0.2)


FAILED = []


def check(what, ok, detail=""):
    print(("ok   " if ok else "FAIL ") + what + ("" if ok else f"  {detail}"))
    if not ok:
        raise AssertionError(what)


def state():
    try:
        with open(STATE) as f:
            return json.load(f)
    except (OSError, ValueError):
        return {}


def until(what, test, seconds=20):
    end = time.time() + seconds
    while time.time() < end:
        now = state()
        try:
            if now and test(now):
                return check(what, True)
        except (KeyError, IndexError, StopIteration):
            pass
        time.sleep(0.1)
    now = state()
    now.pop("rows", None) if len(json.dumps(now)) > 1500 else None
    check(what, False, json.dumps(now)[:1500])


def shot(name):
    if SHOTS:
        time.sleep(0.4)
        os.makedirs(SHOTS, exist_ok=True)
        subprocess.run(["grim", f"{SHOTS}/{name}.png"], env=SCREEN, check=True)


def api(path):
    auth = "Basic " + base64.b64encode(b"opencode:test").decode()
    with urllib.request.urlopen(
        urllib.request.Request(SERVER + path, headers={"authorization": auth}),
        timeout=20,
    ) as r:
        return json.load(r)


def rows(kind):
    return [r for r in state().get("rows", []) if r["kind"] == kind]


def has(kind, **want):
    return lambda s: any(
        r["kind"] == kind and all(v in str(r[k]) for k, v in want.items())
        for r in s["rows"]
    )


BREADD = []


def breadd_server():
    """A stand-in for breadd that remembers what breadcode tells it."""
    import socket as sock
    import threading
    folder = f"{RUN}/r/bread"
    os.makedirs(folder, exist_ok=True)
    path = f"{folder}/breadd.sock"
    try:
        os.remove(path)
    except FileNotFoundError:
        pass
    server = sock.socket(sock.AF_UNIX, sock.SOCK_STREAM)
    server.bind(path)
    server.listen(64)

    def serve():
        while True:
            try:
                conn, _ = server.accept()
            except OSError:
                return
            try:
                line = conn.recv(1 << 20).split(b"\n", 1)[0]
                if line:
                    req = json.loads(line)
                    BREADD.append(req.get("params", {}))
                conn.sendall(b'{"id":"1","result":{}}\n')
            except Exception:
                pass
            finally:
                conn.close()

    threading.Thread(target=serve, daemon=True).start()


def wait_for(what, test, seconds=8):
    end = time.time() + seconds
    while time.time() < end:
        if test():
            return check(what, True)
        time.sleep(0.1)
    check(what, False)
    raise AssertionError(what)


def breadpad_notes():
    path = f"{RUN}/data/breadpad/notes.jsonl"
    if not os.path.exists(path):
        return []
    out = []
    for line in open(path):
        try:
            out.append(json.loads(line))
        except ValueError:
            pass
    return out


def start():
    env = {
        **SCREEN,
        "HOME": f"{RUN}/home",
        "XDG_STATE_HOME": f"{RUN}/state",
        "XDG_CACHE_HOME": f"{RUN}/cache",
        "BREADCODE_URL": SERVER,
        "BREADCODE_PASSWORD": "test",
        "BREADCODE_STATE": STATE,
    }
    log = open(f"{RUN}/app.log", "a")
    return subprocess.Popen(
        [os.environ["BREADCODE"]], env=env, stdout=log, stderr=log, cwd=WORK
    )


def main(keys, app):
    def prompt(text):
        keys.type(text)
        keys.tap("enter")

    def lead(letter):
        keys.tap("x", CTRL)
        until("leader ready", lambda s: s["leader"], 4)
        keys.tap(letter)

    def click_active(kind):
        def target(s):
            return next(s["positions"].get(a["id"]) for a in s["active"] if a["kind"] == kind)
        until(f"{kind} laid out", target, 3)
        keys.click(*(round(v) for v in target(state())))

    until("a new session is offered", lambda s: s["here"] is None)
    check("config hides the sessions panel", state().get("sessions_open") is False)
    check("config sets the font", "Noto Sans" in state().get("font", ""), state().get("font"))
    shot("new")
    lead("b")
    until("Ctrl+X B opens the sessions panel", lambda s: s["sessions_open"] is True)
    shot("sessions-panel")
    lead("b")
    until("Ctrl+X B closes it again", lambda s: s["sessions_open"] is False)

    if state().get("provider") != "fake":
        lead("m")
        until("model list has the local test model", lambda s: s["dialog"] == "list" and "Fake One" in s["items"], 12)
        keys.type("fake one")
        until("test model offered", lambda s: s["items"] == ["Fake One"], 4)
        keys.tap("enter")

    until(
        "local test model selected",
        lambda s: s.get("model") == "fake-1" and s.get("provider") == "fake",
    )
    prompt("please run it")
    until(
        "the command waits for permission",
        lambda s: (
            s["ask"]["kind"] == "permission"
            and s["ask"]["detail"] == "echo hello from the tool"
        ),
    )
    until(
        "pending command waits for approval",
        has("command", note="Waiting for approval"),
    )
    if WIDTH < 1050:
        lead("b")
        until("drawer covers permission", lambda s: s["sessions_open"])
        keys.tap("enter")
        keys.tap("tab")
        keys.tap("esc")
        until(
            "drawer consumes Enter and Escape",
            lambda s: not s["sessions_open"] and s["ask"]["kind"] == "permission",
            4,
        )
    shot("permission")
    keys.tap("enter")
    until("allowed once, the reply arrives", has("heading", text="Done"))
    until("work is folded into one line", has("group", title="1 command"))
    until("the turn ends", lambda s: not s["busy"] and has("foot")(s))
    until("the table is laid out", has("table", text="a | b"))
    shot("reply")
    first = state()["here"]
    until("projects and sessions are listed", lambda s: any(n["kind"] == "project" for n in s["nav"]) and any(n["kind"] == "session" for n in s["nav"]))

    lead("v")
    until("every step can be shown", has("command", title="echo hello"))
    until("with what it wrote", has("command", text="hello from the tool"))
    lead("v")
    lead("v")
    until("and folded again", lambda s: not rows("command"))

    keys.tap("p", CTRL)
    until("commands open for adding a todo", lambda s: s["dialog"] == "list")
    keys.type("add a todo")
    until("Add a todo is offered", lambda s: any("add a todo" in i.lower() for i in s["items"]), 4)
    keys.tap("enter")
    until("todo entry is open", lambda s: s["dialog_title"] == "Add a todo")
    keys.type("write the docs")
    keys.tap("enter")
    until("todo is listed in the sidebar", lambda s: any(t["text"] == "write the docs" for t in s["todos"]))

    keys.type("@pic")
    until("file suggestions open", lambda s: s["suggestions"] > 0)
    keys.tap("esc")
    until("escape preserves draft", lambda s: not s["suggestions"] and s["draft"] == "@pic")
    keys.tap("up")
    until("history opens", lambda s: s["draft"] != "@pic")
    keys.tap("down")
    until("history restores unsent draft", lambda s: s["draft"] == "@pic")
    keys.type("t")
    until("typing @ asks the server for files", lambda s: any("picture.png" in i for i in s["suggestions_list"]), 6)
    keys.tap("enter")
    until("a file mention completes the prompt", lambda s: "picture.png" in s["draft"] and s["draft"].startswith("@"))
    keys.tap("enter")
    until("the mention is sent", lambda s: not s["busy"] and any("picture.png" in r["text"] for r in s["rows"] if r["kind"] == "prompt"), 6)

    before_prompts = len(rows("prompt"))
    prompt("/btw what is **next**")
    until("btw says it is waiting", lambda s: s["dialog"] == "aside" and "so far" in s["aside_status"], 3)
    shot("btw-waiting")
    keys.tap("esc")
    until("waiting can be closed", lambda s: s["dialog"] == "")
    prompt("/btw")
    until("plain btw returns to the question", lambda s: s["dialog"] == "aside", 3)
    until("btw shows its answer in a dialog", lambda s: s["dialog"] == "aside" and "A side answer." in s["aside_answer"], 8)
    check("btw does not add a prompt to the transcript", len(rows("prompt")) == before_prompts)
    shot("btw")
    keys.tap("esc")
    until("btw closes", lambda s: s["dialog"] == "")
    prompt("/btw and after that")
    until("a second side answer", lambda s: s["dialog"] == "aside" and s["aside_position"] == "2 of 2" and s["aside_status"] == "", 10)
    keys.tap("left")
    until("an earlier side answer opens", lambda s: s["aside_position"] == "1 of 2" and s["aside_question"] == "what is **next**", 3)
    keys.tap("esc")
    until("btw closes again", lambda s: s["dialog"] == "")
    prompt("/btw")
    until("earlier side answers reopen", lambda s: s["dialog"] == "aside" and s["aside_position"] == "2 of 2", 3)
    keys.tap("esc")
    until("btw closes for good", lambda s: s["dialog"] == "")
    keys.type("some **bold** words and `code`:")
    keys.tap("enter", SHIFT)
    keys.type("- first")
    keys.tap("enter", SHIFT)
    keys.type("- second")
    keys.tap("enter")
    until("a markdown prompt is sent", lambda s: any("**bold**" in r["text"] for r in s["rows"] if r["kind"] == "prompt"), 6)
    until("its turn is over", lambda s: not s["busy"], 20)
    time.sleep(0.8)
    shot("markdown-prompt")
    lead("m")
    until("model list opens", lambda s: s["dialog"] == "list", 4)
    time.sleep(0.8)
    shot("model-list")
    keys.tap("esc")
    until("model list closes", lambda s: s["dialog"] == "")

    prompt("write a file")
    until("a written file is listed under changes", lambda s: any("created.txt" in f["path"] for f in s["files"]), 8)
    until("the write turn is over", lambda s: not s["busy"])
    lead("d")
    until("Ctrl+X D opens the diff", lambda s: s["dialog"] == "diff" and "+one" in s["diff_text"], 4)
    shot("diff")
    keys.tap("esc")
    until("diff closes", lambda s: s["dialog"] == "")

    keys.tap("p", CTRL)
    until("commands open for attaching", lambda s: s["dialog"] == "list")
    keys.type("attach a file")
    until("Attach a file is offered", lambda s: any("attach a file" in i.lower() for i in s["items"]), 4)
    keys.tap("enter")
    until("breadbin picker attaches the file", lambda s: "picked.txt" in s["attached_names"], 6)
    prompt("with the picked file")
    until("picked file reaches the server prompt", lambda s: not s["busy"] and any(
        any(f.get("name") == "picked.txt" for f in (m.get("files") or []))
        for m in api(f"/api/session/{first}/message")["data"] if m["type"] == "user"), 6)

    keys.tap("p", CTRL)
    until("commands open for a note", lambda s: s["dialog"] == "list")
    keys.type("breadpad")
    until("Keep as breadpad note is offered", lambda s: any("breadpad" in i.lower() for i in s["items"]), 4)
    keys.tap("enter")
    wait_for("the reply is saved as a breadpad note", lambda: any(n.get("type") == "note" and n.get("body") for n in breadpad_notes()), 5)
    wait_for("breadd heard the session start and finish", lambda: any(e.get("kind") == "bread.code.session.finished" for e in BREADD) and any(e.get("kind") == "bread.code.session.started" for e in BREADD), 5)

    prompt("ask a question")
    until(
        "a question is asked",
        lambda s: s["ask"]["kind"] == "question" and "Where" in s["ask"]["title"],
    )
    shot("question")
    wait_for("breadd heard that the session needs an answer", lambda: any(e.get("kind") == "bread.code.session.needs_you" for e in BREADD), 5)
    prompt("/models")
    until(
        "slash command leaves question pending",
        lambda s: (
            s["dialog"] == "list"
            and s["ask"]["kind"] == "question"
            and "Fake One" in s["items"]
        ),
        4,
    )
    keys.tap("esc")
    keys.type("2nd floor")
    keys.tap("x", CTRL, SHIFT)
    until(
        "draft leader preserves a numeric answer",
        lambda s: (
            s["leader"] and s["draft"] == "2nd floor" and s["ask"]["kind"] == "question"
        ),
        4,
    )
    keys.tap("esc")
    keys.tap("a", CTRL)
    keys.tap("x", CTRL)
    keys.tap("2", ALT)
    until(
        "answered by number, the agent goes on",
        lambda s: not s["ask"]["kind"] and not s["busy"],
    )

    prompt("read the picture")
    until(
        "the read is folded", lambda s: not s["busy"] and has("group", title="read")(s)
    )
    check("no image while folded", not rows("image"))
    lead("v")
    lead("v")
    until("the image shows with the read open", has("image"))
    until("visible image decoded", lambda s: s["decoded"] > 0, 5)
    shot("image")
    lead("v")

    with open(f"{WORK}/picture.png", "rb") as image:
        subprocess.run(
            ["wl-copy", "--type", "image/png"], stdin=image, env=SCREEN, check=True
        )
    keys.tap("v", CTRL)
    until("Ctrl+V attaches the clipboard image", lambda s: s["attachments"] == 1, 4)
    prompt("attached")
    until(
        "pasted image is in the server transcript",
        lambda s: (
            not s["busy"]
            and any(
                m.get("files") and m["files"][0].get("mime") == "image/png"
                for m in api(f"/api/session/{first}/message")["data"]
                if m["type"] == "user"
            )
        ),
        6,
    )
    prompt("start a background one")
    until(
        "background commands ask too",
        lambda s: (
            s["ask"]["kind"] == "permission"
            and s["ask"]["detail"] == "sleep 6; echo finished in the background"
        ),
    )
    keys.tap("enter")
    until("foreground command approved", lambda s: not s["ask"]["kind"], 2)
    until('running shell is listed as active', lambda s: any(a['kind']=='shell' and 'sleep 6' in a['title'] for a in s['active']), 4)
    shot('active-shell')
    time.sleep(0.35)
    keys.tap('b', CTRL)
    until(
        "Ctrl+B releases the foreground tool before it exits",
        lambda s: not s["busy"] and not has("ended")(s),
        4,
    )
    until('background shell stays listed as active', lambda s: any(a['kind']=='shell' and 'sleep 6' in a['title'] for a in s['active']), 4)
    if WIDTH < 1400:
        lead("i")
    click_active("shell")
    until('clicking an active shell opens its output', lambda s: s['dialog'] == 'shell' and 'sleep 6' in s['dialog_title'], 5)
    until('output updates live once it finishes', lambda s: s['dialog'] == 'shell' and 'finished in the background' in s['shell_output'], 10)
    shot('shell-output')
    keys.tap('esc')
    until('shell dialog closes', lambda s: s['dialog'] == '')
    if WIDTH < 1400:
        keys.tap("esc")
    until("and report when they end", has("ended", title="Shell finished"), 30)
    until("the turn after it ends", lambda s: not s["busy"])
    until('finished shell leaves the active list', lambda s: not any(a['kind']=='shell' for a in s['active']), 4)
    shot("background")

    prompt("child approval")
    until("unopened child shows the command", lambda s: s["here"] == first and s["ask"]["kind"] == "permission" and s["ask"]["detail"] == "echo hello from the tool", 12)
    keys.tap("enter")
    until("child permission resolved", lambda s: not s["ask"]["kind"] and not s["busy"])
    prompt("start a child")
    until('a running subagent is listed as active', lambda s: any(a['kind']=='subagent' for a in s['active']), 10)
    if WIDTH < 1400:
        lead("i")
    shot("active-subagent")
    child = next(a["id"] for a in state()["active"] if a["kind"] == "subagent")
    click_active("subagent")
    until('clicking a subagent opens its session', lambda s: s['here'] == child, 5)
    lead('w')
    until('closing it returns to the first session', lambda s: s['here'] == first and child not in s['tabs'], 4)

    prompt("slow please")
    until(
        "a long reply streams in",
        lambda s: s["busy"] and any("word20 " in r["text"] for r in s["rows"]),
    )
    keys.type("/ses")
    until(
        "slash menu during streaming", lambda s: s["busy"] and s["suggestions"] > 0, 4
    )
    shot("slash")
    keys.tap("enter")
    until(
        "sessions open mid-turn",
        lambda s: s["busy"] and s["dialog"] == "list" and "A test title" in s["items"],
        4,
    )
    keys.tap("esc")
    prompt("after that")
    until(
        "steering reaches the inbox",
        lambda s: any(
            i["delivery"] == "steer" and i["payload"]["text"] == "after that"
            for i in api(f"/api/session/{first}/inbox")["data"]
        ),
        4,
    )
    shot("streaming")
    keys.tap("esc")
    keys.tap("esc")
    until(
        "escape twice stops",
        lambda s: any(
            r["kind"] == "foot" and "stopped" in r["text"] for r in s["rows"]
        ),
    )
    until("the turn is over", lambda s: not s["busy"], 40)
    until("the feed follows the latest reply", lambda s: s["following"] is True and s["at_end"] is True, 5)
    lead("g")
    until("timeline opens", lambda s: s["dialog_title"] == "Timeline")
    keys.tap("enter")
    until("timeline scrolls to earlier prompt", lambda s: not s["dialog"] and not s["following"] and not s["at_end"], 5)
    keys.tap("end")
    keys.tap("pageup")
    until("scrolling up stops following", lambda s: s["following"] is False and s["at_end"] is False, 4)
    shot("scrolled-up")
    for _ in range(20):
        if state().get("following") and state().get("at_end"):
            break
        keys.tap("pagedown")
        time.sleep(0.1)
    until("returning to the bottom follows again", lambda s: s["following"] is True and s["at_end"] is True, 5)
    prompt("slow 40")
    until("a short streaming reply starts", lambda s: s["busy"] and any("word1 " in r["text"] for r in s["rows"]), 5)
    until("new words follow without scrolling", lambda s: s["busy"] and s["following"] and s["at_end"] and any("word20 " in r["text"] for r in s["rows"]), 6)
    until("the short reply finishes at the bottom", lambda s: not s["busy"] and s["following"] and s["at_end"], 10)

    def stays(what, following, seconds=1.5):
        end = time.time() + seconds
        while time.time() < end:
            now = state()
            if now and (now["following"] is not following or now["at_end"] is not following):
                check(what, False, f"following={now['following']} at_end={now['at_end']}")
            time.sleep(0.05)
        check(what, True)

    keys.move(WIDTH // 2, HEIGHT // 2)
    prompt("slow 200")
    until("a long streaming reply starts", lambda s: s["busy"] and any("word40 " in r["text"] for r in s["rows"]), 8)
    keys.wheel(1)
    time.sleep(0.6)
    stays("turning the wheel down at the bottom keeps following", True)
    keys.wheel(-3)
    time.sleep(0.6)
    stays("turning the wheel up stays put while words arrive", False)
    keys.wheel(8)
    time.sleep(0.6)
    stays("turning the wheel back down follows again", True)
    until("the long reply finishes", lambda s: not s["busy"] and s["following"] and s["at_end"], 15)

    lead("n")
    until("another session", lambda s: s["here"] is None)
    prompt("please run it")
    until("asks again", lambda s: s["ask"]["kind"] == "permission")
    second = state()["here"]
    keys.tap("esc")
    until("escape rejects", lambda s: not s["ask"]["kind"] and not s["busy"])
    keys.tap("1", CTRL)
    until("tabs switch by number", lambda s: s["here"] == first)
    keys.tap("down", ALT)
    until("and by arrows", lambda s: s["here"] == second)
    lead("w")
    until("a tab closes", lambda s: second not in s["tabs"])

    keys.tap("p", CTRL)
    until(
        "the commands open", lambda s: s["dialog"] == "list" and "Model" in s["items"]
    )
    keys.type("model")
    until("and filter as typed", lambda s: s["items"][0] == "Model")
    keys.tap("enter")
    until("choosing Model lists models", lambda s: "Fake One" in s["items"])
    shot("models")
    keys.tap("esc")
    until("escape shuts the list", lambda s: not s["dialog"])

    keys.type("/resume")
    until("typing /resume suggests the session-switch command", lambda s: any("/resume" in i for i in s["suggestions_list"]), 4)
    keys.tap("enter")
    until("/resume opens the session list", lambda s: s["dialog"] == "list" and s["dialog_title"] == "Sessions" and len(s["items"]) >= 2, 4)
    keys.tap("esc")
    until("resume list closes", lambda s: not s["dialog"])

    if os.environ.get("GUARD"):
        until("the guard's mode is shown", lambda s: s["guard"] == "supervised")
        lead("j")
        until("the guard window opens", lambda s: s["dialog"] == "guard")
        keys.tap("right")
        until("an arrow sets autonomous", lambda s: s["guard"] == "autonomous")
        shot("guard")
        keys.tap("esc")
        before = len(rows("prompt"))
        prompt("please run it")
        until(
            "autonomous never asks",
            lambda s: (
                len(rows("prompt")) > before
                and not s["ask"]["kind"]
                and not s["busy"]
                and rows("group")[-1]["note"] == "1 failed"
            ),
        )

    if not os.environ.get("GUARD"):
        prompt("please run it")
        until("request before undo", lambda s: s["ask"]["kind"] == "permission")
        keys.tap("esc")
        until("ready to undo", lambda s: not s["busy"])
    lead("u")
    until("undo takes the prompt back", lambda s: s["draft"] == "please run it")

    sessions = api("/api/session?limit=50")["data"]
    check(
        "the server has both sessions", {first, second} <= {s["id"] for s in sessions}
    )
    check("the app is still running", app.poll() is None)

    index = f"{RUN}/r/breadcode/sessions.json"
    wait_for("breadcode writes its session index for Knead search", lambda: os.path.exists(index) and len(json.load(open(index))) >= 2)
    other = next(s["id"] for s in json.load(open(index)) if s["id"] != first)
    with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as ask:
        ask.connect(f"{RUN}/r/breadcode/window.sock")
        ask.sendall((json.dumps({"request": "open", "session": other}) + "\n").encode())
    until("the window opens a session asked for over its socket", lambda s: s["here"] == other, 5)
    lead("w")
    until("closing it returns to the first session", lambda s: s["here"] == first and s["tabs"] == [first], 4)

    prompt("slow please")
    until("active before restart", lambda s: s["busy"])
    prompt("queued across restart")
    until("prompt queued before restart", lambda s: s["queued"] == 1)
    app.terminate()
    app.wait()
    os.remove(STATE)
    again = start()
    until("tabs are kept between runs", lambda s: s["tabs"] == [first])
    until("and the conversation is loaded again", has("prompt", text="please run it"))
    until("pending prompt restored from inbox", lambda s: s["queued"] == 1, 5)
    again.terminate()
    again.wait()


breadd_server()
app = start()
try:
    until("provider catalogue ready", lambda s: s["model"] and s["provider"])
    main(Keyboard(), app)
finally:
    app.terminate()
    with open(f"{RUN}/app.log") as f:
        said = f.read()
    if "panicked" in said:
        check("nothing panicked", False, said[:2000])
    if os.environ.get("SHOWLOG"):
        print("APP LOG:\n" + "\n".join(said.splitlines()[-25:]))
print("failed", FAILED)
sys.exit(1 if FAILED else 0)
