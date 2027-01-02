<img src="desktop/assets/cellix.png" alt="" width="80" align="right">

# Cellix

[![CI](https://github.com/quill-27f/cellix/actions/workflows/ci.yml/badge.svg)](https://github.com/quill-27f/cellix/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/quill-27f/cellix)](https://github.com/quill-27f/cellix/releases/latest)
[![License](https://img.shields.io/badge/license-MIT%20or%20Apache--2.0-blue)](#license)

**A terminal editor for working with coding agents.** Run Claude Code, Codex or Gemini CLI
beside your files. Read a plan, comment on a line and review each change without leaving
the project. Use Cellix in your terminal or open the desktop preview for local and SSH workspaces.

[Install](#install) · [Quick start](#quick-start) · [Desktop](#cellix-desktop) · [Full guide](GUIDE.md) · [Releases](https://github.com/quill-27f/cellix/releases/latest)

![Cellix Desktop with the Orchard workspace selected and harvest.py open](docs/images/desktop-cellix.png)

## Install

| Edition | macOS | Linux | Windows x64 |
| --- | --- | --- | --- |
| Terminal | `brew install quill-27f/tap/cellix` | [Static binary](GUIDE.md#install) or Homebrew | [CLI ZIP](https://github.com/quill-27f/cellix/releases/latest/download/cellix-x86_64-pc-windows-msvc.zip) |
| Desktop preview | `brew install --cask quill-27f/tap/cellix-desktop` | [Desktop archives](https://github.com/quill-27f/cellix/releases/latest) | [Desktop ZIP](https://github.com/quill-27f/cellix/releases/latest/download/cellix-desktop-x86_64-pc-windows-msvc.zip) |

You can also install the CLI with `cargo install --locked cellix`.
[Release downloads](https://github.com/quill-27f/cellix/releases/latest) include Apple Silicon,
Intel Mac, Linux x64 and Linux ARM64 builds. Desktop includes a matching CLI. On Linux and
Windows, extract both executables into the same folder and run `cellix-desktop`.

## Quick start

![Cellix in a terminal with a Rust file open beside a scripted Claude Code session](docs/images/hero.png)


Run `cellix` in your project folder or `cellix src/main.rs` to open a file.

1. Choose **Start an Agent** and pick an installed agent. Use **Ctrl+J** to open a terminal.
2. Open a file while the agent works. Select a line to leave a comment, then
   [review the edits](GUIDE.md#review-what-it-did) one hunk at a time, keeping or discarding each (Undo brings a discarded one back). Keep never stages past a git filter that hides a secret. A comment's card sends it to your agent in one press;
   Validate and Polish, under its ⋯, work on your comments and replies, and Ctrl+Z takes back a comment action and keeps the answers that came since.
   Undo Turn takes back one agent turn in the worktree you're in, names the files first, and keeps what came after.
   A change an agent proposes is answered only as you see it, and waits if you open something else.
   A chat agent can't write over a file it has read only in part.
   **Review** beside Commit has an agent check your changes before you commit or push.
   Review lists the agent turns waiting for you, oldest first.
   When several agents changed the same files, Review groups them by agent.
   Agents can attach test output and screenshots as evidence beside their changes.
3. Press **Ctrl+Alt+L** to cycle through [layouts](GUIDE.md#layouts). Keep two agents
   beside the file or follow four at once. Drag a divider to resize a split.

An agent that asks says what in a line at the top of its pane, and each agent's tab tip says
Running, Needs you, Done or Failed. The bell opens **Notifications**, where every count of what needs you agrees,
a question goes to the exact tab that asked, and in the terminal a request's row can deny it;
Allow is on the request's own card, where all of it shows. Each
notification wears a pill that says what it wants: amber **APPROVE** or **ANSWER**, red **FAILED**,
green **DONE**. Whatever needs you is amber and red means a failure only. Each agent has a row in the
Agents list, named as other agents reach it, with its helpers under it in its own colour, in the terminal and in Desktop.
The arrow after a lead's name folds its helpers away, and **Put Under** shows an agent under another.
A press opens it wherever you are, and **Send to Background** lets it run on without a tab. The
Agents list shows each agent's context and tokens, **Machine** shows which workspace, agent and job your computer's memory (on a Mac, the RAM they really hold, with btop's total beside Cellix's) and CPU go to and stops a job once you confirm, and the bottom bar says when memory runs short, Cellix warns before a context compacts, and Blame
and the Timeline name the agent that made a change.

The first screen has a **Get started** walkthrough beside Start: work with an agent (each one
found on your machine has a Start row), comment, set up a harness and track the project in
Compass, with the steps you've done ticked. It also offers to import your VS Code keybindings and
settings. Drag a file from the Explorer onto an agent's tab to give it as context.

[Compass](GUIDE.md#where-your-projects-stand) keeps where each project stands and why, so you
don't ask an agent for the same status twice. Ask it "where are we on sync?" or "why did we
drop SSH?" on a project's Brief: your agent answers from the project's files, citing them.
The Brief also compares the results a study already has, by dataset and protocol, before you track it.
Plans you approve and your answers to an agent's questions become decisions waiting for your
yes, linked to the files they changed.
For research, its scoreboard sets your best run against your target, the best published
result and production, says when a newer paper moves the bar and whether the results would carry
a paper, and a literature scout suggests what to try next.

A [project harness](GUIDE.md#a-harness-for-each-project) opens the roles you approved, lead
first. Tell the lead what to do in its tab, or give it a to-do; the lead hands parts to the
other roles and the reviewer checks its work. **Manage harness** opens on what's happening now
and the one press that comes next. An approved plan's independent steps start together on free
roles, run as subagents reporting to the lead or as a team that talks among itself.

One **Give** action hands out work wherever it waits: a to-do's row, its dialog, Manage harness
or a Compass recommendation. One press gives it to your default agent; the arrow beside it picks
an open tab, a new agent or a harness role.

Tick **Each in its own worktree** under Start and every agent works on a branch of its own,
merged back through Review once you've read it. Cellix names two agents that want the same port
or write the same database before it shows as a strange failure. **Approve on…** sends an
approved plan to another of your machines to carry out, and moving an agent between a terminal,
Desktop or another machine keeps its conversation. Any agent that speaks the
[Agent Client Protocol](GUIDE.md#any-agent-that-speaks-acp) runs in a tab Cellix draws, and its permission card
shows exactly what will run.

Cellix runs each folder as a server that every window attaches to: two terminal windows on one
folder share unsaved edits and agents, and closing or losing a window leaves the workspace
running for the next one. Quitting the last window keeps your unsaved edits and their undo; only
**Stop and Quit**, offered where agents or a notebook's cells run, ends the workspace. An agent that may not have got the word is named the next time you open the folder. After an update, `cellix server restart` (or **Server: Restart Workspace
Server** in the palette) moves a folder to the new Cellix and keeps its agents and unsaved edits;
`cellix server ls` shows what runs on the machine, and a hung server is replaced once you confirm.
`cellix server stop` ends a folder's server and asks first; with `--yes` it ends everything in it,
also where that can't be listed, and with `--expect=TOKEN` only what `ls --json` listed. In a script, wait until `ls` names an agent before you stop its server.
Each window draws from the workspace's data itself, so typing and scrolling don't wait for the
server: in Desktop, a workspace on an SSH machine answers as you type. `CELLIX_STATE=off` goes back
to windows the workspace's server draws.

Use **Ctrl+Shift+P** to find commands. In supported graphical terminals,
**Settings → Appearance → Interface size** scales text, icons and controls from 80% to 200%.

![Machine: memory by workspace, agent and job, with a test run holding the most](docs/images/machine.png)

![Agents layout with four scripted agent sessions](docs/images/layout-agents.png)

## Cellix Desktop

Open a folder or save an SSH connection as a bookmark. Use **New machine** to connect
another host. Select a machine to see its workspaces or **+** to choose a folder. Choose **System**, **Dark** or **Light** in desktop Settings.

| Start or restore a workspace | Connect to a host |
| --- | --- |
| [![Launcher with bookmarks and session restore](docs/images/desktop-launcher.png)](docs/images/desktop-launcher.png) | [![SSH profile and connection health](docs/images/desktop-profile.png)](docs/images/desktop-profile.png) |

The gear beside a machine opens its Cellix preferences. The window gear controls Desktop.
Click the terminal icon beside a machine for a shell without a workspace.
Use the trash icon on a closed workspace to remove it from Desktop and keep its files.
Select **Terminal** in the window bar to dock a shell below the editor. Use **Split** to work in two projects
at once, and its menu to pick the other workspace or swap sides, or **Focus** to give the current
workspace the whole window. Each workspace's row says what waits there: who needs you, a failed run or a
finished turn. The terminal button beside a machine opens as many terminals there as you like. A machine's page lists its workspace servers, with what runs, **Restart** and **Stop**.

![Running the Orchard project in the workspace terminal](docs/images/desktop-shell.png)

Use the right-click menu or keyboard shortcuts to copy and paste between your computer and a session.
A screenshot or picture you copy on your Mac pastes into a workspace on an SSH machine too, kept in
the project there. Desktop finds the agents your login shell has, on this Mac and over SSH, and a
workspace says when it's connecting or reconnecting, or why it couldn't.
For a Vitrine machine, choose **Open console** to sign in directly or **Open workspace** to run Cellix.
On console-only Linux guests, sign in and choose **Start Cellix** at an empty prompt. Desktop installs the matching CLI and opens your workspace.
A Vitrine machine signs in once: every workspace and terminal you open on it shares that console.
**Machine** in the sidebar shows what your computer is busy with, by workspace, agent and job, with Linux boxes and the workspaces you have open in them or elsewhere, and its foot says when memory runs short.
**Notifications** brings agent requests and results from open workspaces into one inbox, and the system notification says what a workspace on this Mac asks. **Clear finished** removes finished turns and updates, as the terminal's Notifications does; what needs you stays until it's answered. A request's row opens its own card, where you answer it.

Quitting Desktop, by its close button, **Cmd+Q** or the Dock, asks **Stop and Quit** or **Keep Running**.
Kept workspaces reopen attached to their running agents at the next launch. Agents run apart from the
app or terminal that started them, so quitting a terminal leaves them for Desktop to pick up, and the other way round.
Desktop draws workspaces itself, on this Mac and over SSH, with native buttons, menus and
dialogs. On a Mac, Desktop has a Chromium browser beside your file (**Cmd+Shift+B**): tabs, sign-ins that persist,
find, zoom, downloads and Chrome extensions in local workspaces, on an SSH machine's `localhost` too, where its sign-ins and downloads stay on
that machine. Chromium needs a fresh sign-in the first time, and extensions are off in remote workspaces. Comment on an element and send it to an agent, or attach a
screenshot as evidence; agents open, read and click through pages with `cellix browser` once you approve the site, check them
at phone, tablet and desktop sizes with audits for errors, layout and accessibility, and can
emulate a device and capture a whole page or one element while you watch their cursor and can interrupt it. An ACP agent's conversation can sit beside the
file, with its edits shown inline to keep or discard.
Desktop checks for updates on launch and, after one, offers to restart with your workspaces and agents still running. Manage updates in **Settings**.

**Ports.** For an SSH workspace, the **Ports** tab lists what it forwards to this Mac. Each address is a link
(dimmed, with its reason, until something listens), and a stop square ends the forward.

**Files on your computer.** In a workspace on another machine, right-click a file or folder in the Explorer for
**Reveal in Finder**, **Open with Default App**, **Open in Browser** or **Download…**. Cellix copies it here with a progress
banner and **Cancel**, and what it opens is a read-only copy that says so; scripts and installers are shown, never run.
Drop files from this computer onto the workspace to upload them, one at a time, to the folder the Explorer is on.
`Ctrl+click` or `Cmd+click` on a path or address in Desktop's shell panel opens it.

When a workspace's server is an older Cellix than Desktop's own, Desktop's bar offers its Cellix, and one press
restarts the server into it, keeping your sessions.

[Desktop setup and shortcuts](desktop/README.md) · [Working over SSH](GUIDE.md#over-ssh)

## Explore Cellix

- [Agents and roles](GUIDE.md#your-agents-in-the-side-pane) · [Project harnesses](GUIDE.md#a-harness-for-each-project) · [Agent collaboration](GUIDE.md#agents-among-themselves)
- [Project briefs, runs and research scoreboards](GUIDE.md#where-your-projects-stand) · [Source control](GUIDE.md#source-control) · [Writing and reviewing documents](GUIDE.md#write-documents-with-your-agent)
- [Keyboard shortcuts](GUIDE.md#keys) · [Settings](GUIDE.md#settings) · [Agent integrations](GUIDE.md#inside-your-agent)
- [Contributing](GUIDE.md#contributing) · [Design](docs/DESIGN.md) · [Changelog](CHANGELOG.md) · [Report an issue](https://github.com/quill-27f/cellix/issues)

## License

Choose [MIT](LICENSE-MIT) or [Apache 2.0](LICENSE-APACHE). See the [font and emoji credits](GUIDE.md#license).
