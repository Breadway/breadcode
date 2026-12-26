//! What agents are waiting on: permissions and questions, of every session.

use std::collections::HashMap;

use serde_json::Value;

#[derive(Default, Debug)]
pub struct Asks {
    pub permissions: Vec<Value>,
    pub forms: Vec<Value>,
    /// Which session started which, so that a subagent's requests are shown in
    /// the session it works for.
    parents: HashMap<String, String>,
}

fn id(value: &Value) -> &str {
    value["id"].as_str().unwrap_or_default()
}

fn add(list: &mut Vec<Value>, one: &Value) {
    if !list.iter().any(|have| id(have) == id(one)) {
        list.push(one.clone());
    }
}

impl Asks {
    pub fn parent(&mut self, child: &str, parent: &str) {
        self.parents.insert(child.into(), parent.into());
    }

    /// The session a person sees this one under.
    pub fn root<'a>(&'a self, mut session: &'a str) -> &'a str {
        for _ in 0..16 {
            match self.parents.get(session) {
                Some(above) => session = above,
                None => break,
            }
        }
        session
    }

    /// What the server says is waiting, added to what has been heard.
    pub fn load(&mut self, permissions: &[Value], forms: &[Value]) {
        permissions
            .iter()
            .for_each(|p| add(&mut self.permissions, p));
        forms.iter().for_each(|f| add(&mut self.forms, f));
    }

    /// Returns true if something changed.
    pub fn apply(&mut self, event: &Value) -> bool {
        let data = &event["data"];
        match event["type"].as_str().unwrap_or_default() {
            "session.created" => {
                if let (Some(child), Some(parent)) =
                    (data["sessionID"].as_str(), data["parentID"].as_str())
                {
                    self.parent(child, parent);
                }
                false
            }
            "permission.asked" => {
                add(&mut self.permissions, data);
                true
            }
            "permission.replied" => self.answered(data["requestID"].as_str().unwrap_or_default()),
            "form.created" => {
                add(&mut self.forms, &data["form"]);
                true
            }
            "form.replied" | "form.cancelled" => self.answered(id(data)),
            "session.execution.succeeded"
            | "session.execution.failed"
            | "session.execution.interrupted" => {
                let session = data["sessionID"].as_str().unwrap_or_default();
                let before = self.permissions.len() + self.forms.len();
                self.permissions.retain(|p| p["sessionID"] != session);
                self.forms.retain(|f| f["sessionID"] != session);
                before != self.permissions.len() + self.forms.len()
            }
            _ => false,
        }
    }

    pub fn answered(&mut self, request: &str) -> bool {
        let before = self.permissions.len() + self.forms.len();
        self.permissions.retain(|p| id(p) != request);
        self.forms.retain(|f| id(f) != request);
        before != self.permissions.len() + self.forms.len()
    }

    fn of<'a>(&'a self, list: &'a [Value], session: &str) -> Option<&'a Value> {
        list.iter()
            .find(|a| self.root(a["sessionID"].as_str().unwrap_or_default()) == session)
    }

    pub fn permission(&self, session: &str) -> Option<&Value> {
        self.of(&self.permissions, session)
    }

    pub fn form(&self, session: &str) -> Option<&Value> {
        self.of(&self.forms, session)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_subagents_request_shows_in_the_session_it_works_for() {
        let mut asks = Asks::default();
        asks.apply(&json!({"type": "session.created", "data": {"sessionID": "ses_child", "parentID": "ses_top"}}));
        let asked =
            json!({"type": "permission.asked", "data": {"id": "per_1", "sessionID": "ses_child"}});
        assert!(asks.apply(&asked));
        asks.apply(&asked);
        assert_eq!(asks.permissions.len(), 1);
        assert_eq!(asks.permission("ses_top").unwrap()["id"], "per_1");
        assert!(asks.apply(&json!({"type": "permission.replied", "data": {"requestID": "per_1"}})));
        assert!(asks.permission("ses_top").is_none());
    }

    #[test]
    fn requests_go_when_their_session_stops() {
        let mut asks = Asks::default();
        asks.load(&[], &[json!({"id": "frm_1", "sessionID": "ses_1"})]);
        assert!(asks.apply(
            &json!({"type": "session.execution.interrupted", "data": {"sessionID": "ses_1"}})
        ));
        assert!(asks.forms.is_empty());
    }
}
