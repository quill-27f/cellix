# Cellix Desktop

Open **Cellix.app** on macOS, **cellix-desktop.exe** on Windows or
**cellix-desktop** on Linux. Keep the matching Cellix CLI beside the executable.

Install Desktop on macOS with Homebrew. The app includes its own matching CLI.

```sh
brew install --cask quill-27f/tap/cellix-desktop
```

## Updates

Desktop checks for a newer stable release at startup. Open **Settings → Desktop
updates** to see its status, disable automatic updates or use **Check and install**.
Reopen the app when convenient to use the new release. No session is forcibly
restarted. A Homebrew installation uses the Cellix cask. For a standalone
download, keep the full archive contents together in a writable location.
The updater checks the platform, release digest and SHA-256 manifest. On macOS
it also verifies the application signature. The preview is ad hoc signed and
has not been notarized by Apple.

## Open local agents on macOS

When you open Desktop from Finder or the Dock, local workspaces and shells
also look for tools in your user bin directories and both Homebrew locations.
This includes Codex in `~/.local/bin` and Claude Code in `/opt/homebrew/bin`.
Your existing absolute PATH entries take priority. Agent switches in
**Settings → Integrations** still apply.

To move from Ghostty to Desktop, choose **Keep Running** when closing
Cellix, then open the same folder under **This Mac**. **Stop and Quit**
ends the processes. Use **Resume** for a saved conversation when available.

## Connect a Linux workspace

**New machine** saves a connection without creating a workspace. The optional
machine name labels the sidebar heading. Choose **+** beside the machine to add
a folder. The workspace takes its name from the folder. The terminal icon
opens a shell directly. When you add a machine or choose its heading, Desktop
checks for the matching Cellix version and installs it if needed. The list
includes live sessions discovered on that host. Select one to attach.
A Cellix running in the machine's home folder is listed only once you choose
home as a workspace. A folder reached through a link, such as `~/workplace`,
is one workspace under the name you opened it by. Refresh repeats the check.
On a console-only Vitrine guest, Desktop waits for sign-in to check Cellix and
show the guest's folders and running sessions. Background discovery and
unattended reconnects require a command channel.

While a machine is being reached, or a workspace's connection is made or
remade after the network or Desktop comes back, its row in the sidebar shows
a spinner with **Connecting…** or **Reconnecting…**, and its pane says the
same where the workspace will be. If the connection can't be made, the row
says **Couldn't connect** with **Retry**; hover it for the reason, which the
pane shows too.

Choose **SSH connection** for a host or an OpenSSH alias, **Vitrine** for a machine
running on this Mac, or **Linux connector** for your own executable.
The connector receives a single shell command as its first argument. Run it on
the remote host with a PTY and forward input and output unchanged. For example,
a connector for a configured SSH alias can use `exec ssh -tt staging "$1"`.
Use **Custom command** for interactive programs that do not accept a command.
Desktop never types installation scripts into an interactive login prompt.

For Vitrine, **+** opens the guest console when available. Sign in there.
Desktop starts the picker when the shell signals a fresh prompt (OSC 133
or 633). If a prompt was already visible or the shell lacks integration,
click **Choose folder** at an empty shell prompt. The guest needs `base64`
and `gzip`. You can browse and create folders over the console without SSH.

To work in several folders on the same Vitrine machine, open a workspace
first, then click **+** again. With Python 3.7 or later in the guest,
Desktop shares the signed-in console. Each folder gets a separate editor.
You can also open a terminal, cancel a picker or close one workspace while
the others keep running. Nothing extra is installed for sharing.

Vitrine allows one console per machine. A standalone login terminal opened
first, an older Desktop session or a guest without Python can hold that
console exclusively. Desktop can use a separate command connection or SSH
if available. Otherwise, leave the other console and retry once it is free.
Save any work before closing an existing editor.

Type a path, use the arrow keys to select a suggestion and press Tab to
complete it. Enter opens an existing folder. Type a new name to see the
creation options. Esc cancels without saving a workspace. The guest picker
uses the same connection to open the selected folder. **Open Cellix in Home**
opens the home directory directly. For a saved folder, the manual action at
an existing prompt is **Start Cellix**.

To save a guest login, choose **New machine** or select the machine and
choose **Edit machine**. Under **Vitrine console**, enter the guest username
and password, then choose **Save in Keychain**. Adding the machine and saving
a login are separate actions. Open a new console or workspace to use it.
At a standard `login:` prompt, choose **Send saved username**. Check the
guest's `Password:` prompt, then choose **Send saved password**. Typing
manually takes over for that connection. If the guest is already signed in,
continue at its shell prompt. A replacement VM needs its own saved login.

For SSH, verify the host and enter the username and password in **SSH** or
expand **SSH fallback** on a Vitrine machine. Choose **Save in Keychain**.
SSH keys and config aliases still work, including `user@host` or
`user@machine`. Use **Update login** or **Forget login** to change either
saved login independently. Forget the login before removing the machine
if you also want to remove the credential from Keychain.

On x86-64 and ARM64 Linux, Desktop reuses an exact match on PATH or installs
the matching CLI in `~/.local/share/cellix/desktop/v<VERSION>/<TARGET>/`.
It verifies the archive against the release SHA-256 checksum and checks the
binary's version before using it. Each Desktop version has its own directory.
Your system CLI and other versions are left alone. The remote account needs a
writable home, curl, tar, gzip, awk, sha256sum and HTTPS access to GitHub for a
new installation. For offline hosts, put the matching CLI on PATH beforehand.
Other remote operating systems require a matching CLI on PATH.

## Build from source

Use Rust 1.95 or newer. The desktop has a separate Cargo workspace.
Run these commands from the repository root.

```sh
unset CELLIX_HELD CELLIX_AGENT CELLIX_NAME
harness/x build --bin cellix
harness/guard.sh -- cargo test --manifest-path desktop/Cargo.toml --locked --all-targets
harness/guard.sh -- cargo test --manifest-path desktop/Cargo.toml --locked --features cli-smoke current_cli_paints
harness/guard.sh -- cargo build --manifest-path desktop/Cargo.toml --locked --bins --examples
desktop/target/debug/cellix-desktop --version
desktop/target/debug/examples/stage desktop/target/debug/cellix-desktop target/debug/cellix target/desktop-package
```

The optional Unix smoke test opens a temporary text file in the existing CLI.
It inspects glyphs painted by the egui terminal without a window or a broker.
The regular tests exercise the shell PTY, profile store, shortcut routing and
recovery. No test needs an SSH account.

Stage on each target OS. Use a fresh output directory and binaries for the
same architecture. The staging example copies the sibling CLI and desktop,
creates a macOS application bundle where applicable and checks the desktop
version without opening a window. Linux and Windows receive portable pairs.
Windows executable names have the .exe suffix. Use a native Windows Rust
toolchain for those builds. Linux needs a working X11 or Wayland session and
OpenGL. These development artifacts are unsigned.

The following interactive checks take keyboard focus. Pick the appropriate
path for the native package.

```sh
# macOS
harness/guard.sh --gpu -- target/desktop-package/Cellix.app/Contents/MacOS/cellix-desktop
# Linux
harness/guard.sh --gpu -- target/desktop-package/cellix-desktop
```

## Machines and workspaces

Choose **Local folder** to open a project on this computer. Use **New machine**
for a remote connection. Click **+** beside the machine to add another folder.
Select a machine heading to see its open and saved workspaces. This computer
also lists existing recent project folders and discoverable local sessions. macOS and Linux display the
graphical Cellix interface. Windows ConPTY and ordinary shells use terminal cells.

Click the terminal icon beside a machine to open a shell without choosing
a folder. Click it again to return to the same shell. Vitrine prefers the
guest console. On SSH and Linux connectors, the shell starts in the login
directory. Type `exit` to close the terminal. Desktop leaves these shells
out of session restore.

Once a workspace is closed, click the trash icon on its saved row and
choose **Remove**. This forgets the workspace in Desktop and keeps the
project files on the machine. Use **+** to add it again.

## Window controls

Drag the open area of the window bar to move Cellix. Double-click to maximize
or restore. macOS keeps its native close, minimize and full-screen controls on
the left. Windows and Linux place their window buttons at the far right.
The × beside Focus closes the current workspace after confirmation.

## Using the shell

The window gear opens global Desktop settings. Use the gear beside a machine
for its Cellix editor, agent and layout preferences. An offline saved
connection opens its connection settings.

The × beside Focus closes one workspace. The × beside a machine closes its
open workspaces. Closing the window covers all machines. The dialog offers
**Keep Running** for jobs that can continue in the background, **Stop and Quit**
to end jobs, and **Cancel**. Cellix still asks about unsaved files. Ordinary
shells close with their tabs. After Keep Running, the next launch opens the same
workspaces again, joined to what kept running; one with nothing left running
opens its folder afresh, and a Vitrine workspace comes back through the guest's
console, so a guest without an SSH server needs only its console sign-in.

| Connection details | Close a workspace |
| --- | --- |
| [![Connection status with expandable diagnostics](../docs/images/desktop-connection.png)](../docs/images/desktop-connection.png) | [![Confirmation over the active editor](../docs/images/desktop-close.png)](../docs/images/desktop-close.png) |

At a Bash or zsh prompt use **Option+Left** and **Option+Right** to move
by word and **Option+Backspace** to delete the previous word. Your shell
determines word boundaries. On macOS, **Command+Backspace** clears the
line when the cursor is at the end. In the middle, Cellix text fields
keep the text after the cursor. Terminals send Ctrl+U, which deletes back
to the start in Bash and clears the whole line in default zsh.

Choose **Open normal terminal** to launch the system shell in a folder. From an open
Cellix workspace, **Terminal** toggles an independent shell on the same host.
Type `exit` to dismiss the shell and return to the editor. Vitrine uses
the guest console when available. SSH shells use a separate connection. A custom executable has
no inferred workspace shell. Point custom profiles at trusted executables or
wrapper scripts and keep credentials out of names, aliases and paths.

Use Command on macOS and Ctrl+Shift on Windows and Linux with K for search,
B for the sidebar, N for a folder, comma for settings, W for close and
1–9 for open workspaces. Use Command/Ctrl+Shift+F for focus mode and Ctrl+backtick
for the workspace shell. Click the information icon for diagnostics,
retry or disconnect. Right-click for Copy and Paste or use Command+C/V on macOS
and Ctrl+Shift+C/V on Windows and Linux. Both use the local text clipboard,
including in SSH sessions. Image transfer is unverified.

**Retry** reconnects to the original session. If the local session is gone,
choose **Reopen folder** to join the folder's current session or start a new one.
This cannot restore processes that have already exited.

Use **Split** to see two workspaces. When only one is open, select a second
from the launcher. Drag the divider to resize or double-click it to center.
Click inside a workspace to send keyboard input there. Narrow windows stack
the panes. **Focus** hides the sidebar and other pane. Choose **Exit focus**
in the window bar to return. **Global Compass** shows the tracked projects,
timeline and briefs from a connected Cellix editor on each machine. The machine
selector stays visible while reconnecting. Select a machine without a connected
editor to browse its workspaces. Select
**Manage** to change tracking. Press Escape or repeat the toolbar action to
close a view.

| Notifications | Inbox |
| --- | --- |
| ![Empty inbox](../docs/images/desktop-notifications.png) | ![Agent updates](../docs/images/desktop-inbox.png) |

Settings and bookmarks live in desktop.json under the platform's user
configuration directory for Cellix Desktop. Session restore requires
a prior broker identity. Ordinary shells and custom commands need an
explicit launch. Automatic restore is off by default. A fresh launch replaces the
previous layout. Reopening an existing target focuses its tab.

See [ADR 001](../docs/desktop/ARCHITECTURE.md) for design and outstanding checks.

## Native visual checks on Unix

Run only when it is safe for windows to take focus. The visual feature
enables eframe's screenshot exit and fixtures in the worktree target directory.
The shell and Cellix scenes run real processes with an isolated sample project.
The SSH form scene opens no connection.

```sh
harness/guard.sh -- cargo build --manifest-path desktop/Cargo.toml --locked --features visual
for scene in launcher settings profile shell cellix agents pair search split dock focus compass recovery; do
  EFRAME_SCREENSHOT_TO="$PWD/target/desktop-$scene.png" harness/guard.sh --gpu -- desktop/target/debug/cellix-desktop --visual="$scene"
done
```

On Linux the folder picker uses the XDG desktop portal with the async-std
runtime. Ensure a portal backend is installed for your desktop environment.
Wayland clipboard access uses arboard's data-control support where available.
Inside terminals on Windows and Linux use Ctrl+Shift+C/V for text clipboard
actions. Plain Ctrl+C interrupts and Ctrl+W reaches the running program.

## Notifications and recovery

**Notifications** collects requests, plans, replies, finished turns and failed tests
from open Cellix workspaces across hosts. Select a row to return to the
workspace. Review any permission request in Cellix. Marking an item read or dismissing
it here never sends approval. Offline entries show the last received state. The inbox
does not monitor closed tabs or independent shells. In Settings, turn off system
notifications to keep updates inside the window. When enabled, background alerts
use generic text and are grouped to limit interruptions.

SSH reconnect checks the identity of the original Unix broker. When it no longer
exists, open the project explicitly and review its saved state. Desktop never replays
commands or approvals. Local Windows sessions and ordinary shells do not have broker
recovery. Reopen them manually. Custom commands run interactively.

Hold Shift and drag in a mouse-aware terminal to select text. Right-click for
**Find in terminal**, Copy or Paste. An application requesting a clipboard write
requires a click before the text goes to this computer. Clipboard reads are user initiated.
