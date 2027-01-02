//! What the window shows, and what is done about what is pressed in it.
//!
//! Everything lives on the window's thread. Requests are made on other threads,
//! which hand their answers back to be applied here.

use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    process::{Command, Stdio},
    rc::Rc,
    time::{Duration, Instant},
};

use base64::{Engine, prelude::BASE64_STANDARD};
use breadcode_core::{
    api::{self, Server as Api},
    asks::Asks,
    session::{self, Change, Session},
    view::{self, FileChange, Row, Show},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use slint::{
    ComponentHandle, DataTransfer, Model, ModelRc, SharedString, StyledText, VecModel,
    platform::Key,
};

use crate::{
    Active, Ask, Item, Limit, Main, NavRow, Part, Prompt, Server, Sidebar, Tab, Todo, UiRow,
    config::Config, integrations,
};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
struct TodoItem {
    id: String,
    text: String,
    #[serde(default)]
    done: bool,
}

/// The most the server hands over at once.
const PAGE: usize = 200;

#[derive(Default)]
struct Open {
    session: Session,
    inbox_request: Option<std::sync::Arc<()>>,
    inbox_stale: bool,
    history_request: Option<std::sync::Arc<()>>,
    /// Where the messages before these are.
    older: Option<String>,
    loaded: bool,
    loading: bool,
    /// Asked again while loading.
    stale: bool,
    guard: Option<Value>,
    children: Vec<Value>,
}

enum Then {
    Send,
    Shell,
    Command(String),
}

/// What Enter does in the dialog.
#[derive(Clone)]
enum Entry {
    Rename,
    Folder,
    Attach,
    Todo,
    Aside,
}

#[derive(Default)]
struct Dialog {
    /// "list", "guard", "image" or nothing.
    kind: &'static str,
    title: String,
    /// What can be chosen, each with what choosing it does.
    all: Vec<(Item, Act)>,
    shown: Vec<usize>,
    at: usize,
    entry: Option<Entry>,
}

#[derive(Clone)]
enum Act {
    Run(&'static str, String),
    Model(String, String),
    Agent(String),
    Variant(String),
    Slash(String),
    Jump(String),
}

#[derive(Default)]
struct Refreshes {
    running: HashSet<&'static str>,
    dirty: HashSet<&'static str>,
}

impl Refreshes {
    fn begin(&mut self, key: &'static str) -> bool {
        if self.running.insert(key) {
            true
        } else {
            self.dirty.insert(key);
            false
        }
    }
    fn finish(&mut self, key: &'static str) -> bool {
        self.running.remove(key);
        self.dirty.remove(key)
    }
}

pub struct App {
    catalogue_folder: Option<String>,
    refreshes: Refreshes,
    shell_refresh: slint::Timer,
    ui: slint::Weak<Main>,
    api: Api,
    config: Config,
    /// Session details as the server lists them, newest first.
    list: Vec<Value>,
    /// Every session, children included.
    sessions: Vec<Value>,
    /// Running shells in this folder.
    shells: Vec<Value>,
    /// Polled while a shell's output is open.
    shell_open: Option<(String, String)>,
    shell_output: String,
    open: HashMap<String, Open>,
    tabs: Vec<String>,
    restored: bool,
    /// None while writing the first prompt of a new session.
    here: Option<String>,
    active: HashSet<String>,
    asks: Asks,
    folder: String,
    agent: String,
    model: Value,
    models: Vec<Value>,
    providers: HashMap<String, String>,
    agents: Vec<Value>,
    commands: Vec<Value>,
    skills: Vec<Value>,
    mcp: Vec<Value>,
    mcp_open: bool,
    limits: Vec<Limit>,
    unfolded: HashSet<String>,
    detail: u8,
    rows: Vec<Row>,
    model_rows: Rc<VecModel<UiRow>>,
    accent: String,
    pictures: HashMap<String, slint::Image>,
    dialog: Dialog,
    attached: Vec<(String, String)>,
    draft_files: HashMap<String, Vec<(String, String)>>,
    drafts: HashMap<String, String>,
    history: Vec<String>,
    history_at: Option<usize>,
    history_draft: String,
    wide_panels: (bool, bool),
    leader_timeout: slint::Timer,
    selections: std::sync::mpsc::Sender<(String, Value)>,
    todos_read_only: bool,
    suggestions: Vec<Item>,
    suggestion: usize,
    chosen: Vec<String>,
    choice_field: Option<(String, usize)>,
    escaped: Option<Instant>,
    #[cfg(debug_assertions)]
    positions: HashMap<String, (f32, f32)>,
    leader: bool,
    sidebar: bool,
    sessions_open: bool,
    narrow: bool,
    details_drawer: bool,
    collapsed: HashSet<String>,
    todos: HashMap<String, Vec<TodoItem>>,
    diff_text: String,
    /// Side questions already answered, by session.
    asides: Asides,
    /// The session, question and start of the one being answered.
    aside_pending: Option<(String, String, Instant)>,
    /// Which answer is shown; none is the one still being waited for.
    aside_at: Option<usize>,
    aside_failed: String,
    aside_timer: slint::Timer,
    pending_forms: HashSet<String>,
    permission_details: HashMap<String, Option<String>>,
    waiting_epoch: u64,
    sending: HashSet<String>,
    suggest_files: bool,
    suggest_seq: u64,
    initial_session: Option<String>,
    dirty: bool,
    streaming_only: bool,
    image_queue: std::collections::VecDeque<String>,
    decoding: Option<String>,
    image_order: std::collections::VecDeque<String>,
    zoom: Option<String>,
    toast_timer: slint::Timer,
    redraw_timer: slint::Timer,
    settle_timer: slint::Timer,
    limits_timer: slint::Timer,
    tick_timer: slint::Timer,
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}

/// Do something with the app, on its thread.
pub fn with(work: impl FnOnce(&mut App)) {
    APP.with(|app| {
        if let Ok(mut app) = app.try_borrow_mut()
            && let Some(app) = app.as_mut()
        {
            work(app);
        }
    });
}

fn back(work: impl FnOnce(&mut App) + Send + 'static) {
    let _ = slint::invoke_from_event_loop(move || with(work));
}

fn text(value: &Value) -> &str {
    value.as_str().unwrap_or_default()
}

fn sessions(api: &Api, filter: &str) -> api::Result<Vec<Value>> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    let mut url = format!("/api/session?limit=200&order=desc{filter}");
    loop {
        let mut page = api.get(&url)?;
        let next = page["cursor"]["next"]
            .as_str()
            .unwrap_or_default()
            .to_owned();
        let Value::Array(rows) = page["data"].take() else {
            return Err(api::Error("Invalid session page".into()));
        };
        out.extend(rows);
        if next.is_empty() {
            return Ok(out);
        }
        if !seen.insert(next.clone()) {
            return Err(api::Error("Repeated session cursor".into()));
        }
        url = format!(
            "/api/session?limit=200&order=desc{filter}&cursor={}",
            api::escape(&next)
        );
    }
}

fn shell_command<'a>(p: &'a Value, messages: &'a [Value]) -> Option<&'a str> {
    let source = &p["source"];
    let command = p["metadata"]["command"]
        .as_str()
        .or_else(|| p["metadata"]["input"]["command"].as_str())
        .or_else(|| {
            let mid = source["messageID"].as_str()?;
            let tid = source["id"].as_str()?;
            messages.iter().find(|m| m["id"] == mid)?["content"]
                .as_array()?
                .iter()
                .find(|v| v["name"] == "shell" && v["id"] == tid)?["state"]["input"]["command"]
                .as_str()
        })?;
    (!command.trim().is_empty()).then_some(command)
}

fn decode_picture(uri: &str) -> Option<image::RgbaImage> {
    let data = uri.split_once(',').map_or(uri, |u| u.1);
    let bytes = BASE64_STANDARD.decode(data).ok()?;
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .ok()?;
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(128 * 1024 * 1024);
    limits.max_image_width = Some(16384);
    limits.max_image_height = Some(16384);
    reader.limits(limits);
    let image = reader.decode().ok()?;
    Some(
        if image.width() > 1200 || image.height() > 1200 {
            image.thumbnail(1200, 1200)
        } else {
            image
        }
        .to_rgba8(),
    )
}

fn rich(markup: &str, plain: &str, accent: &str) -> StyledText {
    StyledText::from_markdown(&markup.replace(breadcode_core::markdown::BOLD, accent))
        .unwrap_or_else(|_| StyledText::from_plain_text(plain))
}

fn ui_part(row: &Row, accent: &str) -> Part {
    let widths: Vec<i32> = row.table.widths.iter().map(|&w| i32::from(w)).collect();
    Part {
        kind: row.kind.into(),
        text: row.text.as_str().into(),
        styled: if row.kind == "text" {
            rich(&row.markup, &row.text, accent)
        } else {
            StyledText::default()
        },
        note: row.note.as_str().into(),
        indent: row.indent.into(),
        cells: model_of(
            row.table
                .rows
                .iter()
                .map(|r| {
                    model_of(
                        r.iter()
                            .map(|c| rich(&c.markup, &c.plain, accent))
                            .collect(),
                    )
                })
                .collect(),
        ),
        total: widths.iter().sum(),
        widths: model_of(widths),
    }
}

fn ui_row(row: &Row, accent: &str) -> UiRow {
    let part = ui_part(row, accent);
    UiRow {
        kind: part.kind,
        key: row.key.as_str().into(),
        text: part.text,
        styled: part.styled,
        title: row.title.as_str().into(),
        note: part.note,
        icon: row.icon.into(),
        tone: row.tone.into(),
        open: row.open,
        indent: part.indent,
        cells: part.cells,
        widths: part.widths,
        total: part.total,
        parts: model_of(row.parts.iter().map(|p| ui_part(p, accent)).collect()),
        ..UiRow::default()
    }
}

fn model_of<T: Clone + 'static>(list: Vec<T>) -> ModelRc<T> {
    ModelRc::new(VecModel::from(list))
}

fn item(
    id: impl Into<SharedString>,
    text: impl Into<SharedString>,
    note: impl Into<SharedString>,
) -> Item {
    Item {
        id: id.into(),
        text: text.into(),
        note: note.into(),
        ..Item::default()
    }
}

/// Drop a trailing reason code such as `(credential_quota)`.
fn plain_status(status: &str) -> &str {
    match status.rsplit_once(" (") {
        Some((said, code)) if code.ends_with(')') && code.contains('_') => said,
        _ => status,
    }
}

// The first line is the file summary. Keep the original patch for copying.
fn diff_lines(diff: &str) -> Vec<Item> {
    let mut in_hunk = false;
    diff.lines()
        .enumerate()
        .map(|(i, line)| {
            let kind = if i == 0 {
                "file"
            } else if line.starts_with("@@") {
                in_hunk = true;
                "hunk"
            } else if in_hunk && line.starts_with('+') {
                "add"
            } else if in_hunk && line.starts_with('-') {
                "remove"
            } else {
                "context"
            };
            item(kind, line, "")
        })
        .collect()
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

fn ago(then: u64) -> String {
    let minutes = now_ms().saturating_sub(then) / 60_000;
    match minutes {
        0 => "now".into(),
        1..60 => format!("{minutes}m"),
        60..1440 => format!("{}h", minutes / 60),
        _ => format!("{}d", minutes / 1440),
    }
}

fn thousands(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

fn home() -> String {
    std::env::var("HOME").unwrap_or_else(|_| "/".into())
}

fn short(folder: &str) -> String {
    match folder.strip_prefix(&home()) {
        Some(rest) => format!("~{rest}"),
        None => folder.into(),
    }
}

fn capital(word: &str) -> String {
    let mut chars = word.chars();
    chars
        .next()
        .map(|c| c.to_uppercase().collect::<String>() + chars.as_str())
        .unwrap_or_default()
}

/// Run a program without waiting for it here.
fn launch(program: &str, args: &[&str]) {
    if let Ok(mut child) = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    {
        std::thread::spawn(move || child.wait());
    }
}

impl App {
    pub fn start(ui: &Main, api: Api, config: Config, session: Option<String>) {
        let detail = config.detail();
        let model_rows = Rc::new(VecModel::default());
        ui.set_rows(ModelRc::from(model_rows.clone()));
        let folder = std::env::current_dir()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|_| home());
        let (selections, rx) = std::sync::mpsc::channel::<(String, Value)>();
        let server = api.clone();
        std::thread::spawn(move || {
            for (path, body) in rx {
                if let Err(e) = server.post(&path, &body) {
                    back(move |app| {
                        app.say(&e.0);
                        app.load_list();
                    });
                }
            }
        });
        let (todos, trouble) = load_todos();
        let app = App {
            selections,
            history_draft: String::new(),
            wide_panels: (config.window.details, config.window.sidebar),
            leader_timeout: slint::Timer::default(),
            todos_read_only: trouble.is_some(),
            ui: ui.as_weak(),
            api,
            config,
            list: Vec::new(),
            sessions: Vec::new(),
            shells: Vec::new(),
            shell_open: None,
            shell_output: String::new(),
            open: HashMap::new(),
            tabs: Vec::new(),
            restored: false,
            here: None,
            active: HashSet::new(),
            asks: Asks::default(),
            folder,
            agent: "build".into(),
            model: Value::Null,
            models: Vec::new(),
            providers: HashMap::new(),
            agents: Vec::new(),
            commands: Vec::new(),
            skills: Vec::new(),
            mcp: Vec::new(),
            mcp_open: false,
            limits: Vec::new(),
            unfolded: HashSet::new(),
            detail,
            rows: Vec::new(),
            model_rows,
            accent: String::new(),
            pictures: HashMap::new(),
            dialog: Dialog::default(),
            attached: Vec::new(),
            draft_files: HashMap::new(),
            drafts: HashMap::new(),
            catalogue_folder: None,
            refreshes: Refreshes::default(),
            shell_refresh: slint::Timer::default(),
            history: Vec::new(),
            history_at: None,
            suggestions: Vec::new(),
            suggestion: 0,
            chosen: Vec::new(),
            choice_field: None,
            escaped: None,
            #[cfg(debug_assertions)]
            positions: HashMap::new(),
            leader: false,
            sidebar: true,
            sessions_open: true,
            narrow: false,
            details_drawer: false,
            collapsed: HashSet::new(),
            todos,
            diff_text: String::new(),
            asides: read_state(&asides_file()).unwrap_or_default(),
            aside_pending: None,
            aside_at: None,
            aside_failed: String::new(),
            aside_timer: slint::Timer::default(),
            pending_forms: HashSet::new(),
            permission_details: HashMap::new(),
            waiting_epoch: 0,
            sending: HashSet::new(),
            suggest_files: false,
            suggest_seq: 0,
            initial_session: session,
            dirty: false,
            streaming_only: false,
            image_queue: Default::default(),
            decoding: None,
            image_order: Default::default(),
            zoom: None,
            toast_timer: slint::Timer::default(),
            redraw_timer: slint::Timer::default(),
            settle_timer: slint::Timer::default(),
            limits_timer: slint::Timer::default(),
            tick_timer: slint::Timer::default(),
        };
        let narrow = ui.get_narrow();
        let app = {
            let mut app = app;
            app.narrow = narrow;
            app.details_drawer = ui.get_compact();
            app.sidebar = !app.details_drawer && app.config.window.details;
            app.sessions_open = !narrow && app.config.window.sidebar;
            app
        };
        APP.with(|slot| *slot.borrow_mut() = Some(app));
        with(|app| {
            app.limits_timer
                .start(slint::TimerMode::Repeated, Duration::from_secs(120), || {
                    with(|app| app.load_limits());
                });
            app.tick_timer
                .start(slint::TimerMode::Repeated, Duration::from_secs(1), || {
                    with(|app| app.tick());
                });
            crate::ipc::listen(|request| {
                if request["request"] == "open"
                    && let Some(id) = request["session"].as_str()
                {
                    let id = id.to_owned();
                    back(move |app| app.go(&id));
                }
            });
            app.listen();
            if let Some(e) = trouble {
                app.say(&e);
            }
            app.look_around();
            app.draw();
        });
    }

    /// Ask the server on another thread, and use the answer on this one.
    fn ask<T: Send + 'static>(
        &self,
        work: impl FnOnce(&Api) -> api::Result<T> + Send + 'static,
        then: impl FnOnce(&mut App, T) + Send + 'static,
    ) {
        self.request(work, then, |app, e| app.say(&e.0));
    }

    fn request<T: Send + 'static>(
        &self,
        work: impl FnOnce(&Api) -> api::Result<T> + Send + 'static,
        then: impl FnOnce(&mut App, T) + Send + 'static,
        failed: impl FnOnce(&mut App, api::Error) + Send + 'static,
    ) {
        let api = self.api.clone();
        std::thread::spawn(move || match work(&api) {
            Ok(answer) => back(move |app| then(app, answer)),
            Err(e) => back(move |app| failed(app, e)),
        });
    }

    /// Tell the server to do something. Its events show what came of it.
    fn tell(&self, work: impl FnOnce(&Api) -> api::Result<Value> + Send + 'static) {
        self.ask(work, |_, _| {});
    }

    fn listen(&self) {
        let api = self.api.clone();
        std::thread::spawn(move || {
            let mut api = api;
            loop {
                let ended = api.events(|event| {
                    back(move |app| app.hear(&event));
                    true
                });
                let why = ended.err().map_or_else(|| "it closed".into(), |e| e.0);
                back(move |app| app.lost(&why));
                std::thread::sleep(Duration::from_secs(1));
                // A restarted server has a new address or password.
                if let Ok(found) = Api::find() {
                    api = found;
                    let fresh = api.clone();
                    back(move |app| app.api = fresh);
                }
            }
        });
    }

    fn lost(&mut self, why: &str) {
        if let Some(ui) = self.ui.upgrade() {
            ui.set_trouble(format!("Lost the OpenCode server ({why}). Trying again.").into());
        }
    }

    /// Everything that events do not bring, or may have brought while unheard.
    fn look_around(&mut self) {
        self.load_list();
        self.load_waiting();
        self.load_catalogue();
        self.load_limits();
        self.load_shells();
        let ids: Vec<String> = self.open.keys().cloned().collect();
        for id in ids {
            self.load(&id);
            self.restore_inbox(&id);
        }
    }

    // One worker per resource. A burst queues only one follow-up, even on failure.
    fn refresh<T: Send + 'static>(
        &mut self,
        key: &'static str,
        reload: fn(&mut App),
        work: impl FnOnce(&Api) -> api::Result<T> + Send + 'static,
        apply: impl FnOnce(&mut App, T) + Send + 'static,
    ) {
        if !self.refreshes.begin(key) {
            return;
        }
        self.ask(
            move |api| Ok(work(api)),
            move |app, result| {
                let again = app.refreshes.finish(key);
                if again && !matches!(key, "output" | "shells") {
                    reload(app);
                    return;
                }
                match result {
                    Ok(value) => apply(app, value),
                    Err(e) => app.say(&e.0),
                }
                if again && key == "shells" {
                    reload(app);
                }
            },
        );
    }

    fn load_list(&mut self) {
        self.refresh(
            "list",
            Self::load_list,
            |api| {
                let list = sessions(api, "")?;
                let active = api.data("/api/session/active")?;
                Ok((list, active))
            },
            |app, (list, active)| {
                app.active = active
                    .as_object()
                    .map(|o| o.keys().cloned().collect())
                    .unwrap_or_default();
                let all = list;
                app.sessions = all.clone();
                for one in &all {
                    if let Some(parent) = one["parentID"].as_str() {
                        app.asks.parent(text(&one["id"]), parent);
                    }
                }
                app.list = all
                    .into_iter()
                    .filter(|s| s["parentID"].is_null())
                    .collect();
                app.sync_folder();
                crate::ipc::write_sessions(&app.list);
                // Open the session asked for, or what was open before, once.
                if !app.restored && app.tabs.is_empty() && app.here.is_none() {
                    app.restored = true;
                    let known = |id: &String| app.sessions.iter().any(|s| s["id"] == id.as_str());
                    let asked = app.initial_session.take().filter(known);
                    let mut kept: Vec<String> = kept_tabs().into_iter().filter(known).collect();
                    let saved_here = if asked.is_none() && resumed() {
                        kept_here().filter(known)
                    } else {
                        None
                    };
                    if kept.is_empty() {
                        kept = app
                            .list
                            .iter()
                            .take(4)
                            .map(|s| text(&s["id"]).to_owned())
                            .collect();
                    }
                    app.tabs = kept.clone();
                    if let Some(first) = asked
                        .as_ref()
                        .or(saved_here.as_ref())
                        .or_else(|| kept.first())
                    {
                        app.go(first);
                    }
                }
                for (id, open) in &mut app.open {
                    open.session.running = app.active.contains(id);
                }
                app.draw();
            },
        );
    }

    fn load_waiting(&mut self) {
        self.waiting_epoch += 1;
        let epoch = self.waiting_epoch;
        let folder = self.folder_here();
        self.refresh(
            "waiting",
            Self::load_waiting,
            move |api| {
                // Each folder has its own pending requests.
                let mut folders = vec![folder];
                let mut locations = HashMap::new();
                for s in sessions(api, "")? {
                    let at = text(&s["location"]["directory"]).to_owned();
                    if !folders.contains(&at) {
                        folders.push(at.clone());
                    }
                    locations.insert(text(&s["id"]).to_owned(), at);
                }
                let mut snapshots = Vec::new();
                for folder in folders {
                    let at = api::at(&folder);
                    let get = |path: &str| {
                        api.data(&format!("/api/{path}?{at}"))
                            .ok()?
                            .as_array()
                            .cloned()
                    };
                    snapshots.push((folder, get("permission/request"), get("form")));
                }
                Ok((locations, snapshots))
            },
            move |app, (locations, snapshots)| {
                if app.waiting_epoch != epoch {
                    app.load_waiting();
                    return;
                }
                for (folder, permissions, forms) in snapshots {
                    app.asks
                        .reconcile(|id| locations.get(id) == Some(&folder), permissions, forms);
                }
                app.permission_details.clear();
                app.draw();
            },
        );
    }

    fn sync_folder(&mut self) {
        if self.catalogue_folder.as_ref() != Some(&self.folder_here()) {
            self.shells.clear();
            self.load_catalogue();
            self.load_shells();
        }
    }

    fn load_catalogue(&mut self) {
        let folder = self.folder_here();
        if self.catalogue_folder.as_ref() != Some(&folder) {
            self.catalogue_folder = Some(folder.clone());
            self.models.clear();
            self.providers.clear();
            self.agents.clear();
            self.commands.clear();
            self.skills.clear();
            self.mcp.clear();
            self.hide_suggestions();
        }
        let at = api::at(&folder);
        self.refresh(
            "catalogue",
            Self::load_catalogue,
            move |api| {
                let get = |what: &str| api.data(&format!("/api/{what}?{at}")).unwrap_or_default();
                Ok([
                    get("model"),
                    get("provider"),
                    get("agent"),
                    get("command"),
                    get("skill"),
                    get("mcp"),
                    get("model/default"),
                ])
            },
            move |app, [models, providers, agents, commands, skills, mcp, default]| {
                if app.folder_here() != folder {
                    return;
                }
                let list = |v: Value| v.as_array().cloned().unwrap_or_default();
                app.models = list(models);
                app.providers = list(providers)
                    .iter()
                    .map(|p| (text(&p["id"]).to_owned(), text(&p["name"]).to_owned()))
                    .collect();
                app.agents = list(agents)
                    .into_iter()
                    .filter(|a| a["hidden"] != true)
                    .collect();
                app.commands = list(commands);
                app.skills = list(skills);
                app.mcp = list(mcp);
                if app.model.is_null() && default.is_object() {
                    app.model = json!({"id": default["id"], "providerID": default["providerID"]});
                }
                if app.dialog.kind == "list" && app.dialog.title == "Model" {
                    let query = app
                        .ui
                        .upgrade()
                        .map(|ui| ui.get_query().to_string())
                        .unwrap_or_default();
                    app.models_dialog(&query);
                }
                app.draw();
            },
        );
    }

    /// Subscription limits come from the usage-limits plugin and OpenCode.
    fn load_limits(&mut self) {
        if !self.refreshes.begin("limits") {
            return;
        }
        let api = self.api.clone();
        std::thread::spawn(move || {
            let mut all = Vec::new();
            let plugin = format!(
                "{}/.config/opencode/plugins/usage-limits/limits.mjs",
                home()
            );
            let code = "import(process.argv[1]).then(m => m.collectLimits()).then(a => { console.log(JSON.stringify(a)); process.exit(0) })";
            if std::path::Path::new(&plugin).exists()
                && let Ok(out) = Command::new("timeout")
                    .args(["-k", "2s", "20s", "node", "-e", code, &plugin])
                    .output()
                && out.status.success()
                && let Ok(Value::Array(accounts)) = serde_json::from_slice(&out.stdout)
            {
                for a in accounts {
                    let status = text(&a["status"]);
                    for (n, w) in a["windows"].as_array().into_iter().flatten().enumerate() {
                        all.push((
                            text(&a["label"]).to_owned(),
                            if status == "available" {
                                String::new()
                            } else {
                                plain_status(status).to_owned()
                            },
                            text(&w["label"]).to_owned(),
                            w["resetAt"].as_u64(),
                            w["remaining"].as_f64().unwrap_or(0.0),
                            n == 0,
                        ));
                    }
                }
            }
            if all.is_empty()
                && let Ok(found) = api.data("/api/experimental/usage/limits")
            {
                let mut first = true;
                for (key, name) in [
                    ("rolling", "5h"),
                    ("weekly", "Weekly"),
                    ("monthly", "Monthly"),
                ] {
                    let w = &found["go"][key];
                    if let Some(used) = w["percent"].as_f64() {
                        all.push((
                            "OpenCode Go".into(),
                            String::new(),
                            name.into(),
                            w["resetsAt"].as_u64(),
                            100.0 - used,
                            first,
                        ));
                        first = false;
                    }
                }
            }
            back(move |app| {
                app.refreshes.finish("limits");
                app.limits = all
                    .into_iter()
                    .map(|(account, status, name, resets, left, first)| Limit {
                        account: account.into(),
                        status: status.into(),
                        name: name.into(),
                        reset: resets
                            .map(|at| {
                                let m = at.saturating_sub(now_ms()) / 60_000;
                                match m {
                                    0..60 => format!("resets in {m}m"),
                                    60..1440 => format!("resets in {}h {}m", m / 60, m % 60),
                                    _ => format!("resets in {}d {}h", m / 1440, m / 60 % 24),
                                }
                            })
                            .unwrap_or_default()
                            .into(),
                        left: left.round() as i32,
                        first,
                    })
                    .collect();
                app.draw_sidebar();
            });
        });
    }

    fn info(&self, id: &str) -> Option<&Value> {
        self.list
            .iter()
            .find(|s| s["id"] == id)
            .or_else(|| self.sessions.iter().find(|s| s["id"] == id))
    }

    fn folder_here(&self) -> String {
        self.here
            .as_deref()
            .and_then(|id| self.info(id))
            .map(|s| text(&s["location"]["directory"]).to_owned())
            .unwrap_or_else(|| self.folder.clone())
    }

    fn folder_of(&self, id: &str) -> String {
        self.info(id)
            .and_then(|s| s["location"]["directory"].as_str())
            .map(str::to_owned)
            .unwrap_or_else(|| self.folder_here())
    }

    fn agent_here(&self) -> String {
        self.here
            .as_deref()
            .and_then(|id| self.info(id))
            .and_then(|s| s["agent"].as_str())
            .unwrap_or(&self.agent)
            .to_owned()
    }

    fn model_here(&self) -> Value {
        self.here
            .as_deref()
            .and_then(|id| self.info(id))
            .map(|s| s["model"].clone())
            .filter(Value::is_object)
            .unwrap_or_else(|| self.model.clone())
    }

    fn found_model(&self, model: &Value) -> Option<&Value> {
        self.models
            .iter()
            .find(|m| m["id"] == model["id"] && m["providerID"] == model["providerID"])
    }

    fn restore_inbox(&mut self, id: &str) {
        let Some(open) = self.open.get_mut(id) else {
            return;
        };
        if open.inbox_request.is_some() {
            open.inbox_stale = true;
            return;
        }
        let ticket = std::sync::Arc::new(());
        open.inbox_request = Some(ticket.clone());
        let path = format!("/api/session/{id}/inbox");
        let id = id.to_owned();
        self.ask(
            move |api| Ok(api.data(&path)),
            move |app, result| {
                let Some(open) = app.open.get_mut(&id) else {
                    return;
                };
                if open
                    .inbox_request
                    .as_ref()
                    .is_some_and(|current| std::sync::Arc::ptr_eq(current, &ticket))
                {
                    open.inbox_request = None;
                    if std::mem::take(&mut open.inbox_stale) {
                        return app.restore_inbox(&id);
                    }
                    let items = match result {
                        Ok(items) => items,
                        Err(e) => return app.say(&e.0),
                    };
                    open.session.restore_inbox(&items);
                    app.draw_prompt();
                    app.record();
                }
            },
        );
    }

    fn load(&mut self, id: &str) {
        let open = self.open.entry(id.to_owned()).or_insert_with(|| Open {
            session: Session::new(id),
            ..Open::default()
        });
        if open.loading {
            open.stale = true;
            return;
        }
        open.loading = true;
        let id = id.to_owned();
        let asked = id.clone();
        let api = self.api.clone();
        std::thread::spawn(move || {
            let load = || -> api::Result<_> {
                let info = api.data(&format!("/api/session/{asked}"))?;
                let page = api.get(&format!(
                    "/api/session/{asked}/message?limit={PAGE}&order=desc"
                ))?;
                let children = Value::Array(sessions(&api, &format!("&parentID={asked}"))?);
                let guard = api
                    .rpc("jev-guard", "status", json!({"sessionID": asked}))
                    .ok();
                Ok((info, page, children, guard))
            };
            let answer = load();
            back(move |app| app.loaded(&id, answer));
        });
    }

    /// Running shells and subagents for the open session and its descendants.
    fn active_items(&self) -> Vec<Active> {
        let Some(here) = &self.here else {
            return Vec::new();
        };
        let children = self.descendants(here);
        let mut tree: HashSet<String> =
            children.iter().map(|c| text(&c["id"]).to_owned()).collect();
        tree.insert(here.clone());
        let mut out = Vec::new();
        let mut shells: Vec<&Value> = self
            .shells
            .iter()
            .filter(|s| {
                s["status"] == "running" && tree.contains(text(&s["metadata"]["sessionID"]))
            })
            .collect();
        shells.sort_by_key(|s| std::cmp::Reverse(s["time"]["started"].as_u64().unwrap_or(0)));
        for shell in shells {
            let started = shell["time"]["started"].as_u64().unwrap_or(0);
            let sid = text(&shell["metadata"]["sessionID"]);
            let mut note = spent(started);
            if sid != here.as_str()
                && let Some(child) = children.iter().find(|c| text(&c["id"]) == sid)
            {
                note = format!("in {} · {note}", text(&child["title"]));
            }
            out.push(Active {
                id: text(&shell["id"]).into(),
                kind: "shell".into(),
                title: first_line(text(&shell["command"])).into(),
                note: note.into(),
                icon: "term".into(),
            });
        }
        for child in children {
            let id = text(&child["id"]);
            if !self.active.contains(id) {
                continue;
            }
            let started = child["time"]["busy"]
                .as_u64()
                .or_else(|| child["time"]["updated"].as_u64())
                .unwrap_or_else(now_ms);
            let title = match text(&child["title"]) {
                "" => "Subagent",
                title => title,
            };
            out.push(Active {
                id: id.into(),
                kind: "subagent".into(),
                title: title.into(),
                note: format!("{} · {}", capital(text(&child["agent"])), spent(started)).into(),
                icon: "people".into(),
            });
        }
        out
    }

    /// Child sessions, grandchildren too.
    fn descendants(&self, parent: &str) -> Vec<&Value> {
        let mut out: Vec<&Value> = Vec::new();
        let mut roots = vec![parent.to_owned()];
        while let Some(up) = roots.pop() {
            for s in &self.sessions {
                if s["parentID"].as_str() == Some(up.as_str())
                    && !out.iter().any(|have| have["id"] == s["id"])
                {
                    roots.push(text(&s["id"]).to_owned());
                    out.push(s);
                }
            }
        }
        if out.is_empty()
            && let Some(open) = self.open.get(parent)
        {
            out.extend(open.children.iter());
        }
        out
    }

    fn load_shells(&mut self) {
        let folder = self.folder_here();
        let at = api::at(&folder);
        let asked_folder = folder.clone();
        self.refresh(
            "shells",
            Self::load_shells,
            move |api| api.data(&format!("/api/shell?{at}")),
            move |app, value| {
                // A later session may have moved on to a different folder.
                if app.folder_here() != asked_folder {
                    return;
                }
                app.shells = value.as_array().cloned().unwrap_or_default();
                if let Some(ui) = app.ui.upgrade() {
                    let active = app.active_items();
                    app.draw_sidebar_for(&ui, &active);
                }
                app.record();
            },
        );
    }

    fn open_shell(&mut self, id: &str) {
        let Some(shell) = self.shells.iter().find(|s| s["id"] == id).cloned() else {
            return;
        };
        let sid = text(&shell["metadata"]["sessionID"]).to_owned();
        let folder = self
            .sessions
            .iter()
            .find(|s| text(&s["id"]) == sid)
            .and_then(|s| s["location"]["directory"].as_str().map(str::to_owned))
            .or_else(|| {
                self.info(&sid)
                    .and_then(|s| s["location"]["directory"].as_str().map(str::to_owned))
            })
            .unwrap_or_else(|| self.folder_here());
        self.shell_open = Some((folder, id.to_owned()));
        self.shell_output = "Loading output...".into();
        self.dialog = Dialog {
            kind: "shell",
            title: first_line(text(&shell["command"])),
            ..Dialog::default()
        };
        self.show_dialog();
        self.load_shell_output();
    }

    fn load_shell_output(&mut self) {
        let Some((folder, id)) = self.shell_open.clone() else {
            return;
        };
        let at = api::at(&folder);
        let asked = id.clone();
        self.refresh(
            "output",
            Self::load_shell_output,
            move |api| api.data(&format!("/api/shell/{}/output?{at}", api::escape(&asked))),
            move |app, data| {
                if app.dialog.kind != "shell"
                    || app.shell_open.as_ref().map(|(_, open)| open) != Some(&id)
                {
                    return;
                }
                let out = text(&data["output"]).trim_end().to_owned();
                app.shell_output = if out.is_empty() {
                    "No output yet.".into()
                } else {
                    out
                };
                if let Some(ui) = app.ui.upgrade() {
                    ui.set_shell_output(app.shell_output.as_str().into());
                }
                app.record();
            },
        );
    }

    /// Once a second while shells or subagents run, and for live shell output.
    fn tick(&mut self) {
        if !self.active_items().is_empty()
            && let Some(ui) = self.ui.upgrade()
        {
            let items = self.active_items();
            self.draw_sidebar_for(&ui, &items);
            self.record();
        }
        if self.dialog.kind == "shell" {
            self.load_shell_output();
        }
    }

    fn loaded(&mut self, id: &str, answer: api::Result<(Value, Value, Value, Option<Value>)>) {
        let running = self.active.contains(id);
        let Some(open) = self.open.get_mut(id) else {
            return;
        };
        open.loading = false;
        let again = std::mem::take(&mut open.stale);
        let (info, mut page, children, guard) = match answer {
            Ok(found) => found,
            Err(e) => {
                self.say(&e.0);
                if again {
                    self.load(id);
                }
                return;
            }
        };
        let mut messages = page["data"].take().as_array().cloned().unwrap_or_default();
        messages.reverse();
        let next = page["cursor"]["next"]
            .as_str()
            .filter(|c| !c.is_empty())
            .map(str::to_owned);
        if !open.session.load_page(messages, next.is_some()) {
            open.history_request = None;
            open.older = next;
        }
        open.session.reverted = info["revert"]["messageID"].as_str().map(str::to_owned);
        open.session.running = running;
        open.loaded = true;
        open.guard = guard;
        open.children = children.as_array().cloned().unwrap_or_default();
        for child in &open.children {
            self.asks.parent(text(&child["id"]), id);
        }
        if let Some(have) = self.sessions.iter_mut().find(|s| s["id"] == id) {
            *have = info.clone();
        } else {
            self.sessions.push(info.clone());
        }
        match self.list.iter_mut().find(|s| s["id"] == id) {
            Some(have) => *have = info,
            None if info["parentID"].is_null() => self.list.insert(0, info),
            None => self.list.push(info),
        }
        self.sync_folder();
        if again {
            self.load(id);
        } else if self.here.as_deref() == Some(id) {
            self.viewed(id);
        }
        self.draw();
    }

    fn earlier(&mut self) {
        let Some(id) = self.here.clone() else { return };
        let Some(open) = self.open.get_mut(&id) else {
            return;
        };
        let Some(cursor) = open.older.take() else {
            return;
        };
        let ticket = std::sync::Arc::new(());
        open.history_request = Some(ticket.clone());
        let asked = id.clone();
        self.ask(
            move |api| {
                let result = api.get(&format!(
                    "/api/session/{asked}/message?limit={PAGE}&cursor={}",
                    api::escape(&cursor)
                ));
                Ok((cursor, result))
            },
            move |app, (cursor, result)| {
                let Some(open) = app.open.get_mut(&id) else {
                    return;
                };
                if !open
                    .history_request
                    .as_ref()
                    .is_some_and(|current| std::sync::Arc::ptr_eq(current, &ticket))
                {
                    return;
                }
                open.history_request = None;
                let mut page = match result {
                    Ok(page) if page["data"].is_array() => page,
                    other => {
                        open.older.get_or_insert(cursor);
                        app.say(
                            &other
                                .err()
                                .map_or_else(|| "Invalid message page".into(), |e| e.0),
                        );
                        app.draw();
                        return;
                    }
                };
                let mut messages = page["data"].take().as_array().cloned().unwrap_or_default();
                open.older = page["cursor"]["next"]
                    .as_str()
                    .filter(|c| !c.is_empty())
                    .map(str::to_owned);
                messages.reverse();
                open.session.prepend(messages);
                app.draw();
            },
        );
    }

    fn hear(&mut self, event: &Value) {
        let kind = text(&event["type"]);
        if kind == "server.connected" {
            if let Some(ui) = self.ui.upgrade() {
                ui.set_trouble(SharedString::new());
            }
            return self.look_around();
        }
        if self.config.breadd.events {
            match kind {
                "session.execution.started" => {
                    if let Some(id) = session::about(event) {
                        let title = self.title_of(id);
                        let folder = self.folder_of(id);
                        integrations::tell(
                            "session.started",
                            json!({"sessionID": id, "title": title, "folder": short(&folder), "outcome": "running"}),
                        );
                    }
                }
                "session.execution.succeeded"
                | "session.execution.failed"
                | "session.execution.interrupted" => {
                    if let Some(id) = session::about(event) {
                        let title = self.title_of(id);
                        let outcome = kind.rsplit('.').next().unwrap_or("finished");
                        integrations::tell(
                            "session.finished",
                            json!({"sessionID": id, "title": title, "outcome": outcome}),
                        );
                    }
                }
                "permission.asked" => {
                    let id = text(&event["data"]["sessionID"]);
                    let action = text(&event["data"]["action"]);
                    integrations::tell(
                        "session.needs_you",
                        json!({"sessionID": id, "title": self.title_of(id), "kind": "permission", "action": action}),
                    );
                }
                "form.created" => {
                    let form = &event["data"]["form"];
                    let id = text(&form["sessionID"]);
                    integrations::tell(
                        "session.needs_you",
                        json!({"sessionID": id, "title": self.title_of(id), "kind": "question", "question": text(&form["title"])}),
                    );
                }
                _ => {}
            }
        }
        let asked = self.asks.apply(event);
        if asked
            || matches!(
                kind,
                "permission.replied" | "form.replied" | "form.cancelled"
            )
        {
            self.waiting_epoch += 1;
            self.permission_details
                .retain(|id, _| self.asks.permissions.iter().any(|p| p["id"] == *id));
        }
        let about = session::about(event).map(str::to_owned);
        if let Some(id) = &about {
            match kind {
                "session.execution.started" => {
                    self.active.insert(id.clone());
                    self.load_list();
                }
                "session.execution.succeeded"
                | "session.execution.failed"
                | "session.execution.interrupted" => {
                    self.active.remove(id);
                    self.load_list();
                }
                "session.deleted" => {
                    self.forget(id);
                    self.load_list();
                }
                "session.created"
                | "session.renamed"
                | "session.model.selected"
                | "session.agent.selected"
                | "session.moved" => self.load_list(),
                _ => {}
            }
        }
        if kind == "mcp.status.changed" || kind == "model.updated" {
            self.load_catalogue();
        }
        if matches!(
            kind,
            "shell.created" | "shell.exited" | "shell.deleted" | "experimental.job.updated"
        ) {
            self.load_shells();
        } else if kind == "session.tool.progress" && !self.shell_refresh.running() {
            self.shell_refresh.start(
                slint::TimerMode::SingleShot,
                Duration::from_millis(300),
                || with(App::load_shells),
            );
        }
        // A live inbox event can overtake a reconnect snapshot. Request a fresh one.
        if kind.starts_with("session.inbox.")
            && let Some(id) = &about
            && self.open.get(id).is_some_and(|o| o.inbox_request.is_some())
        {
            self.restore_inbox(id);
        }
        let change = about
            .as_ref()
            .and_then(|id| self.open.get_mut(id))
            .map_or(Change::Nothing, |o| o.session.apply(event));
        if change == Change::Reload
            && let Some(id) = &about
        {
            self.load(id);
        }
        if asked {
            self.draw();
        } else if change != Change::Nothing
            || about.is_some() && kind.starts_with("session.execution")
        {
            let delta = matches!(kind, "session.text.delta" | "session.reasoning.delta");
            if delta && about != self.here {
                return;
            }
            let tail = delta
                && self
                    .here
                    .as_ref()
                    .and_then(|id| self.open.get(id))
                    .is_some_and(|o| {
                        o.session
                            .messages
                            .last()
                            .is_some_and(|m| m["id"] == event["data"]["assistantMessageID"])
                    });
            self.streaming_only = tail && (!self.dirty || self.streaming_only);
            self.draw_soon();
        }
    }

    /// A reply arrives in many small pieces, which are drawn together.
    fn draw_soon(&mut self) {
        if self.dirty {
            return;
        }
        self.dirty = true;
        self.redraw_timer.start(
            slint::TimerMode::SingleShot,
            Duration::from_millis(40),
            || {
                with(|app| {
                    if !app.dirty {
                        return;
                    }
                    if app.streaming_only && app.ui.upgrade().is_some() {
                        app.dirty = false;
                        app.draw_rows(true);
                        app.record();
                    } else {
                        app.draw();
                    }
                })
            },
        );
    }

    pub fn say(&mut self, message: &str) {
        let Some(ui) = self.ui.upgrade() else { return };
        ui.set_toast(message.into());
        let weak = self.ui.clone();
        self.toast_timer.start(
            slint::TimerMode::SingleShot,
            Duration::from_secs(3),
            move || {
                if let Some(ui) = weak.upgrade() {
                    ui.set_toast(SharedString::new());
                }
            },
        );
    }

    // Queue keys only. A single worker decodes the next visible bitmap; the
    // model must release evicted handles too or the cache limit has no effect.
    fn queue_image(&mut self, key: &str) {
        if let Some(image) = self.pictures.get(key) {
            if self.zoom.as_deref() == Some(key)
                && let Some(ui) = self.ui.upgrade()
            {
                ui.set_picture(image.clone());
            }
            return;
        }
        if self.decoding.as_deref() != Some(key) && !self.image_queue.iter().any(|k| k == key) {
            self.image_queue.push_back(key.to_owned());
        }
        self.decode_next();
    }

    fn decode_next(&mut self) {
        if self.decoding.is_some() {
            return;
        }
        while let Some(key) = self.image_queue.pop_front() {
            let Some(uri) = self.image_data(&key) else {
                continue;
            };
            self.decoding = Some(key.clone());
            let session = self.here.clone();
            std::thread::spawn(move || {
                let decoded = decode_picture(&uri);
                back(move |app| {
                    app.decoding = None;
                    if app.here == session {
                        if let Some(bitmap) = decoded {
                            let buffer = slint::SharedPixelBuffer::clone_from_slice(
                                &bitmap,
                                bitmap.width(),
                                bitmap.height(),
                            );
                            let picture = slint::Image::from_rgba8(buffer);
                            if app.image_order.len() >= 12
                                && let Some(old) = app.image_order.pop_front()
                            {
                                app.pictures.remove(&old);
                                app.set_bitmap(&old, slint::Image::default());
                            }
                            app.image_order.push_back(key.clone());
                            app.pictures.insert(key.clone(), picture.clone());
                            app.set_bitmap(&key, picture.clone());
                            app.record();
                            if app.zoom.as_ref() == Some(&key)
                                && let Some(ui) = app.ui.upgrade()
                            {
                                ui.set_picture(picture);
                            }
                        } else {
                            app.say("Could not decode image. Click to retry.");
                        }
                    }
                    app.decode_next();
                });
            });
            break;
        }
    }

    fn set_bitmap(&self, key: &str, image: slint::Image) {
        if let Some(n) = self
            .rows
            .iter()
            .position(|r| r.kind == "image" && r.key == key)
            && let Some(mut row) = self.model_rows.row_data(n)
        {
            row.picture = image;
            self.model_rows.set_row_data(n, row);
        }
    }

    fn image_data(&self, key: &str) -> Option<String> {
        let (at, n) = key.rsplit_once('#')?;
        let n: usize = n.parse().ok()?;
        let open = self.open.get(self.here.as_deref()?)?;
        let (message, part) = at
            .split_once(':')
            .map_or((at, None), |(m, p)| (m, p.parse::<usize>().ok()));
        let message = open.session.messages.iter().find(|m| m["id"] == message)?;
        match part {
            Some(part) => view::images(&message["content"][part])
                .into_iter()
                .nth(n)
                .map(|i| i.0),
            None => {
                let file = &message["files"][n];
                let data = file["data"].as_str()?;
                Some(data.to_owned())
            }
        }
    }

    fn name_of(models: &[Value], model: &Value) -> String {
        models
            .iter()
            .find(|m| m["id"] == model["id"] && m["providerID"] == model["providerID"])
            .map_or_else(
                || text(&model["id"]).to_owned(),
                |m| text(&m["name"]).to_owned(),
            )
    }

    fn draw_rows(&mut self, incremental: bool) {
        if let Some(ui) = self.ui.upgrade() {
            let c = ui.global::<crate::Theme>().get_accent();
            let accent = format!("#{:02x}{:02x}{:02x}", c.red(), c.green(), c.blue());
            if accent != self.accent {
                self.accent = accent;
                self.rows.clear();
            }
        }
        let open = self.here.as_ref().and_then(|id| self.open.get(id));
        // Keep the immutable prefix in both Rust and Slint during token delivery.
        let (start, offset) =
            open.filter(|o| incremental && o.session.reverted.is_none())
                .and_then(|o| {
                    let n = o
                        .session
                        .messages
                        .iter()
                        .rposition(|m| m["type"] == "user")?;
                    let r = self.rows.iter().rposition(|r| {
                        r.kind == "prompt" && o.session.messages[n]["id"] == r.key
                    })?;
                    Some((n, r))
                })
                .unwrap_or_default();
        let mut rows = Vec::new();
        if let Some(open) = open {
            if offset == 0 && open.older.is_some() {
                rows.push(Row {
                    kind: "earlier",
                    ..Row::default()
                });
            }
            let show = Show {
                open: &self.unfolded,
                detail: self.detail,
            };
            rows.extend(view::rows_from(&open.session, start, &show, &|m| {
                Self::name_of(&self.models, m)
            }));
            // Identify the exact tool, even when several commands run in parallel.
            if let Some(request) = self.asks.permission(&open.session.id) {
                let source = &request["source"];
                if let (Some(mid), Some(tid)) =
                    (source["messageID"].as_str(), source["id"].as_str())
                    && let Some(message) = open.session.messages.iter().find(|m| m["id"] == mid)
                    && let Some(index) = message["content"]
                        .as_array()
                        .and_then(|parts| parts.iter().position(|p| p["id"] == tid))
                {
                    let key = format!("{mid}:{index}");
                    for row in rows
                        .iter_mut()
                        .filter(|r| r.key == key && matches!(r.kind, "command" | "step"))
                    {
                        row.note = "Waiting for approval".into();
                        row.tone = 1;
                    }
                }
            }
        }
        // What was not there a moment ago moves into place. A session being
        // opened, or earlier messages being loaded, is not news.
        let shown_before = self.model_rows.row_count();
        let mut arrived = false;
        // Only what changed is replaced, so that the view stays where it is.
        for (index, row) in rows.iter().enumerate() {
            let n = offset + index;
            if self.rows.get(n) == Some(row) {
                continue;
            }
            let picture = if row.kind == "image" {
                self.pictures.get(&row.key).cloned().unwrap_or_default()
            } else {
                slint::Image::default()
            };
            let fresh = shown_before > 0
                && offset + rows.len() <= shown_before + 4
                && n >= shown_before
                && !self
                    .rows
                    .iter()
                    .any(|old| old.key == row.key && old.kind == row.kind);
            arrived |= fresh;
            let shown = UiRow {
                fresh,
                picture,
                ..ui_row(row, &self.accent)
            };
            if n < self.model_rows.row_count() {
                self.model_rows.set_row_data(n, shown);
            } else {
                self.model_rows.push(shown);
            }
        }
        while self.model_rows.row_count() > offset + rows.len() {
            self.model_rows.remove(self.model_rows.row_count() - 1);
        }
        self.rows.truncate(offset);
        self.rows.extend(rows);
        if arrived {
            // Scrolling back makes a row anew, which must not move it again.
            self.settle_timer.start(
                slint::TimerMode::SingleShot,
                Duration::from_millis(600),
                || with(App::settle_rows),
            );
        }
    }

    fn settle_rows(&mut self) {
        for n in 0..self.model_rows.row_count() {
            if let Some(mut row) = self.model_rows.row_data(n)
                && row.fresh
            {
                row.fresh = false;
                self.model_rows.set_row_data(n, row);
            }
        }
    }

    fn state_of(&self, id: &str) -> i32 {
        if self.asks.permission(id).is_some() || self.asks.form(id).is_some() {
            return 2;
        }
        if self.active.contains(id) {
            return 1;
        }
        let Some(info) = self.info(id) else { return 0 };
        let time = &info["time"];
        if time["idle"].as_u64() > time["viewed"].as_u64() && Some(id) != self.here.as_deref() {
            return if info["outcome"] == "failed" { 4 } else { 3 };
        }
        0
    }

    fn title_of(&self, id: &str) -> String {
        let title = self.info(id).map(|s| text(&s["title"])).unwrap_or_default();
        if title.is_empty() {
            "New session".into()
        } else {
            title.into()
        }
    }

    fn current_changes(&self) -> Vec<FileChange> {
        self.here
            .as_ref()
            .and_then(|id| self.open.get(id))
            .map(|o| view::changed_files(&o.session))
            .unwrap_or_default()
    }

    fn todos_here(&self) -> Vec<TodoItem> {
        self.here
            .as_ref()
            .and_then(|id| self.todos.get(id))
            .cloned()
            .unwrap_or_default()
    }

    fn edit_todos(&mut self, edit: impl FnOnce(&mut Vec<TodoItem>)) {
        let Some(id) = self.here.clone() else {
            return self.say("Start a session first");
        };
        if self.todos_read_only {
            return self.say("Unable to save: repair todos.json first");
        }
        match update_todos(&todos_file(), |todos| edit(todos.entry(id).or_default())) {
            Ok(saved) => {
                self.todos = saved;
                self.draw();
            }
            Err(e) => self.say(&format!("Could not save todos: {e}")),
        }
    }

    fn nav_rows(&self) -> Vec<NavRow> {
        let mut projects: Vec<(String, Vec<&Value>)> = Vec::new();
        for s in &self.list {
            let folder = text(&s["location"]["directory"]).to_owned();
            match projects.iter_mut().find(|(f, _)| *f == folder) {
                Some((_, list)) => list.push(s),
                None => projects.push((folder, vec![s])),
            }
        }
        let mut rows = Vec::new();
        for (folder, sessions) in projects {
            let open = !self.collapsed.contains(&folder);
            rows.push(NavRow {
                id: folder.as_str().into(),
                kind: "project".into(),
                title: project_name(&folder).into(),
                note: sessions.len().to_string().into(),
                state: 0,
                here: false,
                open,
            });
            if !open {
                continue;
            }
            for s in sessions {
                let id = text(&s["id"]);
                rows.push(NavRow {
                    id: id.into(),
                    kind: "session".into(),
                    title: self.title_of(id).into(),
                    note: ago(s["time"]["updated"].as_u64().unwrap_or(0)).into(),
                    state: self.state_of(id),
                    here: self.here.as_deref() == Some(id),
                    open: false,
                });
            }
        }
        rows
    }

    fn open_diff(&mut self, path: &str) {
        let changes = self.current_changes();
        let Some(change) = changes
            .iter()
            .find(|c| c.path == path)
            .or_else(|| changes.first())
        else {
            return self.say("No files were changed in this session");
        };
        self.diff_text = if change.patch.trim().is_empty() {
            format!(
                "{}  (+{} -{})\n\nNo patch was recorded for this file.",
                change.path, change.additions, change.deletions
            )
        } else {
            format!(
                "{}  (+{} -{})\n\n{}",
                change.path, change.additions, change.deletions, change.patch
            )
        };
        self.dialog = Dialog {
            kind: "diff",
            title: base_name(&change.path),
            ..Dialog::default()
        };
        self.show_dialog();
    }

    fn add_todo(&mut self, text: &str) {
        let text = text.trim();
        if text.is_empty() {
            return;
        }
        self.edit_todos(|list| {
            let n = list.len() + 1;
            let stamp = now_ms();
            list.push(TodoItem {
                id: format!("todo-{stamp}-{n}"),
                text: text.to_owned(),
                done: false,
            });
        });
    }

    /// `/btw`: one-shot answer from the session's context, not added to the
    /// conversation.
    fn ask_btw(&mut self, question: &str) {
        let question = question.trim().to_owned();
        if question.is_empty() {
            return;
        }
        let Some(id) = self.here.clone() else {
            return self.say("Open a session first");
        };
        if self.aside_pending.is_some() {
            self.say("Still answering the last side question");
            return self.open_aside();
        }
        self.aside_failed.clear();
        self.aside_pending = Some((id.clone(), question.clone(), Instant::now()));
        self.show_aside(None);
        self.aside_timer
            .start(slint::TimerMode::Repeated, Duration::from_secs(1), || {
                with(|app| {
                    if let Some(ui) = app.ui.upgrade() {
                        app.draw_aside_status(&ui);
                    }
                })
            });
        let prompt = format!(
            "The user asked a side question about the conversation so far. Answer directly and concisely in markdown from what you already know.\n\n{question}"
        );
        let origin = id.clone();
        self.request(
            move |api| {
                api.post(
                    &format!("/api/session/{id}/generate"),
                    &json!({"prompt": prompt}),
                )
            },
            move |app, made| {
                let answer = text(&made["data"]["text"]).trim().to_owned();
                if answer.is_empty() {
                    return app.aside_done(&origin, Err("The model gave no side answer".into()));
                }
                app.aside_done(&origin, Ok(Aside { question, answer }));
            },
            |app, e| {
                let origin = app
                    .aside_pending
                    .as_ref()
                    .map(|p| p.0.clone())
                    .unwrap_or_default();
                app.aside_done(&origin, Err(e.0));
            },
        );
    }

    fn aside_done(&mut self, session: &str, result: Result<Aside, String>) {
        let waiting = self.dialog.kind == "aside"
            && self.aside_at.is_none()
            && self.here.as_deref() == Some(session);
        self.aside_pending = None;
        self.aside_timer.stop();
        match result {
            Ok(aside) => {
                let kept = update_state(&asides_file(), |all: &mut Asides| {
                    let list = all.entry(session.to_owned()).or_default();
                    list.push(aside.clone());
                    let extra = list.len().saturating_sub(30);
                    list.drain(..extra);
                });
                match kept {
                    Ok(all) => self.asides = all,
                    Err(e) => {
                        self.say(&format!("Could not keep the side answer: {e}"));
                        self.asides
                            .entry(session.to_owned())
                            .or_default()
                            .push(aside);
                    }
                }
                if waiting {
                    let last = self.asides.get(session).map_or(0, Vec::len);
                    self.show_aside(last.checked_sub(1));
                } else {
                    self.say("Side answer ready: type /btw to read it");
                }
            }
            Err(e) => {
                self.say(&e);
                if waiting {
                    self.aside_failed = e;
                    self.show_aside(None);
                }
            }
        }
    }

    fn show_aside(&mut self, at: Option<usize>) {
        self.aside_at = at;
        self.dialog = Dialog {
            kind: "aside",
            title: "/btw".into(),
            ..Dialog::default()
        };
        self.show_dialog();
    }

    /// The one being answered, or the last one, or a place to ask the first.
    fn open_aside(&mut self) {
        let here = self.here.clone().unwrap_or_default();
        if self.aside_pending.as_ref().is_some_and(|p| p.0 == here) {
            return self.show_aside(None);
        }
        match self.asides.get(&here).map_or(0, Vec::len) {
            0 => self.entry("Ask a side question", "", Entry::Aside),
            n => {
                self.aside_failed.clear();
                self.show_aside(Some(n - 1));
            }
        }
    }

    fn step_aside(&mut self, newer: bool) {
        let here = self.here.clone().unwrap_or_default();
        let kept = self.asides.get(&here).map_or(0, Vec::len);
        let pending = self.aside_pending.as_ref().is_some_and(|p| p.0 == here);
        let at = self.aside_at.unwrap_or(kept);
        let to = if newer { at + 1 } else { at.wrapping_sub(1) };
        if to < kept {
            self.show_aside(Some(to));
        } else if to == kept && pending {
            self.show_aside(None);
        }
    }

    fn shown_aside(&self) -> Option<&Aside> {
        self.asides.get(self.here.as_ref()?)?.get(self.aside_at?)
    }

    fn draw_aside(&self, ui: &Main) {
        let (question, answer) = match self.shown_aside() {
            Some(a) => (a.question.clone(), a.answer.clone()),
            None => (
                self.aside_pending
                    .as_ref()
                    .map(|p| p.1.clone())
                    .unwrap_or_default(),
                self.aside_failed.clone(),
            ),
        };
        ui.set_aside_question(question.as_str().into());
        ui.set_aside_asked(model_of(
            view::markdown_rows(&question, "btw", true)
                .iter()
                .map(|r| ui_row(r, &self.accent))
                .collect(),
        ));
        ui.set_aside_rows(model_of(
            view::markdown_rows(&answer, "btw", false)
                .iter()
                .map(|r| ui_row(r, &self.accent))
                .collect(),
        ));
        let here = self.here.clone().unwrap_or_default();
        let kept = self.asides.get(&here).map_or(0, Vec::len);
        let pending = self.aside_pending.as_ref().is_some_and(|p| p.0 == here);
        let count = kept + usize::from(pending);
        let at = self.aside_at.unwrap_or(kept);
        ui.set_aside_older(at > 0 && count > 0);
        ui.set_aside_newer(at + 1 < count);
        ui.set_aside_position(if count > 1 {
            format!("{} of {count}", (at + 1).min(count)).into()
        } else {
            SharedString::new()
        });
        self.draw_aside_status(ui);
    }

    fn draw_aside_status(&self, ui: &Main) {
        let status = match &self.aside_pending {
            Some((_, _, since)) if self.aside_at.is_none() => {
                let model = Self::name_of(&self.models, &self.model_here());
                let context = ui.get_sidebar().context.to_string();
                let reading = match context.split_once(" of ") {
                    Some((used, _)) if used != "0" => format!("{used} tokens of conversation"),
                    _ => "the conversation".to_owned(),
                };
                format!(
                    "{model} is reading {reading}\n{}s so far",
                    since.elapsed().as_secs()
                )
            }
            _ => String::new(),
        };
        ui.set_aside_status(status.into());
    }

    fn keep_last_reply(&mut self) {
        if !self.config.breadpad.notes {
            return self.say("Keeping breadpad notes is switched off in config.toml");
        }
        let Some(reply) = self.last_reply() else {
            return self.say("There is no reply to keep yet");
        };
        match integrations::keep_note(&reply, "note") {
            Ok(_) => self.say("Kept the reply as a breadpad note"),
            Err(e) => self.say(&e),
        }
    }

    fn attach_path(&mut self, path: &std::path::Path) {
        if !path.is_file() {
            return;
        }
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "file".into());
        let uri = integrations::uri_from_path(path);
        if self.attached.iter().any(|(u, _)| u == &uri) {
            return;
        }
        self.attached.push((uri, name));
        self.draw_prompt();
        self.record();
    }

    fn pick_attachments(&mut self) {
        let here = self.here.clone();
        let folder = std::path::PathBuf::from(self.folder_here());
        self.say("Choosing files in Files");
        self.ask(
            move |_| Ok(integrations::pick_files(&folder, "Attach files")),
            move |app, picked| {
                if app.here != here {
                    return app.say("Session changed; no files attached");
                }
                if let Some(paths) = picked
                    && !paths.is_empty()
                {
                    for path in paths {
                        app.attach_path(&path);
                    }
                    let n = app.attached.len();
                    app.say(&format!("{n} files attached"));
                }
            },
        );
    }

    /// Files, pictures or text dropped from another app, such as the shelf.
    pub fn dropped(&mut self, data: DataTransfer) {
        let paths: Vec<std::path::PathBuf> = data
            .file_paths()
            .map(|all| all.map(|p| p.to_path_buf()).collect())
            .unwrap_or_default();
        if !paths.is_empty() {
            for path in &paths {
                self.attach_path(path);
            }
            return;
        }
        if let Ok(image) = data.image()
            && let Some(buffer) = image.to_rgba8()
            && let Some(path) =
                integrations::save_dropped_png(buffer.width(), buffer.height(), buffer.as_bytes())
        {
            self.attach_path(&path);
            return;
        }
        if let Ok(text) = data.plain_text() {
            let text = text.trim();
            if text.is_empty() {
                return;
            }
            let path = std::path::Path::new(text);
            if path.is_file() {
                self.attach_path(path);
                return;
            }
            if let Some(ui) = self.ui.upgrade() {
                let old = ui.get_draft();
                let next = if old.is_empty() {
                    text.to_owned()
                } else {
                    format!("{old} {text}")
                };
                ui.set_draft(next.as_str().into());
                self.draw_prompt();
            }
        }
    }

    fn draw_sidebar(&mut self) {
        let Some(ui) = self.ui.upgrade() else { return };
        let active = self.active_items();
        self.draw_sidebar_for(&ui, &active);
    }

    fn draw_sidebar_for(&mut self, ui: &Main, active: &[Active]) {
        let changes = self.current_changes();
        let files: Vec<Item> = changes
            .iter()
            .map(|c| {
                item(
                    c.path.as_str(),
                    base_name(&c.path),
                    format!("+{} -{}", c.additions, c.deletions),
                )
            })
            .collect();
        let todos: Vec<Todo> = self
            .todos_here()
            .into_iter()
            .map(|t| Todo {
                id: t.id.into(),
                text: t.text.into(),
                done: t.done,
            })
            .collect();
        let open = self.here.as_ref().and_then(|id| self.open.get(id));
        let model = self.model_here();
        let limit = self
            .found_model(&model)
            .and_then(|m| m["limit"]["context"].as_u64())
            .unwrap_or(0);
        let context = open.map_or(0, |o| o.session.context());
        let guard = open.and_then(|o| o.guard.as_ref());
        let mode = guard.map(|g| text(&g["mode"])).unwrap_or_default();
        let on = self
            .mcp
            .iter()
            .filter(|m| m["status"]["status"] == "connected")
            .count();
        let fine = |m: &Value| matches!(text(&m["status"]["status"]), "connected" | "disabled");
        let servers: Vec<Server> = self
            .mcp
            .iter()
            .filter(|m| self.mcp_open || !fine(m))
            .map(|m| {
                let status = text(&m["status"]["status"]);
                Server {
                    name: text(&m["name"]).into(),
                    state: match status {
                        "connected" => "On".into(),
                        "disabled" => "Off".into(),
                        "needs_auth" => "Sign in".into(),
                        other => capital(other).into(),
                    },
                    attention: !fine(m),
                }
            })
            .collect();
        let children: Vec<Item> = open
            .map(|o| {
                o.children
                    .iter()
                    .map(|c| {
                        let id = text(&c["id"]);
                        let note = if self.active.contains(id) {
                            "Working".into()
                        } else {
                            capital(text(&c["outcome"]))
                        };
                        item(id, text(&c["title"]), note)
                    })
                    .collect()
            })
            .unwrap_or_default();
        ui.set_sidebar(Sidebar {
            title: self
                .here
                .as_deref()
                .map_or_else(|| "New session".into(), |id| self.title_of(id))
                .into(),
            folder: short(&self.folder_here()).into(),
            used: (context * 100).checked_div(limit).unwrap_or(0) as i32,
            context: match (limit, context) {
                (0, 0) => SharedString::new(),
                (0, n) => format!("{} tokens", thousands(n)).into(),
                _ => format!("{} of {} tokens", thousands(context), thousands(limit)).into(),
            },
            guard: mode.into(),
            guard_note: guard_say(mode).into(),
            active: model_of(active.to_vec()),
            todos: model_of(todos),
            files: model_of(files),
            subagents: model_of(children),
            limits: model_of(self.limits.clone()),
            mcp: model_of(servers),
            mcp_on: if self.mcp.is_empty() {
                SharedString::new()
            } else {
                format!("{on} of {}", self.mcp.len()).into()
            },
        });
        ui.set_show_sidebar(self.sidebar);
    }

    fn draw_prompt(&mut self) {
        let Some(ui) = self.ui.upgrade() else { return };
        let open = self.here.as_ref().and_then(|id| self.open.get(id));
        let model = self.model_here();
        let provider = text(&model["providerID"]);
        let variant = text(&model["variant"]);
        let guard = open
            .and_then(|o| o.guard.as_ref())
            .map(|g| capital(text(&g["mode"])))
            .unwrap_or_default();
        let queued: Vec<Item> = open
            .map(|o| {
                o.session
                    .queued
                    .iter()
                    .map(|(id, said)| item(id.as_str(), said.as_str(), ""))
                    .collect()
            })
            .unwrap_or_default();
        let attached: Vec<SharedString> =
            self.attached.iter().map(|a| a.1.as_str().into()).collect();
        ui.set_prompt(Prompt {
            agent: capital(&self.agent_here()).into(),
            model: Self::name_of(&self.models, &model).into(),
            variant: if variant == "default" {
                SharedString::new()
            } else {
                capital(variant).into()
            },
            provider: self
                .providers
                .get(provider)
                .map_or(provider, String::as_str)
                .into(),
            guard: guard.into(),
            wins: open.map_or(0, |o| o.session.wins as i32),
            busy: self
                .here
                .as_ref()
                .is_some_and(|id| self.active.contains(id)),
            hint: if ui.get_draft().starts_with('!') {
                "shell".into()
            } else {
                SharedString::new()
            },
            attached: model_of(attached),
            queued: model_of(queued),
            active: self.active_items().len() as i32,
        });
    }

    fn draw_asks(&mut self) {
        let Some(ui) = self.ui.upgrade() else { return };
        let field = self
            .here
            .as_ref()
            .and_then(|id| self.asks.form(id))
            .map(|form| (text(&form["id"]).to_owned(), self.chosen_field(form)));
        if self.choice_field != field {
            self.chosen.clear();
            self.choice_field = field;
        }
        let mut ask = Ask::default();
        if let Some(id) = &self.here {
            if let Some(p) = self.asks.permission(id) {
                let list = |v: &Value| {
                    v.as_array()
                        .into_iter()
                        .flatten()
                        .map(text)
                        .collect::<Vec<_>>()
                        .join("\n")
                };
                let action = text(&p["action"]);
                ask.kind = "permission".into();
                ask.title = match action {
                    "shell" => "Run this command?".into(),
                    "edit" => "Make this edit?".into(),
                    other => format!("Allow {other}?").into(),
                };
                let patch = p["metadata"]["diff"]
                    .as_str()
                    .or_else(|| p["metadata"]["patch"].as_str());
                let request = text(&p["id"]).to_owned();
                let session = text(&p["sessionID"]).to_owned();
                let messages = self
                    .open
                    .get(&session)
                    .map_or(&[][..], |o| o.session.messages.as_slice());
                let command = shell_command(p, messages)
                    .or_else(|| self.permission_details.get(&request)?.as_deref());
                ask.request = request.as_str().into();
                ask.blocked = action == "shell" && command.is_none();
                ask.detail = if action == "shell" {
                    command
                        .unwrap_or("Command unavailable. Approval disabled.")
                        .into()
                } else if let Some(diff) = patch {
                    format!("{}\n{diff}", list(&p["resources"])).into()
                } else {
                    list(&p["resources"]).into()
                };
                if ask.blocked && !self.permission_details.contains_key(&request) {
                    self.permission_details.insert(request.clone(), None);
                    let pending = p.clone();
                    self.ask(
                        move |api| {
                            let page = api.data(&format!(
                                "/api/session/{session}/message?limit={PAGE}&order=desc"
                            ))?;
                            Ok(shell_command(
                                &pending,
                                page.as_array().map_or(&[][..], Vec::as_slice),
                            )
                            .map(str::to_owned))
                        },
                        move |app, detail| {
                            if let Some(slot) = app.permission_details.get_mut(&request) {
                                *slot = detail;
                                app.draw_asks();
                                app.record();
                            }
                        },
                    );
                }
                ask.why = text(&p["message"]).into();
                ask.rule = list(&p["save"]).replace('\n', ", ").into();
            } else if let Some(form) = self.asks.form(id) {
                let field = &form["fields"][self.chosen_field(form)];
                ask.kind = "question".into();
                let title = [&field["description"], &field["title"], &form["title"]]
                    .into_iter()
                    .map(text)
                    .find(|t| !t.is_empty())
                    .unwrap_or("The agent has a question");
                ask.title = title.into();
                ask.many = field["type"] == "multiselect";
                ask.custom = field["options"].is_null() || field["custom"] == true;
                let choices: Vec<Item> = options_of(field)
                    .into_iter()
                    .map(|(value, label, about)| {
                        let mut one = item(value.as_str(), label, about);
                        one.on = self.chosen.contains(&value);
                        one
                    })
                    .collect();
                ask.choices = model_of(choices);
            }
        }
        ui.set_ask(ask);
    }

    /// Which field of a form is being asked. Answers so far are kept in order.
    fn chosen_field(&self, form: &Value) -> usize {
        self.answers_of(form).len().min(
            form["fields"]
                .as_array()
                .map_or(0, |f| f.len().saturating_sub(1)),
        )
    }

    fn answers_of(&self, form: &Value) -> Vec<Value> {
        self.drafts
            .get(text(&form["id"]))
            .and_then(|a| serde_json::from_str(a).ok())
            .unwrap_or_default()
    }

    pub fn draw(&mut self) {
        self.dirty = false;
        let Some(ui) = self.ui.upgrade() else { return };
        let tabs: Vec<Tab> = self
            .tabs
            .iter()
            .map(|id| Tab {
                id: id.as_str().into(),
                title: self.title_of(id).into(),
                state: self.state_of(id),
                here: self.here.as_ref() == Some(id),
            })
            .collect();
        let mut tabs = tabs;
        if self.here.is_none() {
            tabs.push(Tab {
                id: "".into(),
                title: "New session".into(),
                state: 0,
                here: true,
            });
        }
        ui.set_tabs(model_of(tabs));
        ui.set_session_id(self.here.as_deref().unwrap_or_default().into());
        ui.set_nav(model_of(self.nav_rows()));
        ui.set_show_sessions(self.sessions_open);
        self.draw_rows(false);
        let fresh = self.here.as_ref().is_none_or(|id| {
            self.open
                .get(id)
                .is_some_and(|o| o.loaded && o.session.messages.is_empty())
        });
        ui.set_fresh(fresh);
        if fresh {
            let folder = short(&self.folder_here());
            let mut model = Self::name_of(&self.models, &self.model_here());
            if model.is_empty() {
                model = "OpenCode default".into();
            }
            ui.set_fresh_note(format!("{folder}  ·  {model}").into());
            let start = |id: &str, icon: &str, what: &str, note: String| {
                let mut one = item(id, what, note);
                one.group = icon.into();
                one
            };
            ui.set_starts(model_of(vec![
                start(
                    "sessions",
                    "undo",
                    "Go back to a session",
                    format!("{} sessions", self.list.len()),
                ),
                start("move", "folder", "Work somewhere else", folder),
                start("models", "bolt", "Change the model", model),
                start(
                    "skills",
                    "note",
                    "Use a skill",
                    format!("{} skills", self.skills.len()),
                ),
            ]));
        }
        self.draw_sidebar();
        self.draw_prompt();
        self.draw_asks();
        self.record();
    }

    #[cfg(not(debug_assertions))]
    fn record(&self) {}

    #[cfg(debug_assertions)]
    pub fn active_position(&mut self, id: String, x: f32, y: f32) {
        self.positions.insert(id, (x, y));
        self.record();
    }

    /// For the window test: what is shown, written where BREADCODE_STATE says.
    #[cfg(debug_assertions)]
    fn record(&self) {
        let (Some(path), Some(ui)) = (std::env::var_os("BREADCODE_STATE"), self.ui.upgrade())
        else {
            return;
        };
        let rows: Vec<Value> = self
            .rows
            .iter()
            .map(|r| json!({"kind": r.kind, "title": r.title, "text": r.text, "note": r.note, "open": r.open}))
            .collect();
        let ask = ui.get_ask();
        let state = json!({
            "here": self.here,
            "model": self.model_here()["id"],
            "provider": self.model_here()["providerID"],
            "tabs": self.tabs,
            "rows": rows,
            "ask": {"kind": ask.kind.as_str(), "title": ask.title.as_str(), "detail": ask.detail.as_str()},
            "busy": self.here.as_ref().is_some_and(|id| self.active.contains(id)),
            "queued": ui.get_prompt().queued.row_count(),
            "guard": ui.get_sidebar().guard.as_str(),
            "dialog": self.dialog.kind,
            "dialog_title": self.dialog.title,
            "items": self.dialog.shown.iter().map(|&n| self.dialog.all[n].0.text.to_string()).collect::<Vec<_>>(),
            "draft": ui.get_draft().as_str(),
            "attachments": self.attached.len(),
            "suggestions": self.suggestions.len(),
            "suggestions_list": self.suggestions.iter().map(|i| i.text.as_str()).collect::<Vec<_>>(),
            "active": self.active_items().iter().map(|a| json!({"kind": a.kind.as_str(), "id": a.id.as_str(), "title": a.title.as_str(), "note": a.note.as_str()})).collect::<Vec<_>>(),
            "shell_output": self.shell_output,
            "sessions_open": self.sessions_open,
            "leader":self.leader,
            "positions":self.positions,
            "decoded":self.pictures.len(),
            "following": ui.get_following(),
            "at_end": ui.get_at_end(),
            "nav": ui.get_nav().iter().map(|n| json!({"kind": n.kind.as_str(), "id": n.id.as_str(), "title": n.title.as_str()})).collect::<Vec<_>>(),
            "todos": ui.get_sidebar().todos.iter().map(|t| json!({"text": t.text.as_str(), "done": t.done})).collect::<Vec<_>>(),
            "files": ui.get_sidebar().files.iter().map(|f| json!({"path": f.id.as_str(), "text": f.text.as_str(), "note": f.note.as_str()})).collect::<Vec<_>>(),
            "diff_text": self.diff_text,
            "aside_question": ui.get_aside_question().as_str(),
            "aside_status": ui.get_aside_status().as_str(),
            "aside_position": ui.get_aside_position().as_str(),
            "aside_answer": self.shown_aside().map_or("", |a| a.answer.as_str()),
            "attached_names": ui.get_prompt().attached.iter().map(|a| a.to_string()).collect::<Vec<_>>(),
            "config_picker": self.config.breadbin.picker,
            "font": ui.global::<crate::Theme>().get_font().to_string(),
        });
        let _ = std::fs::write(path, state.to_string());
    }

    fn viewed(&self, id: &str) {
        let Some(time) = self.info(id).map(|s| &s["time"]) else {
            return;
        };
        let Some(idle) = time["idle"].as_u64() else {
            return;
        };
        if time["viewed"].as_u64() >= Some(idle) {
            return;
        }
        let id = id.to_owned();
        self.tell(move |api| api.post(&format!("/api/session/{id}/view"), &json!({"idle":idle})));
    }

    fn keep_draft(&mut self) {
        if let Some(ui) = self.ui.upgrade() {
            let key = self.here.clone().unwrap_or_default();
            self.draft_files
                .insert(key.clone(), std::mem::take(&mut self.attached));
            self.drafts.insert(key, ui.get_draft().into());
        }
    }

    fn show_draft(&mut self) {
        self.history_at = None;
        self.hide_suggestions();
        if let Some(ui) = self.ui.upgrade() {
            let key = self.here.clone().unwrap_or_default();
            self.attached = self.draft_files.remove(&key).unwrap_or_default();
            ui.set_draft(
                self.drafts
                    .get(&key)
                    .map(String::as_str)
                    .unwrap_or_default()
                    .into(),
            );
            self.draw_prompt();
            ui.invoke_focus_prompt();
            ui.invoke_to_end();
        }
    }

    pub fn go(&mut self, id: &str) {
        if id.is_empty() {
            return;
        }
        self.keep_draft();
        self.open_tab(id);
    }

    fn open_tab(&mut self, id: &str) {
        self.close_drawer();
        if !self.tabs.iter().any(|t| t == id) {
            self.tabs.push(id.to_owned());
        }
        self.here = Some(id.to_owned());
        self.restored = true;
        if let Err(e) = keep_tabs(&self.tabs).and_then(|_| keep_here(Some(id))) {
            self.say(&format!("Could not save tabs: {e}"));
        }
        self.history_at = None;
        self.pictures.clear();
        self.image_order.clear();
        self.image_queue.clear();
        self.zoom = None;
        self.rows.clear();
        self.model_rows.set_vec(Vec::new());
        self.chosen.clear();
        self.escaped = None;
        self.load(id);
        self.restore_inbox(id);
        self.sync_folder();
        self.load_waiting();
        self.load_shells();
        self.draw();
        self.show_draft();
    }

    fn new_session(&mut self) {
        self.close_drawer();
        self.restored = true;
        self.keep_draft();
        self.folder = self.folder_here();
        self.agent = self.agent_here();
        self.model = self.model_here();
        self.here = None;
        if let Err(e) = keep_here(None) {
            self.say(&format!("Could not save tabs: {e}"));
        }
        self.pictures.clear();
        self.image_order.clear();
        self.image_queue.clear();
        self.zoom = None;
        self.shells.clear();
        self.shell_open = None;
        self.rows.clear();
        self.model_rows.set_vec(Vec::new());
        self.draw();
        self.show_draft();
    }

    fn forget(&mut self, id: &str) {
        self.list.retain(|s| s["id"] != id);
        self.sessions.retain(|s| s["id"] != id);
        self.active.remove(id);
        self.asks.permissions.retain(|p| p["sessionID"] != id);
        self.asks.forms.retain(|p| p["sessionID"] != id);
        if self.here.as_deref() == Some(id) {
            self.pictures.clear();
        }
        self.close(id);
        self.open.remove(id);
        self.drafts.remove(id);
        self.draft_files.remove(id);
    }

    fn close(&mut self, id: &str) {
        if id.is_empty() {
            if let Some(last) = self.tabs.last().cloned() {
                self.go(&last);
            }
            return;
        }
        let Some(at) = self.tabs.iter().position(|t| t == id) else {
            return;
        };
        self.tabs.remove(at);
        if let Err(e) = keep_tabs(&self.tabs) {
            self.say(&format!("Could not save tabs: {e}"));
        }
        self.open.remove(id);
        if self.here.as_deref() == Some(id) {
            match self
                .tabs
                .get(at.min(self.tabs.len().saturating_sub(1)))
                .cloned()
            {
                Some(next) => self.go(&next),
                None => self.new_session(),
            }
        } else {
            self.draw();
        }
    }

    fn near(&mut self, by: isize) {
        let count = self.tabs.len() as isize;
        if count == 0 {
            return;
        }
        let at = self
            .tabs
            .iter()
            .position(|t| Some(t) == self.here.as_ref())
            .unwrap_or(0) as isize;
        let next = self.tabs[((at + by).rem_euclid(count)) as usize].clone();
        self.go(&next);
    }

    fn hide_suggestions(&mut self) {
        self.suggest_files = false;
        self.suggestions.clear();
        self.suggestion = 0;
        if let Some(ui) = self.ui.upgrade() {
            ui.set_suggestions(ModelRc::default());
            ui.set_suggestion(0);
        }
    }

    fn suggest(&mut self) {
        self.hide_suggestions();
        let Some(ui) = self.ui.upgrade() else { return };
        let draft = ui.get_draft();
        if let Some(at) = draft
            .rfind('@')
            .filter(|&i| i == 0 || draft.as_bytes()[i - 1].is_ascii_whitespace())
        {
            let query = &draft[at + 1..];
            if query.contains(char::is_whitespace) {
                return;
            }
            self.suggest_files = true;
            self.suggest_seq = self.suggest_seq.wrapping_add(1);
            let seq = self.suggest_seq;
            let folder = api::at(&self.folder_here());
            let q = api::escape(query);
            self.ask(
                move |api| {
                    api.data(&format!(
                        "/api/fs/find?{folder}&query={q}&type=file&limit=12"
                    ))
                },
                move |app, found| {
                    if app.suggest_seq != seq || !app.suggest_files {
                        return;
                    }
                    let prefix_at = app
                        .ui
                        .upgrade()
                        .map(|ui| ui.get_draft().find('@').unwrap_or(0))
                        .unwrap_or(0);
                    let query_now = app
                        .ui
                        .upgrade()
                        .map(|ui| ui.get_draft().chars().skip(prefix_at).collect::<String>())
                        .unwrap_or_default();
                    let _ = query_now;
                    app.suggestions = found
                        .as_array()
                        .into_iter()
                        .flatten()
                        .map(|e| item(text(&e["path"]), text(&e["path"]), "file"))
                        .collect();
                    app.suggestion = 0;
                    if let Some(ui) = app.ui.upgrade() {
                        ui.set_suggestions(model_of(app.suggestions.clone()));
                        ui.set_suggestion(0);
                    }
                    app.record();
                },
            );
            return;
        }
        let Some(prefix) = draft
            .strip_prefix('/')
            .filter(|p| !p.contains(char::is_whitespace))
        else {
            return;
        };
        let mut seen = HashSet::new();
        let choices = OWN
            .iter()
            .map(|c| (c.slash, c.name))
            .chain(SLASH_ALIASES.iter().map(|(alias, what)| {
                let name = OWN.iter().find(|c| c.what == *what).map_or("", |c| c.name);
                (*alias, name)
            }))
            .chain(
                self.commands
                    .iter()
                    .map(|c| (text(&c["name"]), text(&c["description"]))),
            )
            .chain(
                self.skills
                    .iter()
                    .map(|c| (text(&c["id"]), text(&c["description"]))),
            );
        self.suggestions = choices
            .filter(|(name, _)| !name.is_empty() && name.starts_with(prefix) && seen.insert(*name))
            .map(|(name, about)| item(name, format!("/{name}"), about))
            .collect();
        self.suggestions.sort_by_key(|c| c.id.as_str() != prefix);
        ui.set_suggestions(model_of(self.suggestions.clone()));
        self.record();
    }

    fn complete(&mut self, name: &str, submit: bool) {
        let files = self.suggest_files;
        self.suggest_files = false;
        self.hide_suggestions();
        if let Some(ui) = self.ui.upgrade() {
            if files {
                let draft = ui.get_draft();
                if let Some(at) = draft.rfind('@') {
                    let next = format!("{}@{} ", &draft[..at], name);
                    let end = next.len() as i32;
                    ui.set_draft(next.into());
                    ui.invoke_focus_prompt();
                    ui.invoke_set_cursor(end);
                    self.record();
                }
                return;
            }
            ui.set_draft(format!("/{name} ").into());
            ui.invoke_focus_prompt();
            ui.invoke_set_cursor(name.len() as i32 + 2);
            if submit {
                self.send();
            }
        }
    }

    fn send(&mut self) {
        self.hide_suggestions();
        let Some(ui) = self.ui.upgrade() else { return };
        let draft = ui.get_draft().to_string();
        let said = draft.trim().to_owned();
        let key = self.here.clone().unwrap_or_default();
        if self.sending.contains(&key) {
            return self.say("Still sending the previous message");
        }
        if said.is_empty() && self.attached.is_empty() {
            return;
        }
        if !said.starts_with('/')
            && let Some(form) = self
                .here
                .as_ref()
                .and_then(|id| self.asks.form(id))
                .cloned()
        {
            return self.answered(&form, Value::String(said));
        }
        if self.history.len() >= 200 {
            self.history.remove(0);
        }
        self.history.push(said.clone());
        self.history_at = None;
        ui.set_draft(SharedString::new());
        let then = if let Some(command) = said.strip_prefix('!') {
            (Then::Shell, command.trim().to_owned())
        } else if let Some(rest) = said.strip_prefix('/') {
            let (name, args) = rest.split_once(' ').unwrap_or((rest, ""));
            if name == "btw" {
                if args.trim().is_empty() {
                    return self.open_aside();
                }
                return self.ask_btw(args.trim());
            }
            if name == "jev-mode" && !args.is_empty() {
                return match args.trim() {
                    mode @ ("autonomous" | "supervised" | "default") => self.set_guard(mode),
                    _ => self.say("Use supervised, autonomous or default"),
                };
            }
            if let Some(own) = slash_own(name) {
                return self.run(own.what, "");
            }
            if !self.commands.iter().any(|c| c["name"] == name)
                && !self.skills.iter().any(|s| s["id"] == name)
            {
                ui.set_draft(said.as_str().into());
                return self.say(&format!("There is no command called /{name}"));
            }
            (Then::Command(name.to_owned()), args.to_owned())
        } else {
            (Then::Send, said)
        };
        let attachments = std::mem::take(&mut self.attached);
        let files: Vec<Value> = attachments
            .iter()
            .map(|(uri, name)| json!({"uri": uri, "name": name}))
            .collect();
        let skill = matches!(&then.0, Then::Command(n) if !self.commands.iter().any(|c| c["name"] == n.as_str()));
        let here = self.here.clone();
        let folder = self.folder_here();
        let agent = self.agent_here();
        let model = self.model_here();
        self.sending.insert(key.clone());
        let success_key = key.clone();
        let created = std::sync::Arc::new(std::sync::OnceLock::new());
        let retry = created.clone();
        self.request(
            move |api| {
                let id = match here {
                    Some(id) => id,
                    None => {
                        let mut body = json!({"location": {"directory": folder}, "agent": agent});
                        if model.is_object() {
                            body["model"] = model;
                        }
                        let made = api.post("/api/session", &body)?;
                        let id = made["data"]["id"]
                            .as_str()
                            .filter(|s| !s.is_empty())
                            .ok_or_else(|| api::Error("Missing session ID".into()))?
                            .to_owned();
                        let _ = created.set(id.clone());
                        id
                    }
                };
                let (kind, said) = then;
                let at = format!("/api/session/{id}");
                match kind {
                    Then::Shell => api.post(&format!("{at}/shell"), &json!({"command": said}))?,
                    Then::Command(name) if skill => api.post(
                        &format!("/api/experimental/session/{id}/skill"),
                        &json!({"id": name}),
                    )?,
                    Then::Command(name) => api.post(
                        &format!("{at}/command"),
                        &json!({"name": name, "text": said, "files": files, "delivery":"steer"}),
                    )?,
                    Then::Send => api.post(
                        &format!("{at}/prompt"),
                        &json!({"text": said, "files": files, "delivery":"steer"}),
                    )?,
                };
                Ok(id)
            },
            move |app, id| {
                app.sending.remove(&success_key);
                if app.here.as_deref().unwrap_or_default() != success_key {
                    app.load_list();
                    return;
                }
                if app.here.is_none() {
                    app.load_list();
                    app.adopt_session(&id);
                } else {
                    app.load(&id);
                }
                if let Some(ui) = app.ui.upgrade() {
                    ui.invoke_to_end();
                }
            },
            move |app, e| {
                app.sending.remove(&key);
                if app.here.as_deref().unwrap_or_default() == key {
                    app.keep_draft();
                }
                let newer = app.drafts.entry(key.clone()).or_default();
                if !newer.is_empty() {
                    newer.insert(0, '\n');
                }
                newer.insert_str(0, &draft);
                app.draft_files
                    .entry(key.clone())
                    .or_default()
                    .splice(..0, attachments);
                if app.here.as_deref().unwrap_or_default() == key {
                    app.show_draft();
                }
                if let Some(id) = retry.get() {
                    app.load_list();
                    if app.here.is_none() {
                        app.adopt_session(id);
                    }
                }
                app.say(&format!("Send failed; draft restored: {}", e.0));
                app.draw();
            },
        );
        self.draw_prompt();
    }

    fn adopt_session(&mut self, id: &str) {
        self.drafts.remove("");
        self.draft_files.remove("");
        self.here = Some(id.to_owned());
        self.keep_draft();
        self.open_tab(id);
    }

    fn reply(&mut self, decision: &str) {
        let Some(request) = self
            .here
            .as_ref()
            .and_then(|id| self.asks.permission(id))
            .cloned()
        else {
            return;
        };
        let (session, id) = (
            text(&request["sessionID"]).to_owned(),
            text(&request["id"]).to_owned(),
        );
        if decision != "reject"
            && self.ui.upgrade().is_none_or(|ui| {
                let shown = ui.get_ask();
                shown.blocked || shown.request.as_str() != id
            })
        {
            return self.say("Review the command before approving");
        }
        self.waiting_epoch += 1;
        // Gone at once, so that a second press cannot answer the next one.
        self.asks.answered(&id);
        let decision = decision.to_owned();
        let api = self.api.clone();
        std::thread::spawn(move || {
            let answer = api.post(
                &format!("/api/session/{session}/permission/{id}/reply"),
                &json!({"decision": decision}),
            );
            if let Err(e) = answer {
                back(move |app| {
                    app.say(&format!("Not answered: {}", e.0));
                    app.load_waiting();
                });
            }
        });
        self.draw();
    }

    fn choose(&mut self, value: &str) {
        let Some(form) = self
            .here
            .as_ref()
            .and_then(|id| self.asks.form(id))
            .cloned()
        else {
            return;
        };
        let field = &form["fields"][self.chosen_field(&form)];
        if field["type"] == "multiselect" {
            match self.chosen.iter().position(|c| c == value) {
                Some(at) => {
                    self.chosen.remove(at);
                }
                None => self.chosen.push(value.to_owned()),
            }
            return self.draw_asks();
        }
        let answer = match text(&field["type"]) {
            "boolean" => Value::Bool(value == "true"),
            _ => Value::String(value.to_owned()),
        };
        self.answered(&form, answer);
    }

    fn answered(&mut self, form: &Value, answer: Value) {
        let field = &form["fields"][self.chosen_field(form)];
        let answer = match (text(&field["type"]), answer) {
            ("integer", Value::String(s)) => match s.trim().parse::<i64>() {
                Ok(n) => json!(n),
                Err(_) => return self.say("Enter a whole number in range"),
            },
            ("number", Value::String(s)) => match s.trim().parse::<f64>() {
                Ok(n) if n.is_finite() => json!(n),
                _ => return self.say("Enter a finite number"),
            },
            ("boolean", Value::String(s)) => match s.trim().to_lowercase().as_str() {
                "yes" | "true" | "y" => Value::Bool(true),
                "no" | "false" | "n" => Value::Bool(false),
                _ => return self.say("Enter yes or no"),
            },
            ("multiselect", Value::String(s)) => json!([s]),
            (_, other) => other,
        };
        let mut answers = self.answers_of(form);
        answers.push(answer);
        self.chosen.clear();
        let fields = form["fields"].as_array().cloned().unwrap_or_default();
        let id = text(&form["id"]).to_owned();
        if answers.len() < fields.len() {
            if let Some(ui) = self.ui.upgrade() {
                ui.set_draft(SharedString::new());
            }
            self.drafts.insert(id, Value::from(answers).to_string());
            return self.draw_asks();
        }
        let all: serde_json::Map<String, Value> = fields
            .iter()
            .zip(answers)
            .map(|(f, a)| (text(&f["key"]).to_owned(), a))
            .collect();
        let session = text(&form["sessionID"]).to_owned();
        self.submit_form(session, id, Some(json!({"answer":all})));
    }

    fn submit_form(&mut self, session: String, id: String, body: Option<Value>) {
        if !self.pending_forms.insert(id.clone()) {
            return;
        }
        let path = format!("/api/session/{session}/form/{id}");
        let failed = id.clone();
        let typed = body
            .as_ref()
            .and_then(|_| self.ui.upgrade())
            .map(|ui| ui.get_draft().to_string());
        let here = self.here.clone();
        self.request(
            move |api| match body {
                Some(b) => api.post(&format!("{path}/reply"), &b),
                None => api.delete(&path),
            },
            move |app, _| {
                app.pending_forms.remove(&id);
                app.drafts.remove(&id);
                app.waiting_epoch += 1;
                app.asks.answered(&id);
                if app.here == here
                    && let Some(ui) = app.ui.upgrade()
                    && typed.as_deref() == Some(ui.get_draft().as_str())
                {
                    ui.set_draft(SharedString::new());
                }
                app.draw();
            },
            move |app, e| {
                app.pending_forms.remove(&failed);
                app.say(&e.0);
                app.load_waiting();
                app.draw();
            },
        );
    }

    fn set_guard(&mut self, mode: &str) {
        let Some(id) = self.here.clone() else {
            return self.say("Send a prompt first: the mode is set per session");
        };
        let mode = mode.to_owned();
        let asked = id.clone();
        self.ask(
            move |api| {
                api.rpc(
                    "jev-guard",
                    "setMode",
                    json!({"sessionID": asked, "mode": mode}),
                )
            },
            move |app, status| {
                if let Some(open) = app.open.get_mut(&id) {
                    open.guard = Some(status);
                }
                app.draw();
                if app.dialog.kind == "guard" {
                    app.guard();
                }
            },
        );
    }

    fn guard(&mut self) {
        let Some(status) = self
            .here
            .as_ref()
            .and_then(|id| self.open.get(id))
            .and_then(|o| o.guard.clone())
        else {
            return self.say("No guard for this session");
        };
        self.ask(
            |api| api.rpc("jev-guard", "stats", json!({})),
            move |app, found| {
                let Some(ui) = app.ui.upgrade() else { return };
                let stats = &found["stats"];
                let count = |k: &str| thousands(stats[k].as_u64().unwrap_or(0));
                let sums: Vec<Item> = [
                    ("Allowed", "allowed"),
                    ("Denied", "autoDenied"),
                    ("Asked you", "prompted"),
                    ("Not judged", "unclassified"),
                ]
                .iter()
                .map(|(name, key)| item("", *name, count(key)))
                .collect();
                let recent: Vec<(Item, Act)> = stats["recent"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .rev()
                    .map(|e| {
                        let verdict = match text(&e["verdict"]) {
                            "allow" => "Allowed",
                            "deny" => "Denied",
                            "mode-deny" => "Denied, autonomous",
                            "hard-deny" => "Blocked",
                            "escalate" => "Asked you",
                            "routine-edit" => "Allowed, routine edit",
                            "policy-preserved" => "Allowed, not judged",
                            other => other,
                        };
                        (
                            item("", text(&e["action"]), verdict),
                            Act::Run("", String::new()),
                        )
                    })
                    .collect();
                let mode = text(&status["mode"]);
                ui.set_stats(model_of(sums));
                ui.set_guard_say(format!("{}.", guard_say(mode)).into());
                ui.set_guard_own(match text(&status["scope"]) {
                    "session" => "Set for this session.".into(),
                    "parent" => "Taken from the session that started this one.".into(),
                    _ => format!(
                        "This session follows the default, {}.",
                        text(&status["default"])
                    )
                    .into(),
                });
                app.dialog = Dialog {
                    kind: "guard",
                    title: "Guard".into(),
                    all: recent,
                    ..Dialog::default()
                };
                app.filter("");
            },
        );
    }

    fn models_dialog(&mut self, query: &str) {
        let current = self.model_here();
        let all = self
            .models
            .iter()
            .filter(|m| m["type"].as_str().is_none_or(|t| t == "chat") && m["enabled"] != false)
            .map(|m| {
                let provider = text(&m["providerID"]);
                let mut one = item("", text(&m["name"]), "");
                one.group = self
                    .providers
                    .get(provider)
                    .map_or(provider, String::as_str)
                    .into();
                one.on = m["id"] == current["id"] && m["providerID"] == current["providerID"];
                (
                    one,
                    Act::Model(provider.to_owned(), text(&m["id"]).to_owned()),
                )
            })
            .collect();
        self.list_dialog("Model", all);
        if !query.is_empty() {
            if let Some(ui) = self.ui.upgrade() {
                ui.set_query(query.into());
            }
            self.filter(query);
        }
    }

    fn list_dialog(&mut self, title: &str, all: Vec<(Item, Act)>) {
        let at = all.iter().position(|(i, _)| i.on).unwrap_or(0);
        self.dialog = Dialog {
            kind: "list",
            title: title.into(),
            all,
            at,
            ..Dialog::default()
        };
        if let Some(ui) = self.ui.upgrade() {
            ui.set_query(SharedString::new());
        }
        self.filter("");
        self.dialog.at = at;
        self.show_dialog();
    }

    fn entry(&mut self, title: &str, value: &str, entry: Entry) {
        self.list_dialog(title, Vec::new());
        self.dialog.entry = Some(entry);
        if let Some(ui) = self.ui.upgrade() {
            ui.set_query(value.into());
        }
    }

    fn filter(&mut self, query: &str) {
        let words: Vec<String> = query
            .to_lowercase()
            .split_whitespace()
            .map(str::to_owned)
            .collect();
        self.dialog.shown = self
            .dialog
            .all
            .iter()
            .enumerate()
            .filter(|(_, (i, _))| {
                let all = format!("{} {} {}", i.text, i.note, i.group).to_lowercase();
                words.iter().all(|w| all.contains(w))
            })
            .map(|(n, _)| n)
            .collect();
        self.dialog.at = 0;
        self.show_dialog();
    }

    fn show_dialog(&mut self) {
        let Some(ui) = self.ui.upgrade() else { return };
        let items: Vec<Item> = self
            .dialog
            .shown
            .iter()
            .map(|&n| self.dialog.all[n].0.clone())
            .collect();
        ui.set_items(model_of(items));
        ui.set_at(self.dialog.at as i32);
        ui.set_dialog_title(self.dialog.title.as_str().into());
        if !self.dialog.kind.is_empty() && ui.get_dialog().is_empty() {
            ui.set_toast(SharedString::new());
        }
        ui.set_dialog(self.dialog.kind.into());
        ui.set_shell_output(self.shell_output.as_str().into());
        ui.set_diff_lines(model_of(diff_lines(&self.diff_text)));
        if self.dialog.kind == "aside" {
            self.draw_aside(&ui);
        }
        self.record();
        match self.dialog.kind {
            "list" => ui.invoke_focus_dialog(),
            "" if !self.drawer_open() => ui.invoke_focus_prompt(),
            _ => ui.invoke_focus_keys(),
        }
    }

    fn shut(&mut self) {
        self.zoom = None;
        if let Some(ui) = self.ui.upgrade() {
            ui.set_picture(slint::Image::default());
        }
        self.dialog = Dialog::default();
        self.shell_open = None;
        self.shell_output.clear();
        self.diff_text.clear();
        self.aside_at = None;
        self.aside_failed.clear();
        self.show_dialog();
    }

    fn picked(&mut self, n: usize) {
        let Some(&n) = self.dialog.shown.get(n) else {
            return;
        };
        if self.dialog.kind != "list" {
            return;
        }
        let act = self.dialog.all[n].1.clone();
        self.shut();
        match act {
            Act::Run(what, arg) => self.run(what, &arg),
            Act::Model(provider, id) => {
                let model = json!({"providerID": provider, "id": id});
                self.choose_model(model);
            }
            Act::Variant(variant) => {
                let mut model = self.model_here();
                model["variant"] = variant.into();
                self.choose_model(model);
            }
            Act::Agent(agent) => self.choose_agent(agent),
            Act::Slash(name) => {
                if let Some(ui) = self.ui.upgrade() {
                    ui.set_draft(format!("/{name} ").into());
                    ui.invoke_set_cursor(name.len() as i32 + 2);
                }
            }
            Act::Jump(key) => {
                if let Some(index) = self
                    .rows
                    .iter()
                    .position(|r| r.kind == "prompt" && r.key == key)
                    && let Some(ui) = self.ui.upgrade()
                {
                    ui.invoke_jump(index as i32);
                    #[cfg(debug_assertions)]
                    slint::Timer::single_shot(Duration::from_millis(200), || {
                        with(|app| app.record())
                    });
                    self.record();
                }
            }
        }
    }

    fn choose_model(&mut self, model: Value) {
        self.model = model.clone();
        if let Some(id) = self.here.clone() {
            for info in self
                .list
                .iter_mut()
                .chain(&mut self.sessions)
                .filter(|s| s["id"] == id)
            {
                info["model"] = json!(model);
            }
            if self
                .selections
                .send((format!("/api/session/{id}/model"), json!({"model":model})))
                .is_err()
            {
                self.say("Selection worker unavailable");
            }
        }
        self.draw();
    }

    fn choose_agent(&mut self, agent: String) {
        self.agent = agent.clone();
        if let Some(id) = self.here.clone() {
            for info in self
                .list
                .iter_mut()
                .chain(&mut self.sessions)
                .filter(|s| s["id"] == id)
            {
                info["agent"] = json!(agent);
            }
            if self
                .selections
                .send((format!("/api/session/{id}/agent"), json!({"agent":agent})))
                .is_err()
            {
                self.say("Selection worker unavailable");
            }
        }
        self.draw();
    }

    fn primary(&self) -> Vec<&Value> {
        self.agents
            .iter()
            .filter(|a| a["mode"] != "subagent")
            .collect()
    }

    fn variants(&self) -> Vec<String> {
        let mut all = vec!["default".to_owned()];
        if let Some(model) = self.found_model(&self.model_here()) {
            all.extend(
                model["variants"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|v| text(&v["id"]).to_owned()),
            );
        }
        all
    }

    fn last_reply(&self) -> Option<String> {
        let open = self.open.get(self.here.as_deref()?)?;
        open.session.messages.iter().rev().find_map(|m| {
            let said: Vec<&str> = m["content"]
                .as_array()?
                .iter()
                .filter(|p| p["type"] == "text")
                .map(|p| text(&p["text"]))
                .collect();
            (m["type"] == "assistant" && !said.is_empty()).then(|| said.join("\n\n"))
        })
    }

    fn copy(&mut self, what: &str, name: &str) {
        match Command::new("wl-copy").stdin(Stdio::piped()).spawn() {
            Ok(mut child) => {
                use std::io::Write;
                let written = child.stdin.take().map(|mut s| s.write_all(what.as_bytes()));
                std::thread::spawn(move || child.wait());
                if matches!(written, Some(Ok(()))) {
                    return self.say(&format!("{name} copied"));
                }
                self.say("Could not copy");
            }
            Err(_) => self.say("Copying needs wl-copy"),
        }
    }

    fn attach(&mut self, path: &str) {
        let path = match path.trim().strip_prefix("~/") {
            Some(rest) => format!("{}/{rest}", home()),
            None => path.trim().to_owned(),
        };
        let path = std::path::Path::new(&self.folder_here()).join(path);
        if !path.is_file() {
            return self.say("There is no file there");
        }
        self.attach_path(&path);
    }

    /// Paste an image from the clipboard as an attachment.
    pub fn paste_image(&mut self) -> bool {
        let here = self.here.clone();
        if !has_program("wl-paste") {
            return false;
        }
        self.ask(
            |_| {
                if let Some(bytes) = clipboard("image")
                    && let Ok(fmt) = image::guess_format(&bytes)
                {
                    if bytes.len() > 20_000_000 {
                        return Err(api::Error("OpenCode accepts images up to 20 MB".into()));
                    }
                    return Ok(Paste::Image(
                        format!(
                            "data:{};base64,{}",
                            fmt.to_mime_type(),
                            BASE64_STANDARD.encode(bytes)
                        ),
                        fmt.extensions_str().first().copied().unwrap_or("img"),
                    ));
                }
                if let Some(files) = clipboard("text/uri-list") {
                    let paths = integrations::paths_in_list(&String::from_utf8_lossy(&files));
                    if !paths.is_empty() {
                        return Ok(Paste::Files(paths));
                    }
                }
                Ok(Paste::Text)
            },
            move |app, result| {
                if app.here != here || !app.dialog.kind.is_empty() {
                    return;
                }
                match result {
                    Paste::Image(uri, ext) => app
                        .attached
                        .push((uri, format!("clipboard-{}.{ext}", app.attached.len() + 1))),
                    Paste::Files(paths) => {
                        for path in paths {
                            app.attach_path(&path);
                        }
                    }
                    Paste::Text => {
                        if let Some(ui) = app.ui.upgrade() {
                            ui.invoke_paste_text();
                        }
                    }
                }
                app.draw_prompt();
                app.record();
            },
        );
        true
    }

    fn submit_entry(&mut self, entry: Entry, value: String) {
        self.shut();
        match entry {
            Entry::Attach => self.attach(&value),
            Entry::Todo => self.add_todo(&value),
            Entry::Aside => self.ask_btw(&value),
            Entry::Rename => {
                let Some(id) = self.here.clone() else { return };
                if !value.trim().is_empty() {
                    self.tell(move |api| {
                        api.patch(
                            &format!("/api/session/{id}"),
                            &json!({"title": value.trim()}),
                        )
                    });
                }
            }
            Entry::Folder => {
                let folder = match value.trim().strip_prefix('~') {
                    Some(rest) => format!("{}{rest}", home()),
                    None => value.trim().to_owned(),
                };
                if !std::path::Path::new(&folder).is_dir() {
                    return self.say("There is no folder there");
                }
                match self.here.clone() {
                    Some(id)
                        if !self
                            .open
                            .get(&id)
                            .is_some_and(|o| o.session.messages.is_empty()) =>
                    {
                        self.tell(move |api| {
                            api.post(
                                &format!("/api/session/{id}/move"),
                                &json!({"directory": folder}),
                            )
                        });
                    }
                    _ => {
                        self.new_session();
                        self.folder = folder;
                        self.sync_folder();
                        self.draw();
                    }
                }
            }
        }
    }

    fn drawer_open(&self) -> bool {
        (self.narrow && self.sessions_open) || (self.details_drawer && self.sidebar)
    }

    fn close_drawer(&mut self) {
        if self.narrow {
            self.sessions_open = false;
        }
        if self.details_drawer {
            self.sidebar = false;
        }
    }

    fn panel_changed(&mut self) {
        self.hide_suggestions();
        self.draw();
        if let Some(ui) = self.ui.upgrade() {
            if self.drawer_open() {
                ui.invoke_focus_keys();
            } else if self.dialog.kind.is_empty() {
                ui.invoke_focus_prompt();
            }
        }
    }

    /// Everything that can be asked for by name, pressed or typed.
    pub fn run(&mut self, what: &str, arg: &str) {
        if self.leader && what != "resize" {
            self.lead(false);
        }
        match what {
            "resize" => {
                if !self.details_drawer {
                    self.wide_panels.0 = self.sidebar;
                }
                if !self.narrow {
                    self.wide_panels.1 = self.sessions_open;
                }
                self.narrow = arg == "narrow";
                self.details_drawer = arg != "wide";
                self.sidebar = !self.details_drawer && self.wide_panels.0;
                self.sessions_open = !self.narrow && self.wide_panels.1;
                self.panel_changed();
            }
            "sessions-panel" => {
                self.sessions_open = !self.sessions_open;
                if self.sessions_open && self.details_drawer {
                    self.sidebar = false;
                }
                self.panel_changed();
            }
            "project" => {
                if !self.collapsed.remove(arg) {
                    self.collapsed.insert(arg.to_owned());
                }
                self.draw();
            }
            "diff" => self.open_diff(arg),
            "copy-diff" => self.copy(&self.diff_text.clone(), "Diff"),
            "about" => {
                self.dialog = Dialog {
                    kind: "about",
                    title: "About breadcode".into(),
                    ..Dialog::default()
                };
                self.show_dialog();
            }
            "add-todo" => self.entry("Add a todo", "", Entry::Todo),
            "toggle-todo" => self.edit_todos(|list| {
                if let Some(t) = list.iter_mut().find(|t| t.id == arg) {
                    t.done = !t.done;
                }
            }),
            "remove-todo" => self.edit_todos(|list| list.retain(|t| t.id != arg)),
            "keep-note" => self.keep_last_reply(),
            "keep-clipboard" => {
                if !self.config.breadpad.notes {
                    self.say("Keeping breadpad notes is switched off in config.toml");
                } else {
                    self.ask(
                        |_| {
                            let bytes = clipboard("text/plain").ok_or_else(|| {
                                api::Error("The clipboard has no text to keep".into())
                            })?;
                            integrations::keep_note(&String::from_utf8_lossy(&bytes), "note")
                                .map_err(api::Error)
                        },
                        |app, _| app.say("Kept the clipboard as a breadpad note"),
                    );
                }
            }
            "aside" => self.open_aside(),
            "aside-older" => self.step_aside(false),
            "aside-newer" => self.step_aside(true),
            "aside-new" => self.entry("Ask a side question", "", Entry::Aside),
            "shell" => self.open_shell(arg),
            "subagent" => self.go(arg),
            "toggle" => {
                if !self.unfolded.remove(arg) {
                    self.unfolded.insert(arg.to_owned());
                }
                self.draw();
            }
            "link" if arg.starts_with("https://") || arg.starts_with("http://") => {
                launch("xdg-open", &[arg])
            }
            "thumbnail" => self.queue_image(arg),
            "picture" => {
                self.zoom = Some(arg.into());
                self.queue_image(arg);
                let picture = self.pictures.get(arg).cloned().unwrap_or_default();
                if let Some(ui) = self.ui.upgrade() {
                    ui.set_picture(picture);
                }
                self.dialog = Dialog {
                    kind: "image",
                    ..Dialog::default()
                };
                self.show_dialog();
            }
            "earlier" => self.earlier(),
            "background" => {
                if let Some(id) = self.here.clone().filter(|id| self.active.contains(id)) {
                    self.tell(move |api| {
                        api.post(&format!("/api/session/{id}/background"), &json!({}))
                    });
                } else {
                    self.say("No active task to background");
                }
            }
            "detail" => {
                self.detail = (self.detail + 1) % 3;
                self.history_at = None;
                self.draw();
                self.say(
                    ["Steps folded together", "Every step", "Every step, opened"]
                        [self.detail as usize],
                );
            }
            "delete" => self.delete(arg),
            "subagents" => {
                let all: Vec<(Item, Act)> = self
                    .here
                    .as_ref()
                    .and_then(|id| self.open.get(id))
                    .map(|o| {
                        o.children
                            .iter()
                            .map(|c| {
                                let id = text(&c["id"]);
                                (
                                    item(id, text(&c["title"]), text(&c["agent"])),
                                    Act::Run("session", id.to_owned()),
                                )
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                if all.is_empty() {
                    return self.say("This session has no subagents");
                }
                self.list_dialog("Subagents", all);
            }
            "mcps" => {
                let all = self
                    .mcp
                    .iter()
                    .map(|m| {
                        let name = text(&m["name"]);
                        let status = text(&m["status"]["status"]);
                        (
                            item(name, name, capital(&status.replace('_', " "))),
                            Act::Run("mcp", name.to_owned()),
                        )
                    })
                    .collect();
                self.list_dialog("MCP servers", all);
            }
            "session" => self.go(arg),
            "close" => self.close(arg),
            "close-here" => {
                let here = self.here.clone().unwrap_or_default();
                self.close(&here);
            }
            "new" => self.new_session(),
            "sidebar" | "show-active" => {
                self.sidebar = what == "show-active" || !self.sidebar;
                if self.sidebar && self.narrow {
                    self.sessions_open = false;
                }
                self.panel_changed();
            }
            "sessions" => {
                let all = self
                    .list
                    .iter()
                    .map(|s| {
                        let id = text(&s["id"]);
                        let folder = text(&s["location"]["directory"]);
                        let folder = folder.rsplit('/').next().unwrap_or(folder);
                        let mut one = item(
                            id,
                            self.title_of(id),
                            format!(
                                "{folder} · {}",
                                ago(s["time"]["updated"].as_u64().unwrap_or(0))
                            ),
                        );
                        one.group = match self.state_of(id) {
                            1 => "Working".into(),
                            2 => "Waiting for you".into(),
                            _ => SharedString::new(),
                        };
                        one.on = self.here.as_deref() == Some(id);
                        (one, Act::Run("session", id.to_owned()))
                    })
                    .collect();
                self.list_dialog("Sessions", all);
            }
            "models" => self.models_dialog(""),
            "variants" => {
                let current = self.model_here();
                let current = current["variant"].as_str().unwrap_or("default").to_owned();
                let all = self
                    .variants()
                    .into_iter()
                    .map(|v| {
                        let mut one = item("", capital(&v), "");
                        one.on = v == current;
                        (one, Act::Variant(v))
                    })
                    .collect();
                self.list_dialog("Variant", all);
            }
            "agents" => {
                let current = self.agent_here();
                let all = self
                    .primary()
                    .into_iter()
                    .map(|a| {
                        let id = text(&a["id"]);
                        let mut one = item("", capital(id), text(&a["description"]));
                        one.on = id == current;
                        (one, Act::Agent(id.to_owned()))
                    })
                    .collect();
                self.list_dialog("Agent", all);
            }
            "skills" => {
                let all = self
                    .skills
                    .iter()
                    .map(|s| {
                        (
                            item("", text(&s["id"]), text(&s["description"])),
                            Act::Slash(text(&s["id"]).to_owned()),
                        )
                    })
                    .collect();
                self.list_dialog("Skills", all);
            }
            "palette" => {
                let leader = if self
                    .ui
                    .upgrade()
                    .is_some_and(|ui| !ui.get_draft().is_empty())
                {
                    "Ctrl Shift X"
                } else {
                    "Ctrl X"
                };
                let mut all: Vec<(Item, Act)> = OWN
                    .iter()
                    .map(|c| {
                        let mut one = item(
                            "",
                            c.name,
                            if c.slash.is_empty() {
                                String::new()
                            } else {
                                format!("/{}", c.slash)
                            },
                        );
                        one.group = if c.letter == ' ' {
                            SharedString::new()
                        } else {
                            format!("{leader} {}", c.letter.to_ascii_uppercase()).into()
                        };
                        (one, Act::Run(c.what, String::new()))
                    })
                    .collect();
                all.extend(self.commands.iter().map(|c| {
                    let name = text(&c["name"]);
                    (
                        item("", format!("/{name}"), text(&c["description"])),
                        Act::Slash(name.to_owned()),
                    )
                }));
                self.list_dialog("Commands", all);
            }
            "timeline" => {
                let all = self
                    .rows
                    .iter()
                    .filter(|r| r.kind == "prompt")
                    .map(|r| {
                        (
                            item("", r.text.lines().next().unwrap_or_default(), ""),
                            Act::Jump(r.key.clone()),
                        )
                    })
                    .collect();
                self.list_dialog("Timeline", all);
            }
            "guard" => self.guard(),
            "guard-set" => self.set_guard(arg),
            "guard-forget" => self.ask(
                |api| api.rpc("jev-guard", "clearCache", json!({})),
                |app, _| app.say("Verdicts forgotten"),
            ),
            "guard-reset" => self.ask(
                |api| api.rpc("jev-guard", "resetStats", json!({})),
                |app, _| app.guard(),
            ),
            "mcp-fold" => {
                self.mcp_open = !self.mcp_open;
                self.draw_sidebar();
            }
            "mcp" => {
                let status = self
                    .mcp
                    .iter()
                    .find(|m| m["name"] == arg)
                    .map(|m| text(&m["status"]["status"]).to_owned());
                let verb = match status.as_deref() {
                    Some("connected") => "disconnect",
                    Some("needs_auth") => {
                        return self.say("Sign in from OpenCode: run /mcps there");
                    }
                    _ => "connect",
                };
                let at = api::at(&self.folder_here());
                let name = api::escape(arg);
                self.ask(
                    move |api| {
                        api.post(
                            &format!("/api/experimental/mcp/{name}/{verb}?{at}"),
                            &json!({}),
                        )
                    },
                    |app, _| app.load_catalogue(),
                );
            }
            "reply" => self.reply(arg),
            "choose" => self.choose(arg),
            "answer" => {
                if let Some(form) = self
                    .here
                    .as_ref()
                    .and_then(|id| self.asks.form(id))
                    .cloned()
                {
                    let answer = json!(self.chosen);
                    self.answered(&form, answer);
                }
            }
            "dismiss" => {
                if let Some(form) = self
                    .here
                    .as_ref()
                    .and_then(|id| self.asks.form(id))
                    .cloned()
                {
                    let (session, id) = (
                        text(&form["sessionID"]).to_owned(),
                        text(&form["id"]).to_owned(),
                    );
                    self.submit_form(session, id, None);
                }
            }
            "dequeue" => {
                if let Some(id) = self.here.clone() {
                    let item = arg.to_owned();
                    self.tell(move |api| api.delete(&format!("/api/session/{id}/inbox/{item}")));
                }
            }
            "detach" => {
                if let Ok(n) = arg.parse::<usize>()
                    && n < self.attached.len()
                {
                    self.attached.remove(n);
                    self.draw_prompt();
                }
            }
            "typed" => {
                self.history_at = None;
                self.draw_prompt();
                self.suggest();
            }
            "complete" => self.complete(arg, true),
            "query" => {
                if self.dialog.entry.is_none() {
                    self.filter(arg);
                }
            }
            "picked" => {
                if let Ok(n) = arg.parse() {
                    self.picked(n);
                }
            }
            "shut" => self.shut(),
            "send" => self.send(),
            "attach" => {
                if self.config.breadbin.picker && has_program("breadbin") {
                    self.pick_attachments();
                } else {
                    self.entry("Attach a file: its path", "", Entry::Attach);
                }
            }
            "move" => self.entry(
                "Work in which folder?",
                &short(&self.folder_here()),
                Entry::Folder,
            ),
            "rename" => {
                if let Some(id) = self.here.clone() {
                    self.entry("Rename session", &self.title_of(&id), Entry::Rename);
                }
            }
            "stop" | "compact" | "fork" | "undo" | "redo" | "remove" => self.session_command(what),
            "copy-reply" => match self.last_reply() {
                Some(reply) => self.copy(&reply, "Reply"),
                None => self.say("There is no reply yet"),
            },
            "copy-id" => {
                if let Some(id) = self.here.clone() {
                    self.copy(&id, "Session ID");
                }
            }
            _ => {}
        }
    }

    fn session_command(&mut self, what: &str) {
        let Some(id) = self.here.clone() else { return };
        let busy = self.active.contains(&id);
        if busy && what != "stop" {
            return self.say("Wait for this turn to end first");
        }
        let at = format!("/api/session/{id}");
        match what {
            "stop" => self.tell(move |api| api.post(&format!("{at}/interrupt"), &json!({}))),
            "compact" => self.tell(move |api| api.post(&format!("{at}/compact"), &json!({}))),
            "fork" => self.ask(
                move |api| api.post(&format!("{at}/fork"), &json!({})),
                move |app, made| {
                    if app.here.as_ref() != Some(&id) {
                        app.load_list();
                        return app.say("Fork created in the session list");
                    }
                    let id = text(&made["data"]["id"]).to_owned();
                    app.load_list();
                    app.go(&id);
                },
            ),
            "undo" => {
                let Some(open) = self.open.get(&id) else {
                    return;
                };
                let before = open.session.reverted.clone();
                let last = open
                    .session
                    .messages
                    .iter()
                    .rev()
                    .filter(|m| m["type"] == "user")
                    .find(|m| before.as_deref().is_none_or(|b| text(&m["id"]) < b));
                let Some(last) = last else {
                    return self.say("There is nothing to undo");
                };
                let (message, said) =
                    (text(&last["id"]).to_owned(), text(&last["text"]).to_owned());
                let back_to = id.clone();
                self.ask(
                    move |api| {
                        api.post(
                            &format!("{at}/revert/stage"),
                            &json!({"messageID": message, "files": true}),
                        )
                    },
                    move |app, _| {
                        if app.here.as_ref() == Some(&back_to)
                            && let Some(ui) = app.ui.upgrade()
                            && ui.get_draft().is_empty()
                        {
                            ui.set_draft(said.as_str().into());
                        } else {
                            app.history.push(said);
                            app.say("Undone prompt saved in history");
                        }
                        if app.open.contains_key(&back_to) {
                            app.load(&back_to);
                        }
                    },
                );
            }
            "redo" => {
                let again = id.clone();
                self.ask(
                    move |api| api.delete(&format!("{at}/revert")),
                    move |app, _| app.load(&again),
                );
            }
            "remove" => {
                let all = vec![
                    (item("", "Keep it", ""), Act::Run("", String::new())),
                    (item("", "Delete it for good", ""), Act::Run("delete", id)),
                ];
                self.list_dialog("Delete this session?", all);
            }
            _ => {}
        }
    }

    fn delete(&mut self, id: &str) {
        let at = format!("/api/session/{id}");
        let id = id.to_owned();
        self.ask(
            move |api| api.delete(&at),
            move |app, _| {
                app.forget(&id);
                app.load_list();
            },
        );
    }

    fn lead(&mut self, on: bool) {
        self.leader = on;
        self.leader_timeout.stop();
        if on {
            self.leader_timeout
                .start(slint::TimerMode::SingleShot, Duration::from_secs(4), || {
                    with(|app| app.lead(false))
                });
        }
        if let Some(ui) = self.ui.upgrade() {
            let hints: Vec<String> = OWN
                .iter()
                .filter(|c| c.letter != ' ')
                .map(|c| format!("{}  {}", c.letter.to_ascii_uppercase(), c.name))
                .collect();
            ui.set_leader(if on {
                hints.join("     ").into()
            } else {
                SharedString::new()
            });
            self.record();
        }
    }

    /// Returns true if the key has been used.
    pub fn key(&mut self, key: &str, control: bool, alt: bool, shift: bool) -> bool {
        let Some(ui) = self.ui.upgrade() else {
            return false;
        };
        let is = |k: Key| key == SharedString::from(k).as_str();
        // Shift and the like arrive as keys of their own.
        if is(Key::Shift) || is(Key::Control) || is(Key::Alt) || is(Key::Meta) {
            return false;
        }
        let letter = key.chars().next().unwrap_or(' ').to_ascii_lowercase();
        if self.dialog.kind.is_empty() && self.drawer_open() {
            if is(Key::Escape) {
                self.close_drawer();
                self.panel_changed();
                return true;
            }
            // Tab, activation and scrolling belong to the drawer alone.
            if self.leader && !matches!(letter, 'b' | 'i') {
                self.lead(false);
                return true;
            }
            if !(self.leader || control && letter == 'x') {
                return false;
            }
        }
        if self.leader {
            self.lead(false);
            if let Some(n) = letter.to_digit(10).filter(|&n| n > 0) {
                if let Some(id) = self.tabs.get(n as usize - 1).cloned() {
                    self.go(&id);
                }
            } else if let Some(c) = OWN.iter().find(|c| c.letter == letter && letter != ' ') {
                self.run(c.what, "");
            }
            return true;
        }
        if !self.dialog.kind.is_empty() {
            if is(Key::Escape) {
                self.shut();
                return true;
            }
            if matches!(self.dialog.kind, "shell" | "diff" | "aside" | "image") {
                let by = if is(Key::PageUp) {
                    -0.9
                } else if is(Key::PageDown) {
                    0.9
                } else if is(Key::Home) {
                    -1.0
                } else if is(Key::End) {
                    1.0
                } else {
                    0.0
                };
                if by != 0.0 {
                    ui.invoke_dialog_page(by);
                    return true;
                }
            }
            if self.dialog.kind == "aside" && (is(Key::LeftArrow) || is(Key::RightArrow)) {
                self.step_aside(is(Key::RightArrow));
                return true;
            }
            if self.dialog.kind != "list" {
                if self.dialog.kind == "guard" && (is(Key::LeftArrow) || is(Key::RightArrow)) {
                    self.set_guard(if is(Key::LeftArrow) {
                        "supervised"
                    } else {
                        "autonomous"
                    });
                    return true;
                }
                return false;
            }
            if !ui.get_search_focused() {
                return false;
            }
            if let Some(entry) = self.dialog.entry.clone() {
                if is(Key::Return) {
                    self.submit_entry(entry, ui.get_query().into());
                    return true;
                }
                return false;
            }
            let last = self.dialog.shown.len().saturating_sub(1);
            if is(Key::DownArrow) || control && letter == 'n' {
                self.dialog.at = (self.dialog.at + 1).min(last);
            } else if is(Key::UpArrow) || control && letter == 'p' {
                self.dialog.at = self.dialog.at.saturating_sub(1);
            } else if is(Key::Return) {
                self.picked(self.dialog.at);
                return true;
            } else {
                return false;
            }
            ui.set_at(self.dialog.at as i32);
            ui.invoke_reveal();
            return true;
        }

        let empty = ui.get_draft().is_empty();
        if !ui.get_prompt_focused() && (is(Key::Return) || key == " ") {
            return false;
        }
        if !self.suggestions.is_empty() && !control && !shift && !alt {
            let n = self.suggestions.len();
            if is(Key::Escape) {
                self.hide_suggestions();
                self.record();
                return true;
            }
            if is(Key::UpArrow) || is(Key::DownArrow) {
                self.suggestion = (self.suggestion + if is(Key::UpArrow) { n - 1 } else { 1 }) % n;
                ui.set_suggestion(self.suggestion as i32);
                return true;
            }
            if is(Key::Return) || is(Key::Tab) {
                let name = self.suggestions[self.suggestion].id.clone();
                self.complete(&name, is(Key::Return));
                return true;
            }
        }
        let asking = self
            .here
            .as_ref()
            .and_then(|id| self.asks.permission(id))
            .is_some();
        if control {
            match letter {
                'x' if empty || shift || self.drawer_open() => self.lead(true),
                'p' => self.run("palette", ""),
                'r' => self.run("rename", ""),
                't' if shift => return false,
                't' => {
                    let all = self.variants();
                    let mut model = self.model_here();
                    let at = all
                        .iter()
                        .position(|v| model["variant"].as_str().unwrap_or("default") == v)
                        .unwrap_or(0);
                    model["variant"] = all[(at + 1) % all.len()].clone().into();
                    self.choose_model(model);
                }
                'b' => self.run("background", ""),
                'v' => return self.paste_image(),
                '1'..='9' => {
                    if let Some(id) = self.tabs.get(letter as usize - '1' as usize).cloned() {
                        self.go(&id);
                    }
                }
                _ => return false,
            }
            return true;
        }
        if alt && (is(Key::UpArrow) || is(Key::DownArrow)) {
            self.near(if is(Key::UpArrow) { -1 } else { 1 });
            return true;
        }
        if alt && letter == 'a' {
            let all: Vec<String> = self
                .primary()
                .iter()
                .map(|a| text(&a["id"]).to_owned())
                .collect();
            if !all.is_empty() {
                let now = self.agent_here();
                let at = all.iter().position(|a| *a == now).unwrap_or(0);
                self.choose_agent(all[(at + 1) % all.len()].clone());
            }
            return true;
        }
        if asking && empty && ui.get_prompt_focused() {
            if is(Key::Return) {
                if shift {
                    return true;
                }
                self.reply("once");
                return true;
            }
            if is(Key::Escape) {
                self.reply("reject");
                return true;
            }
        }
        if !asking
            && (alt || (empty && !ui.get_ask().custom))
            && let Some(form) = self.here.as_ref().and_then(|id| self.asks.form(id))
            && let Some(n) = letter.to_digit(10).filter(|&n| n > 0)
            && let Some(choice) =
                options_of(&form["fields"][self.chosen_field(form)]).get(n as usize - 1)
        {
            let value = choice.0.clone();
            self.choose(&value);
            return true;
        }
        if is(Key::Escape) {
            if self
                .here
                .as_ref()
                .is_some_and(|id| self.active.contains(id))
            {
                if self
                    .escaped
                    .is_some_and(|at| at.elapsed() < Duration::from_secs(2))
                {
                    self.escaped = None;
                    self.run("stop", "");
                } else {
                    self.escaped = Some(Instant::now());
                    self.say("Press Escape again to stop");
                }
            }
            return true;
        }
        if is(Key::Return) {
            if shift || alt {
                return false;
            }
            self.send();
            return true;
        }
        if is(Key::PageUp) || is(Key::PageDown) {
            ui.invoke_page(if is(Key::PageUp) { -0.9 } else { 0.9 });
            self.record();
            return true;
        }
        if empty && (is(Key::Home) || is(Key::End)) {
            if is(Key::Home) {
                ui.invoke_to_start();
            } else {
                ui.invoke_to_end();
            }
            self.record();
            return true;
        }
        if (is(Key::UpArrow)
            && (empty || self.history_at.is_some() || !ui.get_draft().contains('\n')))
            || (is(Key::DownArrow) && self.history_at.is_some())
        {
            let count = self.history.len();
            if count == 0 {
                return false;
            }
            if self.history_at.is_none() {
                self.history_draft = ui.get_draft().to_string();
            }
            self.history_at = if is(Key::UpArrow) {
                Some(self.history_at.map_or(0, |n| (n + 1).min(count - 1)))
            } else {
                self.history_at.and_then(|n| n.checked_sub(1))
            };
            let said = self.history_at.map_or(self.history_draft.as_str(), |n| {
                &self.history[count - 1 - n]
            });
            ui.set_draft(said.into());
            ui.invoke_set_cursor(said.len() as i32);
            self.record();
            return true;
        }
        false
    }
}

enum Paste {
    Image(String, &'static str),
    Files(Vec<std::path::PathBuf>),
    Text,
}
fn clipboard(kind: &str) -> Option<Vec<u8>> {
    let out = Command::new("timeout")
        .args(["-k", "1", "2", "wl-paste", "--no-newline", "--type", kind])
        .output()
        .ok()?;
    (out.status.success() && !out.stdout.is_empty()).then_some(out.stdout)
}

fn options_of(field: &Value) -> Vec<(String, String, String)> {
    if field["type"] == "boolean" {
        return vec![
            ("true".into(), "Yes".into(), String::new()),
            ("false".into(), "No".into(), String::new()),
        ];
    }
    field["options"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|o| {
            (
                text(&o["value"]).to_owned(),
                text(&o["label"]).to_owned(),
                text(&o["description"]).to_owned(),
            )
        })
        .collect()
}

/// The first line of a command, short enough for a row.
fn first_line(command: &str) -> String {
    let line = command
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("Shell");
    if line.chars().count() > 96 {
        format!("{}...", line.chars().take(93).collect::<String>())
    } else {
        line.to_owned()
    }
}

/// How long something has been running.
fn spent(since: u64) -> String {
    let secs = now_ms().saturating_sub(since) / 1000;
    if secs < 60 {
        format!("{secs}s")
    } else if secs < 3600 {
        format!("{}m {:02}s", secs / 60, secs % 60)
    } else {
        format!("{}h {:02}m", secs / 3600, secs % 3600 / 60)
    }
}

fn project_name(folder: &str) -> String {
    if folder == home() {
        "~".into()
    } else {
        base_name(folder)
    }
}

fn base_name(path: &str) -> String {
    path.trim_end_matches('/')
        .rsplit('/')
        .next()
        .filter(|s| !s.is_empty())
        .unwrap_or(path)
        .to_owned()
}

fn has_program(name: &str) -> bool {
    if let Some(chosen) = std::env::var_os("BREADBIN").filter(|_| name == "breadbin") {
        return std::path::Path::new(&chosen).is_file();
    }
    std::env::var_os("PATH").is_some_and(|path| {
        std::env::split_paths(&path).any(|dir| {
            let full = dir.join(name);
            full.is_file()
                && std::fs::metadata(&full)
                    .map(|m| std::os::unix::fs::PermissionsExt::mode(&m.permissions()) & 0o111 != 0)
                    .unwrap_or(false)
        })
    })
}

fn state_folder() -> std::path::PathBuf {
    let base = std::env::var_os("XDG_STATE_HOME")
        .map(std::path::PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| std::path::PathBuf::from(home()).join(".local/state"));
    base.join("breadcode")
}

fn todos_file() -> std::path::PathBuf {
    state_folder().join("todos.json")
}

fn save_state(path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::{io::Write, os::unix::fs::DirBuilderExt};
    let folder = path.parent().ok_or(std::io::ErrorKind::InvalidInput)?;
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(folder)?;
    let mut file = tempfile::NamedTempFile::new_in(folder)?;
    file.write_all(bytes)?;
    file.as_file().sync_all()?;
    file.persist(path)?;
    Ok(())
}

type Todos = HashMap<String, Vec<TodoItem>>;

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Aside {
    question: String,
    answer: String,
}

type Asides = HashMap<String, Vec<Aside>>;

fn asides_file() -> std::path::PathBuf {
    tabs_file().with_file_name("btw.json")
}

fn read_state<T: serde::de::DeserializeOwned + Default>(
    path: &std::path::Path,
) -> std::io::Result<T> {
    match std::fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(std::io::Error::other),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(T::default()),
        Err(e) => Err(e),
    }
}

/// Read, change and write under a lock, so that other windows are not undone.
fn update_state<T: Serialize + serde::de::DeserializeOwned + Default>(
    path: &std::path::Path,
    edit: impl FnOnce(&mut T),
) -> std::io::Result<T> {
    use std::os::unix::fs::DirBuilderExt;
    let folder = path.parent().ok_or(std::io::ErrorKind::InvalidInput)?;
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(folder)?;
    // Atomic replacement changes the file inode. Lock the stable directory instead.
    let lock = std::fs::File::open(folder)?;
    lock.lock()?;
    let mut state = read_state(path)?;
    edit(&mut state);
    save_state(
        path,
        &serde_json::to_vec(&state).map_err(std::io::Error::other)?,
    )?;
    Ok(state)
}

fn read_todos(path: &std::path::Path) -> std::io::Result<Todos> {
    read_state(path)
}

fn update_todos(path: &std::path::Path, edit: impl FnOnce(&mut Todos)) -> std::io::Result<Todos> {
    update_state(path, edit)
}

fn load_todos() -> (Todos, Option<String>) {
    match read_todos(&todos_file()) {
        Ok(todos) => (todos, None),
        Err(e) => (
            HashMap::new(),
            Some(format!("Cannot read todos.json; saving disabled: {e}")),
        ),
    }
}

fn tabs_file() -> std::path::PathBuf {
    state_folder().join("tabs")
}

fn here_file() -> std::path::PathBuf {
    state_folder().join("here")
}

fn resumed() -> bool {
    std::env::var_os("KNEAD_RESUME").is_some_and(|value| value == "1")
}

/// Which sessions were open. Only their ids are kept.
fn kept_tabs() -> Vec<String> {
    std::fs::read_to_string(tabs_file())
        .map(|all| all.lines().map(str::to_owned).collect())
        .unwrap_or_default()
}

fn kept_here_at(path: &std::path::Path) -> Option<String> {
    let here = std::fs::read_to_string(path).ok()?;
    let here = here.trim();
    (!here.is_empty()).then(|| here.to_owned())
}

/// The session that was active, for crash recovery.
fn kept_here() -> Option<String> {
    kept_here_at(&here_file())
}

fn keep_here_at(path: &std::path::Path, here: Option<&str>) -> std::io::Result<()> {
    let all = here.map(str::trim).unwrap_or("");
    match std::fs::read_to_string(path) {
        Ok(had) if had == all => return Ok(()),
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    save_state(path, all.as_bytes())
}

fn keep_here(here: Option<&str>) -> std::io::Result<()> {
    keep_here_at(&here_file(), here)
}

fn keep_tabs(tabs: &[String]) -> std::io::Result<()> {
    let path = tabs_file();
    let all = tabs.join("\n");
    match std::fs::read_to_string(&path) {
        Ok(had) if had == all => return Ok(()),
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    save_state(&path, all.as_bytes())
}

fn guard_say(mode: &str) -> &'static str {
    match mode {
        "supervised" => "Jev asks you before calls that need approval",
        "autonomous" => "Jev denies calls that would need your approval",
        "" => "",
        _ => "The guard's mode could not be read. It denies calls until it can be",
    }
}

/// Other names OpenCode gives to the same slash command.
const SLASH_ALIASES: &[(&str, &str)] = &[("resume", "sessions"), ("continue", "sessions")];

fn slash_own(name: &str) -> Option<&'static Own> {
    OWN.iter()
        .find(|c| !c.slash.is_empty() && c.slash == name)
        .or_else(|| {
            SLASH_ALIASES
                .iter()
                .find(|(alias, _)| *alias == name)
                .and_then(|(_, what)| OWN.iter().find(|c| c.what == *what))
        })
}

/// breadcode's own commands. Letters are pressed after Ctrl+X, as in OpenCode.
struct Own {
    name: &'static str,
    what: &'static str,
    letter: char,
    slash: &'static str,
}

const fn own(name: &'static str, what: &'static str, letter: char, slash: &'static str) -> Own {
    Own {
        name,
        what,
        letter,
        slash,
    }
}

const OWN: &[Own] = &[
    own("Background active tools (Ctrl+B)", "background", ' ', ""),
    own("New session", "new", 'n', "new"),
    own("Sessions", "sessions", 'l', "sessions"),
    own("Timeline", "timeline", 'g', "timeline"),
    own("Undo the last prompt", "undo", 'u', "undo"),
    own("Redo", "redo", 'r', "redo"),
    own("Fork session", "fork", ' ', "fork"),
    own("Compact context", "compact", 'c', "compact"),
    own("Rename session", "rename", ' ', "rename"),
    own("Delete session", "remove", ' ', "delete"),
    own("Work in another folder", "move", ' ', "move"),
    own("Copy the last reply", "copy-reply", 'y', "copy"),
    own("Copy session ID", "copy-id", ' ', ""),
    own("Model", "models", 'm', "models"),
    own("Agent", "agents", 'a', "agents"),
    own("Variant", "variants", ' ', "variants"),
    own("Skills", "skills", ' ', "skills"),
    own("Guard mode and activity", "guard", 'j', "jev-mode"),
    own(
        "Forget the guard's verdicts",
        "guard-forget",
        ' ',
        "jev-cache-clear",
    ),
    own(
        "Reset the guard's statistics",
        "guard-reset",
        ' ',
        "jev-reset",
    ),
    own("MCP servers", "mcps", ' ', "mcps"),
    own("Subagents", "subagents", ' ', "subagents"),
    own("Change how much of each step is shown", "detail", 'v', ""),
    own("Load earlier messages", "earlier", ' ', ""),
    own("Attach a file", "attach", ' ', ""),
    own(
        "Show or hide the sessions sidebar",
        "sessions-panel",
        'b',
        "",
    ),
    own("Show or hide the details panel", "sidebar", 'i', ""),
    own(
        "Keep the last reply as a breadpad note",
        "keep-note",
        'k',
        "",
    ),
    own(
        "Keep the clipboard as a breadpad note",
        "keep-clipboard",
        ' ',
        "",
    ),
    own("Show the changed files", "diff", 'd', "diff"),
    own("About breadcode", "about", ' ', ""),
    own("Add a todo", "add-todo", ' ', ""),
    own("Ask a side question (/btw)", "aside", ' ', "btw"),
    own("Close tab", "close-here", 'w', ""),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diff_headers_are_distinct_from_changes() {
        let rows = diff_lines("file\n--- a\n+++ b\n@@ -1 +1 @@\n--- old\n+++ new\n equal");
        assert_eq!(
            rows.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(),
            [
                "file", "context", "context", "hunk", "remove", "add", "context"
            ]
        );
    }

    #[test]
    fn concurrent_todo_updates_preserve_other_windows_and_invalid_data() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("todos.json");
        std::thread::scope(|scope| {
            for n in 0..8 {
                let path = &path;
                scope.spawn(move || {
                    update_todos(path, |todos| {
                        todos
                            .entry((n % 2).to_string())
                            .or_default()
                            .push(TodoItem {
                                id: n.to_string(),
                                text: "task".into(),
                                done: false,
                            });
                    })
                    .unwrap();
                });
            }
        });
        let saved = read_todos(&path).unwrap();
        assert_eq!((saved["0"].len(), saved["1"].len()), (4, 4));
        std::fs::write(&path, b"broken").unwrap();
        assert!(update_todos(&path, |todos| todos.clear()).is_err());
        assert_eq!(std::fs::read(path).unwrap(), b"broken");
    }

    #[test]
    fn the_active_session_survives_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("breadcode/here");
        assert_eq!(kept_here_at(&path), None);
        keep_here_at(&path, Some("ses_1")).unwrap();
        assert_eq!(kept_here_at(&path).as_deref(), Some("ses_1"));
        keep_here_at(&path, None).unwrap();
        assert_eq!(kept_here_at(&path), None);
    }

    #[test]
    fn refresh_bursts_collapse_to_one_retry() {
        let mut requests = Refreshes::default();
        assert!(requests.begin("shells"));
        for _ in 0..100 {
            assert!(!requests.begin("shells"));
        }
        assert!(requests.begin("list"));
        assert!(!requests.finish("list"));
        assert!(requests.finish("shells"));
        assert!(requests.begin("shells"));
        assert!(!requests.finish("shells"));
    }
    #[test]
    fn command_requires_matching_source() {
        let p = json!({"source":{"messageID":"m","id":"t"},"resources":["shell *"]});
        assert_eq!(shell_command(&p, &[]), None);
        let messages = [
            json!({"id":"m","content":[{"name":"shell","id":"other","state":{"input":{"command":"wrong"}}},{"name":"shell","id":"t","state":{"input":{"command":"echo test"}}}]}),
        ];
        assert_eq!(shell_command(&p, &messages), Some("echo test"));
    }

    #[test]
    fn resume_and_continue_switch_sessions() {
        assert_eq!(slash_own("sessions").unwrap().what, "sessions");
        assert_eq!(slash_own("resume").unwrap().what, "sessions");
        assert_eq!(slash_own("continue").unwrap().what, "sessions");
        assert!(slash_own("nope").is_none());
    }
}
