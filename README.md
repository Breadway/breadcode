# breadcode

A native frontend for [OpenCode](https://opencode.ai), built for Knead and
Bread OS.

**Status: first version.** Build and run with `cargo run --locked -p breadcode`
or start it in a folder with `breadcode [FOLDER]`. It uses the OpenCode V2
service and real sessions.

- **Sessions and projects** are in the left sidebar (Ctrl+X then B). The right
  sidebar (Ctrl+X then I) has running shells and subagents, context, jev-guard
  and usage limits. Click a running shell for live output, or a subagent for its
  session. Ctrl+X then L searches all sessions, and `/resume` (or `/sessions`)
  switches sessions too.
  Below 1400 logical pixels, details open in a drawer. Below 1050, sessions
  do too. Escape closes the drawer before acting on the conversation.
- **Keyboard navigation:** Ctrl+Shift+X works as a leader even with a draft;
  Ctrl+X remains available to cut text. Tab and Shift+Tab move between
  controls, Enter or Space activates them, and Alt+A cycles agents. When a
  question accepts typed answers, use Alt+1 through Alt+9 for choices. Enter
  and Escape approve once or reject only with an empty, focused prompt and
  no suggestions open.
- **The transcript** folds steps, shows tool calls, diffs, images and Markdown,
  and follows new replies while you are at the bottom. Ctrl+X then V cycles
  folded, every step, or every step opened. Ctrl+X then D opens the changed
  files and diffs.
- **The prompt** grows as you write. `/` lists commands and skills, `@` searches
  files (`@path` mention), `!` runs a shell command. `/btw question` asks a
  side question from the session context without adding to the conversation.
  Plain `/btw` reopens earlier answers, and Left and Right step through them.
  `/jev-mode autonomous|supervised` changes the guard mode. Enter steers the
  turn at the next model call; Shift+Enter starts a new line. Ctrl+B puts active
  foreground tools in the background. Ctrl+V pastes a clipboard image or copied
  files; dropping files, pictures or text onto the window attaches them too.
- **Bread OS** integration: Knead scenes reopen windows in their folder; breadd
  hears `bread.code.session.started`, `.finished` and `.needs_you`; breadbin
  chooses attachments when available; replies or the clipboard can be kept as
  breadpad notes; Knead search finds breadcode sessions over the session index
  and `breadcode:<id>` action. The `breadcode` window socket accepts
  `{"request":"open","session":"<id>"}`.
- **Settings** are read from `~/.config/breadcode/config.toml` (all optional):

  ```toml
  [window]
  sidebar = true          # sessions and projects panel
  details = true          # right sidebar
  width = 1280
  height = 800
  detail = "grouped"      # grouped, steps, open

  [appearance]
  font = ""               # empty keeps Knead's font
  mono = ""
  reduced_motion = false  # true disables transitions and pulsing indicators

  [breadd]
  events = true

  [breadbin]
  picker = true

  [breadpad]
  notes = true
  ```

Breadcode follows Knead's live colours, type, spacing, corners and motion.
Without Knead, `bread-theme` supplies the BOS dark surfaces, wallpaper accent
and contrasting button text. Motion follows Knead's usual,
calm, quick, bouncy or none setting. Instant mode also disables animations.
While a reply runs, a light travels round the prompt,
and a turn that succeeds ends in confetti. `reduced_motion = true` turns all of
it off.

Run `cargo test --locked` for the unit tests. After `cargo build --locked`, run
`scripts/test-window.sh` for the native window test. It needs Linux user and
network namespaces, Sway, xkbcli, wl-clipboard, curl, Python with Pillow and
OpenCode. Set `GUARD` to the plugin directory to exercise guard controls too.

[mockup.html](mockup.html) is the original design reference and is not part of
the app.

## Why

OpenCode is a strong coding agent, but using it on BOS should feel like part of
the desktop. breadcode gives it a native app that follows the design of the
other apps built or rebuilt for Knead, and works with Knead and the rest of the
bread apps.

## Design

This is a proposal, and can still change.

- Rust and Slint, like breadbin and breadweb. It is made for Knead, and works
  in Hyprland too.
- It uses the shell's theme files, and colours that follow the wallpaper.
- It talks to a local `opencode` server through OpenCode's own API and SDK. It
  does not keep a second copy of sessions, settings or credentials.
- Everything can be done from the keyboard. Knead keeps Super, so breadcode
  uses Ctrl and Alt.

The first thing to prove is that OpenCode's session stream, including tool
calls and permission prompts, can be shown smoothly in Slint without losing
events or state. If it cannot, the design changes before anything else is
built.

### Sessions and work

- Projects and sessions in a sidebar, with several open at once
- Streaming replies, tool calls, changed files and diffs as they happen
- A prompt editor that grows, with file mentions, models and agents
- Plans and todos for the session in one place, beside the conversation
- Permission prompts show the full command or edit before anything runs
- The jev-guard mode of each session is shown and set in the app, with its
  latest decisions

### Working with the rest of BOS

- Knead's scenes reopen windows in the right place
- breadd can hear when a session starts, finishes or needs an answer, if this
  is switched on
- breadbin chooses files and folders for the current project
- Images and files from the clipboard or the drop shelf can go into a prompt
- breadpad can keep a reply or a snippet as a note
- Knead's search finds sessions

### Configuration

OpenCode's own configuration stays the authority for providers, models,
agents, permissions and credentials. breadcode keeps only its window and
appearance settings, in `~/.config/breadcode/config.toml`.

### First version

- Connect to a local OpenCode server, or start one
- One window with projects, sessions, a conversation and a prompt
- Streaming replies, tool output, diffs and permission prompts
- Keyboard navigation for all of it
- Follows the shell theme and wallpaper colours

### Safety

- Credentials stay in OpenCode's configuration. breadcode never stores them.
- Permission prompts come from OpenCode and are shown without being answered
  automatically.
- Test windows use a private headless session, not a live one.
- Nothing is sent anywhere except the OpenCode server the user chose.

## License

The source code in this repository is licensed under the MIT License; see
[LICENSE](LICENSE).

Third-party components and their licences are listed in
[THIRD_PARTY.md](THIRD_PARTY.md).
