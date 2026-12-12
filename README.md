# Cellix

[![CI](https://github.com/quill-27f/cellix/actions/workflows/ci.yml/badge.svg)](https://github.com/quill-27f/cellix/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/quill-27f/cellix)](https://github.com/quill-27f/cellix/releases/latest)
[![License](https://img.shields.io/badge/license-MIT%20or%20Apache--2.0-blue)](#license)

**A terminal editor for working with coding agents.** Run Claude Code, Codex or Gemini CLI
beside your files. Read a plan, comment on a line and review each change without leaving
the project. Use Cellix in your terminal or open the desktop preview for local and SSH workspaces.

[Install](#install) · [Quick start](#quick-start) · [Desktop](#cellix-desktop) · [Full guide](GUIDE.md) · [Releases](https://github.com/quill-27f/cellix/releases/latest)

![Cellix in a terminal with a Rust file open beside a scripted Claude Code session](docs/images/hero.png)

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

Run `cellix` in your project folder or `cellix src/main.rs` to open a file.

1. Choose **Start an Agent** and pick an installed agent. Use **Ctrl+J** to open a terminal.
2. Open a file while the agent works. Select a line to leave a comment, then
   [review the edits](GUIDE.md#review-what-it-did) one hunk at a time.
3. Press **Ctrl+Alt+L** to cycle through [layouts](GUIDE.md#layouts). Keep two agents
   beside the file or follow four at once. Drag a divider to resize a split.

Use **Ctrl+Shift+P** to find commands. In supported graphical terminals,
**Settings → Appearance → Interface size** scales text, icons and controls from 80% to 200%.

## Cellix Desktop

Open a folder or save an SSH connection as a bookmark. Group workspaces into Spaces,
switch projects from the sidebar and choose **System**, **Dark** or **Light** in desktop Settings.

![Cellix Desktop with the Orchard workspace selected in the Development Space and harvest.py open](docs/images/desktop-cellix.png)

| Run a command in the project shell | Save a connection using an SSH alias |
| --- | --- |
| [![Orchard shell running the harvest script](docs/images/desktop-shell.png)](docs/images/desktop-shell.png) | [![SSH profile for the Orchard staging server](docs/images/desktop-profile.png)](docs/images/desktop-profile.png) |

Select **Terminal** to open a shell on the workspace host and **Cellix** to return to the editor.
**Copy** and **Paste** use your local text clipboard in both local and SSH sessions.
Desktop installs the matching CLI on supported Linux hosts over SSH, Vitrine or a Linux connector.
**Notifications** brings agent requests and results from open workspaces into one inbox.
Desktop checks for updates on launch. Manage updates in **Settings**.

[Desktop setup and shortcuts](desktop/README.md) · [Working over SSH](GUIDE.md#over-ssh)

## Explore Cellix

- [Agents and roles](GUIDE.md#your-agents-in-the-side-pane) · [Project harnesses](GUIDE.md#a-harness-for-each-project) · [Agent collaboration](GUIDE.md#agents-among-themselves)
- [Project briefs and runs](GUIDE.md#where-your-projects-stand) · [Source control](GUIDE.md#source-control) · [Writing and reviewing documents](GUIDE.md#write-documents-with-your-agent)
- [Keyboard shortcuts](GUIDE.md#keys) · [Settings](GUIDE.md#settings) · [Agent integrations](GUIDE.md#inside-your-agent)
- [Contributing](GUIDE.md#contributing) · [Design](docs/DESIGN.md) · [Changelog](CHANGELOG.md) · [Report an issue](https://github.com/quill-27f/cellix/issues)

## License

Choose [MIT](LICENSE-MIT) or [Apache 2.0](LICENSE-APACHE). See the [font and emoji credits](GUIDE.md#license).
