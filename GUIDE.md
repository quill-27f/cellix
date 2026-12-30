# Cellix guide

[Overview](README.md) · [Install](#install) · [Start](#start) · [Layouts](#layouts) · [SSH](#over-ssh) · [Keys](#keys) · [Settings](#settings)

[![ci](https://github.com/quill-27f/cellix/actions/workflows/ci.yml/badge.svg)](https://github.com/quill-27f/cellix/actions/workflows/ci.yml)
[![release](https://img.shields.io/github/v/release/quill-27f/cellix)](https://github.com/quill-27f/cellix/releases)
[![license](https://img.shields.io/badge/license-MIT%20or%20Apache--2.0-blue)](#license)

Try the [Rust desktop preview](desktop/README.md) for Windows, Linux and macOS from [Releases](https://github.com/quill-27f/cellix/releases). Keep the bundled CLI alongside the app.

Install Desktop on macOS with Homebrew. The app includes its own matching CLI.

```sh
brew install --cask quill-27f/tap/cellix-desktop
```

**An agentic development terminal.** Cellix is where you build software with coding agents: a
code editor, Claude Code, Codex and Gemini CLI running beside your files, and the project's way of
working (its roles, its harness, where it stands) in one terminal window, on your machine or over
SSH. Agents keep running when you close the laptop or the connection drops, and the next `cellix`
has them back with your tabs and unsaved edits.

Agents now write code faster than anyone can read it, so what's left for you is directing them and
checking what they did, and that's where careless work slips through. Cellix is built for that
part. You start agents in the roles your project defines and hand them work with what counts as
done; you read their plans before any code exists, take their edits hunk by hunk, and answer them
from the line you're reading. You stay the author and the agents do the typing, without switching to
a GUI IDE to see what happened in the terminal.

![Cellix with code open and Claude Code working beside it in the side pane](docs/images/hero.png)

- **Your agents, beside your code.** Claude Code, Codex, Gemini CLI, OpenCode, Copilot CLI,
  Cursor's agent, Kiro CLI or your own wrapper run as the real programs in tabs beside the file
  you're reading, each tab saying whether its agent is working, done or waiting for you.
- **Agents that keep working.** Each project is a workspace with its own agents and terminals. Close
  the laptop or lose the connection and they carry on; the next `cellix` has them back, with your
  tabs and unsaved edits, and a bar along the bottom says which agent is working, done or waiting
  for you. After a reboot, or quitting with Stop and Quit, Resume picks up each agent's own
  conversation. New Workspace can make
  the folder for a new project, with a git repository if you like.
- **Layouts.** Keep two agents beside your file or watch four at once. Save a layout
  for reuse across projects and choose how new workspaces open.
- **A real editor.** Highlighting and suggestions in every file type, language servers, a minimap,
  Vim and Neovim modes, Find across the project, Source Control with its graph and stashes, a
  terminal and a browser in a pane, zoom per tab for code and pages, and an Interface size that
  draws all of Cellix larger or smaller than your terminal. One static binary in Rust,
  drawing real pixels in Ghostty, Kitty and WezTerm, and text cells everywhere else.
- **Roles and a harness for each project.** The Agents tab lists the roles you can start (Reviewer,
  Tester, Harness Architect, and your own, for one project or all of them). A harness says how the
  project's agents work and what counts as done: set it up on the Project setup page, or let the
  Harness Architect read the project and propose one with its reasons. Approved, it writes a role
  for its lead and each stage of its workflow, from one agent to a lead with an independent
  reviewer, and the lead can move from Claude Code to Codex without starting over.
- **Agents that work together.** An agent can start another as its helper, message it and wait
  for it, with `cellix agent`; you see each one's state on its tab, and the Agents list puts the one
  that needs you first. A reviewer agent's findings arrive as comments you keep or dismiss.
- **Review before it lands.** Plans wait for your Approve, edits stack hunk by hunk, each agent turn
  is checkpointed, and one changed line can be put back without touching the rest.
- **Talk about anything you can see.** A sentence, a formula, a diagram, a cell of a table or a spot
  in a PDF: select it, comment, and the agent gets the file, the line and the quote. Or select it
  and Ask, and the agent answers you on a card from the whole document, as a side question that
  leaves your review and its own work alone.
- **Where every project stands.** Compass tracks the projects you choose. Each opens on a Brief
  that says where it stands, built from its commits, releases, decisions and runs, with an agent's
  status against your plan and deadline that cites its facts and files, and three to five next
  steps; **Give** hands one to your Claude Code or Codex session, or through the project's
  harness, with its acceptance checklist. Agents add only the reason behind a change, and it waits for your yes; a project
  tracked mid-life can be caught up on its history.
- **Training, watched.** A research project's Runs tab is your monitoring, W&B's way: each run's
  loss and metrics charted step by step, a second run pinned on the same axes, the pointer saying
  each exact sample, and a line in words over the chart — "loss falls 1 → 0.5 · Recall@10 0.0701
  best". Training can run anywhere — this machine, a Kubernetes cluster, SageMaker — and the agent
  brings each run's data points into the project as it goes; the charts follow them live. A run's
  detail offers View history, straight to its chart. A run on an SSH machine or a SageMaker job
  that says where in its `remote.json` is copied here by Compass itself every few minutes.
- **Can we beat them?** A research project's scoreboard sets your best run against the target
  you planned, the best published result and production, on the same dataset and protocol only,
  with the gap to each and whether you beat production yet. It says when a newer paper raised
  the bar, checks whether the results would carry a paper ("Not yet: 1 more seed on Beauty and
  one more dataset"), and keeps a ledger of the ideas tried and whether they held. **Scout the
  literature** has your agent read recent papers, add their numbers with sources and suggest
  what to try ("Try HSTU from Zhai et al. 2024 to beat SASRec, TIGER and production"); **Plan a
  run** makes one a to-do.
- **Above your workspaces.** What spans them opens over all of them, not inside one: Workspaces,
  a card for every workspace on the machine, running or stopped, with what each agent is doing;
  All projects; and Notifications, what needs you first and finished turns after, each under its
  workspace. The bell has the accent colour for news and is amber when something needs you. A press on anything
  goes to its workspace.
- **Documents are pages, not markup.** Markdown and LaTeX open typeset, with math, diagrams,
  citations, Track Changes and offline spelling, while the file stays plain text for git. Table
  cells merge and take colours, written as `\multicolumn`, `\multirow` and `\cellcolor` in a paper.
- **PDFs and documents that live elsewhere.** A PDF opens as a tab with a reader, notes and
  page-cited answers of its own, read locally and offline; a document behind your agent's doc tool
  opens as a page whose comments post one at a time, anchored to the words and version they were
  made on.
- **A second reader for your review.** Check My Review has the agent weigh each of your comments and
  suggest the ones you missed, without editing a word.
- **Also inside your agent.** If you'd rather stay in Claude Code, Codex or Gemini CLI, Cellix is a
  mod, plugin or extension there too: a pane inside Claude Code, and plugins for Codex, Gemini CLI,
  OpenCode, Copilot CLI, Cursor's agent and Kiro CLI (see [Inside your agent](#inside-your-agent)).

## Install

```sh
brew install quill-27f/tap/cellix    # macOS and Linux; brew upgrade cellix gets each new release
cargo install --locked cellix   # anywhere Rust runs
```

Or take the static binary, which needs nothing else on the machine. On Linux:

```sh
mkdir -p ~/.local/bin
curl -fL https://github.com/quill-27f/cellix/releases/latest/download/cellix-$(uname -m | sed s/arm64/aarch64/)-unknown-linux-musl.tar.gz \
  | tar xz -C ~/.local/bin ./cellix
```

On Windows x64, download `cellix-x86_64-pc-windows-msvc.zip` from
[Releases](https://github.com/quill-27f/cellix/releases/latest), extract it and run
`cellix.exe` in Windows Terminal. For the desktop preview, extract
`cellix-desktop-x86_64-pc-windows-msvc.zip` and keep `cellix.exe` next to
`cellix-desktop.exe`. Building from source with Cargo requires the Visual Studio C++ build tools.

Windows uses text cells. Run Cellix on its own because the pane inside Claude Code
is unavailable there. Agent plugins still need testing on Windows, and programs
in the side pane end when Cellix closes. [Report an issue](https://github.com/quill-27f/cellix/issues).

Every build is on the [releases page](https://github.com/quill-27f/cellix/releases),
with what changed in [CHANGELOG.md](CHANGELOG.md).

## Start

Run `cellix` in a project, or `cellix src/lib.rs` for a file. The project's files are on the left
and the file in the middle, with highlighting and suggestions in every file type, language servers,
a minimap, and Vim and Neovim modes. The icons at the top right put a real agent, a terminal or a
browser in a pane beside your file; the + after its tabs starts any agent you have, or a role. Agents are Claude Code, Codex, Gemini CLI, OpenCode, Copilot CLI, Cursor CLI and
Kiro CLI, plus **your own**: a command like `claude-ds` that wraps an agent's CLI for another model.
Add one in Settings › Integrations' **Your agents** card — its name, its command, and which agent it
works like — and it's offered and started everywhere the agents are, with that agent's marks, hooks
and treatment. Runners found on your PATH are offered there with **Add as Claude Code**; Cellix reads
only their names, never their contents. Every agent has a switch there: turned off, it's offered
nowhere new, and what's already running keeps its tab.

The window is your terminal's own colour, and the file and the side pane are sheets on it. The
views (files, search, outline, source control, agent context, To-dos) run across the top of the
sidebar, and the button after them hides it; the same mark at the start of the tabs brings it back.
Every file has an icon of its kind, in the tree and on its tab. Ctrl+click or Shift+click chooses
several rows in the Explorer, and Delete, Cut, Copy and Copy Path act on them all, as in VS Code. One
bar at the foot holds your workspaces, the branch, the file's details, the bell, Settings, which are
for every workspace, and the button that quits. The side pane stands at the window's right, or at
its left if you choose Left under Settings → Appearance → Side pane. In Ghostty and kitty a row has more air than a line of your terminal, and your terminal's
own settings aren't touched: Row height in Settings is Airy unless you choose Comfortable or the
terminal's own line. A row's height is fitted to your window, a pixel or two either way, so the
bar at the foot stands level in what's left under the file; where the workspaces have a row of
their own, the two rows share that space evenly. **Interface size**, under Row height, draws all
of Cellix at 80% to 200% of your terminal's size, words, icons, code and rows together, as the
terminal's zoom would, without changing the terminal; **View: Larger Interface** and **Smaller
Interface** step it from the palette.

![The Agents tab: the project's harness, the agents to start, and its roles](docs/images/roles-and-harness.png)

**The first screen.** With nothing open, the window lists what to do as rows you press, and beside
them (under them in a narrow window) a **Get started** walkthrough of what makes Cellix different:
start an agent beside your files (each agent found on this machine has a **Start** row of its own),
leave a comment on what you select, set up a harness, and track this project in Compass. A step
you've done is greyed with a ✓, and the walkthrough ends with the Getting Started guide. If VS Code's settings are on
this machine, **Import VS Code Settings** brings its keybindings and the settings Cellix has an equal
for across (the palette has it too, as **Preferences: Import VS Code Settings and Keybindings**); what
Cellix has no equal for is counted, not guessed. An empty folder's sidebar says so and offers
**New Document** and **Start an Agent**. The icons at the top right and the bar at the foot are named
when you point at them, and the layouts button is a window with a band across its top, not the table's
grid.

**Giving an agent a file.** Press a file in the Explorer, hold, and drop it on an agent's tab or its
screen: the agent is typed `@path` (a path from outside the project is typed whole), as if you had
mentioned it. What you send an agent while it is working shows as **Queued** chips over the top of its
screen until its turn ends. The agent still takes each message up itself; the chips say it was sent.

**Narrow windows.** Under 70 columns a file hides the sidebar behind the button at the start of the
tabs; under 90 the pages (Review, Settings, Project setup, Compass) do the same.

Cellix is young. Everything here is built and tested, and it's in daily use on macOS, over SSH and
under tmux, but it hasn't had many users yet. Windows and the Codex and Gemini CLI plan hooks haven't
been tried for real. [docs/PROGRESS.md](docs/PROGRESS.md) says what has and hasn't been proven, and
[a bug report](https://github.com/quill-27f/cellix/issues) with a screenshot helps most.

## Your agents in the side pane

The Agents icon at the top right opens a side pane, and
Claude Code, Codex, Gemini CLI or a shell runs there as the real program. When a narrow pane's tabs
don't all fit, the one in front stays whole and the others are cut short with a …: hover one for its
name, or click it to bring it forward. A pane too narrow even for that shows the tab in front with a ⌄
beside it that lists every tab and starts a new agent or terminal. The ⤢ after the tabs gives the pane
the whole window and gives it back, and so does a double-click on a tab; drag the line between the file
and the pane to size them, down to 24 columns for either.

Cellix finds agents on the PATH your terminal has. Desktop opened from the Dock, and a workspace
over SSH, start without it, so Cellix asks your login shell for its PATH once (`$SHELL -l -i -c`,
from your home folder, for at most five seconds); startup files can tell by
`CELLIX_RESOLVING_ENVIRONMENT=1`. If your shell doesn't answer, Start says "Couldn't read your
shell's PATH". If no agent is found at all, Start says what it looked for and where; click that
row to copy it, for a report.

Set `VISUAL="cellix --wait"` so Ctrl+G in Claude Code opens plans in Cellix. Comments are
written back into the file when you quit. `--wait` takes one text file or several, inside the project or not,
and each gets its own comments; open a PDF, a picture or a notebook with `cellix <file>`. Any other agent can run `cellix comments --take`
for your comments as JSON, or `cellix open <file>` to show you something. The file comes into
view even from behind Review or a pane that has the whole window, and the agent is told it opened,
or why it didn't. If two Cellix have the same folder open, say one left running in tmux, agents
reach the one you opened last, and the other takes them back when that one closes.

The IDE connection follows what Claude Code's VS Code extension does, which isn't a
published protocol, so a Claude Code update could change it. It was built against 2.1.309.

### OpenCode, Copilot CLI, Cursor's agent and Kiro CLI

`cellix setup opencode`, `cellix setup copilot`, `cellix setup cursor` or `cellix setup kiro`
connects each through its own hooks or plugin, and `--remove` takes it back. They say when they're
working, done or need you, and Resume finds their sessions. Cursor's agent has no hook for asking
you something. Kiro CLI's hooks are one file of Cellix's own, `~/.kiro/hooks/cellix.json`, beside
yours, which needs Kiro CLI 3.0 or later (setup says so on 2.x), and its agent files are left as
they are; it takes your comments through Ask Agent, and Ask isn't offered for it yet. `kiro-cli`
typed in a Terminal tab makes that tab Kiro's, as `claude` does. None of the four has been tried on
the real tool yet.

### Codex and Gemini CLI

Settings, Integrations has an Install button for each, and the plugins' source is under
`crates/cellix/integrations/`. They report what the agent is doing, record a turn for each prompt,
show test runs in review, and hand the agent your comments.

Plans are held for review too. Gemini CLI stops as it leaves plan mode, and still asks for its own
approval afterwards. Codex has no plan tool, so its plan is held when its turn ends: sending it back
starts another turn with your notes, and approving with changes or notes hands them over in one more
turn. Neither has been tried on a live agent yet. `cellix plan <file>` always works. The pane itself needs what
only Claude Code offers.

Codex asks you to trust a plugin's hooks before running them, so run `/hooks` in Codex once
after installing. Restart Gemini CLI to load its extension. Google now points people to
Antigravity CLI in place of Gemini CLI, and that isn't covered here yet.

### Any agent that speaks ACP

Agents that speak the [Agent Client Protocol](https://agentclientprotocol.com), the ones in its
registry, need no plugin. In Settings, Integrations, press Add Agent, give it a name, put its
command line in Command (for example `npx -y @agentclientprotocol/claude-agent-acp`,
`npx -y @google/gemini-cli --acp`, as the registry lists them), and pick **ACP agent** under Works
like. It's offered in the + menu and the Agents tab with the others.

Its tab is a conversation Cellix draws rather than a terminal: type in the box at the foot and
press Enter to send (Shift+Enter for a new line). Its reply streams in, with each tool call it
makes, ✓ when done, and its plan. When it asks to edit a file or run a command, a card asks you,
with a button for each answer the agent offers: Deny, Always Allow and Allow, or Always Deny where
it offers only that. Allow never means always. The card shows the whole command, or each file an
edit touches, with the folder and any other machine; page through it (Page Down, the wheel or its
bar), as Allow works only once every row has been on screen long enough to read. Deny always
works. In the terminal, its row in Notifications can deny it; Allow is on this card. Esc or Stop stops a turn; a message
sent meanwhile waits for it. The files it reads and writes go through Cellix, so it sees what you
haven't saved, its edits show in the open file, and Review lists each turn's changes under its
name. If it ends, the tab says why, with Start Again. It stops when Cellix does and can't be
resumed yet. This has only been tried against a stand-in agent, not a real one.

## Layouts

Use the layout button at the top right or press **Ctrl+Alt+L** to cycle forward.
Add Shift to go back. In a terminal that sends both keys alike, choose the layout
by name in the command palette.

- **Code and agent** keeps one group of tabs beside the file.
- **Code and agents** puts two groups beside it, one above the other.
- **Agents** gives the sessions a two-by-two grid. Choose a workspace or agent
  on the left. Files, Changes and the file name bring you back to the project.

Drag a session tab to the right or bottom edge to split a group. Drop it in the
middle of another group to move it there. Drag the divider to resize. Right-click
a tab to rename, move, split, zoom or close it. Zoom again to see the other groups.
Narrow windows keep the sessions together as tabs.

**Save Current Layout…** remembers the split sizes and the file's share. Leave
**Start the same agents in it** checked to start the same kinds of programs in
empty groups. Switching layouts keeps running sessions alive. Extra sessions
share the last group. Under **Settings → Appearance → Layouts**, rename or delete
your layouts and choose a default for new workspaces.

## Agents among themselves

An agent's tab in the side pane says what it's doing: its mark, its name, how full its context is,
and a spinner while it works or a dot when it needs you or finished while you were looking
elsewhere; its tip says it in a word, Running, Needs you, Done or Failed. While an agent asks you
something, a line at the top of its pane says what: "Claude Code is asking to run cargo publish". The name is the one the agent gives itself, else its conversation's title, else what you
first asked it, so three Claude Code tabs read as three pieces of work. Cellix reads Claude Code's own
record of its running sessions for this, and the name follows `/clear` and `/resume`; two alike are told apart by
"(2)", the tab's tip has the whole name, and Rename on the tab's menu gives it your own. A shell's
tab is named after the program running in it, and turns while it runs; `claude` typed at its
prompt makes it an agent's tab, named and marked as one, until it exits. The Agents list stands by
what needs you: Needs you, Done, Working and Idle, each agent with how long since it changed. It
lists the agents with a tab here and their helpers, so a press on any row opens something. Under
USAGE it says how full each agent's context is and what its session took in and gave out, and with
more than one, what the project's agents used together.

The + after the tabs starts things: a terminal, any agent you have (keys 1–9), or a role. A role is
a prompt for an agent, as a file in `.cellix/roles` or `~/.config/cellix/roles` with the agent named
at its top; Reviewer, Tester and Harness Architect come with Cellix. The Agents tab lists the roles
under ROLES, each with where it lives (this project, yours, built in): a press starts it, **New
Role…** writes one for this project or all yours and opens it, and a right click edits, copies to
the other place or deletes it (a built-in one is copied before it's edited). Above them, HARNESS
sets up the project's harness or, once one is approved, names its workflow and manages it; an
approved harness writes a role for its lead and each part of its workflow. New Worktree… makes a branch of its own for an
agent beside the project, opens it as a workspace and starts the agent there.

**Two agents at once, apart.** Under START, tick **Each in its own worktree** (off until you tick
it, then kept for this project). Every agent you start from the Agents tab or the + then works on a
branch of its own, `agent/codex`, `agent/claude-code`, in a worktree beside the project
(`shop.worktrees/agent-codex`), and its tab says the branch: "Codex · agent/codex". It stays in
this window's pane, and what it asks still counts here. Your own checkout isn't touched. Review
(Ctrl+G) lists each such agent's files under its name and branch; a press opens its whole branch
against where it left yours. Once you've read each file, **Merge into main** (or whatever branch
you're on) merges it in one press; whatever it left uncommitted is committed on its branch first.
Where your branch changed the same files, Merge says which and changes nothing; **Merge and
Resolve** then marks the conflicts in your files to resolve and commit, its worktree kept.
**Discard…** asks, then stops the agent and removes its worktree and branch. The palette has both
as Agent: Merge Agent's Work and Agent: Discard Agent's Worktree…, for a window too narrow for
Review's list.

A worktree keeps files apart, not ports or databases. While two or more tabs run, Cellix watches
what their programs listen on and write, and says when two meet, before it shows as a strange
failure: "Codex and Claude Code both want port 3000" when one's command names a port the
other's server has, "… both listen on port 3000", or "Claude Code and Codex both write
dev.sqlite". It's on the bar, in Notifications (a notification when Cellix isn't in front), and
on both agents' rows in the Agents tab, until it's over. Give one of them another port or its
own copy of the file. It looks on macOS and Linux.

Agents can run agents. In a terminal of the side pane, an agent can use:

```bash
cellix agent run codex --name reviewer "Review the diff in src/queue.rs"
cellix agent send reviewer "Look at the error path too"
cellix agent wait reviewer        # until it stops working, or --children all
cellix agent read reviewer        # what it last said
cellix agent ls                   # the agents here, and your terminals, as JSON
cellix agent read terminal        # what your Terminal tab shows
cellix agent stop reviewer
```

Your own Terminal tabs are listed too, as `terminal`, `terminal-2` and on, so you can point an
agent at the error in your terminal and it reads it. It can't type in one or stop it: it runs
commands with its own tools, or starts a command you can watch with `cellix agent run`. An agent
started in the side pane is told this as it starts, with how to open a file or a web page for you
(`cellix open <url>` shows a page in Cellix's browser tab), so it doesn't have to find a skill first.
An agent following a terminal-browser skill gets the same: `terminal-browser open <url>`, with
`--split` or without, opens the page in Cellix's browser tab instead of a pane outside Cellix.

`cellix agent --skill` prints how an agent should use these, and the Claude Code, Codex and Gemini
plugins carry it as a skill. The first time an agent starts another in a folder, Cellix asks you.
Their calls go to the folder's broker, not the window, so a dropped SSH connection doesn't stop
a conversation between agents: they go on messaging each other, and the next Cellix you open
there finds them with what they said. Only a start that needs your yes waits for a window.
A message waits while you're typing in the agent it's for, and while it's asking you something,
until you've answered, so it's never typed into a question. A script that starts a known agent,
such as one running Claude Code on another model, counts as that agent once its hooks report in,
so what it's sent says who sent it and it can answer. An agent started by another is its helper: the one that started it hears when
it needs you, fails or ends, and a helper ends with it. Helpers have no tabs: each stands under its
agent in the Agents list, and a click opens it live over the pane, with Open in Tab. Ctrl+click an
agent's name in a terminal does the same.

A lead, an agent with helpers, has a colour of its own: a bar before its row, the lines its
helpers hang from, and a bar at the start of each helper's tab. The arrow after its name folds
them away; folded, it says how many there are and whether one needs you. When a lead has ended,
helpers that run on stand under a line that says who started them. **Put Under** in an agent's
menu shows it under another agent, and on that line moves all of them. It changes only what's
shown: who may read, stop or answer an agent stays as it was.

Review with… in Review starts an agent on your changes as a reviewer. What it finds stands under
the lines it's about, with Keep and Dismiss, and what you keep becomes your comment.

Any program can show its state the same way, with the open OSC 7501 status sequence:

```bash
printf '\e]7501;state=blocked:app=my-script\e\\'   # also working, done, idle, clear
```

## A harness for each project

A harness is how a project's agents work and what counts as done. A short survey proposes
one: the objective and acceptance criteria, the methodology it needs (engineering, UI,
science for publication or production, or your own modules), the roles and the lead, and a
workflow from a single lead to a lead with a separate reviewer. You approve it as a revision;
the contract stays fixed while the way of working can change. Compass then opens on the
project's Brief, its recommendations go to your Claude Code and Codex sessions, or to a client
such as Claude Desktop, and an outcome is accepted only with its evidence. Nothing you already
have is overwritten.

### From a new folder to the first work, in six steps

Everything here happens on Cellix's pages; nothing needs a terminal.

1. **Open the folder.** In **New Workspace**, type the new folder's path, tick **Set up a
   project harness** (and **Start a git repository** if you want one) and press **Create folder**;
   the full path it will make shows under it. For a folder you already have, press **Set up a harness**
   under HARNESS in the Agents tab.
2. **Say what it's for.** **Project setup** opens. On an existing project, **Scan with an
   agent** has the Harness Architect read it and propose a harness with its reasons; or
   **Answer the questions**: what the project should deliver, the kinds of work, and what
   counts as done.
3. **Choose the team.** Pick who leads (Claude Code or Codex) and how the agents work: a single
   lead, or a lead with a separate reviewer.
4. **Review and approve.** The Review shows the harness in plain words. Change any part in
   place, then press **Approve**. With **Start the lead** on, the lead opens at once.
5. **Start the lead.** **Manage harness** (on the Brief, in the Agents tab, or **Harness: Manage
   project** in the palette) opens on **Now**: who leads and what its tab is doing, what's
   being done, what's next, and one button for the next press. Until the lead runs, that's
   **Start the lead**, which starts it and then the harness's other roles. If it doesn't start,
   Now says why, with **Retry** and **Start in …** beside it. **Team** lists every role
   with its agent; a role of your own opens with its **Open in …**.
6. **Start the work, either way.** Tell the lead what to do in its tab (Now's **Go to its
   tab**), as you would one agent; it needs no to-do, and hands the reviewer and the other
   roles their parts. Or give it a to-do: **Give** on a to-do, or the lead's own, puts it under
   **To assign** by number, and Now offers the next one ready, as **Give #1 to the lead** or to a role whose
   tab is free. Now then says what's being done, and for how long.

### Plan steps that run at once

When the lead has work of several steps, it can send you a plan (`cellix plan`) whose numbered
steps say what each waits on: "2. Write the tests. After step 1." or "3. Update the README.
Independent." With the harness's roles open, the plan's bar says what approving does:
"Approving starts steps 1 and 3 at once on free roles." Approved, the steps that wait on
nothing go to free roles together, each to the role suited to it (a review to the Reviewer,
tests to the Tester, a step that names a role to that role), and the bar says "Steps 1 and 3
started together: they don't depend on each other." A step that waits goes out once what it
waits on is done: a role is done with its step when it ends its turn. The lead is told what
went where and as each step finishes, and Manage harness's **Now** shows, under **Doing**,
which tab holds which step. A role whose tab closes gives its step back, to the next free role.
A paused harness gives no steps out until you resume it.

Each piece of work can run two ways, chosen where it's given out: on the plan's bar, and in
the question **Give** asks in Manage harness's foot, beside **Run as**.

- **Subagents** (the default): each role reports only to the lead, and doesn't message the
  others. For focused work where only the result matters.
- **Team**: the roles message each other directly with `cellix agent send`, each told who holds
  the other steps, and tell the lead when they're done. For work whose parts meet, where they
  need to share findings or challenge each other. It costs more: every role reads more.

The rest of this section is reference: what each screen does in full, and the `cellix harness`
commands that do the same over SSH or in a script.

In **New Workspace**, type a new folder path, tick **Set up a project harness**
(**Start a git repository** is its own tick), and create the folder; the row under it shows the full path.
For an existing workspace, choose **Set up a harness** under HARNESS in the Agents tab, or
**Workspace: Adopt harness** in the command palette; a project's Brief in Compass says when it has
none, with **Set up** beside it.

Setup is a page of its own, **Project setup**. An existing project's first screen offers **Scan
with an agent** (the Harness Architect reads the project and proposes a harness, with its reasons)
or **Answer the questions**, filled in from what Cellix could see. A new project's steps are the
outcome (objective, kinds of work, criteria), the team (lead, workflow) and a Review that shows the
harness in plain words, where any part changes in place: the workflow and its stages, the lead, a
role's agent. **Save draft** writes `.cellix/harness.json`; **Approve** records the revision, writes
the roles it adds into `.cellix/roles` (an existing one is kept) and, with **Start the lead** on,
opens the lead. An approved harness opens read-only, with **Manage harness**.

![Project setup's Review: what counts as done, how the agents work, the roles it adds and the checks](docs/images/project-setup.png)

Over SSH or in a script, run `cellix harness setup` from the project directory. Setup shows the harness in
plain words (what counts as done, the kinds of work, the workflow, the roles it adds) and lets you
change any part by its number before you type `yes` to save it: 1 the objective, 2 the criteria,
3 the kinds of work, 4 the lead, 5 the workflow, 6 a role's agent. Run it again on a saved draft
and it opens where you left off; on an approved harness it goes straight to its last step, where
you start or restart the lead. A separate prompt
offers to track the project in Compass.

For an existing project, an agent can read it and propose: start the **Harness Architect** role
(in the Agents tab's ROLES, or the + menu's). It reads the README, AGENTS.md and CLAUDE.md, docs, plans, tests, CI, the
history and the to-dos, writes a proposal to `.cellix/harness-draft.json` with its reasons beside
it, and runs `cellix harness offer .cellix/harness-draft.json`, which opens it in setup in the side
Project setup on its Review, each choice with the reason for it and guesses marked. Nothing is saved
until you save or approve it.
`cellix harness setup --from FILE` opens any proposal the same way.

For a JSON preview, run `cellix harness survey` to describe an outcome and choose engineering, UI
or scientific work. Scientific projects can target experiments, publication,
production or both. Questions go to the terminal and the proposal goes to stdout.

```sh
cellix harness survey > proposal.json
cellix harness validate proposal.json
cellix harness save proposal.json .
```

In an interactive Unix setup session, type `activate` after reviewing the saved
proposal to approve its revision and enable Compass Brief. Press Enter to keep
only the portable proposal, or type `yes` for standard Compass tracking.

In a Unix workspace, type `start claude` or `start codex` at the final setup prompt to
activate and open one idle native lead. Cellix checks the installed client’s subscription
login. The first explicit start records your chosen logical lead, and later starts honor any
recorded transfer or pause. Native permission dialogs still appear. The first model turn waits for your input.
`cellix harness lead-start-status` shows the recorded launch. If the broker was offline,
open the workspace and repeat setup. For an ended session, `restart claude` or `restart
codex` checks the previous launch before opening a new tab.

Saving creates a portable `.cellix/harness.json`. An equivalent file can be
saved again. A different existing proposal is preserved and reported as a
conflict. Review the JSON before saving. For scripting, use
`cellix harness --help`.

To generate a client configuration fragment for a named project, run
`cellix mcp config my-project --workspace /absolute/path/to/project`. Merge
the named entry into the client’s existing `mcpServers` object.

A local MCP client can launch the Cellix binary with the arguments
`mcp serve --workspace /absolute/path/to/project`. Add `--share-preview`
to share the saved proposal. The client can list resources and read the
workspace identity and the explicitly shared preview. A new resource read picks up edits to the proposal. Removing this server entry from the client's settings disconnects
the integration. The MCP proposal resource is read-only.

To install one project in a client's JSON settings, close that client first and use
its configuration path. Cellix keeps other entries and refuses conflicting names
or grants. Use the same arguments with `check` to verify the configured entry and
perform a local stdio handshake. Use `disconnect` to remove that entry. Reload
the client after install or disconnect.

```sh
cellix mcp install research --client-config /path/to/client.json --workspace /path/to/project
cellix mcp check research --client-config /path/to/client.json --workspace /path/to/project
cellix mcp disconnect research --client-config /path/to/client.json --workspace /path/to/project
```

Add `--share-harness` on macOS or Linux to share the currently approved
contract, strategy and revision as `cellix://workspace/harness`. Use
`--share-preview` only when you also want to share edits in the portable draft.
For a participant handling work requests and assigned reviews, pass both
`--allow-work-requests NAME` and `--allow-reviews NAME` for the same identity.

On macOS and Linux, the launcher can also grant a named participant the ability
to request work. Add `--allow-work-requests desktop-designer` to the server
arguments or the configuration command. `request_work` takes a stable request
key, an outcome, and acceptance criteria. The item appears in the workspace’s
To-dos for review. The same key recovers the original item on retry.
`work_status` reads that participant’s item by key. Each participant can have
up to five open requests. A changed outcome or acceptance criterion returns
`scope_changed`. A deleted task returns `removed`, even if its ID is reused.
When the shared journal reaches 8 MiB, new external writes require local review.
Worker launch and spending have separate permissions.

To enable reporting later, run `cellix harness track .`. To prepare context for
one work item, `cellix harness brief '#1' .` includes the validated proposal
and the To-do with its stable ID and current state.

On Unix, `cellix harness approve` reviews the saved proposal and records an immutable local
revision. Copy its full revision ID to `cellix harness pin '#1' REVISION_ID`. That To-do's
brief will keep the reviewed contract and strategy across subsequent edits. Add `--after N`
for each to-do it needs done first: Manage harness lists it after them, marked "after #N",
and won't give it out until they're accepted. Inspect the
history with `cellix harness revisions` or read a full snapshot with `cellix harness revision ID`.
With the workspace broker running, `cellix harness preflight TODO_ID` reports the execution
blockers for the full stable To-do ID. Harness worker dispatch awaits verified isolation
and provider account support.

To name or transfer the project lead, read `cellix harness leadership`. Use the reported
sequence and approved revision with
`cellix harness transfer SEQUENCE REVISION REQUEST_ID PROVIDER "Reason"` and confirm
in the terminal. Use a fresh request ID for each change. Repeating the exact command
recovers its original receipt. The receipt names the previous lead and captures the
pending work, blocked work and pinned revisions for the incoming lead.

Report provider status independently with
`cellix harness availability SEQUENCE REVISION REQUEST_ID PROVIDER unavailable "Reason"`.
The other supported states are `available` and `unknown`. Updating availability leaves
leadership and task ownership in place. `cellix harness leadership REQUEST_ID` retrieves
a saved handoff. `cellix harness leadership --broker` reads current state from the live
workspace broker. Approved contracts can be inspected with `cellix harness revision ID`.

For a local native handoff, first pin the To-do, select the project lead with
`harness transfer`, and start the desired native sessions in Cellix. Inspect
their actual names with `cellix agent ls`. Run the following in the workspace
that owns the broker (the main checkout for a Git worktree family).

```text
cellix harness native bind TODO_ID LEAD_SESSION WORKER_SESSION --requires coding --capable coding
cellix harness native show TODO_ID
```

Include `--depends ACCEPTED_TODO_ID` for each dependency. Confirm the printed
task, contract, session names and checkout. `--capable` records your declaration.
Within their existing turns, each participant runs `cellix harness native inbox`
to obtain its assigned To-do ID, attempt and next action. The bound lead runs `cellix harness native delegate
TODO_ID ATTEMPT` and the worker runs `pull`, then `ack` and `finish` using the
same arguments after `cellix harness native`. Use `--workspace /path/to/main` if
the current turn is in a linked worktree. A second pull returns the delivery
status. Inspect the checkout before `cellix harness native reconcile TODO_ID
"reason"` and explicitly authorize any replacement attempt. The local broker
supports peer-verified delivery on macOS and Linux.

For a local stdio client that will participate as an external lead or worker,
issue a private grant in the main workspace and bind a pinned To-do. Select the
same logical provider as the active project lead when authorizing a lead.

```text
cellix harness external authorize design-lead desktop-designer claude lead --capability visual
cellix harness assignment bind TODO_ID grant:design-lead codex-1
cellix mcp config design --workspace /path/to/main --worker-grant-file /absolute/private/credential.key
```

Use the credential path printed by the first command. Existing MCP install,
check and disconnect commands accept the same flag. A binding can use a native
session name or `grant:ID` in either role. A client starts with the
`assigned_work` tool and `{"operation":"inbox"}`. For an assigned row it sends
`{"operation":"step","task":"TODO_ID","attempt":1,"action":"delegate"}` as lead,
or `pull`, `acknowledge` and `finish` as worker. Finish optionally includes a
`report` with a plain `summary` and up to three workspace-relative `artifacts`.
Either bound participant can request `{"operation":"status","task":"TODO_ID","attempt":1}`
to retrieve the worker's result and references. A native worker can submit the same
report with `finish TODO_ID ATTEMPT --summary TEXT --artifact PATH`. Artifact
references in these reports are worker declarations. Reopening the connection retains
the delivery state. An offered task whose answer was lost needs operator
reconciliation. `cellix harness external list` shows grants and declared roles.
`cellix harness external revoke GRANT` also stops already-connected clients from
using that grant. Issue a new ID when changing capabilities or approved revision.
The client controls when it connects. The grant authenticates possession of a
local credential. Its host supplies the browser, filesystem permissions, model
and account.

When a worker finishes, Cellix records its implementation report. For a pinned
leaf To-do whose scope and owner still match, it also marks the existing row
done. Project acceptance continues to require its configured evidence. Groups
and changed To-dos keep their native state. The finish response includes
`todo_update`. If an append was interrupted, run
`cellix harness native sync-todo TODO_ID ATTEMPT` from the workspace. A
reopened To-do keeps the state chosen after the recorded completion.

Use `cellix harness pause REQUEST_ID "reason"` to stop new delivery. Inspect
`cellix harness control`, then use `cellix harness resume PAUSE_ID REQUEST_ID
"reason"` from the local terminal to resume that specific pause. Already-delivered
work can still be acknowledged, reported or reconciled while paused.

For an existing repository, `cellix harness assess .` lists the project markers
it could observe and the modules they suggest. Use those suggestions in the
survey or pass them to `preview --module`. Add project-specific acceptance
criteria with `--criterion`. `cellix harness modules` prints the built-ins.
Use `cellix harness modules --catalog methods.json` to inspect imported definitions
and their prerequisites before selecting modules for a project.

To reuse a project methodology, pass `--catalog methods.json --module field-study`
to `cellix harness preview`. For example, this catalog extends the scientific gates.

```json
{"schema_version":1,"modules":[{
  "id":"field-study","version":1,"requires":["science"],
  "required_capabilities":["signal-analysis"],
  "gates":["Compare the recorded room response to the calibrated reference."]
}]}
```

Saving the proposal includes the selected definition and its dependencies. The
proposal can move to another workspace without the original catalog.

Run `cellix harness survey --choose-strategy` to choose a single lead, a lead
with native design delegation, or a lead with a separate reviewer. Use
`cellix harness strategies` to inspect the role and stage definitions.

For an existing project, a native agent acting as Harness Architect can run
`cellix harness architect context` and save the output as `draft.json`. The
`base` field identifies the complete proposal the agent saw. Edit the
`workflow` field to specify roles, required capabilities, preferred providers,
stage outcomes, dependencies, attempt limits and conditional stages. A null
workflow selects the single-lead default. The following commands show how the
candidate differs from the saved project.

```sh
cellix harness architect propose draft.json > candidate.json
cellix harness diff .cellix/harness.json candidate.json
```

These commands produce a proposal for human review. The submitting agent uses
its normal native environment and authentication.


Run `cellix harness discover` to print a timestamped JSON snapshot of the installed
Codex and Claude clients. Select one with `discover codex` or `discover claude`.
Codex returns its current account mode and the model IDs and reasoning efforts in its
picker. Add `--limits` to request the reported primary and secondary ChatGPT usage
windows. Claude reports its local authentication status. Unavailable fields carry a
status and source. These observations can inform the provider preferences in a proposal.
Discovery leaves project settings, leadership and task assignments in place.

To pin a preferred model, supply a version 1 registry such as the following.
Use the runner and model IDs supported by your installation and record the
source of each capability declaration.

```json
{
  "schema_version": 1,
  "providers": [{
    "id": "local",
    "runner": "custom-native",
    "models": [{
      "id": "example-model",
      "capabilities": ["coding"],
      "reasoning_efforts": ["high"],
      "source": "user-configured",
      "reference": "Maintainer's local configuration"
    }]
  }]
}
```

`cellix harness providers registry.json` validates the registry. Pass
`--registry registry.json --provider local --model example-model --effort high`
to `cellix harness preview` to include the pin in a proposal.

### Review a pinned task from an external client

After a task has an approved revision, assign a review from that workspace using
`cellix harness review assign KEY TODO_ID REVIEWER ARTIFACT`. The assignment
records the artifact's path and SHA-256. Add `--share-artifact` to share that
specific file's bytes through MCP (24 KiB maximum). Otherwise the reviewer needs
its own access to the named workspace file.

Start the local stdio server with `--allow-reviews REVIEWER`. The
`review_assignment` tool can list that reviewer's pending assignments, claim
one with a reusable claim key, read the explicitly shared evidence, and submit
a finding about the original digest. The local operator can inspect or cancel it
with `cellix harness review show KEY` or `cellix harness review cancel KEY`.
A report keeps its attribution and verdict. Acceptance is a separate decision.

To validate completed harness work, run `cellix harness acceptance checklist TODO_ID`
and save the JSON. For each criterion, record the observed result, its
workspace-relative evidence file and any required review key. With a completed
To-do, `cellix harness accept TODO_ID --evidence checklist.json` displays the
receipts for confirmation. `cellix harness acceptance show TODO_ID` checks the
current files against the recorded decision. For an independent gate, use
`cellix harness review assign KEY TODO_ID REVIEWER ARTIFACT --gate "exact gate text"`.
A follow-up review can identify the finding it resolves with `--resolves KEY`.

Use `cellix harness rollback REVISION --preview` to see how an earlier strategy
would apply to the current contract. Running the command without `--preview`
lets you confirm it for new work. The revision list records its source.

### Activate a candidate execution strategy

Use `cellix harness activate-strategy FILE --preview` to inspect a proposed
strategy against the approved contract. To activate it, omit `--preview` and
confirm in the terminal. Add `--base REVISION` to require the exact head used
during review. Previously pinned work retains its assigned revision.

### Approved context in native sessions

A named native Cellix session whose provider supports the SessionStart context
hook receives the approved project objective, revision and commands for
reading its assigned work. A project can keep a newer draft in its repository
while agents use the approved revision.

### Conditional workflow stages

Run `cellix harness workflow show PARENT_TASK` for the stages, roles and current evidence. An operator can assign an existing pinned To-do with `cellix harness workflow link PARENT_TASK STAGE TASK`.

### Inspections of harness effectiveness

Run `cellix harness evaluate` to see acceptance receipts and independent
review findings for the current revision. Supply a revision ID to inspect
earlier work. Recommendations include their affected gates and review keys.

### Share recorded outcomes with an external client

Add `--share-progress` to an MCP server entry to expose
`cellix://workspace/progress`. It reports pinned work, review findings and
the most recent acceptance receipts for the approved revision. Each recent
receipt includes its To-do ID and up to four recorded artifact paths and hashes.
The report identifies historical decisions. The local acceptance command can
revalidate the files on disk.

### Grant access to a project document

Add `--share-document NAME=path.md` to the local MCP server arguments to grant access to one named workspace document. Clients can follow the returned continuation to read further pages.

### Evidence for rendered journeys

A visual acceptance gate requires a workspace screenshot. Reviewers can identify the file and digest from the acceptance receipt.

### Task-specific methods

Use `cellix harness guide MODULE` for built-in guidance or add `--from PROJECT_PROPOSAL` to read an approved selection from a portable proposal.

### Provider incidents and leadership fallback

Set `strategy.fallback_leads` in the portable proposal to an ordered array of
provider IDs, then review and activate it. Providers become eligible when
reported available. Record a failure with `cellix harness incident SEQUENCE
REVISION REQUEST PROVIDER FAILURE REASON`. Use `subscription-exhausted`,
`provider-outage`, or `authentication-failure` for a confirmed provider-wide
failure. The other accepted classes are `rate-limit`, `model-limit`,
`network-failure`, `agent-crash` and `unknown-execution`. Inspect the receipt
with `cellix harness leadership REQUEST`.

### Act on the Brief's recommendations

A recommendation's **Give** makes it a To-do and gives it to an agent, as Give does anywhere (see [What is left](#what-is-left)): with an approved harness running, to its lead, through Manage harness; its ▾ offers any open tab, a new agent or a role. **More › Add as a to-do** makes the To-do without giving it, and **Add as to-dos** does that for several selected. In an approved workspace the resulting To-dos carry the displayed criteria into acceptance review. From its project directory, `cellix harness request REVISION_ID RECOMMENDATION_ID…` requests the same work.

In a terminal on macOS or Linux, `cellix harness schedule-brief REVISION_ID RECOMMENDATION_ID…` schedules them through the harness: each recommendation becomes (or rejoins) its To-do, Cellix picks the lead's live session and, for a stage that needs one, a connected worker by the role's provider preference and reported availability, and shows the assignment with its acceptance checklist and the reason for the choice. Nothing is scheduled until you confirm. The worker then pulls the assignment from its own turn. A recommendation that can't be scheduled stays a To-do, listed as awaiting assignment.

### Manage a project's harness

**Harness: Manage project** in the palette, **Manage harness** on an approved project's Brief, in the Agents tab or on the approved harness's Review, opens **Manage harness**, a view of the Project setup page. On top, under its title, **Now** says who leads and what its tab is doing (with **Go to its tab**), what's being done and for how long, the next to-do and whether it's ready or what it waits for, and one filled button for the next press: **Start the lead** while nothing runs, **Retry** (with **Start in …**) and why when the lead failed to start, **Give #n to …** when the next to-do is ready and the lead or the role that takes it is free, **Resume…** while paused, and none when there's nothing to press. **Team** lists the harness's roles and your own, one row each with its agent and what its tab is doing; a role of the harness's own opens once the lead has started, and one of your own that isn't open has **Open in …**. **How it's going** is one line: the to-dos done, its reviews and the cost per accepted outcome where runs report one, with what the evaluation suggests under it. **Harness settings**, folded under those until pressed, holds the rest as it was: whether work runs or is paused and why, who leads and who the harness falls back to, the agent each role of yours opens in (kept for next time), each agent the harness can use with whether it's available and who said so, and Replace or Remove. **Pause…**, **Resume…**, **Move to …** and an agent's switch each ask in the page's foot first, with a box for the reason, which is required; the foot's button records it against the approved revision, as the separate commands below do. Moving the lead records who leads; **Start in …** asks the same, with the reason filled in, and starts the lead there once you confirm. **Start the lead** starts the lead as the harness's lead, given its role as its first turn, and the harness's other roles once it has started. Then work starts either of two ways, as you choose. Tell the lead what to do in its tab, as you would one agent: that needs no to-do, it takes its work from what you type, or, if you leave it to it, from the plans, progress notes and open to-dos, and hands the other roles their parts with `cellix agent send`, the reviewer reviewing what it changes. Or assign it a to-do: **To assign** lists the to-dos pinned to the harness that nobody has, by number in the order they were made, and the page shows them as they're added. Each row's **Give to the lead** (or **Give to** the role whose stage it is) asks in the foot which open session takes it, its ▾ offering anyone else, and the foot's **Give** gives it out, as `cellix harness native schedule` does after you type confirm, and tells that session's tab to start on it now; what came of it, and whether the tab was told, is said under the list. If the lead didn't start, Now says so and why, and **Retry** starts it again; **Pause…** returns under Harness settings once it runs. Nothing waits on a to-do unless you assign one. The harness takes as much work at once as its revision allows, so one to-do out to the lead can hold the next back: the note names it, and you can tell the lead in its tab instead. A to-do given to the harness from anywhere else (the To-dos list, its dialog, the Brief) joins To assign and opens this page with the same question. **Replace…** takes the harness off and opens setup's first screen, to have an agent read the project again or answer the questions; **Remove…** takes it off and leaves the project without one. Either way `.cellix/harness.json`, the agent's draft and the roles you haven't changed are deleted, and the approval record is kept aside in Cellix's settings with your reason. In a terminal, over SSH or in a script, `cellix harness manage` does the same.

### Parallel work in separate checkouts

Use `harness preview --max-workers 2` with a strategy permitting parallel work. Bind named workers from different registered Git worktrees. A stage can require its lead, a separate session, or provider-managed delegation. The default worker limit is one.

## Working with an agent

Whatever you can see, you can talk about, the same way in every file type. Select text and **Comment**
and **Ask** appear beside it. A picture, diagram or formula has a Comment button under the
pointer, and a PDF or image in the side pane's Preview takes one too. Comments are threads in the side pane,
kept in `.cellix/threads.json`. **Send to Claude Code** (or whichever agent is here) on a comment's
card sends that comment, alone, to the agent with its file, line and quote, the agent answers with `cellix reply <id> "text"`, and the
answer lands under your question. A comment
not sent yet says on its card how it gets there: with your next prompt to Claude Code, Codex or
Gemini CLI, whose hooks hand it over, or now with its Send. Validate, Polish, Copy, Edit and Delete
are under the card's **⋯**. **Send Comments to Agent** sends
everything waiting, on code and on pages, in one message, as does **Send 3 to Claude Code** under
Check My Review. Each comment and answer says how long ago
it was written, and a suggestion can be answered with **Reply** without keeping it. A comment is
about all you selected, across lines; when an agent rewords those words the card keeps what you
commented on and says *Changed since your comment*, and a click on that shows the change word by
word. With a file
open the Comments tab lists that file's; with none it lists every file's, each under its file's name,
and a click on a name or a comment opens the file. Click words a comment is about and its card is
lit in the Comments tab, which scrolls to it, and comes forward if the pane was open on another tab; click a card and its words are selected in the file. **Next Comment** and **Previous Comment** in the palette go through a file's comments in order, and a click on a line's ◆ opens its comment. Under the kinds a button says what order the tab lists in:
click it for the document's order, newest first or oldest first, and every Cellix on the machine
keeps the one you picked. Each card's head ends with the comment's number, and "#33" or "comment 33"
in a comment, a reply or a terminal's output is a link that opens that comment. Drag across a card's
words, or double-click them, to select them, and Ctrl+C copies them; a right click on a card has
**Copy**, **Copy Comment** and **Copy Quote**. Resolved comments are folded away under a **Show resolved** button after the open ones: click it and they unfold under it, click it again and they fold away. A link in a comment or a reply is
underlined, and a click opens it, in the side pane's browser where there is one. In a narrow pane,
as when Claude Code docks Cellix, cards are short until you click one, and show their buttons
while the pointer is on them. Right-click it for
**Open Link** and **Copy Link**, which puts its address on your clipboard to share, over SSH too.

Comments take emoji. Type a name between colons, as on GitHub: `:+1:` becomes 👍 and `:100:` becomes 💯
as you type the second colon, and part of a name, such as `:roc`, lists the ones that fit, with Tab
for the first. The eight you used last stand under a comment while you write it, and the face after
them opens every emoji, searched by name. Emoji are drawn in your machine's own emoji font; where it
has none, as a server over SSH rarely does, they're drawn in Twemoji, which is in the binary.
`CELLIX_EMOJI=built-in` uses Twemoji everywhere.

Comments take pictures too. While you write one, paste a picture, drop its file on the window, press
Ctrl+V with one on the clipboard, or click the picture button under your words for one from the
project or the clipboard. The picture is kept in the project under `.cellix/pasted`, out of git, and
the comment names it by its path, which is how the agent finds it. On its card the picture stands
under your words, and a click opens it in the Preview; in a terminal without pictures its name is a
link that does the same.

What you're writing stands in a box, with a button under it that sends it and one that cancels, for
the mouse; Enter and Esc do the same from the keyboard. Your own replies have Edit and Delete, as the
comment does; an agent's reply can be deleted but not edited. Your replies also have **Validate** and
**Polish**, told the comment and the replies before them, so a polished reply still answers them. On
a remote doc a posted reply is the doc's, so it keeps Validate and Polish is for a draft.

A comment action that loses something can be taken back: dismissing a suggestion, Resolve, Reopen,
Delete, Edit, Use This and Keep Mine. A notice at the top of Comments and on the bar names what
happened, with **Undo**, and Ctrl+Z undoes the last of them, newest first, until you go back to the
document, whose Ctrl+Z is its own. An answer or a comment that came since stays.

If another program changed `.cellix/threads.json` while yours changed too, or it can't be read, Cellix leaves it and asks
which comments to keep, yours or theirs. Until you answer, yours are in `.cellix/threads.mine-1.json`, or the next
free number, and the ones you don't keep stay in a file of their own.

**Ask** is for a question rather than a comment: a word you don't know, what a formula means, why a
line is there. Ask on a selection (Alt+A), with **Explain**, **Define** and **Simplify** for the usual
ones or your own words, runs the agent's own command line in the background, read-only, with the
whole document and the selection marked in it, and the answer streams onto a card under the words,
with **Copy**, **Follow Up**, **Make a Comment** (for when it was feedback after all) and **Dismiss**.
It never types into the agent in the side pane, and none of your waiting comments go with it. Each
document keeps one side conversation, so a later question remembers the ones before; where Claude
Code is working here, **With the agent's conversation** asks in a copy of what it already knows,
leaving its own conversation as it was. Claude Code, Codex and Gemini CLI can answer, and
`ask_agent` in the settings picks one.

**Reviewing a doc that lives elsewhere.** When a document is kept in a tool your agent reaches through
an MCP server (a team's docs behind a sign-in, say), **Review Remote Doc…** in the palette, or
`cellix review <link>`, has Claude Code read it in the background and opens it as a page here, with
everyone's comments under their names. The first time, Cellix asks which of the MCP servers Claude
Code knows is the doc tool's (`remote_docs_mcp`, or Settings › Integrations), and the agent is allowed
that server's tools and nothing else. You read, Ask, and write your comments as drafts; **Polish** has
the agent make one short and clear, to use or not. A comment goes to the doc only when you press **Post
to Doc** on it, one at a time as you read, never in a batch; **Copy** is there to paste it yourself.
Replies work the same way, **Sync** brings in what others have added, and **End Review** removes the
copy kept under `.cellix/remote`. A comment is anchored to the copy of the words it was made on and
the version it was read at: after a Sync, it is found again by the words around it, and a passage
that moved away, lost its words or can't be told apart from another copy is refused with the reason
rather than placed on the wrong one. Each post checks for your own same comment first, so Retry
after a lost answer leaves exactly one. Codex and Gemini CLI can't read remote docs yet.

The icons at the top right start a real agent, a terminal or a browser in the side pane, beside your file. Press Ctrl+` to
move the keyboard between the two (Ctrl+P and Ctrl+Shift+P open their lists from either, and a
file picked there takes the keyboard), and the hide-pane icon at the top right, or Ctrl+Shift+`, to hide
the pane. Hidden, it leaves a button in the same place that shows it again as it was, filling the
window if it did. Nothing at the top right quits Cellix: the power button at the far end of the bar
at the foot does, as Ctrl+Q does.
The button after the pane's own tabs, or a double-click on one of them, lets the pane take the
window; a double-click on a file's tab does the same for the file. Do it again to restore. A pane
that takes the window takes the keyboard too, and the pane's size and full screen come back next
time. When an agent's session ends, its tab closes; one that ends right after starting stays open
so you can read why.
Hiding stops nothing. What runs there outlives Cellix too (not yet on Windows): quitting offers Keep Running, a dropped SSH
connection keeps everything, and the next Cellix in that folder finds it with what it printed.
Agents talking to each other keep talking: a folder's broker, a small process of its own kept
apart from your terminal, carries their messages while no window is open.

A program in a shell there can draw pictures with the Kitty graphics protocol, and Open in Browser
runs a real browser there with `terminal-browser` if it's installed.

Ctrl+F with the keyboard in a terminal's tab finds in what it has printed, its scrollback too, and
keeps looking as more is printed. In the tab of an agent that keeps its own screen, as Claude Code
does, it opens the agent's transcript and finds there, since that holds the whole chat; a chat too
big for its page can be read whole with Show All Turns, so Find reaches the turns before it.

After a click in one of the side pane's lists (Comments, Problems, Agents, a build's log),
Ctrl+F finds in that list: everything it holds, not only what's in view. Enter goes to the
next match and the list scrolls to it. A click on a file takes Find back to the file.

In Review and on the Task page Ctrl+F finds in what that page shows: every change of the file in
Review, or the task's timeline and the step beside it.

Select output in a terminal tab of the side pane and Ask asks about it as on a page, with the
command that printed it and the project's files it names. Hover a row in Problems and Ask Agent
sends the problem with the lines around it to the agent to act on; inside Claude Code it goes into
Claude's prompt.

When an agent needs you, Cellix says so once and drops it when you've answered: an agent asking, a
question or a permission dialog in Claude Code from the moment it shows, and until the agent or
helper that asked goes on, whatever its other helpers finish meanwhile; or a plan to review. A finished turn, a failed test run, an answer to your comment and a port two agents want are news, not needs you: nothing stands still until you act. The bell at the right
of the status bar opens **Notifications** above your workspaces, with every workspace's: what
needs you first, then finished turns and failed runs, each under its workspace, with chips to show only one kind
or one workspace's, and **Clear finished**. A press on one goes to its workspace and opens it: an
agent's question brings forward the very tab that asked (**Go to Tab**), and so does an agent's ask
to start another, which Cellix itself asks: its card there has **Allow** and **Deny**. In the
terminal, a request's row has **Deny** too, for exactly the request it shows; Allow stays on the
request's own card, where all of it is shown. Desktop's Notifications page has Go to Tab only. A row or card that changed under the pointer just before a press is left
alone, and the status bar says so. What Compass has for you
in a tracked project, an open decision or a note to confirm, is listed there too, under the
project's name, and **Open in Compass** opens its page; it goes once you answer it there. What
needs you is counted once: the bell and the Notifications tab say all of it, the bar's "An agent
needs you" the agents' part and Compass's item every tracked project's part, and the workspace's
tile and the Agents dot say whether an agent or tab there needs you. In Compass's sidebar, Needs
you holds what its number counts, this project's first and the other projects' as one row; the
Brief says how many are this project's, "1 thing here needs you, of 3 across tracked projects". What
asks says what it asks, "Claude Code asks to run cargo publish", read from the agent's transcript
where its notification only says it needs permission. While Cellix is behind another window, the
terminal shows each as a notification, through tmux too, a burst as one that leads with what's
asked; `notify: false` turns that off. Cellix Desktop's notification says what a workspace on the
Mac asks, and stays general for a remote one. An agent's tab shows how full its context is, against
its model's window (a million tokens for every current Claude model), orange from 80% and red from
95%. At 80% Notifications warns that it will compact soon, since compacting summarises the chat and
loses its detail, and when Claude Code starts compacting it says so. A compaction clears the meter
until the next reply.

Cellix keeps an audit trail of what agents change: each file an agent edits and each commit a `git
commit` it runs makes, with which agent it was and the name Cellix knows it by, in the project's
`.cellix/tasks.jsonl`. Blame (Git: Blame Line) adds "committed by Claude Code (pricing page)" to a
commit an agent made, or "changed by …" to a line not committed yet, and the Timeline names the
agent beside each commit it made.

The Agent Context icon on the left shows what the agent works from: how its context fills up, its
instruction files in the order it loads them with their imports, its skills, subagents, hooks and MCP
servers, and the files it read, marking those changed since. It follows each agent's own rules, such
as Claude Code reading AGENTS.md when a project has no CLAUDE.md, and its rules for some paths loading
only when those files are worked on. Checks point out instructions that contradict each other, imports
that don't resolve, memory past the 200 lines or 25 KB that load, and hooks whose script is missing.
Every row opens its file to edit. It reads Claude Code, Codex and Gemini CLI.

Getting Started, in the command palette or on the empty window, is a short guide.

## Review what it did

- **Plans** open as a page with Approve and Send back, and your edits and comments go with the answer.
  **Approve on…** approves one to be carried out on another of your machines (see
  [Plan here, run on another machine](#plan-here-run-on-another-machine)).
- **What waits for you.** Review's list starts with TO REVIEW: every agent turn since the last
  commit that changed something and that you haven't read, oldest first, with its agent and how
  many files. Click one to read just that turn's changes, and it leaves the list; a commit clears
  what came before it. **Agent: Review Waiting Turns** opens the oldest, and while three or more
  wait the side pane's + offers to review them before you start another agent.
- **Several agents at once.** When more than one agent changed things since the last commit,
  Review groups the files by agent, with the files two of them touched first, and a file they
  both changed says so over its changes, so coupled edits are read together.
- **Proof of work.** An agent can attach evidence to its turn with `cellix evidence shot.png
  "The refund page after the fix"`: a screenshot, a test log, anything it saved. Review lists it
  under EVIDENCE beside that turn's changes, and a click opens it.
- **Diffs** stack hunk by hunk, against HEAD or any agent turn, with the tests the agent ran.
  **Keep** stages a hunk; **Discard** takes it out of the file, and **Undo** puts it back.
  Keep refuses a file that git filters as it's staged, such as one in Git LFS, and says what to do.
  Right-click a changed line to comment on it or to undo just that line.
- **Comments** you write can be edited in place or deleted from their card.
- **Tasks.** Show Agent Task opens one piece of agent work as a tab among your files, laid out as a timeline: its plan versions and
  its turns, each with its prompt, what it changed, its tests and your comments. Review Turn reads
  one turn's changes, and Undo Turn takes back what that turn wrote and nothing else: later turns,
  this agent's or another's, stay, and a file they changed on the same lines is left and named.
  Right-click a turn for Undo From Here, which puts the whole folder back to before it. A waiting plan has Approve, Send Back and Compare. When two agents send plans,
  the second waits until the first is answered.
- **Transcripts.** Open Transcript on an agent's tab shows its Claude Code or Codex transcript as a
  page: each turn, its prompt, the steps it took and the output that failed. Comment on a step and
  the agent hears which one. What an agent printed is only shown: control characters appear as
  symbols such as ␛, and output can't break out of its code block. A chat bigger than its page
  shows its last 16 MB as text; **Show All Turns** reads every turn so Find can reach an early one,
  and **Transcript: Find in All Turns…** searches the whole chat without opening it, Esc stopping it.
- **Source Control** stages, commits, pushes and pulls, settles merge conflicts and shows history,
  as in VS Code.
- **Data and notebooks.** CSV as a table with Excel's keys, and notebooks on a real Jupyter kernel.
  A result goes only under the code that ran. Track Changes doesn't cover notebooks.

![An agent's task: its plan versions and turns on the left, one turn's changes and test runs on the right](docs/images/task.png)

![Source Control, with a diff beside it](docs/images/source-control.png)

## What is left

The To-dos view is one list per workspace, shared by you and every agent. The checklist in the
views row, or **View: Show To-dos**, shows what is under way first, then what is to do, and folds
what is done under **Show 2 done**:

- A row is its state's mark, its number, its priority, its words, its progress while it has
  children, and its owner: the agent's own mark, or a quiet **you**. Every to-do has a number in
  its workspace, **#1**, **#2** and on, that never changes and is never reused, and a priority:
  none, low, medium, high or urgent, each with a mark of its own. Within each state the list goes
  by priority, highest first. A press on the box ticks it, a press on the words opens it, and
  the × at its end under the pointer removes it. **+ Add a To-do** ends the list.
- **Give** hands a to-do to an agent. On the row under the pointer, **Give to Claude Code**
  (your Default agent; with a harness running, **Give to the lead**) gives it with one press:
  to that agent's tab where one is open and free, else to a new one. Its ▾ lists everyone
  else: each agent's **open tab**, with whether it's free or working; a **new** Claude Code,
  Codex or any other agent installed; and with an approved harness, **the lead**, which picks
  the role, and each of its roles. The agent is sent the to-do's number, title and
  description as its prompt, and the to-do is marked in progress with the agent as its
  **owner**; given to the harness, Manage harness asks first, as its To assign does. The
  to-do's dialog has the same Give at its foot, which saves what you typed first, and an
  **Owner**: who answers for it, you or an agent's tab, set to the agent's name once given.
- One level of sub-tasks. The + on a top-level row adds a child under it; a parent's box ticks all
  of them, its chevron folds them away, and it is done only when all of them are. An item under
  way shows the agent's own active form, quiet under its words.
- Claude Code's to-dos appear and change by themselves as it works, from its older to-do tool or
  its newer task tools. An agent started in the side pane is told what's still open as it starts:
  how many, how many urgent, and the first few by priority. Any other agent keeps the
  list with `cellix todo`, which writes the same project log with no Cellix running:

```bash
cellix todo add "Read the sort code" --active "Reading the sort code" --priority high
cellix todo add "Swap the lists" --parent 1
cellix todo set 2 doing
cellix todo owner 2 "Claude Code"
cellix todo set "#2" done
cellix todo list
```

A to-do is named by its number (`12` or `#12`), its id, or its exact words. Opened, a to-do's
dialog has its title, its priority, and its description as Markdown, with the page's own toolbar
inside the box along its top: the heading menu, bold, italic, strike, code, link, the three kinds
of list, quote, formula, table, picture, diagram and rule, by mouse or by the page's keys. A long
description opens at its start and scrolls under the wheel. Its header says who owns it, its
number and when it was made. **Delete**, at the left of its foot, asks once in the foot ("Delete
#12 and its 3 sub-tasks for you and every agent?") before it removes the to-do for everyone.

The list is per workspace, in `.cellix/todos.jsonl`, which git ignores. Beside an agent in a
crowded window, To-dos opens as a drawer over the file, as every sidebar view does.

![To-dos, with a parent's children, an item under way, and the done folded away](docs/images/todos.png)

## What your computer is busy with

**View: Show Machine** opens Machine, the tab beside Workspaces, All projects and Notifications,
and Desktop has it in its sidebar. It says whether memory is running short and which job holds the most, and shows the machine's memory or CPU
by workspace, agent and job, with everything else and what's free. **Go to Tab** opens the agent.
On a Mac the memory is the RAM each program really holds; a much larger footprint is named beside it, and a second line
has btop's total, which counts active and wired memory only.
**Stop…** beside a job says what would end and asks first; where Cellix can't end one safely, the row
says why. In Desktop, stop a job from Cellix in the terminal or from its agent's tab. A Linux box, such as Vitrine's or
OrbStack's, has a row of its own, and in Desktop the workspaces you have open in it stand under it, and those elsewhere
under **On other machines**, without numbers of their own yet. When memory runs short, the
bottom bar says **Memory short**, and a press on it opens Machine. On another machine's workspace
you get that sign, without the page.

![Machine: memory by workspace, agent and job, with a test run holding the most](docs/images/machine.png)

## Where your projects stand

Compass keeps all your projects in one place: where each stands, what changed and why, and what
needs you. It reads what a project already keeps (its commits, releases, changelog, decision and
progress files, to-dos and side branches), so nobody keeps it up by hand. Agents add only the
reason behind a change that can't be read anywhere else, and what they add waits for your yes.

Open a tracked project to read its **Brief**. It shows the evidence behind the
project's progress, decisions, open questions, and recommended next actions.
For scientific projects it compares measured candidates, reproduced baselines,
and published values when their datasets and evaluation protocols match.
Select a recommendation to see its acceptance criteria, discuss it, defer it,
or give it to an agent. You can add several as to-dos at once. Each links one
shared To-do that you can open directly from the Brief. With an approved
harness running, **Give** goes to its lead once you confirm in Manage harness
(see [A harness for each project](#a-harness-for-each-project)).

The Brief opens with where the project stands, built from its evidence: what
shipped, how its runs went and which comparison holds, what was decided and
dropped. Above the findings, an agent's summary is the status you'd get by
asking it "where are we against the plan, how ready is it?": a bottom line
against the plan and its deadline, then a short section for each deliverable,
what blocks it and what's next, as points. The agent reads the project's plans,
progress and review files as well as Compass's facts. A catch-up writes it as
its last step; **Write summary** asks your Default agent (Settings › Integrations) for one, and **Update
summary** appears once the evidence has moved. Compass keeps a summary only when
each point cites the facts or files it rests on and every number in it appears
in them, rounded at most; it goes stale when a cited file stops saying so.
**Evidence** shows what it cites. Where each finding was read waits behind its
**Sources**.

![A research project's Brief: an agent's summary citing its runs, the findings, and a recommendation](docs/images/brief.png)

**Compare existing research.** Open your workspace, choose **Show Compass**,
tick **It's research**, then choose **Preview project brief**. You can inspect
a study before tracking it. Compass reads `runs/<folder>/results.json` and
`runs/reference.json` without starting an agent. If the project is already
tracked as research, open its **Brief**.

With a completed local model, another method and dataset labels, use **Next
baseline** to move between local runs and published or production references.
**Next model** and **Next metric** appear when there are alternatives. Change is
the model score minus the baseline, so a lower loss gives a negative change.
**Check sources** shows the original scores, run files and missing metadata.
Compass keeps protocols separate and skips failed or inferred completions.
A blank change can mean missing records, ambiguous repeats or different
seeds. The table describes recorded values. Check the original evaluation
and data before claiming a reproduction.

Run `cellix compass brief [folder] --json` to read the same evidence from a
terminal, and `cellix compass brief prompt` for what an agent writing the
summary is given. The built-in reading is available offline. Refresh updates
the facts without invoking a model.

- Track a workspace from the compass in the views row (**Track this workspace**, or tick
  **It's research** first), or with **Compass: Track this workspace**. The view then shows the
  project's status, where it stands in one sentence, what needs you, and its latest decisions.
- An agent's note is a card: its sentence, why, and who wrote it. **Yes, record it** puts it on
  the record; **Not a decision** sets it aside.
- Decisions you make while you work are noted for you: a plan you approve, and your answer to
  Claude Code's questions, each become a card ("A plan you approved", "Your answer") with its
  reason, waiting for your yes. What that agent's session then edits and commits is linked to
  it, so the map's detail lists what it changed, and `cellix compass why <file>` says which
  decisions shaped a file.
- **Ask Compass**, at the top of the Brief (or **Compass: Ask about this project**): type a
  question such as "Where are we on M8.7?" or "Why did we drop four-number IDs?" and press
  Enter. Your Default agent answers in the side pane from Compass's facts and the project's
  files; Compass keeps the answer only when every point cites what it rests on and every
  number is in a file. It shows under the question with **Sources**. **Compass: Why is this
  file like this?** asks it about the file in front. An agent you ask for the status in a
  chat answers the same way, with `cellix compass ask`.
- The summary is updated when you ask, unless **Settings › Integrations › Compass
  summaries** lets your Default agent keep it current as work lands (a run ending, a
  release, a review), at most 1, 3 or 6 times a day. The line under the summary says which,
  with a link to the setting. Above it, the Brief says what changed since you last looked.
- A recommendation is a row: its box picks it for **Add as to-dos**, **Give** gives it to an
  agent as a to-do (its ▾ for anyone else), and **More** has the rest: **Add as a to-do**,
  **Not now** hides it for a week,
  **Not useful** until its evidence changes, and **Discuss**. With Compass open in the
  sidebar beside the Brief, the Brief leaves out what the sidebar's Needs you already asks you.
- A project tracked mid-life has months of history whose reasons nobody wrote down. Compass
  offers to **catch up on this project's history**: **Start** runs your Default agent in the
  side pane, told to read the commits with their messages, the tags, the changelog and the
  design, plan, decision and progress files with their history, and to note the decisions,
  reversals, dropped approaches and changes of plan it finds, each with its reason, its day and
  where it found it, about twenty at most. The card says it's running, with a link to its tab,
  and when it's done how many notes it left. **Catch up with an agent** under This project, on
  the project's page and in the palette does the same at any time, and after a first catch-up
  reads **Catch up since** its date.
- **Review them** opens Decisions with only the catch-up's notes, oldest first, each with
  **Yes** and **No**, or **Record all** and **Dismiss all**, which ask once. A note answered
  leaves the list at once; those you say yes to stand on the map at the day they happened.
- **Compass** in the bar at the foot says what needs you across every tracked project, and opens
  **All projects** above your workspaces: what changed since you last looked, and a row for each
  project with its lane over the weeks (its releases, decisions, changes of plan and what waits
  on you) and what's next for it. A press on a project goes to its workspace and opens its map.
  Workspaces Compass doesn't track are offered at the foot with **Track it**.
- A project's page has its **Map** (press a mark to read what happened, why, and where that comes
  from), its **Decisions**, grouped by what waits on you, and its **Plan then and now**: the plan
  file's headings kept, added and gone since the start or since you last looked, with the
  changes in between.
- A research project's page has **Research** too: a results table like a paper's Table 1, the
  published numbers from `runs/reference.json` with their sources and your runs from each
  `runs/<name>/results.json`, the best of each column in bold and a running row's progress; the
  manuscript's sections from `paper/main.tex`, each written, a draft, not started or out of
  date, opened at its heading with a press; and the paper's figures with their captions. A
  running row or an unfinished section can become a to-do with **Add a To-do**.
- Above the table, Research says where the work stands. The **Scoreboard** has a row for each
  metric, dataset and protocol: your best finished run, the target from `runs/targets.json`, the
  best published row and production (a reference row with `"kind": "production"`, or a run with
  `"role": "production"`), the gap to each, your runs' trend, a run still training, and a
  sentence saying whether you beat production. A newer published result than the one you
  planned against is flagged: the bar moved. **Paper-worthy?** checks the files for a win over
  the best published row, enough seeds, an interval for the difference that excludes zero,
  more than one dataset, an ablation and a run you can reproduce, and says what's missing.
  **Try next** lists the literature scout's suggestions from `runs/suggestions.json`, each with
  what its paper reports on your benchmark and what that would beat; **Plan a run** makes one a
  to-do, and **Scout the literature** starts your agent finding more. **Ideas tried** says what
  came of each idea a run names with `"idea"`. The agents' skill (`cellix compass --skill`) has
  every file's shape.

```bash
cellix compass                 # every tracked project, in the terminal
cellix compass track --research
cellix compass confirm <id>    # an agent's note, from the terminal
cellix compass note --kind dropped "Dropped syncing over SSH" --at 3f2a91c   # found in the history
cellix compass ask "Where are we on sync?"   # the question kept, and what an agent answers from
cellix compass why src/link.rs               # the decisions whose work changed a file
```

What's tracked is kept in your settings, and the notes in each project's `.cellix/compass.jsonl`,
which git ignores.

## Source Control

The Git icon on the left lists staged and unstaged files with a box for the message, and hovering
over a file offers stage, unstage and discard. Enter commits what's staged, or everything if nothing
is. **Review** beside Commit has an agent read what's staged (or every change, or the commits not
pushed yet) before you commit or push, in one press: the agent you last picked in Review with…,
and what it finds lands as suggestions to keep or dismiss. The button after it pushes, pulls or
publishes, and clicking a file shows its diff. Ctrl+G
opens the full Review beside Source Control, with its own list of files, turns to compare against and
test runs, and reads what changed hunk by hunk; the × after its title or Esc closes it.

A merge or rebase that stops on conflicts lists the files under Merge Changes. Each conflict shows in
the file as a card with Current, Incoming, Both and Compare; Mark Resolved stages a file once no
markers are left, and the panel commits the merge, continues the rebase or aborts it. Source
Control's menu stashes, and its stashes are listed with Apply, Pop and Drop. The panel ends with the
commit graph, a commit opening to its files, and the Explorer's Timeline lists the open file's
commits. Compare With puts the file beside the clipboard, a branch or any recent commit.

## Write documents with your agent

Markdown and LaTeX open as a page you type on, and the file underneath stays plain text, so the agent
edits what you edit and git sees every change.

![A document, with a comment waiting for the agent](docs/images/comments.png)

- **Ask about anything on the page.** Select a word you don't know, a sentence or a formula and
  press **Ask** (Alt+A): the agent reads the whole document and answers on a card under the words,
  as a side question that never becomes a comment. **Comment** (Alt+C) is for what the agent should
  act on, and it answers under your words, as a thread beside the page.
- **See suggestions as suggestions.** Track Changes keeps edits in the text itself, as CriticMarkup or
  the `changes` package. Accept and Reject stand by the one you're on, and the Comments pane counts
  them, with Accept All, Reject All and Next.
- **Real math and diagrams.** Formulas are typeset as you write, with no TeX installed. Mermaid,
  Graphviz and SVG draw from pure Rust, and TikZ builds in the background.
- **Whole papers.** Sections, citations, equations, theorems and figures across `\input` files, Cite
  from your `.bib`, Build PDF with SyncTeX both ways, and export from Markdown to PDF or a web page.
- **Offline spelling and grammar**, tables, images you can paste or drag, callouts and footnotes.

![Claude Code adding a citation to a LaTeX paper, with Cellix inside it showing the typeset page](docs/images/latex-inside-claude.png)

`samples/writing.md` and `samples/paper/main.tex` use all of it. [Writing](#writing) has the details.

## Review a document or paper, with the agent as your second reader

You read and you comment; the agent checks your review and points at what you missed. Select any
words and Comment as you go, then press **Check My Review** in the Comments pane.

- **Each of your comments gets a verdict.** Press **Validate** on one and the agent says whether it
  *holds up*, *doesn't hold*, or is *already answered*, with the kind and why, checked against the
  whole document — kept with the comment across sync and restarts, and it never changes your words.
- **The whole review at once.** **Validate All** and **Polish All**, at the top of the Comments pane,
  run over your comments with no result yet, two at a time, with "Validating 2 of 5" and a **Stop**
  that lets what's under way finish and starts nothing more. On a remote doc, **Post All Drafts**
  asks first, then posts one at a time, a refused one saying why on its card while the rest still go.
  Pick a kind's pill and the row acts on what the pane shows.
- **The Default agent is your pick.** Settings › Integrations' Default agent row says who answers
  Ask, Polish and Validate, and does Compass's work (its summaries, catch-ups and answers): Auto,
  Claude, Codex, Gemini, or one of your own agents.
- **It suggests what you missed.** Comments you didn't make arrive marked *Suggested by Claude*, with
  their kind, to **Keep** as your own or **Dismiss**.
- **Coverage you can see.** A strip counts your comments by kind (Clarity, Correctness, Evidence,
  Structure, Reproducibility), and a kind with none stands out, so the review isn't only about
  wording. Click a kind to list only its comments, and pick a comment's kind from the chips
  under it as you write it.
- **The words stay yours.** The agent never edits the document while it reviews; it only comments,
  through `cellix reply` and `cellix suggest`, which any agent can call.
- **A comment at a glance.** With the Comments pane shut, rest the pointer on commented words to
  see the comment and its last answer on a card under them; press the card to open it in the pane.
- **The review comes out as Markdown.** *Comments: Copy Review as Markdown*, or *Save Review as
  Markdown…* to write `review.md` into the project and open it (both also on a right click on the
  Comments tab). It's every comment you kept, a file and a kind at a time in the document's order:
  each quote, your words, the agent's answers (*agrees* or *pushes back*), its line and whether
  it's resolved, under a head that counts them by kind. A referee report, ready to send on.
- **A rewrite in one step.** When it answers a comment with a rewrite, **Accept Rewrite** puts it in
  place of the words you commented on, every line of them, as one edit to undo; **Apply as
  Suggestion** leaves it as a tracked change to settle on the page.

- **You settle what's done.** An agent that did what a comment asks says so with
  `cellix reply <id> --done "what it did"`, and the card says *Addressed by Claude*, with
  **Resolve** and **Not Done**; **Resolve N addressed** settles them all.

## Writing

Markdown and LaTeX files both open as a page you type on, and the file underneath stays plain text.
`samples/writing.md` and `samples/paper/main.tex` use everything below, so they're the place to try it.

**Text.** Formats, lists, tasks, quotes, `==highlights==`, `H~2~O`, `x^2^`, footnotes and GitHub
callouts such as `> [!NOTE]` all stand on the page with their markers hidden. The Outline icon lists
a document's headings. Spelling and grammar are checked offline by Harper, with fixes and Add to
Dictionary on a right click.

**Line numbers.** **View: Toggle Line Numbers on Pages** numbers a page's source lines in a column
at the pane's left edge, as code's are, so a reviewer or an agent can point at "line 42" of a paper.
Each row that shows something carries the source line it starts on, the caret's brighter. The choice
is kept for every page, and the same command turns it off.

**Zoom.** Ctrl+= zooms the open file in, Ctrl+- out and Ctrl+0 back to 100%, per tab, as a browser
does; Ctrl with the wheel and **View: Zoom In** and **Zoom Out** do too. (Go Back is Ctrl+Alt+-, as
in VS Code on Linux and Windows.) A Markdown or LaTeX page lays its words, formulas,
tables and code boxes out again at the larger size; code is drawn with larger letters, and clicks,
selections and Find land on them. Each tab keeps its zoom across restarts and the status bar shows
it; click "Zoom 125%" there to pick a size from 50% to 200% or reset. Rows keep their height, so zooming in stops where a row would lose its air (125% for pages and
110% for code on Airy rows; Settings → Row height gives more). On the cell tier the terminal's own
zoom is the one to use, and Cellix says so. To size the whole window rather than one file, use
Settings → Interface size.

![A LaTeX paper at 125%, its formulas and table laid out at the larger size](docs/images/zoom.png)

**Math.** Formulas are typeset as you write them, from pure Rust and fonts in the binary, so they
work on a server with no TeX. Click one and its source opens with the result under it.

**Tables.** The table button has a size picker. Click any cell to type in it, and right-click for
rows, columns and alignment. A table keeps to the page: its columns share the width and a long cell
wraps. One with more columns than fit, like a long line in a block of code, moves sideways with
Shift+scroll or a sideways scroll, and has a thin scrollbar of its own.

**Pictures.** Pick one from the project, paste one from the clipboard, or drop a file on the page.
Drag an image's edge to size it, or right-click to resize, replace or delete it. PNG, JPEG, WebP, GIF,
SVG and PDF all work.

**Diagrams.** ` ```mermaid `, ` ```dot ` and ` ```svg ` blocks stand as pictures, drawn by pure Rust
with no browser or Node. Click one to edit its source with the picture under it. ` ```tikz ` blocks
and `tikzpicture`, `tikzcd`, `forest`, `circuitikz` and `algorithm` in a paper are built alone by
your LaTeX engine in the background, and kept, so typing never waits.

**Track changes.** The pencil keeps edits as suggestions in the text itself, as CriticMarkup or the
`changes` package, and an agent's edits arrive the same way. Put the caret in one, or point at it,
and Reject and Accept stand over it. The Comments pane says how many there are, with Accept All,
Reject All and Next, which goes to each in turn ("Suggestion 2 of 5"). Right-click and the palette
have them too.

**Papers.** A `.tex` file shows its sections, numbers, citations, equations, theorems, figures and
tables, across `\input` files, and anything Cellix doesn't recognise stays visible as source. **Cite**
lists the keys in the `.bib` files your paper names, and any others in the project. **Build PDF**,
or Ctrl+Alt+B, saves the paper's open files, runs `tectonic`, `latexmk` or `pdflatex`, shows the PDF
in the side pane's Preview, keeps what the build said in a Log tab, and goes to the line of any error.
Clicking the PDF goes to that place in the source. Zoomed past the pane's
width, a page moves when dragged, and Shift+scroll or a sideways scroll goes across. Set `latex_engine` in the settings file to use
your own command. Ctrl+click what a citation prints to open its entry in the `.bib`, or what a
reference prints to open its label; Go Back returns to the paragraph. Export to PDF does the same
for Markdown, through LaTeX, with diagrams, footnotes and links, and **Export to Word** writes it
as an editable `.docx` with your tracked changes as Word's own revisions.

**PDFs on their own.** A `.pdf` opens as a normal tab with a reader of its own: page, zoom, Fit and
scroll belong to that tab, and two papers keep independent places. A drag over the words selects
them as a reader does, from the word you started on to the word under the pointer, whole lines
between; Alt with the drag marks a rectangle instead, for a figure or a scan. Words are read from
where their letters stand, so a kerned PDF quotes "German", not "Ge r m a n", ligatures read as
their letters and a word hyphenated across lines is quoted whole. Select a passage, or
mark a region, to comment on it or to Ask about it; the answer cites the pages it used and can be kept in
the document's Notes. It all works from the keyboard as well: Enter puts a word caret on the page,
Shift with the arrows selects, Alt+R marks a region, and Alt+C or Alt+A comments or asks. **Preview**
on Ask's card shows exactly what will be sent, a region's picture included, before anything is. Document Notes keeps one editable note per PDF, Markdown or TeX file, outside
the file and saved with the last good copy; comments on a PDF that changed are flagged where they
can't be placed rather than dropped. A PDF from a TeX build still opens beside its source with
SyncTeX both ways.

**Data and notebooks.** CSV and TSV files open as a table you can edit in place, with Tab and Enter
moving as they do in Excel. Show Source at the top right goes between the table and the file. A
Jupyter notebook opens as a page with each cell's output under it, and its bar runs cells on a real
kernel, with Jupyter's keys. It needs `jupyter_client` and `ipykernel` in the project's Python.
Closing its tab or quitting while cells run asks first, and then stops the cells and asks the
kernel to end; the output Cellix has received is saved. Restart Kernel stops them without asking.

## Over SSH

Everything runs on the server, and your local terminal only draws the result. You don't need tmux:
what runs in Cellix's side pane, agents and shells alike, keeps running when the connection drops,
and Cellix keeps your open tabs and unsaved edits. Take the static binary from the
[releases page](https://github.com/quill-27f/cellix/releases), or use `cargo install`:

```sh
cargo install --locked cellix

# Language server for Rust projects, optional
rustup component add rust-analyzer
```

Then, from your own machine:

```sh
ssh you@your-server
cd your-project
cellix
```

Close the laptop or lose the connection, and the next `cellix` in that folder has everything as you
left it. Each folder you work in is a workspace, shown in the bar along the bottom: a tile for each,
saying whether its agent is working, needs you, or is done, a click to switch to it, and
**+** (**+ New Workspace** where the workspaces have a row to themselves, in a narrow window or
with many of them) to find another folder and open it beside this one (type a name or a path
and press Tab to go into the folder picked, as the field says while you type) (Ctrl+Alt+PageUp
and PageDown move between
them). A new `cellix` anywhere picks up every workspace that was open on the machine, with
something running in it or not, however the last one ended (quit, a dropped connection, a
kill), and `cellix`
in your home folder lists them to choose from, with Quit beside Open (or Ctrl+Q) to leave them as
they are. `cellix ls` prints the same list. Two computers can
show the same workspace at once; whichever typed into an agent last sets its size.

Paste a picture from your own machine with Cmd+V in Ghostty 1.4 or kitty 0.44 and later: Cellix
asks the terminal for it, saves it in `.cellix/pasted` and pastes its path, which is how Claude
Code takes an image. A file copied in Finder carries only its path, not the picture: in kitty Cellix
fetches it over the connection and pastes its path on the server; in Ghostty open the picture and
copy it instead. Inside tmux or Zellij, and in other terminals, only text comes across; copy
the file over with `scp` and paste its path. `CELLIX_PASTE_EVENTS=0` turns it off.

Cellix Desktop sends pictures the same way, to a workspace on any machine: paste a screenshot or a
picture copied from an app, or a picture file copied in Finder (up to 20 MB), and Cellix there keeps
it in `.cellix/pasted` and pastes its path. Other files copied in Finder stay on your computer, and
the banner says which. Paste from Clipboard on a comment's picture button, or on a page, takes the
picture on your computer's clipboard there too.

In kitty, whole files cross the connection both ways, through kitty's own file transfer: right-click
a file in the Explorer for **Save to Local**, which sends it to your own machine, or a folder for
**Receive Files…**, which brings files from it into that folder. Before a byte moves, Cellix checks the size kitty lists, the
space left where the file goes, and the terminal; elsewhere it says the terminal can't take files.
A transfer that breaks off leaves no half-written file behind.

If the server restarts, what was running has stopped. Its tab comes back with what it last showed,
and Resume picks up the agent's own conversation (Claude Code and Codex), or Start Again opens a
new terminal in the same folder. Resume in the bar does it for every workspace at once. Quitting
asks first: Keep Running lets your agents and a notebook's cells go on working while Cellix is closed, and Stop and Quit
stops them now but keeps each agent's conversation, so the next `cellix` in that folder offers
Resume for it in the same way. Some Linux
servers end your programs when you log out; Cellix says so the first time something runs there and
offers to turn on lingering (`loginctl enable-linger`), which keeps them.

tmux still works, if you prefer it. These lines give Cellix pixels and every key inside it:

```sh
cat >> ~/.tmux.conf <<'CONF'
set -g allow-passthrough on
set -g focus-events on
set -g mouse on
set -g extended-keys on   # so Ctrl+Shift+P, Ctrl+Shift+F and the like reach Cellix
set -s extended-keys-format csi-u   # the form Cellix reads them in (tmux 3.5 and later)
CONF
tmux source-file ~/.tmux.conf 2>/dev/null   # only needed if tmux is already running
```

Click the Agents icon at the top right, or press Ctrl+Shift+P and choose `Open Claude Code`. The real program
opens in a side pane beside your file, already connected to Cellix. Ctrl+` moves the keyboard
between the two, and the side pane also runs Codex, Gemini CLI or a plain shell. A workspace that
opens with an agent in front of its side pane starts with the keyboard there, and a program in the
pane is told when it has the keyboard and when it hasn't, so Claude Code shows its cursor only
where your typing goes.

Or the other way round: `/cellix` in Claude Code on the server opens Cellix beside the
conversation, drawn as it is on your Mac. Over SSH it goes a row at a time and only the rows that
changed cross, so a click or a letter costs a few kilobytes. Claude Code shows pictures inside
tmux only with `allow-passthrough` and `focus-events` on as it starts, so `cellix setup claude`
adds them to your tmux config. In a tmux that was already running without them, Cellix turns them
on and asks you to restart Claude Code once. Where pictures can't show at all, the pane is text.

If pixels look wrong or scrolling is heavy, these commands help:

```sh
tmux show -g allow-passthrough   # should say on
CELLIX_TIER=cells cellix         # text cells only, for one run
CELLIX_TILE_FILES=0 cellix       # in Ghostty, pictures in the stream rather than as files
CELLIX_PROF=1 cellix             # a line a second of what Cellix did, in ~/.cache/cellix/prof.log
```

A thin line under every row means tmux doesn't know how many pixels a cell has, and assumes 16 by
32. SSH tells it, but a serial or VM console that passes only rows and columns doesn't. Fix the
console, or run Cellix outside tmux there.

To turn off smooth scrolling on a slow link, add this to `~/.config/cellix/settings.json`:

```json
{ "smooth_scroll": false }
```

## Plan here, run on another machine

Plan with an agent on your laptop, then have the work done on a bigger machine. Where a plan waits
for you, **Approve on…** beside Approve lists your machines: the SSH machines saved in Cellix Desktop
and the hosts in `~/.ssh/config`. Pick one and Cellix approves the plan and sends it there: the
same agent that wrote it (Claude Code, Codex or Gemini CLI) starts on that machine in its copy of
the project, `~/dev/app` here being `~/dev/app` there, told to carry out the plan, which Cellix
writes into `.cellix/plans` there. The agent here is told the plan was approved and sent, and not
to do it itself.

Before anything starts, the other machine is asked whether it has the folder, whether it's on the
same branch, and whether the agent is installed, and you're told plainly if not ("~/dev/app has no
branch retry here. Push it there, then send again."): the plan then still waits here. If it
hasn't got your latest commit it starts anyway and says so.

The agent there gets a tab here, named with the machine (**build-box · Claude Code**), which shows
it over SSH: type in it as in any agent's tab. It runs under a host of its own there, so it goes on
when the tab closes, the connection drops (the tab tries again every few seconds) or your laptop
sleeps; Cellix opened again shows the tab as **Not connected to build-box**, with **Reconnect**.
Opening the folder on that machine in Cellix Desktop, or in Cellix over SSH, shows the same agent.
Right-click its tab for **Review Changes from build-box**: what it has changed there since it
began comes here as a commit and opens in Review, read only.

From a terminal, `cellix plan send build-box` sends the plan approved last in this folder, and
`cellix plan send build-box --agent codex plan.md` any plan with the agent you name. With a Cellix
open here, the tab opens in it; otherwise it prints how to watch the agent
(`ssh -t build-box cellix attach …`). SSH has to reach the machine with your keys, without a
password, and the machine needs Cellix and the agent installed (Cellix Desktop installs Cellix
when it connects).

### Moving an agent keeps its conversation

An agent keeps its conversation wherever it goes. Quit Cellix in your terminal with Stop and Quit
and open the folder in Cellix Desktop, or the other way round, or restart the machine: its tab
offers **Resume**, which picks up the same conversation (Claude Code's `--resume`, Codex's
`resume`, Gemini CLI's `--resume`). Claude Code is resumed even without Cellix's plugin. Where
Cellix never learned which conversation an agent held, its card says so and how to fix it for
next time, rather than starting it blank.

To move an agent to another machine, right-click its tab and pick one under **Move to Machine**.
Cellix asks that machine first whether it has the folder, the branch and the agent, stops the
agent here, takes its conversation there, where that agent keeps them, and starts it there on it;
the tab then shows it there. **Move to This Machine** on that tab brings it back the same way.
What it changed there stays in that machine's copy of the project: **Review Changes from** the
machine reads it.

## The web

`Open in Browser` in the palette, or Ctrl+click on a link, opens the link at the cursor, the
current HTML file, or a Markdown file as a page of its own, with its math typeset. The pointer
takes the hand over a link you can open — with Ctrl held on a page or in a terminal, and on a
comment's card, where a plain click opens it. Right-click a
link, on a page, in code, in a comment or in a terminal's output, for **Open Link** and **Copy
Link**: Copy Link copies where it goes (a Markdown link's target, not its words), through your
terminal's clipboard. A `file:line` a terminal prints has **Open File** and **Copy Path**, and Ctrl+click
opens a file an agent names in its output, one it has just written too, from the agent's own folder
or the project's; the hand shows only where there's a file to open. Set
`browser` in the settings file to use another command first, such as
[terminal-browser](https://github.com/zenbu-labs/terminal-browser). If that fails, the
system's browser takes over. An agent shows you a page the same way with `cellix open <url>`.

## Keys

| Keys | Action |
|---|---|
| Ctrl+P | Go to a file |
| Ctrl+Shift+P, F1 or Alt+P | Command palette |
| Ctrl+G | Review changes against HEAD |
| Ctrl+J | Bring up or put away a terminal in the side pane |
| Ctrl+B | Close or open the left side, or Bold with words picked on a page |
| Alt+C, or select text | Comment on what's selected |
| Alt+A | Ask about what's selected: the agent answers on a card, and nothing becomes a comment |
| Ctrl+F | Find in the file; in a terminal or an agent's chat; in the side pane's lists, Review and the Task page |
| Ctrl+Shift+F | Search the project |
| Ctrl+\\ | Split pane |
| F12, F2, Ctrl+Space | Definition, rename, completion |
| Ctrl+Shift+O, Ctrl+T | Go to a symbol in the file, in the project |
| Ctrl+Shift+[ and ] | Fold and unfold |
| Alt+Z | Word wrap on or off |
| Ctrl+Shift+B | Run the build task |
| Ctrl+S, Ctrl+Q | Save, quit |

Ctrl+P finds a file by letters of its name or path, and takes a path as you'd copy one from
an agent's chat or a compiler: paste `src/app.rs:120`, a whole path from the top of the disk, a
`file://` link or a line of an error, and Enter opens the file at that line. A file a path names
is listed even when `.gitignore` leaves it out of the list or it's outside the folder. `:120`
goes to a line of the file in view, `@` lists its symbols, `#` the project's and `>` the
commands. Before you
type, the files you last looked at are at the top, so Ctrl+P and Enter goes back to the one
before this. Ctrl+Shift+P lists the commands by category and name (`Git: Stash Changes`,
`View: Toggle Sidebar`), with the ones you last ran from it first: type a name, or a category
to see what it holds. It lists what can run now: the notebook's commands on a notebook, the
merge's while one is under way, and so on. A command it leaves out still runs by its keys.
Both lists scroll with the arrows, Page Up and Page Down and the wheel, their field takes the
caret keys and Ctrl+V, and the letters you typed are picked out in each row.

Ctrl+W closes a tab and Ctrl+Q quits; in a text box Ctrl+W deletes the word before the caret, as
in a shell. Every text box edits as the file does, with the same code: the arrows, Home and End, a
word at a time with Alt or Ctrl, Shift with any of them to select, Ctrl+A (Cmd+A) for all of it,
copy, cut, paste over a selection, and undo and redo. The mouse works as in the file too: a click
puts the caret where you press, a drag selects, a double-click takes a word and a triple-click the
line. With the `vim` or `neovim` keymap, the boxes you write in (comments, replies, Ask, the commit
message) follow Vim: they open in Insert, Esc goes to Normal, shown in the box, and Esc again
closes them. One-line boxes such as the palette, Find and Rename keep the plain keys, so Esc
closes them at once. Ghostty keeps Cmd+W and Cmd+Q for itself, so they
only reach Cellix if you unbind them with `keybind = cmd+w=unbind` and
`keybind = cmd+q=unbind` in your Ghostty config.

Typing suggests as you go in every file type, with no setup: keywords, words from open
files, and in `.env` files the keys from sibling files such as `.env.example`. A language
server joins in where one is installed: `rust-analyzer`, `terraform-ls`, `gopls`,
`pyright-langserver`, `typescript-language-server`, `yaml-language-server`, `taplo`,
`bash-language-server` and `clangd`. Shift+F12 lists a symbol's references, and Alt+Shift+F formats the file, with its language server or a formatter such as `rustfmt` or `prettier`. Tab accepts, and so does Enter outside Markdown.
Brackets and quotes close themselves, Ctrl+/ toggles comments, Alt+Up and Down move lines,
Alt+Shift+Down duplicates one, and Ctrl+L goes to a line.

The margin marks lines changed since the last commit, and the minimap fits the whole file,
so you can see how long it is. Click or drag it to move.

Code folds by the language server's regions, or by indent: hover the gutter for the chevrons, and
Fold All and Unfold All are in the palette. As you scroll, the headers of the scopes you're in stay
pinned at the top. Brackets are coloured by depth, and the pair at the caret is marked. A language
server adds signature help as you type a call's arguments, and inlay hints with the types it
inferred; `inlay_hints: false` turns those off.

Mac text shortcuts work: Option+Backspace deletes a word, Option+Left and Right move by
word, and Cmd+Backspace deletes to the start of the line. tmux doesn't pass Cmd through, so
for Cmd+Z there, add `keybind = cmd+z=text:\x1a` to your Ghostty config.

Cmd works as Ctrl where the terminal passes it through. Ctrl+Shift+P needs a terminal with
the Kitty keyboard protocol, such as Ghostty, Kitty or WezTerm. Ghostty keeps Cmd+Shift+P
for its own palette unless you rebind it.

Markdown opens as one editable page, as in Xcode: the markers are hidden and you type on
the rendered text. Paragraphs flow to the page's width, 88 columns at most, and in a wider
window the page stands in the middle. The file keeps its own line breaks. The toolbar has bold, italic, code, heading, list, task and quote, and
Toggle Markdown Source in the palette shows the raw file.

Under 70 columns, as beside an agent, the sidebar becomes a drawer behind the `☰` button
and review stacks changes in one column. In a window too narrow for the side pane, it stands
under the file, and its top edge can be dragged. Over SSH, dragging the pane's edge moves a line
and the two sides resize when you let go, since resizing at every step sends the whole window again. Drag one of its tabs over the bottom half of the
file to put it there in any window, and onto the right edge to put it back. A file's tab dragged
along the tab bar moves there, and dropped on a file it opens a pane beside it, or shows there.

The mouse works everywhere: click files, tabs and hunks, drag to select, and right-click
the explorer to create, rename or delete. As in any document, click where a selection should start
and Shift+click where it should end, however far you've scrolled in between: on a page it runs
across headings, lists, tables, code and formulas, and it works the same in code and in a
terminal tab. A drag can go further than the screen: hold it past the top or bottom and the text
scrolls, faster the further past, or turn the wheel while the button is down.

## Settings

The sliders at the end of the views open Settings: theme, row height, smooth scrolling, the minimap, the keymap, language servers
with a one-click install for each, and the installs for your agents. Each language server says how
it installs on this machine, with no root needed: Homebrew where it's there, npm into `~/.local`,
the project's own release build into `~/.local/bin`, or rustup, `go install`, `dotnet tool` and
`gem`. One only a system package has gets Copy Command, with the command to run. Changes apply as you click, and are
saved to `~/.config/cellix/settings.json`. You can also edit that file, or
`.cellix/settings.json` in a workspace:

```json
{ "keymap": "vim", "theme": "light", "tier": "cells" }
```

`keymap` is `simple`, `vim` or `neovim`, which runs your own `nvim` and config behind the
editor. In text boxes both Vim keymaps use Cellix's own Vim, so your Neovim config doesn't reach
them. `theme` is `auto`, `dark` (herdr's graphite: near-black greys and a soft blue) or `light` (Catppuccin Latte's surfaces, with text and code deepened to read clearly), and `auto` also matches your
terminal's background. Either theme sets its frame on your terminal's own background, so the window's
padding shows no seam; on a light terminal that makes the light theme a shade paler than Latte. `tier` is `direct`, `placeholder` or `cells`. `row_height` is `airy` (a row 1.4 times your terminal's line, which is what a new install has),
`comfortable` (1.2 times) or `terminal`; it takes effect in Ghostty and kitty outside tmux, where Cellix can lay out rows of its own, and
everywhere else a row is the terminal's line. On rows of its own the wheel moves a row at a time. `smooth_scroll: false` makes the
wheel jump by lines, for a slow link, and `minimap: false` hides the minimap. `motion: false`
stills the spinners (Motion under Settings › Appearance). `word_wrap`,
`sticky_scroll` (with `sticky_scroll_lines`, 5 unless set), `bracket_pairs` and `inlay_hints` turn
those on or off for code. `reading_width: false` lets a page's text run the whole width of its pane
rather than keep to 88 columns; it's Reading width under Settings › Editor. `cursor_blink: false`
holds the cursor still (Cursor blinking under Settings › Editor); it blinks as VS Code's does,
solid while you type, and still while Cellix's window is behind another.
`language_servers` maps a language to a command, `formatters` maps one to a formatter that
reads stdin and writes stdout, and `browser` replaces the command that opens web pages.

`format_on_save: true` formats code as it's saved. `auto_save` is `off`, `after_delay` (after
`auto_save_delay` milliseconds, 1000 unless set) or `on_focus_change`, which saves a file as you
leave it and when the terminal loses focus. A project's `.editorconfig` sets indentation and, on
save, trailing whitespace, the final newline and line endings.

Settings has a box at its top that looks through every page at once: type a few letters and the
settings and commands that fit are listed together, each with the name of its page, and how many
were found on each page stands beside it in the list at the left. Escape or the × clears it.

Settings › Keyboard lists every command with its keys, under its category: type in that box to
find one by name or by its keys, and click a command's keys to set new ones. They're saved as `keybindings`, by the command's name in the
palette, and win over the defaults; an empty list takes a command's keys away. The palette shows each
command's keys as they are now:

```json
{ "keybindings": { "Rerun Last Task": ["Ctrl+Alt+R"], "Toggle Sidebar": [] } }
```

Run Project Command… (in the palette, also found by searching `run task`) finds the tasks in
package.json, Cargo.toml, a Makefile, a justfile, go.mod, pytest's config and `.vscode/tasks.json`,
and runs one in a tab of the side pane. Errors
it prints go to Problems with their file and line. Ctrl+Shift+B runs the default build task, and
Rerun Last Task runs the last one again.

Ghostty keeps Cmd+D to open a split, so Cellix never sees it and Ctrl+D is the way to select
the next match. `Free Cmd+D` under Integrations adds `keybind = super+d=unbind` to Ghostty's
config, which then needs a reload.

tmux needs `set -g allow-passthrough on` for pixels, as shown under [Over SSH](#over-ssh).
Without it, Cellix uses text cells.

If something stalls, `~/.cache/cellix/slow-frames.log` holds every frame over 50 ms with where the
time went. It's timings only, and it starts afresh each run.

## Inside your agent

Cellix is built to be where you work, but it also runs inside the agent you use, as a mod, plugin
or extension, when you'd rather stay there.

```sh
cellix setup claude   # then restart Claude Code, and /cellix opens it
cellix setup codex    # then run /hooks once in Codex to trust it
cellix setup gemini   # then restart Gemini CLI
```

| Agent | What it adds |
|---|---|
| Claude Code | A mod. Cellix opens as a pane beside the conversation, and by itself when Claude proposes an edit or a plan. Your selection reaches the prompt, and every turn is checkpointed |
| Codex | A plugin. Your comments reach its prompts, plans wait for your review, and turns and test runs show in Review |
| Gemini CLI | An extension that does the same, holding plans as it leaves plan mode |
| Anything else | `cellix plan`, `cellix comments --take` and `cellix reply` (`--done` once it's done what a comment asks), which any agent can call |

The pane needs what only Claude Code offers. With Codex and Gemini CLI, run Cellix in a split beside
them, or let it run them, as under [Start](#start).

It looks its best in a terminal with Kitty graphics, such as Ghostty, Kitty or WezTerm, where it
draws real pixels. Anywhere else it falls back to text cells. Words and icons are the sizes VS Code's
are: in a terminal set to 14 pt, words are 13 pt and icons 16, beside code at the terminal's own 14.

## Inside Claude Code

Cellix can run as a pane in Claude Code, so you start Claude and Cellix comes to you:

![Claude Code rewriting a paragraph, with Cellix inside it showing the page and the change](docs/images/inside-claude.png)

```sh
cellix setup claude    # or Install under Settings, Integrations
```

That adds two lines to the `env` block of `~/.claude/settings.json`, which load the plugin
in every session and connect to a running Cellix, so there are no flags to remember. It
keeps everything else in the file, and `cellix setup --remove` takes the two lines back.
Restart Claude Code to pick it up. To try it in one session instead, `cellix setup` prints
the command.

Then `/cellix` opens the pane, and `/cellix <file>` opens a file in it. It also opens
by itself when Claude proposes an edit or a plan. Comments go to Claude with your next
prompt, or straight away with `/cellix-send` or the pane's Send to Agent. Click the pane to type there, and press
Esc to go back to Claude. Claude Code gives a pane at most 45% of its window. Inside that,
Cellix's own side pane (a terminal, the browser, comments) takes all of it with the ⤢ after its
tabs, and the line between it and the file drags. Under 110 columns the pane drops the sidebar, and under 90 the
minimap, so the code keeps the room. Under 80, beside the chat, the panel icons lead the pane's
header, tabs that don't fit fold into "N more" chips, and the page menu folds into Format and Insert.

- **Proposed edits** open in the diff view. Accept or reject them by hunk or whole, in
  Cellix or in Claude's own prompt.
- **Your selection** shows up in Claude's prompt, and `Send Selection to Agent` mentions it.
- **Plans** open as a page with Approve and Send back. Your edits and comments go with the
  answer, and this replaces Claude's own plan dialog.
- **Comments** go with `Send Comments to Agent`, or with your next prompt.
- **Turns** are checkpointed. Review shows what each prompt changed, and `Undo Agent Turn`
  puts the tree back, keeping a checkpoint of what it replaced.
- **Agents** (the robot icon at the top right) is what's happening here: who's running in this folder, who
  needs you, and every worktree. Agents started without a plugin still show up, found by
  their working folder. Agents that are installed can be started from the list above the worktrees.
- **Tests** an agent runs appear in review with their results.
- **Staging**: Keep stages the hunk in git, and the Commit button commits what's staged. Discard
  takes the hunk out of the file, and Undo over the changes, or Ctrl+Z, puts it back.

The pane needs a terminal with Kitty graphics, such as Ghostty, Kitty or WezTerm, so it isn't
available on Windows yet. Over SSH
each update travels as a PNG, so it costs more than the standalone app on a slow link.

## Contributing

Build from a clone with `cargo install --path crates/cellix`. [AGENTS.md](AGENTS.md) says how the
project is worked on, with `harness/x` running everything, and [docs/DESIGN.md](docs/DESIGN.md) says
what it is and why. [Bug reports](https://github.com/quill-27f/cellix/issues) with a screenshot help most.

A release is a version and its notes: `harness/x bump 0.4.0`, a `## [0.4.0]` section in
[CHANGELOG.md](CHANGELOG.md), and a push to main. Once CI passes, the release workflow tags it,
builds the binaries for macOS, Linux and Windows, writes the release from the changelog, and updates the Homebrew tap and
crates.io. Only commits on main are released. If the tap or crates.io step fails, run the release
workflow by hand on main with `finish` ticked, and it does what's missing.

## License

Cellix is under either the [MIT](LICENSE-MIT) or the [Apache 2.0](LICENSE-APACHE) license, at your
option.

Cellix embeds [Inter](crates/cellix-render/fonts/LICENSE-Inter.txt) and
[JetBrains Mono](crates/cellix-render/fonts/LICENSE-JetBrainsMono.txt), both under the SIL
Open Font License, and [Twemoji](crates/cellix-render/fonts/LICENSE-Twemoji.txt) as built by
Mozilla ([twemoji-colr](https://github.com/mozilla/twemoji-colr) 0.7.0, unchanged): the emoji are
by Twitter and other contributors, under [CC-BY 4.0](https://creativecommons.org/licenses/by/4.0/),
and the font's build is under the Apache 2.0 license.

Cellix embeds [axe-core](crates/cellix-components/src/cdp/LICENSE-axe-core.txt) 4.11.4 from Deque
Systems, unmodified, under the Mozilla Public License 2.0 (source:
[axe-core on npm](https://registry.npmjs.org/axe-core/-/axe-core-4.11.4.tgz)); `cellix browser audit axe`
runs it in the page you are checking.
