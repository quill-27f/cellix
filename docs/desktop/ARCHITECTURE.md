# ADR 001 • A Rust desktop hosting the existing Cellix client

Proposed for integration review, 2026-12-12. The owner requires one Rust
desktop on Windows, Linux and macOS. The CLI stays independently buildable.
The desktop package has a separate workspace and lockfile. See
[build and test notes](../../desktop/README.md).

## Decision

Host the real CLI on a PTY. Use eframe and egui 0.37 with Glow for the
window, navigation, font rasterization and painting. Use portable-pty for
the child and alacritty_terminal for VT state. The terminal widget must
still translate input, paint cells and selection, handle paste and reply
to terminal queries. Unix clients send compressed tiles using the direct
Kitty graphics transport. Desktop accepts bounded, in-band RGB data and uses
Glow to composite the textures. It never opens a file or shared memory on
a graphics request. Shells and Windows ConPTY use the cell tier.

| Candidate | Source and license | Engineering and performance tradeoff |
| --- | --- | --- |
| Rust host and VT widget | [egui](https://github.com/emilk/egui) MIT or Apache-2.0, [Alacritty](https://github.com/alacritty/alacritty) Apache-2.0, [portable-pty](https://github.com/wezterm/wezterm/tree/main/pty) MIT, per locked package manifests | One Rust integration boundary. Visible cells incur per-frame layout and paint costs. Hidden tabs still parse bytes. We own IME, accessibility, wide glyphs and graphics gaps. |
| [Rio](https://github.com/raphamorim/rio) | MIT Rust source with GPU rendering | Worth measuring if we need a dedicated GPU terminal renderer. A reusable renderer and input integration with egui and PTY generation changes still need validation. No assumption of access to Canario UI. |
| [Ghostty](https://github.com/ghostty-org/ghostty) | MIT, C API and Zig sources | Public VT library provides parsing and state. Renderer and input remain host work. The [full embedder header](https://github.com/ghostty-org/ghostty/blob/main/include/ghostty.h) describes an internal macOS API. Zig and FFI add build and maintenance work. |
| Native Grid backend | Cellix MIT or Apache-2.0 | Could avoid VT round trips locally. Requires versioned remote presentation, new rendering, input and accessibility, plus a separate shell terminal. Reconsider after measured fidelity or latency failures. |

The choice rests on cross-platform scope, direct Rust integration, and the
ability to exercise the shell and recovery independently. No performance
winner has been measured. Recheck upstream notices and bundled font licenses
before distribution. Test native builds, ConPTY, Linux X11 and Wayland,
OpenGL driver availability and macOS signing on their respective platforms.
Minimum supported OS versions remain open.

## Ownership

Desktop selects the project, host and appearance. It resolves a
sibling Cellix executable first and passes the folder and theme as launch
arguments. The editor owns the Grid, agent panes and broker. Cwd reports,
terminal titles and shell prompts never change the selected project.

Each tab retains a terminal and can lazily create a separate ordinary
shell. Hidden sessions tick in the app logic pass. Only the selected view
receives input. The supervisor owns generation, readiness and retries.
A new client uses `--desktop THEME FOLDER`. Restore passes the previous
identity to the supervisor for `--desktop-attach ID THEME FOLDER`.
Retry keeps the original identity. If the local broker disappears or a different
broker owns the same directory, only **Reopen folder** releases the old ID and
starts a fresh handshake. An attached local CLI signals broker loss with exit 78.
Persist bookmarks and layout by atomic replacement in the user config
directory. Keep shell output, input and authentication outside this file.

Vitrine prefers the interactive console for terminals. Prefer a command-capable
Vitrine connection for workspaces, with SSH as fallback. When a new workspace
only has a console, wait for a live shell integration prompt (OSC 133 or 633,
A then B) or an explicit **Start Cellix** click to launch the workspace.
Never infer readiness from replayed text or send credentials to a console.
Restoring a specific session requires a command channel.
Optional SSH passwords live in the OS vault. An askpass helper can redeem
one short-lived request for a verified host. Bookmarks contain no password.

Local shells inherit the user's shell choice and folder. SSH shells use
system SSH with a validated alias and a shell-quoted remote folder. They
are independent interactive commands without broker recovery. Custom
profiles point to explicit executables. Use a user-owned wrapper for
arguments. Never infer a host from a custom prompt. Clipboard actions
belong to the selected terminal and the local desktop, including over SSH.

## Review gates

Use the shared dark and light frame colors from crates/cellix/src/theme.rs.
Appearance follows eframe system events or an explicit Light or Dark choice.
Terminal ticks report the new background to verified Cellix clients. Shells,
custom commands and authentication prompts receive no unsolicited theme bytes.
Check live color parity with the matching embedded CLI on each platform.
Measure p50/p95 input latency, CPU, RSS, idle wakeups and power against
Ghostty with identical workloads. Check keyboard reporting, mouse,
scrollback, IME, screen readers, fractional DPI, Retina, text and image
clipboard, Kitty direct and placeholder graphics and real SSH separately.
Keep this decision provisional until those gaps are measured.

## Installing a matching client

For SSH, command-capable Vitrine connections and Linux connectors, launch a single quoted remote command.
Registering or selecting a saved machine checks for the exact CLI version and
runs --desktop-sessions without a PTY over SSH. A passive probe reports only
verified live folder and broker pairs. The report stays in memory. Desktop
attaches with that identity only when the user chooses the project.
Reuse a compatible executable on PATH or install the exact desktop version
into a per-user, per-architecture cache after checking the release digest.
An interactive terminal is never a channel for unattended shell input.
Installing a client does not grant permission to replace a running broker or
replay an agent's work. Reattachment still requires the existing identity.

Desktop checks the stable GitHub release on startup unless disabled in Settings.
Keep downloads off the UI thread, reject mismatched archives and preserve
active sessions. Desktop updates and CLI provisioning use the same release
version. Changes to the independently installed CLI are outside this flow.
