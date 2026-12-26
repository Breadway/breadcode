#!/usr/bin/env python3
"""Fill the mockup with sessions from the local OpenCode database.

    scripts/mockup-data.py            write mockup-data.local.js, which git ignores
    scripts/mockup-data.py --sample   replace the example in mockup/sample.js

The database is only read. The sample is public, so it holds one turn of the
session that made the first mockup, and nothing from any other session.
"""

import base64
import io
import json
import os
import re
import sqlite3
import subprocess
import sys
import time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
HOME = str(Path.home())
DATABASE = (
    Path(os.environ.get("XDG_DATA_HOME", HOME + "/.local/share"))
    / "opencode/opencode.db"
)
SAMPLE_SESSION = "ses_d4cb4b543ffe2RLM68CIqEZJAp"
SAMPLE_PROMPT = "give me a breadcode mockup in html"
OPEN_TABS = 6
SESSIONS = 30

SECRETS = re.compile(
    r"(?:sk|pk|ghp|gho|ghs|glpat|xox[abp]|bb)[-_][A-Za-z0-9_-]{16,}"
    r"|eyJ[A-Za-z0-9_-]{20,}[.A-Za-z0-9_-]*"
    r"|(?<=[Bb]earer )[A-Za-z0-9._-]{12,}"
    r"|(?i:(?<=password=)|(?<=token=)|(?<=secret=)|(?<=api_key=))[^\s\"'&]{6,}"
    r"|-----BEGIN [A-Z ]*PRIVATE KEY-----.*?(?:-----END [A-Z ]*PRIVATE KEY-----|$)",
    re.S,
)


def clean(text, most=3000):
    text = re.sub(r"\x1b\[[0-9;?]*[A-Za-z]", "", str(text or ""))
    text = SECRETS.sub("[hidden]", text).replace(HOME, "~")
    return (
        text
        if len(text) <= most
        else text[:most] + f"\n[{len(text) - most} more characters]"
    )


def ask(path):
    run = subprocess.run(
        ["opencode", "api", "get", path], capture_output=True, text=True, timeout=30
    )
    try:
        found = json.loads(run.stdout)
    except ValueError:
        return []
    return found.get("data", found) if isinstance(found, dict) else found


def full(path, where):
    path = str(path or "")
    return clean(path if path.startswith(("/", "~")) else f"{where}/{path}")


def usage():
    """What is left of each subscription, from the usage-limits plugin if it is there."""
    plugin = Path(HOME) / ".config/opencode/plugins/usage-limits/limits.mjs"
    if not plugin.exists():
        return []
    code = "import(process.argv[1]).then(m => m.collectLimits()).then(a => { console.log(JSON.stringify(a)); process.exit(0) })"
    try:
        run = subprocess.run(["node", "-e", code, str(plugin)], capture_output=True, text=True, timeout=60)
        accounts = json.loads(run.stdout)
    except (OSError, ValueError, subprocess.TimeoutExpired):
        return []
    return [
        {
            "name": a["label"],
            "status": "" if a.get("status") == "available" else clean(a.get("status"), 200),
            "windows": [
                {"name": w["label"], "used": round(100 - w["remaining"]), "resets": w.get("resetAt")}
                for w in a["windows"]
            ],
        }
        for a in accounts
    ]


def boards(idents):
    """How far each session's breadboard issues are, as the bb-status plugin says it."""
    folder = Path(HOME) / ".config/opencode/breadboard"
    if not (folder / "live.mjs").exists():
        return {}
    code = """
const [folder, home, ...ids] = process.argv.slice(1);
const { normalize, reconcile, summarize } = await import(folder + "/state.mjs");
const { fetchBoardStates, fileBoard } = await import(folder + "/live.mjs");
const { readFileSync } = await import("node:fs");
const out = {};
for (const id of ids) try {
  const list = normalize(JSON.parse(readFileSync(`${home}/.config/breadboard/sessions/${id}.json`, "utf8")), id);
  let live = {}; try { live = await fetchBoardStates(list.planned); } catch {}
  const line = summarize(reconcile(list, { ...fileBoard(list), ...live })); if (line) out[id] = line.replace(/^BB /, "");
} catch {}
console.log(JSON.stringify(out)); process.exit(0);
"""
    try:
        run = subprocess.run(["node", "--input-type=module", "-e", code, str(folder), HOME, *idents], capture_output=True, text=True, timeout=60)
        return json.loads(run.stdout)
    except (OSError, ValueError, subprocess.TimeoutExpired):
        return {}


def guard(method, given):
    """Ask the jev-guard plugin. None if it is not there."""
    run = subprocess.run(
        ["opencode", "api", "post", f"/api/rpc/jev-guard/{method}", "--data", json.dumps({"input": given})],
        capture_output=True,
        text=True,
        timeout=30,
    )
    try:
        return json.loads(run.stdout).get("output")
    except ValueError:
        return None


def picture(name, data):
    """An image small enough for the page. Needs Pillow; without it there are none."""
    try:
        from PIL import Image

        image = Image.open(io.BytesIO(base64.b64decode(data.split(",", 1)[-1])))
        image.thumbnail((1600, 1600))
        out = io.BytesIO()
        image.convert("RGB").save(out, "WEBP", quality=78)
    except (ImportError, OSError, ValueError):
        return None
    return {
        "name": clean(name or "Image"),
        "w": image.width,
        "h": image.height,
        "src": "data:image/webp;base64," + base64.b64encode(out.getvalue()).decode(),
    }


def finished(data):
    """Something in the background that ended: a shell command or a subagent."""
    meta = data["metadata"]
    title, text = data.get("description") or "", data.get("text") or ""
    # The title is also in the opening tag, and may itself hold the end of one.
    at = text.find(title) + len(title) if title and title in text else 0
    out = text[text.find(">\n", at) + 2 :].rsplit("</background-result>", 1)[0]
    kind = "Shell" if meta["source"] == "shell" else "Subagent"
    return {
        "k": "note",
        "text": f"{kind} finished: " + clean(title, 200),
        "body": clean(out.strip(), 12000) or "(no output)",
        "done": {
            "kind": kind,
            "title": clean(title, 6000),
            "bad": meta.get("state") != "completed" or bool(meta.get("exit")),
            "end": f"exit {meta['exit']}" if meta.get("exit") else str(meta.get("signal") or ""),
        },
    }


def tool(part, where):
    state = part.get("state", {})
    given = state.get("input") or {}
    if not isinstance(given, dict):
        given = {"input": str(given)}
    meta = state.get("metadata") or {}
    when = part.get("time", {})
    out = "\n".join(
        c.get("text", "") for c in state.get("content") or [] if c.get("type") == "text"
    )
    if state.get("status") == "error":
        out = (state.get("error") or {}).get("message", "") or out
    item = {
        "k": "tool",
        "name": part.get("name", "tool"),
        "status": state.get("status", "completed"),
        "ms": max(
            0,
            (when.get("completed") or 0)
            - (when.get("ran") or when.get("created") or 0),
        ),
        "out": clean(out, 12000),
        "input": {
            k: clean(v, 8000)
            for k, v in given.items()
            if isinstance(v, (str, int, float))
            and (
                state.get("status") == "error"
                or k not in ("content", "oldString", "newString", "patchText")
            )
        },
    }
    files = [
        {
            "file": full(f.get("file"), where),
            "patch": clean(f.get("patch"), 20000),
            "add": f.get("additions", 0),
            "del": f.get("deletions", 0),
        }
        for f in meta.get("files") or []
    ]
    if item["name"] == "write" and not files and state.get("status") != "error":
        lines = str(given.get("content", "")).splitlines()
        patch = f"@@ -0,0 +1,{len(lines)} @@\n" + "\n".join(
            "+" + line for line in lines[:400]
        )
        files = [
            {
                "file": full(given.get("path"), where),
                "patch": clean(patch, 20000),
                "add": len(lines),
                "del": 0,
            }
        ]
    if files:
        item["files"] = files
    if meta.get("toolCalls"):
        item["calls"] = [
            {
                "tool": c.get("tool", ""),
                "bad": c.get("status") == "error",
                "input": clean(json.dumps(c.get("input") or {}, ensure_ascii=False, indent=2), 3000),
            }
            for c in meta["toolCalls"]
        ][:20]
    if given.get("background") is True:
        item["background"] = True
    images = [
        picture(f.get("name"), f.get("uri", ""))
        for f in state.get("content") or []
        if f.get("type") == "file" and str(f.get("mime")).startswith("image/")
    ]
    if any(images):
        item["images"] = [i for i in images if i]
    if meta.get("answers"):
        item["answers"] = [
            [clean(q.get("question"), 300), clean(", ".join(a), 300)]
            for q, a in zip(given.get("questions") or [], meta["answers"])
        ]
    return item


def turns(db, session, where, keep, most, names, pictures=True):
    """The last turns of a session: a prompt, and all that was done for it."""
    starts = [
        r[0]
        for r in db.execute(
            "select seq from session_message where session_id=? and type='user' order by seq desc limit ?",
            (session, keep),
        )
    ]
    if not starts:
        return []
    found = []
    for ident, kind, data in db.execute(
        "select id, type, data from session_message where session_id=? and seq>=? order by seq",
        (session, starts[-1]),
    ).fetchall():
        data = json.loads(data)
        when = data.get("time", {})
        if kind == "user":
            sent = data.get("files") or []
            images = [
                picture(f.get("name"), f.get("data", ""))
                if pictures and str(f.get("mime")).startswith("image/")
                else None
                for f in sent
            ]
            found.append(
                {
                    "text": clean(data.get("text"), 4000),
                    "files": [
                        clean(f.get("name") or "Image")
                        for f, i in zip(sent, images)
                        if not i
                    ],
                    "images": [i for i in images if i],
                    "at": when.get("created", 0),
                    "items": [],
                    "ms": 0,
                    "out": 0,
                    "spent": 0,
                }
            )
            continue
        turn = found[-1]
        if kind == "assistant":
            model = data.get("model", {})
            turn["agent"], turn["model"] = (
                data.get("agent", "build"),
                names.get((model.get("providerID"), model.get("id")), model.get("id")),
            )
            turn["ms"] = max(
                turn["ms"],
                (when.get("completed") or when.get("streamed") or 0) - turn["at"],
            )
            tokens = data.get("tokens") or {}
            if when.get("streamed") and when.get("firstToken"):
                turn["out"] += tokens.get("output", 0) + tokens.get("reasoning", 0)
                turn["spent"] += when["streamed"] - when["firstToken"]
            for (raw,) in db.execute(
                "select data from session_part where message_id=? order by ordinal",
                (ident,),
            ):
                part = json.loads(raw)
                if part["type"] == "text" and part.get("text", "").strip():
                    turn["items"].append(
                        {"k": "text", "text": clean(part["text"], 8000)}
                    )
                elif part["type"] == "reasoning" and part.get("text", "").strip():
                    spent = part.get("time", {})
                    turn["items"].append(
                        {
                            "k": "think",
                            "text": clean(part["text"], 2500),
                            "ms": max(
                                0,
                                (spent.get("completed") or 0)
                                - (spent.get("created") or 0),
                            ),
                        }
                    )
                elif part["type"] == "tool":
                    turn["items"].append(tool(part, where))
        elif kind == "idle":
            turn["outcome"] = data.get("outcome")
        elif kind == "compaction":
            turn["items"].append(
                {
                    "k": "note",
                    "text": "Context compacted",
                    "body": clean(data.get("summary"), 4000),
                }
            )
        elif kind == "model-switched":
            model = data.get("model", {})
            turn["items"].append(
                {
                    "k": "note",
                    "text": "Model changed to "
                    + str(
                        names.get(
                            (model.get("providerID"), model.get("id")), model.get("id")
                        )
                    ),
                }
            )
        elif kind == "agent-switched":
            turn["items"].append(
                {"k": "note", "text": "Agent changed to " + str(data.get("agent"))}
            )
        elif kind == "synthetic" and (data.get("metadata") or {}).get("source") in ("shell", "subagent"):
            turn["items"].append(finished(data))
        elif kind == "synthetic" and data.get("description"):
            turn["items"].append({"k": "note", "text": clean(data["description"], 200)})
    for turn in found:
        out, spent = turn.pop("out"), turn.pop("spent")
        turn["tps"] = round(out / spent * 1000, 1) if spent > 0 else 0
        turn["skipped"] = max(0, len(turn["items"]) - most)
        turn["items"] = turn["items"][-most:]
    return found


def main():
    sample = "--sample" in sys.argv
    db = sqlite3.connect(f"file:{DATABASE}?mode=ro", uri=True)
    models = [m for m in ask("/api/model") if m.get("enabled", True)]
    providers = {p["id"]: p.get("name", p["id"]) for p in ask("/api/provider")}
    names = {(m["providerID"], m["id"]): m["name"] for m in models}
    limits = {
        (m["providerID"], m["id"]): m.get("limit", {}).get("context", 0) for m in models
    }
    active = ask("/api/session/active") or {}

    rows = db.execute(
        "select id, title, directory, agent, model, time_updated, idle_outcome, time_idle, time_viewed from session_v2"
        " where parent_id is null and time_archived is null and (? = '' or id = ?) order by time_updated desc limit ?",
        (SAMPLE_SESSION if sample else "", SAMPLE_SESSION, SESSIONS),
    ).fetchall()
    sessions = []
    for place, (
        ident,
        title,
        where,
        agent,
        model,
        updated,
        outcome,
        idle,
        viewed,
    ) in enumerate(rows):
        model = json.loads(model or "{}")
        key = (model.get("providerID"), model.get("id"))
        last = db.execute(
            "select data from session_message where session_id=? and type='assistant'"
            " and json_extract(data,'$.tokens.input') is not null order by seq desc limit 1",
            (ident,),
        ).fetchone()
        tokens = json.loads(last[0])["tokens"] if last else {}
        session = {
            "id": ident,
            "title": clean(title or "New session"),
            "dir": clean(where),
            "agent": agent or "build",
            "model": names.get(key, key[1]),
            "provider": providers.get(key[0], key[0]),
            "variant": model.get("variant") or "default",
            "limit": limits.get(key, 0),
            "updated": updated,
            "open": place < OPEN_TABS,
            "context": tokens.get("input", 0)
            + tokens.get("cache", {}).get("read", 0)
            + tokens.get("output", 0)
            + tokens.get("reasoning", 0),
            "cached": tokens.get("cache", {}).get("read", 0),
            "status": "working"
            if ident in active
            else "stopped"
            if outcome not in (None, "succeeded")
            else "unread"
            if (idle or 0) > (viewed or 0) and place < OPEN_TABS
            else "idle",
            "messages": db.execute(
                "select count(*) from session_message where session_id=? and type in ('user','assistant')",
                (ident,),
            ).fetchone()[0],
            "turns": turns(
                db,
                ident,
                where,
                *((100000, 80) if sample else (4, 60) if place < OPEN_TABS else (2, 30)),
                names,
                # What was pasted into a prompt may show the whole desktop.
                pictures=not sample,
            ),
            "children": [
                {
                    "title": clean(t),
                    "agent": a or "",
                    "model": names.get(
                        (
                            json.loads(m or "{}").get("providerID"),
                            json.loads(m or "{}").get("id"),
                        ),
                        "",
                    ),
                    "status": o or "succeeded",
                }
                for t, a, m, o in db.execute(
                    "select title, agent, model, idle_outcome from session_v2 where parent_id=? order by time_updated desc limit 8",
                    (ident,),
                )
            ],
        }
        if sample:
            session["turns"] = [
                t for t in session["turns"] if t["text"].startswith(SAMPLE_PROMPT)
            ]
            session["status"], session["dir"] = (
                "idle",
                "~/Projects/Bread Ecosystem/breadcode",
            )
            # The model and context as they were when that turn ended.
            start = db.execute(
                "select seq from session_message where session_id=? and type='user'"
                " and json_extract(data,'$.text') like ?",
                (ident, SAMPLE_PROMPT + "%"),
            ).fetchone()[0]
            end = db.execute(
                "select min(seq) from session_message where session_id=? and type='user' and seq>?",
                (ident, start),
            ).fetchone()[0]
            then = json.loads(
                db.execute(
                    "select data from session_message where session_id=? and type='assistant' and seq<?"
                    " and json_extract(data,'$.tokens.input') is not null order by seq desc limit 1",
                    (ident, end),
                ).fetchone()[0]
            )
            key = (then["model"]["providerID"], then["model"]["id"])
            tokens = then["tokens"]
            session.update(
                model=names.get(key, key[1]),
                provider=providers.get(key[0], key[0]),
                limit=limits.get(key, 0),
                messages=2,
                cached=tokens["cache"]["read"],
                context=tokens["input"]
                + tokens["cache"]["read"]
                + tokens["output"]
                + tokens["reasoning"],
            )
        sessions.append(session)

    limits_left = usage()
    if not sample:
        progress = boards([s["id"] for s in sessions])
        for session in sessions:
            session["board"] = progress.get(session["id"], "")
        with ThreadPoolExecutor(6) as pool:
            modes = pool.map(lambda x: guard("status", {"sessionID": x["id"]}), sessions)
        for session, mode in zip(sessions, modes):
            session["guard"] = mode
    guarded = {"default": "supervised"} if sample else guard("status", {})
    if guarded and not sample:
        guarded = {"default": guarded.get("default", "supervised"), **(guard("stats", {}) or {})}
    go = (ask("/api/experimental/usage/limits") or {}).get("go") or {}
    data = {
        "made": int(time.time() * 1000),
        "guard": guarded,
        "sessions": sessions,
        "models": [
            {
                "name": m["name"],
                "provider": providers.get(m["providerID"], m["providerID"]),
                "limit": m.get("limit", {}).get("context", 0),
                "variants": [v["id"] for v in m.get("variants") or []],
            }
            for m in models
            if m.get("type", "chat") == "chat"
        ],
        "agents": [
            {
                "id": a["id"],
                "about": clean(a.get("description"), 160),
                "mode": a["mode"],
            }
            for a in ask("/api/agent")
            if not a.get("hidden")
        ],
        "commands": [
            {"id": c["name"], "about": clean(c.get("description"), 120)}
            for c in ask("/api/command")
        ],
        "skills": [
            {"id": s["id"], "about": clean(s.get("description"), 160)}
            for s in ask("/api/skill")
        ],
        "mcp": [
            {"name": m["name"], "status": m["status"]["status"]}
            for m in ask("/api/mcp")
        ],
        "usage": limits_left
        or [
            {
                "name": "OpenCode Go",
                "windows": [
                    {"name": n, "used": go[k]["percent"], "resets": go[k]["resetsAt"]}
                    for k, n in (
                        ("rolling", "5 hours"),
                        ("weekly", "Week"),
                        ("monthly", "Month"),
                    )
                    if k in go
                ],
            }
        ]
        if go
        else [],
    }
    if sample:
        used = {s["model"] for s in sessions}
        data["models"] = [
            m
            for m in data["models"]
            if m["name"] in used or m["provider"] == "OpenCode Go"
        ][:8]
        data["agents"] = [
            a
            for a in data["agents"]
            if a["id"] in ("build", "plan", "general", "explore")
        ]
        data["commands"] = [
            c for c in data["commands"] if c["id"] in ("init", "review")
        ]
        data["skills"] = [s for s in data["skills"] if s["id"] == "opencode"]
        data["mcp"] = [m for m in data["mcp"] if m["name"] in ("breadboard", "forgejo")]
        data["usage"] = []
    if sample and not sessions[0]["turns"]:
        sys.exit("The example turn was not found, so nothing was written")
    text = json.dumps(data, ensure_ascii=False, separators=(",", ":")).replace(
        "<", "\\u003c"
    )
    if sample:
        text = text.replace("\u2014", "-")
        (ROOT / "mockup/sample.js").write_text("window.SAMPLE = " + text + ";\n")
    else:
        (ROOT / "mockup-data.local.js").write_text("window.LOCAL = " + text + ";\n")
    print(f"{len(sessions)} sessions, {len(text) // 1024} KB")


if __name__ == "__main__":
    main()
