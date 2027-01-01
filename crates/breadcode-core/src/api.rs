//! The OpenCode server: how to find it, ask it things and hear its events.

use std::{
    env, fs,
    io::{BufRead, BufReader},
    path::PathBuf,
    process::Command,
    time::Duration,
};

use base64::{Engine, prelude::BASE64_STANDARD};
use serde_json::{Value, json};

/// A session's images are sent whole, so answers can be large.
const MOST: u64 = 256 * 1024 * 1024;

#[derive(Clone)]
pub struct Server {
    url: String,
    auth: String,
    agent: ureq::Agent,
}

#[derive(Debug)]
pub struct Error(pub String);

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Error {}

pub type Result<T> = std::result::Result<T, Error>;

fn failed(e: impl std::fmt::Display) -> Error {
    Error(e.to_string())
}

fn state_file() -> Option<PathBuf> {
    let base = env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| Some(PathBuf::from(env::var_os("HOME")?).join(".local/state")))?;
    Some(base.join("opencode/service.json"))
}

impl Server {
    pub fn new(url: &str, password: &str) -> Self {
        let config = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .timeout_global(Some(Duration::from_secs(120)))
            .timeout_per_read(Some(Duration::from_secs(60)))
            .timeout_connect(Some(Duration::from_secs(5)))
            .build();
        Self {
            // A server that listens everywhere is still reached here.
            url: url
                .trim_end_matches('/')
                .replace("//0.0.0.0", "//127.0.0.1"),
            auth: format!(
                "Basic {}",
                BASE64_STANDARD.encode(format!("opencode:{password}"))
            ),
            agent: config.into(),
        }
    }

    /// The server OpenCode's own clients use. The password stays in memory.
    pub fn find() -> Result<Self> {
        if let Ok(url) = env::var("BREADCODE_URL") {
            let password = env::var("BREADCODE_PASSWORD").unwrap_or_default();
            return Ok(Self::new(&url, &password));
        }
        let read = || -> Option<Self> {
            let all: Value = serde_json::from_slice(&fs::read(state_file()?).ok()?).ok()?;
            Some(Self::new(all["url"].as_str()?, all["password"].as_str()?))
        };
        if let Some(server) = read().filter(Self::alive) {
            return Ok(server);
        }
        let status = Command::new("timeout")
            .args(["-k", "2s", "20s", "opencode", "service", "start"])
            .output()
            .map_err(|e| Error(format!("could not start OpenCode: {e}")))?;
        if !status.status.success() && !read().is_some_and(|s| s.alive()) {
            return Err(Error(format!("OpenCode startup failed: {}", status.status)));
        }
        read()
            .filter(Self::alive)
            .ok_or_else(|| Error("the OpenCode server is not answering".into()))
    }

    pub fn alive(&self) -> bool {
        self.get("/api/info").is_ok()
    }

    fn answer(
        response: std::result::Result<ureq::http::Response<ureq::Body>, ureq::Error>,
    ) -> Result<Value> {
        let response = response.map_err(failed)?;
        let status = response.status();
        let text = response
            .into_body()
            .into_with_config()
            .limit(MOST)
            .read_to_string()
            .map_err(failed)?;
        let value: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
        if status.is_success() {
            return Ok(value);
        }
        let said = value["message"].as_str().filter(|m| !m.is_empty());
        Err(Error(
            said.map_or_else(|| status.to_string(), str::to_owned),
        ))
    }

    pub fn get(&self, path: &str) -> Result<Value> {
        let request = self.agent.get(format!("{}{path}", self.url));
        Self::answer(request.header("authorization", &self.auth).call())
    }

    /// The `data` of an answer, which most answers are wrapped in.
    pub fn data(&self, path: &str) -> Result<Value> {
        let mut value = self.get(path)?;
        Ok(match value.get_mut("data") {
            Some(data) => data.take(),
            None => value,
        })
    }

    pub fn post(&self, path: &str, body: &Value) -> Result<Value> {
        let request = self.agent.post(format!("{}{path}", self.url));
        let request = request
            .header("authorization", &self.auth)
            .header("content-type", "application/json");
        Self::answer(request.send(body.to_string()))
    }

    pub fn patch(&self, path: &str, body: &Value) -> Result<Value> {
        let request = self.agent.patch(format!("{}{path}", self.url));
        let request = request
            .header("authorization", &self.auth)
            .header("content-type", "application/json");
        Self::answer(request.send(body.to_string()))
    }

    pub fn delete(&self, path: &str) -> Result<Value> {
        let request = self.agent.delete(format!("{}{path}", self.url));
        Self::answer(request.header("authorization", &self.auth).call())
    }

    /// Ask a plugin. Its answer is under `output`.
    pub fn rpc(&self, plugin: &str, method: &str, input: Value) -> Result<Value> {
        let mut value = self.post(
            &format!("/api/rpc/{plugin}/{method}"),
            &json!({ "input": input }),
        )?;
        Ok(value["output"].take())
    }

    /// Hand over every event until the stream ends or `hear` returns false.
    pub fn events(&self, mut hear: impl FnMut(Value) -> bool) -> Result<()> {
        let request = self.agent.get(format!("{}/api/event", self.url));
        // The event stream is long lived. Bound idle reads, not its lifetime.
        let response = request
            .config()
            .timeout_global(None)
            .timeout_recv_response(Some(Duration::from_secs(15)))
            .build()
            .header("authorization", &self.auth)
            .call()
            .map_err(failed)?;
        if !response.status().is_success() {
            return Err(Error(response.status().to_string()));
        }
        for line in BufReader::new(response.into_body().into_reader()).lines() {
            let line = line.map_err(failed)?;
            let Some(data) = line.strip_prefix("data:") else {
                continue;
            };
            if let Ok(event) = serde_json::from_str(data.trim_start())
                && !hear(event)
            {
                break;
            }
        }
        Ok(())
    }
}

/// A value for use in a query.
pub fn escape(text: &str) -> String {
    let mut out = String::new();
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~/".contains(&b) {
            out.push(b.into());
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Which folder a question is about.
pub fn at(directory: &str) -> String {
    format!("location%5Bdirectory%5D={}", escape(directory))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn queries_are_escaped() {
        assert_eq!(at("/a b&c"), "location%5Bdirectory%5D=/a%20b%26c");
    }

    #[test]
    fn a_server_on_every_address_is_reached_here() {
        assert_eq!(
            Server::new("http://0.0.0.0:1/", "x").url,
            "http://127.0.0.1:1"
        );
    }
}
