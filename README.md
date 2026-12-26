# breadcode

A native frontend for [OpenCode](https://opencode.ai), built for Knead and
Bread OS.

**Status: native prototype.** Build and run with `cargo run --locked -p breadcode`.
It uses the OpenCode V2 service and real sessions. Run from the directory you
want to work in. Use Ctrl+P for commands, Ctrl+X then N for a new session,
Ctrl+X then L for sessions, or Ctrl+X then B for the sidebar.

Enter steers the current turn at the next model call. Shift+Enter inserts a
newline. Ctrl+B sends eligible foreground tools into the background. Running shells
and subagents appear under Active in the sidebar; click one to see a shell's
live output or open a subagent's session. Paste an image with
Ctrl+V on Wayland (`wl-paste` from wl-clipboard), or attach a file by path.
Ctrl+X then J opens jev-guard controls when the plugin is installed.

Run `cargo test --locked` for the core tests. After `cargo build --locked`, run
`scripts/test-window.sh` for the native window test. It needs Linux user and
network namespaces, Sway, xkbcli, wl-clipboard, curl, Python with Pillow and
OpenCode. Set `GUARD` to the plugin directory to exercise guard controls too.

[mockup.html](mockup.html) is a design reference for how it should look and
work; none of its code goes into the app. Open it in a browser. It holds one
example session. Run `scripts/mockup-data.py` to see it with your own, which
stay on your machine.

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
