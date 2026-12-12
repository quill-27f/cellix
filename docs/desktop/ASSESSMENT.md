# Cellix Desktop feasibility review

## Brief

The CLI already provides the editor, rendering, agent PTYs and project state.
Run one Cellix client per attached project. Keep the desktop responsible for
connections, Spaces, placement and appearance. A disconnected window can be
replaced without starting another agent **if the original runtime is still there**.
The first release decision depends on proving that condition and showing a usable
terminal with the real editor.

This audit describes the starting point at `b93f1805` (0.33.4), before the
desktop changes. The test names below identify existing coverage, not results
of a desktop run. The two reference pictures in the [prototype](prototype/index.html)
came from `harness/x tour` on macOS 27.2.1 arm64, scenes `02-code` and
`02-code-zoom-light`, with the manifest recording `gb93f1805-dirty`.
They show the CLI rendering. Native display, network and endurance checks need
their own evidence. The product plan and supplied visual guide define the target.

## Desktop target and release checks

The updated direction calls for one Rust desktop package on Windows, Linux
and macOS. This supersedes the macOS-first Swift candidate in the original
plan. Keep the desktop package in its own Cargo workspace. Use the same
Rust terminal and PTY integration across platforms, adapting native services
such as clipboard, focus and process lifetime at their boundaries.

| Package | Contents and platform checks |
|---|---|
| macOS arm64 and x86_64 | ZIP with `Cellix.app`. Verify bundle structure and ad hoc signature. Exercise Gatekeeper, Finder launch, Command shortcuts, Retina, IME and VoiceOver. The test build has no Developer ID signature or notarization. |
| Linux x86_64 and aarch64 | Tar archive with a GNU desktop binary and static musl CLI. Test the GUI on an Ubuntu 24.04 baseline with both X11 and Wayland, fractional scaling and clipboard ownership. Desktop requires compatible system libraries and a graphical session. |
| Windows x86_64 | ZIP with `cellix-desktop.exe` and `cellix.exe`. Exercise ConPTY resize, UTF-16 input, high DPI and paths with spaces. Windows local sessions lack Unix broker continuity. Test attaching from Windows to a Unix host separately. |

Every desktop package contains a sibling CLI. Launch from a directory without
a Cellix installation on PATH. Confirm that a local project starts the packaged
client and an SSH profile uses the machine's own compatible client. Check the
archive against the release checksum. The existing CLI downloads and Homebrew
formula remain separate.

The CI desktop job runs package tests on all three operating systems. Release
builds both executables from the selected commit and invokes each with
`--version` on native architectures. Intel macOS uses the arm64 builder and
still requires an Intel launch test. The package helper was exercised locally
with placeholder executables for all five target layouts, including signature
verification on macOS. These checks cover packaging only. CI, launch and SDK
compatibility require real builds.

## Repository findings

Paths below are relative to `crates/`.

| Boundary | Evidence | Consequence |
|---|---|---|
| Client | `cellix/src/terminal.rs` runs `Workspaces`, calls `start_workspace` and handles the terminal event loop. `cellix/src/workspaces.rs` implements `open_running`, switching and the workspace bar. | Explicitly scope each embedded client to its project. Suppress automatic sibling discovery, workspace creation and switching, the bar and duplicate theme controls. Keep the sidebar for files and the dock for agents. Preserve standalone behavior. |
| Presentation | `cellix-render/src/grid.rs` defines the common Grid. `cellix-term/src/probe.rs::select_tier` chooses cells without graphics support, Kitty direct on capable terminals and placeholders through tmux with passthrough. `pixels.rs` and `cells.rs` present the same grid. | Report only supported capabilities. A complete cell frame is a useful fallback. It does not demonstrate pixel fidelity, image clipping, proportional text or smooth scrolling. |
| Terminal | `cellix/Cargo.toml` includes crossterm 0.29, alacritty_terminal 0.26 and portable-pty 0.9. `terminal.rs::Session::start` requests alternate screen, mouse, focus, bracketed paste and extended keys. `dock.rs` emulates agent terminals within Cellix. | The outer terminal must still host full-screen clients, scrollback and ordinary shells. Test extended key reports, focus and SGR mouse, including mode 1016 with graphics and a reported cell size. |
| Clipboard | `cellix-term/src/clipboard.rs::Reader` handles OSC 5522 paste offers. `cellix/src/terminal.rs` dispatches text, pictures and file paths. PTY tests exercise OSC 52 writes. | Check both directions across a real PTY. Advertise rich paste only when it works. Keep clipboard access local to the person initiating the transfer. |
| Broker | `cellix/src/broker.rs::run` owns the Unix folder socket and agent team. `cellix-agent/src/route.rs::State::front` selects the latest non-passive window. `Attach` and `Welcome` negotiate protocol and front status. | Focusing an existing attachment avoids stealing agent routing with a second client. The baseline welcome has no durable runtime identity. An idle broker can exit when nothing remains. |
| Sessions | `cellix/src/hold/host.rs` owns each program's PTY independently. `Held::connect`, `listen`, `replayed` and `watch` distinguish live output, retained history and observers. `hold.rs::activity` separates running, stopped and open. | A surviving host can outlive its broker. Historical output must never trigger a second answer or dispatch. A stopped conversation can be explicitly resumed, with different guarantees from a surviving process. Windows lacks the Unix host path. |
| Edits | `cellix/src/app.rs` uses `state`, `keep_state` and `restore_state`. The client records path-backed buffers, unsaved text, base hash, caret and pane state in the session cache's `state.json`. | Recovery depends on the latest successful checkpoint on that machine. Do not promise every keystroke or an untitled buffer after a crash. Never copy unsaved text into desktop diagnostics. |
| Discovery | `cellix/src/main.rs::list` formats `hold::projects_with_activity` for humans. `hold::folder_of` hashes a local path. `mcp.rs::workspace_id` uses Unix device and inode. `cellix compass --json` exposes project information and MCP progress is opt-in. | A displayed path, cache name, alias or filesystem identity alone cannot prove broker continuity. Scope Compass reads to authorized environments and preserve freshness per source. Avoid scraping the human listing. |

## Independent review of the integration

In the candidate Rust implementation, `cellix-agent/src/route.rs::attached`
checks the expected runtime before changing the front window. A failed welcome
write now returns before the new window is registered. The strict arm
of `route::attach` returns the connection error directly, bypassing normal
launch and retirement. `cellix/src/terminal.rs` emits the ready message after
the first presentation. `desktop/src/recovery.rs` checks generations and rejects
a different broker token. The all-zero Windows sentinel carries no continuity
guarantee. The token is a public identifier, so the trusted transport and
broker still establish identity.

`desktop/src/lib.rs::cli` looks for the packaged CLI before falling back to
PATH. `Bookmark::validate` rejects SSH option strings. `Library::save` writes
a temporary file beside the destination before replacing it. The implementation
uses a separate Rust package with eframe, alacritty_terminal and portable-pty.
Verify cell-tier behavior first. Neither the CLI's image tests nor choosing
these libraries proves native graphics support.

Validate interrupted welcome writes, legacy brokers and failed authentication
in addition to the happy path. Verify that a dropped welcome cannot leave a
phantom front window. A failed batch SSH connection with ambiguous status 255
may require intervention, even for an outage. Test that the UI reports that
limitation and does not retry credentials blindly. A matching broker token
alone cannot verify survival of every individual agent.

## Attachment contract

This is the required behavior for automatic recovery. Treat an unsupported
capability as a visible limitation.

1. Store a profile ID, adapter kind, destination or explicitly approved command,
   recovery policy, timeouts and workspace bookmarks. Store Space membership,
   view order and selection separately. Never persist passwords, terminal
   contents, authentication answers or pending paste data. Restore chrome first.
2. On **first open**, use an explicit launch operation. Bind the authenticated
   environment and account, project identity, broker incarnation and attached
   session IDs to the resulting view. A broker incarnation must change on
   replacement. An endpoint can lead to different containers behind one host.
3. On **recovery**, request an existing attachment only. Negotiate a version
   and supported capabilities. Verify the expected project and incarnation on
   the same connection used for attachment before changing routing. Reject
   mismatch, missing runtime, malformed replies and old peers without the
   contract. A prior check followed by a normal launch can race broker exit.
   Baseline `terminal.rs::start_workspace` has launch and takeover fallbacks,
   and `workspaces.rs::follow_agents` can call `Server::attach_again` with
   a launcher. Both need an explicit policy for a strict attachment.
4. Reconcile held sessions individually. A missing process stays missing. If
   its host survived a broker change, offer rediscovery as a separate user
   action. Never recreate an agent from a saved tab or layout during recovery.
   Reset emulator modes, tile IDs and queued writes, size the new PTY, then
   enable input after the current attachment has a fresh frame.
5. Closing a view detaches it. Quitting persists presentation state and detaches
   clients. Explicit disconnect disables retries. Stopping work is a separate
   scoped action. Label ordinary shells as connection-bound unless a persistent
   host actually owns their PTY. Preserve a surviving local shell on Space
   switch and explain when a remote shell ended.

### Transport and input

One supervisor owns each independent connection or compatible shared transport.
Each attempt carries a generation. Each view also has an attachment ID so that
closing one view cannot cancel a sibling or resurrect it after a callback.
Reject stale timers, output, exits, prompts and successful callbacks. Reap only
owned children. Keep unrelated connections available.

| Event | Required transition and user feedback |
|---|---|
| Sleep, wake, interface, route or VPN change | Coalesce events. Probe live transports. Leave healthy connections, including Vitrine, alone. Sleep alone proves nothing about the remote process. |
| Confirmed loss | Mark affected views stale with the last known time. Disable keyboard, mouse reports, paste, drops, automation and terminal-generated replies. Show uncertain commands as unknown. Discard pending input. |
| Offline or transient error | Wait offline. On return, retry once, then back off with jitter at roughly 1, 2, 4, 8, 15 and 30 seconds. Bound concurrency across profiles and allow cancellation. Do not retry an intentional exit. |
| Authentication required | Pause retries. Give the authentication PTY exclusive interactive focus and identify the destination. Never forward suspended workspace input. An ambiguous failure requires intervention. |
| Host-key failure, policy rejection or identity mismatch | Block automatic action. Show the failing stage and a trusted verification path. No new workspace, fallback host or weakened verification. |
| Transport succeeds | Reattach projects independently as above. Show missing, stale or live per project. Report restored only after verification and redraw. |
| Manual reconnect, stop or close during retry | Invalidate outstanding callbacks and timers first. Start at most one replacement when requested. An explicit stop stays stopped through wake and relaunch. |

Use system OpenSSH and preserve the person's host aliases, authentication and
jump settings. Keep user-supplied data out of shell syntax. Validate the
destination independently from options and encode remote directory arguments
for the remote command interpreter. Test spaces, quotes, leading dashes and
newlines. Avoid implicit forwarding. If explicitly enabled, share only
compatible connections using private sockets owned by the app. Never remove
another client's socket. For an isolated comparison, try a 10 s connection
timeout and 15 s server-alive interval with three missed replies. The latter
detects an unresponsive peer in about 45 s under the documented conditions.
It cannot restore a session. See [OpenSSH client configuration](https://man.openbsd.org/ssh_config#ServerAliveCountMax)
and [connection sharing](https://man.openbsd.org/ssh_config#ControlPath).

Run custom tools in an interactive PTY. Distinguish an executable with separate
arguments from an explicitly approved shell command. A prompt, banner, or
successful spawn is insufficient evidence of readiness. Without a trusted
structured ready signal, leave attachment manual and automatic recovery off.
Never send a project command into a possible MFA prompt.

Record timestamps, an opaque profile and generation, categorized transition,
retry count, last healthy time, cause if known and per-view outcome. Keep this
history bounded and local. Export only allowlisted fields. Test redaction with
synthetic secrets in arguments, paths, prompts, shell output and errors.

### Desktop ownership and clipboard

Use the host's automatic, dark or light appearance for terminal background,
desktop chrome and embedded Cellix. A host override is per attachment and must
leave the CLI preference untouched. Preserve Cellix's editor zoom, agent tabs,
file splits and review commands. Handle desktop shortcuts once before PTY
dispatch. The proposed Control-backtick already maps to `FocusAgent` in
`cellix-input/src/keymap.rs`. Preserve it and Control-J for the existing dock.
Test the Command palette shortcut separately from Control-K, which deletes to
line end.

Expose Copy and Paste in the Edit menu and context menu on local and SSH
surfaces. Show the target machine and directory, particularly in a split.
Copy an explicit selection to the local clipboard. Paste into the focused live
view only, honoring bracketed paste. Preserve Control-C as interrupt in shells.
Never grant arbitrary programs silent clipboard reads. Guard unsolicited writes
and only serve rich clipboard data for a current user paste gesture. Block
cross-target delivery if focus or generation changes during an asynchronous
read. Treat a local file path as local until its contents are transferred by
an explicit supported action.

## Acceptance and measurement

Run the CLI baseline from a clean tree. Use an isolated cache and disposable
fixtures. The harness supplies a temporary cache for tests.

```sh
env -u CELLIX_HELD -u CELLIX_AGENT -u CELLIX_NAME harness/x test -p cellix --test pty
env -u CELLIX_HELD -u CELLIX_AGENT -u CELLIX_NAME harness/x test -p cellix-term
env -u CELLIX_HELD -u CELLIX_AGENT -u CELLIX_NAME harness/x verify
```

| Gate | Existing tests or fixtures | Additional desktop proof required |
|---|---|---|
| Rendering | `tier_selection_matches_design_table`, `placeholder_cells_are_passthrough_wrapped`, `resize_clears_the_terminal_store`, `pty_pixel_tier_uses_the_reported_cell_size_without_window_pixels` | Compare native and Ghostty screenshots using identical projects, geometry, fonts and theme. Check resize, Retina display changes, scrolling, clipping, cursor, selection, IME, accessibility, light/dark and narrow 150% and 200% views. |
| Input and shell | `pty_bracketed_paste_inserts_verbatim`, `the_wheel_over_a_rejoined_full_screen_program_still_reaches_it` | Run an ordinary local and remote shell, editor and pager. Verify search, Unicode, history, true color, alternate screen, mouse, focus, interrupts, hotkeys and resize. |
| Clipboard | `a_links_copy_reaches_the_terminals_clipboard`, `a_picture_pasted_from_the_terminals_clipboard_lands_in_the_project`, `a_file_copied_on_the_terminals_machine_pastes_its_path_and_says_it_isnt_here` | Round-trip multiline Unicode across local, SSH and split views. Test unsupported images, delayed paste during a switch, stale views, hostile requests and secret redaction. |
| Continuity | `the_folders_broker_outlives_a_hang_up_and_the_next_cellix_attaches`, `a_dropped_connection_loses_no_unsaved_edits` | Compare broker incarnation, session ID, process ID and start time across a real interruption. Verify edits and an unchanged disk file. Stop the broker separately from the PTY and test old peers and host replacement. |
| Concurrency | `work_left_running_is_in_the_next_cellixs_bar`, `an_idle_window_draws_and_sends_nothing` | Hold five local and five remote projects, including two on one host. Switch, hide, close, reopen and restart the app. Require one attachment per project, independent focus, no duplicate execution and no unnecessary hidden draws. Verify ordinary shell lifetime separately. |

In the candidate, `desktop_owns_the_theme_and_workspace_picker` covers the
App and `desktop_reconnect_checks_the_original_broker_before_taking_focus`
checks the broker path. The desktop test
`a_hundred_transport_interruptions_reattach_once_each_to_the_same_runtime`
simulates state transitions and launch requests. It does not execute SSH.
Run it as part of the guarded desktop tests.

```sh
harness/guard.sh -- cargo test --manifest-path desktop/Cargo.toml --locked
```

First run deterministic transports with a fake clock and late completions.
Then use an isolated SSH test environment with disposable keys and known hosts,
a controlled network relay and a stand-in agent that counts launches and writes.
Never mutate a work server. Test silent packet loss, connection closure, path
changes, sleep/wake, VPN and DNS outages, a failed shared master, expired auth,
changed host key, changed project, reboot, a surviving custom connection,
disconnect mid-approval, explicit stop and rapid flaps. Check an unaffected
view after each fault. Restore the fixture between cases.

Run 100 controlled interruption cycles. For each attempt capture monotonic
times for fault, detection, usable path, reconnect start, auth completion and
first verified frame. Track process and descriptor counts before and after,
the stand-in's command counts and any lost checkpoint. Report failures
separately, then p50 and p95 of successful samples, including sample count,
OS, hardware, RTT, client versions and workload. Compare with Ghostty on the
same host for launch, input-to-frame latency, idle CPU, memory, network bytes
and power. Targets are under 150 ms p95 for a warm switch, recovery starting
within 2 s of a usable path outside backoff, under 5 s p95 from successful
authentication to verified redraw, and zero silent replays or duplicate agents.
No performance or live network result is implied by a simulation.

## Priorities, risks and rollback

| Order | Owner and dependency | Acceptance or reason to hold | Rollback |
|---|---|---|---|
| P0.1 | Terminal and desktop engineers after embedding review | Native shell and actual Cellix pass rendering, input and clipboard gates. Document unsupported protocols. | Keep the CLI independently installable. Disable unsupported capabilities. |
| P0.2 | Desktop engineer after P0.1 | Launcher, profiles, Spaces, settings, theme ownership and local restore pass concurrency checks. | Keep profiles exportable without secrets. Allow launcher-only startup. |
| P0.3 | Broker and connectivity engineers after identity negotiation | Existing-only attach rejects missing or replaced runtimes without launching or taking over. | Disable automatic attachment for incompatible peers. |
| P0.4 | Connectivity and QA after P0.2 and P0.3 | SSH and custom profiles pass recovery, isolation, redaction and endurance checks. P0.2 alone is insufficient for remote release. | Fall back to explicit manual connection. Preserve working transports. |
| P1 | Desktop and Compass engineers after P0 | Cross-host splits, windows, quick terminal and notifications preserve input scope. Aggregated briefs show source and freshness with authorized deep links. | Hide each optional surface independently. |
| P2 | Performance engineer after baseline | Add previews, further platforms or a presentation protocol only for a measured benefit. | Retain the tested embedding path. |

The most consequential unresolved risks are a new broker mistaken for an old
one, terminal capability overstatement, and input reaching a different host.
Review those against the implementation and test evidence before describing
remote work as recoverable. Do not describe ad hoc macOS signatures as notarized.
The desktop's separate archive permits a CLI-only installation.
