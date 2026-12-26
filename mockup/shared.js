// What the mockup does. How it is laid out is in mockup.html.
"use strict";
const D = window.LOCAL || window.SAMPLE;
document.body.insertAdjacentHTML("afterbegin", `<div id="app">
  <div class="bar" id="bar"></div>
  <div class="mid">
    <aside class="side" id="side" aria-label="Sessions">
      <input class="field" id="filter" placeholder="Find a session" aria-label="Find a session" autocomplete="off">
      <div class="list" id="sessions"></div>
    </aside>
    <main class="main">
      <div class="tabs" id="tabs" role="tablist"></div>
      <div class="home" id="home" hidden></div>
      <div class="diff" id="diff" hidden></div>
      <div class="talk" id="talk" tabindex="-1"><div class="col" id="col"></div></div>
      <div class="dock" id="dock">
        <div class="sug" id="sug" hidden></div>
        <div class="col">
          <div id="above"></div>
          <div class="write" id="write">
            <div class="files" id="clips" hidden></div>
            <textarea id="prompt" rows="1" aria-label="Prompt"></textarea>
            <div class="tools" id="tools"></div>
          </div>
        </div>
      </div>
      <div class="term" id="term" hidden>
        <pre id="screen"></pre>
        <label class="mono" style="display:flex;gap:8px"><span class="add">$</span><input id="line" aria-label="Terminal" autocomplete="off"></label>
      </div>
    </main>
    <aside class="info" id="info" aria-label="Session details"></aside>
  </div>
  <div class="status" id="status"></div>
</div>
<div class="veil" id="veil" hidden></div>
<div class="keys" id="keys" hidden></div>
<div class="toast" id="toast" role="status" hidden></div>
<input type="file" id="pickfile" multiple hidden>`);
const $ = (id) => document.getElementById(id);
const esc = (s) => String(s ?? "").replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" }[c]));

// The first group is drawn as in Knead's icons.slint.
const GLYPHS = {
  search: "M11 4a7 7 0 1 0 0 14 7 7 0 0 0 0-14M20 20l-4-4", pen: "M4 20l4-1L19 8l-3-3L5 16z", term: "M5 7l5 5-5 5M12.5 18H19",
  note: "M5 3h14v18H5zM9 8h6M9 12h6M9 16h3", globe: "M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18M3 12h18M12 3c3 3 3 15 0 18M12 3c-3 3-3 15 0 18",
  check: "M5 12.5l4.5 4.5L19 7.5", x: "M6 6l12 12M18 6L6 18", undo: "M9 6L4 11l5 5M4 11h10a5 5 0 0 1 0 10h-3", shield: "M12 3l8 3v6c0 5-3.5 8-8 9-4.5-1-8-4-8-9V6z",
  panel: "M4 7h9M17 7h3M4 17h3M11 17h9M15 4.5v5M9 14.5v5", bolt: "M13 2L4 14h7l-1 8 9-12h-7z", folder: "M3 6h6l2 2.5h10V19H3z", box: "M4 6h16v12H4z",
  plus: "M12 5v14M5 12h14", left: "M4 5h16v14H4zM9 5v14", right: "M4 5h16v14H4zM15 5v14", up: "M12 19V5M6 11l6-6 6 6", down: "M12 5v14M6 13l6 6 6-6",
  chev: "M9 6l6 6-6 6", stop: "M7 7h10v10H7z", copy: "M8 8h11v12H8zM5 16V4h11", diff: "M12 4v10M7 9h10M7 19h10", clip: "M8 12l6-6a3 3 0 0 1 4 4l-8 8a5 5 0 0 1-7-7l7-7",
  fork: "M7 4v16M7 14c0-4 10-2 10-8M14 8l3-3 3 3", bulb: "M9 18h6M10 21h4M8 14a6 6 0 1 1 8 0l-1 2H9z", people: "M9 5a3 3 0 1 0 0 6 3 3 0 0 0 0-6M3 19c0-7 12-7 12 0M16 6a3 3 0 0 1 0 5M18 14c2 1 3 2 3 5",
};
const g = (name, extra = "") => `<svg class="g ${extra}" viewBox="0 0 24 24" aria-hidden="true"><path d="${GLYPHS[name] || ""}"/></svg>`;
const btn = (act, icon, text, { kind = "", title = "", arg = "", off = false } = {}) =>
  `<button class="btn ${kind}" data-act="${act}" data-arg="${esc(arg)}" title="${esc(title || text)}" aria-label="${esc(title || text)}" ${off ? "disabled" : ""}>${icon ? g(icon) : ""}${text ? `<span class="cut">${esc(text)}</span>` : ""}</button>`;

const LOOKS = {
  "Goku with Shenron": ["#0b1214", "#e9f0f2", "#71b6e0", "#06161f", false],
  "Flying Nimbus": ["#0d0b10", "#f0ebe8", "#d9a07c", "#241309", false],
  "Kame House, light": ["#e8edf2", "#141b20", "#1a5a80", "#ffffff", true],
};
const S = { list: D.sessions || [], here: null, tabs: [], closed: [], side: true, info: true, diff: null, term: false, detail: 0, find: "", leader: false,
  permission: "prompt", look: "Goku with Shenron", open: new Set(), history: [], at: -1, sug: null,
  // Set by a design: work folded into one line, and a page with every session.
  fold: false, home: false };
for (const s of S.list) Object.assign(s, { draft: "", clips: [], queue: [], undone: [], ask: null, run: null });
S.tabs = S.list.filter((s) => s.open).map((s) => s.id);
S.here = S.tabs[0];
const by = (id) => S.list.find((s) => s.id === id);
const me = () => by(S.here);

const tokens = (n) => n >= 1e6 ? (n / 1e6).toFixed(2).replace(/\.?0+$/, "") + "M" : n >= 1000 ? (n / 1000).toFixed(1) + "K" : String(n || 0);
const lasted = (ms) => ms < 1000 ? Math.round(ms) + "ms" : ms < 60000 ? (ms / 1000).toFixed(1) + "s" : ms < 3600000 ? `${Math.floor(ms / 60000)}m ${Math.floor(ms / 1000) % 60}s` : `${Math.floor(ms / 3600000)}h ${Math.floor(ms / 60000) % 60}m`;
const ago = (t) => { const m = (Date.now() - t) / 60000; return m < 1 ? "now" : m < 60 ? Math.floor(m) + "m" : m < 1440 ? Math.floor(m / 60) + "h" : Math.floor(m / 1440) + "d"; };
const until = (t) => { const m = Math.max(0, (t - Date.now()) / 60000); return m < 60 ? Math.ceil(m) + "m" : m < 1440 ? `${Math.floor(m / 60)}h ${Math.floor(m % 60)}m` : `${Math.floor(m / 1440)}d ${Math.floor(m / 60) % 24}h`; };
const base = (p) => String(p || "").split("/").filter(Boolean).pop() || "~";
const cap = (s) => s ? s[0].toUpperCase() + s.slice(1) : "";
const plural = (n, one, many = one + "s") => `${n} ${n === 1 ? one : many}`;
const busy = (s) => !!s.run;
const mood = (s) => s.ask ? "asking" : s.run || s.status === "working" ? "working" : s.status;

let toastTimer;
function toast(text) { $("toast").textContent = text; $("toast").hidden = false; clearTimeout(toastTimer); toastTimer = setTimeout(() => { $("toast").hidden = true; }, 2400); }
async function copy(text, what) {
  try { await navigator.clipboard.writeText(text); toast(what + " copied"); } catch { toast("The browser did not allow copying"); }
}

function inline(text) {
  const kept = [];
  let t = esc(text).replace(/`([^`]+)`/g, (_, c) => `\u0001${kept.push(`<code>${c}</code>`) - 1}\u0001`);
  t = t.replace(/\[([^\]]+)\]\((https?:[^)\s]+)\)/g, '<a href="$2" target="_blank" rel="noreferrer">$1</a>').replace(/\*\*(.+?)\*\*/g, "<strong>$1</strong>");
  return t.replace(/\u0001(\d+)\u0001/g, (_, i) => kept[i]);
}
function md(text) {
  const lines = text.split("\n"), out = [];
  let i = 0;
  const special = /^\s*([-*]|\d+\.)\s|^#{1,6}\s|^```|^>|^\|/;
  while (i < lines.length) {
    const l = lines[i];
    if (l.trimStart().startsWith("```")) {
      const code = []; i++;
      while (i < lines.length && !lines[i].trimStart().startsWith("```")) code.push(lines[i++]);
      i++; out.push(`<pre><code>${esc(code.join("\n"))}</code></pre>`);
    } else if (/^#{1,6}\s/.test(l)) { out.push(`<h3>${inline(l.replace(/^#+\s/, ""))}</h3>`); i++; }
    else if (l.startsWith("|")) {
      const rows = []; while (i < lines.length && lines[i].startsWith("|")) rows.push(lines[i++]);
      const cells = (r) => r.replace(/^\||\|\s*$/g, "").split("|").map((c) => inline(c.trim()));
      out.push("<table>" + rows.filter((r) => !/^[|\s:-]+$/.test(r)).map((r, n) => "<tr>" + cells(r).map((c) => n ? `<td>${c}</td>` : `<th>${c}</th>`).join("") + "</tr>").join("") + "</table>");
    } else if (l.startsWith(">")) { const q = []; while (i < lines.length && lines[i].startsWith(">")) q.push(lines[i++].slice(1)); out.push(`<blockquote>${inline(q.join(" "))}</blockquote>`); }
    else if (/^\s*([-*]|\d+\.)\s/.test(l)) {
      const tag = /^\s*\d/.test(l) ? "ol" : "ul", items = [];
      const from = parseInt(l, 10) || 1;
      while (i < lines.length && (/^\s*([-*]|\d+\.)\s/.test(lines[i]) || (/^\s{2,}\S/.test(lines[i]) && items.length))) {
        const own = lines[i].match(/^(\s*)(?:[-*]|\d+\.)\s+(.*)$/);
        if (own) items.push(`<li style="margin-left:${Math.min(own[1].length, 6) * 6}px">${inline(own[2])}`); else items[items.length - 1] += " " + inline(lines[i].trim());
        i++;
      }
      out.push(`<${tag}${tag === "ol" ? ` start="${from}"` : ""}>${items.join("</li>")}</li></${tag}>`);
    } else if (!l.trim()) i++;
    else { const p = [l]; i++; while (i < lines.length && lines[i].trim() && !special.test(lines[i])) p.push(lines[i++]); out.push(`<p>${inline(p.join("\n")).replace(/\n/g, "<br>")}</p>`); }
  }
  return out.join("");
}

// What each tool is called, and the most telling part of what it was given.
const TOOLS = {
  shell: ["term", "Shell", (i) => i.command], read: ["note", "Read", (i) => i.path], edit: ["pen", "Edit", (i) => i.path], write: ["pen", "Write", (i) => i.path], patch: ["pen", "Patch", (i, t) => (t.files || []).map((f) => base(f.file)).join(", ")],
  grep: ["search", "Search", (i) => i.pattern], glob: ["search", "Find files", (i) => i.pattern], webfetch: ["globe", "Fetch", (i) => i.url], websearch: ["globe", "Web search", (i) => i.query],
  subagent: ["people", "Subagent", (i) => i.description], skill: ["bolt", "Skill", (i) => i.id], question: ["note", "Question", (i, t) => (t.answers || []).map((a) => a[1]).join(", ")], execute: ["bolt", "Tools", (i, t) => (t.calls || []).map((c) => c.tool).join(", ") || i.code],
};
const tool = (t) => { const [icon, name, tell] = TOOLS[t.name] || ["bolt", cap(t.name), (i) => Object.values(i)[0]]; const lines = String(tell(t.input || {}, t) ?? "").split("\n").filter((l) => l.trim());
  return { icon, name, tell: lines.find((l) => !/^\s*(set [-+]|cd |#|export )[^&;]*$/.test(l)) || lines[0] || "" }; };
const count = (files) => { const a = files.reduce((n, f) => n + f.add, 0), d = files.reduce((n, f) => n + f.del, 0); return `<span class="note"><span class="add">+${a}</span> <span class="del">-${d}</span></span>`; };

function patchRows(patch, split) {
  split = split && /^-(?!--)/m.test(patch) && /^\+(?!\+\+)/m.test(patch);
  let a = 0, b = 0, out = "", dels = [], adds = [];
  const cell = (n, text, kind) => `<td class="n ${kind}">${n ?? ""}</td><td class="${kind}">${esc(text ?? "")}</td>`;
  const flush = () => {
    if (split) for (let i = 0; i < Math.max(dels.length, adds.length); i++) out += `<tr>${dels[i] ? cell(...dels[i], "d") : cell(null, "", "")}${adds[i] ? cell(...adds[i], "a") : cell(null, "", "")}</tr>`;
    else { for (const d of dels) out += `<tr><td class="n d">${d[0]}</td><td class="n d"></td><td class="d">${esc(d[1])}</td></tr>`; for (const d of adds) out += `<tr><td class="n a"></td><td class="n a">${d[0]}</td><td class="a">${esc(d[1])}</td></tr>`; }
    dels = []; adds = [];
  };
  for (const l of String(patch || "").split("\n")) {
    if (/^(Index:|={5}|--- |\+\+\+ |\\ )/.test(l)) continue;
    const at = l.match(/^@@ -(\d+)\S* \+(\d+)/);
    if (at) { flush(); a = +at[1]; b = +at[2]; out += `<tr class="h"><td colspan="${split ? 4 : 3}">${esc(l)}</td></tr>`; }
    else if (l[0] === "-") dels.push([a++, l.slice(1)]);
    else if (l[0] === "+") adds.push([b++, l.slice(1)]);
    else { flush(); if (l) out += split ? `<tr>${cell(a, l.slice(1), "")}${cell(b, l.slice(1), "")}</tr>` : `<tr><td class="n">${a}</td><td class="n">${b}</td><td>${esc(l.slice(1))}</td></tr>`; a++; b++; }
  }
  flush();
  const cols = split ? '<col style="width:46px"><col><col style="width:46px"><col>' : '<col style="width:46px"><col style="width:46px"><col>';
  return `<table class="code"><colgroup>${cols}</colgroup>${out}</table>`;
}

const pictures = (list, kind = "") => list?.length ? `<div class="pictures ${kind}">${list.map((i) => `<button data-act="picture" data-arg="${PICTURES.indexOf(i) < 0 ? PICTURES.push(i) - 1 : PICTURES.indexOf(i)}" title="${esc(i.name)}"><img src="${i.src}" width="${i.w}" height="${i.h}" alt="${esc(base(i.name))}"></button>`).join("")}</div>` : "";
const PICTURES = [];
function stepBody(it) {
  if (it.images?.length) return `<div class="more">${pictures(it.images, "big")}</div>${it.name === "read" ? "" : stepBody({ ...it, images: null })}`;
  if (it.k === "think") return `<div class="more thought">${esc(it.text)}</div>`;
  if (it.files?.length) return it.files.map((f) => `<div class="more box" style="padding:4px 0">${patchRows(f.patch)}</div>`).join("");
  if (it.answers) return `<div class="more box">${it.answers.map((a) => `<div>${esc(a[0])}</div><div style="color:var(--accent)">${esc(a[1])}</div>`).join("")}</div>`;
  const i = it.input || {}, given = i.command || i.code || Object.entries(i).map(([k, v]) => `${k}: ${v}`).join("\n");
  return `<div class="more box"><pre>${it.name === "shell" ? '<span class="add">$ </span>' : ""}${esc(given)}</pre>${(it.calls || []).map((c) => `<pre class="out"><span class="${c.bad ? "del" : "add"}">${esc(c.tool)}</span> ${esc(c.input)}</pre>`).join("")}${it.out ? `<pre class="out">${esc(it.out)}</pre>` : ""}</div>`;
}
function step(it, key) {
  const bad = it.status === "error" || it.status === "rejected";
  const open = S.open.has(key) || (S.detail === 2 && !S.open.has("-" + key));
  const t = it.k === "think" ? { icon: "bulb", name: "Thought", tell: S.detail ? it.text.split("\n")[0] : "" } : tool(it);
  const end = it.status === "running" ? "running" : it.status === "rejected" ? "rejected" : bad ? "failed" : it.ms ? lasted(it.ms) : "";
  return `<button class="step ${bad ? "bad" : ""} ${open ? "open" : ""}" data-act="step" data-arg="${key}" aria-expanded="${open}">${g(t.icon)}<span class="what">${esc(t.name)}</span><span class="cut grow mono">${esc(t.tell)}</span>${it.files?.length ? count(it.files) : ""}<span class="time">${end}</span>${g("chev", "s turner")}</button>${open ? stepBody(it) : ""}`;
}
function grouped(items, key) {
  const n = {}; let bad = 0;
  for (const i of items) { const k = i.k === "think" ? "thought" : i.name === "shell" ? "command" : i.files?.length ? "edit" : ["read", "grep", "glob"].includes(i.name) ? "look" : "other tool"; n[k] = (n[k] || 0) + 1; if (i.status === "error") bad++; }
  const open = S.open.has(key), files = items.flatMap((i) => i.files || []);
  const words = Object.entries(n).map(([k, v]) => k === "look" ? plural(v, "file read", "files read") : plural(v, k)).join(", ");
  return `<button class="step ${open ? "open" : ""}" data-act="step" data-arg="${key}" aria-expanded="${open}">${g("chev", "s turner")}<span class="cut grow">${words}</span>${bad ? `<span class="time del">${bad} failed</span>` : ""}${files.length ? count(files) : ""}<span class="time">${lasted(items.reduce((a, i) => a + (i.ms || 0), 0))}</span></button>${open ? `<div class="inside">${items.map((i, x) => step(i, key + "." + x)).join("")}</div>` : ""}`;
}
function flow(s, n, list, live) {
  let out = "", group = [], from = 0;
  const flush = (last) => {
    if (!group.length) return;
    const key = `${s.id}:${n}:${from}`;
    out += `<div class="steps">${S.detail === 0 && group.length > 2 && !(live && last) ? grouped(group, key) : group.map((i, x) => step(i, key + "." + x)).join("")}</div>`;
    group = [];
  };
  for (const [it, x] of list) {
    if (it.k === "tool" || it.k === "think") { if (!group.length) from = x; group.push(it); continue; }
    flush();
    if (it.k === "text") out += `<div class="md">${md(it.text)}</div>`;
    else { const key = `${s.id}:${n}:n${x}`; out += `<button class="mark" ${it.body ? `data-act="step" data-arg="${key}"` : "tabindex=-1 style=cursor:default"}><span class="cut">${esc(it.text)}</span></button>${S.open.has(key) ? `<div class="md box">${md(it.body)}</div>` : ""}`; }
  }
  flush(true);
  return out;
}
function folded(s, t, n, list, live) {
  const key = `${s.id}:${n}:w`, pane = S.fold === "pane", open = pane ? S.turn === n : S.open.has(key), files = list.flatMap(([i]) => i.files || []);
  const steps = list.filter(([i]) => i.k !== "text").length + (t.skipped || 0);
  return `<button class="step work ${open ? "open" : ""}" data-act="${pane ? "turn" : "step"}" data-arg="${pane ? n : key}" aria-expanded="${open}">${g("chev", "s turner")}<span class="cut">${live ? "Working" : t.ms ? "Worked for " + lasted(t.ms) : "Worked"}</span><span class="time grow">${plural(steps, "step")}</span>${files.length ? count(files) : ""}</button>${open && !pane ? `<div class="inside">${flow(s, n, list, false)}</div>` : ""}`;
}
function turnHtml(s, t, n) {
  let out = `<section class="turn ${s.run && n === s.turns.length - 1 ? "live" : ""}" data-turn="${n}"><div class="said ${t.shell ? "shell" : ""}">${t.shell ? "! " : ""}${esc(t.text)}${t.files?.length ? `<div class="files">${t.files.map((f) => `<span class="chip">${g("note", "s")}<span class="cut">${esc(f)}</span></span>`).join("")}</div>` : ""}${pictures(t.images)}</div>`;
  if (t.skipped && !S.fold) out += `<div class="mark">${t.skipped} earlier steps were not imported</div>`;
  const live = s.run && n === s.turns.length - 1, all = t.items.map((it, x) => [it, x]), works = ([i]) => i.k === "tool" || i.k === "think";
  if (S.fold && S.detail === 0 && all.some(works)) {
    const last = all.findLast(([i]) => i.k === "text"), now = live && all.at(-1)[0].k !== "text" ? all.at(-1) : null, rest = all.filter((e) => e !== last && e !== now);
    if (rest.some(works)) out += folded(s, t, n, rest, live); else out += flow(s, n, rest, live);
    if (last) out += `<div class="md">${md(last[0].text)}</div>`;
    if (now) out += flow(s, n, [now], live);
  } else out += flow(s, n, all, live);
  const end = live ? `<span id="clock">${s.ask ? "Waiting for you" : "Working"}</span>` : [t.model, t.ms ? lasted(t.ms) : "", t.tps ? t.tps + " tok/s" : ""].filter(Boolean).map(esc).join(" · ") + ({ interrupted: ' · <span class="amber">stopped</span>', failed: ' · <span class="del">failed</span>' }[t.outcome] || "");
  out += `<div class="foot"><b>${esc(cap(t.agent || s.agent))}</b>${end}${live ? "" : `<span class="acts">${btn("copyturn", "copy", "", { kind: "small", title: "Copy reply", arg: n })}${btn("fork", "fork", "", { kind: "small", title: "Fork from here", arg: n })}${btn("undo", "undo", "", { kind: "small", title: "Undo to before this", arg: n })}</span>`}</div></section>`;
  return out;
}

function changed(s, last) {
  const all = new Map();
  for (const t of last ? s.turns.slice(-1) : s.turns) for (const i of t.items) for (const f of i.files || []) {
    const e = all.get(f.file) || { file: f.file, add: 0, del: 0, patches: [] };
    e.add += f.add; e.del += f.del; e.patches.push(f.patch); all.set(f.file, e);
  }
  return [...all.values()];
}

function drawBar() {
  const s = me(), files = changed(s);
  $("bar").innerHTML = btn("side", "left", "", { title: "Sessions (Ctrl+X B)", kind: S.side ? "on" : "" }) + btn("new", "plus", "", { title: "New session (Ctrl+X N)" }) + btn("undo", "undo", "", { title: "Undo the last prompt (Ctrl+X U)", off: !s.turns.length || busy(s) }) +
    `<button class="path" data-act="palette" title="Commands (Ctrl+P)"><span class="cut">${esc(s.dir)}</span><span class="grow"></span><span class="note">Commands</span><kbd>Ctrl P</kbd></button>` +
    btn("find", "search", "", { title: "Find in this session (Ctrl+X F)" }) + btn("term", "term", "", { title: "Terminal (Ctrl+X T)", kind: S.term ? "on" : "" }) +
    `<button class="btn ${S.diff ? "on" : ""}" data-act="diff" title="Changes" ${files.length ? "" : "disabled"}>${g("diff")}${files.length ? count(files) : "<span>Changes</span>"}</button>` + btn("info", "right", "", { title: "Session details", kind: S.info ? "on" : "" });
}
function drawSide() {
  const q = $("filter").value.trim().toLowerCase(), day = new Date().setHours(0, 0, 0, 0), groups = {};
  for (const s of [...S.list].sort((a, b) => b.updated - a.updated)) {
    if (q && !`${s.title} ${s.dir} ${s.model} ${s.turns.map((t) => t.text).join(" ")}`.toLowerCase().includes(q)) continue;
    const m = mood(s), k = m === "asking" ? "Waiting for you" : m === "working" ? "Working" : s.updated >= day ? "Today" : s.updated >= day - 864e5 ? "Yesterday" : "Earlier";
    (groups[k] ||= []).push(s);
  }
  $("sessions").innerHTML = ["Waiting for you", "Working", "Today", "Yesterday", "Earlier"].filter((k) => groups[k]).map((k) => `<div class="head">${k}</div>` + groups[k].map((s) =>
    `<button class="row ${s.id === S.here ? "here" : ""}" data-act="go" data-arg="${s.id}" title="${esc(s.title + "\n" + s.dir + "\n" + s.model)}"><span class="dot ${mood(s)}"></span><span class="cut grow">${esc(s.title)}</span><span class="note">${ago(s.updated)}</span></button>`).join("")).join("") || '<div class="head">Nothing found</div>';
}
function drawTabs() {
  $("tabs").hidden = S.tabs.length < 2;
  $("tabs").innerHTML = S.tabs.map(by).map((s) => `<div class="tab ${s.id === S.here ? "here" : ""}"><button role="tab" aria-selected="${s.id === S.here}" data-act="go" data-arg="${s.id}" title="${esc(s.title)}"><span class="dot ${mood(s)}"></span><span class="cut">${esc(s.title)}</span></button><button data-act="close" data-arg="${s.id}" aria-label="Close ${esc(s.title)}">${g("x", "s")}</button></div>`).join("");
}
function drawTalk(stick) {
  const s = me(), box = $("talk"), low = stick ?? box.scrollHeight - box.scrollTop - box.clientHeight < 60;
  place();
  if (S.diff) drawDiff();
  if (box.hidden) return;
  const more = s.messages > s.turns.length * 2 && !s.fresh ? `<div class="mark" style="margin:0 0 20px">Showing the last ${plural(s.turns.length, "prompt")} of this session</div>` : "";
  $("col").innerHTML = s.turns.length ? more + s.turns.map((t, n) => turnHtml(s, t, n)).join("") : `<div class="hello"><h1>New session</h1><div class="mute">${esc(s.dir)}</div></div>`;
  if (low) box.scrollTop = box.scrollHeight;
  if (S.find) markFound();
}
function drawAbove() {
  const s = me(); let out = "";
  if (S.home) { $("above").innerHTML = ""; return; }
  if (s.queue.length) out += `<div class="held">${s.queue.map((q, i) => `<div class="row"><span class="note">Next</span><span class="cut grow">${esc(q)}</span>${btn("unqueue", "pen", "", { kind: "small", title: "Edit", arg: i })}${btn("dropqueue", "x", "", { kind: "small", title: "Remove", arg: i })}</div>`).join("")}</div>`;
  const a = s.ask;
  if (a?.kind === "permission") out += `<div class="ask" role="alertdialog" aria-label="Permission"><h2>${g("shield")}<span class="grow">${esc(a.title)}</span><span class="note">${esc(s.dir)}</span></h2><div class="box">${a.patch ? patchRows(a.patch) : `<pre><span class="add">$ </span>${esc(a.command)}</pre>`}</div>${a.why ? `<div class="note" style="margin-top:10px">${esc(a.why)}</div>` : ""}<div class="does">${btn("allow", "", "Allow once", { kind: "primary" })}${btn("always", "", "Always allow", { kind: "fill", title: `Always allow ${a.rule}` })}${btn("reject", "", "Reject", { kind: "fill" })}<span class="note cut">Always allows <span class="mono">${esc(a.rule)}</span></span></div></div>`;
  if (a?.kind === "question") out += `<div class="ask" role="dialog" aria-label="Question"><h2>${g("note")}${esc(a.title)}</h2>${a.options.map((o, i) => `<button class="choice" data-act="answer" data-arg="${i}"><kbd>${i + 1}</kbd><span><div>${esc(o[0])}</div><div class="note">${esc(o[1])}</div></span></button>`).join("")}<div class="note" style="margin:8px 12px 0">Or write your own answer below.</div></div>`;
  $("above").innerHTML = out;
}
function drawWrite() {
  const s = me(), p = $("prompt"), shell = p.value.startsWith("!");
  $("write").classList.toggle("shell", shell);
  p.placeholder = S.home ? "Start something new" : s.ask?.kind === "question" ? "Write an answer" : busy(s) ? "Write what to do next" : "Ask for something. / for commands, @ for files, ! for a shell command";
  p.style.height = "auto"; p.style.height = Math.min(260, p.scrollHeight) + "px";
  $("clips").hidden = !s.clips.length;
  $("clips").innerHTML = s.clips.map((c, i) => `<button class="chip" data-act="unclip" data-arg="${i}" title="Remove">${g("note", "s")}<span class="cut">${esc(c)}</span>${g("x", "s")}</button>`).join("");
  if (S.home) { $("tools").innerHTML = `<span class="note grow cut" style="margin-left:10px">${esc(s.dir)}</span>` + btn("send", "up", "", { kind: "primary", title: "Start", off: !p.value.trim() }); return; }
  $("tools").innerHTML = btn("attach", "clip", "", { kind: "small", title: "Attach files" }) + btn("agents", "", cap(s.agent), { kind: "small", title: "Agent (Shift+Tab for the next)" }) + btn("models", "", s.model, { kind: "small", title: "Model (Ctrl+X M)" }) + btn("variants", "", cap(s.variant), { kind: "small", title: "Variant (Ctrl+T for the next)" }) +
    `<span class="grow"></span><span class="note cut" style="margin-right:8px">${shell ? "Runs in your shell" : S.permission === "auto" ? '<span class="amber">Allows everything not denied</span>' : ""}</span>` +
    (busy(s) ? btn("stop", "stop", "", { kind: "fill", title: "Stop (Escape twice)" }) : "") + btn("send", "up", "", { kind: "primary", title: busy(s) ? "Add to the queue" : "Send", off: !p.value.trim() });
}
function drawInfo() {
  if ($("info").hidden) return;
  const s = me(), part = s.limit ? s.context / s.limit * 100 : 0, files = changed(s), ok = D.mcp.filter((m) => m.status === "connected").length;
  const line = (a, b, act) => `<${act ? "button" : "div"} class="${act ? "row" : "line"}" ${act || ""}><span class="cut grow ${act ? "" : "mute"}">${a}</span>${b}</${act ? "button" : "div"}>`;
  let out = `<div class="head"><span>Context</span><span>${part.toFixed(0)}%</span></div><div class="meter"><i class="${part > 85 ? "high" : ""}" style="width:${Math.min(100, part)}%"></i></div>` + line("Used", `${tokens(s.context)} of ${tokens(s.limit)}`) + line("From cache", s.context ? Math.round(s.cached / s.context * 100) + "%" : "0%") + line("Provider", `<span class="cut">${esc(s.provider)}</span>`) + line("Messages", s.messages.toLocaleString("en"));
  if (files.length) out += `<div class="head"><span>Changed files</span><span>${files.length}</span></div>` + files.slice(0, 8).map((f) => line(esc(base(f.file)), count([f]), `data-act="diff" data-arg="${esc(f.file)}" title="${esc(f.file)}"`)).join("") + (files.length > 8 ? line(`<span class="mute">${files.length - 8} more</span>`, "", 'data-act="diff"') : "");
  if (s.children.length) out += `<div class="head"><span>Subagents</span><span>${s.children.length}</span></div>` + s.children.map((c) => line(esc(c.title), `<span class="note ${c.status === "succeeded" ? "" : "amber"}">${c.status === "succeeded" ? "done" : esc(c.status)}</span>`, `data-act="child" title="${esc(c.agent + " · " + c.model)}"`)).join("");
  for (const u of D.usage) out += `<div class="head"><span>${esc(u.name)} limits</span><span>used</span></div>` + u.windows.map((w) => `<div class="line"><span class="grow mute">${esc(w.name)}</span><span class="note">resets in ${until(w.resets)}</span><span>${w.used}%</span></div><div class="meter"><i class="${w.used > 85 ? "high" : ""}" style="width:${w.used}%"></i></div>`).join("");
  out += `<div class="head"><span>MCP servers</span><span>${ok} of ${D.mcp.length}</span></div>` + D.mcp.map((m) => line(esc(m.name), `<span class="note ${m.status === "needs_auth" ? "amber" : ""}">${{ connected: "on", needs_auth: "sign in", disabled: "off" }[m.status] || esc(m.status)}</span>`, `data-act="mcp" data-arg="${esc(m.name)}"`)).join("");
  $("info").innerHTML = out;
}
function drawStatus() {
  const s = me(), m = mood(s);
  const word = s.ask ? "Waiting for you" : s.run ? S.escaped ? "Press Escape again to stop" : "Working" : m === "working" ? "Was working when this was imported" : m === "stopped" ? "Stopped" : "Ready";
  $("status").innerHTML = `<span class="${s.ask || S.escaped ? "amber" : ""}">${word}</span>${s.queue.length ? `<span>${s.queue.length} queued</span>` : ""}<span class="grow"></span>${S.find ? `<span id="found"></span>` : ""}<button data-act="detail" title="Change how much of each step is shown">${["Steps grouped", "Every step", "Every step, opened"][S.detail]}</button><button data-act="context">${tokens(s.context)} of ${tokens(s.limit)}</button><button data-act="leader">Ctrl X shortcuts</button>`;
}
// The only place that shows or hides a part. A design can have its own.
function place() {
  const full = !!S.diff || S.home;
  $("side").hidden = !S.side; $("info").hidden = !S.info || full; $("term").hidden = !S.term;
  $("diff").hidden = !S.diff; $("home").hidden = !S.home; $("talk").hidden = full; $("dock").hidden = !!S.diff && !me().ask;
}
function drawHome() {}
function draw(stick) { place(); drawHome(); drawBar(); drawSide(); drawTabs(); drawAbove(); drawWrite(); drawInfo(); drawStatus(); drawTalk(stick); document.title = me().title + " - breadcode"; }

function drawDiff() {
  const v = S.diff, files = changed(me(), v.last), was = $("patches")?.scrollTop || 0;
  if (!files.some((f) => f.file === v.file)) v.file = files[0]?.file;
  const shown = v.single ? files.filter((f) => f.file === v.file) : files;
  $("diff").innerHTML = `${v.tree ? `<div class="tree"><div class="head">${plural(files.length, "file")}, ${v.done.size} reviewed</div>${files.map((f) => `<button class="row ${f.file === v.file ? "here" : ""}" data-act="difffile" data-arg="${esc(f.file)}" title="${esc(f.file)}">${v.done.has(f.file) ? g("check", "s") : ""}<span class="cut grow">${esc(base(f.file))}</span>${count([f])}</button>`).join("")}</div>` : ""}
    <div class="patches" id="patches"><div style="display:flex;gap:4px;padding-bottom:8px;align-items:center">${btn("dscope", "", v.last ? "Last turn" : "Whole session", { kind: "fill", title: "Change what is compared (D)" })}${btn("dsplit", "", v.split ? "Side by side" : "One column", { kind: "fill", title: "Change the view (V)" })}${btn("dsingle", "", v.single ? "One file" : "All files", { kind: "fill", title: "One file or all (S)" })}<span class="grow"></span>${btn("diff", "x", "", { title: "Close (Escape)" })}</div>
    ${shown.map((f) => `<div class="patch ${f.file === v.file ? "here" : ""}" data-file="${esc(f.file)}"><button data-act="dmark" data-arg="${esc(f.file)}" title="Mark as reviewed (M)">${g(v.done.has(f.file) ? "check" : "box")}<span class="cut grow mono">${esc(f.file)}</span>${count([f])}</button>${v.done.has(f.file) ? "" : f.patches.map((p) => patchRows(p, v.split)).join("")}</div>`).join("") || '<div class="head">No files were changed</div>'}</div>`;
  $("patches").scrollTop = was;
}
function showFile(file) { S.diff.file = file; drawDiff(); const e = [...document.querySelectorAll(".patch")].find((x) => x.dataset.file === file); if (e) $("patches").scrollTop = e.offsetTop - $("patches").offsetTop; }

// One dialog serves every list.
let dialog = null;
function pick({ title, items, hint = "Search", empty = "Nothing found", at = 0, keep = false }) {
  dialog = { items, at, keep, shown: items };
  $("veil").innerHTML = `<div class="dialog" role="dialog" aria-modal="true" aria-label="${esc(title)}"><h2>${esc(title)}</h2><input class="field" id="dq" placeholder="${esc(hint)}" aria-label="${esc(hint)}" autocomplete="off"><div class="list" id="dl"></div></div>`;
  $("veil").hidden = false;
  dialog.draw = () => {
    const words = $("dq").value.toLowerCase().split(/\s+/).filter(Boolean);
    dialog.shown = dialog.items.filter((i) => words.every((w) => `${i.text} ${i.note || ""} ${i.group || ""} ${i.also || ""}`.toLowerCase().includes(w)));
    dialog.at = Math.max(0, Math.min(dialog.at, dialog.shown.length - 1));
    let group;
    $("dl").innerHTML = dialog.shown.map((i, n) => (i.group && i.group !== group ? `<div class="head">${esc(group = i.group)}</div>` : "") + `<button class="row ${n === dialog.at ? "here" : ""}" data-act="picked" data-arg="${n}">${i.icon ? g(i.icon) : ""}<span class="cut" style="flex:none;max-width:70%">${esc(i.text)}</span><span class="note cut grow">${esc(i.note)}</span>${i.on ? g("check") : ""}${i.key ? `<kbd>${esc(i.key)}</kbd>` : ""}</button>`).join("") || `<div class="head">${esc(empty)}</div>`;
    $("dl").querySelector(".here")?.scrollIntoView({ block: "nearest" });
  };
  $("dq").oninput = () => { dialog.at = 0; dialog.draw(); };
  dialog.draw(); $("dq").focus();
}
function askText(title, value, done) {
  dialog = { text: done };
  $("veil").innerHTML = `<div class="dialog" role="dialog" aria-modal="true" aria-label="${esc(title)}"><h2>${esc(title)}</h2><input class="field" id="dq" autocomplete="off"><div style="display:flex;justify-content:flex-end;gap:8px">${btn("shut", "", "Cancel", { kind: "fill" })}${btn("textdone", "", "OK", { kind: "primary" })}</div></div>`;
  $("veil").hidden = false; $("dq").value = value; $("dq").select();
}
function shut() { dialog = null; $("veil").hidden = true; $("prompt").focus(); }
function picked(n) { const i = dialog.shown[n]; if (!i) return; if (dialog.keep) { i.run(); dialog?.draw(); } else { shut(); i.run(); } }

function go(id) {
  if (!S.home) me().draft = $("prompt").value;
  S.home = false;
  if (!S.tabs.includes(id)) S.tabs.push(id);
  S.here = id; S.diff = null; S.find = ""; S.escaped = false; S.sug = null; $("sug").hidden = true;
  if (me().status === "unread") me().status = "idle";
  $("prompt").value = me().draft; draw(true); $("prompt").focus();
}
function fresh(from = {}) {
  const s = me(), id = "new-" + Date.now();
  S.list.unshift({ id, title: "New session", dir: s.dir, agent: s.agent, model: s.model, provider: s.provider, variant: s.variant, limit: s.limit, context: 0, cached: 0, messages: 0, updated: Date.now(), status: "idle", turns: [], children: [], draft: "", clips: [], queue: [], undone: [], ask: null, run: null, fresh: true, ...from });
  go(id);
}
function close(id) {
  if (S.tabs.length === 1) { S.closed.push(id); S.tabs = []; return fresh(); }
  const n = S.tabs.indexOf(id); S.closed.push(id); S.tabs.splice(n, 1);
  if (id === S.here) { me().draft = $("prompt").value; S.here = S.tabs[Math.min(n, S.tabs.length - 1)]; $("prompt").value = me().draft; S.diff = null; }
  draw(true);
}
const near = (n) => { const i = S.tabs.indexOf(S.here); go(S.tabs[(i + n + S.tabs.length) % S.tabs.length]); };

// A made-up turn. It belongs to its session, so it goes on in the background.
const PATCH = "@@ -1,4 +1,5 @@\n # breadcode\n \n-A frontend for OpenCode.\n+A native frontend for OpenCode, built for Knead and\n+Bread OS.\n ";
function later(s, ms, then) { const run = s.run; run.timer = setTimeout(() => { if (s.run === run) then(); }, ms); }
function seen(s) { s.updated = Date.now(); if (s.id === S.here) draw(); else { drawSide(); drawTabs(); drawBar(); drawHome(); } }
function send(s, text) {
  const shell = text.startsWith("!");
  s.undone = []; s.status = "idle";
  if (!s.turns.length && s.title === "New session") s.title = text.slice(0, 60);
  const t = { text: shell ? text.slice(1).trim() : text, shell, files: s.clips, items: [], agent: s.agent, model: s.model, ms: 0, at: Date.now() };
  s.clips = []; s.turns.push(t); s.messages += 2; s.run = { t };
  seen(s); if (s.id === S.here) $("talk").scrollTop = 1e9;
  if (shell) return later(s, 500, () => { t.items.push({ k: "tool", name: "shell", status: "completed", ms: 500, input: { command: t.text }, out: "This is a mockup, so nothing was run." }); finish(s, "succeeded"); });
  later(s, 700, () => {
    t.items.push({ k: "think", text: "This turn is an example. It shows how thoughts, tools and permissions arrive.", ms: 700 }, { k: "tool", name: "read", status: "completed", ms: 12, input: { path: s.dir + "/README.md" }, out: "# breadcode" });
    seen(s);
    later(s, 700, () => permit(s, { title: "Run this command?", command: "git status --short && git diff --stat", rule: "git status *" }, { k: "tool", name: "shell", ms: 340, input: { command: "git status --short && git diff --stat" }, out: "This is a mockup, so nothing was run." }, () =>
      permit(s, { title: "Edit README.md?", patch: PATCH, rule: "edit README.md" }, { k: "tool", name: "edit", ms: 20, input: { path: s.dir + "/README.md" }, files: [{ file: s.dir + "/README.md", patch: PATCH, add: 2, del: 1 }] }, () => speak(s))));
  });
}
// A session has its own mode, or follows the default. None without the plugin.
const guardOf = (s) => !D.guard ? null : s.guard || { mode: D.guard.default, scope: "default" };
function guardLog(action, verdict) {
  const g = D.guard.stats; if (!g) return;
  g[verdict === "escalate" ? "prompted" : "autoDenied"]++;
  g.recent = [...g.recent, { t: new Date().toISOString(), action, verdict, conf: 1 }].slice(-12);
}
function permit(s, ask, item, then) {
  if (s.agent === "plan" && ask.patch) { s.run.t.items.push({ ...item, files: null, status: "error", out: "The plan agent cannot edit files." }); return then(); }
  const on = () => { item.status = "running"; s.run.t.items.push(item); seen(s); later(s, 600, () => { item.status = "completed"; seen(s); later(s, 300, then); }); };
  if (s.allowed?.includes(ask.rule)) return on();
  // The guard answers before anything else can: it never opens a prompt here.
  if (guardOf(s)?.mode === "autonomous") {
    s.run.t.items.push({ ...item, files: null, status: "error", ms: 0, guard: true, out: "[jev-guard denied in autonomous mode] Static permission requires confirmation. No approval prompt will be opened." });
    guardLog(ask.patch ? "edit" : "shell", "mode-deny"); seen(s); return later(s, 500, then);
  }
  if (S.permission === "auto") return on();
  if (guardOf(s)) { ask.why = "jev-guard: this needs your approval by rule"; guardLog(ask.patch ? "edit" : "shell", "escalate"); }
  s.ask = { kind: "permission", ...ask, yes: on, no: () => { s.run.t.items.push({ ...item, files: null, status: "rejected", out: "You rejected this." }); finish(s, "interrupted"); } };
  seen(s);
}
function speak(s) {
  const all = "This is an example reply: the mockup is not connected to OpenCode, and no files were changed.\n\nIn breadcode, replies arrive here as they are written. You can **switch tabs** while one is running, write the next prompt, or press `Escape` twice to stop.".split(/(?<=\s)/);
  const item = { k: "text", text: "" }; s.run.t.items.push(item);
  const on = () => { item.text += all.splice(0, 3).join(""); if (s.id === S.here && !$("talk").hidden) drawTalk(); if (all.length) later(s, 45, on); else finish(s, "succeeded"); };
  on();
}
function finish(s, outcome) {
  const t = s.run.t; clearTimeout(s.run.timer); t.ms = Date.now() - t.at; t.outcome = outcome;
  for (const i of t.items) if (i.status === "running") i.status = "error";
  s.run = null; s.ask = null; s.context += 1800; S.escaped = false;
  if (s.id !== S.here || S.home) s.status = outcome === "succeeded" ? "unread" : "stopped";
  seen(s);
  if (s.queue.length && outcome === "succeeded") send(s, s.queue.shift());
}
function submit() {
  const p = $("prompt"), text = p.value.trim(), s = me();
  if (!text) return;
  S.history.push(text); S.at = -1; p.value = ""; hideSug();
  if (text[0] === "/") {
    const [name] = text.slice(1).split(" "), c = commands().find((c) => c.slash === name || c.slashes?.includes(name));
    if (c) { drawWrite(); return c.run(); }
    if (![...D.commands, ...D.skills].some((c) => c.id === name)) { p.value = text; drawWrite(); return toast(`There is no command called /${name}`); }
  }
  if (S.home) { fresh(); return send(me(), text); }
  if (s.ask?.kind === "question") { answer(text); return; }
  if (busy(s)) { s.queue.push(text); seen(s); return; }
  send(s, text);
}
function answer(text) { const s = me(), a = s.ask; s.ask = null; a.done(text); seen(s); }

function undo(n) {
  const s = me(); n = n === "" || n === undefined ? s.turns.length - 1 : +n;
  if (busy(s) || n < 0) return;
  const gone = s.turns.splice(n); s.undone.push(gone); $("prompt").value = (gone[0].shell ? "! " : "") + gone[0].text;
  draw(true); toast(`${plural(gone.length, "prompt")} undone. Redo brings ${gone.length === 1 ? "it" : "them"} back`);
}
function redo() { const s = me(), t = s.undone.pop(); if (!t) return toast("There is nothing to redo"); s.turns.push(...t); $("prompt").value = ""; draw(true); }
const reply = (t) => t.items.filter((i) => i.k === "text").map((i) => i.text).join("\n\n");
const transcript = (s) => `# ${s.title}\n\n` + s.turns.map((t) => `## ${t.text}\n\n${t.items.filter((i) => i.k === "tool").map((i) => `- ${tool(i).name}: ${tool(i).tell}`).join("\n")}\n\n${reply(t)}`).join("\n\n");
function save() { const s = me(), a = document.createElement("a"); a.href = URL.createObjectURL(new Blob([transcript(s)], { type: "text/markdown" })); a.download = s.title.replace(/[^\w-]+/g, "-") + ".md"; a.click(); setTimeout(() => URL.revokeObjectURL(a.href), 1000); }
function compact() { const s = me(); if (busy(s) || !s.turns.length) return; s.turns.push({ text: "/compact", items: [{ k: "note", text: "Context compacted", body: "An example. OpenCode writes a summary of the session here, and goes on from it." }], agent: s.agent, model: s.model, ms: 900, outcome: "succeeded" }); s.context = Math.round(s.context * .06); s.cached = 0; draw(true); }
function markFound() {
  const q = S.find.toLowerCase(), walk = document.createTreeWalker($("col"), NodeFilter.SHOW_TEXT), hits = [];
  while (walk.nextNode()) { const i = walk.currentNode.data.toLowerCase().indexOf(q); if (i >= 0) hits.push([walk.currentNode, i]); }
  for (const [n, i] of hits) { const r = document.createRange(); r.setStart(n, i); r.setEnd(n, i + q.length); r.surroundContents(document.createElement("mark")); }
  if ($("found")) $("found").textContent = `"${S.find}": ${plural(hits.length, "match", "matches")}`;
  return hits.length;
}
function setLook(name) {
  const [bg, fg, accent, on, day] = LOOKS[name]; S.look = name;
  for (const [k, v] of Object.entries({ bg, fg, accent, on })) document.documentElement.style.setProperty("--" + k, v);
  document.documentElement.classList.toggle("day", day);
}
const setAgent = (id) => { me().agent = id; draw(); };
const primary = () => D.agents.filter((a) => a.mode !== "subagent");
const variants = () => ["default", ...(D.models.find((m) => m.name === me().model && m.provider === me().provider)?.variants || [])];
const next = (all, now) => all[(all.indexOf(now) + 1) % all.length];

const A = {
  side() { S.side = !S.side; draw(); }, info() { S.info = !S.info; draw(); }, new() { fresh(); }, go, close,
  term() { S.term = !S.term; draw(); if (S.term) $("line").focus(); },
  diff(file) { if (S.diff && !file) { S.diff = null; return draw(); } if (!changed(me()).length) return toast("No files were changed"); S.diff = { file, split: false, single: false, last: false, tree: true, done: new Set() }; draw(); $("prompt").blur(); if (file) showFile(file); },
  difffile: (f) => showFile(f), dscope() { S.diff.last = !S.diff.last; drawDiff(); }, dsplit() { S.diff.split = !S.diff.split; drawDiff(); }, dsingle() { S.diff.single = !S.diff.single; drawDiff(); },
  dmark(f) { const d = S.diff.done; d.has(f) ? d.delete(f) : d.add(f); S.diff.file = f; drawDiff(); },
  step(key) { const was = S.detail === 2 && !key.includes(":n") ? !S.open.has("-" + key) : S.open.has(key); if (S.detail === 2 && !key.includes(":n")) was ? S.open.add("-" + key) : S.open.delete("-" + key); else was ? S.open.delete(key) : S.open.add(key); drawTalk(false); },
  detail() { S.detail = (S.detail + 1) % 3; drawStatus(); drawTalk(false); },
  palette() { pick({ title: "Commands", hint: "Search commands", items: commands().map((c) => ({ ...c, note: c.slash ? "/" + c.slash : "" })) }); },
  sessions() { pick({ title: "Sessions", items: S.list.map((s) => ({ text: s.title, note: `${base(s.dir)} · ${ago(s.updated)}`, on: s.id === S.here, run: () => go(s.id) })) }); },
  models() { const s = me(); pick({ title: "Model", at: Math.max(0, D.models.findIndex((m) => m.name === s.model && m.provider === s.provider)), items: D.models.map((m) => ({ text: m.name, note: tokens(m.limit), group: m.provider, on: m.name === s.model && m.provider === s.provider, run: () => { Object.assign(s, { model: m.name, provider: m.provider, limit: m.limit, variant: "default" }); draw(); } })) }); },
  variants() { pick({ title: "Variant", items: variants().map((v) => ({ text: cap(v), on: v === me().variant, run: () => { me().variant = v; draw(); } })) }); },
  agents() { pick({ title: "Agent", items: primary().map((a) => ({ text: cap(a.id), note: a.about, on: a.id === me().agent, run: () => setAgent(a.id) })) }); },
  timeline() { pick({ title: "Timeline", items: me().turns.map((t, n) => ({ text: t.text.split("\n")[0], note: t.ms ? lasted(t.ms) : "", run: () => { S.diff = null; draw(false); document.querySelector(`[data-turn="${n}"]`).scrollIntoView(); } })) }); },
  mcps() { pick({ title: "MCP servers", keep: true, items: D.mcp.map((m) => ({ text: m.name, get note() { return { connected: "On", needs_auth: "Needs you to sign in", disabled: "Off" }[m.status] || m.status; }, get on() { return m.status === "connected"; }, run: () => A.mcp(m.name) })) }); },
  mcp(name) { const m = D.mcp.find((m) => m.name === name); if (m.status === "needs_auth") return toast(`breadcode would open the sign in page for ${name}`); m.status = m.status === "connected" ? "disabled" : "connected"; drawInfo(); },
  skills() { pick({ title: "Skills", items: D.skills.map((k) => ({ text: k.id, note: k.about, run: () => { $("prompt").value = `/${k.id} `; drawWrite(); } })) }); },
  subagents() { pick({ title: "Subagents", empty: "This session has no subagents", items: me().children.map((c) => ({ text: c.title, note: `${c.agent} · ${c.model} · ${c.status}`, run: () => A.child() })) }); },
  child() { toast("Subagent conversations were not imported"); },
  queued() { pick({ title: "Queued prompts", empty: "Nothing is queued", items: me().queue.map((q, i) => ({ text: q, note: "Edit", run: () => A.unqueue(i) })) }); },
  context() { S.info = true; S.diff = null; draw(); },
  settings() {
    const flag = (text, get, set) => ({ text, get note() { return get(); }, run: set });
    pick({ title: "Settings", keep: true, items: [
      flag("Permissions", () => S.permission === "auto" ? "Allow everything not denied" : "Ask me", () => { S.permission = S.permission === "auto" ? "prompt" : "auto"; draw(); }),
      flag("Steps", () => ["Grouped", "Every step", "Every step, opened"][S.detail], A.detail),
      flag("Colours from the wallpaper", () => S.look, () => setLook(next(Object.keys(LOOKS), S.look))),
    ] });
  },
  looks() { pick({ title: "Colours from the wallpaper", items: Object.keys(LOOKS).map((l) => ({ text: l, on: l === S.look, run: () => setLook(l) })) }); },
  rename() { const s = me(); askText("Rename session", s.title, (v) => { if (v.trim()) s.title = v.trim(); draw(); }); },
  move() { const s = me(); askText("Move session to a folder", s.dir, (v) => { if (v.trim()) s.dir = v.trim(); draw(); }); },
  remove() { const s = me(); pick({ title: `Delete "${s.title}"?`, items: [{ text: "Keep it", run() {} }, { text: "Delete it from this mockup", icon: "x", run: () => { clearTimeout(s.run?.timer); s.run = null; if (S.tabs.length === 1) fresh(); else { S.here = S.tabs[S.tabs.indexOf(s.id) ? S.tabs.indexOf(s.id) - 1 : 1]; } S.tabs = S.tabs.filter((t) => t !== s.id); S.closed = S.closed.filter((t) => t !== s.id); S.list = S.list.filter((x) => x !== s); $("prompt").value = me().draft; draw(true); } }] }); },
  fork(n) { const s = me(), turns = structuredClone(s.turns.slice(0, n === "" || n === undefined ? undefined : +n + 1)); if (busy(s)) return toast("Wait for this turn to end first"); fresh({ title: s.title + " (fork)", turns, context: s.context, cached: s.cached, messages: turns.length * 2 }); },
  undo, redo, compact, export: save,
  copyturn(n) { copy(reply(me().turns[+n]), "Reply"); }, copylast() { const t = [...me().turns].reverse().find(reply); t ? copy(reply(t), "Reply") : toast("There is no reply yet"); },
  copyall() { copy(transcript(me()), "Transcript"); }, copyid() { copy(me().id, "Session ID"); },
  find() { S.diff = null; askText("Find in this session", S.find, (v) => { S.find = v.trim(); if (S.fold && !S.detail) S.detail = 1; draw(false); if (S.find) toast(plural(document.querySelectorAll("mark").length, "match", "matches")); document.querySelector("mark")?.scrollIntoView({ block: "center" }); }); },
  reopen() { const id = S.closed.pop(); id && by(id) ? go(id) : toast("No tab to reopen"); },
  attach() { $("pickfile").click(); }, unclip(i) { me().clips.splice(+i, 1); drawWrite(); },
  send: submit, stop() { if (busy(me())) finish(me(), "interrupted"); },
  allow() { const a = me().ask; me().ask = null; a.yes(); }, always() { const s = me(), a = s.ask; (s.allowed ||= []).push(a.rule); s.ask = null; a.yes(); }, reject() { const a = me().ask; me().ask = null; a.no(); },
  answer(i) { answer(me().ask.options[+i][0]); },
  unqueue(i) { $("prompt").value = me().queue.splice(+i, 1)[0]; seen(me()); $("prompt").focus(); }, dropqueue(i) { me().queue.splice(+i, 1); seen(me()); },
  question() {
    const s = me(); if (busy(s)) return toast("Wait for this turn to end first");
    const t = { text: "Show an example question", items: [], agent: s.agent, model: s.model, at: Date.now() }; s.turns.push(t); s.run = { t };
    s.ask = { kind: "question", title: "Where should the todos go?", options: [["Beside the conversation", "Always in view on a wide window"], ["Above the prompt", "Closer to where you write"], ["In their own view", "Out of the way until you want them"]], done: (v) => { t.items.push({ k: "tool", name: "question", status: "completed", ms: 0, answers: [["Where should the todos go?", v]] }); finish(s, "succeeded"); } };
    draw(true);
  },
  picture(n) {
    const i = PICTURES[+n];
    dialog = { shown: [], at: 0, draw() {} };
    $("veil").innerHTML = `<button class="viewer" data-act="shut" aria-label="Close"><img src="${i.src}" alt="${esc(base(i.name))}"><span class="note">${esc(i.name)}</span></button>`;
    $("veil").hidden = false; $("veil").firstChild.focus();
  },
  leader() { S.leader = !S.leader; drawKeys(); }, picked: (n) => picked(+n), shut, textdone() { const d = dialog.text, v = $("dq").value; shut(); d(v); }, sugpick: (n) => takeSug(+n),
};

// Letters are pressed after Ctrl+X, as in OpenCode. D, I and V are new here.
const C = (group, text, act, key = "", slash = "", also = "") => ({ group, text, run: () => A[act](), key: key.length === 1 || ["Down", "Enter"].includes(key) ? `Ctrl X  ${key}` : key, letter: key.length === 1 ? key.toLowerCase() : "", slash, also });
const COMMANDS = [
  C("Session", "New session", "new", "N", "new", "clear"), C("Session", "Sessions", "sessions", "L", "sessions", "resume continue"), C("Session", "Timeline", "timeline", "G", "timeline"), C("Session", "Find in this session", "find", "F", "find"),
  C("Session", "Undo the last prompt", "undo", "U", "undo"), C("Session", "Redo", "redo", "R", "redo"), C("Session", "Fork session", "fork", "", "fork"), C("Session", "Compact context", "compact", "C", "compact", "summarize"),
  C("Session", "Rename session", "rename", "Ctrl R", "rename"), C("Session", "Move session", "move", "", "move"), C("Session", "Delete session", "remove", "", "delete"), C("Session", "Queued prompts", "queued", "Q", "queued"), C("Session", "Subagents", "subagents", "", "subagents"),
  C("Session", "Copy the last reply", "copylast", "Y", "copy"), C("Session", "Copy transcript", "copyall"), C("Session", "Copy session ID", "copyid"), C("Session", "Export session", "export", "X", "export"),
  C("Agent", "Model", "models", "M", "models"), C("Agent", "Agent", "agents", "A", "agents"), C("Agent", "Variant", "variants", "", "variants", "thinking effort"), C("Agent", "Skills", "skills", "", "skills"), C("Agent", "MCP servers", "mcps", "", "mcps"), C("Agent", "Usage limits and status", "context", "S", "status", "usage"),
  C("View", "Changes", "diff", "D", "diff"), C("View", "Terminal", "term", "T", "terminal"), C("View", "Show or hide sessions", "side", "B"), C("View", "Show or hide session details", "info", "I"), C("View", "Change how much of each step is shown", "detail", "V", "", "thinking verbosity"),
  C("View", "Close tab", "close", "W"), C("View", "Reopen closed tab", "reopen", "Ctrl Shift T"), C("View", "Colours from the wallpaper", "looks", "", "theme"), C("View", "Settings", "settings", "", "settings"), C("View", "Show an example question", "question"),
];
COMMANDS.find((c) => c.text === "Close tab").run = () => close(S.here);
// With every session in view, there is not one for the rest to act on.
const commands = () => S.home ? COMMANDS.filter((c) => ["New session", "Sessions", "Reopen closed tab", "Colours from the wallpaper", "Settings", "MCP servers"].includes(c.text)) : COMMANDS;
function drawKeys() {
  $("keys").hidden = !S.leader;
  $("keys").innerHTML = commands().filter((c) => c.letter).map((c) => `<button data-act="letter" data-arg="${c.letter}"><span>${esc(c.text)}</span><kbd>${c.letter.toUpperCase()}</kbd></button>`).join("") + `<button data-act="letter" data-arg="1"><span>Go to a tab</span><kbd>1 to 9</kbd></button>`;
}
A.letter = (k) => { S.leader = false; drawKeys(); if (/^[1-9]$/.test(k)) { if (S.tabs[k - 1]) go(S.tabs[k - 1]); return; } commands().find((c) => c.letter === k)?.run(); };

function suggest() {
  const p = $("prompt"), left = p.value.slice(0, p.selectionStart); let items = [], from = 0;
  const slash = left.match(/^\/(\S*)$/), at = left.match(/(?:^|\s)@(\S*)$/);
  if (slash) {
    const all = [...commands().filter((c) => c.slash).map((c) => ({ text: "/" + c.slash, note: c.text, run: () => { p.value = ""; drawWrite(); c.run(); } })), ...D.commands.map((c) => ({ text: "/" + c.id, note: c.about, put: `/${c.id} ` })), ...D.skills.map((c) => ({ text: "/" + c.id, note: c.about, put: `/${c.id} ` }))];
    items = all.filter((i) => i.text.slice(1).startsWith(slash[1].toLowerCase()));
  } else if (at) {
    from = left.length - at[1].length - 1; const q = at[1].toLowerCase(), files = new Set();
    for (const t of me().turns) for (const i of t.items) { if (i.input?.path) files.add(String(i.input.path)); for (const f of i.files || []) files.add(f.file); }
    items = [...D.agents.filter((a) => a.mode === "subagent").map((a) => ({ text: "@" + a.id, note: a.about, put: `@${a.id} ` })), ...[...files].map((f) => ({ text: "@" + base(f), note: f, put: `@${f} ` }))].filter((i) => (i.text + i.note).toLowerCase().includes(q));
  }
  S.sug = items.length ? { items: items.slice(0, 40), at: 0, from } : null; drawSug();
}
function drawSug() {
  $("sug").hidden = !S.sug; if (!S.sug) return;
  $("sug").innerHTML = `<div>${S.sug.items.map((i, n) => `<button class="row ${n === S.sug.at ? "here" : ""}" data-act="sugpick" data-arg="${n}"><span style="flex:none">${esc(i.text)}</span><span class="note cut grow">${esc(i.note)}</span></button>`).join("")}</div>`;
  $("sug").querySelector(".here").scrollIntoView({ block: "nearest" });
}
function hideSug() { S.sug = null; $("sug").hidden = true; }
function takeSug(n) { const i = S.sug.items[n], p = $("prompt"), from = S.sug.from, end = p.selectionStart; hideSug(); if (i.run) return i.run(); p.value = p.value.slice(0, from) + i.put + p.value.slice(end); p.focus(); p.selectionStart = p.selectionEnd = from + i.put.length; drawWrite(); }

document.addEventListener("click", (e) => {
  const b = e.target.closest("[data-act]");
  if (b && !b.disabled) return A[b.dataset.act](b.dataset.arg ?? "");
  if (e.target === $("veil")) shut();
  if (S.leader) { S.leader = false; drawKeys(); }
});
document.addEventListener("auxclick", (e) => { const b = e.target.closest('.tab [data-act="go"]'); if (b && e.button === 1) close(b.dataset.arg); });
$("filter").oninput = drawSide;
$("filter").onkeydown = (e) => { if (e.key === "Enter") $("sessions").querySelector(".row")?.click(); };
$("prompt").oninput = () => { S.at = -1; suggest(); drawWrite(); };
const clip = (files) => { me().clips.push(...[...files].map((f) => f.name || "Image")); drawWrite(); };
$("pickfile").onchange = (e) => { clip(e.target.files); e.target.value = ""; };
$("prompt").onpaste = (e) => { if (e.clipboardData.files.length) { e.preventDefault(); clip(e.clipboardData.files); } };
$("write").ondragover = (e) => { e.preventDefault(); $("write").classList.add("drop"); };
$("write").ondragleave = () => $("write").classList.remove("drop");
$("write").ondrop = (e) => { e.preventDefault(); $("write").classList.remove("drop"); clip(e.dataTransfer.files); };
$("line").onkeydown = (e) => { if (e.key === "Enter" && e.target.value) { $("screen").textContent += `$ ${e.target.value}\nThis is a mockup, so nothing was run.\n`; $("screen").scrollTop = 1e9; e.target.value = ""; } };

document.addEventListener("keydown", (e) => {
  const k = e.key.toLowerCase(), p = $("prompt"), typing = /INPUT|TEXTAREA/.test(document.activeElement.tagName), s = me();
  const take = (f) => { e.preventDefault(); f(); };
  if (S.leader) { if (["control", "shift", "alt"].includes(k)) return; return take(() => { if (k === "escape") { S.leader = false; drawKeys(); } else A.letter(k); }); }
  if (dialog) {
    if (k === "escape") return take(shut);
    if (dialog.text) { if (k === "enter" && e.target === $("dq")) take(A.textdone); return; }
    if (k === "arrowdown" || (e.ctrlKey && k === "n")) return take(() => { dialog.at++; dialog.draw(); });
    if (k === "arrowup" || (e.ctrlKey && k === "p")) return take(() => { dialog.at--; dialog.draw(); });
    if (k === "enter") return take(() => picked(dialog.at));
    return;
  }
  if (e.ctrlKey && k === "x" && getSelection().isCollapsed && !(typing && document.activeElement.selectionStart !== document.activeElement.selectionEnd)) return take(A.leader);
  if (S.sug && e.target === p) {
    if (k === "arrowdown" || k === "arrowup") return take(() => { const n = S.sug.items.length; S.sug.at = (S.sug.at + (k === "arrowdown" ? 1 : -1) + n) % n; drawSug(); });
    if (k === "enter" || k === "tab") return take(() => takeSug(S.sug.at));
    if (k === "escape") return take(hideSug);
  }
  if (e.ctrlKey && k === "p") return take(A.palette);
  if (S.home) { if (k === "enter" && !e.shiftKey && !e.ctrlKey && !e.altKey && !e.isComposing && e.target === p) take(submit); return; }
  if (e.ctrlKey && k === "r") return take(A.rename);
  if (e.ctrlKey && k === "t" && !e.shiftKey) return take(() => { s.variant = next(variants(), s.variant); drawWrite(); });
  if (e.ctrlKey && k === "t") return take(A.reopen);
  if (e.ctrlKey && /^[1-9]$/.test(k)) return take(() => S.tabs[k - 1] && go(S.tabs[k - 1]));
  if (S.diff && !s.ask && e.target !== p) {
    const files = changed(s, S.diff.last).map((f) => f.file), i = files.indexOf(S.diff.file), step = (n) => showFile(files[Math.max(0, Math.min(files.length - 1, i + n))]);
    if (k === "escape" || (k === "q" && !typing)) return take(() => A.diff());
    if (!typing && !e.ctrlKey) {
      const f = { n: () => step(1), p: () => step(-1), j: () => $("patches").scrollBy(0, 60), k: () => $("patches").scrollBy(0, -60), d: A.dscope, v: A.dsplit, s: A.dsingle, b: () => { S.diff.tree = !S.diff.tree; drawDiff(); }, m: () => { A.dmark(S.diff.file); if (S.diff.single) step(1); } }[k];
      if (f) return take(f);
    }
    return;
  }
  if (e.altKey && (k === "arrowdown" || k === "arrowup")) return take(() => near(k === "arrowdown" ? 1 : -1));
  if (e.shiftKey && k === "tab" && e.target === p) return take(() => setAgent(next(primary().map((a) => a.id), s.agent)));
  if (s.ask && !p.value) {
    if (s.ask.kind === "permission") { if (k === "enter" && (!typing || e.target === p)) return take(A.allow); if (k === "escape") return take(A.reject); }
    if (s.ask.kind === "question" && s.ask.options[k - 1]) return take(() => A.answer(k - 1));
  }
  if (k === "escape") { if (S.find) return take(() => { S.find = ""; draw(false); }); if (s.run) return take(() => { if (S.escaped) return A.stop(); S.escaped = true; drawStatus(); setTimeout(() => { S.escaped = false; drawStatus(); }, 2000); }); return; }
  if (e.target === p) {
    if (k === "enter" && !e.shiftKey && !e.ctrlKey && !e.altKey && !e.isComposing) return take(submit);
    if (k === "enter" && (e.ctrlKey || e.altKey)) return take(() => { p.setRangeText("\n", p.selectionStart, p.selectionEnd, "end"); drawWrite(); });
    if ((k === "arrowup" && !p.selectionStart) || (k === "arrowdown" && S.at >= 0 && p.selectionStart === p.value.length)) {
      if (!S.history.length) return;
      return take(() => { S.at += k === "arrowup" ? 1 : -1; S.at = Math.min(S.at, S.history.length - 1); p.value = S.at < 0 ? "" : S.history[S.history.length - 1 - S.at]; p.setSelectionRange(0, 0); drawWrite(); });
    }
  }
  if (!s.turns.length && !S.diff) return;
  if (k === "pageup" || k === "pagedown") take(() => $("talk").scrollBy(0, (k === "pageup" ? -.9 : .9) * $("talk").clientHeight));
});

setInterval(() => { const s = me(), c = $("clock"); if (s.run && c) c.textContent = S.escaped ? "Press Escape again to stop" : `${s.ask ? "Waiting for you" : "Working"} · ${lasted(Date.now() - s.run.t.at)}`; }, 100);
function start() { setLook(S.look); draw(true); $("prompt").focus(); }
