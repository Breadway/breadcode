//! A session as a flat list of rows, the way the transcript shows it.

use crate::markdown::Table;
use std::collections::HashSet;

use serde_json::Value;

use crate::{
    markdown::{self, Block},
    session::Session,
};

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Row {
    /// prompt, text, heading, code, group, step, command, output, diff,
    /// ended, image, note or foot.
    pub kind: &'static str,
    /// What to fold or open, or the message a row belongs to.
    pub key: String,
    pub text: String,
    pub markup: String,
    pub title: String,
    pub note: String,
    pub icon: &'static str,
    /// 0 plain, 1 wants the eye (accent), 2 failed.
    pub tone: u8,
    pub open: bool,
    pub indent: u8,
    pub table: Table,
    /// A prompt, taken apart the way a reply is.
    pub parts: Vec<Row>,
}

fn text(value: &Value) -> &str {
    value.as_str().unwrap_or_default()
}

pub fn lasted(ms: u64) -> String {
    match ms {
        0..1000 => format!("{ms}ms"),
        1000..60_000 => format!("{:.1}s", ms as f64 / 1000.0),
        60_000..3_600_000 => format!("{}m {}s", ms / 60_000, ms / 1000 % 60),
        _ => format!("{}h {}m", ms / 3_600_000, ms / 60_000 % 60),
    }
}

/// The last lines of a long text, saying how many went before.
fn tail(all: &str, most: usize) -> String {
    let lines: Vec<&str> = all.trim_end().lines().collect();
    if lines.len() <= most {
        return lines.join("\n");
    }
    let earlier = lines.len() - most;
    format!("({earlier} earlier lines)\n{}", lines[earlier..].join("\n"))
}

fn head(all: &str, most: usize) -> String {
    let lines: Vec<&str> = all.trim_end().lines().collect();
    if lines.len() <= most {
        return lines.join("\n");
    }
    format!(
        "{}\n({} more lines)",
        lines[..most].join("\n"),
        lines.len() - most
    )
}

/// A very long text makes the window slow, and is not read here anyway.
fn bounded(all: &str) -> String {
    match all.char_indices().nth(60_000) {
        Some((cut, _)) => format!("{}\n(cut short)", &all[..cut]),
        None => all.to_owned(),
    }
}

/// The name of a tool, its icon, and the most telling part of its input.
pub fn tool(part: &Value) -> (String, &'static str, String) {
    let name = text(&part["name"]);
    let input = &part["state"]["input"];
    let (shown, icon, key) = match name {
        "shell" => ("Shell", "term", "command"),
        "read" => ("Read", "note", "path"),
        "edit" => ("Edit", "pen", "path"),
        "write" => ("Write", "pen", "path"),
        "patch" => ("Patch", "pen", "patchText"),
        "grep" => ("Search", "search", "pattern"),
        "glob" => ("Find files", "search", "pattern"),
        "webfetch" => ("Fetch", "globe", "url"),
        "websearch" => ("Web search", "globe", "query"),
        "subagent" => ("Subagent", "people", "description"),
        "skill" => ("Skill", "bolt", "id"),
        "question" => ("Question", "note", ""),
        "execute" => ("Tools", "bolt", "code"),
        other => (other, "bolt", ""),
    };
    let said = text(&input[key]);
    let telling = said
        .lines()
        .map(str::trim)
        .find(|l| {
            !(l.is_empty() || l.starts_with("set -") || l.starts_with('#') || l.starts_with("*** "))
        })
        .or_else(|| said.lines().next())
        .unwrap_or_default();
    (shown.to_owned(), icon, telling.to_owned())
}

/// What a finished tool said.
pub fn output(part: &Value) -> String {
    let state = &part["state"];
    if state["status"] == "error" {
        let said = text(&state["error"]["message"]);
        if !said.is_empty() {
            return said.to_owned();
        }
    }
    let said: Vec<&str> = state["content"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|c| c["type"] == "text")
        .map(|c| text(&c["text"]))
        .collect();
    said.join("\n")
}

/// The data addresses of the images a tool handed back.
pub fn images(part: &Value) -> Vec<(String, String)> {
    part["state"]["content"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|c| c["type"] == "file" && text(&c["mime"]).starts_with("image/"))
        .map(|c| (text(&c["uri"]).to_owned(), text(&c["name"]).to_owned()))
        .collect()
}

pub struct Show<'a> {
    /// Keys of what has been opened, or closed where `detail` opens it.
    pub open: &'a HashSet<String>,
    /// 0 folds steps together, 1 shows each, 2 also opens them.
    pub detail: u8,
}

fn many(n: usize, one: &str, more: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { more })
}

fn kind_of(part: &Value) -> (&'static str, &'static str) {
    if part["type"] == "reasoning" {
        return ("thought", "thoughts");
    }
    match text(&part["name"]) {
        "shell" => ("command", "commands"),
        "read" => ("read", "reads"),
        "grep" | "glob" => ("search", "searches"),
        "edit" | "write" | "patch" => ("edit", "edits"),
        "subagent" => ("subagent", "subagents"),
        "question" => ("question", "questions"),
        _ => ("other tool", "other tools"),
    }
}

fn step(rows: &mut Vec<Row>, part: &Value, key: &str, show: &Show) {
    let open = show.open.contains(key) != (show.detail > 1);
    if part["type"] == "reasoning" {
        rows.push(Row {
            kind: "step",
            key: key.into(),
            title: "Thought".into(),
            icon: "bulb",
            open,
            ..Row::default()
        });
        if open {
            rows.push(Row {
                kind: "output",
                key: key.into(),
                text: bounded(text(&part["text"])),
                ..Row::default()
            });
        }
        return;
    }
    let (name, icon, telling) = tool(part);
    let state = &part["state"];
    let status = text(&state["status"]);
    let input = &state["input"];
    let said = output(part);
    if name == "Shell" {
        let command = text(&input["command"]);
        let background = input["background"] == true;
        let shown = if open {
            (bounded(command), bounded(&said))
        } else {
            let out = if background {
                String::new()
            } else {
                tail(&said, 8)
            };
            (head(command, 4), out)
        };
        rows.push(Row {
            kind: "command",
            key: key.into(),
            title: shown.0,
            text: shown.1,
            note: match status {
                "running" | "streaming" => "Running".into(),
                _ if background => "Background".into(),
                _ => String::new(),
            },
            tone: if status == "error" { 2 } else { 0 },
            open,
            ..Row::default()
        });
        return;
    }
    let time = &part["time"];
    let spent = time["completed"]
        .as_u64()
        .zip(time["ran"].as_u64().or_else(|| time["created"].as_u64()))
        .map(|(end, start)| lasted(end.saturating_sub(start)));
    rows.push(Row {
        kind: "step",
        key: key.into(),
        title: name,
        text: telling,
        icon,
        note: match status {
            "running" | "streaming" => "running".into(),
            "error" => "failed".into(),
            _ => spent.unwrap_or_default(),
        },
        tone: if status == "error" { 2 } else { 0 },
        open,
        ..Row::default()
    });
    if !open {
        return;
    }
    for n in 0..images(part).len() {
        rows.push(Row {
            kind: "image",
            key: format!("{key}#{n}"),
            ..Row::default()
        });
    }
    let patches: Vec<&str> = state["metadata"]["files"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|f| f["patch"].as_str())
        .collect();
    if !patches.is_empty() {
        rows.push(Row {
            kind: "diff",
            key: key.into(),
            text: bounded(&patches.join("\n")),
            ..Row::default()
        });
        return;
    }
    let given = match input["code"].as_str() {
        Some(code) => code.to_owned(),
        None => input
            .as_object()
            .into_iter()
            .flatten()
            .map(|(k, v)| match v.as_str() {
                Some(v) => format!("{k}: {v}"),
                None => format!("{k}: {v}"),
            })
            .collect::<Vec<_>>()
            .join("\n"),
    };
    rows.push(Row {
        kind: "output",
        key: key.into(),
        title: bounded(&given),
        text: bounded(&said),
        ..Row::default()
    });
}

fn group(rows: &mut Vec<Row>, parts: &[(&Value, String)], show: &Show) {
    let Some((_, first)) = parts.first() else {
        return;
    };
    let key = format!("group:{first}");
    let open = show.open.contains(&key) != (show.detail > 0);
    let mut counts: Vec<((&str, &str), usize)> = Vec::new();
    for (part, _) in parts {
        let kind = kind_of(part);
        match counts.iter_mut().find(|c| c.0 == kind) {
            Some(c) => c.1 += 1,
            None => counts.push((kind, 1)),
        }
    }
    let words: Vec<String> = counts.iter().map(|((a, b), n)| many(*n, a, b)).collect();
    let bad = parts
        .iter()
        .filter(|(p, _)| p["state"]["status"] == "error")
        .count();
    let last = parts.iter().rev().find(|(p, _)| p["type"] == "tool");
    rows.push(Row {
        kind: "group",
        key,
        title: words.join(", "),
        text: if open {
            String::new()
        } else {
            last.map(|(p, _)| tool(p).2).unwrap_or_default()
        },
        note: if bad > 0 {
            format!("{bad} failed")
        } else {
            String::new()
        },
        icon: last.map_or("bulb", |(p, _)| tool(p).1),
        tone: if bad > 0 { 2 } else { 0 },
        open,
        ..Row::default()
    });
    if open {
        for (part, key) in parts {
            step(rows, part, key, show);
        }
    } else {
        // What is still running is always in view.
        for (part, key) in parts {
            if part["state"]["status"] == "running" {
                step(rows, part, key, show);
            }
        }
    }
}

/// What someone typed, as Markdown, or as it stands if that shows nothing.
fn prompt_parts(source: &str, key: &str) -> Vec<Row> {
    let mut parts = markdown_rows(source, key, true);
    if parts.is_empty() && !source.trim().is_empty() {
        parts.push(Row {
            kind: "code",
            key: key.into(),
            text: source.to_owned(),
            ..Row::default()
        });
    }
    parts
}

/// Markdown as rows, for replies, prompts and side answers alike.
pub fn markdown_rows(source: &str, key: &str, breaks: bool) -> Vec<Row> {
    let mut rows = Vec::new();
    for block in markdown::blocks(source, breaks) {
        rows.push(match block {
            Block::Text {
                markup,
                plain,
                indent,
                mark,
            } => Row {
                kind: "text",
                key: key.into(),
                text: plain,
                markup,
                indent,
                note: mark,
                ..Row::default()
            },
            Block::Heading(text) => Row {
                kind: "heading",
                key: key.into(),
                text,
                ..Row::default()
            },
            Block::Code(text) => Row {
                kind: "code",
                key: key.into(),
                text,
                ..Row::default()
            },
            Block::Table(table) => Row {
                kind: "table",
                key: key.into(),
                text: table
                    .rows
                    .iter()
                    .map(|r| {
                        let cells: Vec<&str> = r.iter().map(|c| c.plain.as_str()).collect();
                        cells.join(" | ")
                    })
                    .collect::<Vec<_>>()
                    .join("\n"),
                table,
                ..Row::default()
            },
        });
    }
    rows
}

fn ended(rows: &mut Vec<Row>, message: &Value, key: String, show: &Show) {
    let meta = &message["metadata"];
    let source = text(&meta["source"]);
    let title = text(&message["description"]);
    let all = text(&message["text"]);
    // The title is also in the opening tag, and may itself hold the end of one.
    let from = match all.find(title) {
        Some(at) if !title.is_empty() => at + title.len(),
        _ => 0,
    };
    let body = all[from..]
        .find(">\n")
        .map_or(all, |at| &all[from + at + 2..]);
    let body = body
        .rsplit_once("</background-result>")
        .map_or(body, |b| b.0)
        .trim();
    let bad = meta["state"] != "completed" || meta["exit"].as_i64().unwrap_or(0) != 0;
    let open = show.open.contains(&key);
    let name = if source == "shell" {
        "Shell"
    } else {
        "Subagent"
    };
    rows.push(Row {
        kind: "ended",
        key: key.clone(),
        title: format!("{name} {}", if bad { "failed" } else { "finished" }),
        text: title.split_whitespace().collect::<Vec<_>>().join(" "),
        note: meta["exit"]
            .as_i64()
            .filter(|&n| n != 0)
            .map(|n| format!("exit {n}"))
            .unwrap_or_default(),
        tone: if bad { 2 } else { 1 },
        open,
        ..Row::default()
    });
    if open {
        rows.push(Row {
            kind: "output",
            key,
            title: if source == "shell" {
                bounded(title)
            } else {
                String::new()
            },
            text: bounded(if body.is_empty() { "(no output)" } else { body }),
            ..Row::default()
        });
    }
}

fn note(rows: &mut Vec<Row>, key: &str, said: String) {
    rows.push(Row {
        kind: "note",
        key: key.into(),
        text: said,
        ..Row::default()
    });
}

/// Every row of a session. `names` turns a model's id into its name.
pub fn rows(session: &Session, show: &Show, names: &dyn Fn(&Value) -> String) -> Vec<Row> {
    rows_from(session, 0, show, names)
}

/// A user message begins a new turn with no pending groups or timing state.
pub fn rows_from(
    session: &Session,
    start: usize,
    show: &Show,
    names: &dyn Fn(&Value) -> String,
) -> Vec<Row> {
    let mut rows = Vec::new();
    // Tools and thoughts since the last words, to be folded together.
    let mut pending: Vec<(&Value, String)> = Vec::new();
    let mut began = 0u64;
    let mut last: Option<&Value> = None;

    macro_rules! foot {
        ($outcome:expr) => {
            if let Some(m) = last.take() {
                let end = m["time"]["completed"].as_u64().unwrap_or(0);
                let mut said = vec![names(&m["model"])];
                if began > 0 && end > began {
                    said.push(lasted(end - began));
                }
                if $outcome == "interrupted" {
                    said.push("stopped".into());
                }
                if $outcome == "failed" {
                    said.push("failed".into());
                }
                let agent = text(&m["agent"]);
                let mut chars = agent.chars();
                let agent = chars
                    .next()
                    .map(|c| c.to_uppercase().collect::<String>() + chars.as_str())
                    .unwrap_or_default();
                rows.push(Row {
                    kind: "foot",
                    key: text(&m["id"]).into(),
                    title: agent,
                    text: said.join(" · "),
                    ..Row::default()
                });
            }
        };
    }

    for message in &session.messages[start..] {
        let id = text(&message["id"]);
        if session.reverted.as_deref().is_some_and(|from| id >= from) {
            break;
        }
        match text(&message["type"]) {
            "user" => {
                group(&mut rows, &std::mem::take(&mut pending), show);
                foot!("");
                began = message["time"]["created"].as_u64().unwrap_or(0);
                let files: Vec<&Value> =
                    message["files"].as_array().into_iter().flatten().collect();
                let other: Vec<&str> = files
                    .iter()
                    .filter(|f| !text(&f["mime"]).starts_with("image/"))
                    .map(|f| text(&f["name"]))
                    .collect();
                rows.push(Row {
                    kind: "prompt",
                    key: id.into(),
                    text: bounded(text(&message["text"])),
                    parts: prompt_parts(&bounded(text(&message["text"])), id),
                    note: other.join(", "),
                    ..Row::default()
                });
                for (n, f) in files.iter().enumerate() {
                    if text(&f["mime"]).starts_with("image/") {
                        rows.push(Row {
                            kind: "image",
                            key: format!("{id}#{n}"),
                            ..Row::default()
                        });
                    }
                }
            }
            "assistant" => {
                last = Some(message);
                for (n, part) in message["content"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .enumerate()
                {
                    let key = format!("{id}:{n}");
                    match text(&part["type"]) {
                        "text" if !text(&part["text"]).trim().is_empty() => {
                            group(&mut rows, &std::mem::take(&mut pending), show);
                            rows.extend(markdown_rows(text(&part["text"]), &key, false));
                        }
                        "tool" => pending.push((part, key)),
                        "reasoning" if !text(&part["text"]).trim().is_empty() => {
                            pending.push((part, key));
                        }
                        _ => {}
                    }
                }
                if let Some(said) = message["error"]["message"].as_str() {
                    group(&mut rows, &std::mem::take(&mut pending), show);
                    note(&mut rows, id, said.into());
                }
            }
            "synthetic" => {
                let source = text(&message["metadata"]["source"]);
                if source == "shell" || source == "subagent" {
                    group(&mut rows, &std::mem::take(&mut pending), show);
                    ended(&mut rows, message, id.into(), show);
                }
            }
            "shell" => {
                group(&mut rows, &std::mem::take(&mut pending), show);
                rows.push(Row {
                    kind: "command",
                    key: id.into(),
                    title: text(&message["command"]).into(),
                    text: tail(text(&message["output"]["output"]), 20),
                    note: if message["status"] == "running" {
                        "Running".into()
                    } else {
                        String::new()
                    },
                    ..Row::default()
                });
            }
            "idle" => {
                group(&mut rows, &std::mem::take(&mut pending), show);
                foot!(text(&message["outcome"]));
            }
            "compaction" => {
                group(&mut rows, &std::mem::take(&mut pending), show);
                note(&mut rows, id, "Context compacted".into());
            }
            "model-switched" => {
                group(&mut rows, &std::mem::take(&mut pending), show);
                note(
                    &mut rows,
                    id,
                    format!("Model changed to {}", names(&message["model"])),
                );
            }
            "agent-switched" => {
                group(&mut rows, &std::mem::take(&mut pending), show);
                note(
                    &mut rows,
                    id,
                    format!("Agent changed to {}", text(&message["agent"])),
                );
            }
            _ => {}
        }
    }
    group(&mut rows, &pending, show);
    if !session.running {
        foot!("");
    }
    if !session.trouble.is_empty() {
        note(&mut rows, "trouble", session.trouble.clone());
    }
    rows
}

/// One file changed by the session's tools.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FileChange {
    pub path: String,
    pub additions: u64,
    pub deletions: u64,
    pub patch: String,
}

/// Every file the session's tools changed, in the order first changed.
pub fn changed_files(session: &Session) -> Vec<FileChange> {
    let mut out: Vec<FileChange> = Vec::new();
    for message in &session.messages {
        let id = text(&message["id"]);
        if session.reverted.as_deref().is_some_and(|from| id >= from) {
            break;
        }
        if message["type"] != "assistant" {
            continue;
        }
        for part in message["content"].as_array().into_iter().flatten() {
            if part["type"] != "tool" || !matches!(text(&part["name"]), "edit" | "write" | "patch")
            {
                continue;
            }
            let state = &part["state"];
            if matches!(text(&state["status"]), "error" | "rejected") {
                continue;
            }
            let meta: Vec<Value> = state["metadata"]["files"]
                .as_array()
                .cloned()
                .unwrap_or_default();
            if !meta.is_empty() {
                for f in meta {
                    let Some(path) = f["file"].as_str() else {
                        continue;
                    };
                    let patch = text(&f["patch"]).to_owned();
                    let additions = f["additions"].as_u64().unwrap_or_else(|| {
                        patch
                            .lines()
                            .filter(|l| l.starts_with('+') && !l.starts_with("+++"))
                            .count() as u64
                    });
                    let deletions = f["deletions"].as_u64().unwrap_or_else(|| {
                        patch
                            .lines()
                            .filter(|l| l.starts_with('-') && !l.starts_with("---"))
                            .count() as u64
                    });
                    add_change(&mut out, path, additions, deletions, &patch);
                }
                continue;
            }
            let input = &state["input"];
            let name = text(&part["name"]);
            let path = input["path"]
                .as_str()
                .or_else(|| input["filePath"].as_str())
                .unwrap_or_default();
            if path.is_empty() {
                continue;
            }
            let patch = match name {
                "write" => {
                    let lines: Vec<&str> = text(&input["content"]).lines().collect();
                    format!(
                        "@@ -0,0 +1,{} @@\n{}",
                        lines.len(),
                        lines
                            .iter()
                            .map(|l| format!("+{l}"))
                            .collect::<Vec<_>>()
                            .join("\n")
                    )
                }
                "edit" => {
                    let old = text(&input["oldString"]);
                    let new = text(&input["newString"]);
                    format!(
                        "@@\n{}",
                        [
                            old.lines()
                                .map(|l| format!("-{l}"))
                                .collect::<Vec<_>>()
                                .join("\n"),
                            new.lines()
                                .map(|l| format!("+{l}"))
                                .collect::<Vec<_>>()
                                .join("\n")
                        ]
                        .join("\n")
                    )
                }
                _ => String::new(),
            };
            let additions = patch
                .lines()
                .filter(|l| l.starts_with('+') && !l.starts_with("+++"))
                .count() as u64;
            let deletions = patch
                .lines()
                .filter(|l| l.starts_with('-') && !l.starts_with("---"))
                .count() as u64;
            add_change(&mut out, path, additions, deletions, &patch);
        }
    }
    out
}

fn add_change(out: &mut Vec<FileChange>, path: &str, additions: u64, deletions: u64, patch: &str) {
    match out.iter_mut().find(|c| c.path == path) {
        Some(have) => {
            have.additions += additions;
            have.deletions += deletions;
            if !patch.is_empty() {
                if !have.patch.is_empty() {
                    have.patch.push('\n');
                }
                have.patch.push_str(patch);
            }
        }
        None => out.push(FileChange {
            path: path.to_owned(),
            additions,
            deletions,
            patch: patch.to_owned(),
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn session() -> Session {
        let mut s = Session::new("ses_1");
        s.messages = vec![
            json!({"id": "u", "type": "user", "text": "go", "time": {"created": 1000}}),
            json!({"id": "a", "type": "assistant", "agent": "build", "model": {"id": "m"}, "time": {"completed": 3000}, "content": [
                {"type": "text", "text": "I will look."},
                {"type": "tool", "id": "1", "name": "shell", "state": {"status": "completed", "input": {"command": "set -e\nls"}, "content": [{"type": "text", "text": "a\nb"}]}},
                {"type": "tool", "id": "2", "name": "read", "state": {"status": "completed", "input": {"path": "/x.png"}, "content": [{"type": "file", "mime": "image/png", "uri": "data:image/png;base64,AA", "name": "x.png"}]}},
            ]}),
            json!({"id": "s", "type": "synthetic", "description": "sleep 1 > x", "text": "<background-result kind=\"shell\" command=\"sleep 1 > x\">\nall done\n</background-result>", "metadata": {"source": "shell", "state": "completed", "exit": 0}}),
            json!({"id": "i", "type": "idle", "outcome": "succeeded"}),
        ];
        s
    }

    fn drawn(open: &[&str]) -> Vec<Row> {
        let open = open.iter().map(|s| s.to_string()).collect();
        rows(
            &session(),
            &Show {
                open: &open,
                detail: 0,
            },
            &|_| "Model".into(),
        )
    }

    fn kinds(rows: &[Row]) -> Vec<&str> {
        rows.iter().map(|r| r.kind).collect()
    }

    #[test]
    fn streaming_tail_matches_full_render() {
        let mut s = session();
        let start = s.messages.len();
        s.messages.extend([json!({"type":"user","id":"u2","text":"more"}),json!({"type":"assistant","id":"a2","content":[{"type":"text","text":"Some **new** words"}]})]);
        s.running = true;
        let show = Show {
            open: &Default::default(),
            detail: 0,
        };
        let mut incremental = drawn(&[]);
        incremental.extend(rows_from(&s, start, &show, &|_| "Model".into()));
        assert_eq!(incremental, rows(&s, &show, &|_| "Model".into()));
    }
    #[test]
    fn work_is_folded_and_images_stay_hidden() {
        let all = drawn(&[]);
        assert_eq!(kinds(&all), ["prompt", "text", "group", "ended", "foot"]);
        assert_eq!(all[2].title, "1 command, 1 read");
        assert_eq!(all[4].text, "Model · 2.0s");
    }

    #[test]
    fn an_image_shows_only_when_its_read_is_open() {
        assert_eq!(
            kinds(&drawn(&["group:a:1"])),
            [
                "prompt", "text", "group", "command", "step", "ended", "foot"
            ]
        );
        let all = drawn(&["group:a:1", "a:2"]);
        assert!(kinds(&all).contains(&"image"));
    }

    #[test]
    fn every_step_can_be_shown_and_one_closed_again() {
        let closed = ["a:1".to_string()].into_iter().collect();
        let show = Show {
            open: &closed,
            detail: 2,
        };
        let all = rows(&session(), &show, &|_| "Model".into());
        assert!(kinds(&all).contains(&"image"));
        assert!(!all.iter().find(|r| r.key == "a:1").unwrap().open);
    }

    #[test]
    fn a_finished_shell_opens_to_its_output() {
        let all = drawn(&["s"]);
        let shown = all.iter().find(|r| r.kind == "output").unwrap();
        assert_eq!(
            (shown.title.as_str(), shown.text.as_str()),
            ("sleep 1 > x", "all done")
        );
    }

    #[test]
    fn changed_files_combine_repeated_edits_and_skip_failures() {
        let mut s = Session::new("ses_1");
        s.messages = vec![json!({"id": "a", "type": "assistant", "content": [
            {"type": "tool", "name": "edit", "state": {"status": "completed", "input": {"path": "/p/a.rs", "oldString": "one", "newString": "two\nthree"}}},
            {"type": "tool", "name": "edit", "state": {"status": "error", "input": {"path": "/p/bad.rs"}}},
            {"type": "tool", "name": "write", "state": {"status": "completed", "input": {"path": "/p/new.rs", "content": "hi\nyo"}}},
            {"type": "tool", "name": "edit", "state": {"status": "completed", "metadata": {"files": [{"file": "/p/a.rs", "patch": "@@\n-x\n+y", "additions": 1, "deletions": 1}]}}},
        ]})];
        let all = changed_files(&s);
        assert_eq!(all.len(), 2);
        assert_eq!(all[0].path, "/p/a.rs");
        assert_eq!((all[0].additions, all[0].deletions), (3, 2));
        assert_eq!(all[1].path, "/p/new.rs");
        assert_eq!(all[1].additions, 2);
    }
}
