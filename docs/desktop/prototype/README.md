# Cellix Desktop interaction prototype

Open [index.html](index.html) directly in a modern browser. No server, network or installation is required.
Reload with an optional fragment to start at a particular screen.

| Fragment | Try |
| --- | --- |
| (none) | Restore the session, choose a bookmark or open a shell. |
| `#workspace` | Toggle the sidebar and terminal. Switch Spaces with the footer or ⌘1–3. |
| `#search` | Filter by project, host or path. Select a result. Open again with ⌘K. |
| `#split` | Copy the remote project path to the sample Mac clipboard. Paste into the local pane. Reverse direction. |
| `#focus` | Exit focus to see the workspace list. |
| `#light` | Switch between Dark, Light and Follow system. |
| `#connections` | Inspect an SSH or custom profile and open its project. |
| `#recovery` | Change the simulated SSH state. Check that stale panes cannot receive input, a local pane stays usable and restoring never replays text. |
| `#compass` | Check the P1 project overview. Interrupt SSH before opening it to see stale activity labels. |

The window borrows colors, icons, navigation and example projects from the
[visual guide](../../plans/CELLIX_DESKTOP_VISUAL_GUIDE.html). Desktop owns theme and workspace switching.
The editor images come from Cellix's headless tour of the queue fixture at `b93f1805`, captured
on 12 December 2026 with local changes. The prototype clips the standalone workspace bar.
Run `env TOUR_ONLY=02-code,02-code-zoom-light harness/x tour target/cx12-reference` to refresh
the reference images, then copy both PNGs here. The light fixture also demonstrates zoom.

The two controls above the window belong to the demonstration. The sample project paths,
connection status, global summaries and shell drafts live only in this page. No commands run,
and the page never reads or writes your system clipboard. A single fixture stands in for all
projects. The native app still needs live PTY, clipboard, resizing, SSH identity and recovery tests.
