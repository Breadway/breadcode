//! One session as it is on the server, kept up to date by its events.

use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};

/// Messages in the server's own shape.
#[derive(Default, Debug)]
pub struct Session {
    pub id: String,
    pub messages: Vec<Value>,
    // Delivered prompts and replies seen on the stream but not yet in a snapshot.
    pending: HashSet<String>,
    /// Prompts sent while working, not yet taken up.
    pub queued: Vec<(String, String)>,
    pub running: bool,
    /// Turns that have ended well while being watched.
    pub wins: u32,
    /// Messages from this one on have been undone.
    pub reverted: Option<String>,
    /// Why the last turn did not end well, or why it is being tried again.
    pub trouble: String,
}

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Change {
    Nothing,
    Updated,
    /// The events are not enough: ask the server for the session again.
    Reload,
}

fn text(value: &Value) -> &str {
    value.as_str().unwrap_or_default()
}

impl Session {
    pub fn new(id: &str) -> Self {
        Self {
            id: id.into(),
            ..Self::default()
        }
    }

    /// The assistant message an event is about, made if it is new.
    fn assistant(&mut self, data: &Value) -> Option<&mut Value> {
        let id = data["assistantMessageID"].as_str()?;
        let found = self.messages.iter().rposition(|m| m["id"] == id);
        let index = found.unwrap_or_else(|| {
            self.pending.insert(id.to_owned());
            self.messages
                .push(json!({"id": id, "type": "assistant", "time": {}, "content": []}));
            self.messages.len() - 1
        });
        self.messages.get_mut(index)
    }

    /// The part of this kind with this number among those of its kind.
    fn part<'a>(message: &'a mut Value, kind: &str, ordinal: u64) -> Option<&'a mut Value> {
        let content = message["content"].as_array_mut()?;
        let have = content.iter().filter(|p| p["type"] == kind).count() as u64;
        // Tolerate gaps after reconnect, but never allocate an arbitrary ordinal.
        if ordinal > have + 64 || ordinal >= 4096 {
            return None;
        }
        for _ in have..=ordinal {
            content.push(json!({"type": kind, "text": ""}));
        }
        content
            .iter_mut()
            .filter(|p| p["type"] == kind)
            .nth(ordinal as usize)
    }

    fn tool<'a>(message: &'a mut Value, id: &str) -> Option<&'a mut Value> {
        let content = message["content"].as_array_mut()?;
        let found = content
            .iter()
            .position(|p| p["type"] == "tool" && p["id"] == id);
        let index = found.unwrap_or_else(|| {
            content.push(json!({"type": "tool", "id": id, "name": "", "state": {"status": "streaming", "input": {}}, "time": {}}));
            content.len() - 1
        });
        content.get_mut(index)
    }

    /// A background result can have an older ID than the reply it follows.
    /// Match by identity, never sort the transcript or compare reply text.
    pub fn load(&mut self, messages: Vec<Value>) {
        self.load_page(messages, false);
    }

    /// Return whether an older, already loaded prefix was retained.
    pub fn load_page(&mut self, mut page: Vec<Value>, has_older: bool) -> bool {
        let mut seen = HashSet::new();
        page.retain(|m| m["id"].as_str().is_none_or(|id| seen.insert(id.to_owned())));
        let old = std::mem::take(&mut self.messages);
        let known: HashMap<_, _> = old
            .iter()
            .filter_map(|m| Some((m["id"].as_str()?, m)))
            .collect();
        for m in &mut page {
            if m["type"] == "assistant"
                && let Some(previous) = known.get(text(&m["id"]))
            {
                keep_heard(previous, m);
            }
        }
        let start = if has_older {
            old.iter()
                .position(|m| seen.contains(text(&m["id"])))
                // Disjoint pages have an unknown gap. Start over at the new cursor.
                .unwrap_or(0)
        } else {
            0
        };
        self.pending.retain(|id| !seen.contains(id));
        let mut tail = Vec::new();
        for (n, m) in old.into_iter().enumerate() {
            let id = text(&m["id"]);
            if !seen.insert(id.to_owned()) {
                continue;
            }
            if self.pending.contains(id) {
                tail.push(m);
            } else if n < start {
                self.messages.push(m);
            }
        }
        let retained = !self.messages.is_empty();
        self.messages.extend(page);
        self.messages.extend(tail);
        retained
    }

    pub fn prepend(&mut self, mut page: Vec<Value>) {
        let mut seen: HashSet<_> = self
            .messages
            .iter()
            .filter_map(|m| m["id"].as_str().map(str::to_owned))
            .collect();
        page.retain(|m| m["id"].as_str().is_none_or(|id| seen.insert(id.to_owned())));
        page.append(&mut self.messages);
        self.messages = page;
    }

    pub fn restore_inbox(&mut self, items: &Value) {
        let Some(items) = items.as_array() else {
            return;
        };
        let mut queued = Vec::new();
        for item in items.iter().filter(|i| i["type"] == "user") {
            let Some(id) = item["id"].as_str().or_else(|| item["inboxID"].as_str()) else {
                return;
            };
            queued.push((id.to_owned(), text(&item["payload"]["text"]).to_owned()));
        }
        self.queued = queued;
    }

    /// Apply an event of this session.
    pub fn apply(&mut self, event: &Value) -> Change {
        let kind = text(&event["type"]);
        let data = &event["data"];
        let at = event["created"].clone();
        let ordinal = data["ordinal"].as_u64().unwrap_or(0);
        match kind {
            "session.execution.started" => {
                self.running = true;
                self.trouble.clear();
            }
            "session.execution.succeeded"
            | "session.execution.failed"
            | "session.execution.interrupted" => {
                self.running = false;
                if kind.ends_with("succeeded") {
                    self.wins += 1;
                }
                if kind.ends_with("failed") {
                    self.trouble = text(&data["error"]["message"]).into();
                }
                // Whatever was missed or only partly heard is put right now.
                return Change::Reload;
            }
            "session.text.started" | "session.reasoning.started" => {
                let part = kind.split('.').nth(1).unwrap_or_default().to_owned();
                if let Some(m) = self.assistant(data) {
                    Self::part(m, &part, ordinal);
                }
            }
            "session.text.delta" | "session.reasoning.delta" => {
                let part = kind.split('.').nth(1).unwrap_or_default().to_owned();
                if let Some(p) = self
                    .assistant(data)
                    .and_then(|m| Self::part(m, &part, ordinal))
                {
                    let delta = text(&data["delta"]);
                    if let Value::String(whole) = &mut p["text"] {
                        whole.push_str(delta);
                    } else {
                        p["text"] = delta.into();
                    }
                }
            }
            "session.text.ended" | "session.reasoning.ended" => {
                let part = kind.split('.').nth(1).unwrap_or_default().to_owned();
                if let Some(p) = self
                    .assistant(data)
                    .and_then(|m| Self::part(m, &part, ordinal))
                {
                    p["text"] = data["text"].clone();
                }
            }
            "session.tool.input.started"
            | "session.tool.called"
            | "session.tool.progress"
            | "session.tool.success"
            | "session.tool.failed" => {
                let id = text(&data["id"]).to_owned();
                let Some(t) = self.assistant(data).and_then(|m| Self::tool(m, &id)) else {
                    return Change::Nothing;
                };
                match kind {
                    "session.tool.input.started" => t["name"] = data["name"].clone(),
                    "session.tool.called" => {
                        t["state"]["status"] = "running".into();
                        t["state"]["input"] = data["input"].clone();
                        t["time"]["ran"] = at;
                    }
                    "session.tool.progress" => t["state"]["metadata"] = data["metadata"].clone(),
                    _ => {
                        let good = kind.ends_with("success");
                        t["state"]["status"] = if good { "completed" } else { "error" }.into();
                        t["state"]["content"] = data["content"].clone();
                        t["state"]["metadata"] = data["metadata"].clone();
                        if !good {
                            t["state"]["error"] = data["error"].clone();
                        }
                        t["time"]["completed"] = at;
                    }
                }
            }
            "session.step.started" => {
                if let Some(m) = self.assistant(data) {
                    m["agent"] = data["agent"].clone();
                    m["model"] = data["model"].clone();
                    m["time"]["created"] = data["started"].clone();
                }
            }
            "session.step.ended" | "session.step.failed" => {
                if let Some(m) = self.assistant(data) {
                    m["time"]["completed"] = at;
                    m["tokens"] = data["tokens"].clone();
                    if kind.ends_with("failed") {
                        m["error"] = data["error"].clone();
                    }
                }
            }
            "session.retry.scheduled" => {
                self.trouble = format!("Trying again: {}", text(&data["error"]["message"]));
            }
            "session.inbox.enqueued" => {
                let item = &data["item"];
                if item["type"] != "user" {
                    return Change::Nothing;
                }
                self.queued.retain(|q| q.0 != text(&data["inboxID"]));
                self.queued.push((
                    text(&data["inboxID"]).into(),
                    text(&item["payload"]["text"]).into(),
                ));
            }
            "session.inbox.delivered" | "session.inbox.cancelled" => {
                let id = text(&data["inboxID"]);
                let found = self.queued.iter().position(|q| q.0 == id);
                if kind.ends_with("delivered") {
                    let said = found.map(|i| self.queued.remove(i).1);
                    if let Some(said) = said
                        && !self.messages.iter().any(|m| m["id"] == id)
                    {
                        self.pending.insert(id.to_owned());
                        self.messages
                            .push(json!({"id": id, "type": "user", "text": said, "time": {"created": at}}));
                        return Change::Updated;
                    }
                    // Something else was taken up, which only the server can show.
                    return Change::Reload;
                }
                if let Some(i) = found {
                    self.queued.remove(i);
                }
            }
            "session.synthetic"
            | "session.compaction.ended"
            | "session.compaction.started"
            | "session.compaction.failed"
            | "session.shell.started"
            | "session.shell.ended"
            | "session.model.selected"
            | "session.agent.selected"
            | "session.revert.staged"
            | "session.revert.cleared"
            | "session.revert.committed"
            | "session.skill.activated" => {
                return Change::Reload;
            }
            _ => return Change::Nothing,
        }
        Change::Updated
    }

    /// Tokens in the context at the last step that said.
    pub fn context(&self) -> u64 {
        let last = self
            .messages
            .iter()
            .rev()
            .find(|m| m["tokens"]["input"].is_number());
        let Some(t) = last.map(|m| &m["tokens"]) else {
            return 0;
        };
        let n = |v: &Value| v.as_u64().unwrap_or(0);
        n(&t["input"]) + n(&t["output"]) + n(&t["reasoning"]) + n(&t["cache"]["read"])
    }
}

fn keep_heard(old: &Value, new: &mut Value) {
    let Some(had) = old["content"].as_array() else {
        return;
    };
    let Some(content) = new["content"].as_array_mut() else {
        return;
    };
    // A tool that was heard to end has not started again.
    for had in had.iter().filter(|p| p["type"] == "tool") {
        let done = |p: &Value| matches!(text(&p["state"]["status"]), "completed" | "error");
        if !done(had) {
            continue;
        }
        match content
            .iter_mut()
            .find(|p| p["type"] == "tool" && p["id"] == had["id"])
        {
            Some(new) if !done(new) => *new = had.clone(),
            None => content.push(had.clone()),
            _ => {}
        }
    }
    for kind in ["text", "reasoning"] {
        for (n, part) in had.iter().filter(|p| p["type"] == kind).enumerate() {
            let heard = text(&part["text"]);
            match content.iter_mut().filter(|p| p["type"] == kind).nth(n) {
                Some(new) => {
                    let now = text(&new["text"]);
                    if heard.len() > now.len() && heard.starts_with(now) {
                        new["text"] = heard.into();
                    }
                }
                None => content.push(part.clone()),
            }
        }
    }
}

/// Which session an event is about, if it is about one.
pub fn about(event: &Value) -> Option<&str> {
    let data = &event["data"];
    data["sessionID"]
        .as_str()
        .or_else(|| data["form"]["sessionID"].as_str())
        .or_else(|| data["info"]["sessionID"].as_str())
}

#[cfg(test)]
mod tests {
    #[test]
    fn disjoint_refresh_resets_history_and_accepts_missing_page() {
        let mut s = Session::new("s");
        s.load(vec![json!({"id":"a"})]);
        assert!(!s.load_page(vec![json!({"id":"c"})], true));
        s.prepend(vec![json!({"id":"a"}), json!({"id":"b"})]);
        assert_eq!(
            s.messages.iter().map(|m| &m["id"]).collect::<Vec<_>>(),
            ["a", "b", "c"]
        );
    }

    #[test]
    fn reconnect_replaces_stale_queue_and_tolerates_replayed_events() {
        let mut s = Session::new("s");
        s.queued.push(("old".into(), "gone".into()));
        let item = json!({"type":"user","id":"new","payload":{"text":"hello"}});
        s.restore_inbox(&json!([item, {"type":"system"}]));
        assert_eq!(s.queued, [("new".into(), "hello".into())]);
        s.apply(&json!({"type":"session.inbox.enqueued","data":{"inboxID":"new","item":item}}));
        assert_eq!(s.queued.len(), 1);
        s.restore_inbox(&json!([]));
        assert!(s.queued.is_empty());
    }
    use super::*;

    fn event(kind: &str, data: Value) -> Value {
        json!({"type": kind, "created": 5, "data": data})
    }

    fn run(session: &mut Session, events: &[(&str, Value)]) {
        for (kind, data) in events {
            session.apply(&event(kind, data.clone()));
        }
    }

    #[test]
    fn deltas_build_text_and_the_end_replaces_them() {
        let mut s = Session::new("ses_1");
        let m = |extra: Value| {
            let mut all = json!({"assistantMessageID": "msg_a", "ordinal": 0});
            all.as_object_mut()
                .unwrap()
                .extend(extra.as_object().unwrap().clone());
            all
        };
        run(
            &mut s,
            &[
                ("session.text.started", m(json!({}))),
                ("session.text.delta", m(json!({"delta": "Hel"}))),
                ("session.text.delta", m(json!({"delta": "lo"}))),
            ],
        );
        assert_eq!(s.messages[0]["content"][0]["text"], "Hello");
        run(
            &mut s,
            &[("session.text.ended", m(json!({"text": "Hello!"})))],
        );
        assert_eq!(s.messages[0]["content"][0]["text"], "Hello!");
        assert_eq!(s.messages.len(), 1);
    }

    #[test]
    fn a_delta_heard_without_its_start_is_not_lost() {
        let mut s = Session::new("ses_1");
        run(
            &mut s,
            &[(
                "session.text.delta",
                json!({"assistantMessageID": "m", "ordinal": 1, "delta": "x"}),
            )],
        );
        assert_eq!(s.messages[0]["content"][1]["text"], "x");
    }

    #[test]
    fn a_tool_goes_from_called_to_done() {
        let mut s = Session::new("ses_1");
        let d = |extra: Value| {
            let mut all = json!({"assistantMessageID": "m", "id": "call_1"});
            all.as_object_mut()
                .unwrap()
                .extend(extra.as_object().unwrap().clone());
            all
        };
        run(
            &mut s,
            &[
                ("session.tool.input.started", d(json!({"name": "shell"}))),
                (
                    "session.tool.called",
                    d(json!({"input": {"command": "ls"}})),
                ),
            ],
        );
        assert_eq!(s.messages[0]["content"][0]["state"]["status"], "running");
        run(
            &mut s,
            &[(
                "session.tool.success",
                d(json!({"content": [{"type": "text", "text": "a"}]})),
            )],
        );
        assert_eq!(s.messages[0]["content"][0]["state"]["status"], "completed");
        assert_eq!(s.messages[0]["content"].as_array().unwrap().len(), 1);
    }

    #[test]
    fn completed_tool_survives_missing_part_and_bad_ordinal() {
        let old = json!({"content":[{"type":"tool","id":"one","state":{"status":"completed"}}]});
        let mut new = json!({"content":[]});
        keep_heard(&old, &mut new);
        assert!(Session::part(&mut new, "text", u64::MAX).is_none());
        assert_eq!(old, new);
    }
    #[test]
    fn late_background_result_does_not_replay_the_preceding_reply() {
        let mut s = Session::new("s");
        let reply = json!({"id":"m3","type":"assistant","content":[{"type":"text","text":"Same"}]});

        let page = vec![
            reply.clone(),
            json!({"id":"m2","type":"idle"}),
            json!({"id":"m1","type":"synthetic"}),
        ];
        s.messages = vec![reply];
        s.apply(&event(
            "session.text.delta",
            json!({"assistantMessageID":"m4","delta":"Same"}),
        ));
        let later = s.messages[1].clone();
        for _ in 0..3 {
            s.load(page.clone());
            assert_eq!(s.messages.len(), 4);
            assert_eq!(s.messages[..3], page);
            assert_eq!(s.messages[3], later);
        }
    }

    #[test]
    fn overlapping_pages_keep_server_order_and_the_live_copy() {
        let mut s = Session::new("s");
        let old = json!({"id":"z","type":"user"});
        let reply = json!({"id":"a","type":"assistant","content":[{"type":"text","text":"hello"}]});
        s.messages = vec![old.clone(), reply.clone()];
        assert!(s.load_page(vec![reply.clone(), reply.clone()], true));
        s.prepend(vec![
            old.clone(),
            json!({"id":"a","type":"assistant","content":[]}),
        ]);
        assert_eq!(s.messages, [old, reply]);
    }
    #[test]
    fn a_copy_that_is_behind_takes_nothing_back() {
        let mut s = Session::new("ses_1");
        run(
            &mut s,
            &[(
                "session.text.delta",
                json!({"assistantMessageID": "m", "ordinal": 0, "delta": "Hello"}),
            )],
        );
        s.load(vec![json!({"id": "m", "type": "assistant", "content": []})]);
        assert_eq!(s.messages[0]["content"][0]["text"], "Hello");
        s.load(vec![json!({"id": "m", "type": "assistant", "content": [{"type": "text", "text": "Hello there"}]})]);
        assert_eq!(s.messages[0]["content"][0]["text"], "Hello there");
        s.load(Vec::new());
        assert!(s.messages.is_empty());
    }

    #[test]
    fn the_end_of_a_turn_asks_for_the_session_again() {
        let mut s = Session::new("ses_1");
        assert_eq!(
            s.apply(&event("session.execution.started", json!({}))),
            Change::Updated
        );
        assert!(s.running);
        assert_eq!(
            s.apply(&event("session.execution.succeeded", json!({}))),
            Change::Reload
        );
        assert!(!s.running);
    }

    #[test]
    fn empty_initial_snapshot_cannot_erase_first_delivery() {
        let mut s = Session::new("s");
        s.queued.push(("first".into(), "hello".into()));
        s.apply(&event(
            "session.inbox.delivered",
            json!({"inboxID":"first"}),
        ));
        s.load(vec![]);
        assert_eq!(s.messages[0]["text"], "hello");
        s.load(vec![json!({"id":"first","type":"user","text":"hello"})]);
        s.load(vec![]);
        assert!(s.messages.is_empty());
    }

    #[test]
    fn stale_refresh_between_delivery_and_reply_keeps_the_prompt() {
        let mut s = Session::new("s");
        let prior = json!({"type":"assistant","id":"m3","content":[]});
        s.load(vec![prior.clone()]);
        run(
            &mut s,
            &[
                (
                    "session.inbox.enqueued",
                    json!({"inboxID":"m1","item":{"type":"user","payload":{"text":"resume"}}}),
                ),
                ("session.inbox.delivered", json!({"inboxID":"m1"})),
                (
                    "session.text.delta",
                    json!({"assistantMessageID":"m4","delta":"Checking"}),
                ),
            ],
        );
        s.load_page(vec![prior.clone()], true);
        assert_eq!(s.messages[1]["text"], "resume");
        assert_eq!(s.messages[2]["content"][0]["text"], "Checking");
        let canonical =
            json!({"type":"user","id":"m1","text":"resume","files":[{"name":"image.png"}]});
        s.load(vec![prior, canonical.clone()]);
        assert_eq!(s.messages.len(), 3);
        assert_eq!(s.messages[1], canonical);
    }

    #[test]
    fn a_queued_prompt_becomes_a_message() {
        let mut s = Session::new("ses_1");
        run(
            &mut s,
            &[(
                "session.inbox.enqueued",
                json!({"inboxID": "msg_q", "item": {"type": "user", "payload": {"text": "next"}}}),
            )],
        );
        assert_eq!(s.queued.len(), 1);
        run(
            &mut s,
            &[("session.inbox.delivered", json!({"inboxID": "msg_q"}))],
        );
        assert!(s.queued.is_empty());
        assert_eq!(s.messages[0]["text"], "next");
    }
}
