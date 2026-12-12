# Cellix Desktop

Open **Cellix.app** on macOS, **cellix-desktop.exe** on Windows or
**cellix-desktop** on Linux. Keep the matching Cellix CLI beside the executable.
For SSH, install the same Cellix version on the remote host. The remote shell
must be able to find it on PATH. Use a configured SSH alias for jump hosts or MFA.

Install Desktop on macOS with Homebrew. The app includes its own matching CLI.

```sh
brew install --cask quill-27f/tap/cellix-desktop
```

### Build from source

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

## Using the shell

Choose **Terminal** to launch the system shell in a folder. From an open
Cellix workspace, **Terminal** toggles an independent shell on the same host.
A remote shell requires a separate SSH connection. A custom executable has
no inferred workspace shell. Point custom profiles at trusted executables or
wrapper scripts and keep credentials out of names, aliases and paths.

Use Command on macOS and Ctrl+Shift on Windows and Linux with K for search,
B for the sidebar, N for the launcher, comma for settings, W for close and
1–9 for Spaces. Use Command/Ctrl+Shift+F for focus mode and Ctrl+backtick
for the workspace shell. Click the connection label for diagnostics,
retry or disconnect. Copy and Paste use the local text clipboard, including
in SSH sessions. Image transfer is unverified.

Settings and bookmarks live in desktop.json under the platform's user
configuration directory for Cellix Desktop. Session restore requires
a prior broker identity. Ordinary shells and custom commands need an
explicit launch. Restore is off by default. A fresh launch replaces the
previous layout. Reopening an existing target focuses its tab.

See [ADR 001](../docs/desktop/ARCHITECTURE.md) for design and outstanding checks.

## Native visual checks on Unix

Run only when it is safe for windows to take focus. The visual feature
enables eframe's screenshot exit and fixtures in the worktree target directory.
The shell and Cellix scenes use real processes through a custom profile.
The SSH form scene opens no connection.

```sh
harness/guard.sh -- cargo build --manifest-path desktop/Cargo.toml --locked --features visual
for scene in launcher settings profile shell cellix; do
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
from open Cellix workspaces across Spaces and hosts. Select a row to return to the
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
