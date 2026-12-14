# Cellix Desktop — Product and Engineering Plan

**Status:** Approved product direction; architecture and implementation subject to repository audit and feasibility tests.  
**Audience:** Codex / Cellix lead orchestrator, architecture, engineering, design and QA agents.  
**Primary platform:** macOS initially; preserve portability of non-UI components.  
**Repository:** https://github.com/quill-27f/cellix

> **Reconciled 2026-12-13 with Cellix 0.35.1.** This plan was the brief for Milestone 0 and
> is kept as history. Where it disagrees with the repository, the repository wins:
>
> - **Stack.** Desktop shipped in 0.34 as a Rust package in `desktop/` (its own workspace
>   and lockfile), built on eframe/egui with `portable-pty` and `alacritty_terminal`, not
>   SwiftUI/AppKit or RioKit. It runs on macOS, Windows and Linux. See
>   `docs/desktop/ARCHITECTURE.md` (ADR 001) and `docs/desktop/ASSESSMENT.md`.
> - **Shipped.** Launcher and bookmarks, tabs, Spaces and profiles, local, SSH, Vitrine
>   and Linux-connector machines (one console per machine, 0.35.0), a supervisor with
>   per-workspace identity checks and reattach, a cross-workspace notification inbox,
>   Keychain-held logins, layouts, Homebrew cask and a self-updater. The CLI still builds
>   without Desktop.
> - **Not shipped.** Global Compass across machines (Milestone 5), multiple windows and a
>   floating terminal (Milestone 4), previews and a native presentation protocol
>   (Milestone 6).
> - **Matrix legend.** `[x]` shipped and covered by a test or a recorded run, `[~]` partly
>   done (the note says what is missing), `[ ]` not done or not yet measured. The evidence
>   is in `docs/PROGRESS.md` (entries 2026-12-12 and 0.34.x to 0.35.x). Fault-injection rows
>   were exercised on loopback SSH only; nothing was measured over a real WAN or across
>   sleep, so those rows stay open.

## 0. Instructions for Codex

Act as the lead engineering orchestrator for this initiative. Read this entire document, inspect the current checked-out repository and its `AGENTS.md`, existing harness, project conventions and documentation before changing anything. Treat the current repository as authoritative over historical assumptions in this plan. Reuse existing capabilities; do not introduce a parallel desktop-specific implementation of the editor, rendering, workspace broker, agents, harness or Compass.

The product direction below is agreed. Technology choices (including SwiftUI/AppKit and RioKit), interfaces, proposed defaults and performance budgets are hypotheses to validate, not instructions to force a particular implementation. Record findings with file paths, symbols, tests and evidence; distinguish verified behavior from assumptions. If this plan conflicts with an existing architectural decision, explain the conflict and propose the smallest viable resolution.

**First assignment:** complete Milestone 0 only: repository audit, architecture decision record, minimal working embedding spike, design prototypes, connectivity/session specification and acceptance-test plan. A spike may modify code in an isolated branch or worktree; preserve existing uncommitted changes. Do not start a broad production implementation until the first review gate is met. Do not deploy, change SSH server settings, install remote daemons, or access work credentials without explicit authorization. Use a disposable test SSH server or authorized development environment for fault injection.

Use the existing Cellix harness if available. Assign specialized roles based on the task rather than hard-coding model providers. Register progress in Compass using the existing mechanism if available. Provide a concise human-readable brief: what was verified, built, deferred and why, unresolved decisions, evidence, and actionable next steps. Independently review architectural and security-sensitive changes. Ask for human input only for material unresolved decisions or permissions; otherwise proceed with safe, reversible work.

## 1. Product vision

Cellix Desktop is an agent-first workspace application with an excellent embedded terminal, not a generic terminal emulator with Cellix bolted on.

Current workflow:

```text
Ghostty → Shell → Local folder OR SSH / Vitrine → Cellix → Agents
```

Target workflow:

```text
Cellix Desktop → Select or restore workspace → Existing Cellix → Agents
                     └────────────────────────→ Normal terminal (optional)
```

The owner regularly works on multiple local and remote projects simultaneously. Standard SSH connections frequently drop; Vitrine connections are comparatively reliable. The application must make transport interruption recoverable and preserve existing broker-managed work whenever the remote runtime remains alive. Do not assume the cause of the existing SSH drops without logs.

Product principles:

- **Agent-first:** workspaces, project status and agents are the primary navigation concepts.
- **Local/remote parity:** switching between local and remote projects should feel consistent.
- **Resilience from day one:** connection loss is a temporary UI interruption, not an instruction to restart agents.
- **Thin desktop layer:** keep execution and project files on their existing hosts. No mandatory cloud, synchronization service or new remote daemon for the first release.
- **Independent lifecycles:** environments, transports, workspaces, sessions, Spaces, windows and panes have distinct ownership.
- **Native and keyboard-first:** minimal chrome, high-quality terminal rendering, configurable shortcuts, fast navigation.
- **Independent CLI:** the existing terminal-native Cellix remains supported and distributable without desktop dependencies.
- **Security and honesty:** preserve authentication policies and host-key verification; clearly mark stale or unknown state; never silently duplicate execution or replay uncertain input.

## 2. Scope and priorities

| Priority | Deliverable |
|---|---|
| P0 | Working desktop embedding of the current Cellix interface; normal local terminals |
| P0 | Multiple concurrently active local, SSH and custom-command workspaces |
| P0 | Saved connection profiles and project bookmarks; launcher and session restoration |
| P0 | Canario-style Spaces, collapsible sidebar, quick switcher and focus mode |
| P0 | SSH recovery across network/IP changes, sleep/wake, timeouts and VPN transitions |
| P0 | Safe broker reattachment, diagnostics, interactive authentication and stale-state UI |
| P1 | Desktop-level splits, multiple native windows, floating quick terminal, notifications |
| P1 | Global Compass across authorized environments; actionable project briefs |
| P2 | Live workspace previews, additional visual polish, optional platform expansion |

Non-goals for MVP: a new editor, a replacement broker, a new agent orchestration framework, automatic file synchronization, a proprietary roaming protocol, mandatory cloud services, or a full native rewrite of Cellix. Mosh and a native Cellix presentation protocol are optional investigations only.

## 3. Visual direction and interaction specification

### Required companion visual guide

**Read and inspect [CELLIX_DESKTOP_VISUAL_GUIDE.html](CELLIX_DESKTOP_VISUAL_GUIDE.html) before designing or implementing the desktop shell.** This self-contained HTML prototype reconstructs the approved conversation mockups with the intended visual hierarchy, colors, layout and simulated interactions. It is a design reference, not production code. The ASCII wireframes below are supplementary; prefer the rendered guide and PNGs for visual direction. The central Cellix content is illustrative: use the actual existing Cellix interface for the implementation and validate any UI changes with the owner.

If HTML cannot be rendered, inspect these PNGs using available image-reading capabilities:

| Screen | Visual reference |
|---|---|
| Startup / bookmarks | [01-launcher.png](screens/01-launcher.png) |
| Multi-workspace desktop | [02-workspace.png](screens/02-workspace.png) |
| Spaces / command palette | [03-spaces.png](screens/03-spaces.png) |
| Local/remote split view | [04-split.png](screens/04-split.png) |
| Focus mode | [05-focus.png](screens/05-focus.png) |
| Connection settings / diagnostics | [06-connections.png](screens/06-connections.png) |
| Network interruption | [07-recovery.png](screens/07-recovery.png) |
| Automatic reattachment | [07-reattaching.png](screens/07-reattaching.png) |
| Authentication needed | [07-authentication.png](screens/07-authentication.png) |
| Session restored | [07-restored.png](screens/07-restored.png) |
| Global Compass (future P1) | [08-compass.png](screens/08-compass.png) |

Have the UI/UX and visual design roles inspect the guide and existing Cellix visuals, document any deviations, and produce implementation-specific prototypes for the Milestone 0 review. Treat the recovery state selector as a demonstration control, not a feature to expose in the production workspace. Use the actual design reference rather than inventing unrelated visual styling.

### Primary visual references

- Rio terminal: https://rioterm.com/ — typography, rendering quality, themes, performance and minimal terminal appearance.
- Canario: https://rioterm.com/canario — Spaces, sidebar, tab navigation, keyboard-first interactions, split panes, previews and quick terminal. Inspect the current site and available assets directly; do not assume the frontend source or its license is available.
- Cellix: https://github.com/quill-27f/cellix — preserve the actual existing editor, agent and Compass interfaces in the main content area.

Use these links as design references, not permission to copy proprietary assets. Produce actual visual prototypes from the current Cellix screenshots or a running build during Milestone 0. The wireframes below are conceptual, not screenshots or a prescribed pixel-perfect design.

### Design system

Native macOS window controls, minimal title bar, vertical workspace list, restrained status indicators, collapsible sidebar, a theme-aware terminal surface, and configurable Space accents. Support system light/dark appearance and existing Cellix themes without forcing a fixed palette. Color must not be the only indication of status; use labels and accessibility descriptions. Preserve Retina sharpness, keyboard focus, readable text and scalable UI. Use the existing Cellix UI as the main content rather than reconstructing it in SwiftUI.

Suggested dark concept palette for prototypes: canvas `#17191E`, sidebar `#22242B`, chrome `#282A32`, primary text `#E5E5ED`, secondary text `#A3A8B5`, accent `#B9A2F1`, success `#8CC4A4`, warning `#DFB778`. Not a final brand decision.

### A. Launcher / bookmarks

```text
┌───────────────────────────────────────────────────────────────┐
│ ● ● ●                         Cellix                          │
│                                                               │
│                       Welcome to Cellix                       │
│              Your projects. Your machines. Your agents.      │
│                                                               │
│  ┌─────────────────────────────────────────────────────────┐  │
│  │ Restore last session       7 workspaces · 3 environments │  │
│  └─────────────────────────────────────────────────────────┘  │
│  [ Open local folder ] [ Connect SSH ] [ Custom command ]    │
│                                                               │
│  BOOKMARKS                                                    │
│  Cellix development     Local     ~/dev/cellix                │
│  Retrieval research     Vitrine   ~/projects/retrieval        │
│  Semantic IDs           SSH       ~/experiments/semantic-ids  │
│                                                               │
│                       [ Open normal terminal ]                │
└───────────────────────────────────────────────────────────────┘
```

Startup options: show launcher, restore last session, or open Global Compass (once implemented). Restore layout first; reconnect in the background without blocking healthy local workspaces. Reopening an already attached workspace focuses it rather than creating duplicate agents.

### B. Main multi-workspace window

```text
┌──────────────────────────────────────────────────────────────────────────────┐
│ ● ● ●                     Research · Cellix                         [ ▣ ]    │
├───────────────────────┬──────────────────────────────────────────────────────┤
│ Search           ⌘K  │ Vitrine › Retrieval                    [ Split ][ >_ ]│
│ Global Compass        ├──────────────────────────────────────────────────────┤
│                       │                                                      │
│ LOCAL · MACBOOK       │                                                      │
│   Cellix       ●      │           EXISTING CELLIX APPLICATION               │
│   Compass      ◉      │                                                      │
│                       │       Editor / Compass / Agents / Internal panes     │
│ VITRINE · CONNECTED   │                                                      │
│ ▸ Retrieval    ●      │      Render the real Cellix client here, not a        │
│   Ranking      !      │      second desktop implementation of its views.    │
│                       │                                                      │
│ GPU · RECONNECTING    │                                                      │
│   Semantic IDs ↻      ├──────────────────────────────────────────────────────┤
│   T-RoPE       ↻      │ Optional workspace terminal                          │
│                       │ remote:~/projects/retrieval $ _                      │
│ + Add workspace       │                                                      │
├───────────────────────┴──────────────────────────────────────────────────────┤
│ [Research] [Development] [Personal] [+]    3 environments · 6 workspaces     │
└──────────────────────────────────────────────────────────────────────────────┘
```

Group by environment or user-defined Space. A Space can include projects from several machines. Switching Spaces or tabs must not stop processes. Hidden terminal surfaces should avoid rendering frames unnecessarily while maintaining the underlying session and terminal state. Keep machine identity visible to avoid executing a command on the wrong host. Show connection status separately from agent status. Global Compass is P1; the MVP can reserve the navigation position or omit it.

### C. Cross-machine split view (P1)

```text
┌─────┬──────────────────────────────┬───────────────────────────────┐
│     │ Cellix · Local               │ Retrieval · Vitrine / SSH    │
│ [R] ├──────────────────────────────┼───────────────────────────────┤
│ [D] │ Existing Cellix client A     │ Existing Cellix client B      │
│ [P] │ Editor / Claude / tests      │ Compass / ML experiments      │
│     │                              │                               │
│     ├──────────────────────────────┼───────────────────────────────┤
│     │ Local project shell          │ Remote project shell          │
└─────┴──────────────────────────────┴───────────────────────────────┘
```

Three independent levels: native windows, desktop-level workspace splits, and existing internal Cellix panes. Support moving workspaces into separate native windows later. Never couple the lifetime of an execution session to a pane or window.

### D. Connection interruption UX

```text
┌───────────────────────────────────────────────────────────────┐
│ GPU server › T-RoPE                          ↻ Reconnecting  │
├───────────────────────────────────────────────────────────────┤
│ Network changed. Restoring your existing workspace…           │
│ Last live update: 22:40:01                                   │
│ [ Retry now ] [ Connection details ] [ Detach ]              │
│                                                               │
│               Last rendered Cellix screen                     │
│                 READ ONLY · STALE VIEW                       │
│                                                               │
│ Last known agent state: Training (not currently verified)     │
└───────────────────────────────────────────────────────────────┘
```

States: connected, suspect, offline/waiting for network, connecting, authenticating, authentication required, reattaching, restored, workspace missing, and failure requiring intervention. Use unobtrusive status and banners; reserve modal UI for necessary decisions or authentication. Never show cached agent status as current. Input is disabled while reattaching; never silently queue or replay arbitrary terminal input. Preserve the last screen if feasible, and invalidate stale graphical caches on reattachment.

### E. Connection manager and profile editor

```text
┌───────────────────────────────────────────────────────────────┐
│ Connections                                                   │
│ MacBook         Local      Available                          │
│ Vitrine         Custom     Connected                          │
│ GPU server      SSH        Reconnecting · 2 affected projects │
├───────────────────────────────────────────────────────────────┤
│ Edit: GPU server                                              │
│ Type: [ Local | SSH | Custom ]       Alias: gpu-server       │
│ [x] Automatic reconnect      [x] Reattach existing workspaces │
│ [ ] Multiplex (if permitted)  Keepalive: 15s · 3 failures     │
│ [ Test connection ] [ View diagnostics ] [ Save ]             │
├───────────────────────────────────────────────────────────────┤
│ Event log: path changed → transport failed → new connection   │
│            → authentication OK → workspace reattached         │
└───────────────────────────────────────────────────────────────┘
```

Profile fields: name, type, SSH alias or structured command arguments, optional shell environment for custom commands, working directory/default launch behavior, recovery policy, timeouts, multiplex policy, accent and diagnostics. Separate credentials from profile data. Explicitly support interactive MFA and user-approved custom commands. Diagnostics must redact secrets and sensitive command output; do not capture all terminal content by default.

### F. Quick switcher and shortcuts

`Cmd+K` opens a searchable palette listing workspaces, machine aliases, Space names and commands. Results show host, directory and connection/agent state. Suggested configurable defaults: `Cmd+1…9` for Spaces, `Cmd+B` for sidebar, `Ctrl+backtick` for workspace terminal, `Cmd+D` for desktop split, `Option+Cmd+T` for floating terminal. Audit conflicts with existing Cellix and macOS shortcuts; desktop shortcuts must not accidentally send input to remote shells. Provide a shortcut to hide desktop chrome entirely.

### G. Global Compass (P1)

One global view of authorized environments, not a new source of truth. Reuse existing Compass briefs/status APIs if available. Show per-project human-readable summaries, progress, experiment metrics, decisions and actionable recommendations. Include last-refresh timestamps, clear stale/offline states, and deep links to the correct workspace. Actions must be scoped to an explicit project and host, authorized, and idempotent where possible. Do not assume provider quotas are observable unless the relevant integration exposes them.

## 4. Domain model and session lifecycle

| Entity | Meaning |
|---|---|
| Environment | Where execution happens, e.g. local Mac or remote server |
| Connection profile | How to reach an environment (local, SSH, custom CLI) |
| Transport | A replaceable live connection or process |
| Workspace | A project identified by a stable broker identity plus environment scope |
| Attachment | A visible or hidden client session connected to a workspace |
| Space | A user-defined collection of workspaces and presentation preferences |
| Window / pane | Native UI container, not owner of execution |

A profile can lead to multiple workspaces. Standard SSH may share a transport among multiple independent channels when policy permits; custom commands may require separate PTYs. Validate remote environment identity: a host alias may resolve to a different machine, container or broker after reconnect. Do not attach blindly by directory string alone. Never infer identity from mutable IP address alone. If a custom service can assign a different remote host, explicitly check identity and do not silently create a replacement workspace.

| Action | Required behavior |
|---|---|
| Switch workspace / Space | Hide previous view; keep its session and agent work active |
| Close workspace tab | Detach UI by default; broker-managed work continues if supported |
| Close desktop window / quit | Persist layout; detach; do not terminate broker-owned processes by default |
| Disconnect SSH | Mark affected attachments disconnected; preserve remote execution if runtime survives |
| Reconnect | Revalidate host and broker identity; attach existing sessions independently |
| Stop workspace | Separate explicit destructive action with clear scope/confirmation |
| Remote server reboot or broker death | Report missing runtime; recover only supported persisted state; do not imply process survival |

The ordinary terminal is a distinct case: local and remote interactive shells may be transport-bound unless attached to a persistent broker PTY or approved multiplexer. Explicitly communicate which terminals survive a disconnect. Do not promise arbitrary shell process persistence. Provide local shell, project-context shell, independent remote shell and existing agent terminal. Prefer existing Cellix workspace terminal when possible; offer broker-owned persistent shells if supported. Do not introduce tmux as a mandatory dependency without evidence.

## 5. Architecture and technology evaluation

```mermaid
flowchart TD
  UI[Native desktop shell: windows, Spaces, launcher, palette] --> TS[Terminal surface: emulator + renderer]
  UI --> DS[Desktop services: registry, attachment, persistence]
  NO[Network and power observer] --> CS[Connection supervisor]
  DS --> CS
  TS --> CS
  CS --> L[Local PTY adapter]
  CS --> S[OpenSSH adapter]
  CS --> C[Custom CLI adapter]
  L --> B1[Existing local Cellix runtime]
  S --> B2[Existing remote Cellix runtime]
  C --> B3[Existing custom-connected Cellix runtime]
```

Start with **Option A: embed the existing terminal-native Cellix client** in the desktop app. Option B (a dedicated native Cellix presentation backend and versioned protocol) is only justified by measured limitations after the spike.

Candidate stack: native SwiftUI/AppKit macOS shell; RioKit/librio or Rio terminal components for VT/PTY; native rendering surface as needed; reusable Rust desktop services where complexity warrants them. Evaluate whether the embedding library includes rendering or only terminal state, and account for all GPU/text/image rendering work. Consider alternatives (e.g. libghostty embedding if mature and appropriate, a Rust-native frontend, Tauri) if Rio fails the required compatibility or licensing gates. Do not commit to a fork or a new renderer without comparing scope and maintenance burden. A working end-to-end spike outweighs theoretical preference.

Audit Cellix's actual graphical protocol usage (including Kitty graphics and placeholder/direct modes if present), keyboard and mouse protocols, clipboard/image handling, window resizing, focus, scrollback, cursor rendering, IME, accessibility and Retina scaling. Test ordinary terminal programs and Cellix locally and remotely. Check licenses, upstream stability, minimum macOS support and distribution constraints.

Proposed components, only introduce when justified:

- Desktop Shell, Terminal Surface, Space Manager, Session Store.
- Connection Manager, Connection Supervisor, Network Observer, per-transport adapters.
- Workspace Registry and Attachment Manager backed by existing broker discovery/identity.
- Versioned machine-readable APIs for discovery/status/attachment only where missing.
- Compass Aggregator and Notification Manager (P1).

Candidate repository layout (adapt to actual repository conventions):

```text
cellix/
  crates/                      # Existing Rust crates remain intact
    cellix-connect/            # Optional reusable connectivity services
    cellix-desktop-api/        # Optional versioned metadata interface
  desktop/macos/
    App/ Terminal/ Connections/ Network/ Workspaces/ Spaces/
    Compass/ Notifications/ Persistence/ DesignSystem/ Tests/
  docs/desktop/
    ARCHITECTURE.md UX-DESIGN.md CONNECTION-RECOVERY.md
    ACCEPTANCE-CRITERIA.md ROADMAP.md
```

Keep dependency direction Desktop → Cellix, never CLI → Desktop. Avoid premature cross-language abstraction: introduce a Rust/Swift bridge only when its value is demonstrated. Keep remote requirements minimal and version negotiation explicit. Support users' current CLI installation/update workflow; package a separate optional signed/notarized macOS app and Homebrew cask later if appropriate.

## 6. Resilient connectivity — P0

### 6.1 Core strategy

A normal SSH TCP connection generally cannot transparently survive a client IP change. Keepalives detect broken connections and can mitigate idle network timeouts; they do not reconnect a dead transport. The solution is to replace failed transports and reattach to existing Cellix workspaces, not restart the remote runtime.

Use the system OpenSSH client first to preserve existing `~/.ssh/config`, agent, keys, host aliases, jump hosts, ProxyCommand and interactive authentication behavior. Evaluate macOS `NWPathMonitor`, interface/address change observations as needed, and `NSWorkspace` sleep/wake notifications. Path events are recovery hints, not proof of failure or remote reachability. Verify existing health before replacing a healthy transport; a network change must not unnecessarily restart Vitrine or working SSH sessions.

Technical references:

- OpenSSH client configuration: https://man.openbsd.org/ssh_config (ServerAliveInterval, ServerAliveCountMax, ConnectTimeout, ControlMaster, ControlPath, ControlPersist).
- Apple Network path monitoring: https://developer.apple.com/documentation/network/nwpathmonitor
- Apple workspace wake notification: https://developer.apple.com/documentation/appkit/nsworkspace/didwakenotification
- Mosh: https://mosh.org/ — optional future investigation; verify graphics and clipboard compatibility, UDP availability and authorization before adopting.

### 6.2 Recovery flow

```mermaid
flowchart TD
  A[Healthy transport] -->|Network event or missed health check| B[Check transport]
  B -->|Still healthy| A
  B -->|Confirmed failed| C[Mark affected views stale; disable input]
  C --> D{Network available?}
  D -->|No| E[Wait for path change or manual retry]
  E --> D
  D -->|Yes| F[Single-flight reconnect with backoff]
  F --> G{Authentication result}
  G -->|Temporary failure| H[Backoff with jitter]
  H --> D
  G -->|User action needed| I[Request interactive authentication]
  I -->|User completes auth| F
  G -->|Host key or policy failure| J[Stop automatic retry; report]
  G -->|Success| K[Validate environment and broker identity]
  K -->|Mismatch or missing session| L[Report missing workspace; explicit recovery]
  K -->|Match| M[Attach existing workspaces independently]
  M --> N[Refresh state and redraw; enable verified input]
  N --> A
```

Implement a supervisor with one owner per transport generation, cancellation, single-flight recovery and independent attachment states. Ensure stale callbacks from previous generations cannot update live state. Debounce/coalesce path events; limit concurrent reconnects across hosts; avoid retry storms when multiple workspaces share a failed transport. Do not retry a user-requested disconnect. Respect configured timeouts and existing SSH settings; allow retry cancellation and manual reconnect. Coordinate clean termination/reaping of failed local SSH/PTY processes.

When a machine sleeps, do not claim remote failure merely because the client has suspended. On wake, evaluate actual transport health promptly. For an unavailable network wait without busy retrying. When the path returns, attempt a fresh reachability/connection check; remote access may still depend on VPN or corporate authentication.

### 6.3 Proposed defaults (configurable; verify against actual environment)

| Setting | Initial proposal |
|---|---|
| Automatic recovery | On for standard SSH |
| ServerAliveInterval / CountMax | 15 seconds / 3 unanswered probes |
| ConnectTimeout | 10 seconds (not an overall MFA timeout) |
| Retry schedule | Immediate when network returns, then 1, 2, 4, 8, 15, 30 seconds; jitter and cap |
| While offline | Pause network-dependent retries |
| On wake / network change | Check health, replace only failed transports |
| Multiplexing | Optional where supported and permitted; respect existing configuration |
| Failed authentication / host key | Stop blind retries; surface actionable reason |
| Replay input or restart agents | Never automatically |
| Custom connections | Conservative, opt-in automatic recovery; confirmed failure only |

Multiplexing is not reconnection. If a managed OpenSSH master fails, safely replace its transport and independently reattach affected workspaces. Use unique, private control socket paths and do not disrupt unrelated SSH clients or reuse incompatible authentication contexts. Avoid overriding policy or another application's control socket. Provide a non-multiplexed fallback.

### 6.4 Custom commands, including Vitrine

Custom CLI commands are first-class profiles, not assumed to be OpenSSH. Support the actual user-selected shell environment and interactive PTY; aliases/functions, PATH, environment setup and MFA may matter. Distinguish structured executable/arguments from explicitly user-authorized shell snippets. A profile can define a verified readiness/attachment mechanism, optional post-connect steps and whether retries/multiplexing are supported. Avoid parsing arbitrary prompts as the only success signal; use a structured handshake where possible. If readiness cannot be determined safely, offer manual attach instead of sending commands into an unknown shell or auth prompt. Never echo secrets or store passwords in profile commands. Do not automate actions that bypass the custom tool's security policy.

Vitrine already works reliably for the owner. Preserve its existing behavior; do not make standard SSH recovery assumptions about it. Treat stable Vitrine sessions as a regression test when another connection drops or network events occur.

### 6.5 Session integrity

- Inspect the existing broker's persistence and attachment semantics, stable workspace identifiers, multiple-client behavior, unsaved edits and managed PTYs. Add machine-readable capabilities only where needed.
- Distinguish remote transport failure from remote broker death, host reboot, process exit and workspace termination. Preserve known identities and mark unknown state honestly.
- Restore broker-managed workspaces, including supported unsaved state, without relaunching agents. If the broker is missing, offer explicit recovery from durable state with clear consequences.
- Never replay arbitrary terminal bytes, shell commands, approvals, or agent dispatches after an uncertain disconnect. Only retry documented idempotent metadata operations; use request identifiers where supported.
- Ensure full redraw/terminal reset after reattachment where required by existing graphical protocol. Do not attach stale bytes from an old transport to a new terminal.
- Log transitions and causes with timestamps and sanitized context. Expose status per connection and per workspace. Avoid credentials, personal content and full terminal output in telemetry. No external telemetry by default.
- Respect SSH host verification, known_hosts and corporate policy; never use `StrictHostKeyChecking=no` as a recovery mechanism. No implicit agent forwarding or broader credentials access.

### 6.6 Diagnostics and immediate SSH baseline

The app should expose disconnect counts, last healthy timestamp, retry count, path/wake event, sanitized SSH exit/error category, authentication status and workspace reattachment result. Classify causes only when supported by evidence; e.g., a timeout alone does not establish an IP change. Allow users to export a redacted diagnostic bundle.

For a disposable or user-approved affected SSH alias, the following is an illustrative baseline to compare against existing behavior; do not automatically edit the user's SSH config:

```ssh-config
Host gpu-server
    ServerAliveInterval 15
    ServerAliveCountMax 3
    TCPKeepAlive yes
    ConnectTimeout 10
```

These settings help detect an idle unresponsive connection after roughly 45 seconds under the relevant conditions, not repair it. Test idle timeout mitigation separately from actual reconnection.

## 7. Milestones and review gates

| Milestone | Work | Exit gate |
|---|---|---|
| 0 — Feasibility (P0) | Audit repository, broker, terminal protocols, embedding alternatives/licensing; build isolated local and SSH embedding spike; produce UX prototypes and connection lifecycle spec | Working evidence or explicit blockers; ADR; reviewed backlog and acceptance tests; human review before broad implementation |
| 1 — Desktop foundation (P0) | Native window and terminal surface, local workspace launch, regular terminal, design system, keyboard/focus behavior, settings | Existing Cellix runs in desktop window with no major regressions compared to Ghostty on agreed compatibility matrix |
| 2 — Multi-workspace (P0) | SSH and custom adapter, bookmarks, discovery, Spaces, switcher, layout persistence and independent attachments | Concurrent local and remote workspaces with correct identity and no duplicate agents |
| 3 — Connectivity (P0) | Supervisor, path and wake observation, health, backoff, reattachment, diagnostics, auth and stale-state UI | Repeatable fault-injection tests prove supported sessions survive transport failures; healthy Vitrine unaffected |
| 4 — Native productivity (P1) | Desktop-level splits, multiple windows, floating terminal, notifications, shortcuts, polish | Daily interaction quality meets reviewed visual and performance criteria |
| 5 — Global Compass (P1) | Federated project briefs and status, actionable recommendations and refresh semantics | Accurate scoped project overview across authorized connected environments, with stale indicators |
| 6 — Optimization / expansion (P2) | Previews, resource optimization, optional native presentation protocol or other platforms | Evidence of material benefit, no CLI regressions |

Milestones 2 and 3 together constitute the first remote-workspace MVP. Do not ship multi-workspace SSH as a finished feature without recovery. Break milestones into small reviewable vertical slices. Each slice must have explicit acceptance tests, reproducible evidence, regression coverage and a rollback plan. Avoid speculative features outside the agreed scope.

## 8. Acceptance test matrix

Use acceptance-test-driven development. Implement deterministic unit tests with fake clocks/transports; integration tests with an authorized disposable SSH environment; native UI automation where practical; and manual tests for real macOS networking, authentication and graphical fidelity. Capture current Ghostty baseline on the same hardware and workload. Report skipped tests and why. Never claim a test passed without execution evidence.

### Terminal compatibility

- [x] Existing Cellix runs correctly inside the embedded terminal locally and over SSH. *Local and loopback SSH, CLI-smoke test; real WAN unverified.*
- [~] Actual Cellix graphical modes (including Kitty direct/placeholder where used), redraw, clipping and resizing are correct. *Unix uses direct Kitty tiles; Windows ConPTY uses the cell tier; placeholder mode and Retina captures partly verified.*
- [~] Keyboard, mouse, scrollback, cursor, selection, text/image clipboard, IME and focus behave correctly. *Keyboard, mouse, text clipboard and shortcuts done; image clipboard and IME unverified.*
- [~] Retina and display switching do not distort Cellix output. *Individual Retina captures passed; display switching unverified.*
- [x] Existing Cellix shortcuts still work and desktop conflicts are resolved. *Shortcut routing tests; Cmd+Backspace and Cmd+Q handled.*
- [x] Normal local/remote shells and representative terminal programs work. *Each tab can open an ordinary shell; representative programs only lightly tried.*
- [x] CLI builds, tests and usage remain independent of desktop dependencies. *Separate workspace; Windows CLI check in CI.*

### Multiple workspaces

- [ ] Five local and five remote projects can remain active simultaneously (target workload; document hardware/resource constraints). *Not measured at that load.*
- [x] Switching views or Spaces leaves broker-owned agents and experiments running. *Broker-owned agents keep running.*
- [x] Multiple workspaces on one host and across hosts remain correctly isolated. *Vitrine shares one console across folders; isolation tested.*
- [x] Reopening a workspace focuses or attaches to the existing session; no duplicate agent launch. *Broker identity check; no duplicate launch.*
- [x] App restart restores layout, bookmarks, Space organization and existing broker sessions. *Layout, bookmarks and Spaces persist; sessions reattach.*
- [~] Hidden workspace rendering is throttled or paused without losing necessary terminal state. *Hidden tabs still parse bytes (ADR 001); painting is skipped.*
- [x] Close/detach and explicit stop are distinct and correctly scoped. *Keep Running versus Stop and Quit.*
- [x] Workspace and ordinary shell persistence semantics are correctly displayed. *Shown in the quit dialog.*

### Fault injection and recovery

| Scenario | Expected result |
|---|---|
| Idle timeout or dropped packets | Detect failed transport; reconnect and reattach if remote runtime survives |
| Wi-Fi → Ethernet / Ethernet → Wi-Fi | Preserve healthy transports; replace failed ones only |
| Client IP change | New SSH transport; same verified workspace identity |
| Sleep → wake | Recheck actual health, recover broken connections without duplicated execution |
| VPN down/up | Pause/backoff and recover when host becomes reachable; show authentication if required |
| DNS / route unavailable | Non-blocking retry and actionable diagnostics |
| SSH server kills transport | Reattach existing broker-managed workspaces after reconnect |
| Shared SSH transport fails | One coordinated transport recovery per eligible group; independent workspace attachments |
| Different host returns after reconnect | Stop attachment and expose identity mismatch |
| SSH key expired or MFA required | Pause blind retry and offer interactive authentication |
| Host key changed | Block auto-reconnect; require verification through trusted mechanism |
| Stable Vitrine while SSH fails | No unnecessary restart; continue operating |
| Remote server reboot / broker dies | Report missing runtime; never imply original processes survived |
| App crashes / quits | Restore UI and reattach supported persistent sessions on relaunch |
| Disconnect during approval or shell command | No automatic replay; surface uncertainty |
| Disconnect during editing | Recover supported broker-retained state; disclose what is not recoverable |
| Rapid repeated path changes | No retry storm, stale callback race, process leak or duplicate session |
| Explicit disconnect / stop | No unintended auto-reconnect or restart |

- [~] Run 100 controlled interruption/recovery cycles and report failures, resource leaks and latency distributions. *100 loopback SSH reattaches of the same held shell passed; latency distributions and leaks not reported.*
- [x] Confirm agent/process identity before and after each supported recovery scenario, not merely visual resemblance. *Per-process broker ID checked before promoting a client.*
- [~] Verify stale-state labels, input disabling, full refresh and unaffected workspace usability. *Labels and input disabling exist; full refresh across hosts unverified.*
- [~] Validate configuration/log redaction, credential handling and host verification. *Logins live in the OS vault, bookmarks hold none, notifications use generic text; no audit of logs.*

### Proposed performance budgets (not measured claims)

| Metric | Initial target |
|---|---|
| Switch between already attached workspaces | P95 < 150 ms |
| Begin recovery after confirmed usable network event | Within 2 seconds, excluding configured backoff/authentication |
| Reattach after successful SSH auth | P95 < 5 seconds in controlled test |
| Idle dead-transport detection | Approximately 45 seconds with proposed keepalive settings |
| Duplicate agents / silent replay | Zero in covered scenarios |
| Lost acknowledged broker-persisted state | Zero in covered scenarios |
| False-positive restarts of healthy transport | Zero in fault test suite |
| Hidden workspace CPU/GPU usage | Avoid unnecessary rendering; measure relative to baseline |

Record host hardware, OS, server, RTT, test workload, sample count, p50/p95 and failure count. Compare app launch, steady-state memory, rendering latency, network bandwidth and power usage against Ghostty. Adjust targets only with evidence and explain any deviation. Timing targets exclude human authentication and unavailable networks.

## 9. Agent team and engineering workflow

Assign roles using the existing harness and current provider capabilities; do not require a fixed model or provider. Lead architect/orchestrator owns scope, sequencing and ADRs. Terminal engineer owns embedding/rendering compatibility. Connectivity engineer owns transport recovery and session attachment. Desktop engineer owns native UI and workspace lifecycle. UI/UX expert and visual designer collaborate on actual prototypes and design system. QA engineer owns acceptance tests and fault injection. Independent reviewer covers architecture, security, reliability and regressions.

Use small vertical slices, independent reviews and existing CI conventions. Preserve code quality, testability and explicit dependency direction. No broad refactors without demonstrated need. In Compass, keep summaries concise and human-readable; show decisions made, features implemented/deferred, test evidence, blockers and recommendations with reviewable next actions. Do not claim to have registered a Compass report if the integration is unavailable.

## 10. Required first deliverable (Milestone 0)

Produce the following in the repository's existing planning/documentation conventions:

1. **Current repository assessment:** relevant crates/modules, public interfaces, existing broker and runtime lifecycle, terminal dependencies, capability gaps and evidence.
2. **Architecture decision record:** compare realistic embedding approaches; include license/source availability, renderer work, compatibility, maintainability, performance and platform constraints. Recommend a choice based on the spike.
3. **Minimal working spike:** actual current Cellix rendered in a minimal desktop window, local and authorized SSH tests, ordinary shell test; document build/run commands and evidence. If blocked by environment/toolchain, report the exact blocker and partial results, not a fictional success.
4. **Visual prototypes:** launcher, main multi-workspace screen, Space switching, focus mode, split view, connection settings, failure/recovery states and future Global Compass. Use the actual Cellix interface for the content region where available. Provide visual files or a runnable prototype, not only prose.
5. **Connection lifecycle specification:** state machines, transport generation handling, custom command readiness, reattach contract, identity validation, diagnostics, authentication and security considerations.
6. **Acceptance-test plan:** mapped to requirements, existing/new tests, fault-injection strategy and reproducible baseline measurements.
7. **Prioritized backlog:** vertical slices, dependencies, owner roles, acceptance gates, and explicit P0/P1/P2 separation.
8. **Risk and decision register:** verified findings vs assumptions, blockers, deferred alternatives, outstanding human decisions and suggested next actions.

End with a concise Compass-style brief, links to artifacts or paths, and an independent reviewer assessment. Stop at this gate for review before proceeding to broad production changes.

## 11. Definition of success

The owner can open Cellix Desktop in the morning, restore multiple local and remote projects, switch between them instantly, open a normal terminal whenever needed, and continue broker-managed work across ordinary network/IP changes, laptop sleep and SSH interruptions without manually reopening Ghostty or relaunching agents. The existing CLI remains fully usable. Where a remote runtime has actually died or authentication is required, the application explains the limitation and offers safe recovery instead of pretending continuity.

**A workspace is an execution context. A Space is an organizational context. A window is a presentation context. A transport is replaceable. Keep their lifecycles independent.**
