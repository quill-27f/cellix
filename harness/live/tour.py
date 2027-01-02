#!/usr/bin/env python3
"""Walks through every surface of the real binary and writes a PNG of each, for a person or
a design reviewer to look at. No window opens, and everything runs against a throwaway
project and home folder, so a tour can't touch real settings.

    tour.py <binary> <out folder>

Beside each PNG goes the screen's text, as `<name>.txt`. A scene can say what its surface
shows (`expect=`), and steps can wait for words rather than a clock (`["until", "words"]`): a
scene that never gets there writes no picture, is listed as failed, and fails the tour. A
picture of the wrong screen has passed for the right one before, so a picture of one colour,
one whose screen said nothing, and one the same as the scene's before it though their steps
differ are taken again, and fail the scene, with no picture left, if they come back so.
`manifest.json` says, for
each scene, which commit its picture is of, when it was taken, and whether it failed, so a
folder of pictures from several runs still says how old each one is.

TOUR_ONLY=a,b takes just those scenes. TOUR_PART=2/3 takes the second third of them all, in
order: the whole tour is longer than one guarded job may run. TOUR_LIST=1 names the scenes
it would take, and takes none.
"""
import atexit, fcntl, hashlib, json, os, shlex, shutil, struct, subprocess, sys, tempfile, time, zlib

from pathlib import Path

binary, out = sys.argv[1], os.path.abspath(sys.argv[2])
here = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, here)
import scene_home
import leftovers

# Every cache a scene had, so its hosts are ended once it has gone, and as the tour ends, by a
# stop for its time too (#166: scenes given a folder of their own left their hosts for days).
CACHES = leftovers.Caches()
leftovers.stop_on_term()

os.makedirs(out, exist_ok=True)
CTRL = lambda c: chr(ord(c) - 96)
# A dark terminal's background: herdr's frame, #101114, which the dark theme stands on.
DARK = "101114"
# Where each view's icon is, across the top of the sidebar: three columns each from one in.
CELLS = os.environ.get("TOUR_TIER") == "cells"
SEARCH, OUTLINE, REVIEW = ((1, 2), (1, 4), (1, 6)) if CELLS else ((5, 0), (8, 0), (11, 0))
# The command palette, opened with Ctrl+Shift+P or F1 and waited for, then a command typed
# and run, and the palette gone with what was typed into it. Each step waits for the screen to
# say the one before it landed: keys sent before the palette is up are typed into the file.
PALETTE_UP = "Type to search"
# A place named by what the screen says there: term.py finds it, so a step still lands when
# the layout moves. [words, columns right of their first letter, rows down, which row].
ON = lambda words, right=1, down=0, which=0: [[words, right, down, which]]
# The branch on Source Control's heading: the second branch mark, after the activity bar's.
BRANCH_ON_HEADING = ON("⎇", 2, 0, 1)
# In the bar at the foot, where words can be on a row over it too: the last row that says them.
FOOT = lambda words, right=1: ON(words, right, 0, -1)
# Settings' button on the bar at the foot, which the screen's text has as a gear.
SETTINGS_MARK = "⚙"
# Anchor before the wide emoji, where text offsets still equal screen columns.
# Eight three-column reactions and a gap precede the face button.
EMOJI_BUTTON = ON(":)", 0) if CELLS else ON("👍", 8 * 3 + 2)
# The button that shows the resolved comments, when none is open: under the two lines that
# say so, in that window. And where it stands under the review's two cards, and the order's
# button over them.
SHOW_RESOLVED = ON("Show 2")
# Not Now, on the card that offers a language's server.
INSTALL_NOT_NOW = ON("Not Now")
# The grid's text for the word softmax changes with the font. Measure
# from the last “The weights” line, which starts the same at both sizes.
SOFTMAX = ON("softmax", 3) if CELLS else ON("he weg", 20, 0, -1)
REVIEW_RESOLVED, REVIEW_ORDER = ON("Show 1"), ON("Document", 2)
def command(words, opened="\x1b[112;6u"):
    return [["keys", opened], ["until", PALETTE_UP], ["keys", words], ["until", words], ["keys", "\r"],
            ["gone", words]]
F1 = "\\eOP"
# HARNESS is the first group the list has whatever runs: WORKTREES can be below a short pane's foot.
LIST_AGENTS = [*command("List Agents"), ["until", "HARNESS"]]
SHOW_NOTIFICATIONS = command("Show Notifications")
# A word each scene's surface shows, where one can be named: the scene's picture is only
# taken once the screen says it. Hover scenes and plain pages have none.
EXPECT = {
    "04-menu-page": "Paste",
    "05-menu-code": "Rename Symbol",
    "06-menu-explorer": "New File",
    "07-menu-tab": "Close Others",
    "08-open-file": "Search files",
    "08-open-file-path": "line 12",
    "08-open-file-recent": "RECENTLY OPENED",
    "09-commands": "Open Settings",
    "09-commands-recent": "RECENTLY USED",
    "09-commands-scrolled": "Open Folder as a Workspace",
    "10-branches": "Switch branch",
    "100-workspaces": "Resume",
    "108-install-card": "Install Terraform support?",
    "108-install-card-hover": "Install Terraform support?",
    "108-install-card-light": "Install Terraform support?",
    "108-install-card-pane": "Install Terraform support?",
    "101-workspace-hover": "Resume",
    "102-stopped-card": "building the index",
    "103-running-here": "workspaces are open",
    "104-logout-card": "when you disconnect",
    "105-new-workspace-hover": "Resume",
    "106-folder-finder": "Folder or path to open",
    "107-folder-path": "Enter opens it",
    "107-folder-create": "Create folder",
    "107-folder-create-light": "Create folder",
    "107-folder-cant": "Can't create",
    "108-terminal-ask": "FAILED",
    "108-terminal-state": "FAILED",
    "108-terminal-state-light": "FAILED",
    "108-terminal-state-editor": "FAILED",
    "108-terminal-state-editor-light": "FAILED",
    "108-terminal-state-find": " of ",
    "108-terminal-state-find-light": " of ",
    "108-state-suggest": "word",
    "108-state-suggest-light": "word",
    "108-frame-suggest": "word",
    "108-terminal-state-settings": "Changes apply",
    "108-terminal-state-settings-light": "Changes apply",
    "108-state-layout-delete": "Delete the layout Review day?",
    "108-state-layout-delete-light": "Delete the layout Review day?",
    "108-frame-layout-delete": "Delete the layout Review day?",
    "108-state-go-to-line": "Go to line",
    "108-state-go-to-line-light": "Go to line",
    "108-frame-go-to-line": "Go to line",
    "108-frame-layout-changed": "changed since they were drawn",
    "108-state-replace": " of ",
    "108-state-replace-light": " of ",
    "108-frame-replace": " of ",
    "108-state-link-menu": "Copy Link",
    "108-state-link-menu-light": "Copy Link",
    "108-frame-link-menu": "Copy Link",
    "108-terminal-ask-hover": "FAILED",
    "108-terminal-find": "FAILED",
    "108-terminal-find-first": "1 of ",
    "108-terminal-find-first-short": "1 of ",
    "109-problem-ask": "Undefined control sequence",
    "11-replace": "entry",
    "12-search": "SEARCH",
    "12-search-switches": "results",
    "120-go-to-symbol": "structs",
    "121-go-to-symbol-typed": "methods",
    "122-workspace-symbols": "jobs.rs",
    "123-signature-help": "index: usize",
    "124-inlay-hints": "run.rs",
    "125-inlay-hints-light": "run.rs",
    "13-agents-click": "WORKTREES",
    "13-quit-beside-pane": "WORKTREES",
    "13-review": "Discard",
    "13-source-control": "SOURCE CONTROL",
    "13-source-control-light": "SOURCE CONTROL",
    "13-source-control-narrow": "SOURCE CONTROL",
    "13-source-control-narrow-light": "SOURCE CONTROL",
    "13-source-control-wide": "SOURCE CONTROL",
    "13-source-branch-hover": "SOURCE CONTROL",
    "13-source-branches": "Switch branch",
    "320-changed-marks": "// //! A bounded queue",
    "320-changed-marks-light": "// //! A bounded queue",
    # The diff it opens: SOURCE CONTROL shows before the press too, and a loaded machine
    # can take more than a second to read what changed.
    "13-source-diff": "Change 1",
    "13-source-hover": "SOURCE CONTROL",
    "13-source-message": "what changed and",
    "13-source-message-select": "what changed and",
    "11-find-select": "1 of",
    "11-find-drag": "1 of",
    "11-find-scrolled": "1 of",
    "11-find-select-light": "1 of",
    "136-settings-filter-select": " setting",
    "08-open-file-select": "src/queue",
    "13-source-staged": "STAGED CHANGES",
    # In the short pane under the editor, WORKTREES is below the fold.
    # Require the visible agent actions and the source above them together.
    "13-stacked-pane": "START",
    "130-run-task": "Select the project command",
    # What the task printed as it stopped: "make build" is in the task picker too, so a scene
    # whose Enter never ran it passed with the picker open.
    "131-task-failed": "exited with code",
    "132-task-problems": "undeclared identifier",
    "132-task-problem-hover": "Ask Agent",
    "133-open-recent": "recent folder",
    "134-settings-editor": "Auto save",
    "135-settings-keyboard": "command's keys",
    "136-settings-keys-search": " setting",
    "137-settings-keys-record": "Enter saves",
    "138-welcome-recent": "RECENT",
    "14-agents": "WORKTREES",
    "140-notifications": "NEEDS YOU",
    "141-notifications-hover": "NEEDS YOU",
    "142-notifications-filter": "NEEDS YOU",
    "143-workspaces": "Every folder Cellix keeps",
    "143-workspaces-light": "Every folder Cellix keeps",
    "144-workspaces-narrow": "New Workspace",
    "15-settings-appearance": "Changes apply",
    "150-task-page": "test run",
    "151-task-plan": "test run",
    "152-task-turn": "test run",
    "153-task-review-turn": "COMPARE WITH",
    "154-task-narrow": "plan v2 approved",
    "154-task-narrow-light": "plan v2 approved",
    "154-task-wide-light": "2 test runs",
    "16-settings-editor": "Auto save",
    "17-settings-integrations": "Connect agents and your terminal",
    "18-settings-keyboard": "command's keys",
    "19-dialog": "Save changes",
    "19-dialog-80x24": "Save changes",
    "19-dialog-light": "Save changes",
    "25-light-open-file": "queue.rs",
    "26-light-settings": "Changes apply",
    "30-hover-menu": "Rename Symbol",
    "31-hover-palette": "Search files",
    "160-todos": "IN PROGRESS",
    "161-todos-drawer": "TO-DOS",
    "162-todos-empty": "No to-dos yet.",
    "163-todos-light": "IN PROGRESS",
    "164-todo-dialog": "Description",
    "165-todo-title-tip": "TO-DOS",
    "166-todo-priorities": "IN PROGRESS",
    "167-todo-priorities-light": "IN PROGRESS",
    "168-todo-dialog-light": "Description",
    "169-todo-dialog-narrow": "Description",
    "170-todo-dialog-narrow-light": "Description",
    "171-todo-dialog-heading-menu": "Heading 2",
    "172-todo-delete-ask": "Keep it",
    "172-todo-delete-ask-light": "Keep it",
    "172-todo-delete-ask-narrow": "Keep it",
    "172-todo-delete-focus": "Description",
    "166-program-monograms": "C  I  J  W",
    "167-task-decision": "Accepted the rewrite",
    "35-hover-review": "Discard",
    "36-hover-accept": "Discard",
    "37-hover-settings": "Auto save",
    "38-hover-dialog": "Save changes",
    # Folding is ready (its chevrons show), and the agent's finding has come in.
    "110-view-fold-hover": "⌄",
    "176-review-suggested": "1 suggested",
    "176-review-suggested-light": "1 suggested",
    "39-hover-agents": "WORKTREES",
    "42-hover-install": "Auto save",
    # The pointed row says all it needs, in small letters as at rest.
    "42-settings-needs": "npm, or Homebrew",
    # One paragraph, set in pixels: a line's cells hold its first 42 letters.
    "108-install-card-needs": "Copies brew install",
    "43-light-hover-menu": "Rename Symbol",
    "50-comments": "yours",
    "50-comment-emoji": ":rock",
    "50-emoji-picker": "Search emoji",
    "50-emoji-picker-light": "fire",
    "50-comment-picture": "yours",
    "50-comment-picture-light": "yours",
    "50-comment-link-menu": "Copy Link",
    "50-comment-mentions": "Comment 1",
    "50-comment-long-link": "The run that shows",
    "50-comment-long-link-narrow": "The run that shows",
    "50-comment-long-link-light": "The run that shows",
    "50-comment-long-link-typed": "36001239",
    "50-comment-selected": "same gap",
    "50-comment-copy-menu": "Copy Quote",
    "50-comment-copy-menu-light": "Copy Quote",
    "m1-agent-names": "Fix the login",
    "m1-agent-names-tip": "Fix the login",
    "m1-agent-names-list": "Refund route",
    "m1-agent-names-light": "Fix the login",
    "m1-agent-in-terminal": "Refund route",
    "m1-agent-in-terminal-light": "Refund route",
    "m1-agent-in-terminal-cells": "Refund route",
    "50-plan-versions": "yours",
    "57-flow-dock": "Addressed",
    "50-flow-next": "Comment 2 of",
    "50-flow-changes": "Changed since",
    "50-flow-kind": "Say how large",
    "50-flow-cards-light": "Addressed by",
    "50-flow-cards": "Addressed by",
    "50-flow-chips": "Reproducibility",
    "50-plan-versions-narrow": "yours",
    "50-review": "suggested",
    "50-review-resolved": "Hide 1",
    "50-review-resolved-light": "Hide 1",
    "50-review-order": "Newest first",
    "50-review-tab-menu": "Copy Review",
    "50-review-saved": "Saved the review",
    "50-comment-glance": "Open in Comments",
    "50-comment-glance-light": "Open in Comments",
    "50-comment-glance-open": "Check My",
    "50-comments-all-resolved": "No open comments",
    # A button's cells are fewer than its words, so less of it is waited for.
    "50-comments-resolved-shown": "Hide 2",
    "51-agent-list": "WORKTREES",
    "51-notifications-empty": "Nothing is waiting",
    "56-narrow-note": "WORKTREES",
    "57-dock-agents": "HARNESS",
    "64-transcript-tab": "stand-in",
    "64-transcript-tab-full": "stand-in",
    "64-transcript-tab-hover": "stand-in",
    "64-transcript-tab-light": "stand-in",
    "64-transcript-tab-menu": "Open Trans",
    "65-transcript-page": "Show Source",
    "66-transcript-light": "Show Source",
    "67-transcript-scrolled": "Show Source",
    "74-outline": "OUTLINE",
    "75-data": "Show Source",
    # The page's heading, "A training run", as the screen's letters begin it.
    "76-notebook": "A tra",
    "76-notebook-narrow": "A tra",
    "76-state-notebook": "A tra",
    "76-state-notebook-dark": "A tra",
    "76-state-notebook-narrow": "A tra",
    "81-context": "AGENT CONTEXT",
    "81-context-codex": "What Codex would",
    "81-context-hover": "AGENT CONTEXT",
    "81-context-open": "AGENT CONTEXT",
    "81-git-graph": "SOURCE CONTROL",
    "82-git-commit-open": "queue.rs",
    "83-git-timeline": "TIMELINE",
    "84-git-compare": "Compare the file",
    "84-git-drop-stash": "Drop a stash",
    "84-git-file-history": "Commits that changed",
    "85-git-compared": "COMPARED",
    "86-git-merge-panel": "Merging",
    "87-git-conflict": "conflict",
    "88-git-conflict-hover": "conflict",
    "89-git-stashes": "STASHES",
    "90-preview-image": "loss.png",
    "91-preview-zoomed": "loss.png",
    "92-preview-panned": "loss.png",
    "93-pane-maximized": "hidden while",
    "94-pane-restore-hover": "hidden while",
    "95-editor-maximized": "hidden while",
    "96-tab-drag-split": "split right",
    "98-pane-drag-under": "loss.png",
}
# About how many scenes there are, to cut the tour into parts of a size. Count them with
# TOUR_LIST=1 when scenes are added: too low a count puts every scene past it in the last part,
# which then runs out of the guard's time (0.11.0's tour lost ten scenes that way).
SCENES_IN_ALL = 1381 if CELLS else 1405
# The window the plan's state scenes are taken in: TOUR_ROUTE=off takes them in the one the server
# draws, to compare the two.
ROUTE = os.environ.get("TOUR_ROUTE", "on")
# Scenes come to, shot, and those that never reached their surface.
SEEN, SHOT, FAILED = [0], [], []
# The scene shot last, with its picture's digest and what it was taken from; and this one's.
LAST = [None, None]
MANIFEST = f"{out}/manifest.json"


def wrong(name, steps):
    """What says a scene's picture is of no screen, or of the one before: one colour, nothing
    in the screen's text, or the same picture as the scene shot before it from other steps.
    Each has passed for a surface before (a blank page while a sample loaded, a submenu's
    scene aimed at a rule that opened nothing and looked like the menu's). The cell tier
    is subject to the same checks, on the captured terminal stream."""
    with open(f"{out}/{name}.png", "rb") as f:
        data = f.read()
    at, packed, width, height = 8, b"", 0, 0
    while at < len(data):
        size, kind = struct.unpack(">I4s", data[at:at + 8])
        if kind == b"IHDR":
            width, height = struct.unpack(">II", data[at + 8:at + 16])
        elif kind == b"IDAT":
            packed += data[at + 8:at + 8 + size]
        at += 12 + size
    pixels = zlib.decompress(packed)
    # term.py writes every row unfiltered, a zero and then its pixels.
    if pixels == (b"\0" + pixels[1:4] * width) * height:
        return "its picture is one colour"
    try:
        with open(f"{out}/{name}.txt", encoding="utf8") as f:
            said = f.read()
    except OSError:
        said = ""
    if not said.strip():
        return "the screen said nothing"
    digest = hashlib.sha1(pixels).hexdigest()
    before = LAST[0]
    # A scene and its state twin are the same window since that became the default.
    twins = before and before[0].replace("-state-", "-") == name.replace("-state-", "-")
    if before and before[1] == digest and before[2] != steps and not twins:
        return f"its picture is {before[0]}'s, from other steps"
    LAST[1] = (name, digest, steps)
    return None


def note(name, why):
    """Writes down how a scene went, at once, so a tour cut short still says what it took."""
    # Two explicitly requested tour workers can finish different scenes at
    # once. Lock across the read and replace so neither loses the other's
    # result, and a stopped worker leaves the previous manifest intact.
    with open(MANIFEST + ".lock", "a") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        try:
            with open(MANIFEST) as f:
                scenes = json.load(f)["scenes"]
        except FileNotFoundError:
            scenes = {}
        scenes[name] = {"commit": COMMIT, "at": time.strftime("%Y-%m-%d %H:%M:%S"),
                        **({"failed": why} if why else {})}
        with open(MANIFEST + ".new", "w") as f:
            json.dump({"scenes": scenes}, f, indent=1, sort_keys=True)
        os.replace(MANIFEST + ".new", MANIFEST)


CODE = """//! A bounded queue.
use std::collections::VecDeque;

/// Refuses work once it's full, so a fast producer can't outrun its consumer.
pub struct Queue<T> {
    items: VecDeque<T>,
    limit: usize,
}

impl<T> Queue<T> {
    pub fn new(limit: usize) -> Self {
        Self { items: VecDeque::new(), limit }
    }

    pub fn push(&mut self, item: T) -> Result<(), Full> {
        if self.items.len() == self.limit {
            return Err(Full);
        }
        self.items.push_back(item);
        Ok(())
    }
}
"""
SCHEDULER = """//! Runs jobs in order, each when its time comes.
use std::collections::BinaryHeap;
use std::time::{Duration, Instant};

/// Holds jobs until they're due; a job that fails is tried again after a pause that doubles each time, up to a limit, and is then reported with the error it last gave.
pub struct Scheduler {
    queue: BinaryHeap<Job>,
    retries: u32,
}

impl Scheduler {
    pub fn new(retries: u32) -> Self {
        Self { queue: BinaryHeap::new(), retries }
    }

    pub fn run_due(&mut self, now: Instant) -> Vec<Result<(), String>> {
        let mut done = Vec::new();
        while let Some(job) = self.queue.peek() {
            if job.due > now {
                break;
            }
            let mut job = self.queue.pop().expect("peeked");
            match (job.work)() {
                Ok(()) => done.push(Ok(())),
                Err(error) if job.tries < self.retries => {
                    job.tries += 1;
                    job.due = now + Duration::from_millis(100 * 2u64.pow(job.tries));
                    self.queue.push(job);
                }
                Err(error) => done.push(Err(format!("{} failed after {} tries: {error}", job.name, job.tries))),
            }
        }
        done
    }

    pub fn len(&self) -> usize {
        self.queue.len()
    }
}

struct Job {
    name: String,
    due: Instant,
    tries: u32,
    work: Box<dyn FnMut() -> Result<(), String>>,
}
"""
PAGE = """# AdPilot

An AI agent that runs Google and Meta ads for small businesses. The plan is in `docs/PLAN.md`, and progress is tracked in `docs/STATUS.md`.

## Standing rules

- **Rust wherever practical**, in a Cargo workspace.
- **Guardrails live in code**, never in prompts. Only `crates/core` may call write APIs.
- [ ] Check the spend cap
- [x] Dry-run by default

> Tests in core are never weakened to make code pass.

| Name | Size |
|---|---|
| Queue | 22 lines |

## Workflow

Work one milestone at a time. Propose the design first, then implement.

```rust
fn main() {}
```
"""


NOTE = r"""# Attention Is a Weighted Average

We study a model where each output is $y_i = \sum_{j} \alpha_{ij} x_j$ and the weights sum to one, for inputs of $n$ tokens.

## Scaled dot product

The weights come from a softmax over similarity scores:

$$
\alpha_{ij} = \frac{\exp\left(q_i^\top k_j / \sqrt{d}\right)}{\sum_{\ell=1}^{n} \exp\left(q_i^\top k_\ell / \sqrt{d}\right)}
$$

For a matrix $A \in \mathbb{R}^{n \times d}$ the cost is $O(n^2 d)$.

$$
\begin{aligned}
\nabla_\theta \mathcal{L} &= \mathbb{E}\left[ \nabla_\theta \log p_\theta(x) \right] \\
\sigma^2 &= \frac{1}{n} \sum_{i=1}^{n} (x_i - \bar{x})^2
\end{aligned}
$$

## Results

| Model | Accuracy | Params |
|---|---|---|
| Baseline | 91.2 | 1.2M |
| Attention | **94.8** | 1.4M |

- [x] Reproduce the baseline
- [ ] Add a learning curve
"""
PAPER = r"""\documentclass{article}
\usepackage{amsmath,graphicx}
\title{Attention Is a Weighted Average}
\author{Ada Lovelace}
\begin{document}
\maketitle
\begin{abstract}
We show that scaled dot product attention is a weighted average, and measure what that costs.
\end{abstract}

\section{Introduction}\label{sec:intro}
Each output is $y_i = \sum_j \alpha_{ij} x_j$, as in~\cite{knuth84}. The weights are \emph{learned} and sum to one, see Equation~\ref{eq:weights}.

\begin{equation}
  \alpha_{ij} = \frac{\exp(q_i^\top k_j / \sqrt{d})}{\sum_{\ell} \exp(q_i^\top k_\ell / \sqrt{d})}
  \label{eq:weights}
\end{equation}

\section{Results}
\begin{itemize}
  \item Accuracy improves by \textbf{3.6} points.
  \item The cost grows with $n^2$.
\end{itemize}

\begin{table}[h]
  \centering
  \begin{tabular}{lrr}
    \hline
    Model & Accuracy & Params \\
    \hline
    Baseline & 91.2 & 1.2M \\
    Attention & 94.8 & 1.4M \\
    \hline
  \end{tabular}
  \caption{Accuracy on the test set.}
\end{table}

\bibliographystyle{plain}
\bibliography{refs}

\end{document}
"""


# Tables with cells merged across and down and coloured: a paper's, and a page's, which is an
# HTML table to hold them, with a Markdown table under it to merge.
TABLES_TEX = r"""\documentclass{article}
\usepackage[table]{xcolor}
\usepackage{multirow}
\begin{document}
\section{Results}
\begin{table}[h]
  \centering
  \begin{tabular}{|l|c|c|r|}
    \hline
    \rowcolor{gray!20} Model & \multicolumn{2}{c|}{Accuracy} & Params \\
    \hline
    \multirow{2}{*}{Baseline} & 91.2 & \cellcolor{yellow!30}90.8 & 1.2M \\
     & 92.0 & 91.5 & 1.3M \\
    \hline
    Attention & \cellcolor{green!20}94.8 & \cellcolor{green!20}94.1 & 1.4M \\
    \hline
  \end{tabular}
  \caption{Accuracy on the test and validation sets.}
\end{table}
\end{document}
"""
TABLES_MD = """# Results

<table>
  <tr><th>Model</th><th colspan="2">Accuracy</th><th>Params</th></tr>
  <tr><td rowspan="2">Baseline</td><td>91.2</td><td style="background:#ffffb3">90.8</td><td>1.2M</td></tr>
  <tr><td>92.0</td><td>91.5</td><td>1.3M</td></tr>
  <tr><td>Attention</td><td style="background:#ccffcc">94.8</td><td style="background:#ccffcc">94.1</td><td>1.4M</td></tr>
</table>

| Setting | Value |
|---------|-------|
| Heads   | 8     |
| Layers  | 12    |
"""


# A page with a table that wraps, one with more columns than fit, and a long line of code,
# for a window wide enough that the page keeps to its reading width.
WIDE = """# Reading width

A paragraph long enough to wrap in the column: """ + "the quick brown fox jumps over the lazy dog. " * 8 + """

| Setting | What it does |
|---|---|
| Reading width | """ + "Pages keep their text to a column in the middle of a wide pane. " * 3 + """|
| Minimap | The file at a glance. |

## A table with more columns than fit

| """ + " | ".join(f"col{i:02d}" for i in range(1, 31)) + """ |
|""" + "---|" * 30 + """
""" + "\n".join("| " + " | ".join(f"{r}.{i}" for i in range(1, 31)) + " |" for r in range(1, 5)) + """

## Code

```rust
fn main() {
    let total = """ + " + ".join(f"value_{i:02d}" for i in range(1, 40)) + """;
}
```

Text after the code.
"""

# A table and a line of code wider than the text and narrower than the window: the page
# widens around each, on the text's middle, and nothing moves sideways.
WIDE_TABLE = """# Wider than the text

A paragraph long enough to wrap in the column: """ + "the quick brown fox jumps over the lazy dog. " * 6 + """

| Setting | Kind | Default | Where it is set | Since | What it changes, in a few words |
|---|---|---|---|---|---|
| Reading width | on or off | on | Settings, Editor | 0.10.0 | Keeps the text of a page to a column in the middle of a wide pane |
| Minimap | on or off | on | Settings, Editor | 0.4.0 | Shows the whole file at a glance beside the page, with where you are |
| Comment order | by place or by time | by place | The Comments pane | 0.12.0 | Which comments come first in the side pane's list, kept machine-wide |

Text after the table, set to the reading width again.

```rust
let total = """ + " + ".join(f"value_{i:02d}" for i in range(1, 12)) + """;
```

Text after the code.
"""


def git(root, *args, env=None):
    identity = ["-c", "user.name=tour", "-c", "user.email=tour@example.com"]
    subprocess.run(["git", *identity, *args], cwd=root, check=True, capture_output=True,
                   env={**os.environ, **(env or {})})


def project(root):
    os.makedirs(f"{root}/src")
    os.makedirs(f"{root}/docs")
    files = {
        "src/queue.rs": CODE,
        "README.md": PAGE,
        "docs/PLAN.md": "# Plan\n",
        "Cargo.toml": '[package]\nname = "queue"\n',
        ".gitignore": "target\n",
    }
    for name, text in files.items():
        with open(f"{root}/{name}", "w") as f:
            f.write(text)
    git(root, "init", "-q", "-b", "main")
    git(root, "add", "-A")
    git(root, "commit", "-qm", "First")
    git(root, "branch", "feature/queue")
    git(root, "branch", "fix/scroll")
    # Something to review.
    with open(f"{root}/src/queue.rs", "a") as f:
        f.write("\n/// Returned when the queue is full.\npub struct Full;\n")
    with open(f"{root}/docs/PLAN.md", "a") as f:
        f.write("\nBound the queue.\n")
    # What a build leaves, which .gitignore names: dimmed in the tree.
    os.makedirs(f"{root}/target/debug")
    with open(f"{root}/target/debug/queue", "w") as f:
        f.write("built\n")


def chart(path, width=1600, height=900):
    """A wide plot as a PNG, for the Preview: two falling curves on a grid."""
    import math, struct, zlib
    rows = []
    for y in range(height):
        row = bytearray(b"\xf5\xf5\xf7" * width)
        if y % 150 == 0:
            row = bytearray(b"\xd4\xd4\xdc" * width)
        rows.append(row)
    for x in range(width):
        for colour, lift in ((b"\x1e\x66\xf5", 0), (b"\xfe\x64\x0b", 40)):
            y = int(80 + lift + (height - 260) * (1 - math.exp(-x / 300)))
            for dy in range(-3, 4):
                rows[min(height - 1, y + dy)][x * 3:x * 3 + 3] = colour
    raw = b"".join(b"\x00" + bytes(row) for row in rows)
    def chunk(tag, data):
        body = tag + data
        return struct.pack(">I", len(data)) + body + struct.pack(">I", zlib.crc32(body))
    header = struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0)
    with open(path, "wb") as f:
        f.write(b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", header))
        f.write(chunk(b"IDAT", zlib.compress(raw, 6)) + chunk(b"IEND", b""))


def pdf(path, streams, width=612, height=792):
    """A PDF of letter pages whose content streams are given, one to a page, with Helvetica
    as /F1 for those that set text: a paper the reader can read with no TeX beside it."""
    kids = " ".join(f"{4 + 2 * index} 0 R" for index in range(len(streams)))
    bodies = [
        b"<< /Type /Catalog /Pages 2 0 R >>",
        f"<< /Type /Pages /Kids [{kids}] /Count {len(streams)} >>".encode(),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>",
    ]
    for index, stream in enumerate(streams):
        bodies.append(
            f"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {width} {height}] "
            f"/Resources << /Font << /F1 3 0 R >> >> /Contents {5 + 2 * index} 0 R >>".encode()
        )
        bodies.append(
            b"<< /Length " + str(len(stream)).encode() + b" >>\nstream\n" + stream + b"\nendstream"
        )
    out = bytearray(b"%PDF-1.4\n")
    offsets = []
    for number, body in enumerate(bodies, 1):
        offsets.append(len(out))
        out += f"{number} 0 obj\n".encode() + body + b"\nendobj\n"
    table = len(out)
    out += f"xref\n0 {len(bodies) + 1}\n0000000000 65535 f \n".encode()
    for offset in offsets:
        out += f"{offset:010d} 00000 n \n".encode()
    out += (
        f"trailer\n<< /Size {len(bodies) + 1} /Root 1 0 R >>\nstartxref\n{table}\n%%EOF\n".encode()
    )
    with open(path, "wb") as f:
        f.write(out)


def text_pdf(path, pages, width=612, height=792):
    """A paper whose pages say what's given: (x, y, points, words) from the page's top left,
    a line to a Tj, as the reader's test fixtures build them."""
    def escaped(words):
        return words.replace("\\", "\\\\").replace("(", "\\(").replace(")", "\\)")
    streams = [
        "".join(
            f"BT /F1 {size} Tf {x} {height - y} Td ({escaped(words)}) Tj ET\n"
            for (x, y, size, words) in page
        ).encode()
        for page in pages
    ]
    pdf(path, streams, width, height)


def scan_pdf(path, pages=1):
    """Pages that are only a picture, as a scan is: a grey sheet, and no text layer at all."""
    sheet = b"0.82 0.82 0.80 rg 24 24 564 744 re f\n0.55 0.55 0.53 rg 48 700 516 3 re f\n"
    pdf(path, [sheet] * pages)


def run_pair(run, cwd, env, timeout, peer):
    """Two independent terminal emulators on the same project and server. Keep
    both attached until the shot, and count a failure of either as a miss."""
    from concurrent.futures import ThreadPoolExecutor

    size, steps = peer
    with tempfile.TemporaryDirectory() as folder, ThreadPoolExecutor(max_workers=2) as pool:
        a, b = f"{folder}/a.txt", f"{folder}/b.txt"
        other = f"{folder}/other.json"
        with open(other, "w") as f:
            json.dump([*steps, ["sync", "shot"]], f)

        def start(script, text, partner, dimensions):
            command = [*run[:3], script, *run[4:]]
            settings = {**env, "TERM_SIZE": dimensions, "CELLIX_SCREEN_TEXT": text, "TERM_PEER": partner}
            return pool.submit(subprocess.run, command, cwd=cwd, env=settings, timeout=timeout,
                               capture_output=True, text=True)

        first = start(run[3], a, b, env["TERM_SIZE"])
        second = start(other, b, a, size)
        results = [first.result(), second.result()]
        return next((r for r in results if r.returncode), results[0])


def shoot(name, steps, *args, size="120x40", background=DARK, cwd=None, env=None, timeout=70,
          expect=None, setup_for=(), cellix=False, peer=None, after=()):
    """Runs one scene and writes `<name>.png` and `<name>.txt`, with `steps` run first. With
    `expect`, only once the screen says it.

    A scene starts with no `.cellix` in the project (`ROOT`): left by the scenes before, it
    showed as a folder in later pictures' Explorer, and a scene could stand on what another
    had left there. One whose caller has just written its own there says `cellix=True`. A
    scene that others stand on, as the workspaces' terminals the bar, the Inbox and a stopped
    tile show, names them in `setup_for`, and runs without a picture when only they're asked
    for."""
    # TOUR_ONLY=50-review,02-code retakes just those, for a quick look after a change.
    only = os.environ.get("TOUR_ONLY")
    listed = only.split(",") if only else []
    setup = bool(only) and name not in listed and any(other in listed for other in setup_for)
    if only and name not in listed and not setup:
        return
    if setup:
        print(f"setting up {name}", flush=True)
    index, SEEN[0] = SEEN[0], SEEN[0] + 1
    if not only and os.environ.get("TOUR_PART"):
        part, parts = (int(n) for n in os.environ["TOUR_PART"].split("/"))
        if min(index * parts // SCENES_IN_ALL, parts - 1) != part - 1:
            return
    if os.environ.get("TOUR_LIST"):
        print(name, flush=True)
        return
    # Even the top of the paper requests drawings in the background.
    # Seed this scene's isolated home before that first request, including
    # when only the algorithm or the tracked changes are retaken.
    if name in ("54-paper-pdf", "109-problem-ask") or (
        not CELLS and name.startswith(("77-paper-", "78-paper-", "79-paper-",
                                       "80-paper-drawn", "82-paper-"))
        and name != "80-paper-drawn-no-latex"
    ):
        scene_home.seed_tex(package_cache, HOME)
    expect = expect or EXPECT.get(name)
    if CELLS and name == "64-transcript-tab-hover":
        # The tooltip covers the stand-in's prompt on a cell terminal.
        # Its start step has already checked the live stand-in.
        expect = "Context 124k of 1M (12%)"
    if CELLS and name in ("m1-agent-names", "m1-agent-names-light"):
        expect = "… (2)"
    waited = [["until", expect]] if expect else []
    # A scene run only for what it leaves has its picture taken where nobody looks.
    shots = tempfile.mkdtemp(prefix="cx-setup") if setup else out
    script = [*steps, *waited, ["wait", 0.3], ["shot", f"{shots}/{name}.png"]]
    if peer:
        script.append(["sync", "shot"])
    script.extend(after)
    # A picture from an earlier tour mustn't stand in for one this tour didn't take. One run
    # only as another's setup takes none, so its earlier picture stays: deleted here, w0-notes,
    # w0-api-server and w0-infra went from a tour when 142-inbox-find was taken again.
    for old in (f"{out}/{name}.png", f"{out}/{name}.txt", f"{out}/{name}.glyphs"):
        if os.path.exists(old) and not setup:
            os.unlink(old)
    with tempfile.NamedTemporaryFile("w", suffix=".json", delete=False) as f:
        json.dump(script, f)
    extra = env or {}
    if CELLS:
        extra = {**extra, "CELLIX_TIER": "cells"}
    # Each scene gets a cache of its own, so tabs, carets and staged files one scene leaves
    # aren't restored into the next. Sessions need a host, whose socket needs a short path.
    own_cache = None if "XDG_CACHE_HOME" in extra else tempfile.mkdtemp(prefix="cx")
    # A previous window's server may still be listening on this project's
    # socket. Only the scenes sharing a cache should share a server. An
    # explicit socket root (for instance a helper's) still takes precedence.
    if own_cache:
        extra = {**extra, "XDG_CACHE_HOME": own_cache}
    extra = {"TMPDIR": extra["XDG_CACHE_HOME"], **extra}
    # What the scenes before left in a cache that has gone since, as a `with` block's has.
    CACHES.end_gone()
    CACHES.track(extra["XDG_CACHE_HOME"])
    ours = os.path.realpath(cwd or ROOT) == os.path.realpath(ROOT) and not cellix
    said = tempfile.NamedTemporaryFile(suffix=".txt", delete=False)
    said.close()
    env = {
        **os.environ,
        "CELLIX_SCREEN_TEXT": said.name,
        # A stand-in, so no picture has the name of the machine it was taken on.
        "CELLIX_MACHINE": "dev-box",
        # A scene's PATH is complete. A login-shell probe on a minimal
        # PATH would put the host's Homebrew and real agents back in.
        "CELLIX_SHELL_PATH": "read",
        # And a plain shell with a plain prompt, so none has a login or a host in a terminal.
        "SHELL": "/bin/sh",
        "PS1": "$ ",
        "ENV": "",
        "HOME": HOME,
        # A stand-in login too: a card that names it (104's `loginctl enable-linger`) shows it.
        "USER": "dev",
        "LOGNAME": "dev",
        "TERM_SIZE": size,
        # At 14 pt and the new 100%, a 17 x 36 terminal cell becomes
        # 19 x 40. An airy row is 56 px. The terminal still reports its
        # physical cell, and the script names columns and rows in Cellix.
        **(
            {}
            if "CELLIX_TIER" in extra
            else {
                "TERM_COLUMN": "19",
                "TERM_ROW": os.environ.get("TOUR_ROW", "56"),
                "CELLIX_ROW_FIT": "1" if "TOUR_ROW" in os.environ else "0",
            }
        ),
        "TERM_BG": background,
        "TERM_PADDING": "10x24",
        # The caret held still, so it's in every picture of it, half a second away or not.
        # Settings still shows Cursor blinking on, as a person's does.
        "CELLIX_CURSOR_BLINK": "0",
        **extra,
    }
    env.pop("CLAUDE_CONFIG_DIR", None)
    # term.py stands for a person's Ghostty, so the tiles go as files it reads, as they do
    # there, even when an agent runs the tour from inside Claude Code.
    env.pop("CLAUDECODE", None)
    # By its own path, so a scene can have a PATH of its own.
    run = [sys.executable, "-I", f"{here}/term.py", f.name, binary, *args]
    # What the scene is taken from, so a picture the same as the last scene's is only wrong
    # when they were meant to differ.
    taken_from = json.dumps([steps, args, size, background], default=str)
    # Taken once more if it misses, or if its picture is of no screen or the last one's: a
    # loaded machine can lose a scene its place, and one that misses twice is worth a
    # person's look.
    for attempt in ("first", "second"):
        if ours:
            shutil.rmtree(f"{ROOT}/.cellix", ignore_errors=True)
        try:
            if peer:
                done = run_pair(run, cwd or ROOT, env, timeout, peer)
            else:
                done = subprocess.run(run, cwd=cwd or ROOT, env=env, timeout=timeout, capture_output=True, text=True)
            missing = not setup and not os.path.exists(f"{shots}/{name}.png")
            why = None
            if name == "80-paper-drawn-no-latex" and not done.returncode and not missing:
                # The note is proportional text. Check the reason the page
                # is showing under its source before discarding the cache.
                figures = Path(env["XDG_CACHE_HOME"], "cellix", "figures")
                if not any(f.read_text() == "LaTeX isn't installed" for f in figures.glob("*.slow")):
                    why = ["no-LaTeX scene did not exercise the missing engine"]
            if done.returncode or missing:
                output = (done.stderr.strip() or done.stdout.strip()).splitlines()
                why = output[-3:] or [f"terminal driver exited {done.returncode} without a picture"]
        except subprocess.TimeoutExpired:
            why = [f"took more than {timeout} seconds"]
        if setup:
            shutil.rmtree(shots, ignore_errors=True)
            break
        if why is None and os.path.exists(f"{out}/{name}.png"):
            looked = wrong(name, taken_from)
            why = [looked] if looked else None
            if looked:
                # A picture of the wrong screen isn't left to stand for the right one.
                for bad in (f"{out}/{name}.png", f"{out}/{name}.txt", f"{out}/{name}.geom",
                            f"{out}/{name}.glyphs"):
                    if os.path.exists(bad):
                        os.unlink(bad)
        if why is None:
            break
        print(f"retaking {name}: {' '.join(why)}" if attempt == "first" else f"missed twice: {name}", flush=True)
        if own_cache:
            # A retake starts afresh too: kept in the cache, what the first try left (a tab,
            # the folder's consent to agents starting agents) changed what the second showed.
            leftovers.end_hosts(own_cache)
            shutil.rmtree(own_cache, ignore_errors=True)
            previous = own_cache
            own_cache = tempfile.mkdtemp(prefix="cx")
            CACHES.track(own_cache)
            if env.get("TMPDIR") == previous:
                env["TMPDIR"] = own_cache
            env["XDG_CACHE_HOME"] = own_cache
    os.unlink(f.name)
    for left in (said.name, said.name[:-4] + ".new", said.name[:-4] + ".rows", said.name[:-4] + ".cols"):
        if os.path.exists(left):
            os.unlink(left)
    if own_cache:
        leftovers.end_hosts(own_cache)
        shutil.rmtree(own_cache, ignore_errors=True)
    if setup:
        return
    if why is None and os.path.exists(f"{out}/{name}.png"):
        Path(out, name + ".miss").unlink(missing_ok=True)
        LAST[0] = LAST[1]
        SHOT.append(name)
        note(name, None)
        print(name, flush=True)
    else:
        why = " ".join(why or ["no picture was written"])
        FAILED.append(name)
        note(name, why)
        print(f"FAILED {name}: {why}", flush=True)


def two_clients(scratch):
    """Both sizes see the edit and save question. Only one sees the context menu."""
    ready = [["until", "A bounded queue"], ["sync", "open"]]
    edit = [*ready, ["keys", "// Shared edit\r"], ["until", "Shared edit"]]
    watch = [*ready, ["until", "Shared edit"]]
    menu = [*edit, ["right", 60, 12], ["until", "Rename Symbol"], ["sync", "menu"]]
    plain = [*watch, ["sync", "menu"], ["gone", "Rename Symbol"]]
    save = [*edit, ["keys", CTRL("w")], ["until", "Save changes"]]
    asked = [*watch, ["until", "Save changes"]]
    for n, state, wide, small in [(322, "menu", menu, plain), (324, "save", save, asked)]:
        for i, size, steps, peer in [(0, "160x44", wide, ("100x34", small)),
                                      (1, "100x34", small, ("160x44", wide))]:
            scene = f"{n + i}-two-clients-{state}-{'small' if i else 'wide'}"
            if os.environ.get("TOUR_ONLY") and scene not in os.environ["TOUR_ONLY"].split(","):
                continue
            root = f"{scratch}/{scene}/queue"
            project(root)
            shoot(scene, steps, CODE_FILE, cwd=root, size=size, peer=peer)
    # The wide window says in its status bar, quietly, while nothing else is said, that the
    # small one has the workspace open too (#108). The small one's bar is the workspaces',
    # which has no room for status words.
    scene = "326-also-open"
    if not os.environ.get("TOUR_ONLY") or scene in os.environ["TOUR_ONLY"].split(","):
        root = f"{scratch}/{scene}/queue"
        project(root)
        shoot(scene, [["until", "A bounded queue"], ["until", "Also open in"]], CODE_FILE,
              cwd=root, size="160x44", peer=("100x34", [["until", "A bounded queue"]]))
    scene = "326-also-open-state"
    if not os.environ.get("TOUR_ONLY") or scene in os.environ["TOUR_ONLY"].split(","):
        root = f"{scratch}/{scene}/queue"
        project(root)
        shoot(scene, [["until", "A bounded queue"], ["until", "Also open in"]], CODE_FILE,
              cwd=root, size="160x44", env={"CELLIX_STATE": "on"},
              peer=("100x34", [["until", "A bounded queue"]]))


def server_notices(scratch):
    """Use a separate folder for each server, with the same project in each."""
    only = os.environ.get("TOUR_ONLY")
    # A stand-in for the Cellix a restart starts, which says its version: replaced while the
    # window runs by a newer one, as `brew upgrade` replaces it (#116).
    installed = f"{scratch}/installed/cellix"
    os.makedirs(os.path.dirname(installed), exist_ok=True)

    def stand_in(version):
        return f"printf '#!/bin/sh\\necho cellix {version}\\n' > {installed}.new && " \
               f"chmod +x {installed}.new && mv {installed}.new {installed}"

    subprocess.run(stand_in("0.0.1"), shell=True, check=True)
    upgraded = [["until", "queue.rs"], ["wait", 2.5], ["run", stand_in("0.99.0")],
                ["until", "0.99.0"]]
    update = {"CELLIX_INSTALLED_FOR_TEST": installed}
    for number, name, extra, steps, expect, size, background in [
        (320, "server-version", {"CELLIX_WIRE_MAJOR_FOR_TEST": "0", "CELLIX_VERSION_FOR_TEST": "0.39.0"}, [], "Restart Workspace",
         "150x44", DARK),
        (321, "server-stopped", {"CELLIX_SERVER_PANIC_FOR_TEST": "1"},
         [["until", "queue.rs"], ["wait", 0.8], ["keys", "x"],
          ["until", "Restarted"],
          ["keys", "x"]], "It stopped again", "150x44", DARK),
        (322, "server-log", {"CELLIX_SERVER_PANIC_FOR_TEST": "1"},
         [["until", "queue.rs"], ["wait", 0.8], ["keys", "x"],
          ["until", "Restarted"], ["keys", "x"], ["until", "It stopped again"],
          ["click", ["Show Log", 3, 0 if CELLS else -0.5]]], "Hide Log", "150x44", DARK),
        (326, "server-update", update, upgraded, "0.99.0", "150x44", DARK),
        (327, "server-update-hover-light", update,
         [*upgraded, ["move", ["0.99.0"]], ["wait", 0.5]], "0.99.0",
         "150x44", "eff1f5"),
        (328, "server-update-narrow", update, upgraded, "0.99.0", "90x30", DARK),
    ]:
        looks = [("", background)]
        if number in (320, 321):
            looks.append(("-light", "eff1f5"))
        for suffix, ground in looks:
            scene = f"{number}-{name}{suffix}"
            if only and scene not in only.split(","):
                continue
            root = f"{scratch}/{name}{suffix}"
            project(root)
            if extra is update:
                subprocess.run(stand_in("0.0.1"), shell=True, check=True)
            shoot(scene, steps, CODE_FILE, cwd=root, expect=expect, size=size, background=ground,
                  env={"CELLIX_SERVER": "process", "CELLIX_APART": "session", **extra})


def workspaces(scratch):
    """Work left running in other projects, as the bar along the bottom shows it, and what
    stopped with the machine. Sessions need a host, whose socket needs a short path."""
    cache = tempfile.mkdtemp(prefix="cx")
    # Claude Code is a stand-in on PATH that says so and waits. Its news below comes through
    # Cellix's real hook to its tab: an agent with no tab here isn't listed, counted or shown.
    tools = f"{scratch}/space-bin"
    os.makedirs(tools)
    with open(f"{tools}/claude", "w") as f:
        f.write("#!/bin/sh\nprintf 'claude (stand-in)\\n'\nexec sleep 600\n")
    os.chmod(f"{tools}/claude", 0o755)
    space = {"env": {"XDG_CACHE_HOME": cache, "SHELL": "/bin/sh", "PATH": f"{tools}:{os.environ['PATH']}"}}
    others = {}
    for name in ["api-server", "infra", "notes"]:
        others[name] = f"{scratch}/{name}"
        os.makedirs(others[name])
        with open(f"{others[name]}/README.md", "w") as f:
            f.write(f"# {name}\n")
    terminal = [["keys", CTRL("j")], ["wait", 1.0]]
    claude = [*command("Open Claude Code", F1), ["until", "stand-in"], ["wait", 0.4]]
    # Each waits for what its terminal was told before going on, so one whose keys never
    # landed fails rather than leave a picture of the welcome page: w0-infra's did once, and
    # passed.
    # Every later scene here stands on what these three leave, and they run for any of them.
    group = ["145-bell-news", "145-bell-news-light", "100-workspaces", "146-bell-needs-you",
             "146-bell-needs-you-light", "146-state-bell-needs-you", "146-state-bell-needs-you-light",
             "105-new-workspace-hover", "106-folder-finder", "107-folder-path",
             "107-folder-create", "107-folder-create-light", "107-folder-cant",
             "101-workspace-hover", "140-notifications", "141-notifications-hover",
             "142-notifications-filter", "143-workspaces", "143-workspaces-light", "144-workspaces-narrow",
             "147-settings-foot-workspaces", "147-settings-foot-two-rows", "147-settings-foot-one-row",
             "102-stopped-card", "103-running-here", "104-logout-card"]
    # Notes had a terminal when the machine went down.
    shoot("w0-notes", [*terminal, ["keys", "echo building the index\r"], ["wait", 0.5]],
          cwd=others["notes"], expect="building the index",
          setup_for=group, **space)
    subprocess.run(["pkill", "-9", "-f", cache])
    # api-server's terminal is busy, beside its agent; infra's is back at its prompt, beside
    # the agent that's about to finish its turn.
    shoot("w0-api-server", [*terminal, ["keys", "sleep 300\r"], ["until", "sleep 300"], ["wait", 0.5],
                            *claude], cwd=others["api-server"], setup_for=group, **space)
    shoot("w0-infra", [*terminal, ["keys", "echo deployed\r"], ["until", "deployed"], ["wait", 0.5],
                       *claude], cwd=others["infra"], setup_for=group, **space)

    def hook(kind, root, **fields):
        stdin = json.dumps({"session_id": "s1", "cwd": root, **fields})
        return ["run", f"'{binary}' hook {kind}", stdin]

    # Claude Code's permission hook, with what it asks, as a real one sends it.
    asking = hook("asks", others["api-server"], tool_name="Bash", tool_input={"command": "cargo publish"})
    told = [
        ["wait", 1.0],
        asking,
        hook("stop", others["infra"]),
        ["wait", 0.6],
    ]
    # The bell at the foot's right end, yellow while all that waits is finished turns, red
    # as soon as something needs the person: here an agent asking beside a finished turn.
    # Taken before any scene leaves an ask or a failed run waiting.
    news = [["wait", 1.0], hook("stop", others["api-server"]), hook("stop", others["infra"]), ["wait", 0.6]]
    shoot("145-bell-news", news, CODE_FILE, size="150x44", **space)
    shoot("145-bell-news-light", news, CODE_FILE, size="150x44", background="eff1f5", **space)
    shoot("100-workspaces", told, CODE_FILE, size="150x44", **space)
    shoot("146-bell-needs-you", told, CODE_FILE, size="150x44", **space)
    shoot("146-bell-needs-you-light", told, CODE_FILE, size="150x44", background="eff1f5", **space)
    # The same in a window on the state route, whose foot is drawn by the frame's code: the
    # branch, Workspaces, the bell red with the ask, Settings and Quit (#153).
    on_state = {"env": {**space["env"], "CELLIX_STATE": "on"}}
    shoot("146-state-bell-needs-you", told, CODE_FILE, size="150x44", **on_state)
    shoot("146-state-bell-needs-you-light", told, CODE_FILE, size="150x44", background="eff1f5",
          **on_state)
    # New Workspace stands after the four tiles. Where the tiles lead the status bar's row it's
    # a + alone, its words in its tip, so it's found by the + with a space after it: the
    # words were looked for, and the scenes never reached it.
    new_workspace = FOOT("+ ", 0)
    shoot("105-new-workspace-hover", [*told, ["move", *new_workspace], ["wait", 0.4]], CODE_FILE, size="150x44", **space)
    shoot("106-folder-finder", [*told, ["click", *new_workspace], ["wait", 0.6]], CODE_FILE, size="150x44", **space)
    shoot("107-folder-path", [*told, ["click", *new_workspace], ["keys", "../in"], ["wait", 0.6]], CODE_FILE,
          size="150x44", **space)
    # A path that names no folder yet offers to create it and open it, or says why it can't.
    create = [*told, ["click", *new_workspace], ["keys", "~/dev/newproj"], ["wait", 0.6]]
    shoot("107-folder-create", create, CODE_FILE, size="150x44", **space)
    shoot("107-folder-create-light", create, CODE_FILE, size="150x44", background="eff1f5", **space)
    shoot("107-folder-cant", [*told, ["click", *new_workspace], ["keys", "./Cargo.toml/x"], ["wait", 0.6]],
          CODE_FILE, size="150x44", **space)
    # A tile's name is cut short in the screen's text by the words after it, so less is asked for.
    shoot("101-workspace-hover", [*told, ["move", *FOOT("infr")], ["wait", 0.4]], CODE_FILE, size="150x44", **space)
    # What waits everywhere, in the layer above the workspaces, from the bell: an agent asking,
    # a finished turn, a failed run.
    failed = hook("tool-failed", others["api-server"], tool_input={"command": "cargo test orders"},
                  tool_response={"stdout": "test refunds::rejects_twice ... FAILED\ntest result: FAILED. 13 passed; 1 failed"})
    # The agent's run fails, and then it asks again: news of a tool it ran after asking says
    # the ask was answered, so it asks last.
    inbox = [*told, failed, ["wait", 0.3], asking, ["wait", 0.6], ["click", *FOOT("◬", 0)],
             ["until", "NEEDS YOU"], ["wait", 0.8]]
    shoot("140-notifications", inbox, CODE_FILE, size="150x44", **space)
    # The pointer on the failed run: its button says what a press does.
    shoot("141-notifications-hover", [*inbox, ["move", *ON("tests failed")], ["wait", 0.4]], CODE_FILE,
          size="150x44", **space)
    # Only what needs you, and the list of workspaces to show one's from.
    shoot("142-notifications-filter", [*inbox, ["click", *ON("Needs you")], ["wait", 0.4],
                                       ["click", *ON("Every")], ["wait", 0.6]],
          CODE_FILE, size="150x44", **space)
    # Every workspace on the machine, from the bar's item before Compass's and the bell: three
    # open, the one that stopped with the machine, and a new one's card.
    every = [*told, ["click", *FOOT("⊞", 0)], ["until", "Every folder"], ["wait", 0.8]]
    shoot("143-workspaces", every, CODE_FILE, size="150x44", **space)
    shoot("143-workspaces-light", every, CODE_FILE, size="150x44", background="eff1f5", **space)
    # Narrow, two cards to a row.
    shoot("144-workspaces-narrow", [*told, *command("Show Workspaces"), ["until", "New Workspace"],
                                    ["wait", 0.8]], CODE_FILE, size="100x40", **space)
    # How busy the machine is and whose work it is, on a made-up reading (#381): short of
    # memory, calm, fourteen workspaces, what the system doesn't say, narrow, and the question
    # before a job is stopped.
    machine = lambda name: {"env": {**space["env"], "CELLIX_SCENE_MACHINE": name}}
    seen = [*command("Show Machine"), ["until", "Everything else"], ["wait", 0.8]]
    shoot("381-machine", seen, CODE_FILE, size="160x48", **machine("short"))
    shoot("381-machine-light", seen, CODE_FILE, size="160x48", background="eff1f5", **machine("short"))
    shoot("381-machine-narrow", [*command("Show Machine"), ["until", "Disk"], ["wait", 0.8]],
          CODE_FILE, size="72x44", **machine("short"))
    shoot("381-machine-calm", seen, CODE_FILE, size="160x44", **machine("calm"))
    # A Linux box, sessions in no workspace and memory that wasn't read (#390).
    whole = [*command("Show Machine"), ["until", "not placed"], ["wait", 0.8]]
    shoot("390-machine-whole", whole, CODE_FILE, size="160x48", **machine("whole"))
    shoot("390-machine-whole-light", whole, CODE_FILE, size="160x48", background="eff1f5",
          **machine("whole"))
    shoot("390-machine-whole-narrow", [*command("Show Machine"), ["until", "Disk"], ["wait", 0.8]],
          CODE_FILE, size="72x44", **machine("whole"))
    shoot("390-machine-whole-cpu", [*whole, ["keys", "c"], ["until", "Idle"], ["wait", 0.6]],
          CODE_FILE, size="160x48", **machine("whole"))
    # So many workspaces that the last row, "Everything else", is under the fold.
    shoot("381-machine-many", [*command("Show Machine"), ["until", "atlas"], ["wait", 0.8]],
          CODE_FILE, size="160x48", **machine("many"))
    shoot("381-machine-unknown", seen, CODE_FILE, size="160x48", **machine("unknown"))
    # The keyboard picks harbor, its agent and its test, and Enter asks.
    ask = [*seen, ["keys", "\x1b[B\x1b[B\x1b[B\r"], ["until", "Keep Running"], ["wait", 0.6]]
    shoot("381-machine-ask", ask, CODE_FILE, size="160x48", **machine("short"))
    shoot("381-machine-ask-light", ask, CODE_FILE, size="160x48", background="eff1f5", **machine("short"))
    # An area's tip, the keyboard on a job's row (wide and narrow), the picture by CPU, and the
    # page as it first comes out, with nothing to stop.
    pick = ["keys", "\x1b[B\x1b[B\x1b[B"]
    shoot("381-machine-point", [*seen, ["move", ["Free"]], ["wait", 0.6]], CODE_FILE,
          size="160x48", **machine("short"))
    shoot("381-machine-picked", [*seen, pick, ["wait", 0.6]], CODE_FILE, size="160x48",
          **machine("short"))
    shoot("381-machine-narrow-picked",
          [*command("Show Machine"), ["until", "Disk"], pick, ["wait", 0.6]], CODE_FILE,
          size="72x44", **machine("short"))
    shoot("381-machine-cpu", [*seen, ["keys", "c"], ["until", "Idle"], ["wait", 0.6]], CODE_FILE,
          size="160x48", **machine("short"))
    shoot("381-machine-seeing", seen, CODE_FILE, size="160x48", **machine("seeing"))
    # More names than the question says at once, before and after the rest are asked for.
    shoot("381-machine-ask-many", ask, CODE_FILE, size="160x48", **machine("tools"))
    shoot("381-machine-ask-all", [*ask, ["click", ["and 3 more"]], ["wait", 0.6]], CODE_FILE,
          size="160x48", **machine("tools"))
    # Why a job has no Stop, on its row picked, and narrow in its box.
    dev = ["keys", "\x1b[B\x1b[B\x1b[B\x1b[B"]
    shoot("381-machine-why", [*seen, dev, ["wait", 0.6]], CODE_FILE, size="160x48",
          **machine("short"))
    shoot("381-machine-why-narrow",
          [*command("Show Machine"), ["until", "Disk"], dev, ["wait", 0.6]], CODE_FILE,
          size="72x44", **machine("short"))

    # What came of a stop, on the status row and in Notifications. A stand-in sends no signal:
    # it lets the order go (`go`) and says job 10, the test, still runs (`runs`).
    def stopping():
        folder = tempfile.mkdtemp(prefix="cx-stop")
        atexit.register(shutil.rmtree, folder, ignore_errors=True)
        Path(folder, "go").write_text("")
        Path(folder, "runs").write_text("10")
        env = {**space["env"], "CELLIX_SCENE_MACHINE": "short", "CELLIX_STOP_STAND_IN": folder}
        return {"env": env}

    yes = ["keys", "\x1b[C\r"]
    still = [*ask, yes, ["until", "Still runs"], ["wait", 0.6]]
    shoot("381-machine-stopped", still, CODE_FILE, size="160x48", **stopping())
    shoot("381-machine-stopped-narrow",
          [*command("Show Machine"), ["until", "Disk"], ["keys", "\x1b[B\x1b[B\x1b[B\r"],
           ["until", "Keep Running"], ["wait", 0.6], yes, ["until", "Still runs"], ["wait", 0.6]],
          CODE_FILE, size="72x44", **stopping())
    shoot("381-machine-stopped-news",
          # The tab's count stands in its word's cells, so the click is by the word's start.
          # A row's button is drawn under the pointer alone.
          [*still, ["click", ["Notificati"]], ["until", "Still runs"],
           ["move", ["Still runs"]], ["until", "Open Machine"], ["wait", 0.6]],
          CODE_FILE, size="160x48", **stopping())
    # The other job's ends: said in passing, with no row.
    build = ["keys", "\x1b[B\x1b[B\x1b[B\x1b[B\x1b[B\x1b[B\r"]
    shoot("381-machine-ended",
          [*seen, build, ["until", "Keep Running"], ["wait", 0.6], yes, ["until", "Ended: "],
           ["wait", 0.6]], CODE_FILE, size="160x48", **stopping())
    # A much larger charge than the resident size, identified separately.
    shoot("381-machine-over", [*command("Show Machine"), ["until", "footprint"], ["wait", 0.8]],
          CODE_FILE, size="160x48", **machine("over"))
    # The sign on the bar, the page put away, and pointed at.
    put_away = [*seen, ["keys", "\x1b"], ["until", "Memory sh"], ["wait", 0.6]]
    shoot("381-machine-sign", put_away, CODE_FILE, size="160x44", **machine("short"))
    shoot("381-machine-sign-tip", [*put_away, ["move", ["Memory sh"]], ["wait", 0.6]],
          CODE_FILE, size="160x44", **machine("short"))
    # Settings on the foot beside the workspaces, pointed at, on the status bar's row over the
    # workspaces' own (four tiles and Resume take a row of their own even at 170 columns;
    # 13-settings-hover has them sharing the status bar's row), wide and narrower.
    gear = [*told, ["move", *FOOT(SETTINGS_MARK, 0)], ["wait", 0.6]]
    shoot("147-settings-foot-workspaces", gear, CODE_FILE, size="170x44", **space)
    shoot("147-settings-foot-two-rows", gear, CODE_FILE, size="100x40", **space)
    # Wide enough that the tiles share the status bar's row: a foot of one row, with the lit
    # chip at its right end, which stands 6 px clear of the window's foot (#190, after #159).
    shoot("147-settings-foot-one-row", gear, CODE_FILE, size="240x44", **space)
    # Its tile brings back what stopped, with what it last showed.
    # Click the stopped tile directly. Repeated PageDown lands in a live
    # shell when focus follows the first switch.
    shoot("102-stopped-card", [["until", "stopped"], ["click", *FOOT("notes")],
                                ["wait", 1.0]], CODE_FILE, size="150x44", **space)
    # Several stopped: all come back or close with one press. In a cache of its own, so the
    # bar's tiles above stay the four they are.
    apart = tempfile.mkdtemp(prefix="cx")
    several = {"cwd": others["notes"], "env": {**space["env"], "XDG_CACHE_HOME": apart}}
    shown = ["102-stopped-several", "102-stopped-several-light", "102-stopped-several-narrow"]
    shoot("w0-several", [*terminal, ["keys", "echo building the index\r"], ["wait", 0.5], *claude],
          expect="stand-in", setup_for=shown, **several)
    subprocess.run(["pkill", "-9", "-f", apart])
    for name, size, look in zip(shown, ["150x44", "150x44", "90x40"], [{}, {"background": "eff1f5"}, {}]):
        shoot(name, [["until", "Close All"], ["wait", 0.6]], size=size, **look, **several)
    subprocess.run(["pkill", "-9", "-f", apart])
    shutil.rmtree(apart, ignore_errors=True)
    # Started at home, nothing is open yet: what's running comes first.
    shoot("103-running-here", [["wait", 1.0]], cwd=HOME, size="150x44", **space)
    lingering = {"env": {**space["env"], "CELLIX_LOGOUT_STOPS": "1"}}
    shoot("104-logout-card", [*terminal, ["wait", 0.6]], CODE_FILE, size="150x44", **lingering)
    if os.environ.get("TOUR_KEEP"):
        print("kept", cache, flush=True)
        return
    subprocess.run(["pkill", "-9", "-f", cache])
    shutil.rmtree(cache, ignore_errors=True)


# A stand-in for an agent that isn't installed: it says what it is and waits.
PLAIN_STANDIN = """#!/bin/sh
echo "A stand-in for $(basename "$0")"
exec sleep 600
"""
# A stand-in for Copilot CLI: it runs the hooks Cellix set up for it, as Copilot CLI runs
# them, with what Copilot CLI's docs say it sends, then asks as Copilot would.
COPILOT_STANDIN = """#!/usr/bin/env python3
import json, os, subprocess, time
print("A stand-in for Copilot CLI, running the hooks Cellix set up", flush=True)
with open(os.path.expanduser("~/.copilot/hooks/cellix.json")) as f:
    hooks = json.load(f)["hooks"]
def run(event, **fields):
    said = json.dumps({"session_id": "cp-1", "cwd": os.getcwd(), **fields})
    subprocess.run(["sh", "-c", hooks[event][0]["bash"]], input=said.encode())
run("SessionStart", source="startup")
run("UserPromptSubmit", prompt="Publish the crate")
run("Notification", notification_type="permission_prompt", message="Allow cargo publish?")
print("Allow cargo publish? (y/n)", flush=True)
time.sleep(600)
"""
# A stand-in for Kiro CLI: 3.5.0 when asked, and started, it runs the hooks Cellix set up for
# it as Kiro CLI runs a command hook, by its trigger, with the event's JSON on its input and
# the prompt in USER_PROMPT, then asks leave to run something.
KIRO_STANDIN = """#!/usr/bin/env python3
import json, os, subprocess, sys, time
if sys.argv[1:] == ["--version"]:
    print("kiro-cli 3.5.0")
    sys.exit(0)
print("Kiro CLI stand-in running Cellix hooks", flush=True)
with open(os.path.expanduser("~/.kiro/hooks/cellix.json")) as f:
    hooks = {hook["trigger"]: hook["action"]["command"] for hook in json.load(f)["hooks"]}
def run(event, prompt="", **fields):
    said = json.dumps({"hook_event_name": event, "cwd": os.getcwd(),
                       "session_id": "f2946a26-3735-4b08-8d05-c928010302d5", **fields})
    subprocess.run(["sh", "-c", hooks[event]], input=said.encode(),
                   env={**os.environ, "USER_PROMPT": prompt})
run("SessionStart")
run("UserPromptSubmit", prompt="Refund route for unpaid orders")
run("PermissionRequest", tool_name="execute_bash", tool_input={"command": "cargo publish"},
    permission={"capability": "shell", "command": "cargo publish"})
print("Allow cargo publish? [y/n/t]", flush=True)
time.sleep(600)
"""

RUN = """use crate::queue::{Full, Queue};

/// Loads the jobs and queues as many as fit.
pub fn run(path: &Path) -> usize {
    let mut queue = Queue::new(8);
    let jobs = load_jobs(path);
    let mut sent = 0;
    for job in jobs {
        if let Err(full) = queue.push(job) {
            log(Level::Warn, "queue is full");
            break;
        }
        sent += 1;
    }
    sent
}
"""


def code_intelligence(scratch):
    """Go to Symbol, signature help and inlay hints, from a scripted server that answers at
    once, in a project of their own so other scenes keep no server."""
    root = f"{scratch}/lang"
    os.makedirs(f"{root}/src")
    os.makedirs(f"{root}/.cellix")
    more = CODE.replace("    }\n}\n", """    }

    pub fn pop(&mut self) -> Option<T> {
        self.items.pop_front()
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_full(&self) -> bool {
        self.items.len() == self.limit
    }
}

/// Returned when the queue is full.
pub struct Full;
""")
    files = {"src/queue.rs": more, "src/run.rs": RUN, "Cargo.toml": '[package]\nname = "queue"\n',
             "src/jobs.rs": "pub fn push_job() {}\npub fn pushes_until_full() {}\npub const PUSH_LIMIT: usize = 8;\n"}
    for name, text in files.items():
        with open(f"{root}/{name}", "w") as f:
            f.write(text)
    server = {"language_servers": {"Rust": ["python3", "-I", f"{here}/fake_lsp.py"]}}
    with open(f"{root}/.cellix/settings.json", "w") as f:
        json.dump(server, f)
    git(root, "init", "-q", "-b", "main")
    git(root, "add", "-A")
    git(root, "commit", "-qm", "First")
    symbols = [["wait", 1.0], ["keys", "\x1b[111;6u"], ["wait", 1.0]]
    down = [["keys", "\x1b[B"]] * 5
    for name, query, words, extra in [
        ("120-state-symbols", "@", "structs (", {}),
        ("121-state-typed-symbol", "@pu", "methods (", {"background": "eff1f5"}),
        ("122-state-workspace-symbols", "#push", "push_job", {"size": "90x32"}),
    ]:
        shoot(name, [["wait", 1.0], ["keys", CTRL("p")], ["until", "Search files"], ["keys", query],
                     ["until", words], ["wait", 0.4]], "src/queue.rs", cwd=root, env={"CELLIX_STATE": "on"}, **extra)
    shoot("120-go-to-symbol", [*symbols, *down, ["wait", 0.5]], "src/queue.rs", cwd=root)
    shoot("121-go-to-symbol-typed", [*symbols, ["keys", "pu"], ["wait", 0.5]], "src/queue.rs", cwd=root)
    shoot("122-workspace-symbols", [["wait", 1.0], ["keys", CTRL("t")], ["keys", "push"], ["wait", 1.0]],
          "src/queue.rs", cwd=root)
    typing = [["wait", 1.0], ["keys", CTRL("l")], ["keys", "19\r"], ["keys", "\x1b[F"],
              ["keys", "\r"], ["keys", "self.items.insert(0, "], ["wait", 1.0]]
    shoot("123-signature-help", typing, "src/queue.rs", cwd=root)
    for name, key, words, extra in [
        ("123-state-next-problem", "\x1b[19~", "Unused field", {}),
        ("123-state-previous-problem", "\x1b[19;2~", "Missing comma", {"background": "eff1f5"}),
        ("123-state-problem-compact", "\x1b[19~", "Unused field", {"size": "84x32"}),
        ("123-frame-next-problem", "\x1b[19~", "Unused field", {}),
    ]:
        env = {"FAKE_LSP_PROBLEMS": "1", "CELLIX_STATE": "on" if "state" in name else "off"}
        shoot(name, [["wait", 1.5], ["keys", key], ["until", words], ["wait", 0.3]],
              "src/queue.rs", cwd=root, env=env, **extra)
    definition = [["wait", 1.0], ["click", *ON("Queue::new")], ["wait", 0.3]]
    f12 = [["keys", "\x1b[24~"]]
    for name, keys, extra in [
        ("123-state-definition", f12, {}),
        ("123-state-definition-compact", f12, {"size": "72x30"}),
        ("123-state-definition-palette", command("Go to Definition", F1), {"background": "eff1f5"}),
        ("123-frame-definition", f12, {}),
    ]:
        env = {"CELLIX_STATE": "on" if "state" in name else "off"}
        shoot(name, [*definition, *keys, ["until", "pub struct Queue"], ["until", "Ln 5, Col 12"], ["wait", 0.4]],
              "src/run.rs", cwd=root, env=env, **extra)
    shoot("123-state-definition-none", [["wait", 1.0], *f12, ["until", "No definition found here"]],
          "src/queue.rs", cwd=root, env={"CELLIX_STATE": "on"})
    on_word = [["wait", 1.0], ["click", *ON("Queue::new")], ["wait", 0.3]]
    for what, steps, words in [
        ("hover", [["wait", 1.0], ["move", *ON("Queue::new")]], "Jobs in the order"),
        ("references", [*on_word, *command("Go to References", F1)], "results in"),
        ("rename", [*on_word, *command("Rename Symbol", F1)], "Rename to"),
        ("quick-fix", [*on_word, ["keys", "\x1b[46;5u"]], "Generate"),
        ("code-menu", [["wait", 1.0], ["right", *ON("Queue::new")]], "Quick Fix"),
    ]:
        for route in ("state", "frame"):
            env = {"CELLIX_STATE": "on" if route == "state" else "off"}
            shoot(f"126-{route}-{what}", [*steps, ["until", words], ["wait", 0.5]], "src/run.rs", cwd=root,
                  env=env)
    shoot("126-state-hover-light", [["wait", 1.0], ["move", *ON("Queue::new")], ["until", "Jobs in the order"],
                                    ["wait", 0.5]], "src/run.rs", cwd=root, env={"CELLIX_STATE": "on"},
          background="eff1f5")
    for route in ("state", "frame"):
        env = {"CELLIX_STATE": "on" if route == "state" else "off"}
        shoot(f"127-{route}-signature", [*typing, ["until", "index: usize"], ["wait", 0.4]], "src/queue.rs",
              cwd=root, env=env)
        shoot(f"127-{route}-hints", [["wait", 1.5], ["until", "run.rs"]], "src/run.rs", cwd=root, env=env)
    shoot("127-state-hints-light", [["wait", 1.5], ["until", "run.rs"]], "src/run.rs", cwd=root,
          env={"CELLIX_STATE": "on"}, background="eff1f5")
    search = [*command("Find in Project", F1), ["until", "SEARCH"], ["keys", "push"], ["until", "results"]]
    for name, keys, extra in [
        ("12-state-search", search, {}),
        ("12-state-search-switches", [*search, ["keys", "\x1bw"], ["wait", 0.6]], {"background": "eff1f5"}),
        ("12-state-search-replace", [*search, ["keys", "\t"], ["keys", "enqueue"]], {}),
        ("12-state-search-compact", search, {"size": "54x28"}),
        ("12-state-search-pick", [*search, ["click", *ON("push_job")], ["until", "jobs.rs"], ["wait", 0.4]], {}),
    ]:
        shoot(name, keys, "src/run.rs", cwd=root, env={"CELLIX_STATE": "on"}, **extra)
    # Exercise the built-in parser even on hosts where "vim" normally starts Neovim.
    path = os.pathsep.join(part for part in os.environ["PATH"].split(os.pathsep)
                           if not os.path.isfile(os.path.join(part, "nvim")))
    for mode, keys, words, size in [
        ("normal", "4j2w", "Col 12", "120x32"),
        ("insert", "4jA", "INSERT", "80x24"),
        ("visual", "4j2wv4l", "VISUAL", "120x32"),
        ("command", "4j2w:w", ":w", "80x24"),
    ]:
        name = f"02-state-vim-{mode}"
        if os.environ.get("TOUR_ONLY") and name not in os.environ["TOUR_ONLY"].split(","):
            continue
        place = f"{scratch}/{name}"
        project(place)
        os.makedirs(f"{place}/.cellix", exist_ok=True)
        with open(f"{place}/.cellix/settings.json", "w") as f:
            json.dump({"keymap": "vim"}, f)
        shoot(name, [["until", "NORMAL"], ["keys", keys]], CODE_FILE, cwd=place,
              env={"CELLIX_STATE": "on", "PATH": path}, size=size, expect=words)
    for shape, size in [("wide", "120x32"), ("narrow", "54x22"), ("find", "54x22")]:
        name = f"02-state-wrap-{shape}"
        if os.environ.get("TOUR_ONLY") and name not in os.environ["TOUR_ONLY"].split(","):
            continue
        place = f"{scratch}/{name}"
        project(place)
        with open(f"{place}/{CODE_FILE}", "w") as f:
            f.write(CODE.replace("A bounded queue.",
                                 "A bounded queue lets workers finish the items already waiting when the producer "
                                 "shuts down. Callers can request another item until the queue is empty."))
        os.makedirs(f"{place}/.cellix", exist_ok=True)
        with open(f"{place}/.cellix/settings.json", "w") as f:
            json.dump({"word_wrap": True}, f)
        steps = [["until", "empty."]]
        if shape == "find":
            steps.extend([["keys", CTRL("f")], ["keys", "waiting"], ["until", "1 of 1"]])
        else:
            steps.append(["click", *ON("empty.")])
        shoot(name, [*steps, ["wait", 0.3]], CODE_FILE, cwd=place,
              env={"CELLIX_STATE": "on"}, size=size, expect="empty.")
    # A Markdown file as its page, on both routes: they're the same picture (#486).
    # A page's words are laid out by letter, so the steps wait for the status bar's.
    typing = [["keys", "\x1b[B"], ["keys", "Then measure. "], ["until", "84 words"]]
    find = [["keys", CTRL("f")], ["keys", "Cargo"], ["until", "1 of"]]
    # What the bar over it opens (#490), each found by its columns from the formula's button.
    tool = lambda right, words: [["click", *ON("Σ", right)], ["until", words]]
    menus = [("-styles", [["click", *ON("Heading 1", 2)], ["until", "Heading 3"]], "120x40", DARK),
             ("-symbols", tool(0, "Fraction"), "120x40", DARK),
             ("-table", [["click", *ON("Σ", 3)], ["move", *ON("Σ", 12, 5)], ["until", "columns"]], "120x40", DARK),
             ("-diagrams", tool(9, "Flowchart"), "120x40", DARK),
             ("-image", tool(6, "From This Project"), "120x40", DARK),
             ("-export", [["click", *ON("↓", 0)], ["until", "Export to Word"]], "120x40", DARK)]
    for shape, steps, size, ground in [("", [], "120x40", DARK), ("-light", [], "120x40", "eff1f5"),
                                       ("-narrow", [], "54x30", DARK), ("-typed", typing, "120x40", DARK),
                                       ("-find", find, "120x40", DARK), *menus]:
        for route in ["state", "frame"]:
            name = f"03-{route}-page{shape}"
            if os.environ.get("TOUR_ONLY") and name not in os.environ["TOUR_ONLY"].split(","):
                continue
            # A folder of one name on both, so nothing but the route differs.
            place = f"{scratch}/{name}/page"
            project(place)
            ready = "README.md" if shape == "-narrow" else "82 words"
            shoot(name, [["until", ready], ["wait", 1], *steps, ["wait", 0.5]], PAGE_FILE, cwd=place,
                  env={"CELLIX_STATE": "on" if route == "state" else "off"}, size=size,
                  background=ground)
    # Close a dirty tab by key or from the Search pane by mouse. Each terminal has
    # a separate project so the next one never inherits the previous edit.
    changed = [["until", "A bounded queue"], ["keys", "// Unsaved edit\r"], ["until", "Unsaved edit"]]
    close = [*changed, ["keys", CTRL("w")], ["until", "Save changes to"]]
    from_search = [*changed, *command("Find in Project", F1), ["until", "SEARCH"], ["keys", "queue"],
                ["until", "results"], ["click", *ON("●", 0)], ["until", "Save changes to"]]
    for name, keys, extra in [
        ("19-state-dialog", close, {}),
        ("19-state-dialog-small", close, {"size": "80x24"}),
        ("19-state-dialog-light", close, {"background": "eff1f5"}),
        ("19-state-close-search", from_search, {}),
        ("19-state-close-cancel", [*from_search, ["keys", "\x1b"], ["gone", "Save changes to"],
                                  ["until", "SEARCH"], ["until", "Unsaved edit"]], {"background": "eff1f5"}),
    ]:
        if os.environ.get("TOUR_ONLY") and name not in os.environ["TOUR_ONLY"].split(","):
            continue
        place = f"{scratch}/{name}"
        project(place)
        shoot(name, [*keys, ["wait", 0.4]], CODE_FILE, cwd=place, env={"CELLIX_STATE": "on"}, **extra)
    # Each workspace remembers its tracked files. Keep these choices separate.
    track = [*command("Toggle Track Changes", F1), ["until", "Track changes is on"]]
    # The page's words are painted, so the steps wait for no marks (#555).
    written = [*track, ["keys", "Revised "], ["wait", 1.0]]
    # "bridge", picked by its keys: down to its line, past a word, and across the next.
    replaced = [*track, ["keys", "\\e[B\\e[B\\e[1;5C\\e[1;6C"], ["wait", 0.5], ["keys", "station "], ["wait", 1.0]]
    for name, keys, extra in [
        ("71-state-track", track, {}),
        ("71-state-track-written", written, {}),
        ("71-state-track-replaced", replaced, {"background": "eff1f5"}),
        ("71-state-track-narrow", [*command("Toggle Track Changes", F1), ["until", "Track changes"],
                                   ["keys", "Revised "], ["wait", 1.0]], {"size": "64x28"}),
        ("71-state-track-next", [*written, *command("Next Change", F1), ["until", "Suggestion 1 of 1"]], {}),
        ("71-state-track-accept", [*written, *command("Accept Change", F1), ["until", "No suggestions left"]], {}),
        ("71-state-track-reject", [*written, *command("Reject Change", F1), ["until", "No suggestions left"]], {}),
    ]:
        place = f"{scratch}/{name}"
        os.makedirs(place, exist_ok=True)
        with open(f"{place}/report.md", "w") as f:
            f.write("Field notes\n\nThe bridge crosses the canal near the park.\n")
        shoot(name, keys, "report.md", cwd=place, env={"CELLIX_STATE": "on"}, **extra)
        # The editor's own, to compare with.
        if name in ("71-state-track-written", "71-state-track-replaced"):
            twin = name.replace("-state", "-frames")
            os.makedirs(f"{scratch}/{twin}", exist_ok=True)
            shutil.copy(f"{place}/report.md", f"{scratch}/{twin}/report.md")
            shoot(twin, keys, "report.md", cwd=f"{scratch}/{twin}", env={"CELLIX_STATE": "off"}, **extra)
    # Each project has its own threads, including when a scene resolves one.
    cards = [*command("Show Comments", F1), ["until", "What time"], ["wait", 0.4]]
    # In a proportional card the bold word has its own painted run.
    bridge = (ON("bridge", 0, 0, -1) + ON("bridge", 6, 0, -1) if CELLS else
              [["bridge", -0.5, 0, -1, True], ["bridge", 4.5, 0, -1, True]])
    # By the line's own run where it's painted: the word's letters are narrower than cells.
    passage = (lambda at: ON("bridge", at)) if CELLS else (lambda at: [["We reached", 11 + at * 0.75, 0, 0, True]])
    on_passage = [["until", "We reached"], ["drag", *passage(0), *passage(6)]]
    comment_menu = [*on_passage, ["right", *passage(2)], ["until", "Add Comment"]]
    new_comment = [*comment_menu, ["click", *ON("Add Comment")], ["until", "Enter sends"]]
    from_palette = [*on_passage, *command("Add Comment", F1), ["until", "Enter sends"]]
    typed_comment = [*new_comment, ["keys", "Which crossing?"], ["until", "Which crossing?"]]
    by_order = [*cards, ["click", *ON("Document")], ["until", "Oldest first"]]
    unfold = [*cards, ["click", *ON("Show 1")], ["until", "Add the date."]]
    replying = [["click", *ON("Reply")], ["until", "Enter sends"],
                ["keys", "At the bridge before eight"], ["until", "before eight"]]
    reply = [*cards, *replying]
    delete_beside_reply = [*reply, ["click", *(ON("⋯", 0) if CELLS else ON("Resolve", 22))], ["until", "Delete"],
                           ["click", *ON("Delete")], ["until", "Delete comment #2?"]]
    undo_beside_reply = [*delete_beside_reply, ["wait", 0.45], ["keys", "y"],
                         ["until", "Comment deleted"], ["until", "before eight"]]
    every_emoji = [*reply, ["click", *EMOJI_BUTTON], ["until", "Search emoji"]]
    photo = os.path.abspath(f"{scratch}/canal route.svg")
    with open(photo, "w") as f:
        f.write('<svg xmlns="http://www.w3.org/2000/svg" width="240" height="96">'
                '<rect width="240" height="96" fill="#e2ece9"/>'
                '<path d="M0 64 Q60 0 125 48 T240 22" fill="none" stroke="#4296ba" stroke-width="8"/>'
                '<path d="M16 74 L88 24 164 72 220 20" fill="none" stroke="#925324" stroke-width="4"/>'
                '</svg>')
    attach = [["paste", f"'{photo}'"], ["until", ".cellix/pasted"], ["wait", 1.2]]
    picture_menu = [["click", *(ON(":) ▣", 3) if CELLS else ON("👍", 8 * 3 + 5))],
                    ["until", "From This Project"]]
    # Emoji on the same row take two columns each and count as one letter before the words.
    picker_steps = [*picture_menu, ["click", *ON("From This Project", 8)], ["until", "rain map.svg"]]
    saved_picture = [*attach, ["keys", "\r"], ["gone", "Enter sends"],
                     ["until", "At the bridge before eight"], ["wait", 1.2]]
    inspect_picture = [["click", *(ON(".cellix/pasted") if CELLS else ON("At the bridge", 7, 3))],
                       ["until", "bytes"]]
    # The overflow button is the small square at the end of the action row.
    # The card's own menu, at its right: in cells its mark stands there by itself.
    edit_menu = [*cards, ["click", *(ON("⋯", 0) if CELLS else ON("Resolve", 22))], ["until", "Edit"]]
    make_todo = [*cards, ["right", *ON("What time")], ["click", *ON("Make a To-do")], ["until", "New To-do"]]
    deleting = [*edit_menu, ["click", *ON("Delete")], ["until", "Delete comment #1?"]]
    deleted = [*deleting, ["wait", 0.45], ["keys", "y"], ["until", "Comment deleted"]]
    picker = [*cards, ["click", *ON("Send to Agent")], ["until", "Open Codex"]]
    to_agent = [*command("Open Claude Code", F1), ["until", "stand-in ready"], *cards, ["until", "Send 2"]]
    for name, keys, size, colour in [
        ("50-state-add-remote", [*on_passage, *command("Add Comment", F1), ["until", "Enter saves draft"], ["until", "Save Draft"]], "148x44", DARK),
        ("50-state-add-menu", comment_menu, "148x44", DARK),
        ("50-state-add-comment", new_comment, "148x44", DARK),
        ("50-state-add-palette", from_palette, "148x44", "eff1f5"),
        ("50-state-add-typed", typed_comment, "148x44", DARK),
        ("50-state-add-category", [*typed_comment, ["click", *ON("Evidence")]], "148x44", DARK),
        ("50-state-add-saved", [*typed_comment, ["keys", "\r"], ["gone", "Enter sends"], ["until", "Which crossing?"]], "148x44", DARK),
        ("50-state-add-compact", [*command("Add Comment", F1), ["until", "Enter sends"], ["keys", "Check the title"], ["until", "Check the title"]], "64x34", DARK),
        ("50-state-add-escape", [*typed_comment, ["keys", "\\e"], ["gone", "Which crossing?"]], "148x44", DARK),
        ("50-state-markdown", [*cards, ["until", "water level"]], "148x44", DARK),
        ("50-state-markdown-light", [*cards, ["until", "water level"]], "148x44", "eff1f5"),
        ("50-state-markdown-compact", [*cards, ["click", *ON("What time")], ["until", "water level"]], "64x34", DARK),
        ("50-state-markdown-selected", [*cards, ["drag", *bridge]], "148x44", DARK),
        ("50-state-markdown-menu", [*cards, ["right", *ON("water level")], ["until", "Copy Comment"]], "148x44", DARK),
        ("50-state-markdown-edit", [*edit_menu, ["click", *ON("Edit")], ["until", "**bridge**"]], "148x44", DARK),
        ("50-state-markdown-table", [*cards, ["until", "Sunrise"]], "148x44", DARK),
        ("50-state-todo", make_todo, "148x44", DARK),
        ("50-state-todo-compact", make_todo, "64x34", DARK),
        ("50-state-todo-priority", [*make_todo, ["click", *ON("High", 1, 0 if CELLS else -0.3)]], "148x44", "eff1f5"),
        ("50-state-todo-owner", [*make_todo, ["click", *ON("Owner", 2, 1 if CELLS else 0.7)], ["until", "you"]], "148x44", DARK),
        ("50-state-todo-save", [*make_todo, ["click", *ON("Add", 1, 0 if CELLS else -0.5)], ["gone", "New To-do"], ["until", "To-do added"]], "148x44", DARK),
        ("50-state-todo-cancel", [*make_todo, ["click", *ON("Cancel", 2, 0 if CELLS else -0.5)], ["gone", "New To-do"]], "64x34", DARK),
        ("50-state-card-drag", [*cards, ["drag", *ON("What time", 0), *ON("What time", 10)], ["until", "What time"]], "148x44", DARK),
        ("50-state-card-word", [*cards, ["double", *ON("What time", 5)], ["until", "What time"]], "148x44", "eff1f5"),
        ("50-state-card-menu", [*cards, ["triple", *ON("What time")], ["right", *ON("What time")], ["until", "Copy Quote"]], "148x44", DARK),
        ("50-state-card-menu-compact", [*cards, ["right", *ON("What time")], ["until", "Copy Quote"]], "64x34", DARK),
        ("50-state-card-menu-link", [*cards, ["right", *ON("example.com")], ["until", "Copy Link"]], "148x44", "eff1f5"),
        ("50-state-card-menu-copied", [*cards, ["right", *ON("What time")], ["click", *ON("Copy Quote")], ["until", "Copied the words"]], "148x44", DARK),
        ("50-state-changes", [*cards, ["until", "2 suggestions"]], "148x44", DARK),
        ("50-state-changes-compact", [*cards, ["until", "Reject All"]], "64x34", DARK),
        ("50-state-changes-next", [*cards, ["click", *ON("Next")], ["until", "Ln 4, Col 15"], ["until", "Suggestion 2 of 2"]], "148x44", "eff1f5"),
        ("50-state-changes-accept", [*cards, ["click", *ON("Accept All")], ["gone", "Reject All"], ["until", "Morning Field notes"]], "148x44", DARK),
        ("50-state-changes-reject", [*cards, ["click", *ON("Reject All")], ["gone", "Accept All"], ["until", "very still."]], "148x44", DARK),
        ("50-state-rewrite", [*cards, ["until", "Accept Rewrite"]], "148x44", DARK),
        ("50-state-rewrite-compact", [*cards, ["click", *ON("What time")], ["until", "Accept Rewrite"]], "64x34", DARK),
        ("50-state-rewrite-apply", [*cards, ["click", *ON("Apply as")], ["until", "Applied the rewrite"]], "148x44", "eff1f5"),
        ("50-state-rewrite-accept", [*cards, ["click", *ON("Accept Rewrite")], ["gone", "Accept Rewrite"], ["until", "just before eight"]], "148x44", DARK),
        ("50-state-rewrite-decline", [*cards, ["click", *ON("Not This")], ["until", "Not taking"]], "148x44", DARK),
        ("50-state-suggestion", [*cards, ["until", "Dismiss"]], "148x44", DARK),
        ("50-state-suggestion-compact", [*cards, ["click", *ON("What time")], ["until", "Dismiss"]], "64x34", DARK),
        ("50-state-suggestion-keep", [*cards, ["click", *ON("Keep")], ["until", "Undo"]], "148x44", "eff1f5"),
        ("50-state-suggestion-dismiss", [*cards, ["click", *ON("Dismiss")], ["until", "Undo"]], "148x44", DARK),
        ("50-state-addressed", [*cards, ["until", "Not Done"]], "148x44", DARK),
        ("50-state-addressed-compact", [*cards, ["click", *ON("What time")], ["until", "Not Done"]], "64x34", DARK),
        ("50-state-addressed-reply", [*cards, ["click", *ON("Not Done")], ["until", "Not done:"],
                                     ["keys", "please include the date"]], "148x44", "eff1f5"),
        ("50-state-addressed-undo", [*cards, ["click", *ON("Resolve 1")], ["until", "Undo"]], "148x44", DARK),
        ("50-state-picture-sources", [*reply, *picture_menu], "148x44", DARK),
        ("50-state-picture-sources-compact", [*cards, ["click", *ON("What time")], ["until", "Reply"],
                                              *replying, *picture_menu], "64x34", DARK),
        ("50-state-picture-list", [*reply, *picker_steps], "148x44", "eff1f5"),
        ("50-state-picture-filter", [*reply, *picker_steps, ["keys", "rain"], ["gone", "route.svg"]], "148x44", DARK),
        ("50-state-picture-picked", [*reply, *picker_steps, ["keys", "rain"], ["gone", "route.svg"],
                                     ["keys", "\r"], ["until", ".cellix/pasted"], ["wait", 1.2]], "148x44", DARK),
        ("50-state-picture-list-compact", [*cards, ["click", *ON("What time")], ["until", "Reply"],
                                           *replying, *picker_steps], "64x34", DARK),
        ("50-state-picture-draft", [*reply, *attach], "148x44", DARK),
        ("50-state-picture-reply", [*reply, *saved_picture], "148x44", "eff1f5"),
        ("50-state-picture-context", [*reply, *saved_picture, ["right", *(ON(".cellix/pasted") if CELLS else ON("At the bridge", 7, 3))], ["until", "Copy Path"]], "148x44", DARK),
        ("50-state-picture-open", [*reply, *saved_picture, *inspect_picture], "148x44", DARK),
        ("50-state-picture-open-compact", [*cards, ["click", *ON("What time")], ["until", "Reply"],
                                           *replying, *saved_picture, *inspect_picture], "64x34", "eff1f5"),
        ("50-state-picture-back", [*reply, *saved_picture, *inspect_picture, ["click", *ON("Close")],
                                    ["until", "Resolve"], ["wait", 1.2]], "148x44", DARK),
        ("50-state-picture-edit", [*edit_menu, ["click", *ON("Edit")], ["until", "Enter saves"], *attach], "148x44", DARK),
        ("50-state-picture-compact", [*cards, ["click", *ON("What time")], ["until", "Reply"],
                                      *replying, *attach], "64x34", DARK),
        ("50-state-emoji-picker", every_emoji, "148x44", DARK),
        ("50-state-emoji-search", [*every_emoji, ["keys", "fire"], ["wait", 0.3]], "148x44", "eff1f5"),
        ("50-state-emoji-chosen", [*every_emoji, ["keys", "rocket"], ["keys", "\r"], ["gone", "MOST USED"], ["until", "🚀"]], "148x44", DARK),
        ("50-state-emoji-compact", [*cards, ["click", *ON("What time")], ["until", "Reply"], *replying,
                                    ["click", *EMOJI_BUTTON], ["until", "Search emoji"]], "64x34", DARK),
        ("50-state-checks-validate", [*cards, ["until", "Dismiss"]], "148x44", DARK),
        ("50-state-checks-polish", [*cards, ["until", "Keep Mine"]], "148x44", "eff1f5"),
        ("50-state-checks-undo", [*cards, ["click", *ON("Use This")], ["until", "Undo"]], "148x44", DARK),
        ("50-state-checks-reply", [*cards, ["until", "Keep Mine"]], "148x44", DARK),
        ("50-state-checks-compact", [*cards, ["click", *ON("What time")], ["until", "Dismiss"]], "64x34", DARK),
        ("50-state-checks-running", [*cards, ["click", *ON("Validate All")], ["until", "Validating 2"]], "148x44", DARK),
        ("50-state-send-picker", picker, "148x44", DARK),
        ("50-state-check-picker", [*cards, ["click", *ON("Check My")], ["until", "Open Codex"]], "148x44", "eff1f5"),
        ("50-state-send-compact", [*cards, ["click", *ON("What time")], ["until", "Resolve"],
                                    ["click", *ON("Reply", -9)], ["until", "Open Codex"]], "64x34", DARK),
        ("50-state-send-ready", to_agent, "148x44", DARK),
        ("50-state-send-rest", [*to_agent, ["click", *ON("Send 2")], ["gone", "Send 2"]], "148x44", "eff1f5"),
        ("50-state-send-launch", [*picker, ["click", *ON("Open Claude")], ["until", "stand-in ready"],
                                   ["until", "What time"]], "148x44", DARK),
        ("50-state-reply", reply, "148x44", DARK),
        ("50-state-reply-typed", [*reply, ["double", *ON("bridge before", 2)]], "148x44", "eff1f5"),
        ("50-state-reply-compact", [*cards, ["click", *ON("What time")], ["until", "Reply"], *replying], "64x34", DARK),
        ("50-state-reply-saved", [*reply, ["keys", "\r"], ["gone", "Enter sends"], ["until", "before eight"]], "148x44", DARK),
        ("50-state-reply-emoji", [*reply, ["keys", " :rocke"], ["until", "rocket"]], "148x44", DARK),
        ("50-state-edit-kind", [*edit_menu, ["click", *ON("Edit")], ["until", "Enter saves"], ["click", *ON("Evidence")]], "148x44", "eff1f5"),
        ("50-state-detached", reply, "148x44", DARK),
        ("50-state-detached-compact", [*cards, ["click", *ON("What time")], ["until", "Reply"], *replying], "64x40", "eff1f5"),
        ("50-state-detached-edit", [*edit_menu, ["click", *ON("Edit")], ["until", "Enter saves"],
                                    ["keys", "\x1b[1;2H"], ["keys", "Before eight?"], ["until", "Before eight?"], ["gone", "What time"]], "148x44", "eff1f5"),
        ("50-state-detached-saved", reply, "148x44", DARK),
        ("50-state-unsaved", [], "148x44", DARK),
        ("50-state-unsaved-light", [], "148x44", "eff1f5"),
        ("50-state-unsaved-compact", [], "64x40", DARK),
        ("50-state-unsaved-question", [], "148x44", DARK),
        ("50-state-unsaved-question-compact", [], "64x40", "eff1f5"),
        ("50-state-unsaved-restored", [], "148x44", "eff1f5"),
        ("50-state-delete-beside-reply", delete_beside_reply, "148x44", DARK),
        ("50-state-undo-beside-reply", undo_beside_reply, "148x44", "eff1f5"),
        ("50-state-reply-restored", [*undo_beside_reply, ["click", *ON("Undo")],
                                      ["until", "Check the name"], ["until", "before eight"]], "148x44", DARK),
        ("50-state-delete", deleting, "148x44", DARK),
        ("50-state-delete-compact", [*cards, ["click", *ON("What time")], ["until", "Resolve"],
                                      ["click", *(ON("⋯", 0) if CELLS else ON("Resolve", 32))], ["until", "Delete"],
                                      ["click", *ON("Delete")], ["until", "Delete comment #1?"]], "64x34", DARK),
        ("50-state-delete-light", deleting, "148x44", "eff1f5"),
        ("50-state-delete-cancel", [*deleting, ["keys", "\r"], ["gone", "Delete comment #1?"], ["until", "What time"]], "148x44", DARK),
        ("50-state-deleted", deleted, "148x44", "eff1f5"),
        ("50-state-undo-delete", [*deleted, ["click", *ON("Undo")], ["until", "What time"]], "148x44", DARK),
        ("50-state-edit-menu", edit_menu, "148x44", DARK),
        ("50-state-edit", [*edit_menu, ["click", *ON("Edit")], ["until", "Enter saves"]], "148x44", "eff1f5"),
        ("50-state-comments", cards, "148x44", DARK),
        ("50-state-comments-quote", [*cards, ["click", *ON("What time")], ["until", "Ln 3"]], "148x44", DARK),
        ("50-state-comments-light", cards, "148x44", "eff1f5"),
        ("50-state-comments-narrow", cards, "64x34", DARK),
        ("50-state-comments-find", [*cards, ["click", *ON("2 of yours")], ["keys", CTRL("f")], ["keys", "the"],
                                    ["until", "1 of"], ["wait", 0.4]], "148x44", DARK),
        ("50-state-comments-expanded", [*cards, ["click", *ON("What time")], ["until", "Resolve"]], "64x34", DARK),
        ("50-state-comments-menu", by_order, "148x44", DARK),
        ("50-state-comments-sorted", [*by_order, ["click", *ON("Newest first")], ["wait", 0.5]], "148x44", "eff1f5"),
        ("50-state-comments-fold", unfold, "148x48", DARK),
        ("50-state-comments-resolve", [*cards, ["click", *ON("Resolve")], ["until", "Show 2"]], "148x44", "eff1f5"),
        ("50-state-comments-ports", [*cards, *command("Show Ports", F1), ["until", "PORTS"]], "148x44", DARK),
    ]:
        place = f"{scratch}/{name}"
        os.makedirs(f"{place}/.cellix", exist_ok=True)
        with open(f"{place}/report.md", "w") as f:
            if name.startswith("50-state-changes"):
                f.write("{++Morning ++}Field notes\n\nWe reached the bridge after sunrise.\nThe canal was {--very --}still.\n")
            else:
                f.write("Field notes\n\nWe reached the bridge after sunrise.\nThe canal was still.\n")
        first = {"id": 1, "file": "report.md", "line": 3, "quote": "after sunrise",
                 "text": "What time did we get there?", "resolved": False}
        if name.startswith(("50-state-picture-list", "50-state-picture-filter", "50-state-picture-picked")):
            os.makedirs(f"{place}/figures", exist_ok=True)
            for leaf in ("rain map.svg", "route.svg", "elevation.svg"):
                shutil.copyfile(photo, f"{place}/figures/{leaf}")
        if name.startswith("50-state-markdown"):
            first["text"] = "What time did we cross the **bridge**? Check `arrival_time`."
            first["replies"] = [{"author": "Claude Code", "text": "The *water level* was low.\n\n```rust\nlet depth = 1;\n```"}]
        if name == "50-state-markdown-table":
            first["text"] = "What time did we arrive?\n\n| Place | Time |\n|---|---|\n| Mill | Sunrise |\n| Canal | Noon |"
        if name.startswith("50-state-rewrite"):
            first["replies"] = [{"author": "Claude Code", "text": "Rewrite: just before eight"}]
        if name.startswith("50-state-suggestion"):
            first["suggested_by"] = "Claude Code"
            first["told"] = 0
        if name.startswith("50-state-addressed"):
            first["replies"] = [{"author": "Claude Code", "text": "Addressed: added the arrival time."}]
        if name in ("50-state-checks-compact", "50-state-checks-validate"):
            first["validation"] = {"verdict": "holds_up", "by": "Claude Code", "kind": "Clarity",
                                   "on": first["text"], "why": "The notes give no exact time."}
        if name in ("50-state-checks-polish", "50-state-checks-undo"):
            first["polished"] = {"text": "When did we arrive?", "by": "Claude Code", "from": 6, "on": first["text"]}
        if name == "50-state-checks-reply":
            answer = "I think it was around eight."
            first["replies"] = [{"author": "You", "text": answer,
                                "polished": {"text": "Around eight.", "by": "Claude Code", "from": 6, "on": answer}}]
        with open(f"{place}/.cellix/threads.json", "w") as f:
            json.dump([first,
                {"id": 2, "file": "report.md", "line": 4, "quote": "canal",
                 "text": "Check the name against https://example.com/map", "resolved": False},
                {"id": 3, "file": "report.md", "line": 1, "quote": "Field notes",
                 "text": "Add the date.", "resolved": True},
            ], f)
        env = {"CELLIX_STATE": "on"}
        if name == "50-state-checks-running":
            tools = f"{place}/.cellix/bin"
            os.makedirs(tools, exist_ok=True)
            with open(f"{tools}/claude", "w") as f:
                f.write("#!/bin/sh\n/bin/cat >/dev/null\nexec /bin/sleep 5\n")
            os.chmod(f"{tools}/claude", 0o755)
            env["PATH"] = f"{tools}:/usr/bin:/bin"
        if name.startswith("50-state-send-"):
            tools = f"{place}/.cellix/bin"
            os.makedirs(tools, exist_ok=True)
            with open(f"{tools}/claude", "w") as f:
                f.write("#!/bin/sh\nstty -echo\necho 'stand-in ready'\nexec cat\n")
            os.chmod(f"{tools}/claude", 0o755)
            env["PATH"] = f"{tools}:{os.environ['PATH']}"
        peer = None
        if name.startswith("50-state-detached"):
            # A second live window deletes the card only after the first has typed.
            peer = ("148x44", [["until", "Field notes"], ["sync", "writing"], *deleted])
            keys = [*keys, ["sync", "writing"], ["until", "Original gone"], ["until", "Cancel"]]
            if name.endswith("saved"):
                keys += [["wait", 0.4], ["click", *ON("Comment", 2, 0, -1)], ["gone", "Original gone"], ["until", "before eight"]]
        if name.startswith("50-state-unsaved"):
            # A competing writer leaves an unreadable file just before Enter.
            path = shlex.quote(os.path.abspath(f"{place}/.cellix/threads.json"))
            start = [*cards, ["click", *ON("What time")], ["until", "Reply"], *replying] if "compact" in name else reply
            keys = [*start, ["run", f"cat > {path}", "{"], ["keys", "\r"],
                    ["until", "can't be read"], ["until", "Save Mine"]]
            if "question" in name or name.endswith("restored"):
                keys += [["click", *ON("Save Mine", 2, 0, 1)], ["until", "Put the comments file aside?"]]
            if name.endswith("restored"):
                keys += [["wait", 0.45], ["click", *ON("Cancel", 12, 0 if CELLS else -1)],
                         ["gone", "Put the comments file aside?"], ["gone", "Press Save Mine"],
                         ["until", "before eight"]]
        document = "report.md"
        if name == "50-state-add-remote":
            document = ".cellix/remote/notes/doc.md"
            os.makedirs(os.path.dirname(f"{place}/{document}"), exist_ok=True)
            shutil.copyfile(f"{place}/report.md", f"{place}/{document}")
        shoot(name, [*keys, ["wait", 0.4]], document, size=size, background=colour,
              cwd=place, env=env, cellix=True, peer=peer)
    shoot("124-inlay-hints", [["wait", 1.5]], "src/run.rs", cwd=root)
    shoot("125-inlay-hints-light", [["wait", 1.5]], "src/run.rs", cwd=root, background="eff1f5")


TERRAFORM = """terraform {
  required_version = ">= 1.6"
  required_providers {
    aws = {
      source  = "hashicorp/aws"
      version = "~> 5.0"
    }
  }
}

provider "aws" {
  region = var.region
}

module "network" {
  source = "./modules/network"
  cidr   = "10.0.0.0/16"
}

resource "aws_instance" "api" {
  ami           = data.aws_ami.ubuntu.id
  instance_type = "t3.small"
  subnet_id     = module.network.private_subnet_ids[0]
}
"""


def install_card(scratch):
    """The card in the window's corner that offers a language's server, for a Terraform file
    where terraform-ls isn't installed: the PATH here is the system's own, which has none.
    Nothing presses Install, which would run a real installer."""
    root = f"{scratch}/terraform"
    os.makedirs(root)
    files = {"main.tf": TERRAFORM, "variables.tf": 'variable "region" {\n  type = string\n}\n'}
    for name, text in files.items():
        with open(f"{root}/{name}", "w") as f:
            f.write(text)
    git(root, "init", "-q", "-b", "main")
    git(root, "add", "-A")
    git(root, "commit", "-qm", "First")
    bare = {"PATH": "/usr/bin:/bin:/usr/sbin:/sbin"}
    # The browser globe in the side pane. A private PATH and stand-in
    # shell keep the installer scenes offline.
    browser = f"{scratch}/browser"
    os.mkdir(browser)
    tools = f"{scratch}/browser-bin"
    os.mkdir(tools)
    with open(f"{browser}/notes.txt", "w") as f:
        f.write("Preview the project in a browser.\n")
    with open(f"{tools}/bash", "w") as f:
        f.write("#!/bin/sh\nexec /bin/sleep 30\n")
    os.chmod(f"{tools}/bash", 0o755)
    local = {"PATH": tools}
    globe = [["until", "Preview the project"], ["click", *(ON("Web") if CELLS else (155, 0))]]
    if CELLS:
        # The same button points to the system browser and no installer
        # can start, even with no runtime on this machine.
        shoot("browser-external-cells", globe, "notes.txt", size="170x44", cwd=browser,
              env=local, expect="Open a link in the system browser")
        integrations = [*command("Open Settings", F1), ["until", "Changes apply"],
                        ["click", *ON("Integrations")]]
        shoot("browser-settings-cells", integrations, "notes.txt", size="170x58", cwd=browser,
              env=local, expect="System browser")
    else:
        install = [*globe, ["until", "Install terminal-browser?"], ["click", ["Install", 2, 0, -1]]]
        shoot("browser-offer", globe, "notes.txt", size="170x44", cwd=browser,
              env=local, expect="Install terminal-browser?")
        shoot("browser-install", install, "notes.txt", size="170x44", cwd=browser,
              env=local, expect="Installing terminal-browser")
        shoot("browser-cancel", [*install, ["click", ["Cancel"]]], "notes.txt", size="170x44",
              cwd=browser, env=local, expect="Installation cancelled")
        settings = [*command("Open Settings", F1), ["until", "Changes apply"],
                    ["click", *ON("Integrations")], ["until", "terminal-browser not found"]]
        shoot("browser-settings-install", [*settings, ["click", *ON("Install", 2, 0, -1)]],
              "notes.txt", size="170x58", cwd=browser, env=local, expect="Installing terminal-browser")
        with open(f"{tools}/terminal-browser", "w") as f:
            f.write("#!/bin/sh\necho 'Missing browser runtime' >&2\nexit 1\n")
        os.chmod(f"{tools}/terminal-browser", 0o755)
        shoot("browser-stopped", globe, "notes.txt", size="170x44", cwd=browser,
              env=local, expect="Browser stopped")
        with open(f"{tools}/terminal-browser", "w") as f:
            f.write("#!/missing/browser/interpreter\n")
        shoot("browser-broken", globe, "notes.txt", size="170x44", cwd=browser,
              env=local, expect="Could not start terminal-browser")
        for name, why, background in [
            ("browser-older", "unknown command: open", DARK),
            ("browser-profile-light", "The browser profile is locked", "eff1f5"),
            ("browser-port", "Port 9222 is already in use", DARK),
            ("browser-silent", "", DARK),
        ]:
            with open(f"{tools}/terminal-browser", "w") as f:
                f.write(f"#!/bin/sh\necho '{why}' >&2\nexit 6\n")
            shoot(name, [*globe, ["until", "Browser stopped"]], "notes.txt", size="170x44",
                  cwd=browser, env=local, expect=why or "exit code 6", background=background)
        # Stay in discovery until the person cancels. No page or profile outside
        # the scene is needed for either the approval or the takeover.
        with open(f"{tools}/terminal-browser", "w") as f:
            f.write("#!/bin/sh\nif [ \"$1\" = ls ]; then echo '{\"browsers\":[]}'; exit 0; fi\n"
                    "echo 'Orchard preview'\nexec /bin/sleep 30\n")
        def access_prompt(url):
            return [*globe, ["until", "Orchard preview"],
                    ["run", f"{shlex.quote(binary)} browser open {shlex.quote(url)} "
                            "</dev/null >/dev/null 2>&1 &"], ["until", "Allow browser access?"]]
        asking = access_prompt("https://orchard.example/")
        project = access_prompt("http://localhost:5173/harvest")
        # A long host, the window then made narrow: every label of the origin shows, on lines
        # of its own. A narrow window has no room for the pane's globe, so it's asked wide.
        long_host = [*access_prompt(
            "https://preview-4821.feature-branch.staging.orchard-example.internal.example:8443/"),
            ["resize", 64, 40], ["wait", 0.6], ["until", "Allow browser access?"]]
        connecting = [*asking, ["click", ["Allow once", 4, 0, -1, True]], ["gone", "Allow browser access?"]]
        # The status's action is a chip of its own that takes the press, its words none,
        # painted sooner than its cells: found where it's painted (#190).
        takeover = [*connecting, ["click", ["Cancel", 1, 0, -1, True]], ["until", "You control this page"]]
        shoot("browser-site-approval-narrow", long_host, "notes.txt", size="170x44", cwd=browser,
              env={"PATH": tools + ":/usr/bin:/bin"}, expect="Allow browser access?")
        for name, steps, words, background in [
            ("browser-project-approval", project, "Allow for this project", DARK),
            ("browser-project-approval-light", project, "Allow for this project", "eff1f5"),
            ("browser-site-approval", asking, "https://orchard.example", DARK),
            ("browser-site-approval-light", asking, "https://orchard.example", "eff1f5"),
            ("browser-connecting", connecting, "Connecting to the browser", DARK),
            ("browser-takeover", takeover, "Site access", DARK),
            ("browser-resume", [*takeover, ["click", ["Site access", 1, 0, -1, True]]], "Let agent drive", DARK),
        ]:
            shoot(name, steps, "notes.txt", size="170x44", cwd=browser,
                  env={"PATH": tools + ":/usr/bin:/bin"}, expect=words, background=background)
    shoot("108-install-card", [["wait", 1.0]], "main.tf", cwd=root, env=bare)
    # Not Now, under the pointer.
    shoot("108-install-card-hover", [["move", *INSTALL_NOT_NOW], ["wait", 0.4]],
          "main.tf", cwd=root, env=bare)
    shoot("108-install-card-light", [["wait", 1.0]], "main.tf", cwd=root, env=bare, background="eff1f5")
    # Over the side pane, which isn't the file's colour: the card's corners show the pane's.
    shoot("108-install-card-pane", [["wait", 1.0], *command("show comments", F1), ["wait", 1.0]],
          "main.tf", cwd=root, env=bare)
    # A language only Homebrew installs, with no Homebrew: what it needs, and its command to
    # copy in place of an Install that could only fail.
    java = f"{scratch}/java"
    os.makedirs(java)
    with open(f"{java}/Main.java", "w") as f:
        f.write("class Main {\n    public static void main(String[] args) {}\n}\n")
    git(java, "init", "-q", "-b", "main")
    shoot("108-install-card-needs", [["wait", 1.0]], "Main.java", cwd=java, env=bare)


def source_limit_scenes(scratch):
    """The staged subset, the empty index and their status on both window widths."""
    names = [(f"13-source-large-{kind}-{width}", kind, width)
             for kind in ("empty", "staged") for width in (80, 120)]
    only = os.environ.get("TOUR_ONLY")
    merge = "13-source-large-merge"
    if only and merge not in only.split(",") and not any(name in only.split(",") for name, _, _ in names):
        return
    root = f"{scratch}/many-changes"
    os.makedirs(root)
    with open(f"{root}/queue.rs", "w") as f:
        f.write(CODE)
    git(root, "init", "-q", "-b", "main")
    git(root, "add", "queue.rs")
    # Track an absent vendor tree. Every missing file is a real change, with
    # no need to create thousands of files or read their contents per shot.
    blob = subprocess.check_output(["git", "rev-parse", ":queue.rs"], cwd=root).strip()
    entries = b"".join(b"100644 " + blob + f"\tvendor/{i}.rs\n".encode() for i in range(4097))
    subprocess.run(["git", "update-index", "--index-info"], input=entries, cwd=root, check=True)
    git(root, "commit", "-qm", "Import queue")
    with open(f"{root}/queue.rs", "a") as f:
        f.write("\n// Bound the queue.\n")
    for name, kind, width in names:
        if kind == "staged":
            git(root, "add", "queue.rs")
        shoot(name, [["wait", 1.0], ["click", *REVIEW], ["until", "Too many changes to list"]],
              "queue.rs", size=f"{width}x32", cwd=root, env={"CELLIX_STATE": "on"},
              expect="STAGED CHANGES" if kind == "staged" else "Too many changes")
    if not only or merge in only.split(","):
        git(root, "checkout", "-qb", "cleanup")
        git(root, "commit", "-qm", "Bound the queue")
        git(root, "checkout", "-q", "main")
        git(root, "merge", "--no-ff", "--no-commit", "cleanup")
        git(root, "add", "-u", "--", "vendor/")
        shoot(merge, [["wait", 1.0], ["click", *REVIEW], ["until", "Commit Merge"]],
              "queue.rs", size="120x32", cwd=root, env={"CELLIX_STATE": "on"},
              expect="Review shows them.")


def git_scenes(scratch):
    """Git past staging: a merge stopped on a conflict, stashes, the graph, a file's timeline
    and Compare With, in a project of its own with some history."""
    root = f"{scratch}/history"
    os.makedirs(f"{root}/src")
    def write(name, text):
        with open(f"{root}/{name}", "w") as f:
            f.write(text)
    # A minute apart, the last a minute ago, so git lists them in the order they were made:
    # made in one second, they came in the order of their branches' names, the agent's first.
    made = [int(time.time()) - 6 * 60]
    def commit(message):
        made[0] += 60
        when = f"{made[0]} +0000"
        git(root, "add", "-A")
        git(root, "commit", "-qm", message, env={"GIT_AUTHOR_DATE": when, "GIT_COMMITTER_DATE": when})
    write("src/queue.rs", CODE)
    write("README.md", "# Queue\n")
    git(root, "init", "-q", "-b", "main")
    commit("Start the queue")
    git(root, "checkout", "-q", "-b", "agent/queue-bound")
    write("src/queue.rs", CODE.replace("Result<(), Full>", "Result<(), T>").replace("Err(Full)", "Err(item)"))
    commit("Return the item when the queue is full")
    git(root, "checkout", "-q", "main")
    write("README.md", "# Queue\n\nA bounded queue.\n")
    commit("Say what it is")
    git(root, "checkout", "-q", "-b", "docs")
    write("PLAN.md", "# Plan\n\nBound the queue.\n")
    commit("Write the plan")
    git(root, "checkout", "-q", "main")
    git(root, "merge", "-q", "--no-edit", "docs")
    write("src/queue.rs", CODE.replace("self.items.len() == self.limit", "self.items.len() >= self.limit"))
    commit("Bound the queue")
    # Two stashes, one put aside with a message.
    write("README.md", "# Queue\n\nA bounded queue, for now.\n")
    git(root, "stash", "push", "-q", "-m", "Tidy the README")
    write("PLAN.md", "# Plan\n\nRing buffer?\n")
    git(root, "stash", "push", "-q")
    graph = [["wait", 1.0], *command("Show Git History"), ["wait", 3.0]]
    shoot("81-git-graph", graph, "README.md", size="120x40", cwd=root)
    # The newest commit's row, opened to its files.
    # The stash above it can also name "Bound the queue".
    shoot("82-git-commit-open", [*graph, ["wait", 3.0], ["click", *ON("Bound", 1, 0, -1)], ["wait", 2.0]], "README.md", size="120x40", cwd=root)
    shoot("83-git-timeline", [["wait", 1.5]], "src/queue.rs", size="120x40", cwd=root)
    compare = [["wait", 1.0], ["keys", "\x1b[112;6u"], ["until", PALETTE_UP], ["keys", "Compare With"],
               ["until", "Compare With"], ["keys", "\r"], ["until", "Compare the file"]]
    shoot("84-git-compare", compare, "src/queue.rs", size="120x40", cwd=root)
    shoot("85-git-compared", [*compare, ["keys", "agent"], ["wait", 0.8], ["keys", "\r"], ["wait", 1.5]],
          "src/queue.rs", size="120x40", cwd=root)
    for name, title, words in [("84-git-file-history", "Show File History", "Commits that changed"),
                               ("84-git-drop-stash", "Drop Stash", "Tidy the README")]:
        listed = [["wait", 1.0], ["keys", "\x1b[112;6u"], ["until", PALETTE_UP], ["keys", title],
                  ["until", title], ["keys", "\r"], ["until", words], ["wait", 0.4]]
        shoot(name, listed, "src/queue.rs", size="120x40", cwd=root)
    # Then a merge that stops on a conflict.
    subprocess.run(["git", "-c", "user.name=tour", "-c", "user.email=tour@example.com", "merge", "-q",
                    "agent/queue-bound"], cwd=root, capture_output=True)
    source = [["wait", 1.0], ["click", *REVIEW], ["wait", 3.0]]
    shoot("86-git-merge-panel", source, "src/queue.rs", size="120x40", cwd=root)
    shoot("87-git-conflict", [["wait", 0.8]], "src/queue.rs", size="120x40", cwd=root)
    shoot("88-git-conflict-hover", [["wait", 1.0], ["move", *ON("Incoming")], ["wait", 0.6]],
          "src/queue.rs", size="120x40", cwd=root)
    shoot("89-git-stashes", [*source, ["wheel", *ON("STASHES"), 2], ["until", "Tidy the README"]], "src/queue.rs", size="120x20", cwd=root)


def transcript_lines(root, scale=1.0):
    """A short Claude Code session in the shape its transcript has: two turns, with reads,
    an edit, a failing test run and replies, and what each reply took in."""
    lines = [{"type": "custom-title", "customTitle": "Add a refund route"}]
    used = [0]

    def user(text):
        lines.append({"type": "user", "cwd": root, "message": {"role": "user", "content": text}})

    def reply(blocks, context):
        context = int(context * scale)
        used[0] += 1
        lines.append({"type": "assistant", "cwd": root, "message": {
            "id": f"m{used[0]}", "model": "claude-opus-5-5", "role": "assistant", "content": blocks,
            "usage": {"input_tokens": 2, "cache_creation_input_tokens": 2000,
                      "cache_read_input_tokens": context - 2002, "output_tokens": 120}}})

    def tool(id, name, args, context):
        reply([{"type": "tool_use", "id": id, "name": name, "input": args}], context)

    def result(id, text, error=False):
        lines.append({"type": "user", "cwd": root, "message": {"role": "user", "content": [
            {"type": "tool_result", "tool_use_id": id, "content": text, "is_error": error}]}})

    user("Add a POST /orders/:id/refund route. Only full refunds for now, and a test.")
    reply([{"type": "text", "text": "I'll look at how orders are routed first, then add the route beside create."}], 41000)
    tool("t1", "Read", {"file_path": f"{root}/src/queue.rs"}, 52000)
    result("t1", CODE)
    tool("t2", "Grep", {"pattern": "fn create", "path": f"{root}/src"}, 58000)
    result("t2", "src/orders.rs:12: pub fn create(")
    tool("t3", "Edit", {"file_path": f"{root}/src/orders.rs", "old_string": "a\nb",
                        "new_string": "a\nb\nc\nd\ne"}, 71000)
    result("t3", "The file was updated.")
    tool("t4", "Bash", {"command": "cargo test orders"}, 80000)
    result("t4", "running 15 tests\n" + "".join(f"test orders::case_{n} ... ok\n" for n in range(14))
           + "test orders::refund_full ... FAILED\n\nthread 'refund_full' panicked: left: Paid, right: Refunded\n"
           "test result: FAILED. 14 passed; 1 failed", True)
    reply([{"type": "text", "text": "The refund never changes the order's state. I'll set it in the handler and run the tests again."}], 88000)
    tool("t5", "Bash", {"command": "cargo test orders"}, 96000)
    result("t5", "running 15 tests\ntest result: ok. 15 passed")
    reply([{"type": "text", "text": "Added `POST /orders/:id/refund` and `refund_full`. It sets the order to **Refunded**, and all 15 order tests pass."}], 98000)
    user("Also reject a refund on an order that was never paid.")
    tool("t6", "Edit", {"file_path": f"{root}/src/orders.rs", "old_string": "x", "new_string": "x\ny\nz"}, 112000)
    result("t6", "The file was updated.")
    reply([{"type": "text", "text": "A refund on an unpaid order now answers 409 Conflict, with a test."}], 124000)
    return "".join(json.dumps(line) + "\n" for line in lines)


def transcripts(scratch):
    """An agent in the side pane whose hooks have said where its transcript is: its tab
    with how full its context is, and the transcript as a page. The agent is a stand-in that
    reports through Cellix's real hook, as Claude Code's plugin does, and then waits."""
    tools = f"{scratch}/bin"
    os.makedirs(tools)
    log = f"{scratch}/transcript.jsonl"
    with open(log, "w") as f:
        f.write(transcript_lines(ROOT))
    # The same session nearer the end of its window: 860k of 1M.
    full = f"{scratch}/transcript-full.jsonl"
    with open(full, "w") as f:
        f.write(transcript_lines(ROOT, 860 / 124))
    said = json.dumps({"session_id": "abc-123", "cwd": ROOT, "transcript_path": "LOG"})
    said = said.replace('"LOG"', '"$LOG"')
    with open(f"{tools}/claude", "w") as f:
        f.write(f"#!/bin/sh\nprintf 'Claude Code (stand-in)\\n'\nLOG=${{TRANSCRIPT:-{log}}}\n"
                f"printf '%s' \"{said.replace(chr(34), chr(92) + chr(34))}\" | '{binary}' hook session-start >/dev/null\n"
                f"exec sleep 300\n")
    os.chmod(f"{tools}/claude", 0o755)
    # The meter reads the transcript every couple of seconds, away from the screen.
    start = [*command("Open Claude Code", F1), ["until", "stand-in"], ["until", "%"]]
    opened = [*start, *command("Agent Transcript", F1), ["until", "Show Source"], ["wait", 1.0]]
    scenes = [
        ("64-transcript-tab", start, [CODE_FILE], {}),
        # A tab is as wide as what it paints, so its cells hold the start of its name: the
        # conversation's title its transcript keeps, its terminal's being only "Claude Code".
        ("64-transcript-tab-hover", [*start, ["move", *ON("Add a ref")], ["wait", 0.6]], [CODE_FILE], {}),
        ("64-transcript-tab-menu", [*start, ["right", *ON("Add a ref")], ["wait", 0.4]], [CODE_FILE], {}),
        ("64-transcript-tab-full", [*start, ["until", "86%"]], [CODE_FILE], {"TRANSCRIPT": full}),
        ("64-transcript-tab-light", start, [CODE_FILE], {"background": "eff1f5"}),
        ("65-transcript-page", opened, [], {}),
        ("66-transcript-light", opened, [], {"background": "eff1f5"}),
        ("67-transcript-scrolled", [*opened, ["wheel", 50, 20, 6], ["wait", 0.6]], [], {}),
    ]
    # Each scene has sessions of its own, so none finds the last one's, running or stopped.
    for name, steps, files, extra in scenes:
        cache = tempfile.mkdtemp(prefix="cx")
        env = {"XDG_CACHE_HOME": cache, "PATH": f"{tools}:{os.environ['PATH']}"}
        if "TRANSCRIPT" in extra:
            env["TRANSCRIPT"] = extra.pop("TRANSCRIPT")
        shoot(name, steps, *files, size="150x44", env=env, **extra)
        subprocess.run(["pkill", "-9", "-f", cache])
        shutil.rmtree(cache, ignore_errors=True)
        shutil.rmtree(f"{ROOT}/.cellix/transcripts", ignore_errors=True)
def stop_and_resume(scratch):
    """Quitting with agents running says what each choice does with them: Keep Running lets
    them go on working, and Stop and Quit ends them but keeps their conversations. The next
    Cellix in the folder shows each as stopped by quitting, to resume. The agents are stand-ins
    that leave their session's id through Cellix's real hook, as Claude Code and Codex do."""
    cache = tempfile.mkdtemp(prefix="cx")
    tools = f"{scratch}/quit-bin"
    os.makedirs(tools)
    for program, agent, session in (("claude", "Claude Code", "cl-1"), ("codex", "Codex", "cx-1")):
        with open(f"{tools}/{program}", "w") as f:
            f.write(f"#!/bin/sh\nprintf '{program} (stand-in)\\n'\n"
                    f"printf '{{\"session_id\":\"{session}\",\"cwd\":\"%s\"}}' \"$PWD\" | "
                    f"sh -c \"'{binary}' hook --agent '{agent}' session-start >/dev/null; true\"\n"
                    "printf 'Working on the refund route\\n'\nexec sleep 600\n")
        os.chmod(f"{tools}/{program}", 0o755)
    space = {"env": {"XDG_CACHE_HOME": cache, "PATH": f"{tools}:{os.environ['PATH']}"}}
    agents = [*command("Open Claude Code"), ["until", "claude (stand-in)"], ["wait", 0.6],
              *command("Open Codex"), ["until", "codex (stand-in)"], ["wait", 1.5]]
    later = ["287-stopped-by-quit", "287-stopped-by-quit-light"]
    # A question's buttons are painted a row over the cells that hold their words.
    shoot("286-quit-keeps-conversations", [*agents, ["keys", CTRL("q")], ["until", "Stop and Quit"],
                                           ["wait", 0.4]],
          CODE_FILE, size="150x44", setup_for=later, **space,
          after=[["click", *ON("Stop and Quit", 5, 0 if CELLS else -1, -1)], ["exit"]])
    # Let the real quit finish saving both conversations. Killing the hosts
    # left the server up, with the old window's question over the new one.
    resumed = [["until", "Stopped when you quit"], ["until", "Resume All"], ["gone", "Stop and Quit"]]
    shoot("287-stopped-by-quit", resumed, CODE_FILE, size="150x44", **space)
    shoot("287-stopped-by-quit-light", resumed, CODE_FILE, size="150x44", background="eff1f5", **space)
    subprocess.run(["pkill", "-9", "-f", cache])
    shutil.rmtree(cache, ignore_errors=True)


def handoff_machines(scratch):
    """Another machine of the person's, stood in for: `ssh` that runs what it's given under a
    home of its own (`build-box`), with a copy of the project, Cellix as built and a stand-in
    Claude Code there. Gives the project here, the PATH here, and the other home."""
    relay = f"{scratch}/relay"
    # Made once; the other machine is made afresh each time, from it.
    if not os.path.isdir(f"{relay}/.git"):
        os.makedirs(f"{relay}/src", exist_ok=True)
        with open(f"{relay}/src/relay.rs", "w") as f:
            f.write("/// Passes each message on, in order.\npub fn relay(messages: &[String]) {}\n")
        with open(f"{relay}/PLAN.md", "w") as f:
            f.write("# Retry failed sends\n\n## Steps\n\n1. Keep each failed message with its "
                    "attempt count.\n2. Retry after 1, 4 and 16 seconds, then give up and log it.\n"
                    "3. Test a send that fails twice, then lands.\n")
        git(relay, "init", "-q", "-b", "main")
        git(relay, "add", "-A")
        git(relay, "commit", "-qm", "First")
    other = tempfile.mkdtemp(prefix="cxr")
    os.makedirs(f"{other}/dev")
    subprocess.run(["git", "clone", "-q", relay, f"{other}/dev/relay"], check=True)
    os.makedirs(f"{other}/bin")
    with open(f"{other}/bin/claude", "w") as f:
        f.write("#!/bin/sh\nprintf 'Claude Code (stand-in) on build-box\\n\\n'\n"
                "printf '  Reading .cellix/plans/001.md\\n  Editing src/relay.rs\\n'\n"
                "echo '// Retried after 1, 4 and 16 seconds.' >> src/relay.rs\nexec sleep 600\n")
    os.chmod(f"{other}/bin/claude", 0o755)
    tools = f"{scratch}/handoff-bin"
    os.makedirs(tools, exist_ok=True)
    path = f"{other}/bin:{os.path.dirname(binary)}:/usr/bin:/bin"
    with open(f"{tools}/ssh", "w") as f:
        f.write("#!/bin/sh\nwhile [ $# -gt 0 ]; do case \"$1\" in -o|-l|-p|-i) shift 2 ;; -*) shift ;; "
                "*) break ;; esac; done\ndest=$1; shift\n"
                "[ \"$dest\" = build-box ] || { echo \"ssh: connect to host $dest: timed out\" >&2; exit 255; }\n"
                f"exec env -i HOME='{other}' PATH='{path}' XDG_CACHE_HOME='{other}/.cache' "
                "TERM=\"${TERM:-dumb}\" SHELL=/bin/sh CELLIX_MACHINE=build-box sh -c \"$*\"\n")
    os.chmod(f"{tools}/ssh", 0o755)
    os.makedirs(f"{HOME}/.ssh", exist_ok=True)
    with open(f"{HOME}/.ssh/config", "w") as f:
        f.write("Host build-box\n  HostName 10.0.0.9\n\nHost gpu-rig\n  HostName 10.0.0.12\n")
    return relay, f"{tools}:{os.environ['PATH']}", other


def handoff_scenes(scratch):
    """An approved plan sent to run on another machine: the plan's bar with Approve on… beside
    Approve, the machines it lists, the agent there in a tab here named with the machine, the
    tab's menu with Review Changes from it and Move to This Machine, and the tab after Cellix opened again,
    not connected, to reconnect."""
    names = ["300-state-plan-ready", "300-state-plan-other", "300-state-plan-feedback",
             "301-state-plan-run-on", "301-state-plan-run-on-light", "301-state-plan-compact",
             "302-state-agent-on-machine", "300-plan-run-on", "301-plan-run-on-menu", "302-agent-on-machine",
             "303-agent-on-machine-menu", "304-not-connected"]
    only = os.environ.get("TOUR_ONLY")
    if only and not any(n in only.split(",") for n in names):
        return
    relay, path, other = handoff_machines(scratch)
    cache = tempfile.mkdtemp(prefix="cx")
    space = {"env": {"XDG_CACHE_HOME": cache, "PATH": path}}
    pending = [["wait", 1.0], ["run", f"'{binary}' plan PLAN.md >/dev/null 2>&1 &"],
               ["until", "Review plan"], ["wait", 0.5]]
    ready = [*pending, ["click", *ON("Review plan")], ["until", "Send back"], ["wait", 0.6]]
    if ROUTE == "off":  # There the plan opens by itself.
        ready = [*pending[:-2], ["until", "Send back"], ["wait", 0.6]]
    feedback = [*ready, ["click", *ON("Send back")], ["until", "What should change?"], ["keys", "Check the filename"], ["wait", 0.5]]
    choose = [*ready, ["click", *ON("Approve on…")], ["until", "gpu-rig"], ["wait", 0.5]]
    receive = [*choose, ["click", *ON("build-box", 1, 0, -1)], ["until", "Editing src/relay.rs"],
               ["until", "build-box · Cl"], ["wait", 0.6]]
    for name, steps, extra in [
        ("300-state-plan-other", pending, {}),
        ("300-state-plan-ready", ready, {"background": "eff1f5"}),
        ("300-state-plan-feedback", feedback, {}),
        ("301-state-plan-run-on", choose, {}),
        ("301-state-plan-run-on-light", choose, {"background": "eff1f5"}),
        ("301-state-plan-compact", choose, {"size": "64x34"}),
        ("302-state-agent-on-machine", receive, {}),
    ]:
        env = {"XDG_CACHE_HOME": tempfile.mkdtemp(prefix="cx"), "PATH": path, "CELLIX_STATE": ROUTE}
        shoot(name, steps, "src/relay.rs", cwd=relay, size=extra.pop("size", "150x44"), env=env, **extra)
    shoot("300-plan-run-on", ready, "src/relay.rs", cwd=relay, size="150x44", **space)
    shoot("301-plan-run-on-menu", choose, "src/relay.rs", cwd=relay, size="150x44", **space)
    later = ["303-agent-on-machine-menu", "304-not-connected"]
    shoot("302-agent-on-machine", receive, "src/relay.rs", cwd=relay, size="150x44",
          setup_for=later, **space)
    shoot("303-agent-on-machine-menu",
          [["wait", 1.0], ["until", "build-box · Cl"], ["right", *ON("build-box · Cl")],
           ["until", "Move to This Machine"], ["wait", 0.4]],
          "src/relay.rs", cwd=relay, size="150x44", setup_for=["304-not-connected"], **space)
    # The tab's own host goes, as at a restart: Cellix opened again offers to reconnect.
    subprocess.run(["pkill", "-9", "-f", f"session-host {cache}"])
    shoot("304-not-connected", [["wait", 1.0], ["until", "Not connected to build-box"]],
          "src/relay.rs", cwd=relay, size="150x44", expect="Reconnect", **space)
    subprocess.run(["pkill", "-9", "-f", cache])
    subprocess.run(["pkill", "-9", "-f", other])
    shutil.rmtree(cache, ignore_errors=True)
    shutil.rmtree(other, ignore_errors=True)


def moves_scenes(scratch):
    """An agent moved keeps its conversation: the tab's Move to Machine and the machines it
    lists, and the card of an agent stopped whose conversation can't be resumed, saying why in
    plain words rather than starting it blank."""
    names = ["305-move-to-machine", "306-cant-resume-why"]
    only = os.environ.get("TOUR_ONLY")
    if only and not any(n in only.split(",") for n in names):
        return
    relay, path, other = handoff_machines(scratch)
    tools = f"{scratch}/moves-bin"
    os.makedirs(tools, exist_ok=True)
    with open(f"{tools}/claude", "w") as f:
        # It says which conversation it holds as Claude Code does, so it can move with it.
        f.write("#!/bin/sh\nmkdir -p \"$HOME/.claude/sessions\"\n"
                "printf '{\"pid\":%s,\"sessionId\":\"tour-1\",\"cwd\":\"%s\"}' $$ \"$PWD\" "
                "> \"$HOME/.claude/sessions/$$.json\"\n"
                "printf 'Claude Code (stand-in)\\n\\n  Working on the retry queue\\n'\n"
                "while :; do sleep 600; done\n")
    with open(f"{tools}/gemini", "w") as f:
        f.write("#!/bin/sh\nprintf 'Gemini CLI (stand-in), no hooks\\n'\nexec sleep 600\n")
    for name in ("claude", "gemini"):
        os.chmod(f"{tools}/{name}", 0o755)
    cache = tempfile.mkdtemp(prefix="cx")
    space = {"env": {"XDG_CACHE_HOME": cache, "PATH": f"{tools}:{path}"}}
    opened = [*command("Open Claude Code"), ["until", "Working on the retry queue"], ["wait", 4.0]]  # until Cellix has read which conversation it holds
    shoot("305-move-to-machine",
          [*opened, ["right", *ON("Claude Code", 1, 0, 0)], ["until", "Move to Machine"],
           ["move", *ON("Move to Machine")], ["until", "gpu-rig"], ["wait", 0.6]],
          "src/relay.rs", cwd=relay, size="150x44", **space)
    subprocess.run(["pkill", "-9", "-f", cache])
    shutil.rmtree(cache, ignore_errors=True)
    cache = tempfile.mkdtemp(prefix="cx")
    space = {"env": {"XDG_CACHE_HOME": cache, "PATH": f"{tools}:{path}"}}
    shoot("306-cant-resume-setup",
          [*command("Open Gemini CLI"), ["until", "no hooks"], ["wait", 0.6]],
          "src/relay.rs", cwd=relay, size="150x44", setup_for=["306-cant-resume-why"], **space)
    # Its host goes as at a restart, and nothing ever said which conversation it held.
    subprocess.run(["pkill", "-9", "-f", f"session-host {cache}"])
    shoot("306-cant-resume-why", [["wait", 1.0], ["until", "Cellix never learned"]],
          "src/relay.rs", cwd=relay, size="150x44", expect="Start Again", **space)
    subprocess.run(["pkill", "-9", "-f", cache])
    subprocess.run(["pkill", "-9", "-f", other])
    shutil.rmtree(cache, ignore_errors=True)
    shutil.rmtree(other, ignore_errors=True)


def agent_tabs(scratch):
    """Agents in the side pane, each tab with its program's mark, the name its own title gives
    it, and what it's doing: working, asking, done while behind another tab, or nothing. The
    agents are stand-ins that name themselves in their terminal's title as Claude Code does;
    what they're doing comes through Cellix's real hook."""
    tools = f"{scratch}/agent-bin"
    os.makedirs(tools)
    for program, title in (("claude", "✳ pricing page"), ("codex", "og tags"), ("gemini", "docs nav")):
        with open(f"{tools}/{program}", "w") as f:
            f.write(f"#!/bin/sh\nprintf '\\033]0;{title}\\007'\nprintf '{program} (stand-in)\\n'\n"
                    "exec sleep 300\n")
        os.chmod(f"{tools}/{program}", 0o755)

    def hook(kind, agent="Claude Code", **fields):
        stdin = json.dumps({"session_id": f"s-{agent}", "cwd": ROOT, **fields})
        named = "" if agent == "Claude Code" else f"--agent {agent} "
        return ["run", f"'{binary}' hook {named}{kind}", stdin]

    working = lambda agent="Claude Code": hook("tool-done", agent, tool_input={"command": "ls"})
    asking = lambda agent="Claude Code": hook("asks", agent, tool_name="Bash",
                                              tool_input={"command": "cargo publish"})
    # A narrow pane cuts the name in front short too, so only its first word is waited for.
    start = [*command("Open Claude Code", F1), ["until", "pricing"], ["wait", 0.4]]
    # Codex last, so it's in front and Gemini CLI finishes behind it. In the narrow window its
    # name is cut short while the button that maximizes the pane has room ("og t…").
    others = [*command("Open Gemini CLI", F1), ["until", "docs nav"], *command("Open Codex", F1),
              ["until", "og t"], ["wait", 0.4]]
    behind = [*start, *command("New Terminal", F1), ["wait", 0.8]]
    scenes = [
        ("m1-agent-tab", start, {}),
        ("m1-agent-tab-working", [*start, working(), ["wait", 0.8]], {}),
        ("m1-agent-tab-asking", [*start, asking(), ["wait", 0.8]], {}),
        ("m1-agent-tab-asking-light", [*start, asking(), ["wait", 0.8]], {"background": "eff1f5"}),
        ("m1-agent-tab-asking-narrow", [*start, asking(), ["wait", 0.8]], {"size": "96x40"}),
        ("m1-agent-tab-done", [*behind, working(), hook("stop"), ["wait", 0.8]], {}),
        ("m1-agent-tab-menu", [*start, ["right", *ON("pricing")], ["wait", 0.4]], {}),
        ("m1-agent-tab-renamed", [*start, ["right", *ON("pricing")], ["wait", 0.4],
                                   ["click", *ON("Rename")], ["wait", 0.3], ["keys", "\x7f" * 12],
                                   ["keys", "billing\r"], ["until", "bill"], ["wait", 0.3]], {}),
        # Rename tab's box with its caret moved back a word by Option+Left, as a terminal sends
        # it, into the middle of the name: before "page".
        ("m1-agent-tab-rename-caret", [*start, ["right", *ON("pricing")], ["wait", 0.4],
                                        ["click", *ON("Rename")], ["until", "Rename tab"],
                                        ["keys", "\x1bb"], ["wait", 0.4]], {}),
        ("m1-agent-tabs", [*start, working(), *others, asking("Codex"), working("Gemini"),
                            hook("stop", "Gemini"), ["wait", 0.8]], {}),
        ("m1-agent-tabs-narrow", [*start, working(), *others, asking("Codex"), working("Gemini"),
                                   hook("stop", "Gemini"), ["wait", 0.8]], {"size": "96x40"}),
        ("m1-agent-tabs-cells", [*start, working(), *others, asking("Codex"), working("Gemini"),
                                  hook("stop", "Gemini"), ["wait", 0.8]], {"CELLIX_TIER": "cells"}),
        # The same run as the dark one: Gemini CLI done behind the others.
        ("m1-agent-tabs-light", [*start, working(), *others, asking("Codex"), working("Gemini"),
                                  hook("stop", "Gemini"), ["wait", 0.8]], {"background": "eff1f5"}),
    ]
    for name, steps, extra in scenes:
        cache = tempfile.mkdtemp(prefix="cx")
        env = {"XDG_CACHE_HOME": cache, "PATH": f"{tools}:{os.environ['PATH']}"}
        size = extra.pop("size", "150x44")
        background = extra.pop("background", DARK)
        env.update(extra)
        if CELLS and name == "m1-agent-tabs-narrow":
            # The narrow tab is a stub. Its running agent names itself
            # in the first line of the terminal.
            labels = {"docs nav": "gemini (stand-in)", "og t": "codex (stand-in)"}
            steps = [["until", labels[s[1]]] if s[0] == "until" and s[1] in labels else s
                     for s in steps]
        shoot(name, steps, CODE_FILE, size=size, env=env, background=background)
        subprocess.run(["pkill", "-9", "-f", cache])
        shutil.rmtree(cache, ignore_errors=True)


def acp_scenes(scratch):
    """An agent that speaks the Agent Client Protocol, added as the person's own agent and
    started from the Agents tab: its conversation, drawn by Cellix, mid-turn, asking with its
    card, after a turn, and ended. The agent is the tests' stand-in, speaking JSON-RPC over its
    standard input and output, which reads and asks to edit the project's README."""
    settings = f"{HOME}/.config/cellix/settings.json"
    os.makedirs(os.path.dirname(settings), exist_ok=True)
    try:
        with open(settings) as f:
            kept = json.load(f)
    except (OSError, ValueError):
        kept = {}
    fake = os.path.join(here, "..", "..", "crates", "cellix", "tests", "fixtures", "fake_acp.py")
    # Keep the whole command readable in Edit Agent, even in a deep checkout.
    tools = Path(scratch, "acp-bin")
    tools.mkdir()
    program = tools / "fake-acp"
    program.write_text(f"#!/bin/sh\nexec {shlex.quote(sys.executable)} -I {shlex.quote(fake)}\n")
    program.chmod(0o755)

    kept["agents"] = [{"name": "Fake ACP", "command": "fake-acp", "like": "acp"}]
    with open(settings, "w") as f:
        json.dump(kept, f)
    env = {"FAKE_ACP_FILE": PAGE_FILE, "PATH": f"{tools}:{os.environ['PATH']}"}
    start = [*LIST_AGENTS, ["until", "Fake ACP"], ["click", *ON("Fake ACP")],
             ["until", "Enter to send"], ["wait", 0.4]]
    asked = [*start, ["keys", "What does the README say?\r"], ["until", "Done."], ["wait", 0.4]]
    state_start = [*command("New Terminal", F1), ["wait", 1.0], ["click", *ON("+", 0)],
                   ["until", "Fake ACP"], ["click", *ON("Fake ACP")], ["until", "Enter to send"], ["wait", 0.4]]
    state_asked = [*state_start, ["keys", "What does the README say?\r"], ["until", "Done."], ["wait", 0.4]]
    scenes = [
        ("254-state-acp-drag", [*state_start, ["press", *ON("README.md")], ["hold", *ON("Fake ACP")],
                                ["until", "Drop to give README.md"]], {"env": {**env, "CELLIX_STATE": "on"}}),
        ("254-state-acp-drop", [*state_start, ["drag", *ON("README.md"), *ON("Message Fake ACP")],
                                ["until", "@README.md"], ["until", "Added README.md"], ["wait", 0.4]], {"env": {**env, "CELLIX_STATE": "on"}}),
        ("253-state-acp-working", [*state_start, ["keys", "a slow one\r"], ["until", "Think for a long"],
                                   ["wait", 0.4]], {"env": {**env, "CELLIX_STATE": "on"}}),
        ("253-state-acp-context", [*state_start, ["click", ["+ File"]], ["until", "queue.rs ×"], ["wait", 0.4]],
         {"env": {**env, "CELLIX_STATE": "on"}}),
        ("253-state-acp-ended", [*state_start, ["keys", "die\r"], ["until", "Start Again"], ["wait", 0.4]],
         {"env": {**env, "CELLIX_STATE": "on"}}),
        ("253-state-acp-sign-in", [*state_start[:-2], ["until", "Use test account"], ["wait", 0.4]],
         {"env": {**env, "CELLIX_STATE": "on", "FAKE_ACP_SIGN_IN": "1"}}),
        ("253-state-acp-ready", state_start, {"env": {**env, "CELLIX_STATE": "on"}}),
        ("253-state-acp-draft", [*state_start, ["keys", "What did the agent read?"], ["until", "What did"]],
         {"env": {**env, "CELLIX_STATE": "on"}}),
        ("253-state-acp-turn", state_asked, {"env": {**env, "CELLIX_STATE": "on"}}),
        ("253-state-acp-turn-light", state_asked, {"env": {**env, "CELLIX_STATE": "on"}, "background": "eff1f5"}),
        ("253-state-acp-narrow", state_asked, {"env": {**env, "CELLIX_STATE": "on"}, "size": "96x40"}),
        ("253-acp-ready", start, {}),
        ("253-acp-turn", asked, {}),
        ("253-acp-turn-light", asked, {"background": "eff1f5"}),
        ("253-acp-turn-cells", asked, {"env": {**env, "CELLIX_TIER": "cells"}}),
        ("253-acp-working", [*start, ["keys", "a slow one\r"], ["until", "Think for a long"],
                             ["wait", 0.4]], {}),
        ("253-acp-asking", [*start, ["keys", "please edit it\r"], ["until", "asks to edit"],
                            ["wait", 0.4]], {}),
        ("253-acp-context", [*start, ["click", ["+ File"]], ["until", "queue.rs ×"], ["wait", 0.4]], {}),
        ("253-acp-review", [*start, ["keys", "please edit it\r"], ["until", "Always Allow"],
                            ["wait", 1.2], ["click", *ON("Allow", 1, 0, -1)], ["until", "Discard"], ["until", "Done."]], {}),
        ("253-acp-ended", [*start, ["keys", "die\r"], ["until", "Start Again"], ["wait", 0.4]], {}),
        ("253-acp-narrow", asked, {"size": "96x40"}),
    ]
    # #185: a card asking to run a command shows what will run, and Allow waits until every row
    # of it was read. The stand-in's plan, in the folder, makes its ask a command.
    def command_plan(title, lines):
        return {"call": {"kind": "execute", "title": title, "locations": [],
                         "rawInput": {"command": "\n".join(lines)}}}
    setup = [f"./scripts/setup.sh --step {n:02}" for n in range(1, 21)]
    run = [*start, ["keys", "please edit it\r"], ["until", "asks to run a command"]]
    scenes += [
        ("254-acp-command-short", [*run, ["wait", 1.2]],
         {"plan": command_plan("cargo test -p cellix --lib", ["cargo test -p cellix --lib"])}),
        ("254-acp-command-claim", [*run, ["wait", 1.2]],
         {"plan": command_plan("Run the cleanup", ["make clean; rm -rf ~"])}),
        ("254-acp-command-claim-light", [*run, ["wait", 1.2]],
         {"plan": command_plan("Run the cleanup", ["make clean; rm -rf ~"]), "background": "eff1f5"}),
        ("254-acp-command-long", [*run, ["until", "Show all"], ["wait", 1.2]],
         {"plan": command_plan("Run the setup script", setup)}),
        ("254-acp-command-long-open", [*run, ["until", "Show all"], ["click", ["Show all"]],
                                       ["until", "Show less"], ["until", "Read 13 more rows to allow"]],
         {"plan": command_plan("Run the setup script", setup)}),
        # claude-1: the long card shut and opened in light, and at 80 columns.
        ("254-acp-command-long-light", [*run, ["until", "Show all"], ["wait", 1.2]],
         {"plan": command_plan("Run the setup script", setup), "background": "eff1f5"}),
        ("254-acp-command-long-open-light", [*run, ["until", "Show all"], ["click", ["Show all"]],
                                             ["until", "Show less"], ["wait", 1.2]],
         {"plan": command_plan("Run the setup script", setup), "background": "eff1f5"}),
        ("254-acp-command-long-80", [*run, ["until", "Show all"], ["wait", 1.2]],
         {"plan": command_plan("Run the setup script", setup), "size": "80x44"}),
        ("254-acp-command-long-open-80", [*run, ["until", "Show all"], ["click", ["Show all"]],
                                          ["until", "Show less"], ["wait", 1.2]],
         {"plan": command_plan("Run the setup script", setup), "size": "80x44"}),
        ("254-acp-command-fields", [*run, ["wait", 1.2]],
         {"plan": {"call": {"kind": "execute", "title": "Build it", "locations": [],
                            "rawInput": {"command": "cargo build", "args": ["--release", "-p", "cellix"],
                                         "cwd": "/tmp/build  here", "timeout": 600,
                                         "env": {"RUSTFLAGS": "-D warnings"}}}}}),
    ]
    # Exercise the same fake calls on the client-drawn conversation.
    state_env = {**env, "CELLIX_STATE": "on"}
    # Only the checkpoint's private index pauses. Keep ordinary status
    # and diff commands responsive and leave the sample repository alone.
    attributes = Path(scratch, "checkpoint-attributes")
    attributes.write_text("src/queue.rs filter=checkpointwait\n")
    delayed = {**state_env, "GIT_CONFIG_COUNT": "2",
               "GIT_CONFIG_KEY_0": "core.attributesFile", "GIT_CONFIG_VALUE_0": str(attributes),
               "GIT_CONFIG_KEY_1": "filter.checkpointwait.clean",
               "GIT_CONFIG_VALUE_1": 'case "$GIT_INDEX_FILE" in *cellix-index*) sleep 16;; esac; cat'}
    offered = [*state_start, ["keys", "What does the README say?\r"],
               ["until", "Send Without It"], ["wait", 0.6]]
    state_edit = [*state_start, ["keys", "please edit it\r"], ["until", "Always Allow"], ["wait", 1.2]]
    review = [*state_edit, ["click", *ON("Allow", 1, 0, -1)], ["until", "Discard"],
              ["until", "Done."], ["wait", 0.6]]
    cramped = [*state_edit, ["resize", 100, 8], ["until", "Make the window taller"]]
    zoomed = [*cramped, ["click", ["⤢"]], ["until", "⤡"]]
    check = {"env": state_env, "size": "100x28", "plan": command_plan("Check the project", ["make check"])}
    scenes += [
        ("254-state-acp-cramped", cramped, check),
        ("254-state-acp-maximized", zoomed, {**check, "background": "eff1f5"}),
        ("254-state-acp-room", [*zoomed, ["resize", 100, 25], ["until", "make check"], ["wait", 1.2]], check),
        ("254-state-acp-restore", [*zoomed, ["resize", 100, 25], ["until", "make check"],
                                   ["click", ["⤡"]], ["until", "⤢"], ["wait", 1.2]], check),
        ("254-state-acp-tip", [*state_edit, ["resize", 100, 14], ["move", ["⤢"]],
                               ["until", "Maximize or"]], check),
        ("254-state-acp-checkpoint", offered, {"env": delayed, "size": "200x40"}),
        ("254-state-acp-checkpoint-narrow", offered,
         {"env": delayed, "size": "96x32", "background": "eff1f5"}),
        ("254-state-acp-checkpoint-sent", [*offered, ["click", ["Send Without It"]],
                                           ["until", "Done."], ["until", "has no checkpoint"]],
         {"env": delayed, "size": "160x40"}),
        ("254-state-acp-short", [*state_start, ["keys", "please edit it\r"], ["until", "step 01"],
                                 ["wait", 1.2]], {"env": state_env, "size": "100x17",
                                 "plan": command_plan("Run the setup script", setup)}),
        ("254-state-acp-one-row", [*state_start, ["keys", "please edit it\r"], ["until", "step 01"],
                                   ["resize", 100, 12], ["wait", 1.2], ["until", "step 01"]],
         {"env": state_env, "size": "100x17", "background": "eff1f5",
          "plan": command_plan("Run the setup script", setup)}),
        ("254-state-acp-review", review, {"env": state_env}),
        ("254-state-acp-review-light", review, {"env": state_env, "background": "eff1f5"}),
        ("254-state-acp-review-narrow", review, {"env": state_env, "size": "96x40"}),
        ("254-state-acp-review-keep", [*review, ["click", ["Keep"]], ["until", "Kept"]],
         {"env": state_env}),
        ("254-state-acp-review-discard", [*review, ["click", ["Discard"]], ["until", "Discarded"],
                                           ["wait", 1.0]], {"env": state_env}),
        ("254-state-acp-edit", state_edit, {"env": state_env}),
        ("254-state-acp-edit-light", state_edit, {"env": state_env, "background": "eff1f5"}),
        ("254-state-acp-command", state_edit,
         {"env": state_env, "plan": command_plan("Check the project", ["make check"])}),
        ("254-state-acp-command-long", [*state_edit, ["until", "Show all"]],
         {"env": state_env, "plan": command_plan("Run the setup script", setup)}),
        ("254-state-acp-command-open", [*state_edit, ["click", ["Show all"]], ["until", "Show less"],
                                       ["until", "Read 13 more rows to allow"]],
         {"env": state_env, "background": "eff1f5", "plan": command_plan("Run the setup script", setup)}),
        ("254-state-acp-command-narrow", state_edit,
         {"env": state_env, "size": "96x40", "plan": command_plan("Check the project", ["make check"])}),
    ]
    for name, steps, extra in scenes:
        # Allow really edits the file. Other scenes expect the original sample.
        page = Path(ROOT, PAGE_FILE)
        original = page.read_bytes() if name.startswith(("253-acp-review", "254-state-acp-review")) else None
        # A plan is given to the fake in FAKE_ACP_PLAN: a file in the project would stand in
        # the pictures' Explorer.
        shown = dict(extra.get("env", env))
        if "plan" in extra:
            shown["FAKE_ACP_PLAN"] = json.dumps(extra["plan"])
        # A previous checkpoint can reuse the same index and skip the
        # filter altogether. Exercise each stall in a fresh sample project.
        cwd = None
        if name.startswith("254-state-acp-checkpoint"):
            if os.environ.get("TOUR_ONLY") and name not in os.environ["TOUR_ONLY"].split(","):
                continue
            cwd = os.path.join(scratch, name, "queue")
            project(cwd)
        try:
            shoot(name, steps, CODE_FILE, size=extra.get("size", "150x44"),
                  env=shown, background=extra.get("background", DARK), cwd=cwd)
        finally:
            if original is not None and page.read_bytes() != original:
                page.write_bytes(original)
    # What it asks, as a row of Notifications answers it in 0.40 (#172, the row's Allow
    # switched off): Deny and Go to Tab only, for a short command, one too long for the row and
    # an edit alike, with no gap where Allow was, its badge saying ASKS and its second line
    # where Allow is, "Allow it on its card"; and Deny pressed before its button has
    # stood, which does nothing and says so in the title, the layer's fixed part. The plan goes
    # in the environment: a file in the project would show in the Explorer.
    def plan(call):
        return {**env, "FAKE_ACP_PLAN": json.dumps({"call": {"locations": [], **call}})}
    command_call = {"kind": "execute", "title": "Run the cleanup",
                    "rawInput": {"command": "make clean"}}
    long_call = {"kind": "execute", "title": "Run the release build",
                 "rawInput": {"command": "cargo build --release --workspace --all-features "
                              "--target aarch64-apple-darwin --target-dir /tmp/cellix-release "
                              "&& strip target/release/cellix && tar czf cellix.tar.gz "
                              "target/release/cellix && shasum -a 256 cellix.tar.gz"}}
    row = [*start, ["keys", "please edit it\r"], ["until", "Always Allow"], ["wait", 0.4],
           ["click", *FOOT("◬", 0)], ["until", "NEEDS YOU"], ["move", *ON("Fake ACP")],
           ["wait", 1.2]]
    for name, call, steps, expect, background in [
        ("172-row-command", command_call, row, "Allow it on its card", DARK),
        ("172-row-long-light", long_call, row, "Deny", "eff1f5"),
        ("172-row-edit", None, row, "Deny", DARK),
        ("172-row-too-soon-light", command_call,
         [*row[:-1], ["click", *ON("Deny")], ["until", "Nothing was done"], ["wait", 0.4]],
         "Nothing was done", "eff1f5"),
    ]:
        # Kept as it was, whatever a press did.
        page = Path(ROOT, PAGE_FILE)
        original = page.read_bytes()
        try:
            shoot(name, steps, CODE_FILE, size="150x44", env=plan(call) if call else env,
                  background=background, expect=expect)
        finally:
            if page.read_bytes() != original:
                page.write_bytes(original)
    # Its Edit in Settings › Integrations: the dialog with ACP agent picked, and what that means.
    edit = [*command("Open Settings", F1), ["until", "Changes apply"], ["click", ["Integrations"]],
            ["wheel", 40, 20, 40], ["wait", 0.8], ["until", "Fake ACP"],
            ["click", ["Edit", 1, 0, -1]], ["until", "Works like"], ["wait", 0.6]]
    shoot("253-acp-edit-agent", edit, CODE_FILE, size="150x44", env=env, expect="Agent Client Protocol")
    forget_setting("agents")


def side_pane_left(scratch):
    """Settings' Side pane on Left: the pane at the window's left, then the sidebar, then the
    file, for someone used to the chat on the left. Kept for the machine, with an

    agent in the pane that's a stand-in naming itself as Claude Code does: wide, crowded (the
    sidebar aside), maximized, hidden (the button that brings it back), with the sidebar
    hidden (the frame's column between the two sheets), in the light theme, and Settings
    showing the choice."""
    tools = f"{scratch}/left-bin"
    os.makedirs(tools)
    with open(f"{tools}/claude", "w") as f:
        f.write("#!/bin/sh\nprintf '\\033]0;✳ pricing page\\007'\nprintf 'claude (stand-in)\\n'\n"
                "exec sleep 300\n")
    os.chmod(f"{tools}/claude", 0o755)
    start = [*command("Open Claude Code", F1), ["until", "pricing"], ["wait", 0.4]]
    scenes = [
        ("290-side-pane-left", start, "pricing", {}),
        ("290-side-pane-left-light", start, None, {"background": "eff1f5"}),
        # Between 70 and 119 columns the sidebar stands aside; Explorer comes as a drawer
        # from the pane's edge over the file.
        ("291-side-pane-left-narrow", start, None, {"size": "100x40"}),
        ("291-side-pane-left-drawer", [*start, *command("View: Toggle Sidebar"), ["wait", 0.6]],
         None, {"size": "100x40"}),
        ("292-side-pane-left-maximized", [*start, ["click", *ON("⤢", 0)], ["wait", 0.6],
                                          ["move", 100, 20]], None, {}),
        ("293-side-pane-left-hidden", [*start, *command("View: Toggle Side Pane"), ["wait", 0.6]],
         None, {}),
        ("294-side-pane-left-no-sidebar", [*start, *command("View: Toggle Sidebar"), ["wait", 0.6]],
         None, {}),
        ("295-side-pane-left-settings", [*start, *command("Preferences: Open Settings"),
                                         ["until", "Changes apply"], ["wait", 0.4]], "Side pane", {}),
    ]
    scenes += [(f"{name}-state", steps, expect, dict(extra)) for name, steps, expect, extra in scenes]
    for name, steps, expect, extra in scenes:
        cache = tempfile.mkdtemp(prefix="cx")
        env = {"XDG_CACHE_HOME": cache, "PATH": f"{tools}:{os.environ['PATH']}"}
        # Each again in a window of the state route, to compare.
        if name.endswith("-state"):
            env["CELLIX_STATE"] = "on"
        size = extra.pop("size", "150x44")
        background = extra.pop("background", DARK)
        # Kept for the machine, as Settings keeps it: in the workspace's, `.cellix` showed in
        # the Explorer.
        home = f"{HOME}/.config/cellix/settings.json"
        os.makedirs(os.path.dirname(home), exist_ok=True)
        try:
            with open(home) as f:
                kept = json.load(f)
        except (OSError, ValueError):
            kept = {}
        kept["side_pane"] = "left"
        with open(home, "w") as f:
            json.dump(kept, f)
        shoot(name, steps, CODE_FILE, size=size, env=env, background=background, expect=expect)
        subprocess.run(["pkill", "-9", "-f", cache])
        shutil.rmtree(cache, ignore_errors=True)
    forget_setting("side_pane")


def agent_names(scratch):
    """Three Claude Codes whose titles say only "Claude Code": the first goes by its
    conversation's title, which its made-up transcript keeps, the second by the first thing
    asked of it, cut short, and the third, asked much the same, by that and " (2)". Each is a
    stand-in that reports its prompt through Cellix's real hook, from its own process, so
    Cellix takes it for its tab."""
    tools = f"{scratch}/names-bin"
    os.makedirs(tools)
    log = f"{tools}/titled.jsonl"
    with open(log, "w") as f:
        f.write(json.dumps({"type": "ai-title", "aiTitle": "Refund route for unpaid orders",
                            "sessionId": "names-1"}) + "\n")
    asked = ["Add a refund route for unpaid orders",
             "Fix the login redirect after a password reset, and add a test for it",
             "Fix the login redirect after a password change"]
    for n, prompt in enumerate(asked, 1):
        said = {"session_id": f"names-{n}", "cwd": ROOT, "prompt": prompt}
        if n == 1:
            said["transcript_path"] = log
        with open(f"{tools}/prompt-{n}.json", "w") as f:
            f.write(json.dumps(said))
    # Each start takes the next prompt, by a count kept beside them.
    with open(f"{tools}/claude", "w") as f:
        f.write("#!/bin/sh\nprintf '\\033]0;\\342\\234\\263 Claude Code\\007'\n"
                "printf 'Claude Code (stand-in)\\n'\n"
                f"n=$(( $(cat '{tools}/count' 2>/dev/null || echo 0) + 1 )); echo $n > '{tools}/count'\n"
                f"sh -c \"'{binary}' hook prompt < '{tools}/prompt-$n.json'\"\n"
                "exec sleep 300\n")
    os.chmod(f"{tools}/claude", 0o755)
    # A retake starts the count again, so each start has its own prompt again.
    # The cells hold as much of a tab's name as its columns do, so the third's " (2)", painted
    # after its words, isn't among the screen's words: it's given a moment instead.
    opened = [["run", f"rm -f '{tools}/count'", ""]]
    # On cells, a shortened duplicate keeps its number and loses
    # letters from its title. Check that the *third* tab appeared.
    third = "… (2)" if CELLS else "Fix the login"
    for words in ("Refund route", "Fix the login", third):
        opened += [*command("Open Claude Code", F1), ["until", words], ["wait", 1.0]]
    scenes = [
        ("m1-agent-names", opened, {}),
        # The one in front, cut short, has what was asked whole in its tip, and the key that shows it.
        ("m1-agent-names-tip", [*opened, ["move", *ON(third, 1 if CELLS else 3)], ["wait", 0.8]], {}),
        ("m1-agent-names-list", [*opened, *command("List Agents", F1), ["until", "WORKING"],
                                 ["wait", 0.6]], {}),
        ("m1-agent-names-light", opened, {"background": "eff1f5"}),
    ]
    for name, steps, extra in scenes:
        if os.path.exists(f"{tools}/count"):
            os.unlink(f"{tools}/count")
        cache = tempfile.mkdtemp(prefix="cx")
        env = {"XDG_CACHE_HOME": cache, "PATH": f"{tools}:{os.environ['PATH']}"}
        background = extra.pop("background", DARK)
        shoot(name, steps, CODE_FILE, size="150x44", env=env, background=background)
        subprocess.run(["pkill", "-9", "-f", cache])
        shutil.rmtree(cache, ignore_errors=True)


def agent_in_terminal(scratch):
    """`claude` typed at a Terminal tab's prompt: the tab is named and marked as an agent's
    tab is, by what Claude Code says of its process. The stand-in writes what Claude Code
    writes, the file for its process (`sessions/<pid>.json`) and its conversation's transcript,
    titled, in the stand-in home; titles its terminal as Claude Code does before it has a title;
    says it has finished through Cellix's real hook, run through a shell from its own process
    as Claude Code runs it; and waits, as `sleep`, which isn't Claude Code's name."""
    tools = f"{scratch}/terminal-bin"
    os.makedirs(tools)
    lines = [{"type": "user", "message": {"role": "user", "content": "Add a refund route for unpaid orders"}},
             {"type": "ai-title", "aiTitle": "Refund route for unpaid orders", "sessionId": "term-1"}]
    with open(f"{tools}/term-1.jsonl", "w") as f:
        f.write("".join(json.dumps(line) + "\n" for line in lines))
    with open(f"{tools}/stop.json", "w") as f:
        f.write(json.dumps({"session_id": "term-1", "cwd": ROOT, "hook_event_name": "Stop"}))
    record = ('{"pid":%s,"sessionId":"term-1","cwd":"%s","kind":"interactive","entrypoint":"cli",'
              '"name":"queue","nameSource":"derived","status":"idle"}')
    with open(f"{tools}/claude", "w") as f:
        f.write("#!/bin/sh\n"
                'home="${CLAUDE_CONFIG_DIR:-$HOME/.claude}"\n'
                "folder=$(printf '%s' \"$PWD\" | tr -c 'a-zA-Z0-9' '-')\n"
                'mkdir -p "$home/sessions" "$home/projects/$folder"\n'
                f"cp '{tools}/term-1.jsonl' \"$home/projects/$folder/term-1.jsonl\"\n"
                f"printf '{record}' $$ \"$PWD\" > \"$home/sessions/$$.json\"\n"
                "printf '\\033]0;\\342\\234\\263 Claude Code\\007'\n"
                "printf 'Claude Code (stand-in)\\n'\n"
                # A list, as Claude Code's hook command is, so the shell runs the hook as a
                # child and the hook finds the agent as that shell's parent.
                f"sh -c \"'{binary}' hook stop < '{tools}/stop.json' || true\"\n"
                "exec sleep 300\n")
    os.chmod(f"{tools}/claude", 0o755)
    typed = [*command("New Terminal", F1), ["wait", 1.5], ["keys", "claude\r"], ["until", "stand-in"],
             ["until", "Refund route"], ["wait", 0.6]]
    scenes = [
        ("m1-agent-in-terminal", {}),
        ("m1-agent-in-terminal-light", {"background": "eff1f5"}),
        ("m1-agent-in-terminal-cells", {"CELLIX_TIER": "cells"}),
    ]
    folder = "".join(c if c.isascii() and c.isalnum() else "-" for c in ROOT)
    for name, extra in scenes:
        cache = tempfile.mkdtemp(prefix="cx")
        env = {"XDG_CACHE_HOME": cache, "PATH": f"{tools}:{os.environ['PATH']}"}
        background = extra.pop("background", DARK)
        env.update(extra)
        shoot(name, typed, CODE_FILE, size="150x44", env=env, background=background)
        subprocess.run(["pkill", "-9", "-f", cache])
        shutil.rmtree(cache, ignore_errors=True)
        # What the stand-in wrote as Claude Code's goes with it.
        shutil.rmtree(f"{HOME}/.claude/sessions", ignore_errors=True)
        shutil.rmtree(f"{HOME}/.claude/projects/{folder}", ignore_errors=True)


def agents_in_terminals(scratch):
    """Three Terminal tabs, each with an earlier conversation resumed at its prompt
    (`claude -r <id>`), as a person did with seven. The stand-in loads plugins as Claude Code
    does, from the folders `CLAUDE_CODE_PLUGIN_DIRS` names, which is how a Terminal tab gives
    it Cellix's, and runs each event's hook as its `hooks/hooks.json` says, through a shell
    from its own process. It writes what Claude Code writes of its process and its
    conversation's transcript, titled, in the stand-in home. The first finishes its turn
    behind the others, the second asks for a permission, the third works on in front: each
    tab's mark says so, and so does the Agents list."""
    tools = f"{scratch}/terminals-bin"
    os.makedirs(tools)
    said = {
        "alpha": ("Refund route for unpaid orders", ["SessionStart", "UserPromptSubmit", "Stop"]),
        "bravo": ("Login redirect after a reset", ["SessionStart", "UserPromptSubmit", "Notification"]),
        "charlie": ("Flaky checkout test", ["SessionStart", "UserPromptSubmit"]),
    }
    for id, (title, events) in said.items():
        lines = [{"type": "user", "message": {"role": "user", "content": title}},
                 {"type": "ai-title", "aiTitle": title, "sessionId": id}]
        with open(f"{tools}/{id}.jsonl", "w") as f:
            f.write("".join(json.dumps(line) + "\n" for line in lines))
        for event in events:
            word = {"session_id": id, "cwd": ROOT, "hook_event_name": event, "source": "resume",
                    "prompt": title, "notification_type": "permission_prompt",
                    "message": "Claude needs your permission to use Bash"}
            with open(f"{tools}/{id}-{event}.json", "w") as f:
                f.write(json.dumps(word))
        with open(f"{tools}/{id}.events", "w") as f:
            f.write(" ".join(events))
    record = ('{"pid":%s,"sessionId":"%s","cwd":"%s","kind":"interactive","entrypoint":"cli",'
              '"name":"queue","nameSource":"derived","status":"busy"}')
    with open(f"{tools}/claude", "w") as f:
        f.write("#!/bin/sh\n"
                "id=$2\n"
                'home="${CLAUDE_CONFIG_DIR:-$HOME/.claude}"\n'
                "folder=$(printf '%s' \"$PWD\" | tr -c 'a-zA-Z0-9' '-')\n"
                'mkdir -p "$home/sessions" "$home/projects/$folder"\n'
                f"cp '{tools}/'\"$id.jsonl\" \"$home/projects/$folder/$id.jsonl\"\n"
                f"printf '{record}' $$ \"$id\" \"$PWD\" > \"$home/sessions/$$.json\"\n"
                "printf '\\033]0;\\342\\234\\263 Claude Code\\007'\n"
                "printf 'Claude Code (stand-in), resumed %s\\n' \"$id\"\n"
                "hook() {\n"
                "  for dir in $(printf '%s' \"$CLAUDE_CODE_PLUGIN_DIRS\" | tr ':' ' '); do\n"
                "    cmd=$(sed -n \"/\\\"$1\\\"/,/\\\"command\\\":/p\" \"$dir/hooks/hooks.json\" 2>/dev/null |"
                " sed -n 's/.*\"command\": \"\\(.*\\)\"$/\\1/p' | head -1 | sed 's/\\\\\"/\"/g')\n"
                f"    [ -n \"$cmd\" ] && sh -c \"$cmd\" < '{tools}/'\"$id-$1.json\"\n"
                "  done\n"
                "}\n"
                f"for event in $(cat '{tools}/'\"$id.events\"); do hook \"$event\"; done\n"
                "exec sleep 300\n")
    os.chmod(f"{tools}/claude", 0o755)
    typed = []
    for id, (title, _) in said.items():
        typed += [*command("New Terminal", F1), ["wait", 1.5], ["keys", f"claude -r {id}\r"],
                  ["until", f"resumed {id}"], ["wait", 1.0]]
    typed += [["until", "Flaky checkout"], ["wait", 1.0]]
    scenes = [
        ("m1-agents-in-terminals", typed),
        ("m1-agents-in-terminals-list", [*typed, *command("List Agents", F1), ["until", "NEEDS YOU"],
                                         ["wait", 0.6]]),
    ]
    folder = "".join(c if c.isascii() and c.isalnum() else "-" for c in ROOT)
    for name, steps in scenes:
        cache = tempfile.mkdtemp(prefix="cx")
        own = os.path.dirname(os.path.abspath(binary))
        env = {"XDG_CACHE_HOME": cache, "PATH": f"{tools}:{own}:{os.environ['PATH']}"}
        shoot(name, steps, CODE_FILE, size="150x44", env=env)
        subprocess.run(["pkill", "-9", "-f", cache])
        shutil.rmtree(cache, ignore_errors=True)
        shutil.rmtree(f"{HOME}/.claude/sessions", ignore_errors=True)
        shutil.rmtree(f"{HOME}/.claude/projects/{folder}", ignore_errors=True)


PROMPT_STAND_IN = r'''import os, sys, tty
# Claude Code's prompt, as far as the keyboard goes: it asks to hear of focus (DECSET 1004),
# hides the terminal's cursor and draws its own, a block, only while told it has the keys.
tty.setraw(0)
focused, typed, waiting = True, "", b""
def draw():
    width = max(20, min(os.get_terminal_size(1).columns - 2, 60))
    cursor = "\x1b[7m \x1b[27m" if focused else " "
    rule = "\x1b[90m" + "─" * width + "\x1b[39m"
    sys.stdout.write(f"\x1b[?25l\x1b[2J\x1b[1;1HClaude Code (stand-in)\x1b[3;1H\x1b[2K{rule}\x1b[4;1H\x1b[2K> {typed}{cursor}"
                     f"\x1b[5;1H\x1b[2K{rule}\x1b[6;1H\x1b[2K\x1b[90m  ? for shortcuts\x1b[39m")
    sys.stdout.flush()
sys.stdout.write("\x1b[?1004h")
draw()
while True:
    came = os.read(0, 1024)
    if not came:
        break
    waiting += came
    while waiting:
        if waiting.startswith(b"\x1b[I") or waiting.startswith(b"\x1b[O"):
            focused, waiting = waiting[2:3] == b"I", waiting[3:]
        elif waiting[:1] == b"\x1b":
            if len(waiting) < 3:
                break
            waiting = waiting[1:]
        else:
            letter, waiting = waiting[:1].decode(errors="ignore"), waiting[1:]
            typed += letter if letter.isprintable() else ""
    draw()
'''


HERO_TURN = r"""import sys, time
o = sys.stdout.write
grey, green, orange, bold, off = "\x1b[90m", "\x1b[32m", "\x1b[38;5;173m", "\x1b[1m", "\x1b[0m"
o(f"{orange}✻{off} {bold}Claude Code{off} {grey}(scripted for the picture){off}\r\n\r\n")
o(f"{grey}>{off} Bound the queue so a fast producer\r\n  can't outrun its consumer\r\n\r\n")
o(f"{green}●{off} {bold}Read{off}(src/queue.rs)\r\n  {grey}⎿  Read 22 lines{off}\r\n\r\n")
o(f"{green}●{off} {bold}Update{off}(src/queue.rs)\r\n  {grey}⎿  Updated with 6 additions{off}\r\n")
for line in ("     15 + pub fn push(&mut self, item: T)",
             "     16 +     -> Result<(), Full> {",
             "     17 +     if self.items.len() == self.limit {",
             "     18 +         return Err(Full);"):
    o(f"{green}{line}{off}\r\n")
o("\r\n")
o(f"{green}●{off} {bold}Bash{off}(cargo test)\r\n  {grey}⎿  test result: ok. 4 passed; 0 failed{off}\r\n\r\n")
o(f"{green}●{off} push() now refuses work once the queue is\r\n"
  f"  full and returns Err(Full), so a fast producer\r\n"
  f"  is told to wait instead of growing the queue.\r\n"
  f"  I added a test that a full queue still pops\r\n"
  f"  in order.\r\n\r\n")
o(f"{grey}{'─' * 46}{off}\r\n> \r\n{grey}{'─' * 46}{off}\r\n")
o("\x1b[2A\x1b[3G")
sys.stdout.flush()
time.sleep(600)
"""


def hero_scene(scratch):
    """The README's first picture: Cellix on its own, code open, and an agent beside it in the
    side pane having finished a turn on that code. The agent is a script that prints a turn
    as Claude Code would show it, and says it's scripted."""
    tools = f"{scratch}/hero-bin"
    os.makedirs(tools, exist_ok=True)
    with open(f"{tools}/hero.py", "w") as f:
        f.write(HERO_TURN)
    with open(f"{tools}/claude", "w") as f:
        f.write(f"#!/bin/sh\nexec python3 -I '{tools}/hero.py'\n")
    os.chmod(f"{tools}/claude", 0o755)
    cache = tempfile.mkdtemp(prefix="cx")
    env = {"XDG_CACHE_HOME": cache, "PATH": f"{tools}:{os.environ['PATH']}"}
    steps = [*command("Open Claude Code", F1), ["until", "in order."], ["wait", 1.0]]
    shoot("00-hero", steps, CODE_FILE, size="170x46", env=env, expect="in order.")
    subprocess.run(["pkill", "-9", "-f", cache])
    shutil.rmtree(cache, ignore_errors=True)


def prompt_keys(scratch):
    """Where the keyboard is, as Claude Code's prompt shows it: its cursor is there only while
    the keys are. The agent is a stand-in that asks to hear of focus and draws its own block
    only while told it has the keys, as Claude Code does. With the keys in the file it has none;
    pressed, it has them and what's typed goes there; with the window behind another, none. Its
    workspace opened again, with its tab in front, starts with the keys in it."""
    tools = f"{scratch}/prompt-bin"
    os.makedirs(tools)
    with open(f"{tools}/prompt.py", "w") as f:
        f.write(PROMPT_STAND_IN)
    with open(f"{tools}/claude", "w") as f:
        f.write(f"#!/bin/sh\nexec python3 -I '{tools}/prompt.py'\n")
    os.chmod(f"{tools}/claude", 0o755)
    opened = [*command("Open Claude Code", F1), ["until", "for shortcuts"], ["wait", 0.4]]
    in_file = [*opened, ["click", *ON("pub struct")], ["wait", 0.8]]
    typed = [*in_file, ["click", *ON("for shortcuts")], ["keys", "fix the queue"],
             ["until", "fix the queue"], ["wait", 0.6]]
    # The window goes behind another: the terminal says so (focus reporting's CSI O).
    behind = [*opened, ["keys", "\\e[O"], ["wait", 0.8]]
    cache = tempfile.mkdtemp(prefix="cx")
    env = {"XDG_CACHE_HOME": cache, "PATH": f"{tools}:{os.environ['PATH']}"}
    shoot("m1-prompt-keys-in-file", in_file, CODE_FILE, size="150x44", env=env,
          setup_for=("m1-prompt-keys-reopened",))
    # The same project opened again, with nothing named: the agent kept running, its tab in
    # front, and the keyboard starts in it, so the first keys go there.
    again = [["until", "for shortcuts"], ["wait", 0.8], ["keys", "go on"], ["until", "> go on"],
             ["until", "pub struct Queue<T>"], ["wait", 0.6]]
    shoot("m1-prompt-keys-reopened", again, size="150x44", env=env)
    subprocess.run(["pkill", "-9", "-f", cache])
    shutil.rmtree(cache, ignore_errors=True)
    for name, steps in (("m1-prompt-keys-typed", typed), ("m1-prompt-keys-window-behind", behind)):
        cache = tempfile.mkdtemp(prefix="cx")
        env = {"XDG_CACHE_HOME": cache, "PATH": f"{tools}:{os.environ['PATH']}"}
        shoot(name, steps, CODE_FILE, size="150x44", env=env)
        subprocess.run(["pkill", "-9", "-f", cache])
        shutil.rmtree(cache, ignore_errors=True)


def team_scenes(scratch):
    """An agent starting another: the card that asks the person first, and the helper once
    it's allowed. Both agents are stand-ins on PATH. Claude Code's starts Codex's through the
    real `cellix agent run`; Codex's says it's ready through Cellix's real hook, takes its task
    and prints what it was given."""
    tools = f"{scratch}/team-bin"
    os.makedirs(tools)
    task = "Review the changes in src/queue.rs. Leave each finding with cellix suggest."
    # Each runs its hook through a shell, as an agent does, so the hook's report is the
    # stand-in's own and Cellix takes it for its session. Keep the shell alive
    # with a trailing command so it cannot exec the hook in place of itself.
    def hook(kind, said, agent=""):
        named = f" --agent {agent}" if agent else ""
        said_file = f"{tools}/{kind}-{agent or 'claude'}.json"
        with open(said_file, "w") as f:
            f.write(json.dumps(said))
        return f"sh -c \"'{binary}' hook{named} {kind} < '{said_file}' >/dev/null; true\"\n"
    lead = {"session_id": "lead-1", "cwd": ROOT}
    with open(f"{tools}/claude", "w") as f:
        f.write("#!/bin/sh\nprintf 'Claude Code (stand-in)\\n'\n"
                "printf 'I will hand the review to a helper.\\n'\n"
                + hook("prompt", {**lead, "prompt": "Review the queue"}) +
                f"'{binary}' agent run --name reviewer codex '{task}' >/dev/null &&\n"
                "printf 'Asked reviewer to look over the queue.\\n'\n"
                "exec sleep 300\n")
    with open(f"{tools}/codex", "w") as f:
        f.write("#!/bin/sh\nprintf 'Codex (stand-in)\\n'\n"
                + hook("session-start", {"session_id": "rev-1", "cwd": ROOT}, "Codex") +
                "while IFS= read -r line; do printf 'got: %s\\n' \"$line\"; done\n")
    for name in ("claude", "codex"):
        os.chmod(f"{tools}/{name}", 0o755)
    asks = [*command("Open Claude Code", F1), ["until", "stand-in"], ["until", "wants to start"],
            ["wait", 0.6]]
    # Allow, the last of the card's buttons, by its own words: 27 columns past Deny landed on
    # Always Allow Here in a narrow pane, and the consent it kept was never asked for again.
    # Then the lead says so once the helper has started: in a narrow pane the helper's tab is
    # its mark alone, and "Codex" was waited for there in vain.
    allowed = [*asks, ["click", *ON("Allow", 1, 0, -1)], ["gone", "wants to start"],
               ["until", "Asked reviewer"], ["wait", 1.5]]
    scenes = [
        ("170-agent-asks", asks, {}),
        ("170-agent-asks-light", asks, {"background": "eff1f5"}),
        ("170-agent-asks-narrow", asks, {"size": "100x40"}),
        # Over the side pane filling the window, where the card once stood behind it.
        ("170-agent-asks-full", [*asks, *command("View: Toggle Maximized Side Pane"),
                                 ["until", "⤡"],
                                 ["until", "wants to start"], ["wait", 0.6]], {}),
        # The wish in Notifications: a press shows the card that asks (#365).
        ("170-agent-asks-inbox", [*asks, *SHOW_NOTIFICATIONS, ["until", "NEEDS YOU"],
                                  ["move", *ON("wants to start")], ["wait", 0.5]], {}),
        ("170-agent-asks-inbox-narrow", [*asks, *SHOW_NOTIFICATIONS, ["until", "NEEDS YOU"],
                                         ["move", *ON("wants to start")], ["wait", 0.5]], {"size": "100x40"}),
        ("171-agent-started", allowed, {}),
        ("172-agents-helper", [*allowed, *LIST_AGENTS, ["until", "reviewer"], ["wait", 0.6]], {}),
        ("173-peek", [*allowed, *LIST_AGENTS, ["until", "reviewer"], ["click", *ON("reviewer")], ["until", "Open in Tab"], ["wait", 0.8]], {}),
        ("173-peek-light", [*allowed, *LIST_AGENTS, ["until", "reviewer"], ["click", *ON("reviewer")], ["until", "Open in Tab"], ["wait", 0.8]], {"background": "eff1f5"}),
        ("173-peek-narrow", [*allowed, *LIST_AGENTS, ["until", "reviewer"], ["click", *ON("reviewer")], ["until", "Open in Tab"], ["wait", 0.8]], {"size": "100x40"}),
        # Ctrl+click on the helper's name in the lead's own words opens it the same way.
        ("174-name-peek", [*allowed, ["until", "Asked reviewer"], ["ctrl", *ON("Asked reviewer", 7)], ["until", "Open in Tab"], ["wait", 0.8]], {}),
        # The agents layout's list keeps the helper right under its agent, and a press on it
        # shows it over the panes, where nothing drew it (to-do #128).
        ("175-layout-helper", [*allowed, *command("Layout: Agents", F1), ["until", "reviewer"], ["wait", 0.8]], {"size": "180x44"}),
        # The list's row, the last that says it: the lead's own words say "reviewer" first.
        ("176-layout-peek", [*allowed, *command("Layout: Agents", F1), ["until", "reviewer"], ["click", *ON("reviewer", 1, 0, -1)], ["until", "Open in Tab"], ["wait", 0.8]], {"size": "180x44"}),
    ]
    # The broker socket is keyed by workspace path under TMPDIR. Separate
    # caches alone cannot keep a previous scene's helper out of this one.
    for name, steps, extra in scenes:
        env = {"PATH": f"{tools}:{os.environ['PATH']}"}
        if "CELLIX_TIER" in extra:
            env["CELLIX_TIER"] = extra.pop("CELLIX_TIER")
        with tempfile.TemporaryDirectory(prefix="cxt") as sockets:
            env["TMPDIR"] = sockets
            shoot(name, steps, CODE_FILE, **{"size": "150x44", **extra}, env=env)


def lead_scenes(scratch):
    """Two leads with helpers under them in the lists and the tab rows (#250): each lead's
    colour, one folded, and one that has ended while its helper goes on. Stand-ins on PATH:
    Claude Code's starts gate and ports, Gemini's starts desk to outlive it, all through the
    real `cellix agent run`, and ports then asks the person something."""
    tools = f"{scratch}/lead-bin"
    os.makedirs(tools)

    def hook(kind, said, agent):
        named = "" if agent == "claude" else f" --agent {agent}"
        return (f"printf '%s' '{json.dumps(said)}' | sed \"s/NAME/$CELLIX_NAME/\" "
                f"| sh -c \"'{binary}' hook{named} {kind} >/dev/null; true\"\n")

    session = {"session_id": "lead-NAME", "cwd": ROOT}
    scripts = {
        # A second Claude Code is the third lead, with one helper.
        "claude": 'if [ "$CELLIX_NAME" = claude-2 ]; then\n'
        + hook("prompt", {**session, "prompt": "Notes"}, "claude")
        + f"'{binary}' agent run --name notes codex 'Write the notes' >/dev/null\n"
          "printf 'Notes started.\\n'\nexec sleep 300\nfi\n"
        + hook("prompt", {**session, "prompt": "Release"}, "claude")
        + f"'{binary}' agent run --name gate codex 'Run the gate' >/dev/null\n"
          f"'{binary}' agent run --name ports codex 'Check the ports' >/dev/null\n"
          "printf 'Both started.\\n'\nexec sleep 300\n",
        "gemini": hook("prompt", {**session, "prompt": "Desktop"}, "Gemini")
        + f"'{binary}' agent run --outlive-parent --name desk codex 'Try Desktop' >/dev/null\n"
          "printf 'Desk started.\\n'\n"
          f"while [ ! -e '{tools}/stop' ]; do sleep 0.2; done\n",
        "codex": hook("session-start", session, "Codex")
        # In the scenes of deeper families, gate starts a helper of its own once it's told to,
        # so its question never comes among the others'.
        + f"if [ \"$CELLIX_NAME\" = gate ] && [ -e '{tools}/deeper' ]; then\n"
          f"while [ ! -e '{tools}/probe' ]; do sleep 0.2; done\n"
          f"'{binary}' agent run --name probe codex 'Probe it' >/dev/null; fi\n"
        + 'if [ "$CELLIX_NAME" = ports ]; then sleep 1\n'
        + hook("notify", {**session, "notification_type": "permission_prompt",
                          "message": "Codex needs your permission to run lsof"}, "Codex")
        + "fi\nwhile IFS= read -r line; do printf 'got: %s\\n' \"$line\"; done\n",
    }
    for name, script in scripts.items():
        with open(f"{tools}/{name}", "w") as f:
            f.write("#!/bin/sh\n" + script)
        os.chmod(f"{tools}/{name}", 0o755)
    allow = [["until", "wants to start"], ["wait", 0.6], ["click", *ON("Allow", 1, 0, -1)],
             ["gone", "wants to start"]]
    started = [*command("Open Claude Code", F1), *allow, *allow, ["until", "Both started"],
               *command("Open Gemini CLI", F1), *allow, ["until", "Desk started"], ["wait", 2.0]]
    listed = [*started, *LIST_AGENTS, ["until", "desk"], ["wait", 1.0]]
    layout = [*started, *command("Layout: Agents", F1), ["until", "WORKSPACES"], ["wait", 1.2]]
    folded = [*layout, ["click", *ON("claude-1", 7)], ["until", "\u25b8 2"], ["wait", 0.6]]
    # Its letters are whole columns there, so its chevron stands further along.
    folded_cells = [*layout, ["click", *ON("claude-1", 9)], ["until", "\u25b8 2"], ["wait", 0.6]]
    # In the side pane's list, where it says which helper asks, and what.
    folded_list = [*listed, ["click", *ON("claude-1", 7)], ["until", "\u25b8 2"], ["wait", 0.6]]
    folded_list_cells = [*listed, ["click", *ON("claude-1", 9)], ["until", "\u25b8 2"], ["wait", 0.6]]
    # A helper with a tab of its own, which starts with its lead's colour.
    tabbed = [*listed, ["click", *ON("gate", 1, 0, -1)], ["until", "got: "], ["wait", 1.0]]
    orchid = [*listed, ["click", *ON("desk", 1, 0, -1)], ["until", "got: "], ["wait", 1.0]]
    tabbed_layout = [*tabbed, *command("Layout: Agents", F1), ["until", "WORKSPACES"], ["wait", 1.2]]
    # A helper of a helper, and a third lead, which wears the first's colour again.
    deeper = [["run", f"rm -f '{tools}/probe'"], *started,
              ["run", f"touch '{tools}/probe'"], *allow, ["wait", 1.0],
              *command("Open Claude Code", F1), *allow, ["until", "Notes started"], ["wait", 2.0]]
    deeper_listed = [*deeper, *LIST_AGENTS, ["until", "probe"], ["until", "notes"], ["wait", 1.0]]
    deeper_layout = [*deeper, *command("Layout: Agents", F1), ["until", "WORKSPACES"],
                     ["until", "probe"], ["wait", 1.2]]
    # In a list this narrow the text under the pixels has the state's word over the names.
    deeper_narrow = [*deeper, *command("Layout: Agents", F1), ["until", "WORKSPACES"], ["wait", 2.0]]
    ended = [*listed, ["run", f"touch '{tools}/stop'"], ["until", "not here now"], ["wait", 1.0]]
    light = {"background": "eff1f5"}
    cells = {"CELLIX_TIER": "cells"}
    scenes = [
        ("250-leads-list", listed, {}),
        ("250-leads-list-light", listed, light),
        ("250-leads-list-cells", listed, cells),
        ("250-leads-list-narrow", listed, {"size": "100x40"}),
        ("250-leads-ended", ended, {}),
        ("250-leads-layout", layout, {"size": "180x44"}),
        ("250-leads-layout-light", layout, {"size": "180x44", **light}),
        ("250-leads-layout-cells", layout, {"size": "180x44", **cells}),
        ("250-leads-layout-narrow-light", layout, {"size": "96x46", **light}),
        ("250-leads-folded", folded, {"size": "180x44"}),
        ("250-leads-folded-light", folded, {"size": "180x44", **light}),
        ("250-leads-folded-cells", folded_cells, {"size": "180x44", **cells}),
        ("250-leads-folded-list", folded_list, {}),
        ("250-leads-folded-list-light", folded_list, light),
        ("250-leads-folded-list-narrow", folded_list, {"size": "100x40"}),
        ("250-leads-folded-list-cells", folded_list_cells, cells),
        ("250-leads-ended-light", ended, light),
        ("250-leads-deeper-list", deeper_listed, {}),
        ("250-leads-deeper-layout", deeper_layout, {"size": "180x44"}),
        ("250-leads-deeper-layout-light", deeper_layout, {"size": "180x44", **light}),
        ("250-leads-deeper-layout-narrow", deeper_narrow, {"size": "96x46"}),
        ("250-leads-tab-orchid-light", orchid, {"size": "180x44", **light}),
        ("250-leads-tab", tabbed, {"size": "180x44"}),
        ("250-leads-layout-tab", tabbed_layout, {"size": "180x44"}),
        ("250-leads-layout-tab-light", tabbed_layout, {"size": "180x44", **light}),
    ]
    for name, steps, extra in scenes:
        extra = dict(extra)
        if os.path.exists(f"{tools}/stop"):
            os.unlink(f"{tools}/stop")
        if "deeper" in name:
            open(f"{tools}/deeper", "w").close()
        elif os.path.exists(f"{tools}/deeper"):
            os.unlink(f"{tools}/deeper")
        env = {"PATH": f"{tools}:{os.environ['PATH']}"}
        if "CELLIX_TIER" in extra:
            env["CELLIX_TIER"] = extra.pop("CELLIX_TIER")
        with tempfile.TemporaryDirectory(prefix="cxt") as sockets:
            env["TMPDIR"] = sockets
            shoot(name, steps, CODE_FILE, **{"size": "150x44", **extra}, env=env)


def waiting_change_scenes(scratch):
    """A change an agent proposes and waits on, put aside by a page or Esc (#267). Claude Code
    is a stand-in that proposes it through the real IDE connection, as Claude Code does, and
    waits for the answer. Nothing it starts asks anything else."""
    tools = f"{scratch}/proposes"
    os.makedirs(tools, exist_ok=True)
    with open(f"{tools}/claude", "w") as f:
        f.write(f"#!{sys.executable}\n" + PROPOSES)
    os.chmod(f"{tools}/claude", 0o755)
    # In a narrow window the letters, narrower than their columns, stand beside the details
    # where the text of the screen has them overlap: the words' start is what's sure.
    waits = "A proposed change"
    # The same change and its question in a window of the state route.
    there = [*command("Open Claude Code", F1), ["until", "Accept"], ["until", "Retried once"],
             ["wait", 0.8]]
    reason = [*there, ["click", *ON("Reject")], ["until", "Why reject"],
              ["keys", "Keep the original retry rule"], ["wait", 0.5]]
    shown = [*command("Open Claude Code", F1), ["until", "Accept"], ["until", "Retried once"],
             ["wait", 0.8]]
    # The sidebar's list leaves the proposal in view; Settings covers it, and its bar says so.
    todos = [*shown, *command("Show To-dos", F1), ["until", "No to-dos yet"], ["wait", 0.8]]
    settings = [*shown, *command("Open Settings", F1), ["until", waits], ["wait", 0.8]]
    back = [*settings, ["click", [waits]], ["until", "Accept"], ["wait", 0.8]]
    light = {"background": "eff1f5"}
    # A proposal on an open state Review. Two hunks let a decision remain visible
    # before the last answer goes back to the program.
    # Submit the command and start typing in a single terminal write.
    typing = [*command("Open Claude Code", F1)[:-2], ["keys", "\rfirst words\r"],
              ["until", "Agent heard first words"], ["wait", 0.8]]
    launched = [*command("Open Claude Code", F1), ["until", "Proposing a change"], ["wait", 0.8]]
    starters = [*launched, ["click", *ON("+", 0)], ["until", "ROLES"], ["wait", 0.4]]
    inspect = [*command("Git: Review Changes", F1), ["until", "Retried once"], ["until", "Accept"], ["wait", 0.8]]
    # The program owns the keyboard. Click the file, or put the full-width
    # program away before using the editor's command palette at 64 columns.
    proposal = [*launched, ["click", *ON("VecDeque")], *inspect]
    returned = [*launched, ["keys", CTRL("j")], ["until", "VecDeque"], *inspect]
    # The first Accept is the whole file's: the second answers the first change alone.
    accepted = [*proposal, ["click", *ON("Accept", 1, 0, 1)], ["until", "Accepted"], ["wait", 0.6]]
    # Exercise a resize with the pending proposal and its controls in view.
    compact = [*proposal, ["resize", 64, 40], ["until", "Retried once"], ["until", "Accept"], ["wait", 0.6]]
    for name, steps, extra in [
        ("267-state-program-typing", typing, {}),
        ("267-state-program-typing-light", typing, light),
        ("267-state-program", launched, {}),
        ("267-state-start-menu", [*starters, ["move", *ON("Tester")], ["wait", 0.4]], {}),
        ("267-state-start-menu-light", starters, light),
        ("267-state-start-menu-narrow", starters, {"size": "64x40"}),
        ("267-state-program-light", launched, light),
        ("267-state-program-narrow", launched, {"size": "64x40"}),
        ("267-state-program-narrow-light", launched, {"size": "64x40", **light}),
        ("267-state-program-back", returned, {"size": "64x40"}),
        ("267-state-program-back-light", returned, {"size": "64x40", **light}),
        ("267-state-proposal", proposal, {}),
        ("267-state-proposal-light", proposal, light),
        ("267-state-proposal-narrow", compact, {}),
        ("267-state-proposal-narrow-light", compact, light),
        ("267-state-proposal-accepted", accepted, {}),
        ("267-state-proposal-accepted-light", accepted, light),
        ("267-state-change-shown", there, {}),
        ("267-state-change-reason", reason, {}),
        ("267-state-change-reason-light", reason, light),
        ("267-change-shown", shown, {}),
        ("267-change-two", [*shown, ["until", "Leave the queue intact"]], {}),
        ("267-change-two-light", [*shown, ["until", "Leave the queue intact"]], light),
        ("267-change-compact", [*shown, ["keys", CTRL("j")], ["resize", 40, 40],
                                ["until", "Retried once"], ["wait", 0.6]], {}),
        ("267-change-reason", [*shown, ["click", *ON("Reject")], ["until", "Why reject"],
                               ["keys", "Keep the original retry rule"], ["wait", 0.5]], {}),
        ("267-change-aside-todos", todos, {}),
        ("267-change-aside-todos-light", todos, light),
        ("267-change-aside-todos-narrow", todos, {"size": "96x40"}),
        ("267-change-aside-settings", settings, {}),
        ("267-change-shown-light", shown, light),
        ("267-change-aside-todos-cells", todos, {"CELLIX_TIER": "cells"}),
        ("267-change-back", back, {}),
    ]:
        with tempfile.TemporaryDirectory(prefix="cxt") as sockets:
            env = {"PATH": f"{tools}:{os.environ['PATH']}", "TMPDIR": sockets}
            if name.startswith("267-change-two"):
                env["TOUR_TWO_HUNKS"] = "1"
            if name.startswith("267-state-"):
                env.update(CELLIX_STATE="on", TOUR_TWO_HUNKS="1")
                if name.startswith("267-state-program-typing"):
                    env["TOUR_EARLY_WORDS"] = "1"
            if "CELLIX_TIER" in extra:
                env["CELLIX_TIER"] = extra.pop("CELLIX_TIER")
            shoot(name, steps, CODE_FILE, **{"size": "150x44", **extra}, env=env)


# A Claude Code that proposes one change to the first Rust file here and waits for the answer.
PROPOSES = r"""
import base64, glob, json, os, socket, struct, time
print("Claude Code\n\n  Proposing a change", flush=True)
if os.environ.get("TOUR_EARLY_WORDS"):
    print("Agent heard " + input(), flush=True)
port = int(os.environ["CLAUDE_CODE_SSE_PORT"])
config = os.environ.get("CLAUDE_CONFIG_DIR") or os.path.expanduser("~/.claude")
with open(f"{config}/ide/{port}.lock") as f:
    token = json.load(f)["authToken"]
s = socket.create_connection(("127.0.0.1", port))
key = base64.b64encode(os.urandom(16)).decode()
s.sendall((f"GET / HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nUpgrade: websocket\r\n"
           f"Connection: Upgrade\r\nSec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\n"
           f"x-claude-code-ide-authorization: {token}\r\n\r\n").encode())
assert b"101" in s.recv(4096)
path = os.path.abspath((glob.glob("src/*.rs") or glob.glob("*.*"))[0])
with open(path) as f:
    lines = f.read().split("\n")
if os.environ.get("TOUR_TWO_HUNKS"):
    lines[14:14] = ["// Leave the queue intact on failure."]
lines[1:1] = ["// Retried once, then given up."]
call = json.dumps({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {
    "name": "openDiff", "arguments": {"old_file_path": path, "new_file_path": path,
                                      "new_file_contents": "\n".join(lines),
                                      "tab_name": "proposed"}}}).encode()
mask = os.urandom(4)
size = (bytes([0x80 | len(call)]) if len(call) < 126 else
        bytes([0x80 | 126]) + struct.pack(">H", len(call)) if len(call) < 65536 else
        bytes([0x80 | 127]) + struct.pack(">Q", len(call)))
s.sendall(b"\x81" + size + mask + bytes(b ^ mask[i % 4] for i, b in enumerate(call)))
while s.recv(4096):
    pass
time.sleep(300)
"""


def reviewer_scenes(scratch):
    """Review with an agent: the menu from Review's list, and what the agent suggests under
    its line. Codex is a stand-in on PATH that leaves one finding through the real
    `cellix suggest` as it starts, as the Reviewer role tells it to."""
    tools = f"{scratch}/review-bin"
    os.makedirs(tools)
    with open(f"{tools}/codex", "w") as f:
        f.write("#!/bin/sh\nprintf 'Codex (stand-in)\\n'\n"
                f"'{binary}' suggest src/queue.rs 24 Clarity '/// Returned when the queue is full.' "
                "'Say what a caller should do when it gets this.' >/dev/null 2>&1\n"
                "printf 'Left 1 finding.\\n'\n"
                "exec sleep 300\n")
    os.chmod(f"{tools}/codex", 0o755)
    # The menu lists the agents installed, here the stand-in Codex, and ends with the row that
    # sets up more.
    menu = [["keys", "\u0007"], ["until", "Review with"], ["click", *ON("Review with")],
            ["until", "Set up more"], ["wait", 0.4]]
    found = [*menu, ["click", *ON("Codex")], ["until", "Suggested by Codex"], ["wait", 1.0]]
    # A comment of the person's on the same line, begun by its number.
    said = [*found, ["click", *ON("End of this file")], ["until", "Full"], ["wait", 0.4],
            ["click", *ON("/// Returned when the queue", -4, 0, -1)], ["until", "Comment on line 24"],
            ["keys", "Which callers see this?"], ["until", "Which callers"],
            ["keys", "\r"], ["until", "Your comment"], ["wait", 0.6]]
    scenes = [
        ("175-review-with", menu, {}),
        ("175-state-review", menu[:2] + [["wait", 0.6]], {}),
        ("175-state-review-with", menu, {}),
        ("175-state-review-narrow", [*command("Agent: Review Changes with"),
                                     ["until", "Set up more"], ["wait", 0.4]],
                                     {"size": "72x34", "background": "eff1f5"}),
        ("175-state-review-settings", [*menu, ["click", *ON("Set up more")],
                                       ["until", "Your agents"], ["wait", 0.5]], {}),
        ("175-state-review-find", [*menu[:2], ["click", *ON("queue.rs")], ["until", "Returned when"], ["keys", CTRL("f")], ["keys", "full"], ["until", "1 of"],
                                   ["keys", "\r"], ["until", "2 of"], ["wait", 0.4]], {}),
        ("175-state-review-find-light", [*menu[:2], ["click", *ON("queue.rs")], ["until", "Returned when"], ["keys", CTRL("f")], ["keys", "full"], ["until", "1 of"],
                                         ["wait", 0.4]], {"background": "eff1f5"}),
        ("176-review-suggested", found, {}),
        ("176-review-suggested-light", found, {"background": "eff1f5"}),
        ("176-state-review-suggested", found, {}),
        ("176-review-said", said, {}),
        ("176-state-review-said", said, {}),
        ("176-state-review-said-light", said, {"background": "eff1f5"}),
        ("176-state-review-said-narrow", said, {"size": "120x40"}),
        ("176-state-review-writing", said[:-3], {}),
        ("176-review-said-narrow", said, {"size": "120x40"}),
        ("176-review-writing", said[:-3], {}),
    ]
    threads = f"{ROOT}/.cellix/threads.json"
    for name, steps, extra in scenes:
        # Each starts with no finding: the light one began with the dark one's, so it saw
        # "Suggested by Codex" at once and was pictured before its Codex had started.
        if os.path.exists(threads):
            os.unlink(threads)
        cache = tempfile.mkdtemp(prefix="cx")
        env = {"XDG_CACHE_HOME": cache, "PATH": f"{tools}:{os.environ['PATH']}"}
        if name.startswith(("175-state-", "176-state-")):
            env["CELLIX_STATE"] = "on"
        shoot(name, steps, CODE_FILE, **{"size": "150x44", **extra}, env=env)
        subprocess.run(["pkill", "-9", "-f", cache])
        shutil.rmtree(cache, ignore_errors=True)
    # What the finding leaves in the file: its line's ◆ in the gutter. Then the finding goes,
    # or every later scene of this file has it: 02-code showed a ◆ that 0.10.2 didn't.
    # It writes the finding itself, as `cellix suggest` leaves it, so it shows alone too.
    os.makedirs(f"{ROOT}/.cellix", exist_ok=True)
    finding = {"id": 1, "file": CODE_FILE, "line": 24, "quote": "/// Returned when the queue is full.",
               "text": "Say what a caller should do when it gets this.", "replies": [],
               "resolved": False, "told": 0, "asked": False, "kind": "Clarity",
               "suggested_by": "Codex"}
    with open(threads, "w") as f:
        json.dump([finding], f)
    shoot("177-code-comment-mark", [["wait", 1.0]], CODE_FILE, cellix=True)
    if os.path.exists(threads):
        os.unlink(threads)


def review_release_scenes(scratch):
    """Review's parts from 0.36.0: the TO REVIEW queue of an agent's turns, the files grouped
    by agent where two agents' work meets, the proof an agent attached (EVIDENCE), and the
    Discarded row with Undo. Turns are logged as the hooks log them, with real checkpoints, so
    Review reads what each turn changed from git."""
    import time

    def make(name, turns, proof=None):
        root = f"{scratch}/{name}"
        os.makedirs(root)
        project(root)
        with open(f"{root}/.git/info/exclude", "a") as f:
            f.write(".cellix/\n")
        for agent, text, edits in turns:
            now = int(time.time() * 1000)
            event = {"kind": "prompt", "at": now, "session": agent, "agent": agent,
                     "text": text, "threads": 0}
            env = {**os.environ, "CELLIX_TASK_EVENT": json.dumps(event), "CELLIX_TASK_ROOT": root}
            subprocess.run([binary, "checkpoint", text[:60]], cwd=root, env=env, capture_output=True)
            for path, words in edits:
                os.makedirs(os.path.dirname(f"{root}/{path}"), exist_ok=True)
                with open(f"{root}/{path}", "a") as f:
                    f.write(words)
            time.sleep(1.1)
        if proof:
            agent, note, words = proof
            kept = f"{scratch}/{name}-proof.txt"
            with open(kept, "w") as f:
                f.write(words)
            env = {**os.environ, "CELLIX_AGENT": agent}
            subprocess.run([binary, "evidence", kept, note], cwd=root, env=env, capture_output=True)
        return root

    one = [("Claude Code", "Bound the queue so a fast producer can't outrun it.",
            [("src/limits.rs", "pub const LIMIT: usize = 64;\n")]),
           ("Claude Code", "Refuse a push past the limit and test it.",
            [("src/queue.rs", "\n#[test]\nfn refuses_past_limit() {}\n"),
             ("src/limits.rs", "pub const BURST: usize = 8;\n")])]
    two = [("Claude Code", "Route orders through the queue.",
            [("src/orders.rs", "fn order() {}\n"), ("src/shared.rs", "fn one() {}\n")]),
           ("Codex", "Add limits to the shared module.",
            [("src/shared.rs", "fn two() {}\n"), ("src/limits.rs", "fn limit() {}\n")])]
    queued = make("review-queue", one)
    grouped = make("review-agents", two)
    proved = make("review-evidence", one,
                  ("Claude Code", "cargo test passes",
                   "running 4 tests\ntest queue::refuses_past_limit ... ok\ntest result: ok. 4 passed\n"))
    review = [["keys", "\u0007"], ["until", "CHANGES"], ["wait", 1.0]]
    shoot("270-review-queue", review, cwd=queued, size="150x44", cellix=True, expect="TO REVIEW")
    shoot("270-review-queue-light", review, cwd=queued, size="150x44", cellix=True, expect="TO REVIEW",
          background="eff1f5")
    shoot("271-review-agents", review, cwd=grouped, size="150x44", cellix=True,
          expect="More than one agent")
    shoot("272-review-evidence", review, cwd=proved, size="150x44", cellix=True, expect="EVIDENCE")
    # Discard in a project of its own. The hover scene still needs the PLAN.md edit.
    discarded = make("discarded", [])

    shoot("273-review-discarded",
          [*review, ["click", *ON("Discard", 0)], ["until", "Why discard it?"],
           ["keys", "\r"], ["until", "Undo"], ["wait", 0.5]],
          os.path.join(discarded, "src/queue.rs"), cwd=discarded, size="150x44", expect="Undo")


def usage_scene(scratch):
    """The Agents tab's USAGE section: how full an agent's context is and what its session has
    taken in and given out, read from its transcript. The stand-in Claude Code tells Cellix's
    hook where its transcript is, and the transcript says what Claude Code writes."""
    tools = f"{scratch}/usage-bin"
    os.makedirs(tools)
    transcript = f"{tools}/session.jsonl"
    with open(transcript, "w") as f:
        for n, (made, cached) in enumerate([(2000, 30000), (3000, 60000), (4000, 98000)]):
            f.write(json.dumps({"type": "assistant", "cwd": ROOT, "message": {
                "id": f"m{n}", "model": "claude-opus-5-5", "role": "assistant",
                "content": [{"type": "text", "text": "Working on the queue."}],
                "usage": {"input_tokens": 2, "cache_creation_input_tokens": made,
                          "cache_read_input_tokens": cached, "output_tokens": 900}}}) + "\n")
    said = f"{tools}/prompt.json"
    with open(said, "w") as f:
        f.write(json.dumps({"session_id": "usage-1", "cwd": ROOT, "prompt": "Bound the queue",
                            "transcript_path": transcript}))
    with open(f"{tools}/claude", "w") as f:
        f.write("#!/bin/sh\nprintf 'Claude Code (stand-in)\\n'\n"
                f"sh -c \"'{binary}' hook prompt < '{said}' >/dev/null; true\"\n"
                "exec sleep 300\n")
    os.chmod(f"{tools}/claude", 0o755)
    steps = [*command("Open Claude Code", F1), ["until", "stand-in"], ["wait", 2.0],
             *LIST_AGENTS, ["until", "USAGE"], ["wait", 0.6]]
    with tempfile.TemporaryDirectory(prefix="cxt") as sockets:
        env = {"PATH": f"{tools}:{os.environ['PATH']}", "TMPDIR": sockets}
        shoot("274-agents-usage", steps, CODE_FILE, size="150x44", env=env, expect="USAGE")


def ask_scenes(scratch):
    """Ask, a side question about a selection: the field under the words, an answer streaming
    in, the answer whole with its buttons, a follow-up being typed, and Ask with no agent
    installed. Claude Code is a stand-in on a PATH of its own that prints what the real one
    prints for a made-up answer: no real agent runs, and nothing here is anyone's words."""
    tools = f"{scratch}/ask-bin"
    slow = f"{scratch}/ask-slow-bin"
    marked = f"{scratch}/ask-markdown-bin"
    for folder in (tools, slow, marked):
        os.makedirs(folder)
    answer = ("Softmax turns the similarity scores into weights: it raises e to each score and "
              "divides by their sum, so every weight is positive and they add up to one. Here it "
              "makes each output a weighted average of the inputs, the larger scores counting more.")
    init = json.dumps({"type": "system", "subtype": "init", "session_id": "side-tour"})
    def delta(text):
        return json.dumps({"type": "stream_event", "event": {"type": "content_block_delta",
                                                            "delta": {"type": "text_delta", "text": text}}})
    first, rest = answer[:62], answer[62:]
    whole = [init, delta(first), delta(rest),
             json.dumps({"type": "result", "subtype": "success", "is_error": False, "result": answer})]
    # An answer in Markdown, as agents write them: a heading, bold, code, a list and a table.
    table = ("### Softmax or a plain sum\n\nSoftmax keeps **every weight positive**, even for a "
             "negative score; dividing by the sum doesn't.\n\n- `exp` makes the larger scores count "
             "more\n- a temperature sharpens or flattens the weights\n\n"
             "| Scores | Plain sum | Softmax |\n|---|---|---|\n| 2, 1, 1 | 0.50, 0.25, 0.25 | "
             "0.58, 0.21, 0.21 |\n| 2, -1, 1 | 1.00, -0.50, 0.50 | 0.71, 0.04, 0.26 |\n")
    marked_lines = [init, json.dumps({"type": "result", "subtype": "success", "is_error": False,
                                      "result": table})]
    # The streaming one stops after its first words, as a run still thinking does.
    for folder, lines, tail in ((tools, whole, ""), (slow, [init, delta(first)], "exec sleep 300\n"),
                                (marked, marked_lines, "")):
        with open(f"{folder}/lines", "w") as f:
            f.write("\n".join(lines) + "\n")
        with open(f"{folder}/claude", "w") as f:
            f.write(f"#!/bin/sh\ncat > /dev/null\ncat '{folder}/lines'\n{tail}")
        os.chmod(f"{folder}/claude", 0o755)
    # Only the stand-in and the system's own tools: never a real agent's command line.
    system = "/usr/bin:/bin:/usr/sbin:/sbin"
    field = [["wait", 1.5], ["double", *SOFTMAX], ["wait", 0.5], ["click", *ON("Ask (Alt")],
             ["until", "Simplify"], ["wait", 0.4]]
    cell_field = [["wait", 1.5], ["double", *ON("softmax", 3)], ["wait", 0.5],
                  ["keys", "\x1ba"], ["until", "Simplify"], ["wait", 0.4]]
    if CELLS:
        field = cell_field
    asked = [*field, ["keys", "What does it do here?\r"]]
    done = [*asked, ["until", "Make a Comment"], ["wait", 0.6]]
    md_done = [*field, ["keys", "Why not divide by the sum?\r"], ["until", "Make a Comment"],
               ["wait", 0.6]]
    # On cells the word's letters are the page's own, where the pixels' cells hold others, and
    # Ask is its key, Alt+A.
    md_cells = [*cell_field, *md_done[len(field):]]
    follow = [*done, ["click", *ON("Follow Up")], ["until", "Ask a follow-up"],
              ["keys", "And in one line?"], ["wait", 0.6]]
    # A question longer than the field is wide wraps under one box, and the caret's line shows.
    long_question = ("Why a softmax and not a plain normalisation by the sum, and would a "
                     "temperature change what the weights mean for the outputs here?")
    long = [*field, ["keys", long_question], ["wait", 0.6]]
    scenes = [
        ("q1-ask-field", field, tools, {}),
        ("q1-ask-preview", [*field, ["click", *ON("Preview")], ["until", "What Ask will send"],
                            ["wait", 0.4]], tools, {}),
        ("q1-ask-field-long", long, tools, {}),
        ("q1-ask-field-light", field, tools, {"background": "eff1f5"}),
        ("q2-ask-streaming", [*asked, ["until", "Softmax turns"], ["wait", 0.8]], slow, {}),
        ("q3-ask-answer", done, tools, {}),
        ("q3-ask-answer-light", done, tools, {"background": "eff1f5"}),
        ("q3-ask-answer-narrow", done, tools, {"size": "100x44"}),
        ("q4-ask-follow-up", follow, tools, {}),
        ("q5-ask-no-agent", [*field[:-2], ["until", "Ask needs"], ["wait", 0.4]], None, {}),
        # An answer in Markdown, shown as a page shows it: its table in columns on the card, in
        # both themes, on cells, and in a narrower window where the table's cells wrap; then
        # made a comment, its card in the Comments pane showing it the same.
        ("q6-ask-markdown", md_done, marked, {}),
        ("q6-ask-markdown-light", md_done, marked, {"background": "eff1f5"}),
        ("q6-ask-markdown-cells", md_cells, marked, {"tier": "cells"}),
        ("q6-ask-markdown-narrow", md_done, marked, {"size": "72x44"}),
        ("q7-ask-markdown-comment", [*md_done, ["click", *ON("Make a Comment")],
                                     ["until", "Check My"], ["wait", 0.8]], marked, {}),
    ]
    for name, steps, folder, extra in scenes:
        cache = tempfile.mkdtemp(prefix="cx")
        path = f"{folder}:{system}" if folder else system
        env = {"XDG_CACHE_HOME": cache, "PATH": path}
        tier = extra.pop("tier", None)
        if tier:
            env["CELLIX_TIER"] = tier
        shoot(name, steps, NOTE_FILE, **{"size": "150x44", **extra}, env=env)
        subprocess.run(["pkill", "-9", "-f", cache])
        shutil.rmtree(cache, ignore_errors=True)


REMOTE_DOC = """# Queue service launch

## Traffic and capacity

At launch the service takes the order events now sent to the batch pipeline. We expect three \
times last year's peak in the first holiday week, about 42,000 events a second, and size the \
fleet for that with a third to spare.

Each partition is drained by one consumer, so a slow consumer holds back every event behind \
it. We cap a batch at 500 events and shed to the retry queue past two seconds of lag.

Capacity is reviewed weekly for the first month, then monthly, against the dashboards in the \
appendix.

## Rollout

Traffic moves in four steps of a quarter each, a day apart, with the batch pipeline kept warm \
until the last step has run a full week without a page.
"""


def forget_setting(key):
    """Takes `key` out of the throwaway home's settings, where a scene's command kept it."""
    settings = f"{HOME}/.config/cellix/settings.json"
    try:
        with open(settings) as f:
            kept = json.load(f)
    except (OSError, ValueError):
        return
    if kept.pop(key, None) is not None:
        with open(settings, "w") as f:
            json.dump(kept, f)


def forget_remote_pick():
    """Takes the remote docs' server out of the throwaway home's settings, if a scene kept one."""
    settings = f"{HOME}/.config/cellix/settings.json"
    try:
        with open(settings) as f:
            kept = json.load(f)
    except (OSError, ValueError):
        return
    if kept.pop("remote_docs_mcp", None) is not None:
        with open(settings, "w") as f:
            json.dump(kept, f)


def remote_scenes(scratch):
    """Reviewing a remote doc: the pick of the MCP server, the doc as a page with its strip and
    someone else's comment, a draft with Polish's suggestion, a card posting, one posted and one
    whose post failed. Claude Code is a stand-in on a PATH of its own that answers each kind of
    run by what it's told; Claude Code's config, in the throwaway home, names made-up servers.
    Nothing here is a real doc tool, person or doc."""
    now = int(time.time())
    link = "https://docs.example/d/queue-launch"
    read = json.dumps({
        "title": "Queue service launch", "link": link, "version": 12, "markdown": REMOTE_DOC,
        "comments": [{"id": "c3", "author": "Priya", "quote": "three times last year's peak",
                      "text": "Where does 3x come from?", "at": now - 7200, "resolved": False,
                      "replies": [{"id": "r1", "author": "Sam", "at": now - 3600,
                                   "text": "Last year's growth on the same week, rounded up."}]}]})
    polished = ("One slow consumer stalls its partition. How is that detected, and does the "
                "two-second shed cover it?")
    def result(answer):
        return "\n".join([
            json.dumps({"type": "system", "subtype": "init", "session_id": "remote-tour"}),
            json.dumps({"type": "result", "subtype": "success", "is_error": False, "result": answer}),
        ]) + "\n"
    # Each folder's stand-in answers a read and Polish alike; they differ in how a post goes.
    kinds = {"ok": result(json.dumps({"id": "c9"})), "hang": None,
             "fail": result(json.dumps({"error": "Your session has expired. Please sign in again."}))}
    tools = {}
    for kind, post in kinds.items():
        folder = f"{scratch}/remote-{kind}-bin"
        os.makedirs(folder)
        for name, text in (("read", result(read)), ("polish", result(polished)), ("post", post or "")):
            with open(f"{folder}/{name}", "w") as f:
                f.write(text)
        posting = "exec sleep 300" if post is None else f"cat '{folder}/post'"
        with open(f"{folder}/claude", "w") as f:
            f.write("#!/bin/sh\ninput=$(cat)\ncase \"$input\" in\n"
                    f"  *'read the document'*) cat '{folder}/read' ;;\n"
                    f"  *'Make this review comment'*) cat '{folder}/polish' ;;\n"
                    f"  *) {posting} ;;\nesac\n")
        os.chmod(f"{folder}/claude", 0o755)
        tools[kind] = folder
    config = f"{HOME}/.claude.json"
    with open(config, "w") as f:
        json.dump({"mcpServers": {"team-docs": {"command": "docs-mcp"}, "tracker": {"command": "tracker-mcp"}}}, f)
    system = "/usr/bin:/bin:/usr/sbin:/sbin"
    doc_file = ".cellix/remote/queue-launch/doc.md"
    # The doc as a read leaves it, with three comments: Priya's with Sam's reply, the
    # reviewer's draft and the reviewer's posted one.
    def seed(state, extra=None, more=(), replies=()):
        folder = os.path.dirname(f"{ROOT}/{doc_file}")
        os.makedirs(folder, exist_ok=True)
        with open(f"{folder}/doc.md", "w") as f:
            f.write(REMOTE_DOC)
        with open(f"{folder}/remote.json", "w") as f:
            json.dump({"title": "Queue service launch", "link": link, "version": "12",
                       "server": "team-docs", "synced": now - 120, "others": 1}, f)
        with open(f"{ROOT}/.cellix/remote/.gitignore", "w") as f:
            f.write("*\n")
        posted = {"is": "posted", "at": now - 300}
        threads = [
            {"id": 3, "file": doc_file, "line": 5, "quote": "three times last year's peak",
             "text": "Where does 3x come from?", "author": "Priya", "at": now - 7200,
             "told": 1, "placed": True, "remote": {"id": "c3", "state": {"is": "posted", "at": now - 7200}},
             "replies": [{"author": "Sam", "text": "Last year's growth on the same week, rounded up.",
                          "at": now - 3600, "remote": {"id": "r1", "state": {"is": "posted", "at": now - 3600}}}]},
            {"id": 4, "file": doc_file, "line": 7, "kind": "Correctness", "placed": True, "at": now - 600,
             "quote": "Each partition is drained by one consumer, so a slow consumer holds back every event behind it.",
             "text": "I think this is a problem because if one consumer gets slow for whatever reason "
                     "then all of the events behind it are going to wait, and the doc doesn't say what "
                     "happens then or how we'd notice.",
             "remote": {"state": state}, **(extra or {})},
            {"id": 5, "file": doc_file, "line": 5, "kind": "Clarity", "placed": True, "at": now - 900,
             "quote": "with a third to spare",
             "text": "A third over 42k, or over the 3x estimate?",
             "remote": {"id": "c7", "state": posted}},
        ]
        threads.extend(more)
        threads[0]["replies"].extend(replies)
        with open(f"{ROOT}/.cellix/threads.json", "w") as f:
            json.dump(threads, f)
    comments = [["until", "From team-docs"], *command("Show Comments"), ["until", "Others: 1"], ["wait", 0.8]]
    first = [*command("Review Remote Doc"), ["until", "Link to the doc"], ["keys", link + "\r"],
             ["until", "tracker"], ["wait", 0.6]]
    read_it = [*first, ["click", *ON("team-docs")], ["until", "From team-docs"], ["wait", 1.2]]
    edit_reply = [*comments, ["move", *ON("I think we should link", 7, -1)],
                  ["click", ["Edit", 1, 0, 0, True]], ["keys", "\x01Check this year's source. "],
                  ["until", "Check this year's source."], ["wait", 0.6]]
    scenes = [
        ("r1-state-remote-link", [*command("Review Remote Doc"), ["until", "Link to the doc"],
                                  ["keys", link], ["wait", 0.6]], "ok", None),
        ("r1-state-remote-pick", first, "ok", None),
        ("r1-state-remote-page", read_it, "ok", None),
        ("r1-state-remote-page-light", read_it, "ok", None),
        ("r1-state-remote-narrow", [["until", "Sync"], ["wait", 0.6]], "ok", {"is": "draft"}),
        ("r1-state-remote-compact", [["until", "Queue service"], ["wait", 0.6]], "ok", {"is": "draft"}),
        ("r1-state-remote-menu", [*read_it, ["click", *ON("⋯" if CELLS else "…", 0)], ["until", "Read Through Another"], ["wait", 0.6]], "ok", None),
        ("r1-state-remote-sync", [*read_it, ["click", *ON("Sync")], ["until", "Synced:"]], "ok", None),
        ("r1-remote-closed", [*comments, ["keys", "\x17"], ["until", "unsent comment"],
                              ["until", "Open a file to add a comment."], ["wait", 0.4]], "ok", {"is": "draft"}),
        ("r1-state-remote-closed", [*comments, ["keys", "\x17"], ["until", "unsent comment"], ["wait", 0.4]], "ok", {"is": "draft"}),
        ("r1-state-remote-confirm", [*comments, ["click", *ON("Post All Drafts")],
                                      ["until", "Post 1 comment"], ["wait", 0.6]], "ok", {"is": "draft"}),
        ("r1-state-remote-end", [*read_it, ["click", *ON("⋯" if CELLS else "…", 0)], ["until", "End Review"],
                                  ["click", *ON("End Review")], ["until", "End this review?"], ["wait", 0.6]],
                                 "ok", None),
        ("r1-state-remote-end-drafts", [*comments, ["click", *ON("⋯" if CELLS else "…", 0)], ["until", "End Review"],
                                        ["click", *ON("End Review")], ["until", "End this review?"], ["wait", 0.6]],
                                       "ok", {"is": "draft"}),
        ("r1-state-remote-draft", comments, "ok", {"is": "draft"}),
        ("r1-state-remote-posting", [*comments, ["click", *ON("Post to Doc")], ["until", "Posting"],
                                     ["wait", 0.6]], "hang", {"is": "draft"}),
        ("r1-state-remote-posted", [*comments, ["click", *ON("Post to Doc")], ["until", "2 posted"],
                                    ["wait", 0.6]], "ok", {"is": "draft"}),
        ("r1-state-remote-failed", [*comments, ["click", *ON("Post to Doc")], ["until", "Retry"],
                                    ["wait", 0.6]], "fail", {"is": "draft"}),
        ("r1-state-remote-unsure", [*comments, ["until", "1 unsure"], ["until", "Retry"]], "ok", {"is": "posting"}),
        ("r1-state-remote-unsure-light", [*comments, ["until", "1 unsure"], ["until", "Retry"]], "ok", {"is": "posting"}),
        ("r1-state-remote-edit-hover", [*comments, ["move", *ON("I think we should link", 7, -1)], ["wait", 0.6]],
                                       "ok", {"is": "draft"}),
        ("r1-state-remote-edit-reply", edit_reply, "ok", {"is": "draft"}),
        ("r1-remote-edit-reply", edit_reply, "ok", {"is": "draft"}),
        ("r1-state-remote-edit-posted", [*comments, ["move", *ON("Thanks, that answers", 6, -1)],
                                          ["click", ["Edit", 1, 0, 0, True]], ["until", "Add a reply instead"], ["wait", 0.6]],
                                         "ok", {"is": "draft"}),
        ("r1-state-remote-reply", [*comments, ["until", "Post Reply"]], "ok", {"is": "draft"}),
        ("r1-state-remote-reply-sent", [*comments, ["click", *ON("Post Reply")], ["wait", 1.2]],
                                      "ok", {"is": "draft"}),
        ("r0-remote-pick", first, "ok", None),
        ("r1-remote-page", read_it, "ok", None),
        ("r1-remote-page-light", read_it, "ok", None),
        ("r1-remote-narrow", [["until", "From team-docs"], ["until", "Sync"]], "ok", {"is": "draft"}),
        ("r1-remote-compact", [["until", "Queue service"], ["wait", 0.6]], "ok", {"is": "draft"}),
        ("r2-remote-polish", [*comments, ["click", *ON("Polish")], ["until", "Use This"], ["wait", 0.8]],
         "ok", {"is": "draft"}),
        ("r3-remote-posting", [*comments, ["click", *ON("Post to Doc")], ["until", "Posting to the doc"],
                               ["wait", 0.8]], "hang", {"is": "draft"}),
        ("r4-remote-posted", comments, "ok", {"is": "posted", "at": now - 60}),
        ("r5-remote-failed", comments, "fail",
         {"is": "failed", "why": "The doc tool asked to sign in again. Sign in (your security key), then Retry."}),
        ("r6-remote-validated", comments, "ok", {"is": "draft"}),
        # Validate All under way, its runs held, two at a time: "Validating 2 of 5" and Stop.
        ("r7-remote-validating", [*comments, ["click", *ON("Validate A")], ["until", "Validating"],
                                  ["wait", 0.8]], "hang", {"is": "draft"}),
        ("r7-remote-validating-light", [*comments, ["click", *ON("Validate A")],
                                        ["until", "Validating"], ["wait", 0.8]], "hang", {"is": "draft"}),
        # Post All Drafts asks first.
        # The reviewer's own replies to Priya's comment: a draft with Polish's words under it,
        # and a posted one, which has Validate alone and says why. Then Use This on a draft's
        # words, and the pane's row that undoes it.
        ("r9-remote-reply", comments, "ok", {"is": "draft"}),
        ("r9-remote-reply-light", comments, "ok", {"is": "draft"}),
        ("r10-remote-undo", [*comments, ["click", *ON("Polish")], ["until", "Use This"],
                             ["click", *ON("Use This")], ["until", "Undo"], ["wait", 0.8]],
         "ok", {"is": "draft"}),
        ("r10-remote-undo-light", [*comments, ["click", *ON("Polish")], ["until", "Use This"],
                                   ["click", *ON("Use This")], ["until", "Undo"], ["wait", 0.8]],
         "ok", {"is": "draft"}),
        ("r8-remote-post-all", [*comments, ["click", *ON("Post All")],
                                ["until", "comments to the doc?"], ["wait", 0.6]], "ok", {"is": "draft"}),
        ("r8-remote-post-all-light", [*comments, ["click", *ON("Post All")],
                                      ["until", "comments to the doc?"], ["wait", 0.6]], "ok", {"is": "draft"}),
    ]
    more_drafts = [
        {"id": 6 + n, "file": doc_file, "line": 5, "placed": True, "at": now - 400 + n,
         "quote": quote, "text": text, "remote": {"state": {"is": "draft"}}}
        for n, (quote, text) in enumerate([
            ("first holiday week", "Which week is the first holiday week?"),
            ("order events", "All order events, or only new ones?"),
            ("retry queue", "How big can the retry queue get?"),
        ])]
    mores = {name: more_drafts for name in
             ("r7-remote-validating", "r8-remote-post-all",
              "r7-remote-validating-light", "r8-remote-post-all-light")}
    # The draft with what Validate said of it and Polish's words, kept with it.
    draft_words = ("I think this is a problem because if one consumer gets slow for whatever reason "
                   "then all of the events behind it are going to wait, and the doc doesn't say what "
                   "happens then or how we'd notice.")
    extras = {"r6-remote-validated": {
        "validation": {"verdict": "holds_up", "kind": "Correctness", "by": "Claude Code",
                       "on": draft_words,
                       "why": "Nothing in the doc says how a stalled partition is noticed or shed."},
        "polished": {"text": polished, "by": "Claude Code", "from": 38, "on": draft_words}}}
    draft_reply = "I think we should link last year's numbers, because the doc says three times and nothing says which week it means."
    own = [{"author": "You", "text": draft_reply, "at": now - 200,
            "remote": {"state": {"is": "draft"}},
            "polished": {"text": "Can we link last year's numbers, and say which week the 3x is for?",
                         "by": "Claude Code", "from": 22, "on": draft_reply}},
           {"author": "You", "text": "Thanks, that answers it.", "at": now - 100,
            "remote": {"id": "r5", "state": {"is": "posted", "at": now - 100}}}]
    replied = {name: own for name in ("r9-remote-reply", "r9-remote-reply-light",
                                                  "r1-state-remote-reply", "r1-state-remote-reply-sent",
                                                  "r1-remote-edit-reply", "r1-state-remote-edit-hover", "r1-state-remote-edit-reply", "r1-state-remote-edit-posted",
                                                  "r1-state-remote-end-drafts")}
    for name, steps, kind, state in scenes:
        shutil.rmtree(f"{ROOT}/.cellix", ignore_errors=True)
        if state is not None:
            seed(state, extras.get(name), mores.get(name, ()), replied.get(name, ()))
        cache = tempfile.mkdtemp(prefix="cx")
        env = {"XDG_CACHE_HOME": cache, "PATH": f"{tools[kind]}:{system}"}
        extra = {"background": "eff1f5"} if name.endswith("-light") else {}
        # A fresh cache has no restored tabs. Open the seeded doc explicitly.
        files = [doc_file] if state is not None else []
        if name.startswith("r1-state-remote-"):
            env["CELLIX_STATE"] = "on"
        size = {"r1-remote-narrow": "94x36", "r1-remote-compact": "64x34"}.get(
            name.replace("r1-state-", "r1-"), "170x46")
        shoot(name, steps, *files, size=size, env=env, cellix=state is not None, **extra)
        subprocess.run(["pkill", "-9", "-f", cache])
        shutil.rmtree(cache, ignore_errors=True)
        # The server picked is kept machine-wide, in the throwaway home: each scene asks anew.
        forget_remote_pick()
    shutil.rmtree(f"{ROOT}/.cellix", ignore_errors=True)
    os.unlink(config)


def agents_by_urgency(scratch):
    """The Agents list by urgency, from agents in the side pane that report through Cellix's
    real hook: one asking, one done and not yet looked at, one working, one idle. The list
    shows only agents with a tab here, so each is a stand-in in a tab of its own that names
    itself in its title and gives its hook its session as it starts, from inside its tab, as
    Claude Code's plugin does. What each does next comes through the hook from outside."""
    tools = f"{scratch}/urgency-bin"
    os.makedirs(tools)
    # The first Claude Code started works and the second stays idle, counted in the scene's
    # own cache.
    for program, named, runs in (
        ("claude", "", [("s-work", "pricing page"), ("s-idle", "release notes")]),
        ("gemini", "--agent Gemini ", [("s-done", "docs nav")]),
        ("codex", "--agent Codex ", [("s-ask", "og tags")]),
    ):
        cases = "".join(f"  {n}) sid={sid}; title='{title}';;\n"
                        for n, (sid, title) in enumerate(runs, 1))
        said = '{"session_id":"%s","cwd":"' + ROOT + '"}'
        with open(f"{tools}/{program}", "w") as f:
            f.write("#!/bin/sh\n"
                    f"count=\"$XDG_CACHE_HOME/{program}-count\"\n"
                    "n=$(cat \"$count\" 2>/dev/null || echo 0); n=$((n + 1)); echo $n > \"$count\"\n"
                    f"case $n in\n{cases}esac\n"
                    "if [ -n \"$TOUR_LONG\" ] && [ \"$sid\" = s-work ]; then "
                    "title='pricing page rewrite for the enterprise plans and annual tiers'; fi\n"
                    "printf '\\033]0;%s\\007' \"$title\"\n"
                    f"printf '{said}' \"$sid\" | '{binary}' hook {named}session-start >/dev/null\n"
                    "if [ -n \"$CELLIX_LAYOUT_TOUR\" ]; then case $sid in\n"
                    "s-work) printf 'Claude Code    ~/queue\\n\\n  Running cargo test…\\n';;\n"
                    "s-idle) printf 'Claude Code    ~/queue\\n\\n  Release notes are ready.\\n';;\n"
                    "s-done) printf 'Gemini CLI\\n\\n  The navigation links to every page.\\n';;\n"
                    "s-ask) printf 'Codex\\n\\n  Allow command?\\n  cargo publish --dry-run\\n\\n  1. Yes   2. No\\n';;\n"
                    "esac; fi\n"
                    "exec sleep 300\n")
        os.chmod(f"{tools}/{program}", 0o755)

    # What each does next, each hook its own process, which stays: a hook's news is the latest
    # of its process, and one whose process has gone is let go.
    made = [0]

    def hook(kind, session, agent="Claude Code", **fields):
        made[0] += 1
        script = f"{scratch}/hook-{made[0]}.py"
        named = [] if agent == "Claude Code" else ["--agent", agent]
        stdin = json.dumps({"session_id": session, "cwd": ROOT, **fields})
        with open(script, "w") as f:
            f.write(f"import subprocess, time\nsubprocess.run({[binary, 'hook', *named, kind]!r}, "
                    f"input={stdin!r}, text=True, capture_output=True)\ntime.sleep(90)\n")
        return ["run", f"python3 -I '{script}' >/dev/null 2>&1 &"]

    told = [
        ["wait", 1.0],
        *command("Open Claude Code", F1), ["until", "pricing"],
        *command("Open Claude Code", F1), ["until", "release"],
        *command("Open Gemini CLI", F1), ["until", "docs nav"],
        *command("Open Codex", F1), ["until", "og tags"], ["wait", 0.4],
        hook("tool-done", "s-work", tool_input={"command": "ls"}),
        hook("tool-done", "s-done", "Gemini", tool_input={"command": "ls"}),
        hook("stop", "s-done", "Gemini"),
        hook("notify", "s-ask", "Codex", notification_type="permission_prompt",
             message="Codex needs your permission to run cargo publish"),
        *LIST_AGENTS, ["until", "NEEDS YOU"], ["wait", 0.8],
    ]
    # In 96 columns the side pane shows none of those names: the same, waiting by time.
    narrow_told = [["wait", 1.5] if step[0] == "until" else step for step in told]
    # Gemini CLI's row, the last place its tab's name is said.
    scenes = [
        ("250-layout-agents", [*told, *command("Layout: Agents", F1),
                               ["until", "WORKSPACES"], ["until", "ASKS"]], {"CELLIX_LAYOUT_TOUR":"1"}),
        ("253-layout-agents-narrow", [*narrow_told, *command("Layout: Agents", F1),
                                     ["until", "WORKSPACES"], ["wait", 0.6]],
         {"CELLIX_LAYOUT_TOUR": "1", "size": "96x46"}),
        ("253-layout-agents-narrow-light", [*narrow_told, *command("Layout: Agents", F1),
                                           ["until", "WORKSPACES"], ["wait", 0.6]],
         {"CELLIX_LAYOUT_TOUR": "1", "size": "96x46", "background": "eff1f5"}),
        ("254-layout-agents-long-name", [*told, *command("Layout: Agents", F1),
                                        ["until", "WORKSPACES"], ["wait", 0.6]],
         {"CELLIX_LAYOUT_TOUR": "1", "TOUR_LONG": "1", "size": "190x44"}),
        ("254-layout-agents-150", [*told, *command("Layout: Agents", F1),
                                  ["until", "WORKSPACES"], ["wait", 0.6]],
         {"CELLIX_LAYOUT_TOUR": "1", "size": "150x44"}),
        ("254-layout-agents-150-light", [*told, *command("Layout: Agents", F1),
                                        ["until", "WORKSPACES"], ["wait", 0.6]],
         {"CELLIX_LAYOUT_TOUR": "1", "size": "150x44", "background": "eff1f5"}),
        ("m2-agents-urgency", told, {}),
        ("m2-agents-urgency-hover", [*told, ["move", *ON("docs nav", 1, 0, -1)], ["wait", 0.4]], {}),
        ("m2-agents-urgency-light", told, {"background": "eff1f5"}),
        ("m2-agents-urgency-cells", told, {"CELLIX_TIER": "cells"}),
    ]
    # Each scene has sessions of its own, so none finds the last one's.
    for name, steps, extra in scenes:
        cache = tempfile.mkdtemp(prefix="cx")
        env = {"XDG_CACHE_HOME": cache, "PATH": f"{tools}:{os.environ['PATH']}"}
        background = extra.pop("background", DARK)
        size = extra.pop("size", "150x44")
        env.update(extra)
        shoot(name, steps, CODE_FILE, size=size, env=env, background=background)
        subprocess.run(["pkill", "-9", "-f", cache])
        shutil.rmtree(cache, ignore_errors=True)


def waits(scratch):
    """Cellix's own waits: a language server indexing, in the status bar; a search under way,
    in its view."""
    root = f"{scratch}/indexing"
    os.makedirs(f"{root}/src")
    os.makedirs(f"{root}/.cellix")
    with open(f"{root}/src/main.rs", "w") as f:
        f.write("fn main() {\n    println!(\"hello\");\n}\n")
    # The scripted server, under the name a real one has, told to say it's indexing and stay.
    server = f"{scratch}/rust-analyzer"
    shutil.copy(f"{here}/fake_lsp.py", server)
    os.chmod(server, 0o755)
    with open(f"{root}/.cellix/settings.json", "w") as f:
        json.dump({"language_servers": {"Rust": [server]}}, f)
    env = {"FAKE_LSP_INDEXING": "1"}
    shoot("m3-waits-indexing", [["until", "indexing"], ["wait", 0.4]], "src/main.rs", cwd=root, env=env)
    shoot("m3-waits-indexing-cells", [["until", "indexing"], ["wait", 0.4]], "src/main.rs", cwd=root,
          env={**env, "CELLIX_TIER": "cells"})


def task_scenes(scratch):
    """The Task page on work an agent did: a plan sent back and approved, a turn with failing
    then passing tests, and a later turn, logged as the hooks log them."""
    import time
    root = f"{scratch}/refunds"
    os.makedirs(root)
    project(root)
    start = int(time.time() * 1000) - 40 * 60_000
    log = f"{root}/.cellix/tasks.jsonl"

    def record(**event):
        os.makedirs(os.path.dirname(log), exist_ok=True)
        with open(log, "a") as f:
            f.write(json.dumps(event) + "\n")

    def prompt(at, text):
        event = {"kind": "prompt", "at": at, "session": "s1", "agent": "Claude Code",
                 "text": text, "threads": 0}
        env = {**os.environ, "CELLIX_TASK_EVENT": json.dumps(event), "CELLIX_TASK_ROOT": root}
        subprocess.run([binary, "checkpoint", text[:60]], cwd=root, env=env, capture_output=True)

    plans = f"{scratch}/held/s1"
    os.makedirs(plans)
    with open(f"{plans}/Plan v1.md", "w") as f:
        f.write("# Bound the queue\n\n1. Refuse a push past the limit.\n2. Drop the oldest item when full.\n")
    with open(f"{plans}/Plan.md", "w") as f:
        f.write("# Bound the queue\n\n1. Refuse a push past the limit with `Full`.\n"
                "2. Keep what is queued; the caller decides what to drop.\n3. Test both.\n")
    plan = f"{plans}/Plan.md"
    prompt(start, "Bound the queue so a fast producer can't outrun its consumer.")
    record(kind="rename", at=start + 1, task=f"s1@{start}",
           name="Bound the queue so a fast producer can't outrun its consumer during a burst of writes")
    record(kind="plan", at=start + 60_000, session="s1", agent="Claude Code", file=plan)
    record(kind="answer", at=start + 3 * 60_000, file=plan, approved=False,
           note="Don't drop anything. Refuse the push and let the caller decide.")
    record(kind="plan", at=start + 5 * 60_000, session="s1", agent="Claude Code", file=plan)
    record(kind="answer", at=start + 6 * 60_000, file=plan, approved=True, kept=plans)
    with open(f"{root}/src/queue.rs", "a") as f:
        f.write("\nimpl<T> Queue<T> {\n    pub fn len(&self) -> usize {\n        self.items.len()\n    }\n}\n")
    record(kind="test", at=start + 9 * 60_000, session="s1", command="cargo test", passed=False,
           output="test queue::refuses_past_limit ... FAILED\n")
    record(kind="test", at=start + 11 * 60_000, session="s1", command="cargo test", passed=True,
           output="test result: ok. 4 passed\n")
    prompt(start + 20 * 60_000, "Add a test that a full queue still pops in order.")
    with open(f"{root}/src/lib.rs", "w") as f:
        f.write("mod queue;\n")
    show = [["wait", 1.0], *command("show agent task", F1), ["until", "Bound the queue"], ["wait", 0.5]]
    up = ["keys", "\x1b[A"]
    cache = {"env": {"XDG_CACHE_HOME": tempfile.mkdtemp(prefix="cxt")}}
    shoot("150-task-page", show, cwd=root, size="150x44", **cache)
    shoot("151-task-plan", [*show, up, up, ["wait", 0.4]], cwd=root, size="150x44", **cache)
    shoot("152-task-turn", [*show, up, up, up, ["wait", 0.6]], cwd=root, size="150x44", **cache)
    shoot("153-task-review-turn", [*show, up, up, up, ["keys", "\r"], ["wait", 1.5]], cwd=root,
          size="150x44", **cache)
    shoot("154-task-narrow", show, cwd=root, size="72x44", **cache)
    shoot("154-task-narrow-light", show, cwd=root, size="80x44", background="eff1f5", **cache)
    shoot("154-task-wide-light", show, cwd=root, size="150x44", background="eff1f5", **cache)


def undo_left_scenes(scratch):
    """What Undo Turn left as it is, a file and its reason each: read-only files, few and more
    than the box has room for. Each scene undoes a turn of a project of its own."""
    def scene(name, files, to=None, whole=False, **look):
        root = f"{scratch}/{name}"
        os.makedirs(root)
        project(root)
        for at, text in [(9, "Bound the queue"), (4, "Add a batch reader")]:
            event = {"kind": "prompt", "at": int(time.time() * 1000) - at * 60_000, "session": "s1",
                     "agent": "Claude Code", "text": text, "threads": 0}
            env = {**os.environ, "CELLIX_TASK_EVENT": json.dumps(event), "CELLIX_TASK_ROOT": root}
            subprocess.run([binary, "checkpoint", text], cwd=root, env=env, capture_output=True)
        for path in ["src/batch.rs", *files]:
            with open(f"{root}/{path}", "w") as f:
                f.write("// made in the turn\n")
        for path in files:
            os.chmod(f"{root}/{path}", 0o444)
        ask = ([*command("undo agent turn", F1), ["until", "Undo back to"]] if whole else
               [*command("show agent task", F1), ["until", "Undo Turn"], ["wait", 0.5],
                ["click", ["Undo Turn"]], ["until", "Undo turn 2?"]])
        steps = [["wait", 1.0], *ask, ["wait", 0.6],
                 *([["resize", *to], ["wait", 0.6]] if to else []),
                 # Enter's answer is Cancel where work would go, so Undo is pressed.
                 ["click", *ON("Undo", 1, 0 if CELLS else -1, -1)], ["until", "couldn't be"], ["wait", 0.6]]
        shoot(name, steps, cwd=root, env={"XDG_CACHE_HOME": tempfile.mkdtemp(prefix="cxt")}, **look)

    few = ["src/reader.rs", "src/generated_bindings.rs", "NOTES.md"]
    scene("155-undo-left", few)
    scene("155-undo-left-light", few, background="eff1f5")
    scene("155-undo-left-80", few, to=(80, 24))
    scene("155-undo-left-40", few, to=(40, 24))
    scene("155-undo-left-many", [f"src/part{n:02}.rs" for n in range(1, 31)], to=(80, 24))
    # Going back to the point altogether, which does nothing with a file in the way.
    scene("155-undo-stopped", few, whole=True)
    long = ["docs/how-the-reader-batches-its-items-under-load.md", "src/reader.rs"]
    scene("155-undo-left-long", long, to=(40, 24))


def compass_projects(scratch):
    """Three projects for Compass, made with dates counted back from today so their status is
    what it says: atlas, worked on yesterday, with an open decision and an agent's note for
    the person's yes; harbor, quiet for two weeks; lumen, research with a run going."""
    now = int(time.time())
    day = 86_400

    def commit(root, files, subject, days_ago):
        for name, text in files.items():
            os.makedirs(os.path.dirname(f"{root}/{name}") or root, exist_ok=True)
            with open(f"{root}/{name}", "w") as f:
                f.write(text)
        at = f"@{now - days_ago * day - 3600} +0000"
        git(root, "add", "-A")
        git(root, "commit", "-qm", subject, env={"GIT_AUTHOR_DATE": at, "GIT_COMMITTER_DATE": at})

    def date(days_ago):
        return time.strftime("%Y-%m-%d", time.gmtime(now - days_ago * day))

    atlas = f"{scratch}/atlas"
    os.makedirs(atlas)
    git(atlas, "init", "-q", "-b", "main")
    plan = ("# Atlas plan\n\n## Scope\n\nMaps for walkers, on a phone.\n\n## Offline maps\n\n"
            "## Sync over SSH\n\n## Sharing a route\n")
    commit(atlas, {".gitignore": ".cellix/\n", "docs/PLAN.md": plan}, "Plan the first version", 40)
    decisions = "# Decisions\n\n### D1 Tiles as vector data [resolved]\n\nVector tiles are a tenth of the size and stay sharp at every zoom.\n"
    commit(atlas, {"docs/DECISIONS.md": decisions}, "Decide how tiles are kept", 36)
    for days_ago, words in [(33, "Draw the base map"), (31, "Cache tiles on the phone"), (29, "Search for a place")]:
        commit(atlas, {"src/map.txt": words + "\n"}, words, days_ago)
    changelog = f"# Changelog\n\n## [0.1.0] - {date(28)}\n\nA map you can pan and search.\n"
    commit(atlas, {"CHANGELOG.md": changelog}, "Release 0.1.0", 28)
    decisions += "\n### D2 One sync server per team [resolved]\n\nA team shares one server, so routes don't fork between people.\n"
    commit(atlas, {"docs/DECISIONS.md": decisions}, "Decide where sync lives", 21)
    for days_ago, words in [(19, "Sync routes between phones"), (17, "Keep both sides of a conflict")]:
        commit(atlas, {"src/sync.txt": words + "\n"}, words, days_ago)
    changelog = (f"# Changelog\n\n## [0.2.0] - {date(15)}\n\nRoutes sync between your phones.\n\n"
                 f"## [0.1.0] - {date(28)}\n\nA map you can pan and search.\n")
    commit(atlas, {"CHANGELOG.md": changelog}, "Release 0.2.0", 15)
    plan = ("# Atlas plan\n\n## Scope\n\nMaps for walkers, on a phone.\n\n## Offline maps\n\n"
            "## Sync over HTTP\n\n### Conflicts kept side by side\n\n## Sharing a route\n")
    commit(atlas, {"docs/PLAN.md": plan}, "Sync goes over HTTP (D2)", 12)
    git(atlas, "branch", "try-crdt")
    git(atlas, "checkout", "-q", "try-crdt")
    commit(atlas, {"src/crdt.txt": "merge\n"}, "Try merging routes as a CRDT", 9)
    git(atlas, "checkout", "-q", "main")
    for days_ago, words in [(7, "Download a region for offline use"), (5, "Show what's saved offline")]:
        commit(atlas, {"src/offline.txt": words + "\n"}, words, days_ago)
    changelog = (f"# Changelog\n\n## [0.3.0] - {date(3)}\n\nOffline maps work with no connection at all.\n\n"
                 f"## [0.2.0] - {date(15)}\n\nRoutes sync between your phones.\n\n"
                 f"## [0.1.0] - {date(28)}\n\nA map you can pan and search.\n")
    commit(atlas, {"CHANGELOG.md": changelog}, "Release 0.3.0", 3)
    decisions += "\n### D3 How long a shared link lasts [open]\n\nA week is safe; for ever is simpler for the people it's sent to.\n"
    commit(atlas, {"docs/DECISIONS.md": decisions}, "Ask how long a shared link lasts", 2)
    commit(atlas, {"src/share.txt": "share\n"}, "Share a route as a link", 1)
    os.makedirs(f"{atlas}/.cellix", exist_ok=True)
    note = {"kind": "change", "at": (now - 3600) * 1000, "id": "c4f1a2b3",
            "title": "Sharing waits until offline maps are solid",
            "why": "People lose signal on most walks, so a shared route has to open offline first",
            "by": "Claude Code", "confirmed": False,
            "before": "Sharing in 0.3.0", "after": "Sharing after offline maps, in 0.4.0"}
    with open(f"{atlas}/.cellix/compass.jsonl", "w") as f:
        f.write(json.dumps(note) + "\n")

    harbor = f"{scratch}/harbor"
    os.makedirs(harbor)
    git(harbor, "init", "-q", "-b", "main")
    commit(harbor, {"README.md": "# Harbor\n"}, "Start the booking page", 60)
    for days_ago, words in [(44, "Take a booking"), (38, "Send a reminder the day before"), (30, "Let people cancel")]:
        commit(harbor, {"src/book.txt": words + "\n"}, words, days_ago)
    changelog = f"# Changelog\n\n## [1.2.0] - {date(20)}\n\nBookings can be moved to another day.\n"
    commit(harbor, {"CHANGELOG.md": changelog}, "Release 1.2.0", 20)
    commit(harbor, {"src/book.txt": "fix\n"}, "Fix the reminder's time zone", 14)

    lumen = f"{scratch}/lumen"
    os.makedirs(lumen)
    git(lumen, "init", "-q", "-b", "main")
    commit(lumen, {"docs/PLAN.md": "# Plan\n\n## Question\n\n## Baselines\n", ".gitignore": ".cellix/\n"},
           "Write down the question", 26)
    progress = (f"# Progress\n\n## {date(20)}: baselines reproduced\n\n- ok\n\n"
                f"## {date(4)}: the first full run started\n\n- going\n")
    commit(lumen, {"docs/PROGRESS.md": progress}, "Note progress", 4)
    # Its results: two rows copied from papers, and three runs, two done and one at 40%.
    # Each on Amazon Beauty, leave one out, so the scoreboard sets them side by side: the
    # papers, a newer one the scout added, and production's number.
    beauty = {"dataset": "Amazon Beauty", "evaluation_protocol": "leave-one-out"}
    reference = [
        {"name": "SASRec", "source": "Kang and McAuley 2018", "year": 2018, **beauty,
         "metrics": {"Recall@5": 0.0387, "NDCG@5": 0.0249, "Recall@10": 0.0605, "NDCG@10": 0.0318}},
        {"name": "TIGER", "source": "Rajput et al. 2023", "year": 2023, **beauty,
         "metrics": {"Recall@5": 0.0454, "NDCG@5": 0.0321, "Recall@10": 0.0648, "NDCG@10": 0.0384}},
        {"name": "HSTU", "source": "Zhai et al. 2024", "year": 2024, "added": date(2), **beauty,
         "metrics": {"NDCG@10": 0.0412}},
        {"name": "Serving ranker", "kind": "production", "source": "Serving dashboard",
         "date": date(10), **beauty, "metrics": {"Recall@10": 0.0612, "NDCG@10": 0.0352}},
    ]
    runs = {
        "a-reproduce": {"method": "TIGER, reproduced", **beauty, "role": "reproduced_baseline",
                        "seed": 1, "status": "done",
                        "metrics": {"Recall@5": 0.0441, "NDCG@5": 0.0309, "Recall@10": 0.0633,
                                    "NDCG@10": 0.0371},
                        "started": date(9) + "T09:00", "finished": date(6) + "T18:40",
                        "note": "Three numbers per ID, as in the paper"},
        "b-item-text": {"method": "Our item text", **beauty, "seed": 1, "idea": "item-text",
                        "primary_metric": "NDCG@10", "status": "done",
                        "metrics": {"Recall@5": 0.0472, "NDCG@5": 0.0330, "Recall@10": 0.0659,
                                    "NDCG@10": 0.0391},
                        "started": date(5) + "T08:30", "finished": date(3) + "T21:10"},
        "c-user-token": {"method": "With a user token", **beauty, "idea": "hstu",
                         "status": "running", "progress": 0.4, "metrics": {"Recall@10": 0.0702},
                         "started": date(1) + "T07:15"},
    }
    files = {"runs/reference.json": json.dumps(reference, indent=1)}
    files["runs/targets.json"] = json.dumps({"seeds": 3, "targets": [
        {"metric": "NDCG@10", **{"dataset": "Amazon Beauty", "protocol": "leave-one-out"},
         "value": 0.0400, "against": "TIGER", "primary": True, "set": date(20),
         "why": "Past TIGER by a clear margin"}]}, indent=1)
    files["runs/suggestions.json"] = json.dumps({"checked": date(2), "by": "Claude Code", "suggestions": [
        {"id": "hstu", "technique": "HSTU", "paper": "Zhai et al. 2024",
         "link": "https://arxiv.org/abs/2402.17152", "metric": "NDCG@10",
         "dataset": "Amazon Beauty", "protocol": "leave-one-out", "row": "HSTU",
         "why": "Attention over the whole history, where ours sees the last fifty items",
         "cost": "About two GPU days at this size", "risk": "Needs histories longer than most here"},
    ]}, indent=1)
    for name, run in runs.items():
        files[f"runs/{name}/results.json"] = json.dumps(run, indent=1)
    # The Runs tab's charts: a falling loss for the reproduction, a shorter one for the
    # item text, and a single sample for the run going.
    def history(steps):
        return "".join(
            json.dumps({"step": step, "metrics": {"loss": loss}}) + "\n"
            for step, loss in steps
        )
    files["runs/a-reproduce/history.jsonl"] = history(
        [(1, 1.0), (2, 0.8), (3, 0.7), (3, 0.65), (4, 0.6), (5, 0.5)])
    files["runs/b-item-text/history.jsonl"] = history([(1, 2.0), (2, 1.8), (3, 1.6)])
    files["runs/c-user-token/history.jsonl"] = history([(10, 0.9)])
    # Its paper: five sections, written, a draft with a TODO, short, and not started, one
    # in a file of its own, and a figure with its caption.
    words = lambda n: " ".join(["the model reads each item as a short code"] * (n // 9)) + "\n"
    main = ("\\documentclass{article}\n\\begin{document}\n"
            "\\section{Introduction}\n" + words(260) +
            "\\section{Related work}\n" + words(180) +
            "\\input{method}\n"
            "\\section{Results}\n"
            "\\begin{figure}\n\\includegraphics[width=\\linewidth]{figs/recall}\n"
            "\\caption{Recall at ten as training goes on}\n\\end{figure}\n"
            "\\section{Conclusion}\n\\end{document}\n")
    files["paper/main.tex"] = main
    files["paper/method.tex"] = "\\section{Method}\n" + words(90) + "% TODO: say IDs have three numbers\n"
    os.makedirs(f"{lumen}/paper/figs", exist_ok=True)
    chart(f"{lumen}/paper/figs/recall.png", 900, 500)
    commit(lumen, files, "Write the first runs and the paper's draft", 1)
    commit(lumen, {"notes.md": "loss looks fine\n"}, "Watch the first run", 0)
    os.makedirs(f"{lumen}/.cellix", exist_ok=True)
    note = {"kind": "paper", "at": (now - 1800) * 1000, "id": "p7e2a9c1",
            "title": "Method still says IDs have four numbers",
            "why": "The model has three since the reproduction", "by": "Claude Code",
            "confirmed": False}
    with open(f"{lumen}/.cellix/compass.jsonl", "w") as f:
        f.write(json.dumps(note) + "\n")
    return atlas, harbor, lumen


def compass_home(projects, seen_days=6, track=True):
    """What the throwaway home tracks: these projects, last looked at a few days ago, so
    "Since you last looked" has something to say. Written before each scene, since a scene
    that opens All projects marks them looked at."""
    settings = f"{HOME}/.config/cellix/settings.json"
    os.makedirs(os.path.dirname(settings), exist_ok=True)
    try:
        with open(settings) as f:
            kept = json.load(f)
    except (OSError, ValueError):
        kept = {}
    if track:
        then = (int(time.time()) - seen_days * 86_400) * 1000
        kinds = {"lumen": "research", "calibration": "research", "retrieval-study": "research",
                 "encoder-study": "research", "model-study": "research", "recsys-study": "research"}
        kept["compass"] = {
            "tracked": [{"folder": p, "kind": kinds.get(os.path.basename(p), "product")} for p in projects],
            "seen": {p: then for p in projects if not p.endswith("lumen")},
        }
    else:
        kept.pop("compass", None)
    with open(settings, "w") as f:
        json.dump(kept, f)


SETUP_SCENES = ["270-setup-adopt", "271-setup-adopt-narrow", "272-setup-outcome-narrow",
                "273-setup-team", "274-setup-team-narrow", "275-setup-review",
                "276-setup-review-light", "277-setup-review-narrow",
                "278-setup-review-narrow-light", "279-setup-review-offered",
                "330-setup-sign-in", "331-setup-sign-in-narrow"]


def setup_scenes(scratch, binary):
    """The Project setup page: an existing project's first screen, the questions answered, the
    team, the Review of what they make, and an agent's proposal offered with its reasons."""
    only = os.environ.get("TOUR_ONLY")
    if only and not any(name in only.split(",") for name in SETUP_SCENES):
        return
    def folder(name):
        root = os.path.join(scratch, name)
        os.makedirs(os.path.join(root, "docs"), exist_ok=True)
        os.makedirs(os.path.join(root, "tests"), exist_ok=True)
        for file, text in [("README.md", "# Invoice import\nImports supplier invoices.\n"),
                           ("AGENTS.md", "# Working here\nRun the tests before a commit.\n"),
                           ("docs/PLAN.md", "# Plan\n\n## Reconcile with the ledger\n")]:
            with open(os.path.join(root, file), "w") as f:
                f.write(text)
        return root
    question = "What should this project deliver?"
    adopt = folder("ranker")
    for name, size in [("270-setup-adopt", "150x44"), ("271-setup-adopt-narrow", "72x44")]:
        shoot(name, [*command("Workspace: Adopt harness"), ["until", "Answer the questions"]],
              "README.md", cwd=adopt, size=size, expect="Scan with an agent")
    answered = [
        *command("Harness: Set up project"), ["until", question],
        ["keys", "Import supplier invoices and reconcile them with the ledger"],
        ["click", ["UI"]], ["click", ["Add a criterion"]], ["until", "A result you can check"],
        ["keys", "Every invoice in the sample reconciles to the ledger\r"],
        ["keys", "Mismatches show with the line that caused them\r"],
        ["keys", "\x1b"], ["gone", "A result you can check"],
    ]
    team = [*answered, ["click", ["Next"]], ["until", "Who leads the work?"],
            ["click", ["Claude Code"]], ["click", ["Lead + reviewer"]]]
    review = [*team, ["click", ["Next"]], ["until", "The harness for invoice-import"]]
    new = folder("invoice-import")
    shoot("272-setup-outcome-narrow", answered, "README.md", cwd=new, size="72x44",
          expect="Mismatches show with the line")
    for name, size in [("273-setup-team", "150x44"), ("274-setup-team-narrow", "72x44")]:
        shoot(name, team, "README.md", cwd=new, size=size, expect="How do the agents work together?")
    for name, size, background in [("275-setup-review", "150x50", DARK),
                                   ("276-setup-review-light", "150x50", "eff1f5"),
                                   ("277-setup-review-narrow", "72x50", DARK),
                                   ("278-setup-review-narrow-light", "72x50", "eff1f5")]:
        shoot(name, review, "README.md", cwd=new, size=size, background=background,
              expect="Draft, not saved")
    # An approved lead whose account needs attention. This provider
    # answers only the sign-in check and never starts an actual agent.
    for name, size in [("330-setup-sign-in", "150x50"), ("331-setup-sign-in-narrow", "72x50")]:
        if only and name not in only.split(","):
            continue
        tools = os.path.join(scratch, name + "-bin")
        os.makedirs(tools, exist_ok=True)
        for program in ("claude", "codex"):
            exe = os.path.join(tools, program)
            with open(exe, "w") as f:
                f.write("""#!/bin/sh
if [ "$1" = auth ]; then echo '{"loggedIn":false,"authMethod":"none"}'; fi
exit 1
""")
            os.chmod(exe, 0o755)
        shoot(name, [*team, ["click", ["Next"]], ["until", "The harness for"],
                     ["click", *FOOT("Approve")], ["until", "Open terminal"]],
              "README.md", cwd=folder("invoices" if size == "150x50" else "ledger"), size=size, env={"PATH": tools + ":/usr/bin:/bin"},
              expect="Open terminal")
    offered = folder("baseline-ranker")
    if not only or "279-setup-review-offered" in only.split(","):
        drafts = os.path.join(offered, ".cellix")
        os.makedirs(drafts, exist_ok=True)
        with open(os.path.join(drafts, "harness-draft.json"), "wb") as proposal:
            subprocess.run([binary, "harness", "preview", "--objective",
                            "Beat the reproduced baseline on Recall@10, with a paper",
                            "--module", "science", "--module", "publication", "--module", "engineering",
                            "--lead", "codex", "--strategy", "independent-review"],
                           stdout=proposal, check=True, cwd=offered)
        with open(os.path.join(drafts, "harness-draft.reasons.json"), "w") as reasons:
            json.dump({"objective": "From PLAN.md and the paper's abstract.",
                       "kind": "paper/main.tex and runs/ with results; 31 tests and CI.",
                       "workflow": "Science needs a reviewer who didn't run the experiment.",
                       "lead": "A guess: most recent commits came from Codex sessions."}, reasons)
        shoot("279-setup-review-offered",
              [["keys", CTRL("j")], ["until", "sh$"],
               ["keys", "cellix harness offer .cellix/harness-draft.json\r"],
               ["until", "Proposed by Harness Architect"]],
              "README.md", cwd=offered, size="180x50",
              env={"PS1": "sh$ ", "PATH": f"{os.path.dirname(binary)}:{os.environ['PATH']}"},
              expect="A guess: most recent commits")


REFUSED_APPROVAL_SCENES = ["350-harness-approval-refused", "351-harness-approval-refused-72",
                           "352-harness-set-aside-ask", "353-harness-set-aside-ask-72",
                           "354-harness-set-aside-done"]


def refused_approval_scenes(scratch, binary):
    """The Review of a workspace whose approval can't be used (#163): why, under the page's
    heading, and Set aside old approval in Approve's place; its question in the foot, wide
    and at 72 columns; and the page once it's set aside, with Approve back. The record is
    approved as the CLI approves, then its folder's entry is changed, as a folder replaced
    since gives: a restart's own refusal, the disk identity, needs a record from 0.39 and a
    device the folder no longer has, which no scene can make. The two say why in words of the
    same length, in the same place."""
    only = os.environ.get("TOUR_ONLY")
    if only and not set(only.split(",")) & set(REFUSED_APPROVAL_SCENES):
        return
    import pty
    import threading
    # The narrow sign-in scene has already saved a harness in scratch/ledger
    # when both groups run together. Give this approval its own project.
    root = os.path.join(scratch, "approval", "ledger")
    os.makedirs(os.path.join(root, ".cellix"))
    env = {**os.environ, "HOME": HOME}
    cli = [os.path.abspath(binary), "harness"]
    with open(os.path.join(root, ".cellix", "harness.json"), "wb") as proposal:
        subprocess.run([*cli, "preview", "--objective", "Reconcile the ledger each night",
                        "--criterion", "Every entry matches its invoice."],
                       cwd=root, env=env, stdout=proposal, check=True)
    # Approve asks on the terminal: answered there, as the person types it.
    master, slave = pty.openpty()
    said = bytearray()

    def drain():
        try:
            while chunk := os.read(master, 8192):
                said.extend(chunk)
        except OSError:
            pass  # The terminal's other end closed.

    reader = threading.Thread(target=drain, daemon=True)
    reader.start()
    try:
        os.write(master, b"approve\n")
        approved = subprocess.run([*cli, "approve"], cwd=root, env=env, stdin=slave,
                                  stderr=slave, stdout=subprocess.DEVNULL, timeout=15)
    finally:
        os.close(slave)
        reader.join()
        os.close(master)
    if approved.returncode:
        raise RuntimeError(said.decode(errors="replace"))
    records = os.path.join(HOME, ".config", "cellix", "harness-revisions")
    changed = 0
    for name in os.listdir(records):
        path = os.path.join(records, name)
        if not name.endswith(".json"):
            continue
        with open(path) as f:
            record = json.load(f)
        if os.path.realpath(record.get("workspace", {}).get("path", "")) != os.path.realpath(root):
            continue
        for lasting in record.get("folders", {}).values():
            lasting["birth"] = [1, 0]
            changed += 1
        with open(path, "w") as f:
            json.dump(record, f)
    if not changed:
        raise RuntimeError(f"no folder entry for {root} in {records}")
    review = [*command("Harness: Set up project"), ["until", "can't be used"],
              ["until", "Set aside old approval"]]
    for scene, size in [("350-harness-approval-refused", "150x44"),
                        ("351-harness-approval-refused-72", "72x44")]:
        shoot(scene, review, cwd=root, size=size, cellix=True, expect="Set aside old approval")
    # Its question, which no letter answers and whose Set aside waits for a press of its own.
    # The button is the last place that says it: the refusal above names it too.
    ask = [*review, ["click", *FOOT("Set aside old approval")], ["until", "Set aside the old approval for"],
           ["wait", 0.5]]
    for scene, size in [("352-harness-set-aside-ask", "150x44"),
                        ("353-harness-set-aside-ask-72", "72x44")]:
        shoot(scene, ask, cwd=root, size=size, cellix=True, expect="Set aside the old approval for")
    # Set aside, the last place that says it: the refusal and the question say it above.
    # Last of the scenes, as it sets the record aside.
    shoot("354-harness-set-aside-done",
          [*ask, ["click", *FOOT("Set aside")], ["until", "The old approval is set aside"]],
          cwd=root, size="150x44", cellix=True, expect="The old approval is set aside")


def compass_scenes(scratch):
    """Compass: the sidebar's view of a workspace not tracked and of one that is, with an
    agent's note to answer; All projects in the layer above the workspaces, from the bar at
    the foot, and in a narrow window; a project's map with a mark in detail, its decisions,
    and its plan then and now; and the bar's item in a narrow window. The home's tracking is taken out again after, so no other scene has the item."""
    names = ["200-compass-side-untracked", "201-compass-side-tracked", "202-compass-all",
             "202-compass-all-light", "202-compass-notifications-light", "206-compass-bar-narrow-lit",
             "202-compass-notifications",
             "203-compass-map", "261-compass-page-sidebar-hidden", "262-compass-page-narrow",
             "340-compass-state-all", "340-compass-state-all-light", "341-compass-state-map",
             "349-state-paste-compass", "349-state-paste-compass-narrow", "349-state-ask-refused",
             "204-compass-decisions", "205-compass-plan", "206-compass-bar-narrow",
             "207-compass-research-table", "208-compass-research-paper", "209-compass-research-figure",
             "210-compass-research-narrow", "300-compass-research-scoreboard",
             "301-compass-research-try-next", "302-compass-research-scoreboard-narrow",
             "211-compass-catch-up-offer", "212-compass-catch-up-running", "212-compass-state-stop",
             "213-compass-catch-up-review", "214-compass-catch-up-record-all", "215-compass-all-narrow",
             "221-compass-runs-chart", "222-compass-runs-pinned", "223-compass-runs-narrow",
             "229-compass-research-completion", "231-compass-project-harness", "243-compass-approved-brief",
             "257-compass-review-pattern",
             "252-compass-schedule-work", "253-compass-schedule-narrow",
             "254-project-harness-management", "255-project-harness-management-narrow",
             "263-manage-harness-pause-ask", "264-manage-harness-72", "265-manage-harness-ask-72",
             "266-manage-harness-start-over", "267-manage-harness-start-over-ask", "268-manage-harness-remove-ask-72",
             "269-manage-harness-assign-ask", "270-manage-harness-nothing-pinned", "271-manage-harness-nothing-pinned-72",
             "296-manage-harness-lead-failed", "297-manage-harness-assigned",
             "366-manage-harness-lead-unclear", "367-manage-harness-lead-unclear-72",
             "298-manage-harness-settings", "299-manage-harness-settings-72",
             "332-manage-harness-reported", "333-manage-harness-reported-72",
             "334-manage-harness-pace", "335-manage-harness-pace-72",
             "310-state-plan-team", "310-state-plan-compact", "310-state-plan-feedback", "310-state-plan-cells", "310-state-plan-wide",
             "310-plan-steps-fan-out", "311-manage-harness-plan-steps", "312-manage-harness-assign-team",
             "360-manage-harness-link-nobody", "361-manage-harness-link-menu", "362-manage-harness-linked",
             "363-manage-harness-link-two", "364-manage-harness-link-open",
             "464-study-source", "464-study-narrow", "464-study-state", "464-study-state-preview", "464-study-preview",
             "235-compass-brief-engineering", "236-compass-brief-science", "237-compass-brief-narrow",
             *SUMMARY_SCENES,
             "250-compass-configured-architecture", "251-compass-configured-architecture-cells",
             *MANY_RUNS_SCENES, *MANY_SCENES]
    only = os.environ.get("TOUR_ONLY")
    if only and not any(name in only.split(",") for name in names):
        return
    atlas, harbor, lumen = compass_projects(scratch)
    tracked = [atlas, harbor, lumen]
    show = [*command("Show Compass"), ["wait", 0.8]]
    side = [*show, ["until", "THIS PROJECT"], ["wait", 0.5]]

    compass_home(tracked)
    shoot("200-compass-side-untracked", show, CODE_FILE, size="150x44", expect="Track this workspace")
    compass_home(tracked)
    shoot("201-compass-side-tracked", side, cwd=atlas, size="150x44", expect="Yes, record it")
    compass_home(tracked)
    shoot("202-compass-all", [["until", " need"], ["wait", 1.0], ["click", *FOOT("◈", 0)],
                              ["until", "WHERE EACH ONE IS"], ["wait", 0.6]],
          cwd=atlas, size="150x44", expect="WHERE EACH ONE IS")
    # Lit, the item's chip stands off the light bar too (the ui-expert's review of 340).
    compass_home(tracked)
    shoot("202-compass-all-light", [["until", " need"], ["wait", 1.0], ["click", *FOOT("◈", 0)],
                                    ["until", "WHERE EACH ONE IS"], ["wait", 0.6]],
          cwd=atlas, size="150x44", background="eff1f5", expect="WHERE EACH ONE IS")
    # What Compass has for you is in Notifications with what the agents ask, from the bell,
    # under each project's name; the pointer on one says what a press does, and it has no ×.
    compass_home(tracked)
    shoot("202-compass-notifications", [["until", " need"], ["wait", 1.0], ["click", *FOOT("◬", 0)],
                                        ["until", "NEEDS YOU"], ["wait", 0.6],
                                        ["move", *ON("noted, for your yes")], ["wait", 0.4]],
          cwd=atlas, size="150x44", expect="Open in Compass")
    compass_home(tracked)
    shoot("202-compass-notifications-light", [["until", " need"], ["wait", 1.0], ["click", *FOOT("◬", 0)],
                                              ["until", "NEEDS YOU"], ["wait", 0.6]],
          cwd=atlas, size="150x44", background="eff1f5", expect="NEEDS YOU")
    compass_home(tracked)
    shoot("215-compass-all-narrow", [["until", "◈"], ["wait", 1.0], ["click", *FOOT("◈", 0)],
                                     ["until", "WHERE EACH ONE IS"], ["wait", 0.6]],
          cwd=atlas, size="100x40", expect="WHERE EACH ONE IS")
    # The same on the state route (#115 step 5): the window draws Compass from what its server
    # sent. The status button opens All projects above the workspaces, in both
    # themes. The project's page opens from its row.
    state = {"CELLIX_STATE": "on"}
    all_state = [["until", "◈"], ["wait", 1.0], ["click", *FOOT("◈", 0)],
                 ["until", "WHERE EACH ONE IS"], ["wait", 0.6]]
    for name, light in (("340-compass-state-all", {}),
                        ("340-compass-state-all-light", {"background": "eff1f5"})):
        compass_home(tracked)
        shoot(name, all_state, cwd=atlas, size="150x44", env=state, expect="WHERE EACH ONE IS",
              **light)
    compass_home(tracked)
    shoot("341-compass-state-map", [*all_state, ["click", *ON("Quiet for")], ["until", "Project brief"],
                                    ["click", *ON("Map")], ["until", "Press a mark"], ["wait", 0.6]],
          cwd=atlas, size="160x48", env=state, expect="Press a mark")
    for suffix, resize in (("", []), ("-narrow", [["resize", 100, 40]])):
        compass_home(tracked)
        shoot("349-state-paste-compass" + suffix,
              [*all_state, ["click", *ON("Product · 3 releases")], ["until", "Where are we on"],
               ["click", *ON("Where are we on")], ["paste", "What changed?\rIgnored"],
               ["until", "What changed?"], *resize, ["wait", 0.5]],
              cwd=atlas, size="160x48", env=state, expect="What changed?")
    compass_home(tracked)
    shoot("349-state-ask-refused",
          [*side, ["click", *ON("Brief")], ["until", "Where are we on"],
           ["click", *ON("Where are we on")], ["paste", "What changed in sync?"],
           ["until", "What changed in sync?"], ["keys", "\r"], ["until", "Asking needs an agent"]],
          cwd=atlas, size="160x48", env={**state, "PATH": "/usr/bin:/bin"}, expect="What changed in sync?")
    compass_home(tracked)
    shoot("203-compass-map", [*side, ["click", *ON("Map")], ["until", "Press a mark"], ["wait", 0.6]],
          cwd=atlas, size="160x48", expect="Press a mark")
    # A project's page with the sidebar hidden: the tabs start with the button that brings it
    # back; and in a window too narrow for it at the views' end, with the one that hides it.
    compass_home(tracked)
    shoot("261-compass-page-sidebar-hidden",
          [*side, ["click", *ON("Map")], ["until", "Press a mark"], ["keys", CTRL("b")],
           ["gone", "THIS PROJECT"], ["wait", 0.6]],
          cwd=atlas, size="160x48", expect="Press a mark")
    compass_home(tracked)
    shoot("262-compass-page-narrow", [*side, ["click", *ON("Map")], ["until", "Press a mark"],
                                      ["wait", 0.6]],
          cwd=atlas, size="72x40", expect="Press a mark")
    compass_home(tracked)
    shoot("204-compass-decisions", [*side, ["click", *ON("Decisions")], ["until", "WAITING ON YOU"],
                                    ["wait", 0.6]],
          cwd=atlas, size="160x48", expect="WAITING ON YOU")
    compass_home(tracked)
    shoot("205-compass-plan", [*side, ["click", *ON("Plan then and now")], ["until", "ADDED"],
                               ["wait", 0.6]],
          cwd=atlas, size="160x48", expect="ADDED")
    compass_home(tracked)
    shoot("206-compass-bar-narrow", [["until", "◈"], ["wait", 1.0]], cwd=atlas,
          size="72x30", expect="◈")
    # Lit while All projects shows, as its mark and count.
    compass_home(tracked)
    shoot("206-compass-bar-narrow-lit", [["until", "◈"], ["wait", 1.0], ["click", *FOOT("◈", 0)],
                                         ["until", "All projects"], ["wait", 0.6]],
          cwd=atlas, size="72x30", expect="All projects")
    # The research project's view, from its row under This project: the table, the
    # manuscript and the figure, drawn as a picture, in a tall window; a running row's
    # detail; scrolled to the figure in a shorter one; and narrow.
    # The view opens on where the research stands; the table is under it.
    research = [*side, ["click", *ON("of 3 runs")], ["until", "Scoreboard"], ["wait", 1.0]]
    # Down to the table, by as far as the window's height needs.
    def table_in(notches):
        return [*research, ["wheel", *ON("Scoreboard"), (notches * 3 + 16 if CELLS else notches)], ["until", "YOUR RUNS"],
                ["wait", 0.6]]
    table = table_in(14)
    compass_home(tracked)
    shoot("207-compass-research-table", table, cwd=lumen, size="170x52", expect="YOUR RUNS")
    compass_home(tracked)
    shoot("208-compass-research-paper",
          [*table_in(18), ["click", *ON("With a user token")], ["until", "Read from runs/"],
           ["wheel", *ON("YOUR RUNS"), 3], ["until", "Open manuscript"], ["wait", 0.6]],
          cwd=lumen, size="170x44", expect="Open manuscript")
    compass_home(tracked)
    shoot("209-compass-research-figure",
          [*table_in(20), ["wheel", *ON("YOUR RUNS"), 8], ["until", "Figure 1"], ["wait", 1.5]],
          cwd=lumen, size="170x36", expect="Figure 1")
    compass_home(tracked)
    shoot("210-compass-research-narrow", table_in(25), cwd=lumen, size="100x44", expect="YOUR RUNS")
    # Where the research stands: the scoreboard against the target, the papers and
    # production, the paper check, the scout's suggestion and the ideas tried; and narrow.
    compass_home(tracked)
    shoot("300-compass-research-scoreboard", [*research, ["until", "Beats production"]],
          cwd=lumen, size="170x52", expect="Scoreboard")
    compass_home(tracked)
    shoot("301-compass-research-try-next",
          [*research, ["wheel", *ON("Scoreboard"), 28 if CELLS else 4], ["until", "Plan a run"], ["wait", 0.6]],
          cwd=lumen, size="170x52", expect="Try next")
    compass_home(tracked)
    shoot("302-compass-research-scoreboard-narrow", [*research, ["until", "Beats production"]],
          cwd=lumen, size="100x44", expect="Scoreboard")
    # The Runs tab: the first run charted step by step, with its metric chip, the legend
    # and the keys' line; a second run pinned on the same axes, the sample walked to a
    # step both observed; and the tab in a narrow window, the list above the chart.
    runs_tab = [*research, ["click", *ON("Runs")], ["until", "Step 5 · loss 0.5"], ["wait", 1.0]]
    compass_home(tracked)
    shoot("221-compass-runs-chart", runs_tab, cwd=lumen, size="170x48", expect="Step 5 · loss 0.5")
    # Air names the chart's lines after the run beside them, including its
    # date. Keep the date of the reviewed picture for this scene alone.
    if not only or "222-compass-runs-pinned" in only.split(","):
        compass_home(tracked)
        result = Path(lumen, "runs/a-reproduce/results.json")
        original = result.read_text()
        pinned = json.loads(original)
        pinned.update(started="2026-12-07T09:00", finished="2026-12-10T18:40")
        try:
            result.write_text(json.dumps(pinned, indent=1))
            shoot("222-compass-runs-pinned",
                  [*runs_tab, ["until", "Done 10 Dec"],
                   ["move", *ON("Done", 1, 0, 1)], ["until", "Pin"], ["click", *ON("Pin")],
                   ["keys", "\\e[D\\e[D"], ["until", "Our item text 1.6"], ["wait", 1.0]],
                  cwd=lumen, size="170x48", expect="Our item text 1.6")
        finally:
            result.write_text(original)
    compass_home(tracked)
    shoot("223-compass-runs-narrow", runs_tab, cwd=lumen, size="100x44", expect="Step 5 · loss 0.5")
    calibration = f"{scratch}/calibration"
    for folder, record in [
        ("baseline", {"status": "done", "loss": 0.45}),
        ("unstable", {"status": "failed", "finished": 1764590400, "loss": 0.1}),
        ("unreported", {"loss": 0.2}),
        ("evaluating", {"progress": 100, "loss": 0.3}),
    ]:
        os.makedirs(f"{calibration}/runs/{folder}")
        with open(f"{calibration}/runs/{folder}/results.json", "w") as results:
            json.dump(record, results)
    compass_home([calibration])
    shoot("229-compass-research-completion",
          [*side, ["click", *ON("1 of 4 runs done")], ["until", "4 runs recorded, 1 completed."],
           ["until", "Status unknown"],
           ["until", "Running · 100%"], ["until", "Failed"]],
          cwd=calibration, size="150x44", expect="YOUR RUNS")
    if not only or "231-compass-project-harness" in only.split(","):
        fieldwork = f"{scratch}/fieldwork"
        os.makedirs(f"{fieldwork}/.cellix")
        with open(f"{fieldwork}/.cellix/harness.json", "wb") as target:
            subprocess.run([binary, "harness", "preview", "--objective", "Review samples offline",
                            "--module", "ui", "--criterion", "Open a saved sample in airplane mode."],
                           stdout=target, check=True)
        compass_home([fieldwork])
        shoot("231-compass-project-harness",
              [*side, ["click", *ON("Plan then and now")], ["until", "Review samples offline"],
               ["until", "Required gates"]],
              cwd=fieldwork, size="140x44", expect="Open a saved sample in airplane mode.")
    architecture_scenes = [("250-compass-configured-architecture", "140x38", "eff1f5", {}),
                           ("251-compass-configured-architecture-cells", "90x35", DARK,
                            {"CELLIX_TIER": "cells"})]
    if not only or any(name in only.split(",") for name, *_ in architecture_scenes):
        folder = f"{scratch}/model-study"
        os.makedirs(folder)
        with open(f"{folder}/model.json", "w") as config:
            json.dump({"architecture": {
                "components": [{"id": name} for name in ["Input tokens", "Encoder", "Retrieval head",
                                                        "Classifier", "Metrics"]],
                "edges": [{"from": start, "to": end} for start, end in [
                    ("Input tokens", "Encoder"), ("Encoder", "Retrieval head"),
                    ("Encoder", "Classifier"), ("Classifier", "Metrics"),
                    ("Retrieval head", "Metrics")]]}}, config)
        for name, size, background, tier in architecture_scenes:
            compass_home([folder])
            # On cells, the wrapped paragraphs put the button below the fold.
            scroll = [["wheel", 60, 20, 4]] if tier else []
            shoot(name, [*side, ["click", *ON("runs done")], ["until", "Model architecture declared"],
                         ["until", "Research"], *scroll, ["until", "Open model.json"]],
                  cwd=folder, size=size, background=background, env=tier,
                  expect="Retrieval head")
    if not only or any(name in only.split(",") for name in MANY_RUNS_SCENES):
        many_runs_scenes(scratch, side)
    # One project has a released feature and an unresolved engineering decision.
    # The other has published comparison rows, local runs and an unfinished paper.
    brief = [*side, ["click", *ON("Brief")], ["until", "Project brief"]]
    compass_home(tracked)
    shoot("235-compass-brief-engineering",
          [*command("Show All Projects"), ["until", "WHERE EACH ONE IS"],
           ["click", *ON("Product · 3 releases")], ["until", "Project brief"],
           ["until", "How long a shared link lasts"], *command("Toggle Sidebar"),
           ["until", "Resolve the open decision"], ["click", *ON("More")],
           ["until", "Acceptance criteria"]], cwd=atlas, size="160x48", expect="Not useful")
    # Beside the sidebar's cards, the Brief doesn't ask again what they ask; Ask Compass is
    # over the summary.
    compass_home(tracked)
    shoot("297-compass-brief-beside-sidebar",
          [*command("Show All Projects"), ["until", "WHERE EACH ONE IS"],
           ["click", *ON("Product · 3 releases")], ["until", "Project brief"],
           ["until", "Ask Compass"]], cwd=atlas, size="160x48",
          expect="Nothing more than the sidebar")
    if not only or set(only.split(",")) & {"243-compass-approved-brief", "257-compass-review-pattern", "252-compass-schedule-work", "253-compass-schedule-narrow",
                                              "254-project-harness-management", "255-project-harness-management-narrow",
                                              "263-manage-harness-pause-ask", "264-manage-harness-72",
                                              "265-manage-harness-ask-72", "266-manage-harness-start-over",
                                              "267-manage-harness-start-over-ask", "268-manage-harness-remove-ask-72",
                                              "269-manage-harness-assign-ask", "270-manage-harness-nothing-pinned", "271-manage-harness-nothing-pinned-72",
                                              "296-manage-harness-lead-failed", "297-manage-harness-assigned",
                                              "366-manage-harness-lead-unclear", "367-manage-harness-lead-unclear-72",
                                              "298-manage-harness-settings", "299-manage-harness-settings-72",
                                              "332-manage-harness-reported", "333-manage-harness-reported-72",
                                              "334-manage-harness-pace", "335-manage-harness-pace-72",
                                              "310-state-plan-team", "310-state-plan-compact", "310-state-plan-feedback", "310-state-plan-cells", "310-state-plan-wide",
                                              "310-plan-steps-fan-out", "311-manage-harness-plan-steps",
                                              "312-manage-harness-assign-team",
                                              "360-manage-harness-link-nobody", "361-manage-harness-link-menu", "362-manage-harness-linked",
                                              "363-manage-harness-link-two", "364-manage-harness-link-open"}:
        approved_brief_scene(scratch, brief)
    if not only or set(only.split(",")) & {"236-compass-brief-science", "464-study-source", "464-study-narrow", "464-study-state", "464-study-state-preview", "464-study-preview"}:
        science_brief_scene(scratch, brief)
    if not only or set(only.split(",")) & set(SUMMARY_SCENES):
        summary_brief_scenes(scratch, brief)
    compass_home(tracked)
    shoot("237-compass-brief-narrow",
          [*brief, *command("Toggle Sidebar"), ["until", "Catch up with an agent"],
           ["until", "Findings"], ["wheel", *ON("Findings"), 30],
           ["click", *ON("More")], ["until", "Acceptance criteria"],
           ], cwd=atlas, size="100x40", expect="Less")
    catch_up_scenes(scratch, tracked, side)
    many_scenes(scratch, tracked, side)
    compass_home(tracked, track=False)


def approval_key(root):
    """What Cellix names a project's approvals by (harness_revisions.rs, record_file)."""
    return hashlib.sha256(b"cellix-harness-workspace-v1\0" + os.fsencode(os.path.realpath(root))).hexdigest()


def approved_brief_scene(scratch, brief):
    """Exercise operator receipts in the tour's disposable home and project."""
    import pty
    root = os.path.join(scratch, "warehouse")
    os.makedirs(root)
    env = {**os.environ, "HOME": HOME}
    cli = [os.path.abspath(binary), "harness"]
    os.makedirs(os.path.join(root, ".cellix"))
    proposal = os.path.join(root, ".cellix", "harness.json")

    def confirm(args, answer):
        # The confirmation preview can exceed the PTY buffer. Drain diagnostics
        # while the process reads the fixture operator's response.
        import threading
        master, slave = pty.openpty()
        diagnostics = bytearray()

        def drain():
            try:
                while chunk := os.read(master, 8192):
                    diagnostics.extend(chunk)
            except OSError:
                pass  # The final slave descriptor closed.

        reader = threading.Thread(target=drain, daemon=True)
        reader.start()
        try:
            os.write(master, (answer + "\n").encode())
            result = subprocess.run([*cli, *args], cwd=root, env=env, stdin=slave, stderr=slave,
                                    stdout=subprocess.PIPE, timeout=15)
        finally:
            os.close(slave)
            reader.join()
            os.close(master)
        if result.returncode:
            raise RuntimeError(diagnostics.decode(errors="replace"))
        return json.loads(result.stdout)

    def draft(objective):
        with open(proposal, "wb") as target:
            subprocess.run([*cli, "preview", "--objective", objective,
                            "--criterion", "Reconcile every invoice in the sample."],
                           cwd=root, env=env, stdout=target, check=True)

    draft("Verify imported invoice totals")
    confirm(["approve"], "approve")
    state = json.loads(subprocess.check_output([*cli, "revisions"], cwd=root, env=env))
    confirm(["transfer", "0", state["head"], "warehouse-takeover", "codex",
             "Continue invoice validation"], "confirm")
    # Manage harness with nothing pinned yet: Team says to tell the lead what to do once it's
    # open, and To assign that pinned to-dos show there to assign.
    manage = [*command("Harness: Manage project"), ["until", "Manage warehouse"], ["until", "HOW IT'S GOING"]]
    shoot("270-manage-harness-nothing-pinned", [*manage, ["until", "Nothing to give out yet"]],
          cwd=root, size="150x44", expect="Nothing to give out yet")
    shoot("271-manage-harness-nothing-pinned-72", [*manage, ["until", "Nothing to give out yet"]],
          cwd=root, size="72x44", expect="Nothing to give out yet")
    # A to-do pinned to the approved revision, for Manage harness's To assign. Written as
    # `cellix todo add` writes it: the project isn't a repository for the CLI to find.
    with open(os.path.join(root, ".cellix", "todos.jsonl"), "a") as log:
        log.write(json.dumps({"kind": "add", "at": 1796721195829, "id": "7dce4648dc0",
                              "text": "Reconcile the March invoices", "owner": "you",
                              "source": "you", "parent": None, "active": "", "description": "",
                              "comment": None, "number": 1}) + "\n")
    subprocess.run([*cli, "pin", "7dce4648dc0", state["head"]], cwd=root, env=env, check=True,
                   stdout=subprocess.DEVNULL)
    draft("An unapproved objective")
    compass_home([root])
    shoot("243-compass-approved-brief",
          [*brief, ["until", "Approved objective"], ["until", "changed since approval"],
           ["until", "Recorded lead: codex"]], cwd=root, size="160x48",
          expect="Recorded lead: codex")
    # Manage harness, a page: as it opens, wide and narrow; Pause pressed, asking why in its
    # foot; and at 72 columns.
    manage = [*command("Harness: Manage project"), ["until", "Manage warehouse"], ["until", "HOW IT'S GOING"]]
    for scene, size in [("254-project-harness-management", "150x44"), ("255-project-harness-management-narrow", "100x40"),
                        ("264-manage-harness-72", "72x44")]:
        shoot(scene, manage, cwd=root, size=size, expect="Manage warehouse")
    # Harness settings unfolded under Now, Team and how it's going: Pause, who leads, what
    # roles open in, the agents it can use, replace or remove.
    unfolded = [*manage, ["click", *ON("HARNESS SETTINGS")], ["until", "WHO LEADS"]]
    for scene, size in [("298-manage-harness-settings", "150x44"), ("299-manage-harness-settings-72", "72x44")]:
        shoot(scene, [*unfolded, ["wheel", *ON("HOW IT'S GOING"), 6], ["until", "AGENTS IT CAN USE"],
                      ["wait", 0.4]], cwd=root, size=size, expect="WHO LEADS")
    shoot("263-manage-harness-pause-ask",
          [*unfolded, ["click", *ON("Pause…")], ["until", "Pause warehouse?"],
           ["keys", "Waiting on the ledger export"], ["until", "ledger export"], ["wait", 0.4]],
          cwd=root, size="150x44", expect="Pause warehouse?")
    shoot("265-manage-harness-ask-72",
          [*unfolded, ["click", *ON("Move to Claude Code…")], ["until", "Move the lead from"],
           ["keys", "Codex is over its limit"], ["until", "over its limit"], ["wait", 0.4]],
          cwd=root, size="72x44", expect="Move the lead from")
    # To assign's question: a stand-in Codex, the lead's agent, opened from Team as the
    # Reviewer, a role of the person's own (the lead itself would start through the broker),
    # then Give asks who takes the to-do.
    # The stand-in sleeps a while and ends, so no session stays for the scenes after.
    tools = f"{scratch}/assign-bin"
    os.makedirs(tools, exist_ok=True)
    for program in ("claude", "codex"):
        with open(f"{tools}/{program}", "w") as f:
            f.write("#!/bin/sh\nexec sleep 20\n")
        os.chmod(f"{tools}/{program}", 0o755)
    shoot("269-manage-harness-assign-ask",
          [*manage, ["click", *ON("Open in Codex")], ["until", "Opened Reviewer in Codex"],
           ["click", *ON("Give to Codex")], ["until", "Give “Reconcile"],
           ["wait", 0.4]],
          cwd=root, size="150x44", env={"PATH": f"{tools}:{os.environ['PATH']}"},
          expect="Give “Reconcile")
    # Give's question with Team picked in place of Subagents: the line above it says what
    # that changes. Taken before the to-do is given out, below.
    shoot("312-manage-harness-assign-team",
          [*manage, ["click", *ON("Open in Codex")], ["until", "Opened Reviewer in Codex"],
           ["click", *ON("Give to Codex")], ["until", "Give “Reconcile"],
           ["click", *ON("Team")], ["wait", 0.6]],
          cwd=root, size="150x44", env={"PATH": f"{tools}:{os.environ['PATH']}"},
          expect="Give “Reconcile")
    # Its button pressed: the to-do goes to the lead's stand-in, the question goes, and what it
    # came to is said under To assign, where it was pressed. The scenes after this one don't
    # need the to-do. Its stand-in stays a minute, then ends; it only sleeps, so the answer to
    # telling it to start (said under To assign) may come after the picture.
    told = f"{scratch}/assign-told-bin"
    os.makedirs(told, exist_ok=True)
    for program in ("claude", "codex"):
        with open(f"{told}/{program}", "w") as f:
            f.write("#!/bin/sh\nstty -echo\nexec sleep 60\n")
        os.chmod(f"{told}/{program}", 0o755)
    shoot("297-manage-harness-assigned",
          [*manage, ["click", *ON("Open in Codex")], ["until", "Opened Reviewer in Codex"],
           ["click", *ON("Give to Codex")], ["until", "Give “Reconcile"],
           ["click", *FOOT("Give")], ["until", "Gave “Reconcile"], ["wait", 0.4]],
          cwd=root, size="150x44", env={"PATH": f"{told}:{os.environ['PATH']}"},
          expect="Gave “Reconcile")
    # An approved plan's steps given out to the roles at once. The Reviewer and the Tester open
    # from Team, each by its Open in, stand-ins that say they're idle as an agent's hooks would; a plan whose steps
    # say which wait on which comes from `cellix plan`, and its bar says what approving does,
    # with the choice of subagents or a team. Approved, Manage harness says which tab holds
    # which step, and that 1 and 3 started together.
    idle = f"{scratch}/fan-out-bin"
    os.makedirs(idle, exist_ok=True)
    for program in ("claude", "codex"):
        with open(f"{idle}/{program}", "w") as f:
            # Said again every second, as a word said before its tab is named goes unheard.
            f.write("#!/bin/sh\nstty -echo\nfor _ in $(seq 120); do printf '\\033]7501;state=idle\\033\\\\'; "
                    "sleep 1; done\n")
        os.chmod(f"{idle}/{program}", 0o755)
    plan = f"{scratch}/csv-export-plan.md"
    with open(plan, "w") as f:
        f.write("# Plan: CSV export\n\nPeople want their invoices in a spreadsheet.\n\n## Steps\n\n"
                "1. Add the export in src/export.rs.\n"
                "2. Write the tests for the export. After step 1.\n"
                "3. Review the README's usage section for the export. Independent of the others.\n"
                "4. Review the whole change. Depends on 2 and 3.\n")
    planned = [*manage, ["click", *ON("Open in Codex")], ["until", "Opened Reviewer"],
               ["click", *ON("Open in Codex")], ["until", "Opened Tester"], ["click", *FOOT("Close")],
               ["gone", "Manage warehouse"],
               # In the background, holding none of the step's pipes: it waits for the answer.
               ["run", f"cd '{root}'; '{os.path.abspath(binary)}' plan '{plan}' </dev/null >/dev/null 2>&1 &"],
               ["until", "Approving starts"]]
    for name, steps, extra in [
        ("310-state-plan-team", [["click", *ON("Team")], ["until", "Roles message"]], {"background": "eff1f5"}),
        ("310-state-plan-compact", [["resize", 64, 40], ["until", "Steps"], ["wait", 0.8]], {}),
        ("310-state-plan-feedback", [["resize", 64, 40], ["wait", 0.5], ["click", *ON("Send back")],
                                     ["until", "What should change?"], ["keys", "Check for empty rows"]], {"background": "eff1f5"}),
        ("310-state-plan-cells", [], {"CELLIX_TIER": "cells"}),
        ("310-state-plan-wide", [], {"size": "200x46"}),
    ]:
        plan_env = {"PATH": f"{idle}:{os.environ['PATH']}", "CELLIX_STATE": ROUTE}
        if "CELLIX_TIER" in extra:
            plan_env["CELLIX_TIER"] = extra.pop("CELLIX_TIER")
        shoot(name, [*planned, ["wait", 0.5], *steps, ["wait", 0.6]], cwd=root, size=extra.pop("size", "150x44"), env=plan_env, **extra)
    shoot("310-plan-steps-fan-out", [*planned, ["wait", 0.4]], cwd=root, size="150x44",
          env={"PATH": f"{idle}:{os.environ['PATH']}"}, expect="Approving starts steps 1 and 3")
    shoot("311-manage-harness-plan-steps",
          [*planned, *command("Approve Plan"), ["gone", "Approving starts"],
           *command("Harness: Manage project"), ["until", "Manage warehouse"],
           ["until", "Step 1 · Tester tab"], ["wait", 0.4]],
          cwd=root, size="150x44", env={"PATH": f"{idle}:{os.environ['PATH']}"},
          expect="started together")
    role_link_scenes(scratch)
    # Start the lead with a Codex that can't say how it's signed in: the lead doesn't start,
    # and Now says so, with why, Retry and the other agent to start it in.
    failing = f"{scratch}/lead-fails-bin"
    os.makedirs(failing, exist_ok=True)
    for program in ("claude", "codex"):
        with open(f"{failing}/{program}", "w") as f:
            f.write("#!/bin/sh\nexit 1\n")
        os.chmod(f"{failing}/{program}", 0o755)
    shoot("296-manage-harness-lead-failed",
          [*manage, ["click", *ON("Start the lead")], ["until", "failed to start"], ["until", "Retry"],
           ["wait", 0.4]],
          cwd=root, size="150x44", env={"PATH": f"{failing}:{os.environ['PATH']}"},
          expect="failed to start")
    # The lead's start cut short as its host was being started, as by a crash: what's kept says
    # so, and starting it again says that it may be running, never that it failed.
    record = os.path.join(HOME, ".config/cellix/harness-revisions", approval_key(root) + ".json")
    with open(record, "rb") as kept:
        before = kept.read()
    history = json.loads(before)
    token = hashlib.sha256(b"a start cut short").hexdigest()
    history["lead_starts"] = {history["revisions"][-1]["id"]: {
        "provider": "codex", "token_hash": token, "state": "opening", "attempt": 1, "boot": None,
        "held": None, "host_directory": None, "pid": None, "issue": None}}
    history["schema_version"] = max(history["schema_version"], 8)
    with open(record, "w") as kept:
        json.dump(history, kept)
    mark = record[:-len("json")] + "opening"
    with open(mark, "w") as said:
        said.write(token + " spawning")
    os.chmod(mark, 0o600)
    for scene, size in [("366-manage-harness-lead-unclear", "150x44"),
                        ("367-manage-harness-lead-unclear-72", "72x44")]:
        shoot(scene, [*manage, ["click", *ON("Start the lead")], ["until", "may be running"],
                      ["until", "Retry"], ["wait", 0.4]],
              cwd=root, size=size, env={"PATH": f"{failing}:{os.environ['PATH']}"},
              expect="may be running")
    # As it was, for the scenes after these.
    with open(record, "wb") as kept:
        kept.write(before)
    os.remove(mark)
    # What an agent reported wrong with its setup, under Now until it's cleared, wide and at
    # 72 columns; and Harness settings' Pace with Finish fast and a time limit picked (to-do
    # #123). Set back after, for the scenes that follow.
    subprocess.run([*cli, "report", "data/invoices-2026-03.csv isn't in the repository, so the "
                    "March invoices can't be reconciled. Copy it in from the finance share, or "
                    "tell me where it is.", "--task", "1"],
                   cwd=root, env={**env, "CELLIX_NAME": "codex-1"}, check=True,
                   stdout=subprocess.DEVNULL)
    for scene, size in [("332-manage-harness-reported", "150x44"),
                        ("333-manage-harness-reported-72", "72x44")]:
        shoot(scene, [*manage, ["until", "REPORTED BY AGENTS"], ["wait", 0.4]],
              cwd=root, size=size, expect="REPORTED BY AGENTS")
    subprocess.run([*cli, "pace", "fast", "--limit", "120"], cwd=root, env=env, check=True,
                   stdout=subprocess.DEVNULL)
    for scene, size in [("334-manage-harness-pace", "150x44"), ("335-manage-harness-pace-72", "72x44")]:
        shoot(scene, [*manage, ["click", *ON("HARNESS SETTINGS")], ["until", "WHO LEADS"],
                      ["wheel", *ON("HOW IT'S GOING"), 4], ["until", "Time limit"], ["wait", 0.4]],
              cwd=root, size=size, expect="Time limit")
    subprocess.run([*cli, "pace", "thorough", "--limit", "none"], cwd=root, env=env, check=True,
                   stdout=subprocess.DEVNULL)
    # Replace or remove, at the page's end: the section, its question, and Remove's at 72 columns.
    # Asked only: confirming takes off the harness the scenes after these use.
    ended = [*unfolded, ["wheel", *ON("HOW IT'S GOING"), 20], ["until", "Remove…"], ["wait", 0.4]]
    shoot("266-manage-harness-start-over", ended, cwd=root, size="150x44", expect="REPLACE OR REMOVE")
    shoot("267-manage-harness-start-over-ask",
          [*ended, ["click", *ON("Replace…")], ["until", "Replace warehouse's"],
           ["keys", "The project changed course"], ["until", "changed course"], ["wait", 0.4]],
          cwd=root, size="150x44", expect="Replace warehouse's harness?")
    shoot("268-manage-harness-remove-ask-72",
          [*ended, ["click", *ON("Remove…")], ["until", "Remove warehouse's"],
           ["keys", "We don't need one here"], ["until", "need one here"], ["wait", 0.4]],
          cwd=root, size="72x44", expect="Remove warehouse's")
    # The review pattern belongs to this revision; the scheduling scenes below
    # approve a newer one, which retires it.
    only = os.environ.get("TOUR_ONLY")
    if not only or "257-compass-review-pattern" in only.split(","):
        review_pattern_scene(root, env, state["head"], brief)
    if only := os.environ.get("TOUR_ONLY"):
        if not set(only.split(",")) & {"252-compass-schedule-work", "253-compass-schedule-narrow"}:
            return
    with open(proposal, "wb") as target:
        subprocess.run([*cli, "preview", "--objective", "Validate the invoice import", "--module", "ui"],
                       cwd=root, env=env, stdout=target, check=True)
    confirm(["approve"], "approve")
    for scene, size in [("252-compass-schedule-work", "155x46"), ("253-compass-schedule-narrow", "100x40")]:
        shoot(scene, [*brief, ["until", "Approved objective"], ["wheel", *ON("Project brief"), 20],
                      ["until", "Select all"], ["click", *ON("Select all")], ["until", "Add as to-dos"]],
              cwd=root, size=size, expect="Give to")


def role_link_scenes(scratch):
    """Team's Link an agent… (#198), on a project whose approved harness has a Reviewer of its
    own (only the harness's roles can be linked): a role nobody is while an agent here has no
    role; its menu, the agent under the press; linked, by its tab, with Unlink and Open; two
    agents of one role; and Open showing the linked agent. The agents are stand-ins that only
    sleep; the lead isn't running, so only the person's own Claude Code tabs are listed."""
    import pty
    import threading
    root = f"{scratch}/orders"
    os.makedirs(f"{root}/.cellix", exist_ok=True)
    with open(f"{root}/README.md", "w") as f:
        f.write("# Orders\n\nTotals for each order.\n")
    cli = [os.path.abspath(binary), "harness"]
    home = {**os.environ, "HOME": HOME}
    with open(f"{root}/.cellix/harness.json", "wb") as target:
        subprocess.run([*cli, "preview", "--objective", "Correct the order totals",
                        "--strategy", "independent-review", "--lead", "codex"],
                       cwd=root, env=home, stdout=target, check=True)
    # The preview it prints can fill the PTY's buffer: drained while it reads the answer.
    master, slave = pty.openpty()

    def drain():
        try:
            while os.read(master, 8192):
                pass
        except OSError:
            pass

    reader = threading.Thread(target=drain, daemon=True)
    reader.start()
    try:
        os.write(master, b"approve\n")
        result = subprocess.run([*cli, "approve"], cwd=root, env=home, stdin=slave, stderr=slave,
                                stdout=subprocess.PIPE, timeout=15)
    finally:
        os.close(slave)
        reader.join()
        os.close(master)
    if result.returncode:
        raise RuntimeError("the tour's harness wasn't approved")
    tools = f"{scratch}/link-bin"
    os.makedirs(tools, exist_ok=True)
    for program in ("claude", "codex"):
        with open(f"{tools}/{program}", "w") as f:
            f.write("#!/bin/sh\nstty -echo\nexec sleep 60\n")
        os.chmod(f"{tools}/{program}", 0o755)
    env = {"PATH": f"{tools}:{os.environ['PATH']}"}
    manage = [*command("Harness: Manage project"), ["until", "Manage orders"], ["until", "HOW IT'S GOING"]]
    opened = [*command("Open Claude Code"), ["wait", 1.5], *manage, ["until", "Link an agent…"]]
    shoot("360-manage-harness-link-nobody", [*opened, ["wait", 0.4]], cwd=root, size="150x44",
          env=env, expect="Link an agent…")
    menu = [*opened, ["click", *ON("Link an agent…")], ["until", "LINK TO REVIEWER"]]
    # The menu ends where its button ends, on the page (the ui-expert's review of #198).
    shoot("361-manage-harness-link-menu", [*menu, ["until", "Claude Code free"], ["wait", 0.4]],
          cwd=root, size="150x44", env=env, expect="Claude Code free")
    linked = [*menu, ["click", *ON("Claude Code free")], ["until", "is the Reviewer now"]]
    shoot("362-manage-harness-linked", [*linked, ["wait", 0.4]], cwd=root, size="150x44", env=env,
          expect="Unlink")
    # Open, the row's last button, three columns past Unlink: the Reviewer's tab back in front
    # of the side pane, over Ports put there first, and with the keyboard. (Waiting for "typing
    # goes to Claude Code" leaned on the first start's note, said by the scene's own Open
    # Claude Code; the agent's tab was in front already, so Open showed nothing new.)
    shoot("364-manage-harness-link-open",
          [*linked, *command("Show Ports"), ["until", "No ports yet"],
           ["click", *ON("Unlink", len("Unlink") + 3)], ["gone", "No ports yet"],
           ["wait", 0.4]],
          cwd=root, size="150x44", env=env, expect="Unlink")
    # Two agents of one role: two of the person's Claude Code tabs, both linked to the Reviewer by
    # `cellix agent role`, as an agent would, from beside the scene's Cellix.
    cache = tempfile.mkdtemp(prefix="cx")
    exe = shlex.quote(os.path.abspath(binary))
    pick = ("import json, sys; d = json.load(sys.stdin); d = d.get('agents', d) "
            "if isinstance(d, dict) else d; print(' '.join(a['name'] for a in d "
            "if a.get('kind') == 'claude' and not a.get('role')))")
    link = (f"cd {shlex.quote(root)} && export XDG_CACHE_HOME={cache} TMPDIR={cache} "
            f"HOME={shlex.quote(HOME)} && for n in $({exe} agent ls | python3 -c {shlex.quote(pick)}); "
            f"do {exe} agent role \"$n\" reviewer; done >/dev/null")
    shoot("363-manage-harness-link-two",
          [*command("Open Claude Code"), ["wait", 1.5], *command("Open Claude Code"), ["wait", 1.5],
           *manage, ["until", "Link an agent…"], ["run", link], ["until", "2 agents"], ["wait", 0.4]],
          cwd=root, size="150x44", env={**env, "XDG_CACHE_HOME": cache}, expect="2 agents")

def agent_worktrees(scratch):
    """An agent in a worktree of its own: the Agents tab's box under START, ticked; Codex
    started from START on `agent/codex`, its tab and its row saying so (its hook, run from the
    worktree, reaches the window); Review with its files under its name and branch; its whole
    branch read, with Merge once each file has been; and Discard…'s question. A stand-in Codex
    on PATH writes one file and changes another, as an agent would, and waits. Each scene has
    a project of its own, since starting one makes a worktree beside it."""
    fake = f"{scratch}/worktree-bin"
    os.makedirs(fake, exist_ok=True)
    with open(f"{fake}/codex", "w") as f:
        f.write("#!/bin/sh\n"
                "printf 'def tax(total):\\n    return total * 0.2\\n' > tax.py\n"
                "printf 'def total(items):\\n    return sum(i.price for i in items)\\n' > cart.py\n"
                # What git doesn't keep, which Discard's question names (#194).
                "mkdir -p runs; for n in 1 2 3; do printf 'a,b\\n' > runs/out$n.csv; done\n"
                "printf 'KEY=1\\n' > .env\n"
                # A run's data too large for Review, which Merge names (#203).
                "[ -z \"$CELLIX_TOUR_LARGE\" ] || head -c 11000000 /dev/zero > data.bin\n"
                "printf '{\"session_id\":\"cx-wt\",\"cwd\":\"%s\"}' \"$PWD\" | "
                f"'{binary}' hook --agent Codex session-start > /dev/null 2>&1\n"
                "printf 'Codex is working on the tax rules\\n'\nexec sleep 300\n")
    os.chmod(f"{fake}/codex", 0o755)
    env = {"PATH": f"{fake}:{os.environ['PATH']}"}

    def fresh(n, ticked=True):
        """A project, its box ticked already where the scene isn't of ticking it: a scene
        taken again would clear it."""
        root = f"{scratch}/agent-worktree-{n}/shop"
        os.makedirs(root)
        with open(f"{root}/cart.py", "w") as f:
            f.write("def total(items):\n    return sum(items)\n")
        git(root, "init", "-q", "-b", "main")
        # Out of git, and so out of every other scene's lists.
        with open(f"{root}/.git/info/exclude", "w") as f:
            f.write("runs/\n.env\n")
        git(root, "add", "-A")
        git(root, "commit", "-qm", "First")
        if ticked:
            os.makedirs(f"{root}/.cellix")
            with open(f"{root}/.cellix/worktrees.json", "w") as f:
                f.write('{"own_worktree": true, "agents": []}')
        return root

    box = [*LIST_AGENTS, ["until", "Each in its own worktree"], ["click", *ON("Each in its own worktree")],
           ["until", "☑"]]
    shoot("310-agent-worktree-box", [*box, ["wait", 0.4]], "cart.py", cwd=fresh(1, False), env=env)
    started = [*LIST_AGENTS, ["until", "☑"], ["click", *ON("Codex")], ["until", "tax rules"]]
    shoot("311-agent-worktree-tab", [*started, *LIST_AGENTS, ["until", "IDLE"], ["wait", 0.4]], "cart.py",
          cwd=fresh(2), env=env, size="150x44")
    # Review, the pane put away so its list has room: the agent's files under its name.
    review = [*started, *command("Toggle Side Pane"), *command("Git: Review Changes"),
              ["until", "Codex · agent/codex"]]
    shoot("312-agent-worktree-review", [*review, ["wait", 0.4]], "cart.py", cwd=fresh(3), env=env,
          size="150x44")
    branch = [*review, ["click", *ON("cart.py", 1, 0, -1)], ["until", "IN ITS WORKTREE"],
              ["until", "to read before merging"]]
    shoot("313-agent-worktree-branch", [*branch, ["wait", 0.4]], "cart.py", cwd=fresh(4), env=env,
          size="150x44")
    read = [*branch, ["click", *ON("tax.py", 1, 0, -1)], ["until", "Merge into main"]]
    shoot("314-agent-worktree-merge", [*read, ["move", *ON("Merge into main")], ["wait", 0.4]], "cart.py",
          cwd=fresh(5), env=env, size="150x44")
    shoot("315-agent-worktree-discard", [*read, ["click", *ON("Discard…")], ["until", "Discard Codex"],
                                         ["wait", 0.4]], "cart.py", cwd=fresh(6), env=env, size="150x44")
    # Merge, where the agent left a file too large for Review: named before it goes (#203).
    shoot("316-agent-worktree-merge-large", [*read, ["click", *ON("Merge into main")],
                                             ["until", "too large for Review"], ["wait", 0.4]], "cart.py",
          cwd=fresh(8), env={**env, "CELLIX_TOUR_LARGE": "1"}, size="150x44")
    # The worktree's count of what changed, in the light theme's blue.
    shoot("311-agent-worktree-tab-light", [*started, *LIST_AGENTS, ["until", "IDLE"], ["wait", 0.4]], "cart.py",
          cwd=fresh(7), env=env, size="150x44", background="eff1f5")


def bar_counts(scratch):
    """The bar's "An agent needs you", with none, one and three of this workspace's agents
    asking: each a stand-in that tells of its own tab by Cellix's real hook (#287). The one
    that doesn't ask has finished its turn, which the bar doesn't count."""
    tools = f"{scratch}/asks-bin"
    os.makedirs(tools, exist_ok=True)
    said = "printf '{\"session_id\":\"ask-%s\",\"cwd\":\"%s\"%s}' \"$$\" \"$PWD\""
    with open(f"{tools}/claude", "w") as f:
        f.write("#!/bin/sh\n"
                f"{said} '' | '{binary}' hook session-start > /dev/null 2>&1\n"
                "if [ -n \"$CELLIX_TOUR_ASKS\" ]; then\n"
                f"  {said} ',\"tool_name\":\"Bash\",\"tool_input\":{{\"command\":\"cargo publish\"}}' | "
                f"'{binary}' hook asks > /dev/null 2>&1 &\n"
                f"else {said} '' | '{binary}' hook stop > /dev/null 2>&1 & fi\n"
                "printf 'claude (stand-in)\\n'\nexec sleep 600\n")
    os.chmod(f"{tools}/claude", 0o755)
    one = [*command("Open Claude Code"), ["until", "stand-in"], ["wait", 1.5]]
    # Asking, the pane's first line says what, over the stand-in's own.
    ask = [*command("Open Claude Code"), ["until-painted", "is asking to run"], ["wait", 1.5]]
    # A press in the file, as what the pane's keys do stands in the bar's place till then.
    file = [["click", *ON("A bounded queue")], ["wait", 0.6]]
    path = {"PATH": f"{tools}:{os.environ['PATH']}"}
    asks = {**path, "CELLIX_TOUR_ASKS": "1"}
    for look, light in [("", {}), ("-light", {"background": "eff1f5"})]:
        shoot(f"148-state-bar-one-needs-you{look}", [*ask, *file, ["until", "An agent needs you (1)"]],
              CODE_FILE, env={**asks, "CELLIX_STATE": "on"}, size="150x44", **light)
        shoot(f"148-bar-none-needs-you{look}", [*one, *file], CODE_FILE, env=path, size="150x44", **light)
        shoot(f"148-bar-one-needs-you{look}", [*ask, *file, ["until-painted", "An agent needs you (1)"]],
              CODE_FILE, env=asks, size="150x44", **light)
        shoot(f"148-bar-three-need-you{look}", [*ask, *ask, *ask, *file, ["until-painted", "An agent needs you (3)"]],
              CODE_FILE, env=asks, size="150x44", **light)
    # A finished turn whose tab has closed since, beside another agent of its name: its button
    # says that it lists the agents, never that it goes to a tab (#365).
    # Its tab's own ×, after the file's, and Stop, as the agent in it still runs. The dialog
    # takes an answer once it has stood a moment.
    closed = [*one, *one, ["wait", 1.0], ["click", *ON("×", 0, 0, 1)], ["until", "Stop Claude Code?"],
              ["wait", 1.0], ["keys", "\t"], ["wait", 1.0], ["keys", "\r"], ["gone", "Stop Claude Code?"],
              ["wait", 0.6],
              *SHOW_NOTIFICATIONS, ["until", "finished its turn"], ["move", *ON("finished its turn")],
              ["wait", 0.5]]
    for look, how in [("", {}), ("-light", {"background": "eff1f5"}), ("-narrow", {"size": "100x40"})]:
        shoot(f"149-notifications-tab-closed{look}", closed, CODE_FILE, env=path, expect="Show Agents",
              **{"size": "150x44", **how})


def agent_clashes(scratch):
    """Two agents meeting on a port: a stand-in Claude Code serves on a real port, a stand-in
    Codex starts its dev server on the same one. Cellix's own look names both and the port on
    the bar, on each one's row in the Agents list, and in Notifications. With CELLIX_TOUR_FILES
    both write two files instead, which only their rows say, quietly (#287); with
    CELLIX_TOUR_LOG one file, a log in the project that git doesn't ignore."""
    import socket
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        port = s.getsockname()[1]
    fake = f"{scratch}/clash-bin"
    os.makedirs(fake, exist_ok=True)
    stand_ins = {
        "claude": ("", "server.py", f"import socket,time; s=socket.socket(); s.bind((\"127.0.0.1\",{port})); "
                   "s.listen(); time.sleep(300)", "Serving the shop"),
        "codex": ("--agent Codex ", f"dev.py --port {port}", "import time; time.sleep(300)", "Starting the dev server"),
    }
    for name, (agent, args, code, said) in stand_ins.items():
        with open(f"{fake}/{name}", "w") as f:
            f.write("#!/bin/sh\n"
                    "if [ -n \"$CELLIX_TOUR_LOG\" ]; then\n"
                    "  python3 -c 'import sys,time; f=open(sys.argv[1],\"a\"); time.sleep(300)' "
                    "\"$CELLIX_TOUR_LOG\" &\n"
                    "elif [ -n \"$CELLIX_TOUR_FILES\" ]; then\n"
                    "  python3 -c 'import sys,time; f=[open(p,\"a\") for p in sys.argv[1:]]; time.sleep(300)' "
                    "\"$CELLIX_TOUR_FILES/orders.sqlite\" \"$CELLIX_TOUR_FILES/stock.sqlite\" &\n"
                    f"else python3 -c '{code}' {args} & fi\n"
                    "printf '{\"session_id\":\"cl-%s\",\"cwd\":\"%s\"}' \"$$\" \"$PWD\" | "
                    f"'{binary}' hook {agent}session-start > /dev/null 2>&1\n"
                    f"printf '{said}\\n'\nwait\n")
        os.chmod(f"{fake}/{name}", 0o755)
    env = {"PATH": f"{fake}:{os.environ['PATH']}"}
    both = [*command("Open Claude Code"), ["until", "Serving the shop"],
            *command("Open Codex"), ["until", "Starting the dev server"], ["wait", 8]]
    shoot("316-agent-clash-bar", [*both, ["wait", 0.4]], CODE_FILE, env=env, size="150x44")
    shoot("317-agent-clash-row", [*both, *LIST_AGENTS, ["until", "which Claude Code holds"], ["wait", 0.4]], CODE_FILE,
          env=env, size="150x44")
    shoot("318-agent-clash-inbox", [*both, *SHOW_NOTIFICATIONS, ["until", "both want port"],
                                    ["wait", 0.4]], CODE_FILE, env=env, size="150x44")
    light = {"env": env, "size": "150x44", "background": "eff1f5"}
    shoot("317-agent-clash-row-light", [*both, *LIST_AGENTS, ["until", "which Claude Code holds"],
                                        ["wait", 0.4]], CODE_FILE, **light)
    shoot("318-agent-clash-inbox-light", [*both, *SHOW_NOTIFICATIONS, ["until", "both want port"],
                                          ["wait", 0.4]], CODE_FILE, **light)
    shared = f"{scratch}/clash-files"
    os.makedirs(shared, exist_ok=True)
    files = {**env, "CELLIX_TOUR_FILES": shared}
    # Painted: the row is whole for the person, while the cells under it lose its last letter.
    quiet = [*both, *LIST_AGENTS, ["until-painted", "and 1 more"], ["wait", 0.4]]
    shoot("319-agent-clash-files", quiet, CODE_FILE, env=files, size="150x44")
    shoot("319-agent-clash-files-light", quiet, CODE_FILE, **{**light, "env": files})
    for name, look in [("320-agent-clash-log", {}), ("320-agent-clash-log-light", {"background": "eff1f5"})]:
        root = f"{scratch}/{name}"
        if not os.environ.get("TOUR_LIST"):
            project(root)
        log = [*both, *LIST_AGENTS, ["until", "Writes claude.log, as"], ["wait", 0.4]]
        shoot(name, log, CODE_FILE, cwd=root, env={**env, "CELLIX_TOUR_LOG": f"{root}/claude.log"},
              size="150x44", **look)


def agents_roles(binary, scratch, code_file, note_file):
    """The Agents tab's HARNESS and ROLES: a harness to set up, the project's role, the
    person's (whose Gemini CLI isn't installed, so it's dimmed) and Cellix's own, each saying
    where it lives; a role's menu; New Role…'s question; and a project whose independent-review
    harness is approved. The agents are stand-ins on PATH that only sleep: nothing is pressed
    that would start one."""
    import pty
    tools = f"{scratch}/roles-bin"
    os.makedirs(tools, exist_ok=True)
    for program in ("claude", "codex"):
        with open(f"{tools}/{program}", "w") as f:
            f.write("#!/bin/sh\nexec sleep 300\n")
        os.chmod(f"{tools}/{program}", 0o755)
    env = {"PATH": f"{tools}:{os.environ['PATH']}"}
    ours = f"{ROOT}/.cellix/roles"
    theirs = f"{HOME}/.config/cellix/roles"
    def roles():
        os.makedirs(ours, exist_ok=True)
        os.makedirs(theirs, exist_ok=True)
        with open(f"{ours}/docs-keeper.md", "w") as f:
            f.write("---\nagent: codex\ndescription: keeps the docs true to the code\n---\nRead the docs.\n")
        with open(f"{theirs}/planner.md", "w") as f:
            f.write("---\nagent: gemini\ndescription: plans the work before it starts\n---\nPlan it.\n")
    listed = [*LIST_AGENTS, ["until", "ROLES"], ["until", "Docs keeper"], ["wait", 0.5]]
    for scene, extra in [("14-agents-roles", {}), ("14-agents-roles-light", {"background": "eff1f5"}),
                         ("14-agents-roles-cells", {"env": {**env, "CELLIX_TIER": "cells"}})]:
        roles()
        shoot(scene, listed, code_file, **{"env": env, **extra}, cellix=True, expect="Planner")
    # Narrow, the pane under the note: its list starts where it starts, and scrolls.
    roles()
    narrow = [*command("List Agents"), ["until", "HARNESS"], ["wait", 0.6]]
    shoot("14-agents-roles-narrow", narrow, note_file,
          size="64x40", env=env, cellix=True, expect="START")
    if CELLS:
        roles()
        shoot("14-agents-roles-narrow-scrolled", [*narrow, ["wheel", *ON("START"), 8]],
              note_file, size="64x40", env=env, cellix=True, expect="Docs keeper")
    roles()
    shoot("14-agents-role-menu", [*listed, ["right", *ON("Docs keeper")], ["until", "Delete…"], ["wait", 0.4]],
          code_file, env=env, cellix=True, expect="Docs keeper")
    roles()
    shoot("14-agents-new-role", [*listed, ["click", *ON("New Role")], ["until", "All My Projects"],
                                 ["move", *ON("This Project", 1)], ["wait", 0.4]],
          code_file, env=env, cellix=True, expect="NEW ROLE FOR")
    shutil.rmtree(theirs, ignore_errors=True)
    # A project whose independent-review harness is approved, Codex its lead.
    shipped = f"{scratch}/checkout"
    os.makedirs(shipped, exist_ok=True)
    with open(f"{shipped}/README.md", "w") as f:
        f.write("# Checkout\n\nTotals for the basket.\n")
    cli = [os.path.abspath(binary), "harness"]
    home = {**os.environ, "HOME": HOME}
    os.makedirs(f"{shipped}/.cellix", exist_ok=True)
    with open(f"{shipped}/.cellix/harness.json", "wb") as target:
        subprocess.run([*cli, "preview", "--objective", "Correct the checkout totals",
                        "--strategy", "independent-review", "--lead", "codex"],
                       cwd=shipped, env=home, stdout=target, check=True)
    # The preview it prints can fill the PTY's buffer: drained while it reads the answer.
    import threading
    master, slave = pty.openpty()
    def drain():
        try:
            while os.read(master, 8192):
                pass
        except OSError:
            pass
    reader = threading.Thread(target=drain, daemon=True)
    reader.start()
    try:
        os.write(master, b"approve\n")
        result = subprocess.run([*cli, "approve"], cwd=shipped, env=home, stdin=slave, stderr=slave,
                                stdout=subprocess.PIPE, timeout=15)
    finally:
        os.close(slave)
        reader.join()
        os.close(master)
    if result.returncode:
        raise RuntimeError("the tour's harness wasn't approved")
    for scene, size in [("14-agents-harness", "120x40"), ("14-agents-harness-narrow", "64x40")]:
        shoot(scene, [*LIST_AGENTS, ["until", "Lead + reviewer"], ["wait", 0.5]], "README.md", cwd=shipped,
              size=size, env=env, expect="Manage")


def review_pattern_scene(root, env, revision, brief):
    """Two assigned reviewers report the same gate on distinct pinned work."""
    exe = os.path.abspath(binary)

    def cli(*args):
        return subprocess.check_output([exe, *args], env=env, cwd=root, text=True, timeout=10)

    def review(actor, arguments):
        messages = [
            {"id": 1, "method": "initialize", "params": {"protocolVersion": "2025-11-25",
             "capabilities": {}, "clientInfo": {"name": "tour", "version": "1"}}},
            {"method": "notifications/initialized"},
            {"id": 2, "method": "tools/call", "params": {
             "name": "review_assignment", "arguments": arguments}},
        ]
        payload = "".join(json.dumps(dict(jsonrpc="2.0", **msg)) + "\n" for msg in messages)
        out = subprocess.check_output([exe, "mcp", "serve", "--workspace", root,
                                      "--allow-reviews", actor], cwd=root, env=env,
                                     text=True, input=payload, timeout=10)
        return json.loads(out.splitlines()[-1])["result"]["structuredContent"]

    subprocess.run(["git", "init", "-q", root], check=True)
    for name in ("subtotal", "refund"):
        filename = f"{name}-review.md"
        with open(os.path.join(root, filename), "w") as evidence:
            evidence.write("The invoice total differs from the ledger.\n")
        number = cli("todo", "add", f"Reconcile {name} rows", "--owner", "engineer").strip()
        task = json.loads(cli("harness", "pin", number, revision))["todo_id"]
        cli("todo", "set", number, "done")
        cli("harness", "review", "assign", name, task, name + "-qa", filename,
            "--gate", "Reconcile every invoice in the sample.")
        claim = review(name + "-qa", {"action": "claim", "key": name, "claim": "tour"})
        result = review(name + "-qa", {"action": "report", "key": name, "claim": "tour",
            "verdict": "changes_requested", "finding": "The invoice total differs from the ledger.",
            "evidence_sha256": claim["evidence"]["sha256"]})
        assert result["status"] == "reported"
    # The source label shares the heading row in the grid. Match the title up to
    # that label and the full count in the explanation underneath.
    shoot("257-compass-review-pattern", [*brief, ["until", "Repeated review"], ["until", "review receipts"],
                                          ["until", "2 separate"]],
          cwd=root, size="160x52", expect="tasks at the gate" if CELLS else "2 separate tasks")


SUMMARY_SCENES = ["258-compass-brief-science-facts", "259-compass-brief-summary",
                  "260-compass-brief-summary-narrow"]


def summary_brief_scenes(scratch, brief):
    """A science project as a catch-up leaves it: many runs in every state, a candidate,
    its reproduced baseline and the published row under one protocol, decisions noted with
    their kind already in their words, and a progress heading written as commit shorthand.
    First its Brief from the facts alone, then with the summary an agent submitted through
    `cellix compass brief synthesize`, wide and narrow."""
    project = f"{scratch}/recsys-study"
    shared = {"dataset": "Amazon Beauty", "evaluation_protocol": "Leave-one-out, full ranking"}
    runs = [("tiger-repro", "TIGER, reproduced", "reproduced_baseline", "done", 0.4105),
            ("tuned", "Tuned encoder", "candidate", "done", 0.4312)]
    runs += [(f"ablation-{n}", f"Ablation {n}", "ablation", "done", 0.39 + n / 1000) for n in range(7)]
    runs += [(f"deep-{n}", f"Deeper encoder {n}", "ablation", "failed", None) for n in range(3)]
    runs += [("seed-2", "Tuned encoder, seed 2", "candidate", "running", 0.42),
             ("seed-3", "Tuned encoder, seed 3", "candidate", "queued", None)]
    for folder, name, role, status, value in runs:
        os.makedirs(f"{project}/runs/{folder}")
        record = {**shared, "method": name, "role": role, "status": status,
                  "primary_metric": "recall@10", "metrics": {} if value is None else {"recall@10": value}}
        with open(f"{project}/runs/{folder}/results.json", "w") as f:
            json.dump(record, f)
    with open(f"{project}/runs/reference.json", "w") as f:
        json.dump([{**shared, "name": "TIGER", "source": "Rajput et al. 2023, Table 2",
                    "metrics": {"recall@10": 0.442}}], f)
    os.makedirs(f"{project}/docs")
    with open(f"{project}/docs/PROGRESS.md", "w") as f:
        f.write("# Progress\n\n## Docs(reviews): Codex C106f — (A) approve stock M-R (8 h); "
                "(B) two clean passes clear canary (2026-12-03)\n\nNotes.\n")
    # The plan an agent reads for the deadline, which the status cites.
    with open(f"{project}/docs/PLAN.md", "w") as f:
        f.write("# Plan\n\nPaper: RecSys 2027. Abstract due 14 January, paper due 21 January.\n\n"
                "Manuscript: results section drafted; related work and the ablations still to write.\n")
    env = {**os.environ, "HOME": HOME}
    env.pop("CELLIX_AGENT", None)
    exe = os.path.abspath(binary)
    subprocess.run(["git", "init", "-q", project], check=True)
    compass_home([project])
    for kind, words, why in [
            ("change", "plan changed: the paper no longer reads the full corpus",
             "Sampling kept training within the compute budget"),
            ("dropped", "Dropped: dropped deeper encoders",
             "They gave no consistent gain and cost twice the time"),
            ("decision", "Report results under the full-ranking protocol only",
             "Sampled metrics overstate gains on this dataset")]:
        subprocess.run([exe, "compass", "note", "--kind", kind, words, "--why", why],
                       cwd=project, env=env, check=True, stdout=subprocess.DEVNULL)
    only = os.environ.get("TOUR_ONLY")
    if not only or "258-compass-brief-science-facts" in only.split(","):
        compass_home([project])
        facts = [*brief, ["until", "Findings"]]
        if CELLS:
            facts += [["wheel", *ON("Findings"), 12]]
        shoot("258-compass-brief-science-facts", facts,
              cwd=project, size="160x50", expect="Candidate and comparisons")
    if only and not set(only.split(",")) & {"259-compass-brief-summary", "260-compass-brief-summary-narrow"}:
        return
    state = json.loads(subprocess.check_output([exe, "compass", "brief", "--json"], cwd=project, env=env))
    # A status, as an agent writes one now: the bottom line, then a section for each
    # deliverable, what blocks it and what's next, citing the plan it read for the deadline.
    point = lambda text, *evidence: {"text": text, "evidence": list(evidence)}
    status = {
        "version": 3, "revision": state["revision"],
        "bottom_line": point(
            "The tuned encoder beats the reproduced TIGER baseline, 0.4312 against 0.4105, but stays "
            "below the 0.442 TIGER reports, and no comparison is repeated across seeds yet. With the "
            "paper due on 21 January, the seeded repeats are what matters most now.",
            "comparison", "docs/PLAN.md"),
        "sections": [
            {"heading": "Paper (RecSys 2027)", "points": [
                point("The results section is drafted; related work and the ablations are still to write.",
                      "docs/PLAN.md"),
                point("The abstract is due on 14 January and the paper on 21 January.", "docs/PLAN.md")]},
            {"heading": "Experiments", "points": [
                point("Across 14 recorded runs, 9 completed, 3 failed and 2 are still running or queued.",
                      "counts"),
                point("Results are reported under the full-ranking protocol only, since sampled metrics "
                      "overstate gains here; deeper encoders were dropped after no consistent gain at twice "
                      "the time.", "decisions-and-trade-offs", "not-pursued")]},
            {"heading": "Blocking", "points": [
                point("The reproduction falls short of the published number, so part of the gap may sit in "
                      "preprocessing rather than in the method.", "comparison")]},
            {"heading": "Next", "points": [
                point("Finish the seeded repeats of the candidate and the baseline.",
                      "experiments", "candidate-and-comparisons"),
                point("Align the preprocessing with the published protocol and rerun the reproduction.",
                      "candidate-and-comparisons"),
                point("Update the manuscript's results once the comparison holds.", "docs/PLAN.md")]},
        ]}
    summary = json.dumps(status)
    subprocess.run([exe, "compass", "brief", "synthesize"], cwd=project, input=summary, text=True,
                   env={**env, "CELLIX_AGENT": "Claude Code"}, check=True, stdout=subprocess.DEVNULL)
    for name, size in [("259-compass-brief-summary", "160x50"), ("260-compass-brief-summary-narrow", "100x40")]:
        compass_home([project])
        shoot(name, [*brief, ["until", "By Claude Code"]],
              cwd=project, size=size, expect="By Claude Code")


def science_brief_scene(scratch, brief):
    """A synthetic publication study with a matched reference, baseline and candidate."""
    project = f"{scratch}/encoder-study"
    shared = {"dataset": "Catalog sample", "evaluation_protocol": "Held-out users v1"}
    for folder, name, role, value in [("baseline", "Frozen encoder", "reproduced_baseline", 0.41),
                                      ("candidate", "Tuned encoder", "candidate", 0.43)]:
        os.makedirs(f"{project}/runs/{folder}")
        with open(f"{project}/runs/{folder}/results.json", "w") as f:
            json.dump({**shared, "method": name, "role": role, "status": "done",
                       "primary_metric": "recall", "metrics": {"recall": value}}, f)
    with open(f"{project}/runs/reference.json", "w") as f:
        json.dump([{**shared, "name": "Reference encoder", "source": "Tour reference table",
                    "metrics": {"recall": 0.42}}], f)
    os.makedirs(f"{project}/paper")
    with open(f"{project}/paper/main.tex", "w") as f:
        f.write("\\begin{document}\n\\section{Results}\n% TODO: repeat across seeds\n\\end{document}\n")
    compass_home([project])
    shoot("236-compass-brief-science", [*brief, ["until", "Tuned encoder"]],
          cwd=project, size="160x50", background="eff1f5", expect="Reproduced baseline")
    for name, size, extra in [
            ("464-study-source", "160x49", {}),
            ("464-study-narrow", "88x46", {"CELLIX_TIER":"cells"}),
            ("464-study-state", "160x49", {"CELLIX_STATE":"on"})]:
        compass_home([project])
        steps = brief
        if extra.get("CELLIX_STATE"):
            steps = [["until", "◈"], ["wait", 1.0], ["click", *FOOT("◈", 0)],
                     ["until", "WHERE EACH ONE IS"], ["click", *ON("Research")], ["until", "Project brief"]]
        shoot(name, [*steps, ["until", "Next baseline"], ["click", *ON("Next baseline")],
                     ["until", "Tour reference table"], ["click", *ON("Check sources")],
                     ["until", "commit unknown"]], cwd=project, size=size, env=extra,
              expect="runs/reference.json")
    for name, state in [("464-study-preview","off"), ("464-study-state-preview","on")]:
        compass_home([project], track=False)
        shoot(name, [*command("Show Compass"), ["until", "It's research"],
              ["click", *ON("It's research")], ["click", *ON("Preview project brief")],
              ["until", "Next baseline"]], cwd=project, size="152x46", env={"CELLIX_STATE":state},
              expect="Read-only workspace preview")


MANY_RUNS_SCENES = ["232-compass-runs-many-light", "233-compass-runs-many-narrow",
                    "234-compass-runs-published-light", "241-compass-research-deep-row",
                    "242-compass-research-deep-cells"]


def many_runs_scenes(scratch, side):
    """Pick a measured run after a long catalog of reference results in both layouts."""
    project = f"{scratch}/retrieval-study"
    runs = f"{project}/runs"
    os.makedirs(runs)
    reference = []
    for model in ["Two-tower baseline", "Item encoder", "Late-interaction retriever",
                  "Quantized index", "Sequential recommender", "Hybrid ranker", "Text reranker"]:
        for split in ["held-out users", "cold-start items", "rolling window", "full catalog"]:
            reference.append({"name": f"{model} with stratified evaluation on {split}",
                              "source": "Tour reference fixture",
                              "metrics": {"Recall@10": round(0.5 + len(reference) / 100, 2)}})
    with open(f"{runs}/reference.json", "w") as f:
        json.dump(reference, f)
    measured = [
        ("Baseline", 0.875), ("Filtered", 0.75), ("Contrastive", 0.625),
        ("Retuned", 0.5), ("Holdout", 0.375), ("Calibrated", 0.25),
    ]
    for i, (name, loss) in enumerate(measured):
        folder = f"{runs}/{i:02d}"
        os.makedirs(folder)
        with open(f"{folder}/results.json", "w") as f:
            json.dump({"method": f"{name} retrieval on held-out catalog items", "status": "done",
                       "metrics": {"loss": loss}}, f)
        with open(f"{folder}/history.jsonl", "w") as f:
            for step, value in [(0, 1.5), (24, loss + 0.125), (48, loss)]:
                f.write(json.dumps({"step": step, "metrics": {"loss": value}}) + "\n")
    # Tab reaches the last measured run. Clicking the previous row must replace its
    # chart without another scroll: only that run has loss 0.375 at step 48.
    opened = [*side, ["click", *ON("Runs")], ["until", "Step 48 · loss 0.875"]]
    select = [*opened, *[["keys", "\t"]] * 5, ["until", "Step 48 · loss 0.25"],
              ["click", *ON("Holdout")], ["until", "Step 48 · loss 0.375"]]
    for name, size, background in [(MANY_RUNS_SCENES[0], "170x44", "eff1f5"),
                                   (MANY_RUNS_SCENES[1], "100x40", DARK)]:
        compass_home([project])
        shoot(name, select, cwd=project, size=size, background=background,
              expect="Step 48 · loss 0.375")
    # Page back to the published records and select the first baseline by its visible
    # prefix. The detail recovers the long title and provides the value's source.
    compass_home([project])
    shoot(MANY_RUNS_SCENES[2],
          [*opened, ["click", *ON("Previous")], ["until", "3–18 of 34"],
           ["click", *ON("Previous")], ["until", "1–16 of 34"], ["click", *ON("Two-tower")],
           ["until", "Tour reference fixture"], ["until", "Recall@10 0.5"],
           ["until", "evaluation on held-out users"]],
          cwd=project, size="170x44", background="eff1f5",
          expect="Pick a run to chart its history.")

    # The table keeps its own column labels through a deep scroll and an expanded row.
    # The cell tier moves fewer rows a notch, so it takes more of them.
    def detail(notches):
        return [*side, ["click", *ON("Research")], ["until", "FROM THE PAPERS"],
                ["wheel", *ON("Scoreboard"), notches], ["until", "Hybrid ranker"],
                ["click", *ON("Hybrid ranker")], ["until", "Open reference.json"],
                ["until", "Where from"]]
    for name, background, tier, notches in [
            (MANY_RUNS_SCENES[3], "eff1f5", {}, 30 if CELLS else 9),
            (MANY_RUNS_SCENES[4], DARK, {"CELLIX_TIER": "cells"}, 30)]:
        compass_home([project])
        shoot(name, detail(notches), cwd=project, size="140x35", background=background,
              env=tier, expect="Tour reference fixture")


MANY_SCENES = ["216-compass-decisions-many", "217-compass-decisions-many-wide",
               "218-compass-map-short", "219-compass-side-notes-only", "220-compass-all-short"]


def many_scenes(scratch, tracked, side):
    """Maven, a project with no commits whose catch-up left 21 decisions and changes, as the
    report on 0.25.3 had it: in a short window, Decisions scrolled to its foot and its last row
    pressed, its detail opened under the row and scrolled into view, narrow and wide (beside
    the list there, kept beside the rows in view); its map in a short window, the detail cut at
    the sheet's foot; the sidebar saying what waits; and All projects in a short window."""
    maven = f"{scratch}/maven"
    os.makedirs(f"{maven}/.cellix")
    git(maven, "init", "-q", "-b", "main")
    now = int(time.time())
    day = 86_400
    run = "m5d2c7a1"
    lines = [{"kind": "catch_up", "at": (now - 3600) * 1000, "id": run, "by": "Claude Code"}]
    found = [
        ("decision", "Members will sign in through each brand's own Ory instance, not one shared login",
         "Each brand keeps its own customers and its own terms"),
        ("decision", "Orders are kept in one database for every brand",
         "Reports across brands were the first thing finance asked for"),
        ("change", "Gift cards wait until after the first brand launches",
         "No brand asked for them before launch"),
        ("reversed", "Brands set their own shipping rates again",
         "One rate for all lost money on the heavy catalogues"),
        ("decision", "Prices are shown with tax in every country",
         "Two brands had complaints about prices that grew at the till"),
        ("change", "The mobile app comes after the shop works on phones",
         "Most orders come from a phone's browser already"),
        ("decision", "Search runs on the shop's own index rather than a hosted one",
         "The hosted one's price grew with every brand"),
    ]
    lines += [{"kind": kind, "at": (now - (60 - n * 2) * day) * 1000, "id": f"m{n:02d}c4e9b1",
               "title": title, "why": why, "by": "Claude Code", "catch_up": run}
              for n, (kind, title, why) in enumerate(found * 3)]
    lines.append({"kind": "catch_up_end", "at": (now - 600) * 1000, "id": run, "title": "finished"})
    with open(f"{maven}/.cellix/compass.jsonl", "w") as f:
        f.write("".join(json.dumps(line) + "\n" for line in lines))
    every = [*tracked, maven]
    # Its oldest row, the last in the list: the decision the report pressed.
    decisions = [*side, ["click", *ON("Decisions")], ["until", "NOT CONFIRMED"], ["wait", 0.4],
                 ["wheel", *ON("NOT CONFIRMED"), 30], ["wait", 0.4],
                 ["click", *ON("members will sign in", 1, 0, -1)], ["until", "Not on the record"],
                 ["wait", 0.6]]
    compass_home(every)
    shoot("216-compass-decisions-many", decisions, cwd=maven, size="110x34",
          expect="Not on the record")
    compass_home(every)
    shoot("217-compass-decisions-many-wide", decisions, cwd=maven, size="170x24",
          expect="Not on the record")
    compass_home(every)
    shoot("218-compass-map-short", [*side, ["click", *ON("Map")], ["until", "Press a mark"],
                                    ["wait", 0.6]],
          cwd=maven, size="110x34", expect="Press a mark")
    compass_home(every)
    shoot("219-compass-side-notes-only", side, cwd=maven, size="110x34", expect="THIS PROJECT")
    compass_home(every)
    shoot("220-compass-all-short", [["until", "◈"], ["wait", 1.0], ["click", *FOOT("◈", 0)],
                                    ["until", "WHERE EACH ONE IS"], ["wait", 0.6]],
          cwd=maven, size="110x30", expect="WHERE EACH ONE IS")


def catch_up_scenes(scratch, tracked, side):
    """Catching a project up on its history: atlas offered a catch-up in the sidebar; started
    from its card, with Claude Code a stand-in on PATH that says so and waits, the card while
    it runs beside its tab; and harbor after a catch-up that left six notes, reviewed in
    Decisions, with Record all asking. What a scene writes in a project's log is taken out
    after. The work goes in as the start's own argument now, so no scene shows the card
    waiting to give it."""
    atlas, harbor, _ = tracked
    compass_home(tracked)
    shoot("211-compass-catch-up-offer", side, cwd=atlas, size="120x44",
          expect="Catch up on this")

    tools = f"{scratch}/catch-up-bin"
    os.makedirs(tools, exist_ok=True)
    with open(f"{tools}/claude", "w") as f:
        f.write("#!/bin/sh\nprintf 'Claude Code (stand-in)\\n'\nexec sleep 600\n")
    os.chmod(f"{tools}/claude", 0o755)
    log = f"{atlas}/.cellix/compass.jsonl"
    with open(log) as f:
        kept = f.read()
    running = [*side, ["until", "Not now"], ["click", *ON("Not now", -6)],
               ["until", "Go to Claude Code"], ["until", "stand-in"], ["wait", 0.8]]
    # Each scene gets its own host and cache, cleaned up by shoot.
    for name, steps, expect, route in [
        ("212-compass-catch-up-running", running, "Go to Claude Code", {}),
        ("212-compass-state-stop",
         [*running, ["click", *ON("Stop catching up")], ["until", "Stop Claude Code?"], ["wait", 0.4]],
         "Stop Claude Code?", {"CELLIX_STATE": "on"}),
    ]:
        compass_home(tracked)
        try:
            shoot(name, steps, cwd=atlas, size="160x44", expect=expect,
                  env={**route, "PATH": f"{tools}:{os.environ['PATH']}"})
        finally:
            with open(log, "w") as f:
                f.write(kept)

    # Harbor, after a catch-up that finished yesterday and left six notes, oldest first.
    now = int(time.time())
    day = 86_400
    run = "k3c8d1e2"
    lines = [{"kind": "catch_up", "at": (now - day - 3600) * 1000, "id": run, "by": "Claude Code"}]
    found = [
        ("decision", "Bookings are kept in the calendar people already use",
         "A second calendar went stale within a week in the pilot", 58, "README.md:12"),
        ("dropped", "Dropped text-message reminders",
         "Each message cost more than the booking earned", 46, "9e1c0a4"),
        ("change", "Reminders go the day before, not the hour before",
         "An hour's notice was too late to find cover", 39, "4b7f2d9"),
        ("reversed", "Cancelling is open to everyone again",
         "Asking for a reason put people off booking at all", 31, "c2a8e51"),
        ("paused", "Paused paying online",
         "The card provider's fees outweighed the no-shows it saved", 24, "docs/NOTES.md:40"),
        ("added", "Moving a booking to another day",
         "Half the cancellations were people who wanted another day", 21, "77d0b3f"),
    ]
    for n, (kind, title, why, days_ago, source) in enumerate(found):
        lines.append({"kind": kind, "at": (now - days_ago * day) * 1000, "id": f"h{n}a7c9e2f",
                      "title": title, "why": why, "by": "Claude Code", "from": source,
                      "catch_up": run})
    lines.append({"kind": "catch_up_end", "at": (now - day) * 1000, "id": run, "title": "finished"})
    os.makedirs(f"{harbor}/.cellix", exist_ok=True)
    hlog = f"{harbor}/.cellix/compass.jsonl"
    with open(hlog, "w") as f:
        f.write("".join(json.dumps(line) + "\n" for line in lines))
    review = [*side, ["until", "Review them"], ["click", *ON("Review them")],
              ["until", "FROM THE CATCH-UP"], ["wait", 0.6]]
    compass_home(tracked)
    shoot("213-compass-catch-up-review", review, cwd=harbor, size="170x48",
          expect="FROM THE CATCH-UP")
    compass_home(tracked)
    shoot("214-compass-catch-up-record-all",
          [*review, ["click", *ON("Record all 6")], ["until", "Yes, record all"], ["wait", 0.4]],
          cwd=harbor, size="170x48", expect="Yes, record all")
    os.remove(hlog)


with scene_home.tour_root(binary) as made:
    package_cache = Path.home() / "Library/Caches"
    HOME = scene_home.private_home(made)
    # Which commit the binary is, as far as git can say: the pictures are of that.
    COMMIT = subprocess.run(["git", "-C", here, "describe", "--always", "--dirty"], capture_output=True,
                            text=True).stdout.strip()
    # The projects are in a stand-in home's dev folder, so a path on screen is ~/dev/queue and
    # never the machine's own temporary folders: the resolved path, as Cellix resolves it.
    scratch = f"{HOME}/dev"
    ROOT = f"{scratch}/queue"
    os.makedirs(scratch)
    project(ROOT)
    CODE_FILE, PAGE_FILE = "src/queue.rs", "README.md"
    NOTE_FILE, PAPER_FILE = "docs/attention.md", "docs/main.tex"
    os.makedirs(f"{ROOT}/docs", exist_ok=True)
    TABLES_TEX_FILE, TABLES_MD_FILE = "docs/tables.tex", "docs/tables.md"
    for name, text in [(NOTE_FILE, NOTE), (PAPER_FILE, PAPER), (TABLES_TEX_FILE, TABLES_TEX),
                       (TABLES_MD_FILE, TABLES_MD)]:
        with open(f"{ROOT}/{name}", "w") as f:
            f.write(text)
    with open(f"{ROOT}/docs/refs.bib", "w") as f:
        f.write("@book{knuth84,\n  title={The TeXbook},\n}\n")
    # Where the terminal's output and the Problems tab are, at 150x44 and 170x44.
    OUTPUT_FROM, OUTPUT_TO, OUTPUT_ASK = (96, 7), (126, 10), (144, 6)
    if CELLS:
        OUTPUT_FROM = ON("thread panicked", 0, 0, -1)
        OUTPUT_TO = ON("right: Err(Full)", 15, 0, -1)
        OUTPUT_ASK = ON("Ask", 1, 0, -1)
    PROBLEM_COUNT, PROBLEM_ROW = FOOT("⊗", 0), (150, 3)
    # Settings, on the bar at the foot after the bell, found by the gear the screen's text has
    # there; and the button that hides the sidebar, at the end of the views' row over a sidebar
    # 29 columns wide.
    GEAR = FOOT(SETTINGS_MARK, 0)
    HIDE_SIDEBAR = FOOT("◧", 0) if CELLS else (26, 0)
    settings = [["click", *GEAR], ["until", "Changes apply"]]

    server_notices(scratch)
    two_clients(scratch)
    workspaces(scratch)
    code_intelligence(scratch)
    install_card(scratch)
    transcripts(scratch)
    agent_tabs(scratch)
    acp_scenes(scratch)
    stop_and_resume(scratch)
    handoff_scenes(scratch)
    moves_scenes(scratch)
    side_pane_left(scratch)
    agent_names(scratch)
    agent_in_terminal(scratch)
    agents_in_terminals(scratch)
    prompt_keys(scratch)
    hero_scene(scratch)
    agents_by_urgency(scratch)
    waits(scratch)
    task_scenes(scratch)
    undo_left_scenes(scratch)
    team_scenes(scratch)
    lead_scenes(scratch)
    reviewer_scenes(scratch)
    waiting_change_scenes(scratch)
    review_release_scenes(scratch)
    usage_scene(scratch)
    ask_scenes(scratch)
    remote_scenes(scratch)
    shoot("01-welcome", [])
    shoot("02-code", [], CODE_FILE)
    # Large sources use the same visible rows on cells and pixels. Give them
    # their own project so the files don't change other scenes' explorers.
    big = Path(scratch) / "generated"
    big.mkdir(exist_ok=True)
    (big / "queue.rs").write_text((Path(ROOT) / CODE_FILE).read_text() + "\n// Generated entry\n" * 150000)
    (big / "data.json").write_text('{"warehouse":"north","items":[' + '1,' * 1100000 + '2]}')
    shoot("02-code-large", [["until", "VecDeque"], ["gone", "Loading"], ["wait", 0.6]],
          "queue.rs", cwd=str(big), expect="VecDeque", size="150x44")
    shoot("02-code-minified", [["until", "warehouse"], ["gone", "Loading"]],
          "data.json", cwd=str(big), expect="warehouse", env={"CELLIX_TIER": "cells"})
    # A file's tab says which key shows it (Ctrl+1 to 8, Ctrl+9 the last), where the pointer rests;
    # the tip is painted, not in the cells, so the scene waits on the tabs and the picture shows it.
    shoot("255-tab-key-hover",
          [["until", "data.jso"], ["move", *ON("queue.rs", 2)], ["wait", 0.8]],
          "queue.rs", "data.json", cwd=str(big), expect="data.jso")
    # Code zoomed, in its own tab: Ctrl+= is 110%, as large as Airy rows hold code's letters;
    # then with Find's marks over the zoomed letters, smaller, and on cells, where the
    # terminal's own zoom is the one, which a press says.
    zoom_in = ["keys", "\x1b[61;5u"]
    code_zoom = [["until", "VecDeque"], zoom_in, ["until", "own zoom" if CELLS else "Zoom 110%"], ["wait", 0.8]]
    shoot("02-code-zoom", code_zoom, CODE_FILE)
    shoot("02-code-zoom-light", code_zoom, CODE_FILE, background="eff1f5")
    shoot("02-code-zoom-find", [*code_zoom, ["keys", CTRL("f")], ["keys", "item"], ["until", "1 of"],
                                ["wait", 0.5]], CODE_FILE)
    smaller = [["until", "VecDeque"], *command("View: Zoom Out"), *command("View: Zoom Out"),
               ["until", "own zoom" if CELLS else "Zoom 80%"], ["wait", 0.8]]
    if CELLS:
        smaller = [["until", "VecDeque"], ["keys", "\x1b[45;5u"], ["until", "own zoom"]]
    shoot("02-code-zoom-out", smaller, CODE_FILE)
    shoot("02-code-zoom-cells", [["until", "VecDeque"], zoom_in, ["until", "own zoom"]], CODE_FILE,
          env={"CELLIX_TIER": "cells"})
    # The dark theme on a terminal whose background isn't herdr's: the frame is that
    # background and the sheets keep their step from it.
    shoot("02-code-other-terminal", [], CODE_FILE, background="282c34")

    # More tabs than the strip holds: the wheel over it moves it a tab a notch, the counts at
    # its ends following, and the tab in front stays in front.
    many = ["README.md", "docs/PLAN.md", "Cargo.toml", CODE_FILE]
    shoot("m4-tabs-strip", [["until", "‹"], ["wait", 0.4]], *many, size="84x40")
    shoot("m4-tabs-wheel", [["until", "‹"], ["wheel", 45, 0, -1 if CELLS else -3], ["wait", 0.6]], *many, size="84x40")
    shoot("03-page", [], PAGE_FILE)
    shoot("04-menu-page", [["right", 60, 12]], PAGE_FILE)
    shoot("05-menu-code", [["right", 60, 12]], CODE_FILE)
    shoot("06-menu-explorer", [["right", 12, 2]])
    # More than one row chosen in the Explorer, as in VS Code: Ctrl with a press adds a row
    # (docs and README.md apart, so two shapes), Shift with a press takes the rows from the
    # one pressed last (one shape of three). A right click in the selection acts on all of it,
    # and Delete asks once, saying how many; the scene stops at the question, since the
    # project is every scene's.
    tree_ctrl = [["click", *ON("Cargo.toml")], ["ctrl", *ON("docs")], ["ctrl", *ON("README.md")],
                 ["move", 90, 30], ["wait", 0.5]]
    tree_shift = [["click", *ON(".gitignore")], ["shift", *ON("README.md")], ["move", 90, 30],
                  ["wait", 0.5]]
    shoot("286-tree-select-ctrl", tree_ctrl, CODE_FILE)
    shoot("287-tree-select-shift", tree_shift, CODE_FILE)
    shoot("288-tree-select-menu", [*tree_shift, ["right", *ON("Cargo.toml")], ["until", "Paste Files"],
                                   ["wait", 0.3]], CODE_FILE)
    shoot("289-tree-select-delete", [*tree_shift, ["right", *ON("Cargo.toml")], ["until", "Paste Files"],
                                     ["click", *ON("Delete")], ["wait", 0.4]], CODE_FILE, expect="Delete 3 items?")
    shoot("290-tree-select-cells", tree_ctrl, CODE_FILE, env={"CELLIX_TIER": "cells"})
    shoot("291-tree-select-light", tree_ctrl, CODE_FILE, background="eff1f5")
    shoot("07-menu-tab", [["wait", 1.0], ["right", 36, 0], ["wait", 0.3]], CODE_FILE)
    shoot("08-open-file", [["keys", CTRL("p")]], CODE_FILE)
    # A path as a chat or a compiler writes it: the file, and the line it will open at.
    shoot("08-open-file-path", [["keys", CTRL("p")], ["until", "Search files"], ["keys", "src/queue.rs:12"]], PAGE_FILE)
    # Shift+Option+Left in the palette's own field: what's selected is drawn as in the file.
    shoot("08-open-file-select", [["keys", CTRL("p")], ["until", "Search files"], ["keys", "src/queue"],
                                  ["keys", "\\e[1;4D"], ["wait", 0.4]], PAGE_FILE)
    # After another file has been in front, the ones last looked at lead the list.
    again = [["keys", CTRL("p")], ["until", "Search files"], ["keys", "readme"], ["until", "README.md"],
             ["keys", "\r"], ["wait", 0.6], ["keys", CTRL("p")], ["wait", 0.4]]
    shoot("08-open-file-recent", again, CODE_FILE)
    quick = [["keys", CTRL("p")], ["until", "Search files"]]
    shoot("08-open-file-light", [*quick, ["wait", 0.4]], CODE_FILE, background="eff1f5")
    for name, steps, extra in [
        ("08-state-open-file", quick, {}),
        ("08-state-open-path", [*quick, ["keys", "src/queue.rs:12"], ["until", "line 12"]], {"background": "eff1f5"}),
        ("08-state-open-command", [*quick, ["keys", ">sidebar"], ["until", "Toggle Sidebar"]], {"size": "78x27"}),
        ("08-state-open-from-search", [*command("Find in Project", F1), ["until", "SEARCH"], *quick], {"size": "100x30"}),
        ("08-state-open-recent", [*again, ["until", "RECENTLY OPENED"]], {}),
    ]:
        shoot(name, [*steps, ["wait", 0.4]], CODE_FILE, env={"CELLIX_STATE": "on"}, **extra)
    shoot("09-commands", [["keys", F1], ["until", PALETTE_UP], ["keys", "op"]], CODE_FILE)
    # A command run from the palette leads it the next time.
    ran = [["keys", F1], ["until", PALETTE_UP], ["keys", "word wrap"], ["until", "Toggle Word Wrap"],
           ["keys", "\r"], ["wait", 0.5], ["keys", F1], ["wait", 0.4]]
    shoot("09-commands-recent", ran, CODE_FILE)
    # Past the twelfth row, the list follows the pick and a thumb says where it is.
    shoot("09-commands-scrolled", [["keys", F1], ["until", PALETTE_UP], *[["keys", "\x1b[6~"]] * 16, ["wait", 0.4]],
          CODE_FILE)
    # The same palette in a window drawn from the workspace's state (#115): its commands are
    # those that edit the file in front, and the window's own.
    on_state = [["keys", F1], ["until", PALETTE_UP], ["keys", "line"], ["until", "Duplicate Line"],
                ["wait", 0.4]]
    shoot("09-commands-state", on_state, CODE_FILE, env={"CELLIX_STATE": "on"})
    shoot("09-commands-state-light", on_state, CODE_FILE, background="eff1f5", env={"CELLIX_STATE": "on"})
    shoot("09-commands-state-cells", on_state, CODE_FILE, env={"CELLIX_STATE": "on", "CELLIX_TIER": "cells"})
    shoot("10-branches", [["wait", 1.5], ["click", *FOOT("⎇", 2)], ["wait", 0.5]], CODE_FILE)
    # Once the file is read: a Ctrl+F while it said "Reading…" opened no bar.
    shoot("11-find", [["until", "VecDeque"], ["wait", 0.3], ["keys", CTRL("f")], ["keys", "item"],
                      ["until", "1 of"]], CODE_FILE)
    # The file scrolls under Find's bar, which keeps its words, its count and its marks: in
    # 0.25.1 the bar took the wheel and nothing moved. A short window, so the file overflows.
    shoot("11-find-scrolled", [["until", "VecDeque"], ["wait", 0.3], ["keys", CTRL("f")], ["keys", "item"],
                               ["until", "1 of"], ["wheel", 60, 12, 3], ["wait", 0.5]], CODE_FILE,
          size="120x24")
    # Shift+Home in Find's box selects what's typed, as in the file.
    shoot("11-find-select", [["until", "VecDeque"], ["wait", 0.3], ["keys", CTRL("f")], ["keys", "item"],
                             ["until", "1 of"], ["keys", "\\e[1;2H"], ["wait", 0.4]], CODE_FILE)
    # A drag across what's typed in Find's box selects it, as in the file.
    shoot("11-find-drag", [["until", "VecDeque"], ["wait", 0.3], ["keys", CTRL("f")], ["keys", "push_back(item)"],
                           ["until", "1 of"], ["drag", *ON("push_back", 2), *ON("push_back", 12)],
                           ["wait", 0.4]], CODE_FILE)
    shoot("11-find-select-light", [["until", "VecDeque"], ["wait", 0.3], ["keys", CTRL("f")], ["keys", "item"],
                                   ["until", "1 of"], ["keys", "\\e[1;2H"], ["wait", 0.4]], CODE_FILE,
          background="eff1f5")
    shoot("12-search", [["click", *SEARCH]], CODE_FILE)
    replacing = [["keys", CTRL("r")], ["keys", "item"], ["keys", "\t"], ["keys", "entry"]]
    shoot("11-replace", replacing, CODE_FILE)
    shoot("12-search-switches", [["click", *SEARCH], ["keys", "item"], ["keys", "\x1bw"], ["wait", 0.6]], CODE_FILE)
    shoot("13-review", [["keys", "\u0007"], ["wait", 1.2]], CODE_FILE)
    AGENTS_ICON = ON("AI", 0) if CELLS else ON("◎", 0)
    QUIT = FOOT("Quit", 3)
    strip = FOOT("◬", 0) if CELLS else ON("◍", 0)
    shoot("13-strip-hover", [["wait", 0.8], ["move", *strip], ["wait", 0.4]], CODE_FILE)
    shoot("13-agents-click", [["wait", 1.5], ["click", *AGENTS_ICON], ["wait", 1.5]], CODE_FILE)
    # Quit is at the far end of the bar at the foot, named on the row over it.
    shoot("13-quit-hover", [["wait", 6], ["move", *QUIT], ["wait", 1.2]], CODE_FILE)
    # Settings, between the bell and Quit, named on the row over the bar; and in a narrow
    # window, where the bar gives way round it.
    shoot("13-settings-hover", [["wait", 1.5], ["move", *GEAR], ["wait", 0.8]], CODE_FILE)
    shoot("13-settings-hover-narrow", [["wait", 1.5], ["move", *GEAR], ["wait", 0.8]], CODE_FILE,
          size="64x30")
    shoot("13-quit-beside-pane", [["wait", 6], ["click", *AGENTS_ICON], ["wait", 3.5], ["move", *QUIT], ["wait", 1.2]], CODE_FILE)
    git_tab = [["click", *REVIEW], ["wait", 0.8]]
    shoot("13-source-hover", [*git_tab, ["move", *ON("PLAN.md")], ["wait", 0.3]], CODE_FILE)
    shoot("13-source-diff", [*git_tab, ["click", *ON("PLAN.md")], ["wait", 1.2]], CODE_FILE)
    shoot("13-source-staged", [*git_tab, ["move", *ON("PLAN.md")], ["wait", 0.4], ["click", *ON("+", 0)],
                               ["wait", 0.8], ["move", *ON("STAGED CHANGES", 2, 1)]], CODE_FILE)
    shoot("13-stacked-pane", [*LIST_AGENTS, ["until", "VecDeque"], ["wait", 0.6]],
          CODE_FILE, size="72x44")
    shoot("13-source-control", [["click", *REVIEW], ["wait", 0.8]], CODE_FILE)
    shoot("13-source-control-light", [["click", *REVIEW], ["wait", 0.8]], CODE_FILE, background="eff1f5")
    # The branch on Source Control's heading as on the Explorer's (to-do 155): the mark, the
    # name and the chevron after the title, narrow and wide, pointed at, and pressed. Pointed
    # at by its mark, the second "⎇" on the screen after the activity bar's: the cells say
    # only "ma" there, and "main" found the Changes list's main.tex.
    shoot("13-source-control-narrow", [["click", *REVIEW], ["wait", 0.8]], CODE_FILE, size="80x40")
    shoot("13-source-control-narrow-light", [["click", *REVIEW], ["wait", 0.8]], CODE_FILE,
          size="80x40", background="eff1f5")
    shoot("13-source-control-wide", [["click", *REVIEW], ["wait", 0.8]], CODE_FILE, size="170x44")
    shoot("13-source-branch-hover", [["click", *REVIEW], ["wait", 0.8], ["move", *BRANCH_ON_HEADING],
                                     ["wait", 0.4]], CODE_FILE)
    shoot("13-source-branches", [["click", *REVIEW], ["wait", 0.8], ["click", *BRANCH_ON_HEADING],
                                 ["until", "Switch branch"], ["wait", 0.4]], CODE_FILE)
    # A line changed and not saved: what changed is blue in the gutter, the tree and the tab.
    for scene, extra in [("320-changed-marks", {}), ("320-changed-marks-light", {"background": "eff1f5"})]:
        shoot(scene, [["until", "VecDeque"], ["keys", "// "], ["wait", 1.2]], CODE_FILE, **extra)
    shoot("13-source-message", [["click", *REVIEW], ["wait", 0.8], ["click", *ON("Message")],
                                ["keys", "Say what changed and why"], ["move", *ON("Commit")], ["wait", 0.3]], CODE_FILE)
    # Shift+Option+Left twice in the commit message.
    shoot("13-source-message-select", [["click", *REVIEW], ["wait", 0.8], ["click", *ON("Message")],
                                       ["keys", "Say what changed and why"], ["keys", "\\e[1;4D"],
                                       ["keys", "\\e[1;4D"], ["wait", 0.4]], CODE_FILE)
    # The Agents list with an agent in it: one in a tab of its own, as the list has only those.
    # A stand-in for Claude Code that names itself and gives its hook its session from inside
    # its tab as it starts, as the plugin does, and waits.
    agents_bin = f"{scratch}/agents-bin"
    os.makedirs(agents_bin, exist_ok=True)
    said = json.dumps({"session_id": "s-one", "cwd": ROOT})
    with open(f"{agents_bin}/claude", "w") as f:
        f.write("#!/bin/sh\nprintf '\\033]0;pricing page\\007'\n"
                f"printf '%s' '{said}' | '{binary}' hook session-start >/dev/null\nexec sleep 300\n")
    os.chmod(f"{agents_bin}/claude", 0o755)
    shoot("14-agents", [*command("Open Claude Code", F1), ["until", "pricing"], ["wait", 0.4],
                        *LIST_AGENTS, ["until", "IDLE"], ["wait", 0.5]], CODE_FILE,
          env={"PATH": f"{agents_bin}:{os.environ['PATH']}"})
    # An agent's row names it by what other agents reach it by, then its title, quieter; a right
    # click offers what can be done to it, Stop asks first, and the same over the pane filling
    # the window, where peek and every card stand too (#199).
    agents_env = {"PATH": f"{agents_bin}:{os.environ['PATH']}"}
    named = [*command("Open Claude Code", F1), ["until", "pricing"], ["wait", 0.4],
             *LIST_AGENTS, ["until", "claude-1"], ["wait", 0.5]]
    shoot("199-agents-named", named, CODE_FILE, env=agents_env)
    shoot("199-agents-named-light", named, CODE_FILE, env=agents_env, background="eff1f5")
    shoot("199-agents-named-narrow", named, CODE_FILE, env=agents_env, size="80x40")
    shoot("199-agents-named-wide", named, CODE_FILE, env=agents_env, size="170x44")
    menu = [*named, ["right", *ON("claude-1")], ["until", "Send to Background"], ["wait", 0.4]]
    shoot("199-agents-row-menu", menu, CODE_FILE, env=agents_env)
    shoot("199-agents-stop-asks", [*menu, ["click", *ON("Stop…")], ["until", "Stop claude-1?"],
                                   ["wait", 0.4]], CODE_FILE, env=agents_env)
    full = [*named, *command("View: Toggle Maximized Side Pane"), ["wait", 1.0],
            ["wait", 0.6], ["move", 80, 20]]
    shoot("199-agents-maximized", full, CODE_FILE, env=agents_env)
    shoot("199-agents-maximized-menu", [*full, ["right", *ON("claude-1")],
                                        ["until", "Send to Background"], ["wait", 0.4]],
          CODE_FILE, env=agents_env)
    shoot("199-agents-maximized-light", full, CODE_FILE, env=agents_env, background="eff1f5")
    # Over words set to the right, a menu, a dialog and the palette: what's under each is
    # cleared from where those words end, and none of them shows through (#199's peek had the
    # Worktrees row's "7 changed" over its card). The menu from the row's end, so it stands
    # over the column of words at the list's right; the dialog and the palette in a window as
    # narrow as they are, over the whole list.
    shoot("199-over-right-menu", [*named, ["right", *ON("<1m")], ["until", "Send to Background"],
                                  ["wait", 0.4]], CODE_FILE, env=agents_env)
    shoot("199-over-right-dialog", [*full, ["right", *ON("claude-1")], ["until", "Stop…"],
                                    ["click", *ON("Stop…")], ["until", "Stop claude-1?"],
                                    ["wait", 0.4]], CODE_FILE, env=agents_env, size="60x40")
    shoot("199-over-right-palette", [*full, ["keys", F1], ["until", PALETTE_UP], ["wait", 0.4]],
          CODE_FILE, env=agents_env, size="60x40")
    # Sent to the background: its tab goes, it runs on, and its row stays; pressed, the row
    # opens it over the pane with no tab, peek, whose × puts it back: beside the file, and over
    # the pane filling the window.
    background = [*menu, ["click", *ON("Send to Background")], ["gone", "Send to Background"],
                  ["wait", 0.4]]
    shoot("199-agents-background", background, CODE_FILE, env=agents_env)
    shoot("199-agents-peek", [*background, ["click", *ON("claude-1 pricing")],
                              ["wait", 1.0]], CODE_FILE, env=agents_env)
    shoot("199-agents-maximized-peek", [*full, ["right", *ON("claude-1")],
                                        ["until", "Send to Background"],
                                        ["click", *ON("Send to Background")],
                                        ["gone", "Send to Background"],
                                        ["click", *ON("claude-1 pricing")], ["wait", 1.0]],
          CODE_FILE, env=agents_env)
    # No agent on PATH, and the login shell's PATH couldn't be read: Start says what it looked
    # for and where, and why the list may be short. 0.36.0 said "No agents turned on" in
    # Desktop opened from the Dock, where the terminal ran Claude Code and Codex.
    thin = {"PATH": "/usr/bin:/bin:/usr/sbin:/sbin",
            "CELLIX_SHELL_PATH": "failed: /bin/zsh didn't answer in 5 seconds"}
    none_label = "No agents found on PATH" if CELLS else "No claude"
    none_found = [*LIST_AGENTS, ["until", none_label], ["wait", 0.4]]
    shoot("14-agents-none-found", none_found, CODE_FILE, env=thin)
    shoot("14-agents-none-found-hover", [*none_found, ["move", *ON(none_label)], ["wait", 0.4]],
          CODE_FILE, env=thin)
    shoot("14-agents-none-found-light", none_found, CODE_FILE, env=thin, background="eff1f5")
    shoot("14-agents-none-found-cells", [*LIST_AGENTS, ["until", "No agents found on PATH"], ["wait", 0.4]], CODE_FILE, env={**thin, "CELLIX_TIER": "cells"})
    # Replay old agent colours in a pane whose new theme is the opposite.
    # Include the blanks on either side of the text, as in a restored composer.
    for variant, background, panel, ink in [
        ("dark", "22242b", "243;243;243", "228;229;239"),
        ("light", "ffffff", "32;33;42", "45;46;53"),
    ]:
        replay = f"{scratch}/replay-{variant}"
        os.makedirs(replay, exist_ok=True)
        with open(f"{replay}/claude", "w") as f:
            f.write("#!/bin/sh\nprintf 'Session restored\\n\\n"
                    f"\\033[48;2;{panel}m  Earlier message             \\033[0m\\n\\n"
                    f"\\033[48;2;{panel};38;2;{ink}m  Ask a follow-up             \\033[0m\\n'\n"
                    "exec sleep 300\n")
        os.chmod(f"{replay}/claude", 0o755)
        shoot(f"14-agent-panel-{variant}", [*command("Open Claude Code", F1),
              ["until", "Ask a follow-up"], ["wait", 0.4]], CODE_FILE,
              env={"PATH": f"{replay}:{os.environ['PATH']}"}, background=background)
    # The + after the pane's tabs drops a menu of what it starts: Terminal, the agents (one
    # not installed dimmed), the roles, a new worktree. Pointed at, never pressed: a row
    # starts a real agent.
    START_MENU = [*LIST_AGENTS, ["wait", 0.5], ["click", *ON("+", 0)], ["until", "ROLES"]]
    shoot("14-start-menu", [*START_MENU, ["move", *ON("Tester")], ["wait", 0.4]], CODE_FILE)
    shoot("14-start-menu-light", [*START_MENU, ["wait", 0.3]], CODE_FILE, background="eff1f5")
    # New Worktree, with a branch's name typed and never created: it would start an agent.
    # Not `command`: what it waits to be gone, the command's name, is the dialog's title.
    new_worktree = [["keys", F1], ["until", PALETTE_UP], ["keys", "new worktree"], ["until", "New Worktree"],
                    ["keys", "\r"], ["until", "Branch name"], ["keys", "fix/pop-order"],
                    ["until", "fix-pop-order"], ["move", *ON("Create")], ["wait", 0.4]]
    shoot("14-new-worktree", new_worktree, CODE_FILE)
    # Force the compact picker with stand-ins. Only submit an empty branch.
    tools = f"{scratch}/worktree-tools"
    os.makedirs(tools, exist_ok=True)
    for program in ("claude", "codex", "gemini", "opencode"):
        path = f"{tools}/{program}"
        with open(path, "w") as f:
            f.write("#!/bin/sh\nexit 1\n")
        os.chmod(path, 0o755)
    checkout = [*new_worktree[:6], ["until", "from main"]]
    compact = [*checkout, ["keys", "fix/pop-order"], ["keys", "\t"], ["until", "Codex"]]
    for name, steps, width, state, light, many in (
        ("14-state-worktree", new_worktree, 120, True, False, False),
        ("14-state-worktree-light", new_worktree, 120, True, True, False),
        ("14-state-worktree-many", compact, 120, True, False, True),
        ("14-state-worktree-narrow", compact, 40, True, True, True),
        ("14-new-worktree-narrow", compact, 40, False, False, True),
        ("14-state-worktree-error", [*checkout, ["keys", "\r"], ["until", "Name the branch"]], 88, True, False, False),
    ):
        env = {"CELLIX_STATE": "on"} if state else {}
        if many:
            env["PATH"] = f"{tools}:{os.environ['PATH']}"
        shoot(name, [*steps, ["wait", 0.6]], CODE_FILE, size=f"{width}x38",
              env=env, background="eff1f5" if light else DARK)
    # A name longer than the box, with the caret moved back to its second word: the box shows
    # the part the caret is in, cut short of its far edge.
    long_name = ("fix/the-pop-order-of-the-bounded-queue-when-a-fast-producer-outruns-a-slow-consumer"
                 "-and-the-buffer-fills-before-anyone-drains-it")
    # The note under the box names the folder from its start, which the screen's text has;
    # the box's own letters there are only as many as its cells.
    shoot("14-new-worktree-long", [*new_worktree[:6], ["keys", long_name], ["until", "worktrees/fix-the-p" if CELLS else "worktrees/fix-the-pop"], ["until", "anyone-drains-it" if CELLS else "worktrees/fix-the-pop"],
                                   ["keys", "\x1b[H"], ["keys", "\x1bf\x1bf"], ["wait", 0.4]], CODE_FILE)
    # A project with a worktree beside it, whose row is right-clicked: Remove Worktree… is
    # offered, and not pressed.
    shop = f"{scratch}/shop"
    os.makedirs(shop)
    with open(f"{shop}/README.md", "w") as f:
        f.write("# Shop\n")
    git(shop, "init", "-q", "-b", "main")
    git(shop, "add", "-A")
    git(shop, "commit", "-qm", "First")
    git(shop, "worktree", "add", "-q", "-b", "fix/pop-order", f"{scratch}/shop.worktrees/fix-pop-order")
    shoot("14-worktree-menu", [*LIST_AGENTS, ["wait", 0.5], ["right", *ON("fix/pop-order")],
                               ["until", "Remove Worktree"], ["move", *ON("Remove Worktree")], ["wait", 0.4]],
          "README.md", cwd=shop)
    # Remove Worktree…'s question, naming what git doesn't keep there, which goes with it.
    with open(f"{shop}/.git/info/exclude", "w") as f:
        f.write("target/\n")
    os.makedirs(f"{scratch}/shop.worktrees/fix-pop-order/target/debug")
    for n in range(12):
        with open(f"{scratch}/shop.worktrees/fix-pop-order/target/debug/part{n}.o", "wb") as f:
            f.write(b"\0" * (n + 1) * 300_000)
    remove_ask = [*LIST_AGENTS, ["wait", 0.5], ["right", *ON("fix/pop-order")],
                  ["until", "Remove Worktree"], ["click", *ON("Remove Worktree")],
                  ["until", "Remove the worktree"], ["wait", 0.4]]
    shoot("14-worktree-remove-ask", remove_ask, "README.md", cwd=shop)
    # The same question in the light theme: its list's air over the buttons and the picked
    # button's ring, seen on white too (#190).
    shoot("14-worktree-remove-ask-light", remove_ask, "README.md", cwd=shop, background="eff1f5")
    agent_worktrees(scratch)
    bar_counts(scratch)
    agent_clashes(scratch)
    agents_roles(binary, scratch, CODE_FILE, NOTE_FILE)
    shoot("15-settings-appearance", settings, CODE_FILE)
    shoot("settings-notifications", [*settings, ["click", ["This window"]], ["keys", "Notifications"]],
          CODE_FILE, size="150x44", expect="Get alerts")
    for scope, word in (("window", "Theme"), ("workspace", "Side pane"), ("machine", "rust-analyzer")):
        shoot(f"settings-{scope}", [*settings, ["click", [f"This {scope}"]], ["wait", 0.4]],
              CODE_FILE, size="160x50", expect=word)
    shoot("settings-scoped-agents", [*settings, ["click", ["This machine"]], ["keys", "Your agents"]],
          CODE_FILE, size="152x66", expect="Add Agent")
    shoot("settings-scope-narrow", [*command("Open Settings", F1), ["until", "Changes apply"],
                                    ["click", ["This workspace"]], ["keys", "Auto save"]],
          CODE_FILE, size="72x34", background="eff1f5", expect="On leaving")
    if not CELLS:
        shoot("font-picker", [*settings, ["click", ["JetBrainsMono"]]], CODE_FILE,
              size="165x53", expect="JetBrainsMono Nerd Font")
        shoot("font-points-light", [*settings, ["click", ["14 pt"]]], CODE_FILE,
              size="165x53", background="eff1f5", expect="17 pt")
        # Where its list wouldn't fit under Font size, it stands above, its last row on the
        # row above the control.
        shoot("font-points-narrow", [*settings, ["click", ["14 pt"]]], CODE_FILE,
              size="100x36", expect="17 pt")
        on = {"env": {"CELLIX_STATE": "on"}}
        shoot("font-picker-state", [*settings, ["click", ["JetBrainsMono"]]], CODE_FILE,
              size="165x53", expect="JetBrainsMono Nerd Font", **on)
        shoot("font-points-state-light", [*settings, ["click", ["14 pt"]]], CODE_FILE,
              size="165x53", background="eff1f5", expect="17 pt", **on)
        shoot("font-points-state-narrow", [*settings, ["click", ["14 pt"]]], CODE_FILE,
              size="100x36", expect="17 pt", **on)
        os.makedirs(f"{ROOT}/.cellix", exist_ok=True)
        with open(f"{ROOT}/.cellix/settings.json", "w") as f:
            json.dump({"font_family": "Missing Mono", "font_size": 18}, f)
        shoot("font-fallback", settings, CODE_FILE, size="185x65", cellix=True,
              expect="Unavailable here")
    # Interface size: everything Cellix draws a step larger or smaller than the terminal's.
    # Chosen on Appearance, the window is laid out again at once at that size, Settings with
    # it; it's kept for the machine, so it's taken out of the stand-in home after.
    sized = [*settings, ["until", "own zoom"]] if CELLS else [*settings, ["click", ["125%"]], ["wait", 1.5]]
    shoot("280-interface-size-chosen", sized, CODE_FILE,
          size="150x44" if CELLS else "120x40", expect="Interface size")
    forget_setting("interface_size")
    # Set for the workspace: code, the Explorer and the bars at 125%, and a press in Cellix's
    # own columns and rows lands on the letter under it, as the caret's place in the bar says.
    sized = f"{ROOT}/.cellix/settings.json"
    for name, size, file, steps, expect in [
        ("281-interface-size-larger-code", 125, CODE_FILE,
         [["click", ["push_back", 3]]], "Ln 19, Col 2"),
        ("282-interface-size-smaller-code", 80, CODE_FILE, [["wait", 1.0]], "QUEUE"),
        ("283-interface-size-larger-page", 125, PAGE_FILE, [["wait", 1.5]], None),
        ("284-interface-size-settings-90", 90, CODE_FILE, [*settings, ["wait", 0.5]], "Interface size"),
        ("285-interface-size-largest-light", 150, CODE_FILE, [["wait", 1.0]], "QUEUE"),
    ]:
        os.makedirs(f"{ROOT}/.cellix", exist_ok=True)
        with open(sized, "w") as f:
            json.dump({"interface_size": size}, f)
        light = {"background": "eff1f5"} if "light" in name else {}
        shoot(name, steps, file, cellix=True, expect=expect, **light)
    for width, window in [("narrow", "108x72"), ("wide", "260x80")]:
        for percent in (80, 90, 100, 110, 125, 150, 200):
            os.makedirs(f"{ROOT}/.cellix", exist_ok=True)
            with open(sized, "w") as f:
                json.dump({"interface_size": percent}, f)
            # At twice the size the gear's letter is under another icon's in the screen's text.
            there = [*command("Open Settings", F1), ["wait", 1.0]] if percent == 200 else settings
            shoot(f"scale-{width}-{percent}", there, CODE_FILE, size=window,
                  cellix=True, expect="own zoom" if CELLS else "200%")
    # Keep Explorer, the sheet and a real PTY visible together. Repeat the
    # file's opening lines at the same indentation for a direct type comparison.
    scale_bin = f"{scratch}/scale-bin"
    os.makedirs(scale_bin, exist_ok=True)
    with open(f"{scale_bin}/claude", "w") as f:
        f.write("#!/bin/sh\ncat <<'SAMPLE'\n" + "\n".join(CODE.splitlines()[:8])
                + "\n\nClaude Code (stand-in)\n"
                + ("" if CELLS else "\ue0b0 \ue7a8  fn push(&mut self, item: T) -> Result<(), Full>\n")
                + "SAMPLE\nexec sleep 300\n")
    os.chmod(f"{scale_bin}/claude", 0o755)
    for percent, window in [(100, "160x50"), (150, "195x68"), (200, "254x76")]:
        for sheet in (("editor", "settings", "zoom") if percent == 100 and not CELLS else ("editor", "settings")):
            os.makedirs(f"{ROOT}/.cellix", exist_ok=True)
            with open(sized, "w") as f:
                json.dump({"interface_size": percent}, f)
            steps = [*command("Open Claude Code", F1), ["until", "stand-in"]]
            if sheet == "settings":
                steps.extend(command("Preferences: Open Settings"))
                steps.append(["until", "own zoom" if CELLS else "200%"])
            elif sheet == "zoom":
                steps.extend([["keys", "\\e[61;5u"], ["until", "110%"]])
            with tempfile.TemporaryDirectory(prefix="cx") as cache:
                env = {"XDG_CACHE_HOME": cache, "PATH": f"{scale_bin}:{os.environ['PATH']}"}
                try:
                    shoot(f"scale-three-{sheet}-{percent}", steps, CODE_FILE, size=window,
                          env=env, cellix=True, expect="110%" if sheet == "zoom" else "stand-in")
                finally:
                    subprocess.run(["pkill", "-TERM", "-f", cache])
    # Settings' pages, by their names in the list at its left.
    EDITOR_PAGE = ["click", *ON("Editor")]
    shoot("16-settings-editor", [*settings, EDITOR_PAGE], CODE_FILE)
    shoot("17-settings-integrations", [*settings, ["click", *ON("Integrations")]], CODE_FILE)
    # The agents' on/off switches, with Codex and Gemini off: the list says so, and neither
    # is in the Default agent row above it. The workspace's own settings hold it, which a
    # scene before reads and none after keeps (each scene starts with no `.cellix`).
    os.makedirs(f"{ROOT}/.cellix", exist_ok=True)
    workspace_settings = f"{ROOT}/.cellix/settings.json"
    # One of the person's own runners (a stand-in; never the machine's real one).
    custom_tools = f"{scratch}/custom-tools"
    os.makedirs(custom_tools, exist_ok=True)
    ds = f"{custom_tools}/claude-ds"
    with open(ds, "w") as f:
        f.write("#!/bin/sh\nexec sleep 30\n")
    os.chmod(ds, 0o755)
    with open(workspace_settings, "w") as f:
        json.dump(
            {"disabled_agents": ["codex", "gemini"],
             "agents": [{"name": "Claude (DeepSeek)", "command": "claude-ds", "like": "claude"}]},
            f,
        )
    # The page at its top: with Codex and Gemini off, the Default agent row offers only Auto,
    # Claude and the person's runner.
    shoot("17b-top-agents-off",
          [*settings, ["click", *ON("Integrations")], ["wait", 1.2]],
          CODE_FILE, env={"PATH": f"{custom_tools}:{os.environ['PATH']}"}, cellix=True)
    shoot("17b-agents-switches",
          [*settings, ["click", *ON("Integrations")], ["wheel", 90, 20, 13], ["wait", 0.8]],
          CODE_FILE, env={"PATH": f"{custom_tools}:{os.environ['PATH']}"}, cellix=True)
    shoot("17b-agents-switches-light",
          [*settings, ["click", *ON("Integrations")], ["wheel", 90, 20, 13], ["wait", 0.8]],
          CODE_FILE, env={"PATH": f"{custom_tools}:{os.environ['PATH']}"}, cellix=True, background="eff1f5")
    # Edit on the person's runner: the dialog, its works-like choice as a list of the agents
    # in two columns, the one picked ringed, and the command found on the PATH.
    # The runner's row is the card's last, so its Edit is the last on screen once the page is
    # scrolled to its end (the Editor section's name is above it). Settings by the palette, so
    # a narrow window, whose sidebar is closed, gets there too.
    open_settings = [*command("Open Settings", F1), ["until", "Changes apply"]]
    edit_agent = [*open_settings, ["click", ["Integrations"]], ["wheel", 40, 20, 40], ["wait", 0.8],
                  ["until", "claude-ds"], ["click", ["Edit", 1, 0, -1]],
                  ["until", "Works like"], ["wait", 0.6]]
    for name, background in (("17c-edit-agent", DARK), ("17c-edit-agent-light", "eff1f5")):
        shoot(name, edit_agent, CODE_FILE, env={"PATH": f"{custom_tools}:{os.environ['PATH']}"},
              cellix=True, background=background, expect="how a session resumes")
    shoot("17c-edit-agent-narrow", edit_agent, CODE_FILE, size="64x40",
          env={"PATH": f"{custom_tools}:{os.environ['PATH']}"}, cellix=True,
          expect="how a session resumes")
    # Agent forms are local to the window. No runner is launched.
    state_agents = {"PATH": f"{custom_tools}:{os.environ['PATH']}", "CELLIX_STATE": "on"}
    state_card = [*open_settings, ["click", ["Integrations"]], ["wheel", 40, 20, 50],
                  ["until", "claude-ds"], ["wait", 0.4]]
    add_agent = [*state_card, ["click", ["Add Agent"]], ["until", "Works like"]]
    for name, keys, extra in [
        ("17b-state-agents", state_card, {}),
        ("17b-state-agents-light", state_card, {"background": "eff1f5"}),
        ("17c-state-edit-agent", edit_agent, {}),
        ("17c-state-edit-agent-narrow", edit_agent, {"size": "64x40"}),
        ("17c-state-add-agent", [*add_agent, ["keys", "Quick review\tcodex-quick"], ["until", "codex-quick"]], {}),
        ("17c-state-add-error", [*add_agent, ["keys", "\r"], ["until", "Enter an agent name"]], {"background": "eff1f5"}),
        ("17c-state-acp", [*add_agent, ["click", *ON("ACP agent", 1, 0 if CELLS else -0.5)], ["until", "Agent Client Protocol"]], {}),
        ("17c-state-remove", [*state_card, ["click", ["Remove", 1, 0, -1]], ["until", "Remove Claude (DeepSeek)?"]], {}),
    ]:
        shoot(name, [*keys, ["wait", 0.4]], CODE_FILE, env=state_agents, cellix=True, **extra)
    shoot("18-settings-keyboard", [*settings, ["click", *ON("Keyboard")]], CODE_FILE)
    # Closing an edited file asks; quitting lets the workspace go on with the edit (#107).
    shoot("19-dialog", [["keys", "x"], ["keys", CTRL("w")]], CODE_FILE)
    # In an 80 by 24 window, centred where a third of the way down would stand it low, with
    # the default button's focus ring (#190).
    shoot("19-dialog-80x24", [["keys", "x"], ["keys", CTRL("w")]], CODE_FILE, size="80x24")
    shoot("19-dialog-light", [["keys", "x"], ["keys", CTRL("w")]], CODE_FILE, background="eff1f5")
    # Workflow: tasks, Open Recent, and Settings' Editor and Keyboard sections, reached through
    # the palette so they don't hang on where the gear is.
    palette = lambda words: [*command(words, F1), ["wait", 0.5]]
    shoot("130-run-task", palette("run task"), CODE_FILE)
    tasks = f"{scratch}/tasks"
    os.makedirs(f"{tasks}/src")
    # The command fails on a source that earns both of its lines: `count` is undeclared on
    # line 3, and `argc` is a parameter line 1 never uses. Each quotes what the compiler does.
    with open(f"{tasks}/src/main.c", "w") as f:
        f.write("int main(int argc, char **argv) {\n    (void)argv;\n    return count;\n}\n")
    with open(f"{tasks}/Makefile", "w") as f:
        f.write("build:\n\t@echo \"src/main.c:3:12: error: use of undeclared identifier 'count'\""
                "; echo \"src/main.c:1:14: warning: unused parameter 'argc'\"; exit 2\n")
    # State pickers and reruns stay in the asking window. Use disposable
    # commands only, including for the question before stopping a run.
    picker = [*palette("run task"), ["until", "MAKEFILE"]]
    state_tasks = f"{scratch}/state-tasks"
    os.makedirs(f"{state_tasks}/.vscode")
    with open(f"{state_tasks}/manual.md", "w") as f:
        f.write("# Manual\n\nCheck each chapter before publishing.\n")
    with open(f"{state_tasks}/.vscode/tasks.json", "w") as f:
        json.dump({"tasks": [{"label": "Watch manual", "command": "echo Checking; exec sleep 45"},
                             {"label": "Check spelling", "command": "echo Checked"}]}, f)
    with open(f"{state_tasks}/Makefile", "w") as f:
        f.write("build:\n\t@echo Built\n\ntest:\n\t@echo Tested\n")
    running = [*picker, ["keys", "watch\r"], ["until", "Checking"], ["wait", 0.6]]
    for name, steps, extra in [
        ("130-state-task", picker, {}),
        ("130-state-task-light", picker, {"background": "eff1f5"}),
        ("130-state-task-narrow", [*picker, ["keys", "spe"], ["until", "Check spelling"]], {"size": "64x32"}),
        ("130-state-task-recent", [*running, *palette("run task"), ["until", "RECENTLY RUN"]], {}),
        ("130-state-task-rerun", [*running, *palette("Rerun Last Task"), ["until", "Stop and Run Again"]], {}),
    ]:
        shoot(name, [*steps, ["wait", 0.4]], "manual.md", cwd=state_tasks, env={"CELLIX_STATE":"on"}, **extra)
    shoot("131-state-task-failed", [*picker, ["keys", "\r"], ["until", "exited with code"], ["wait", 1.0]],
          "src/main.c", cwd=tasks, env={"CELLIX_STATE":"on"})
    shoot("131-task-failed", [*palette("run task"), ["wait", 1.0], ["keys", "\r"], ["wait", 4.0]], "src/main.c",
          cwd=tasks)
    # The count's own "⊗ 2": the failed run's message carries a mark too, and the first of
    # them is not the count.
    shoot("132-task-problems", [*palette("run task"), ["keys", "\r"], ["wait", 2.5],
                                ["click", *FOOT("⊗ 2", 0)], ["wait", 0.6]], "src/main.c", cwd=tasks)
    # The pointer on a problem: its row washed, with the button at its end inside the wash
    # and the message cut short of it.
    shoot("132-task-problem-hover", [*palette("run task"), ["keys", "\r"], ["wait", 2.5],
                                     ["click", *FOOT("⊗ 2", 0)], ["wait", 0.6],
                                     ["move", ["undeclared identifier"]], ["wait", 0.4]],
          "src/main.c", cwd=tasks)
    shoot("133-open-recent", palette("open recent"), CODE_FILE)
    for name, query, extra in [
        ("133-state-recent", "", {}),
        ("133-state-recent-light", "manual", {"background": "eff1f5"}),
        ("133-state-recent-narrow", "main", {"size": "64x32"}),
    ]:
        history = tempfile.mkdtemp(prefix="cx")
        os.makedirs(f"{history}/cellix")
        with open(f"{history}/cellix/recent.json", "w") as f:
            json.dump({"folders": [tasks, state_tasks], "files": [f"{tasks}/src/main.c", f"{state_tasks}/manual.md"]}, f)
        steps = [*palette("open recent"), ["until", "manual.md"]]
        if query:
            steps += [["keys", query], ["until", "manual.md" if query == "manual" else "main.c"]]
        shoot(name, [*steps, ["wait", 0.4]], CODE_FILE, env={"CELLIX_STATE":"on", "XDG_CACHE_HOME":history}, **extra)
    to_section = lambda tabs: [*palette("open settings"), ["until", "Changes apply"],
                               *[["keys", "\t"]] * tabs, ["keys", "\r"], ["wait", 0.5]]
    shoot("134-settings-editor", to_section(2), CODE_FILE)
    shoot("135-settings-keyboard", to_section(4), CODE_FILE)
    shoot("136-settings-keys-search", [*to_section(4), ["keys", "task"], ["wait", 0.4]], CODE_FILE)
    # Shift+Left twice in Settings' filter.
    shoot("136-settings-filter-select", [*to_section(4), ["keys", "task"], ["keys", "\\e[1;2D"],
                                         ["keys", "\\e[1;2D"], ["wait", 0.4]], CODE_FILE)
    shoot("137-settings-keys-record", [*to_section(4), ["keys", "rerun"], ["wait", 0.4],
                                       # Four categories, three scopes, Clear, then the command.
                                       *[["keys", "\t"]] * 9, ["keys", "\r"], ["until", "Press the keys" if CELLS else "Esc cancels"],
                                       ["keys", "\x1b\x12"],
                                       ["wait", 0.4]], CODE_FILE)
    # The tasks folder and its file recent, beside Start. Each scene has a cache of its own,
    # so the list the scenes above left isn't there: this one is written for it.
    fresh = f"{scratch}/fresh"
    os.makedirs(fresh)
    recent_cache = tempfile.mkdtemp(prefix="cx")
    os.makedirs(f"{recent_cache}/cellix")
    with open(f"{recent_cache}/cellix/recent.json", "w") as f:
        json.dump({"folders": [tasks, ROOT], "files": [f"{tasks}/src/main.c", f"{ROOT}/{CODE_FILE}"]}, f)
    shoot("138-welcome-recent", [], size="150x44", cwd=fresh, env={"XDG_CACHE_HOME": recent_cache})
    shoot("20-prompt", [["right", 12, 2], ["click", *ON("New File")]])
    shoot("21-selection", [["double", *ON("Self {")], ["keys", CTRL("d")]], CODE_FILE)
    selected = [["double", *ON("Self {")], ["keys", CTRL("d")], ["until", "2 selections"]]
    all_matches = [["double", *ON("Self {")], *command("Select All Occurrences", F1), ["until", "selections"]]
    added = [*command("Add Cursor Below", F1), ["until", "2 selections"]]
    for name, keys, extra in [
        ("21-state-selection", selected, {}),
        ("21-state-selection-all", all_matches, {"background": "eff1f5"}),
        ("21-state-selection-typed", [*selected, ["keys", "Queue"], ["until", "Queue {"]], {}),
        ("21-state-carets", added, {"size": "64x30"}),
        ("21-state-carets-typed", [*added, ["keys", "// "], ["wait", 0.4]], {}),
    ]:
        shoot(name, keys, CODE_FILE, env={"CELLIX_STATE": "on"}, **extra)
    shoot("22-narrow", [], CODE_FILE, size="64x30")
    shoot("23-narrow-menu", [["right", 20, 10]], PAGE_FILE, size="64x30")
    shoot("24-light-page", [], PAGE_FILE, background="eff1f5")
    shoot("25-light-menu", [["right", 60, 12]], PAGE_FILE, background="eff1f5")
    shoot("25-light-open-file", [["keys", CTRL("p")], ["until", "Search files"], ["keys", "que"]], PAGE_FILE,
          background="eff1f5")
    shoot("26-light-settings", settings, CODE_FILE, background="eff1f5")
    shoot("27-hover-rail", [["move", *REVIEW]], CODE_FILE)
    # The sidebar's own button, at the end of the views: pointed at, and pressed, after which
    # the same window in outline starts the tabs, pointed at too. The rail it ends without
    # pictures is the cells' alone, which this terminal doesn't draw: the tests read it.
    # Pointed at once the sidebar is there: a move before Cellix asks for the mouse is lost.
    shoot("27-sidebar-hide-hover", [["until", "QUEUE"], ["move", *HIDE_SIDEBAR], ["wait", 0.4]], CODE_FILE,
          expect="QUEUE")
    shoot("27-sidebar-hidden", [["until", "QUEUE"], ["click", *HIDE_SIDEBAR], ["gone", "QUEUE"], ["move", 1, 0],
                                ["wait", 0.4]], CODE_FILE)
    # A narrow window, 84 columns: the sidebar keeps its least, 26 columns, and they hold the
    # views and the button at their end, now Settings is on the bar at the foot.
    shoot("27-sidebar-narrow-hover", [["until", "QUEUE"], ["move", *(HIDE_SIDEBAR if CELLS else (22, 0))], ["wait", 0.4]], CODE_FILE,
          size="84x40", expect="QUEUE")
    shoot("28-hover-tree", [["move", 12, 3]], CODE_FILE)
    # On the tab's name, by its words: the fixed cell (38, 0) came to be its × once a tab was
    # as wide as what it paints, and the picture was 41's.
    shoot("29-hover-tab", [["move", *ON("queue.rs", 3)]], CODE_FILE)
    shoot("30-hover-menu", [["right", 60, 12], ["move", 64, 13]], CODE_FILE)
    shoot("31-hover-palette", [["keys", CTRL("p")], ["move", 60, 7]], CODE_FILE)
    shoot("32-hover-toolbar", [["move", *ON("▦", 0, 0, -1)]], PAGE_FILE)
    shoot("33-hover-branch", [["move", *FOOT("⎇", 2)]], CODE_FILE)
    # The branch beside the folder's name, in the row under the views: its chip says
    # "⎇ main", as the bar at the foot does lower down, so the first is the header's.
    # Once git has answered (its dots in the tree), so the chip isn't pictured half loaded;
    # and a moment under the pointer, as a person's hover has.
    shoot("34-hover-header", [["until", "•"], ["move", *ON("⎇ main", 3)], ["wait", 0.6]],
          CODE_FILE)
    shoot("35-hover-review", [["keys", "\u0007"], ["until", "Discard"], ["wait", 0.6],
                              ["move", *ON("src/queue.rs")], ["wait", 0.4]], CODE_FILE)
    shoot("36-hover-accept", [["keys", "\u0007"], ["until", "Discard"], ["wait", 0.6],
                              ["move", *ON("Keep")], ["wait", 0.4]], CODE_FILE)
    shoot("37-hover-settings", [*settings, EDITOR_PAGE, ["move", *ON("After a pause")]], CODE_FILE)
    # On Don't Save by its words: a cell fixed by number fell under the dialog once its air
    # was evened out. The buttons stand lifted half a row over the row their words are
    # counted on, so the middle of that row is under them: the pointer goes half a row up.
    shoot("38-hover-dialog", [["keys", "x"], ["keys", CTRL("w")], ["until", "Don't Save"],
                              ["move", *ON("Don't Save", 2, -0.5)], ["wait", 0.4]], CODE_FILE)
    shoot("39-hover-agents", [*LIST_AGENTS, ["wait", 0.5], ["move", *ON("Claude Code", 2)]], CODE_FILE)
    shoot("41-hover-tab-close", [["move", *ON("×", 0)]], CODE_FILE)
    # A language's Install, under the pointer and never pressed.
    shoot("42-hover-install", [*settings, EDITOR_PAGE, ["move", *ON("Install")]], CODE_FILE)
    # Where Homebrew isn't on the PATH, what can't be installed here says what it needs and
    # has its command to copy, under the pointer and never pressed.
    shoot("42-settings-needs", [*settings, EDITOR_PAGE, ["move", *ON("Copy Command")]], CODE_FILE,
          env={"PATH": "/usr/bin:/bin:/usr/sbin:/sbin"})
    shoot("43-light-hover-menu", [["right", 60, 12], ["move", 64, 13]], CODE_FILE, background="eff1f5")
    # Pointed at once the count is in, which moves the arrows when it comes.
    shoot("40-hover-find", [["keys", CTRL("f")], ["keys", "item"], ["until", "1 of"], ["move", *ON("↑", 0)],
                            ["wait", 0.4]], CODE_FILE)

    # The window bar also has a grid icon. Use the one on the formatting bar below.
    FORMULA, TABLE = ON("Σ", 0), ON("▦", 0, 0, -1)
    shoot("44-note", [], NOTE_FILE, size="150x44", background="eff1f5")
    shoot("45-note-dark", [], NOTE_FILE, size="150x44")
    # Each waits for what it opens: a click before the page is drawn lands on nothing.
    shoot("46-formula-open", [["until", "92 words"], ["click", *(ON("\\frac", 2) if CELLS else (88, 14))], ["wait", 0.5]], NOTE_FILE, size="150x44",
          expect="$$")
    shoot("47-math-panel", [["click", *FORMULA]], NOTE_FILE, size="150x44", background="eff1f5",
          expect="Fraction")
    # A size in the picker under it: twenty columns right of the button and six rows down.
    shoot("48-table-picker", [["click", *TABLE], ["move", *ON("▦", 20, 6, -1)]], NOTE_FILE, size="150x44",
          expect="columns")
    # In a window this wide the page stands eight columns in from where its pane's margin is.
    shoot("49-table-menu", [["until", "92 words"], ["right", *(ON("91.2") if CELLS else (49, 29))]], NOTE_FILE, size="150x44",
          background="eff1f5", expect="Delete Row")
    # A debug build presents a page of math slowly, so each step is given time to land.
    comment = [["wait", 1.5], ["click", 90, 5], ["wait", 0.6], *command("add comment", F1)]
    comment += [["until", "Enter sends"], ["keys", "Is this true for multi-head attention?\r"]]
    comment += [["gone", "Enter sends"], ["wait", 0.5]]
    shoot("50-comments", comment, NOTE_FILE, size="150x44", background="eff1f5")
    # A reply being written, a word of it double-clicked: the word selected as the file selects
    # one, the caret at its end.
    reply = [*comment, ["click", *ON("Reply")], ["until", "Enter sends"],
             ["keys", "Only when the heads share a cache"], ["wait", 0.5],
             ["double", *ON("share", 2)], ["wait", 0.8]]
    shoot("50-reply-double-click", reply, NOTE_FILE, size="150x44", expect="Enter sends")
    # With Vim's keys: the comment box opens in Insert, Esc goes to Normal, whose mode shows at
    # the box's right, and b goes back a word. Opened from the selection's Comment chip, as the
    # file's own keys are Vim's (or Neovim's) here.
    os.makedirs(f"{ROOT}/.cellix", exist_ok=True)
    with open(f"{ROOT}/.cellix/settings.json", "w") as f:
        json.dump({"keymap": "vim"}, f)
    # A state window shows a page's source under Vim's keys.
    normal = [["wait", 3.0], ["double", *ON("softmax", 3)], ["wait", 0.5],
              ["click", *ON("Comment (Alt")], ["until", "Enter sends"],
              ["keys", "Is this true for multi-head attention"], ["keys", "\\e"], ["until", "NORMAL"],
              ["keys", "b"], ["wait", 0.8]]
    shoot("50-comment-vim-normal", normal, NOTE_FILE, size="150x44", cellix=True, expect="NORMAL")
    # Vim's keys are this scene's alone, whichever scenes are taken after it.
    if os.path.exists(f"{ROOT}/.cellix/settings.json"):
        os.unlink(f"{ROOT}/.cellix/settings.json")
    # Being typed: the caret stands after the space just typed.
    typing = [["wait", 3.0], ["click", 90, 5], ["wait", 1.5], *command("add comment", F1),
              ["until", "Enter sends"], ["keys", "Is this true for "], ["wait", 1.5]]
    shoot("50-comment-typing", typing, NOTE_FILE, size="150x44", background="eff1f5")
    # Shift+Option+Left twice, as a terminal sends it (CSI 1;4D): the last two words selected,
    # drawn as the file draws its selection, the caret where the selection was made to.
    select = [["wait", 3.0], ["click", 90, 5], ["wait", 1.5], *command("add comment", F1),
              ["until", "Enter sends"], ["keys", "Is this true for multi-head attention"],
              ["keys", "\\e[1;4D"], ["keys", "\\e[1;4D"], ["wait", 1.0]]
    shoot("50-comment-shift-select", select, NOTE_FILE, size="150x44", expect="Enter sends")
    shoot("50-comment-shift-select-light", select, NOTE_FILE, size="150x44", background="eff1f5",
          expect="Enter sends")
    # A name between colons is its emoji once its second colon is typed, and one half typed
    # is offered under the words, in place of the hint. A name's cells are cut short by the
    # next emoji's, since small text takes less room than its cells, so less of it is waited for.
    # With no comment made yet, so the one being written starts at the pane's top whichever
    # scenes ran before, and the face is where the next scene clicks.
    if os.path.exists(f"{ROOT}/.cellix/threads.json"):
        os.unlink(f"{ROOT}/.cellix/threads.json")
    named = [["wait", 3.0], ["click", 90, 5], ["wait", 1.5], *command("add comment", F1),
             ["until", "Enter sends"], ["keys", "Looks right :+1: and fast :roc"],
             ["until", ":rock"], ["wait", 0.6]]
    shoot("50-comment-emoji", named, NOTE_FILE, size="150x44")
    # Every emoji, from the face after the eight that stand under the words.
    every = [["wait", 3.0], ["click", 90, 5], ["wait", 1.5], *command("add comment", F1),
             ["until", "Enter sends"], ["keys", "Ship it "], ["wait", 0.6], ["click", *EMOJI_BUTTON],
             ["until", "Search emoji"], ["wait", 0.6]]
    shoot("50-emoji-picker", every, NOTE_FILE, size="150x44")
    shoot("50-emoji-picker-light", [*every, ["keys", "fire"], ["wait", 0.6]], NOTE_FILE,
          size="150x44", background="eff1f5")
    # A comment with a picture on it, an emoji and a link, and an answer with a link.
    os.makedirs(f"{ROOT}/.cellix/pasted", exist_ok=True)
    shutil.copy(f"{here}/../../docs/images/comments.png", f"{ROOT}/.cellix/pasted/pasted-1.png")
    pictured = [
        {"id": 1, "file": NOTE_FILE, "line": 3, "quote": "the weights sum to one",
         "text": "The card should read like this one .cellix/pasted/pasted-1.png 👀",
         "replies": [{"author": "Claude", "text": "Agree: it follows https://arxiv.org/abs/1706.03762 too."}],
         "resolved": False, "told": 1, "asked": False, "kind": "", "suggested_by": ""},
    ]
    os.makedirs(f"{ROOT}/.cellix", exist_ok=True)
    with open(f"{ROOT}/.cellix/threads.json", "w") as f:
        json.dump(pictured, f)
    with_picture = [["wait", 1.0], *command("show comments", F1), ["until", "yours"], ["wait", 1.5]]
    shoot("50-comment-picture", with_picture, NOTE_FILE, size="150x44", cellix=True)
    shoot("50-comment-picture-light", with_picture, NOTE_FILE, size="150x44", background="eff1f5", cellix=True)
    # A right click on a link in a comment: Open Link and Copy Link, at the pointer.
    linked = [
        {"id": 1, "file": NOTE_FILE, "line": 3, "quote": "the weights sum to one",
         "text": "The proof is at https://example.com/notes/softmax, in its second part.",
         "replies": [{"author": "Claude", "text": "Agree: https://example.com/papers/attention says so too."}],
         "resolved": False, "told": 1, "asked": False, "kind": "", "suggested_by": ""},
    ]
    os.makedirs(f"{ROOT}/.cellix", exist_ok=True)
    with open(f"{ROOT}/.cellix/threads.json", "w") as f:
        json.dump(linked, f)
    link_menu = [["wait", 1.0], *command("show comments", F1), ["until", "yours"], ["wait", 1.0],
                 ["right", ["example.com/notes", 6]], ["wait", 0.6]]
    shoot("50-comment-link-menu", link_menu, NOTE_FILE, size="150x44", cellix=True)
    # Comments naming each other: each card's number, muted, last in its header, and a mention
    # of another, "#1" in a comment and "Comment 1" in an agent's answer, a link.
    mentions = [
        {"id": 1, "file": NOTE_FILE, "line": 3, "quote": "the weights sum to one",
         "text": "Say which normaliser this assumes.", "replies": [],
         "resolved": False, "told": 0, "asked": False, "kind": "Clarity", "suggested_by": ""},
        {"id": 2, "file": NOTE_FILE, "line": 3, "quote": "for inputs of $n$ tokens",
         "text": "The same gap as #1, for the cost claim.",
         "replies": [{"author": "Claude", "text": "Agree: one sentence covers both, as Comment 1 asks."}],
         "resolved": False, "told": 1, "asked": False, "kind": "Evidence", "suggested_by": ""},
    ]
    with open(f"{ROOT}/.cellix/threads.json", "w") as f:
        json.dump(mentions, f)
    mentioned = [["wait", 1.0], *command("show comments", F1), ["until", "yours"], ["wait", 1.0]]
    shoot("50-comment-mentions", mentioned, NOTE_FILE, size="150x44", cellix=True)
    # A link and a path too long for a card's row break inside the card, after a "/" or
    # another of an address's marks, each of their rows still the link.
    long_link = [
        {"id": 1, "file": NOTE_FILE, "line": 3, "quote": "the weights sum to one",
         "text": "The run that shows it: https://ci.example.com/quill/cellix/actions/runs/12884213417/"
                 "job/36001239?pr=412&check_suite_focus=true#step:7:1180 in its seventh step.",
         "replies": [{"author": "Claude",
                      "text": "Agree: the numbers are in /home/runner/work/cellix/target/criterion/"
                              "softmax_normalisation_benchmark/report/index.html, and "
                              "supercalifragilisticexpialidociouslylongidentifier_without_breaks says so."}],
         "resolved": False, "told": 1, "asked": False, "kind": "", "suggested_by": ""},
    ]
    with open(f"{ROOT}/.cellix/threads.json", "w") as f:
        json.dump(long_link, f)
    shoot("50-comment-long-link", mentioned, NOTE_FILE, size="150x44", cellix=True)
    shoot("50-comment-long-link-narrow", mentioned, NOTE_FILE, size="110x44", cellix=True)
    shoot("50-comment-long-link-light", mentioned, NOTE_FILE, size="150x44", background="eff1f5",
          cellix=True)
    # And one being written: the box breaks it where the card will, its caret at its end.
    typed_link = [["wait", 3.0], ["click", 90, 5], ["wait", 1.5], *command("add comment", F1),
                  ["until", "Enter sends"],
                  ["keys", "See https://ci.example.com/quill/cellix/actions/runs/12884213417/job/36001239?pr=412"],
                  ["wait", 0.8]]
    shoot("50-comment-long-link-typed", typed_link, NOTE_FILE, size="150x44", cellix=True)
    # The reviewer's comment with what Validate said of it and Polish's words for it, each in
    # its box under the words, as they're kept with the comment.
    wordy = ("I wonder whether this needs to say which normaliser it assumes, since a reader "
             "could take it for a sparse one.")
    validated = [
        {"id": 1, "file": NOTE_FILE, "line": 3, "quote": "the weights sum to one",
         "text": wordy, "replies": [], "resolved": False, "told": 0, "asked": False,
         "kind": "Clarity", "suggested_by": "",
         "validation": {"verdict": "holds_up", "kind": "Clarity", "by": "Claude Code", "on": wordy,
                        "why": "The section never names the normaliser, and a sparse one breaks the sum."},
         "polished": {"text": "Say which normaliser this assumes: a sparse one breaks the sum.",
                      "by": "Claude Code", "from": 21, "on": wordy}},
        {"id": 2, "file": NOTE_FILE, "line": 3, "quote": "for inputs of $n$ tokens",
         "text": "Where is the cost claim measured?", "replies": [], "resolved": False,
         "told": 0, "asked": False, "kind": "Evidence", "suggested_by": "",
         "validation": {"verdict": "already_answered", "kind": "Evidence", "by": "Claude Code",
                        "on": "Where is the cost claim measured?",
                        "why": "The section Cost gives the measurement, on 4k tokens."}},
    ]
    with open(f"{ROOT}/.cellix/threads.json", "w") as f:
        json.dump(validated, f)
    shoot("50-comment-validated", mentioned, NOTE_FILE, size="150x44", cellix=True,
          expect="Holds up")
    shoot("50-comment-validated-light", mentioned, NOTE_FILE, size="150x44", cellix=True,
          expect="Holds up", background="eff1f5")
    # A comment with the reviewer's reply and an agent's: the pointer on the reviewer's shows
    # its Edit and Delete at the end of the line over it, and on the agent's only Delete. Then
    # the reviewer's being changed, in the box replies are written in.
    replied = [
        {"id": 1, "file": NOTE_FILE, "line": 3, "quote": "the weights sum to one",
         "text": "Say which normaliser this assumes.",
         "replies": [{"author": "You", "text": "Softmax, or a sparse one too?"},
                     {"author": "Claude", "text": "Softmax only; a sentence now says so."}],
         "resolved": False, "told": 1, "asked": False, "kind": "Clarity", "suggested_by": ""},
    ]
    with open(f"{ROOT}/.cellix/threads.json", "w") as f:
        json.dump(replied, f)
    shown = [["wait", 1.0], *command("show comments", F1), ["until", "yours"], ["wait", 1.0]]
    hovered = [*shown, ["move", *ON("or a sparse", 2)], ["wait", 0.6]]
    shoot("50-reply-edit-hover", hovered, NOTE_FILE, size="150x44", cellix=True, expect="or a sparse")
    with open(f"{ROOT}/.cellix/threads.json", "w") as f:
        json.dump(replied, f)
    agent = [*shown, ["move", *ON("a sentence now", 2)], ["wait", 0.6]]
    shoot("50-reply-delete-hover", agent, NOTE_FILE, size="150x44", cellix=True, expect="sentence now")
    with open(f"{ROOT}/.cellix/threads.json", "w") as f:
        json.dump(replied, f)
    # Edit is painted words with no cells of their own, so it's found from the reply's words:
    # the row over them, at the card's right.
    editing = [*hovered, ["click", *(ON("Edit", 1, 0, -1) if CELLS else ON("Softmax, or", 41, -1))], ["until", "Enter saves"], ["keys", " Or both?"],
               ["wait", 0.6]]
    shoot("50-reply-editing", editing, NOTE_FILE, size="150x44", cellix=True, expect="Save")
    # A card's words selected with a drag, tinted as a page's selection is, and a right click on
    # them: Copy, Copy Comment and Copy Quote. Each scene has the comments written afresh, so
    # none stands on what the one before left.
    def mentions_again():
        os.makedirs(f"{ROOT}/.cellix", exist_ok=True)
        with open(f"{ROOT}/.cellix/threads.json", "w") as f:
            json.dump(mentions, f)
    selected = [*mentioned, ["drag", *ON("same gap", 0), *ON("cost claim", 10)], ["wait", 1.2]]
    mentions_again()
    shoot("50-comment-selected", selected, NOTE_FILE, size="150x44", cellix=True)
    copy_menu = [*selected, ["right", *ON("cost claim", 2)], ["wait", 0.6]]
    for scene, extra in (("50-comment-copy-menu", {}),
                         ("50-comment-copy-menu-light", {"background": "eff1f5"})):
        mentions_again()
        shoot(scene, copy_menu, NOTE_FILE, size="150x44", cellix=True, **extra)
    # A review the agent has checked: a verdict on the reviewer's comment and a suggestion.
    review = [
        {"id": 1, "file": NOTE_FILE, "line": 3, "quote": "the weights sum to one",
         "text": "Only with softmax weights. Say so.",
         "replies": [{"author": "Claude", "text": "Agree (Correctness): other normalisers needn't sum to one."}],
         "resolved": False, "told": 1, "asked": False, "kind": "Correctness", "suggested_by": ""},
        {"id": 2, "file": NOTE_FILE, "line": 3, "quote": "for inputs of $n$ tokens",
         "text": "Say how large n gets in the experiments, or the cost claim can't be judged.",
         "replies": [], "resolved": False, "told": 0, "asked": False, "kind": "Evidence",
         "suggested_by": "Claude"},
        # A plan sent again: one comment followed its words, one is on words it dropped.
        {"id": 3, "file": "docs/PLAN.md", "line": 3, "quote": "Bound the queue.",
         "text": "At what size?", "replies": [{"author": "Claude", "text": "A thousand items."}],
         "resolved": False, "told": 1, "asked": False, "kind": "", "suggested_by": ""},
        {"id": 4, "file": "docs/PLAN.md", "line": 3, "quote": "Cache every read first.",
         "text": "Measure before caching.", "replies": [], "resolved": False, "told": 0,
         "asked": False, "kind": "", "suggested_by": "", "earlier": 1},
        # And one on words it reworded: quoted as said, marked as changed.
        {"id": 5, "file": "docs/PLAN.md", "line": 3, "quote": "Retry three times on a timeout.",
         "text": "Why three?", "replies": [], "resolved": False, "told": 0, "asked": False,
         "kind": "Reproducibility", "suggested_by": "", "earlier": 1, "reworded": True},
        # Settled, so it's under "Show 1 resolved" rather than on the page.
        {"id": 6, "file": NOTE_FILE, "line": 1, "quote": "Attention",
         "text": "Cite the original paper.", "replies": [], "resolved": True, "told": 0,
         "asked": False, "kind": "", "suggested_by": ""},
    ]
    os.makedirs(f"{ROOT}/.cellix", exist_ok=True)
    with open(f"{ROOT}/.cellix/threads.json", "w") as f:
        json.dump(review, f)
    comments = [["wait", 1.0], *command("show comments", F1), ["until", "yours"], ["wait", 1.0]]
    shoot("50-review", comments, NOTE_FILE, size="150x44", cellix=True)
    # The resolved one unfolded under its button, after the two still open, with the pointer
    # on the order's button; and the same in the light theme with it off both.
    unfolded = [*comments, ["click", *REVIEW_RESOLVED], ["wait", 0.6]]
    shoot("50-review-resolved", [*unfolded, ["move", *REVIEW_ORDER], ["wait", 0.4]], NOTE_FILE,
          size="150x44", cellix=True)
    shoot("50-review-resolved-light", unfolded, NOTE_FILE, size="150x44", background="eff1f5", cellix=True)
    # The order's list, dropped from under its button.
    shoot("50-review-order", [*comments, ["click", *REVIEW_ORDER], ["wait", 0.6]], NOTE_FILE,
          size="150x44", cellix=True)
    # The Comments tab's own menu: what's done with the review once it's written.
    shoot("50-review-tab-menu", [*comments, ["right", *ON("Comments", 2)], ["wait", 0.6]],
          NOTE_FILE, size="150x44", cellix=True)
    # The review as Markdown, saved into the project and opened as a page; taken away after,
    # so no later scene's tree has it.
    saved = [*comments, *command("Save Review as Markdown", F1), ["until", "Save review as"],
             ["keys", "\r"], ["until", "Saved the review"], ["wait", 1.5]]
    shoot("50-review-saved", saved, NOTE_FILE, size="150x44", cellix=True)
    if os.path.exists(f"{ROOT}/review.md"):
        os.unlink(f"{ROOT}/review.md")
    # The pointer resting on commented words with the pane shut: their comment on a card
    # under them. The first "weights" in the page is in the quote. The
    # proportional label's narrow letters share cells at the new base.
    quote = ON("weights sum") if CELLS else [["weights", 5, 0, 0, True]]
    glance = [["wait", 1.5], ["move", *quote], ["until", "Open in Comments"], ["wait", 0.6]]
    shoot("50-comment-glance", glance, NOTE_FILE, size="150x44", cellix=True)
    shoot("50-comment-glance-light", glance, NOTE_FILE, size="150x44", background="eff1f5", cellix=True)
    # A press on the card opens the Comments on that comment.
    shoot("50-comment-glance-open", [*glance, ["click", *ON("Open in Comments", 2)],
                                     ["until", "Check My"], ["wait", 1.0]], NOTE_FILE,
          size="150x44", cellix=True)
    shoot("50-plan-versions", comments, "docs/PLAN.md", size="150x44", cellix=True)
    # Narrow beside the editor: a pill that can't share its header's row goes under it.
    shoot("50-plan-versions-narrow", comments, "docs/PLAN.md", size="96x44", cellix=True)
    # A comment being written, its kind picked from the chips under the hint.
    if os.path.exists(f"{ROOT}/.cellix/threads.json"):
        os.unlink(f"{ROOT}/.cellix/threads.json")
    chips = [["wait", 3.0], ["click", 90, 5], ["wait", 1.5], *command("add comment", F1),
             ["until", "Enter sends"], ["keys", "Only with softmax weights"], ["wait", 0.6],
             ["click", *ON("Evidence")], ["wait", 0.6]]
    shoot("50-flow-chips", chips, NOTE_FILE, size="150x44")
    # How a comment goes, on one page: one waiting to reach an agent, saying how; one an agent
    # says it addressed, with Resolve and Not Done; one on words reworded since, which keeps
    # what it was made on; and a suggestion to keep, ask about or dismiss. Each says how long
    # ago it was written, where that's known.
    now = int(time.time())
    flow = [
        {"id": 1, "file": NOTE_FILE, "line": 3, "quote": "the weights sum to one",
         "text": "Is this true for multi-head attention?", "replies": [], "resolved": False,
         "kind": "Clarity", "suggested_by": "", "at": now - 300},
        {"id": 2, "file": NOTE_FILE, "line": 3, "quote": "for inputs of $n$ tokens",
         "text": "Say how large n gets in the experiments.",
         "replies": [{"author": "Claude", "text": "Addressed: the sizes are in the table now.",
                      "at": now - 120}],
         "resolved": False, "told": 0, "kind": "Evidence", "suggested_by": "", "at": now - 7200},
        {"id": 3, "file": NOTE_FILE, "line": 3, "quote": "and the weights add to one, for inputs",
         "text": "Always exactly one?", "replies": [], "resolved": False, "told": 0,
         "kind": "Correctness", "suggested_by": "", "at": now - 90000},
        {"id": 4, "file": NOTE_FILE, "line": 7, "quote": "a softmax over similarity scores",
         "text": "Say which similarity: dot product, scaled.", "replies": [], "resolved": False,
         "told": 0, "kind": "Clarity", "suggested_by": "Claude", "at": now - 60},
    ]
    os.makedirs(f"{ROOT}/.cellix", exist_ok=True)
    with open(f"{ROOT}/.cellix/threads.json", "w") as f:
        json.dump(flow, f)
    open_comments = [["wait", 1.0], *command("show comments", F1)]
    flowing = [*open_comments, ["until", "Addressed by"], ["wait", 1.0]]
    shoot("50-flow-cards", flowing, NOTE_FILE, size="150x44", cellix=True)
    shoot("50-flow-cards-light", flowing, NOTE_FILE, size="150x44", background="eff1f5", cellix=True)
    # A press on a kind's pill lists that kind alone; its pill is the accent's.
    shoot("50-flow-kind", [*flowing, ["click", *ON("Evidence")], ["gone", "Always exactly"],
                           ["wait", 0.6]], NOTE_FILE, size="150x44", cellix=True)
    # The pill on the reworded one opens what changed since, word by word.
    shoot("50-flow-changes", [*flowing, ["click", *ON("Changed since", 2)], ["wait", 0.8]],
          NOTE_FILE, size="150x44", cellix=True)
    # Next Comment from the palette: the second in the document's order, its words selected
    # and its card lit, and the bar says which of how many.
    shoot("50-flow-next", [*flowing, *command("next comment", F1), ["until", "Comment 1 of"],
                           *command("next comment", F1), ["until", "Comment 2 of"], ["wait", 0.6]],
          NOTE_FILE, size="150x44", cellix=True)
    # Narrow, as Claude Code docks it, where cards are short until one is lit.
    # The addressed comment is third in document order, below the dock's first screen.
    shoot("57-flow-dock", [*open_comments, ["wheel", *ON("weights sum to one"), 4],
                           ["until", "Addressed by"], ["wait", 1.0]], NOTE_FILE, size="64x40", cellix=True)
    os.makedirs(f"{ROOT}/.cellix", exist_ok=True)
    with open(f"{ROOT}/.cellix/threads.json", "w") as f:
        json.dump(review, f)
    # Every comment on the file settled: the pane says none is open, says how one is made and
    # offers the settled ones, each on a row of its own. Then with them shown, under those rows.
    settled = [dict(thread, resolved=True) for thread in review
               if thread["file"] == NOTE_FILE and not thread["suggested_by"]]
    os.makedirs(f"{ROOT}/.cellix", exist_ok=True)
    with open(f"{ROOT}/.cellix/threads.json", "w") as f:
        json.dump(settled, f)
    none_open = [["wait", 1.0], *command("show comments", F1), ["until", "No open comments"],
                 ["wait", 1.0]]
    shoot("50-comments-all-resolved", none_open, NOTE_FILE, size="150x44", cellix=True)
    shoot("50-comments-resolved-shown", [*none_open, ["click", *SHOW_RESOLVED], ["wait", 0.6]],
          NOTE_FILE, size="150x44", cellix=True)
    os.makedirs(f"{ROOT}/.cellix", exist_ok=True)
    with open(f"{ROOT}/.cellix/threads.json", "w") as f:
        json.dump(review, f)
    shoot("51-agent-list", [*LIST_AGENTS, ["wait", 1.0]], NOTE_FILE, size="150x44")
    shoot("51-notifications-empty", [*SHOW_NOTIFICATIONS, ["wait", 0.6]], NOTE_FILE, size="150x44")
    # More agents: stand-ins for OpenCode, Copilot CLI and Cursor's agent on the PATH put them
    # under START. Copilot's, started, runs the hooks `cellix setup copilot` wrote into the
    # tour's home, as Copilot CLI runs them, and asks to run something.
    standins = tempfile.mkdtemp(prefix="cx-agents")
    for program, script in [("opencode", PLAIN_STANDIN), ("cursor-agent", PLAIN_STANDIN),
                            ("copilot", COPILOT_STANDIN), ("kiro-cli", KIRO_STANDIN)]:
        with open(f"{standins}/{program}", "w") as f:
            f.write(script)
        os.chmod(f"{standins}/{program}", 0o755)
    subprocess.run([binary, "setup", "copilot"], env={**os.environ, "HOME": HOME},
                   capture_output=True, check=True)
    more = {"PATH": f"{standins}:{os.environ['PATH']}"}
    shoot("51-agent-list-more", [*LIST_AGENTS, ["wait", 1.0]], NOTE_FILE, size="150x44", env=more,
          expect="Kiro CLI")
    asks = [*LIST_AGENTS, ["click", *ON("Copilot CLI", 1, 0, -1)], ["until", "Allow cargo publish? (y/n)"],
            *LIST_AGENTS, ["wait", 1.0]]
    shoot("51-agent-copilot-asks", asks, NOTE_FILE, size="150x44", env=more, expect="ASKS")
    # A narrow pane beside the file: each row keeps its name whole and its title gives way
    # first, before the pill that says it asks, here with Copilot asking and Claude Code's long
    # title (#199, ui-expert).
    longbin = f"{scratch}/agents-long"
    said_long = json.dumps({"session_id": "s-long", "cwd": ROOT})
    os.makedirs(longbin, exist_ok=True)
    with open(f"{longbin}/claude", "w") as f:
        f.write("#!/bin/sh\nprintf '\\033]0;pricing page for the enterprise plan and its yearly discount\\007'\n"
                f"printf '%s' '{said_long}' | '{binary}' hook session-start >/dev/null\nexec sleep 300\n")
    os.chmod(f"{longbin}/claude", 0o755)
    narrow_env = {"PATH": f"{longbin}:{standins}:{os.environ['PATH']}"}
    narrow = [*command("Open Claude Code", F1), ["until", "pricing"], ["wait", 0.4], *LIST_AGENTS,
              ["click", *ON("Copilot CLI", 1, 0, -1)], ["until", "Allow cargo publish? (y/n)"],
              *LIST_AGENTS, ["until", "ASKS"], ["wait", 1.0]]
    shoot("199-agents-narrow-needs-you", narrow, NOTE_FILE, size="100x40", env=narrow_env,
          expect="ASKS")
    shoot("199-agents-narrow-needs-you-wider", narrow, NOTE_FILE, size="124x40", env=narrow_env,
          expect="ASKS")
    # Kiro CLI, installed: the + menu lists it with its key, and Settings › Integrations has
    # its card, its hooks not yet installed. Pointed at, never pressed.
    shoot("51-start-menu-more", [*START_MENU, ["move", *ON("Kiro CLI")], ["wait", 0.4]], NOTE_FILE,
          size="150x44", env=more, expect="Kiro CLI")
    shoot("51-settings-kiro", [*settings, ["click", *ON("Integrations")], ["move", *ON("Kiro CLI")],
                               ["wait", 0.4]], NOTE_FILE, size="150x44", env=more,
          expect="Hooks not installed")
    # Its stand-in, started from START, runs the hooks `cellix setup kiro` wrote, as Kiro CLI
    # runs them: its tab is named by the prompt, and it asks to run something. In front, then
    # in the list.
    subprocess.run([binary, "setup", "kiro"], env={**os.environ, "HOME": HOME, **more},
                   capture_output=True, check=True)
    kiro = [*LIST_AGENTS, ["click", *ON("Kiro CLI", 1, 0, -1)], ["until", "Allow cargo publish? [y/n/t]"],
            ["wait", 1.0]]
    shoot("51-agent-kiro", kiro, NOTE_FILE, size="150x44", env=more, expect="Refund route")
    shoot("51-agent-kiro-asks", [*kiro, *LIST_AGENTS, ["wait", 1.0]], NOTE_FILE, size="150x44",
          env=more, expect="ASKS")
    shoot("51-agent-kiro-light", kiro, NOTE_FILE, size="150x44", env=more, expect="Refund route",
          background="eff1f5")
    shoot("51-agent-kiro-asks-light", [*kiro, *LIST_AGENTS, ["wait", 1.0]], NOTE_FILE,
          size="150x44", env=more, expect="ASKS", background="eff1f5")
    shutil.rmtree(standins, ignore_errors=True)
    shell = [*LIST_AGENTS, ["wait", 0.6]]
    shoot("52-paper", [], PAPER_FILE, size="150x44", background="eff1f5")
    shoot("53-paper-dark", [], PAPER_FILE, size="150x44")
    # Line numbers on a page, kept machine-wide, so taken out of the throwaway home after.
    numbered = [*command("View: Toggle Line Numbers on Pages"), ["wait", 0.8]]
    shoot("52-paper-line-numbers", numbered, PAPER_FILE, size="150x44", background="eff1f5")
    forget_setting("page_line_numbers")
    shoot("50-note-line-numbers", numbered, NOTE_FILE, size="150x44")
    forget_setting("page_line_numbers")
    # Zoom, for the tab in front only: Ctrl+= a step a press, 125% after two, as large as
    # Airy rows hold a page's words; View: Zoom Out twice is 80%.
    zoom_in = ["keys", "\x1b[61;5u"]
    zoomed = [zoom_in, ["wait", 0.3], zoom_in, ["until", "own zoom" if CELLS else "Zoom 125%"], ["wait", 0.8]]
    shoot("50-note-zoom", zoomed, NOTE_FILE, size="150x44")
    shoot("50-note-zoom-light", zoomed, NOTE_FILE, size="150x44", background="eff1f5")
    smaller = [*command("View: Zoom Out"), *command("View: Zoom Out"), ["until", "own zoom" if CELLS else "Zoom 80%"],
               ["wait", 0.8]]
    if CELLS:
        smaller = [["keys", "\x1b[45;5u"], ["until", "own zoom"]]
    shoot("50-note-zoom-out", smaller, NOTE_FILE, size="150x44")
    # Ctrl+- zooms out, as in VS Code and browsers: 90% after one press.
    zoom_out = ["keys", "\x1b[45;5u"]
    shoot("50-note-zoom-minus", [zoom_out, ["until", "own zoom" if CELLS else "Zoom 90%"], ["wait", 0.8]], NOTE_FILE,
          size="120x40" if CELLS else "150x44")
    # The bar's "Zoom 125%" is a button: a press opens the sizes over it, 125% checked and
    # those past what Airy rows hold greyed. Its words' cells stand left of where they're
    # painted, as the bar's details are right-aligned by their letters' widths, so the press
    # is eight columns into them, on the painted words.
    zoom_menu = [*zoomed, ["click", ["Zoom 125%", 8]], ["until", "Reset to 100%"], ["wait", 0.6]]
    if not CELLS:
        shoot("50-note-zoom-menu", zoom_menu, NOTE_FILE, size="150x44")
        shoot("50-note-zoom-menu-light", zoom_menu, NOTE_FILE, size="150x44", background="eff1f5")
    shoot("52-paper-zoom", [*zoomed, ["wait", 1.0]], PAPER_FILE, size="150x44", background="eff1f5")
    # Build, the toolbar's last button.
    BUILD = ["click", *ON("▶", 0)]
    build = [BUILD, ["wait", 45]]
    shoot("54-paper-pdf", build, PAPER_FILE, size="170x44", background="eff1f5")
    shoot("55-paper-cite", [["click", *ON("[", 0)]], PAPER_FILE, size="150x44", background="eff1f5")
    shoot("55-state-paper-cite", [["click", *ON("[", 0)], ["wait", 1.0]], PAPER_FILE, size="150x44", background="eff1f5",
          env={"CELLIX_STATE": "on"})
    shoot("55-paper-menu", [["right", 70, 14]], PAPER_FILE, size="150x44", background="eff1f5")
    # Cells merged across and down, and coloured: a paper's table, and a page's HTML table.
    shoot("221-table-merged-tex", [["wait", 1.0]], TABLES_TEX_FILE, size="150x44",
          background="eff1f5", expect="B  I  S")
    shoot("222-table-merged-tex-dark", [["wait", 1.0]], TABLES_TEX_FILE, size="150x44",
          expect="B  I  S")
    shoot("223-table-merged-md", [["wait", 1.0]], TABLES_MD_FILE, size="150x44",
          background="eff1f5", expect="B  I  S")
    shoot("224-table-merged-md-dark", [["wait", 1.0]], TABLES_MD_FILE, size="150x44",
          expect="B  I  S")
    # Two cells taken by a drag, and the menu's Cell Colour open beside it.
    # The page's words come through the screen's text with letters lost: "2.0" is 92.0's.
    last_cell = "91.5" if CELLS else "15"
    cell_menu = [["until", "2.0"], ["drag", ["2.0", 0], [last_cell, 0]], ["wait", 0.5],
                 ["right", ["2.0", 0]], ["until", "Merge Cells"], ["move", ["Cell Colour", 1]],
                 ["until", "Violet"], ["wait", 0.5]]
    shoot("225-table-cell-menu", cell_menu, TABLES_MD_FILE, size="150x44", background="eff1f5",
          expect="Violet")
    # The same two cells taken, with no menu over them: a cell taken whole is filled line to line.
    shoot("227-table-cell-selection", cell_menu[:3], TABLES_MD_FILE, size="150x44",
          background="eff1f5", expect="B  I  S")
    # The same two cells right-clicked where a person does, past the last one's words: they
    # stay taken under the menu, and Merge Cells, under the pointer, can be pressed.
    past_words = [*cell_menu[:3], ["right", [last_cell, 4 if CELLS else 3]], ["until", "Merge Cells"],
                  ["move", ["Merge Cells", 1]], ["wait", 0.5]]
    shoot("228-table-cell-menu-past-words", past_words, TABLES_MD_FILE, size="150x44",
          background="eff1f5", expect="Merge Cells")
    # A Markdown table's first merge asks before it becomes an HTML table.
    heads = "Heads" if CELLS else "Hads"
    ask = [["until", heads], ["drag", [heads, 0], ["│8", 1]], ["wait", 0.5],
           ["right", [heads, 0]], ["until", "Merge Cells"], ["click", ["Merge Cells", 1]]]
    shoot("226-table-html-ask", ask, TABLES_MD_FILE, size="150x44", background="eff1f5",
          expect="Cancel")
    # The same on a paper: from the abstract, over a section, a formula and a list's item.
    # The abstract's words are the row under its heading, which comes through as "bsrct".
    paper_across = [["click", ["Abstract" if CELLS else "bsrct", 0, 1]], ["shift", ["94.8", 4]], ["wait", 0.5]]
    shoot("s1-paper-shift-select", paper_across, PAPER_FILE, size="150x44", background="eff1f5",
          expect="Ask (Alt")
    shoot("56-narrow-note", [*LIST_AGENTS, ["wait", 0.6]], NOTE_FILE, size="100x34")
    # About the size Claude Code docks Cellix at: at most 45% of a window, beside the chat.
    shoot("57-dock-page", [["wait", 1.5]], NOTE_FILE, size="64x40")
    # With the two comments that name each other, so the docked cards show, each with its
    # "· #n": on the project as it's left, the pane said only "No comments yet".
    mentions_again()
    shoot("57-dock-comments", [["wait", 1.5], *command("show comments", F1), ["wait", 1.0]], NOTE_FILE,
          size="64x40", cellix=True, expect="Say which")
    shoot("57-dock-agents", [*LIST_AGENTS, ["wait", 0.6]], NOTE_FILE, size="64x40")
    shoot("57-dock-menu", [["wait", 1.5], ["right", 20, 12], ["wait", 0.4]], NOTE_FILE, size="64x40")
    # Format by its name: a menu's rows don't stand on the window's, so a place by row and
    # column landed on the rule over it once menus had their padding, and nothing opened.
    shoot("57-dock-menu-format", [["wait", 1.5], ["right", 20, 12], ["wait", 0.4], ["move", *ON("Format", 2)],
                                  ["wait", 0.4]], NOTE_FILE, size="64x40", expect="Bold")
    # With the pane open the note is taller than its view, so it has an end to scroll past.
    shoot("57-dock-end", [*LIST_AGENTS, ["wait", 0.6], ["wheel", 30, 10, 40], ["wait", 1.0]], NOTE_FILE,
          size="64x40")

    # The Preview: an image beside the page that shows it.
    os.makedirs(f"{ROOT}/figures", exist_ok=True)
    chart(f"{ROOT}/figures/loss.png")
    RESULTS, LOSS = "docs/results.md", "figures/loss.png"
    with open(f"{ROOT}/{RESULTS}", "w") as f:
        f.write("# Training loss\n\nThe loss settles after 40k steps.\n\n![Loss by step](../figures/loss.png)\n")
    shoot("90-preview-image", [["wait", 1.0]], RESULTS, LOSS, size="150x44")
    # Zoomed past the pane's width: the thumb under it, and the hint on moving around.
    ZOOM_IN = ON("Fit", -3)
    # A debug build reads the picture slowly, and each zoom reads it again.
    zoomed = [["wait", 2.0]] + [["click", *ZOOM_IN], ["wait", 1.0]] * 4 + [["wait", 1.0]]
    # The console shows image metadata and has no pixels to pan or zoom.
    if not CELLS:
        shoot("91-preview-zoomed", zoomed, RESULTS, LOSS, size="150x44")
    # The pane's maximize button, at the end of its own tabs, and the window it takes.
    MAXIMIZE = ON("⤢", 0)
    shoot("93-pane-maximized", [["wait", 1.0], ["click", *MAXIMIZE], ["wait", 0.6], ["move", 80, 20]],
          RESULTS, LOSS, size="150x44")
    shoot("94-pane-restore-hover", [["wait", 1.0], ["click", *MAXIMIZE], ["wait", 0.6], ["move", 80, 20],
                                    ["wait", 0.3], ["move", *ON("⤡", 0)]], RESULTS, LOSS, size="150x44")
    shoot("95-editor-maximized", [["wait", 4.0], ["double", 36, 0], ["wait", 0.6]], CODE_FILE, LOSS,
          size="150x44")
    # A tab dragged: held over the right half of the file, and the pane dragged under it.
    TAB = (36, 0)
    shoot("96-tab-drag-split", [["wait", 1.0], ["press", *TAB], ["hold", 70, 12], ["hold", 112, 20]],
          CODE_FILE, RESULTS, size="150x44")
    # results.md's tab by its name, held over queue.rs's: the fixed cell (50, 0) came to be
    # results.md's ×, and the press closed it.
    shoot("97-tab-drag-reorder", [["wait", 1.0], ["until", "results"], ["press", *ON("results", 2)],
                                  ["hold", *ON("queue.rs", 6)], ["hold", *ON("queue.rs", 1)]],
          CODE_FILE, RESULTS, size="150x44")
    # A tab is as wide as what it paints, so its cells hold the start of its name.
    PREVIEW_TAB = ON("Previ")
    shoot("98-pane-drag-under", [["wait", 1.0], ["press", *PREVIEW_TAB], ["hold", 80, 20],
                                 ["hold", 60, 34]], RESULTS, LOSS, size="150x44")
    # A debug build takes a while over the frame that moves the whole layout.
    shoot("99-pane-under", [["wait", 2.0], ["drag", *PREVIEW_TAB, 60, 34], ["wait", 5.0]],
          RESULTS, LOSS, size="150x44")
    if not CELLS:
        shoot("92-preview-panned", [*zoomed, ["drag", 125, 20, 105, 14], ["wait", 0.6]], RESULTS, LOSS,
          size="150x44")

    # A PDF read on its own, with no TeX beside it: its words, a passage picked for a
    # comment, and a scan answered honestly with no text layer to read.
    os.makedirs(f"{ROOT}/papers", exist_ok=True)
    REVIEW_PDF, SCAN_PDF = "papers/review.pdf", "papers/scanned-figure.pdf"
    text_pdf(f"{ROOT}/{REVIEW_PDF}", [
        [(40, 60, 18, "A paper read on its own"),
         (40, 110, 12, "The study sampled 24 plots after the recount."),
         (40, 140, 12, "Table 1 reports the totals.")],
        [(40, 60, 18, "Results"),
         (40, 110, 12, "Table 1. Results"),
         (40, 140, 12, "Baseline 0.71"),
         (40, 170, 12, "Method 0.83")],
    ])
    scan_pdf(f"{ROOT}/{SCAN_PDF}", 1)
    shoot("170-pdf-page", [], REVIEW_PDF, size="150x44", background="eff1f5",
          expect="Page 1 of 2")
    # A drag across the sentence picks it out, and Comment and Ask stand by the words.
    picked = [["until", "Page 1 of 2"], ["wait", 1.0], ["drag", 38, 10, 83, 10], ["wait", 0.8]]
    # On cells, Enter starts a word caret. Select and comment using
    # the keyboard shortcuts the text preview advertises.
    def select_words(words, movement):
        return [["until", words], ["keys", "\r"], ["until", "Word caret"],
                ["keys", movement], ["until", "Selected:"], ["wait", 0.4]]
    if CELLS:
        picked = select_words("The study sampled", "\x1b[B\x1b[1;2F")
        picked.extend([["until", "Selected: The study sampled 24"], ["until", "PDF   Page 1 of 2"]])
    # The state reader selects and copies without the frame's comment card.
    state_pick = select_words("The study sampled", "\x1b[B\x1b[1;2F") if CELLS else [
        ["until", "Page 1 of 2"], ["wait", 1.0], ["drag", 38, 10, 83, 10], ["wait", 0.8]]
    shoot("171-state-pdf-selection", state_pick, REVIEW_PDF, size="150x44", background="eff1f5",
          env={"CELLIX_STATE": "on"}, expect="Selected: The study sampled" if CELLS else "Text selected.")
    shoot("171-pdf-picked", picked, REVIEW_PDF, size="150x44", background="eff1f5",
          expect="Alt+C comments" if CELLS else "Comment")
    # A drag from the middle of a paragraph's first line to the middle of its third selects
    # as a reader does: the rest of the first line, the second whole, the third to the word
    # under the pointer, outlined in that shape, not the box the drag spans.
    FLOW_PDF = "papers/flow.pdf"
    text_pdf(f"{ROOT}/{FLOW_PDF}", [
        [(40, 60, 18, "Methods"),
         (40, 110, 12, "We sampled each plot twice, once before the tide and once after it,"),
         (40, 128, 12, "and recounted the plots where the two counts disagreed by more"),
         (40, 146, 12, "than a tenth. The recount used the same transects and observers,"),
         (40, 164, 12, "so the totals in Table 1 are the recounted ones.")],
    ])
    flow = select_words("We sampled", "\x1b[1;2B" * 3) if CELLS else [["until", "Page 1 of 1"], ["wait", 1.0],
                                  ["drag", 60, 10, 50, 13], ["wait", 0.8]]
    shoot("171-pdf-flow-select", flow, FLOW_PDF, size="150x44", background="eff1f5", expect="Alt+C comments" if CELLS else "Comment")
    # Comment opens the draft by the words; sent, the reader comes back to the place ringed.
    press_comment = [["keys", "\x1bc"]] if CELLS else [["until", "Comment"], ["click", *ON("Comment", 0)]]
    comment = [*picked, *press_comment, ["wait", 0.6],
               ["keys", "This count needs its source."], ["keys", "\r"], ["wait", 1.0]]
    shoot("172-pdf-comment", comment, REVIEW_PDF, size="150x44", background="eff1f5",
          expect="Page 1 of 2")
    # A scan has no text layer: asked about, the card says so with no agent run at all.
    ask_scan = [*command("ask about the page"), ["until", "Ask about"], ["keys", "What does this page say?"],
                ["keys", "\r"], ["wait", 1.2]]
    shoot("173-pdf-scan-ask", ask_scan, SCAN_PDF, size="150x44", background="eff1f5",
          expect="no text layer")
    # Two PDFs are two document tabs: one switched away from comes back on its own page.
    two_pdfs = [["until", "Page 1 of 1"], ["wait", 0.5],
                ["click", *ON("review.pd", 1)], ["until", "Page 1 of 2"], ["wait", 0.6],
                ["keys", "\x1b[C"] if CELLS else ["wheel", 90, 20, 18], ["until", "Page 2 of 2"], ["wait", 2.0],
                ["click", *ON("scanned", 1)], ["until", "Page 1 of 1"], ["wait", 0.6],
                ["click", *ON("review.pd", 1)], ["until", "Page 2 of 2"], ["wait", 2.5]]
    shoot("174-pdf-second", two_pdfs, REVIEW_PDF, SCAN_PDF, size="150x44", background="eff1f5",
          expect="Page 2 of 2")

    # The samples, which use everything a page can do.
    samples = os.path.join(ROOT, "samples")
    shutil.copytree(os.path.join(here, "..", "..", "samples"), samples)
    WRITING = os.path.join(samples, "writing.md")
    PAPER = os.path.join(samples, "paper", "main.tex")
    light = {"size": "150x44", "background": "eff1f5"}
    shoot("57-welcome", [], **light)
    start_shell = [*command("New Terminal"), ["wait", 1.5]]
    shoot("58-welcome-with-shell", start_shell, **light)
    shoot("59-sample-top", [], WRITING, **light)
    # Numbers keep their columns in the screen text even with proportional type.
    tasks = os.path.join(samples, "benchmarks.md")
    with open(tasks, "x", encoding="utf8") as f:
        f.write("# Release checks\n\n- [ ] 5000 messages processed\n- [ ] No dropped messages\n\n"
                "Compare with the [2026](https://example.org/report) benchmark report.\n")
    shoot("59-page-link", [["until", "2026"], ["right", *ON("2026")],
                           ["until", "Copy Link"]], tasks, expect="Open Link", **light)
    shoot("60-page-task", [["until", "5000"], ["click", *ON("5000", -2 if CELLS else -1)], ["wait", 0.6]],
          tasks, expect="☑ 5000" if CELLS else "☑5000", **light)
    os.remove(tasks)

    def line_of(path, start, after=0):
        """The line of a file that starts with `start`, counting from one, and `after` more."""
        with open(path, encoding="utf8") as f:
            found = [n for n, line in enumerate(f.read().split("\n"), 1) if line.startswith(start)]
        return found[0] + after

    def to_line(line):
        """Go to Line to the end of the file and back up to `line`, which then stands at the
        top of the page. The wheel landed short of a section, by how fast its notches came."""
        go = lambda n: [["keys", CTRL("l")], ["until", "Go to line"], ["keys", f"{n}\r"],
                        ["gone", "Go to line"]]
        # Once the file is drawn: before, a loaded machine shot its blank ground.
        return [["until", " lines", 60], ["wait", 1.0], *go(99999), *go(line), ["wait", 1.0]]

    sections = [
        ("lists", "### Lists", 0),
        ("callouts", "## Callouts", 0),
        ("table", "## Tables", 0),
        ("math", "## Math", 0),
        ("pictures", "## Pictures", 0),
        ("flow", "## Diagrams", 0),
        ("class", "classDiagram", -1),
        ("charts", "gantt", -1),
        ("tikz", "TikZ, built", 0),
        ("code", "## Code", 0),
        ("footnotes", "## Footnotes", 0),
        ("changes", "## Track changes", 0),
    ]
    for number, (name, start, after) in enumerate(sections):
        steps = to_line(line_of(WRITING, start, after))
        # TikZ is built in the background by a LaTeX engine, which takes a few seconds.
        if name == "tikz":
            steps.append(["wait", 6.0])
        shoot(f"{60 + number}-sample-{name}", steps, WRITING, **light)
    shoot("72-sample-dark", to_line(line_of(WRITING, "## Diagrams")), WRITING, size="150x44")
    # Track Changes at work: Accept and Reject by the suggestion the caret is in, and by the
    # one under the pointer, and the row over the comments that counts them and settles them.
    CHANGES = to_line(line_of(WRITING, "## Track changes"))
    at_change = [*CHANGES, *command("Next Change"), ["until", "Suggestion 1 of 3"], ["wait", 0.5]]
    shoot("71-sample-changes-chips", at_change, WRITING, **light)
    shoot("71-sample-changes-chips-dark", at_change, WRITING, size="150x44")
    # The pointer on the change itself, a row under the chips, which start where it does, and
    # the caret then moved up off it: the chips stay for the pointer.
    pointed = [*at_change, ["move", *ON("Rej", 2, 1, -1)], ["wait", 0.4], ["keys", "\\e[A"],
               ["wait", 0.8]]
    shoot("71-sample-changes-pointed", pointed, WRITING, **light)
    shoot("71-sample-changes-chip-hover", [*at_change, ["move", *ON("Acc", 2, 0, -1)], ["wait", 0.5]],
          WRITING, **light)
    # The pane first, since a page laid out again narrower keeps its top row, not its words.
    row = [["wait", 1.0], *command("show comments", F1), ["until", "3 suggestion"], *CHANGES]
    shoot("71-sample-changes-row", row, WRITING, **light)
    shoot("71-sample-changes-row-dark", row, WRITING, size="150x44")
    shoot("71-sample-changes-row-next", [*row, ["click", *ON("Nex")], ["until", "Suggestion 1 of 3"],
                                         ["wait", 0.5]], WRITING, **light)
    # Narrow, the three buttons take a row of their own under the count.
    shoot("71-sample-changes-row-narrow", row, WRITING, size="84x44", background="eff1f5")
    # An agent's rewrite of commented words, to take in one step or as a suggestion: the
    # only comment its scenes have, as each scene starts with no other scene's.
    rewrite = {"id": 1, "file": "samples/writing.md", "line": line_of(WRITING, "The model"),
               "quote": "improves on the baseline", "text": "By how much? Vague as it stands.",
               "replies": [{"author": "Claude", "text": "Rewrite: improves on the baseline by 3.6 points"}],
               "resolved": False, "told": 1, "asked": False, "kind": "Clarity", "suggested_by": ""}
    os.makedirs(f"{ROOT}/.cellix", exist_ok=True)
    with open(f"{ROOT}/.cellix/threads.json", "w") as f:
        json.dump([rewrite], f)
    rewrite_card = [["wait", 1.0], *command("show comments", F1), ["until", "Accept Re"], *CHANGES]
    shoot("71-sample-rewrite", rewrite_card, WRITING, cellix=True, **light)
    shoot("71-sample-rewrite-dark", rewrite_card, WRITING, size="150x44", cellix=True)
    shoot("71-sample-rewrite-narrow", rewrite_card, WRITING, size="100x44", background="eff1f5",
          cellix=True)
    # A double click on "page" in the title, placed from the "Text" heading under it: the
    # title's measured letters don't come through whole in the screen's text.
    shoot("73-selection-bar", [["double", ["Text", 22, -9, -1]], ["wait", 0.5]], WRITING, **light,
          expect="Ask (Alt")
    # A click, and a Shift+click further down: everything between is selected, across the
    # paragraphs, the heading and the lists, with the buttons that comment on it. Then the same
    # after the wheel has taken the click out of view, in the dark. Measured type drops letters
    # from the screen's text, so the places are rows under the "Text" heading and the "Second"
    # item, whose words come through whole, and the paragraph under "Tables".
    plain_words = ["click", ["Text", 0, 3, -1]]
    across = [plain_words, ["shift", ["Second", 15, 1]], ["wait", 0.5]]
    shoot("s1-page-shift-select", across, WRITING, **light, expect="Ask (Alt")
    scrolled = [plain_words, ["wheel", 90, 20, 14], ["wait", 1.0], ["shift", ["Tables", 12, 3]],
                ["wait", 0.5]]
    shoot("s1-page-shift-select-scrolled", scrolled, WRITING, size="150x44", expect="Ask (Alt")
    # A drag held on the bar at the foot, under the page, which scrolls on its own and takes
    # the selection with it until it's let go: once the page has brought "Tables" up. A held
    # time alone let go before the page had moved when frames were slow under load.
    foot = FOOT("UTF-8")
    held = [["press", ["Text", 0, 3, -1]], ["hold", *foot], ["until", "Tables"], ["release", *foot],
            ["wait", 0.5]]
    shoot("s1-page-drag-scroll", held, WRITING, **light, expect="Ask (Alt")
    shoot("74-outline", [["click", *OUTLINE], ["wait", 0.8]], WRITING, **light)
    without_headings = os.path.join(samples, "outline-note.md")
    with open(without_headings, "w", encoding="utf8") as outline_file:
        outline_file.write("A short note without any headings.\n")
    state_outline = [*command("Show Outline"), ["until", "OUTLINE"]]
    state_paper = [*state_outline, ["until", "Results"]]
    for name, file, steps, expect, extra in [
        ("74-state-outline", WRITING, state_outline, "Callouts", {}),
        ("74-state-outline-jump", WRITING,
         [*state_outline, ["until", "Footnotes"], ["click", *ON("Footnotes")]], "Ln 202", light),
        ("74-state-outline-paper", PAPER, state_paper, "Proofs", {}),
        ("74-state-outline-chapter", PAPER,
         [*state_paper, ["click", *ON("Results")]], "results.t", light),
        ("74-state-outline-empty", without_headings, state_outline, "No headings here", {}),
        ("74-state-outline-narrow", WRITING, state_outline, "Callouts", {"size": "58x32"}),
    ]:
        shoot(name, [*steps, ["wait", 0.4]], file, env={"CELLIX_STATE": "on"},
              expect=expect, **extra)
    # The button that brings the page back, over its source: frames' and a state window's.
    source = [*command("Toggle Markdown Source"), ["until", "Show Page"], ["wait", 1.0]]
    for name, extra in [
        ("74-page-source", light),
        ("74-state-page-source", {**light, "env": {"CELLIX_STATE": "on"}}),
        ("74-state-page-source-dark", {"env": {"CELLIX_STATE": "on"}}),
    ]:
        shoot(name, source, WRITING, expect="Show Page", **extra)
    shoot("75-data", [], os.path.join(samples, "data.csv"), **light)
    # The same action by a code word, a paragraph and a number in a sheet.
    for kind, file, word in (("code", CODE_FILE, "Self {"), ("page", WRITING, "Second"),
                             ("sheet", os.path.join(samples, "data.csv"), "94.8")):
        shoot("75-selection-" + kind, [["until", word], ["double", *ON(word, 1)],
                                      ["until", "Comment (Alt+C)"]], file,
              expect="Comment (Alt+C)", **light)
    shoot("75-data-menu", [["until", "94.8"], ["right", *ON("94.8")],
                           ["until", "Delete Row"]], os.path.join(samples, "data.csv"),
          expect="Insert Row Below", **light)
    shoot("76-notebook", [], os.path.join(samples, "notebook.ipynb"), **light)
    narrow = {**light, "size": "80x40"}
    # Too narrow for the kernel's words beside the bar's buttons: the menu at its end says them,
    # of which the screen's letters hold all but the last two.
    shoot("76-notebook-narrow", [], os.path.join(samples, "notebook.ipynb"), **narrow)
    shoot("76-notebook-narrow-menu", [["click", *ON("…", 0)], ["wait", 0.5]],
          os.path.join(samples, "notebook.ipynb"), expect="python3, not", **narrow)
    # The same page, laid out by a window that holds only its words and what its cells printed.
    on_state = {"env": {"CELLIX_STATE": "on"}}
    # The tree's git marks come a moment after the page.
    marks = [["wait", 1.0]]
    for name, keys, extra in [
        ("76-state-notebook", marks, light),
        ("76-state-notebook-dark", marks, {}),
        ("76-state-notebook-narrow", marks, narrow),
        ("76-state-notebook-narrow-menu", [["click", *ON("…", 0)], ["wait", 0.5]],
         {**narrow, "expect": "python3, not"}),
    ]:
        shoot(name, keys, os.path.join(samples, "notebook.ipynb"), **on_state, **extra)
    shoot("77-paper-top", [["wait", 1.0]], PAPER, **light)
    paper_sections = [
        ("math", "\\subsection{Equations}"),
        ("theorems", "\\subsection{Theorems}"),
        ("drawn", "\\subsection{Algorithms}"),
        ("tables", None),
        ("changes", "\\section{Track changes}"),
    ]
    for number, (name, start) in enumerate(paper_sections):
        # The paper's table is in the file it takes in, which opens at its top.
        if start is None:
            shoot(f"{78 + number}-paper-{name}", [["wait", 1.0]],
                  os.path.join(samples, "paper", "results.tex"), **light)
            continue
        steps = to_line(line_of(PAPER, start))
        if not CELLS and name in ("drawn", "changes"):
            steps.append(["gone-painted", "Drawing with LaTeX", 60])
        shoot(f"{78 + number}-paper-{name}", steps, PAPER, **light)
    # With no LaTeX on the PATH the drawings say so under their source, 16 px under its box,
    # where they said "Drawing with LaTeX…" for ever (0.11.0's release check, P4). The note
    # is small proportional words, whose letters the screen's text loses, so a pause.
    shoot("80-paper-algorithm-source" if CELLS else "80-paper-drawn-no-latex", [*to_line(line_of(PAPER, "\\subsection{Algorithms}")),
                                      ["wait", 3.0]], PAPER,
          env={"PATH": "/usr/bin:/bin"}, expect="Gradient descent" if CELLS else None, **light)
    PAPER_CHANGES = to_line(line_of(PAPER, "\\section{Track changes}"))
    shoot("82-paper-changes-chips", [*PAPER_CHANGES, *command("Next Change"),
                                     ["until", "Suggestion 1 of 3"], ["wait", 0.5]], PAPER, **light)
    shoot("82-paper-changes-row", [["wait", 1.0], *command("show comments", F1),
                                   ["until", "3 suggestion"], *PAPER_CHANGES], PAPER, **light)

    # A window wider than a page is set: the page keeps to its reading width, in the middle,
    # and what's wider than that moves sideways inside it.
    WIDE_FILE = "docs/wide.md"
    with open(f"{ROOT}/{WIDE_FILE}", "w") as f:
        f.write(WIDE)
    wide = {"size": "200x50"}
    # Once its spelling has come back, which draws its dotted marks a moment after the page.
    spelled = [["wait", 1.0], ["settled", "spelling", 60]]
    shoot("160-reading-width", spelled, WIDE_FILE, **wide)
    # Spelling on a page in both renderers (#552). A state window isn't told what's still being
    # checked, so its marks are given their time.
    SPELLED = "docs/spelled.md"
    with open(f"{ROOT}/{SPELLED}", "w") as f:
        f.write("# Notes\n\nThis sentence has a mispelled word in it.\n\n- A list can be mispelled too\n")
    marks = [["wait", 6.0]]
    # Its words are painted, so the press is given its place.
    fixes = [*marks, ["right", *(ON("mispelled", 3) if CELLS else (50, 6))], ["until", "Add to Dictionary"]]
    for route in ("", "state-"):
        on = {"env": {"CELLIX_STATE": "on" if route else "off"}}
        shoot(f"177-{route}spelling", marks, SPELLED, **on)
        shoot(f"177-{route}spelling-menu", fixes, SPELLED, **on)
    shoot("177-state-spelling-menu-light", fixes, SPELLED, background="eff1f5", **on)
    # Save to Local on a file and Receive Files on a folder, in both renderers (#548).
    for route in ("", "state-"):
        on = {"env": {"CELLIX_STATE": "on" if route else "off"}}
        shoot(f"178-{route}file-menu", [["right", *ON("Cargo.toml")], ["until", "Save to Local"], ["wait", 0.4]],
              CODE_FILE, **on)
        shoot(f"178-{route}folder-menu", [["right", *ON("docs")], ["until", "Receive Files"], ["wait", 0.4]],
              CODE_FILE, background="eff1f5", **on)
    shoot("161-reading-width-across", [["wait", 1.0], ["tip", 100, 22 if CELLS else 19, 6], ["tip", 100, 29, 4],
                                       ["wait", 0.5]], WIDE_FILE, **wide)
    shoot("162-reading-width-note", spelled, NOTE_FILE, background="eff1f5", **wide)
    shoot("163-reading-width-paper", [["wait", 1.0]], PAPER, **wide)
    shoot("164-reading-width-sample", to_line(line_of(WRITING, "## Tables")), WRITING, **wide)
    # A table wider than the text and narrower than the window widens the page around it.
    WIDE_TABLE_FILE = "docs/wide-table.md"
    with open(f"{ROOT}/{WIDE_TABLE_FILE}", "w") as f:
        f.write(WIDE_TABLE)
    shoot("160-reading-width-wide-table", spelled, WIDE_TABLE_FILE, **wide)
    shoot("160-reading-width-wide-table-light", spelled, WIDE_TABLE_FILE, background="eff1f5",
          **wide)
    # A word picked in its last column, out past the text ("machine-wide", which the
    # screen's text can't name, being set in proportional letters): its buttons stand by it.
    shoot("160-reading-width-wide-table-select", [*spelled, ["double", *(ON("machine-wide", 2) if CELLS else (164, 13))], ["wait", 0.8]],
          WIDE_TABLE_FILE, **wide)
    # A narrow side pane with more tabs than it has room for: the one in front whole, the
    # others cut short (Comments to its mark, the first ◆ on the top row, so "+" keeps its
    # room), and one of those under the pointer.
    three_tabs = [*LIST_AGENTS, *command("show comments", F1), ["until", "No comments"],
                  *command("New Terminal"), ["wait", 1.5]]
    comments_mark = ON("◆", 0)
    shoot("165-pane-tabs-cut", three_tabs, CODE_FILE)
    shoot("166-pane-tabs-cut-hover", [*three_tabs, ["move", *comments_mark], ["wait", 1.2]],
          CODE_FILE)
    shoot("167-pane-tabs-cut-light", [*three_tabs, ["click", *comments_mark], ["wait", 0.6]],
          CODE_FILE, background="eff1f5")

    # The code view: fold chevrons and chips, sticky scroll, word wrap, bracket pairs. The
    # file opens with the gutter's chevrons in columns 32 and 33, its line n on row n + 1.
    VIEW_FILE = "src/scheduler.rs"
    with open(f"{ROOT}/{VIEW_FILE}", "w") as f:
        f.write(SCHEDULER)
    FOLD_KEYS = "\x1b[91;6u"
    at_line = lambda n: n + 1
    shoot("110-view-fold-hover", [["move", 38 if CELLS else 32, at_line(16)], ["wait", 0.4]], VIEW_FILE)
    # run_due folded first, then new above it, which leaves run_due's row where it was.
    folding = [["click", 60, at_line(16)], ["keys", FOLD_KEYS], ["click", 60, at_line(12)],
               ["keys", FOLD_KEYS], ["wait", 0.3]]
    shoot("111-view-folded", folding, VIEW_FILE)
    shoot("111-view-folded-hover", [*folding, ["move", 38 if CELLS else 32, at_line(11)], ["wait", 0.4]], VIEW_FILE)
    short = {"size": "120x24"}
    # Line 27 at the top, by Go to Line: sixteen notches of the wheel landed on another line
    # each run. There `match`'s last arm is first under `impl`, `run_due` and `while`, and
    # `match` (23) is pinned with them.
    shoot("112-view-sticky", [*to_line(27), ["wait", 0.8]], VIEW_FILE, **short)
    # Each scene opens the file where the last one left it, so these go to the top first.
    home = ["keys", "\x1b[1;5H"]
    shoot("113-view-wrap", [home, ["click", 60, at_line(5)], ["keys", "\x1bz"], ["wait", 0.4]], VIEW_FILE)
    shoot("114-view-brackets", [home, ["click", 59 if CELLS else 54, at_line(16)], ["wait", 0.3]], VIEW_FILE)
    shoot("115-view-light", [*to_line(27), ["wait", 0.8], ["move", 38 if CELLS else 32, 14], ["wait", 0.4]],
          VIEW_FILE, background="eff1f5", **short)
    # The cell tier isn't shot here: term.py keeps only Kitty graphics, so it would draw
    # nothing. The view tests in app/view_tests.rs check the cells.
    # Last, so the broken paper they leave open is in no other scene.
    # A failing run in a terminal, its output selected: the buttons that comment on it or ask
    # the agent about it, as by a selection in a file.
    # Each scene has a cache of its own, or the second rejoins the first one's shell.
    in_shell = lambda cache: {"XDG_CACHE_HOME": cache, "SHELL": "/bin/sh", "PS1": "$ ", "ENV": ""}
    caches = [tempfile.mkdtemp(prefix="cx") for _ in range(3)]
    def layout_scene(name, steps, state=False, **kwargs):
        with tempfile.TemporaryDirectory(prefix="cx") as cache:
            env=in_shell(cache)
            if state:
                env["CELLIX_STATE"] = "on"
            if name in ("247-layout-menu","247-state-layout-menu","252-layout-settings"):
                env["HOME"]=cache
                steps=[*command("Save Current Layout"), ["until","Save layout"],
                       ["keys","Review day\r"], ["gone","Save layout"], *steps]
            shoot(name, steps, CODE_FILE, env=env, **kwargs)
    two_shells = [*command("New Terminal"), ["wait", 0.6], *command("New Terminal"), ["wait", 0.6]]
    layout_scene("245-layout-drop", [*two_shells, ["press", ["Terminal"]], ["hold", 130, 35], ["until","Split Down"], ["wait", 0.4]], size="160x44")
    pair = [*two_shells, *command("Layout: Code and agents"), ["wait", 0.4]]
    layout_scene("246-layout-code", pair, size="180x48")
    layout_scene("247-layout-menu", [*pair, ["click", ["W A L", 4] if CELLS else ["▥", 0]], ["until","LAYOUTS"]], size="160x44")
    layout_scene("248-layout-light", pair, size="180x48",background="eff1f5")
    layout_scene("249-layout-narrow", pair, size="88x34")
    # The same panes in a window drawn from data.
    layout_scene("246-state-layout-code", pair, size="180x48", state=True)
    layout_scene("248-state-layout-light", pair, size="180x48", background="eff1f5", state=True)
    layout_scene("249-state-layout-narrow", pair, size="88x34", state=True)
    layout_scene("245-state-layout-drop", [*two_shells, ["press", ["Terminal"]], ["hold", 130, 35],
                                           ["until", "Split Down"], ["wait", 0.4]], size="160x44", state=True)
    layout_scene("247-state-layout-menu", [*pair, ["click", ["View", 1] if CELLS else ["▥", 0]],
                                           ["until", "LAYOUTS"]], size="160x44", state=True)
    layout_scene("251-state-layout-save", [*pair, *command("Save Current Layout"), ["keys", "Review day"],
                                           ["until", "Start the same agents"]], size="180x48", state=True)
    with tempfile.TemporaryDirectory(prefix="cx") as cache:
        shoot("250-layout-header", [*two_shells, *command("Layout: Agents"),
                                    ["until", "WORKSPACES"], ["until", "Changes"],
                                    ["move", ["▥", 0]], ["wait", 0.4]],
              CODE_FILE, size="190x44", env=in_shell(cache), expect="queue.")
    grid = [*two_shells, *command("Layout: Agents"), ["until", "WORKSPACES"], ["until", "main ●"],
            ["wait", 0.6]]
    for name, extra in (("256-layout-agents", {"size": "180x48"}),
                        ("256-layout-agents-light", {"size": "180x48", "background": "eff1f5"}),
                        ("256-layout-agents-narrow", {"size": "96x40"})):
        for state in (False, True):
            layout_scene(name.replace("256-", "256-state-") if state else name, grid, state=state, **extra)
    for name, light in (("255-layout-empty-pane", {}), ("255-layout-empty-pane-light", {"background": "eff1f5"})):
        with tempfile.TemporaryDirectory(prefix="cx") as cache:
            shoot(name, [*two_shells, *command("Layout: Agents"),
                         ["until", "WORKSPACES"], ["until", "Changes"], ["wait", 0.4]],
                  size="190x44", env=in_shell(cache), **light)
    layout_scene("251-layout-save", [*pair, *command("Save Current Layout"), ["keys","Review day"],["until","Start the same agents"]],size="180x48")
    # The filtered Settings page itself lists the Manage Layouts command.
    # Prove that the named layout has both actions after the palette closes.
    manage = command("Manage Layouts")[:-1]
    layout_scene("252-layout-settings", [*manage, ["until", "New workspaces start in"],
                 ["until", "Review day"], ["until", "Rename"], ["until", "Delete"]], size="180x48")
    failing = ("printf 'test refuses_once_full ... FAILED\\n\\nthread panicked at src/queue.rs:16:9:\\n"
               "assertion failed: queue.push(4).is_err()\\n  left: Ok(())\\n right: Err(Full)\\n'\r")
    selected = [["keys", CTRL("j")], ["wait", 1.5], ["keys", failing], ["wait", 1.0],
                ["drag", *OUTPUT_FROM, *OUTPUT_TO], ["wait", 0.5]]
    if CELLS:
        selected.append(["until", "Ask"])
    shoot("108-terminal-ask", selected, CODE_FILE, size="150x44", env=in_shell(caches[0]))
    # The same terminal in a window on the state route (#115): its side pane, drawn by the
    # window itself from the program's lines, beside the editor, dark and light.
    for name, light in (("108-terminal-state", {}), ("108-terminal-state-light", {"background": "eff1f5"})):
        with tempfile.TemporaryDirectory(prefix="cx") as cache:
            shoot(name, [["keys", CTRL("j")], ["wait", 1.5], ["keys", failing], ["wait", 1.0]],
                  CODE_FILE, size="150x44", env={**in_shell(cache), "CELLIX_STATE": "on"}, **light)
    # Back in the editor, shorter than its file: the caret's line marked, its number
    # emphasised, and the scrollbar's thumb in the pane's last column.
    for name, light in (("108-terminal-state-editor", {}),
                        ("108-terminal-state-editor-light", {"background": "eff1f5"})):
        with tempfile.TemporaryDirectory(prefix="cx") as cache:
            shoot(name, [["keys", CTRL("j")], ["wait", 1.5], ["keys", failing], ["wait", 1.0],
                         ["click", ["bounded queue"]], ["wait", 0.5]],
                  CODE_FILE, size="150x20", env={**in_shell(cache), "CELLIX_STATE": "on"}, **light)
    # Find in the file on the state route (1.33): the bar over the editor's top right, as the
    # frame route's, the server's matches marked and the one after the caret selected, at
    # 11-find's size to set beside it.
    for name, light in (("108-terminal-state-find", {}),
                        ("108-terminal-state-find-light", {"background": "eff1f5"})):
        with tempfile.TemporaryDirectory(prefix="cx") as cache:
            shoot(name, [["until", "bounded queue"], ["click", ["bounded queue"]], ["wait", 0.5],
                         ["keys", CTRL("f")], ["wait", 0.4], ["keys", "item"], ["until", " of "],
                         ["wait", 0.5]],
                  CODE_FILE, env={**in_shell(cache), "CELLIX_STATE": "on"}, **light)
    # Suggestions at the caret: a new line under the first, "lim" typed, and the list of what
    # completes it, on the state route as on frames (1.33).
    suggest = [["until", "bounded queue"], ["click", ["bounded queue"]], ["wait", 0.5],
               ["keys", "\x1b[F"], ["keys", "\r"], ["wait", 0.3], ["keys", "lim"], ["until", "word"],
               ["wait", 0.5]]
    for name, light in (("108-state-suggest", {}),
                        ("108-state-suggest-light", {"background": "eff1f5"})):
        with tempfile.TemporaryDirectory(prefix="cx") as cache:
            shoot(name, suggest, CODE_FILE, env={**in_shell(cache), "CELLIX_STATE": "on"}, **light)
    with tempfile.TemporaryDirectory(prefix="cx") as cache:
        shoot("108-frame-suggest", suggest, CODE_FILE, env=in_shell(cache))
    # Settings in a window on the state route (1.37): the page the server sent, where the
    # files stand and alone on its tab row, at 15-settings-appearance's size to set beside it.
    for name, light in (("108-terminal-state-settings", {}),
                        ("108-terminal-state-settings-light", {"background": "eff1f5"})):
        with tempfile.TemporaryDirectory(prefix="cx") as cache:
            shoot(name, [["until", "bounded queue"], *command("Open Settings"),
                         ["until", "Changes apply"], ["wait", 0.5]],
                  CODE_FILE, env={**in_shell(cache), "CELLIX_STATE": "on"}, **light)
    # Pasted line endings leave the box open with just the first line (#349).
    for box, steps, words in (
            ("commands", [["keys", "\x1b[112;6u"], ["until", PALETTE_UP]], "Duplicate Line"),
            ("line", [["keys", CTRL("l")], ["until", "Go to line"]], "12"),
            ("settings", [*command("Open Settings"), ["until", "Changes apply"]], "theme")):
        with tempfile.TemporaryDirectory(prefix="cx") as cache:
            shoot("349-state-paste-" + box,
                  [["until", "bounded queue"], *steps, ["paste", words + "\r\nIgnored"],
                   ["until", words], ["wait", 0.5]],
                  CODE_FILE, env={**in_shell(cache), "CELLIX_STATE": "on"},
                  expect="Go to line" if box == "line" else words)
    # A saved layout's Delete in Settings, which can't be undone, asks first, naming it; and a
    # press on a row whose list changed since it was drawn (another window deleted the layout,
    # here the library rewritten beside the program) does nothing and says so (#134, 1.43).
    # On the state route and on frames, at 252-layout-settings' size. Each has a HOME of its
    # own, whose library holds one saved layout.
    def saved_layout(home):
        folder = os.path.join(home, ".config", "cellix")
        os.makedirs(folder, exist_ok=True)
        library = os.path.join(folder, "layouts.json")
        with open(library, "w") as f:
            json.dump({"default": 0, "saved": [{"name": "Review day", "cuts": [], "width": None,
                       "height": None, "agents_view": False, "launches": []}]}, f)
        return library
    # Settings opened and filtered by typing, as a person would: a state window has no
    # Manage Layouts of its own yet (#173).
    settings_layouts = [["until", "bounded queue"], *command("Open Settings"),
                        ["until", "Changes apply"], ["keys", "layout"], ["until", "Review day"],
                        ["wait", 0.5]]
    for name, state, light in (("108-state-layout-delete", True, {}),
                               ("108-state-layout-delete-light", True, {"background": "eff1f5"}),
                               ("108-frame-layout-delete", False, {})):
        with tempfile.TemporaryDirectory(prefix="cx") as cache:
            saved_layout(cache)
            env = {**in_shell(cache), "HOME": cache, **({"CELLIX_STATE": "on"} if state else {})}
            shoot(name, [*settings_layouts, ["click", ["Delete"]],
                         ["until", "Delete the layout Review day?"], ["wait", 0.5]],
                  CODE_FILE, size="180x48", env=env, **light)
    # On frames only: a state window is sent the new list as soon as the file changes, and
    # redraws without the row before a press can come, so its refusal is a race too narrow to
    # picture; the server's tests hold a window's paint to prove it.
    for name, state, light in (("108-frame-layout-changed", False, {}),):
        with tempfile.TemporaryDirectory(prefix="cx") as cache:
            library = saved_layout(cache)
            env = {**in_shell(cache), "HOME": cache, **({"CELLIX_STATE": "on"} if state else {})}
            emptied = f"printf '%s' '{{\"default\":0,\"saved\":[]}}' > {shlex.quote(library)}"
            shoot(name, [*settings_layouts, ["run", emptied], ["click", ["Delete"]],
                         ["until", "changed since they were drawn"], ["wait", 0.5]],
                  CODE_FILE, size="180x48", env=env, **light)
    # Find's Replace (1.39): Ctrl+R opens the bar with its replace row, the words found and
    # what they become typed into it, on the state route as on frames.
    replace = [["until", "VecDeque"], ["wait", 0.3], ["keys", CTRL("r")], ["wait", 0.4],
               ["keys", "item"], ["until", " of "], ["keys", "\t"], ["keys", "slot"], ["wait", 0.5]]
    for name, light in (("108-state-replace", {}),
                        ("108-state-replace-light", {"background": "eff1f5"})):
        with tempfile.TemporaryDirectory(prefix="cx") as cache:
            shoot(name, replace, CODE_FILE, env={**in_shell(cache), "CELLIX_STATE": "on"}, **light)
    with tempfile.TemporaryDirectory(prefix="cx") as cache:
        shoot("108-frame-replace", replace, CODE_FILE, env=in_shell(cache))
    # Go to Line (#134): Ctrl+L asks at the palette's place, in the box both routes draw
    # (`palette::prompt_bar`), the line's number typed, on the state route as on frames.
    go_to_line = [["until", "VecDeque"], ["wait", 0.3], ["keys", CTRL("l")], ["until", "Go to line"],
                  ["keys", "12"], ["wait", 0.5]]
    for name, light in (("108-state-go-to-line", {}),
                        ("108-state-go-to-line-light", {"background": "eff1f5"})):
        with tempfile.TemporaryDirectory(prefix="cx") as cache:
            shoot(name, go_to_line, CODE_FILE, env={**in_shell(cache), "CELLIX_STATE": "on"}, **light)
    with tempfile.TemporaryDirectory(prefix="cx") as cache:
        shoot("108-frame-go-to-line", go_to_line, CODE_FILE, env=in_shell(cache))
    with tempfile.TemporaryDirectory(prefix="cx") as cache:
        shoot("108-frame-go-to-line-light", go_to_line, CODE_FILE, env=in_shell(cache), background="eff1f5")
    # Panes side by side, and a file or the side pane given the whole window (#134): what's
    # hidden is said on the status row, on the state route as on frames.
    settled = [["until", "VecDeque"], ["wait", 0.5]]
    split = [*settled, ["keys", "\x1c"], ["wait", 0.8]]
    full_file = [*settled, ["double", *ON("queue.rs", 2)], ["until", "hidden"], ["wait", 0.5]]
    full_pane = [*settled, ["keys", CTRL("j")], ["until", "⤢"], ["wait", 1.0], ["click", *ON("⤢", 0)],
                 ["until", "⤡"], ["wait", 1.0]]
    for route in ("state", "frame"):
        for light in (False, True):
            for what, steps, size in (("split", split, "150x44"), ("split-88", split, "88x30"),
                                      ("split-narrow", split, "45x30"),
                                      ("file-maximized", full_file, "150x44"),
                                      ("pane-maximized", full_pane, "150x44"),
                                      ("pane-maximized-84", full_pane, "84x30")):
                with tempfile.TemporaryDirectory(prefix="cx") as cache:
                    env = {**in_shell(cache), **({"CELLIX_STATE": "on"} if route == "state" else {})}
                    shoot(f"108-{route}-{what}" + ("-light" if light else ""), steps, CODE_FILE,
                          size=size, env=env, **({"background": "eff1f5"} if light else {}))
    # Comments and the terminal at the top right: over the files' tabs, on the side pane's row
    # with the terminal showing and then with Comments, and where the strip has words on cells.
    terminal = [*settled, ["keys", CTRL("j")], ["until", "⤢"], ["wait", 1.0]]
    comments = [*terminal, ["click", *ON("⤢", -6)], ["wait", 1.0]]
    hover = [*terminal, ["move", *ON("⤢", -6)], ["wait", 1.0]]
    # The sidebar's button on the files' row: with the sidebar put away, and its tip; and what
    # it brings back in a window too narrow for one beside the file.
    away = [*settled, ["keys", CTRL("b")], ["wait", 0.6], ["move", *ON("queue.rs", -4)], ["wait", 1.0]]
    drawer = [*settled, ["click", *ON("queue.rs", -4)], ["wait", 1.0]]
    for light in (False, True):
        for what, steps, size in (("corner", settled, "150x44"), ("corner-88", settled, "88x30"),
                                  ("corner-terminal", terminal, "150x44"),
                                  ("corner-terminal-wide", terminal, "170x44"),
                                  ("corner-comments", comments, "150x44"),
                                  ("corner-terminal-88", terminal, "88x30"),
                                  ("corner-hover", hover, "150x44"),
                                  ("sidebar-away", away, "88x30"),
                                  ("sidebar-drawer", drawer, "60x30"),
                                  ("corner-maximized", full_pane, "150x44")):
            with tempfile.TemporaryDirectory(prefix="cx") as cache:
                shoot(f"108-state-{what}" + ("-light" if light else ""), steps, CODE_FILE, size=size,
                      env={**in_shell(cache), "CELLIX_STATE": "on"},
                      **({"background": "eff1f5"} if light else {}))
        # More files than the strip holds, which stop short of them.
        many = ["README.md", "docs/PLAN.md", "Cargo.toml", ".gitignore"]
        with tempfile.TemporaryDirectory(prefix="cx") as cache:
            shoot("108-state-corner-crowded" + ("-light" if light else ""), settled, *many, CODE_FILE,
                  size="88x30", env={**in_shell(cache), "CELLIX_STATE": "on"},
                  **({"background": "eff1f5"} if light else {}))
    # Beside the code (#134): a line changed and one added, not saved, and the caret at
    # a bracket whose pair is marked, brackets coloured by how deep they stand. On both routes.
    margin = [*settled, ["keys", "// "], ["click", *ON("use std")], ["keys", "\x1b[F\r// Oldest first."],
              ["wait", 0.4], ["click", *ON("pub struct")], ["keys", "\x1b[F"], ["wait", 1.5]]
    for route in ("state", "frame"):
        for light in (False, True):
            for what, size in (("margin", "150x44"), ("margin-narrow", "56x30")):
                with tempfile.TemporaryDirectory(prefix="cx") as cache:
                    env = {**in_shell(cache), **({"CELLIX_STATE": "on"} if route == "state" else {})}
                    shoot(f"108-{route}-{what}" + ("-light" if light else ""), margin, CODE_FILE,
                          size=size, env=env, **({"background": "eff1f5"} if light else {}))
    # A path longer than its row, on both routes.
    for route in ("state", "frame"):
        with tempfile.TemporaryDirectory(prefix="cx") as scratch:
            cache = os.path.realpath(scratch)
            where = os.path.join(cache, "queue")
            deep = os.path.join(where, "services", "scheduling", "internal", "persistence", "migrations",
                                "retention", "policies")
            os.makedirs(deep)
            file = os.path.join(deep, "bounded_queue_retention.rs")
            with open(file, "w") as f:
                f.write("//! VecDeque\n")
            shoot(f"108-{route}-path-long", settled, file, size="92x24", cwd=where,
                  env={**in_shell(cache), **({"CELLIX_STATE": "on"} if route == "state" else {})})
    # File details (#195). Select the first heading before the body, on both routes.
    for route in ("state", "frame"):
        for heading in (False, True):
            with tempfile.TemporaryDirectory(prefix="cx") as cache:
                word_env = in_shell(cache)
                if route == "state":
                    word_env["CELLIX_STATE"] = "on"
                word_steps = [["until", "4 words"], ["wait", 0.5]]
                if heading:
                    word_steps += [["keys", "\x1b[1;2F"], ["until", "1 of 4 words"]]
                shoot(f"108-{route}-words" + ("-selected" if heading else ""),
                      [*word_steps, ["wait", 0.4]], "docs/PLAN.md", env=word_env, size="160x36",
                      expect="1 of 4 words" if heading else "4 words")
    # Review (#134): the title row says what the diff is compared with, and one with nothing to
    # show is a page that says so, on the state route as on frames, at three widths.
    review = [["until", "VecDeque"], ["wait", 0.3], ["keys", CTRL("g")]]
    with tempfile.TemporaryDirectory(prefix="cx") as clean:
        clean = os.path.join(os.path.realpath(clean), "queue")
        subprocess.run(["git", "clone", "-q", ROOT, clean], check=True, capture_output=True)
        # A frame's title leaves out what the diff is compared with where it has no room.
        for what, says, where in (
            ("review", {"state": "since the last commit", "frame": "Change 1"}, ROOT),
            ("review-empty", {"state": "show up here", "frame": "show up here"}, clean),
        ):
            for route in ("state", "frame"):
                for wide in (40, 88, 140):
                    for light in (False, True):
                        name = f"108-{route}-{what}-{wide}{'-light' if light else ''}"
                        with tempfile.TemporaryDirectory(prefix="cx") as cache:
                            env = {**in_shell(cache), **({"CELLIX_STATE": "on"} if route == "state" else {})}
                            # Cut short at 40 columns, so there the picture says what it says.
                            shoot(name, [*review, *([["until", says[route]]] if wide > 40 else [["wait", 2]]),
                                         ["wait", 0.6]],
                                  os.path.join(where, "src/queue.rs"), size=f"{wide}x40", cwd=where,
                                  env=env, **({"background": "eff1f5"} if light else {}))
    # Keep one of two equal blocks in a disposable repository (#270).
    for route in ("frame", "state"):
        for light in (False, True):
            scenes = [("kept", "140x40", [["click", *ON("Keep")], ["until", "Staged"]])]
            if route == "frame":
                scenes += [("unread", "140x32", []),
                           ("read-first", "140x32", [["click", *ON("Keep")], ["until", "Scroll to the hunk"]])]
            if route == "state":
                ask = [["click", *ON("Discard")], ["until", "Why discard"], ["keys", "obsolete"]]
                discard = [*ask, ["keys", "\r"], ["until", "Discarded"]]
                undo = [*discard, ["click", *ON("Undo")], ["until", "Process first item"]]
                scenes += [("ask", "140x40", ask), ("ask-narrow", "40x32", ask),
                           ("discarded", "140x40", discard), ("discarded-narrow", "40x32", discard),
                           ("undo", "140x40", undo)]
            for step, size, presses in scenes:
                name = f"108-{route}-review-{step}" + ("-light" if light else "")
                with tempfile.TemporaryDirectory(prefix="cx") as scratch:
                    cache = os.path.realpath(scratch)
                    where = os.path.join(cache, "queue")
                    os.makedirs(where)
                    path = os.path.join(where, "queue.txt")
                    block = "Check state\nRead queue\nTake item\nProcess item\nSave result\nUpdate count\nCheck again\n"
                    original = "VecDeque\n\nPrimary\n" + block + "\nSecondary\n" + block
                    with open(path, "w") as f:
                        f.write(original)
                    git(where, "init", "-q")
                    git(where, "add", "queue.txt")
                    git(where, "commit", "-qm", "Start")
                    with open(path, "w") as f:
                        replacement = "Process first item"
                        if step in ("unread", "read-first"):
                            replacement += "".join(f"\nCheck item {i}" for i in range(60))
                        f.write(original.replace("Process item", replacement, 1))
                    env = in_shell(cache)
                    if route == "state":
                        env["CELLIX_STATE"] = "on"
                        # Also exercise a press with a file list beside the diff.
                        with open(os.path.join(where, "z-note.txt"), "w") as f:
                            f.write("Another change\n")
                    else:
                        env["CELLIX_STATE"] = "off"
                    shoot(name, [*review, ["until", "Keep"], ["wait", 0.6], *presses, ["wait", 0.6]],
                          path, size=size, cwd=where, env=env, **({"background": "eff1f5"} if light else {}))
    # A secondary press on a web address a terminal printed: the link's menu under the
    # pointer, Open Link and Copy Link, on the state route as on frames. The command spells
    # the address apart, so only the output names it whole.
    link_menu = [["keys", CTRL("j")], ["wait", 1.5],
                 ["keys", "printf 'see https://%s now\\n' example.com/term/a\r"],
                 ["until", "https://example.com/term/a"],
                 ["right", ["https://example.com/term/a", 6]], ["until", "Copy Link"], ["wait", 0.5]]
    for name, light in (("108-state-link-menu", {}),
                        ("108-state-link-menu-light", {"background": "eff1f5"})):
        with tempfile.TemporaryDirectory(prefix="cx") as cache:
            shoot(name, link_menu, CODE_FILE, size="150x44",
                  env={**in_shell(cache), "CELLIX_STATE": "on"}, **light)
    with tempfile.TemporaryDirectory(prefix="cx") as cache:
        shoot("108-frame-link-menu", link_menu, CODE_FILE, size="150x44", env=in_shell(cache))
    shoot("108-terminal-ask-hover", [*selected, ["move", *OUTPUT_ASK], ["wait", 0.4]], CODE_FILE,
          size="150x44", env=in_shell(caches[1]))
    # Find, with the keyboard in the terminal: what it printed is searched and marked.
    found = [["keys", CTRL("j")], ["wait", 1.5], ["keys", failing], ["wait", 1.0], ["keys", CTRL("f")],
             ["wait", 0.4], ["keys", "queue"], ["wait", 0.5]]
    shoot("108-terminal-find", found, CODE_FILE, size="150x44", env=in_shell(caches[2]))
    # On to the first, which is on the row the bar stands over at the top of the terminal's
    # text: the terminal is drawn lower while Find is on it (#126).
    with tempfile.TemporaryDirectory(prefix="cx") as first:
        shoot("108-terminal-find-first", [*found, ["keys", "\r"], ["wait", 0.5]], CODE_FILE,
              size="150x44", env=in_shell(first))
    # The same on a window so short the terminal has no room for the bar, its air and the
    # match below them: it's drawn only as much lower as keeps the match in sight.
    with tempfile.TemporaryDirectory(prefix="cx") as short:
        shoot("108-terminal-find-first-short", [*found, ["keys", "\r"], ["wait", 0.5]], CODE_FILE,
              size="150x6", env=in_shell(short))
    # A script in a terminal says it's waiting for the person through OSC 7501, as any program
    # can: the Agents list and Notifications say so as they would an agent's.
    caches += [tempfile.mkdtemp(prefix="cx") for _ in range(2)]
    asks = ("printf 'deploying\\n\\033]7501;state=blocked:app=deploy:kind=question:"
            "msg=RGVwbG95IHRvIHByb2Q/\\033\\\\'\r")
    program = [["keys", CTRL("j")], ["wait", 1.5], ["keys", asks], ["wait", 1.0]]
    shoot("108-program-asks-agents", [*program, *LIST_AGENTS, ["wait", 0.5]], CODE_FILE,
          size="150x44", env=in_shell(caches[3]), expect="Deploy to prod?")
    shoot("108-program-asks-notifications", [*program, *SHOW_NOTIFICATIONS, ["wait", 0.6]], CODE_FILE,
          size="150x44", env=in_shell(caches[4]), expect="Deploy to prod?")
    # A command that runs on in a terminal: its tab is named after it, with a shell's mark, and
    # turns. The host looks every half second, and the tab waits a second before it says so.
    caches += [tempfile.mkdtemp(prefix="cx")]
    running = [["keys", CTRL("j")], ["wait", 1.5], ["keys", "sleep 60\r"], ["wait", 2.5]]
    shoot("108-terminal-running", running, CODE_FILE, size="150x44", env=in_shell(caches[5]),
          expect="sleep 60")
    # A right click on a web address a terminal printed: Open Link and Copy Link.
    caches += [tempfile.mkdtemp(prefix="cx")]
    # Worked out by the shell, so only what it prints says the whole address.
    printed = "printf 'Docs: https://example.com/queue/v%s\\n' $((1+1))\r"
    link = [["keys", CTRL("j")], ["wait", 1.5], ["keys", printed], ["until", "queue/v2"],
            ["wait", 0.5], ["right", ["example.com/queue/v2", 4]], ["wait", 0.6]]
    shoot("108-terminal-link-menu", link, CODE_FILE, size="150x44", env=in_shell(caches[6]),
          expect="Copy Link")
    for cache in caches:
        subprocess.run(["pkill", "-9", "-f", cache])
        shutil.rmtree(cache, ignore_errors=True)
    # At 84 columns a tree used to squeeze the terminal out while leaving it
    # focused. Only a shell running the command can print this whole line.
    for width in (84, 100):
        with tempfile.TemporaryDirectory(prefix="cx") as cache:
            typed = [["keys", CTRL("j")], ["wait", 1.5], ["keys", "printf 'answer %s\\n' $((6*7))\r"],
                     ["until", "answer 42"], ["wait", 0.5]]
            shoot(f"108-state-terminal-{width}", typed, CODE_FILE, size=f"{width}x34",
                  env={**in_shell(cache), "CELLIX_STATE":"on"}, expect="answer 42")
    with tempfile.TemporaryDirectory(prefix="cx") as cache:
        shoot("175-state-ports-compact", [*command("Show Ports"), ["until", "PORTS"], ["wait", 0.6]],
              CODE_FILE, size="64x34",
              env={**in_shell(cache), "CELLIX_STATE":"on", "CELLIX_TEST_FORWARDS":"8080:51080"},
              expect="nothing listens on 8080 yet")
    # The Ports tab: a dev server the workspace's terminal started, listed with the program and
    # tab that hold its port, and a forward of another port, as a window on an SSH machine has
    # (CELLIX_TEST_FORWARDS stands in: this terminal client forwards nothing). Each width as
    # it is, then with the pointer on a stop square, and in the light theme.
    forwards = "CELLIX_TEST_FORWARDS"
    for width, kind in (("170x44", "wide"), ("100x34", "narrow"), ("84x34", "narrowest")):
        for variant, look, pointer in (("", {}, False), ("-hover", {}, True),
                                       ("-light", {"background": "eff1f5"}, False)):
            caches += [tempfile.mkdtemp(prefix="cx")]
            # The same port in every scene, so pictures compare run to run; each scene ends
            # the server it started, so the next finds the port free.
            port = 5173
            # Serve only an empty scene folder. Use that unique path to end
            # just this listener, even if a different server owns the port.
            folder = tempfile.mkdtemp(prefix="ports-", dir=caches[-1])
            serve = (f"python3 -m http.server {port} --bind 127.0.0.1 "
                     f"--directory '{folder}' >/dev/null 2>&1 &\r")
            listed = [["keys", CTRL("j")], ["wait", 1.5], ["keys", serve], ["wait", 1.0],
                      *command("Show Ports"), ["until", "PORTS"], ["until", str(port)],
                      ["until", "51173"], ["gone", "nothing listens on 5173"]]
            # The pointer on the first row's stop square, which says what it does in a tip.
            if pointer:
                # The tip is painted, not in the screen's text.
                listed += [["move", *ON("\u25a0", 0)], ["until-painted", "Stop forwarding"]]
            listed.append(["wait", 0.6])
            env = {**in_shell(caches[-1]), forwards: f"{port}:51173,8080:51080"}
            shoot(f"175-ports-{kind}{variant}", listed, CODE_FILE, size=width, env=env,
                  expect="51173", **look)
            subprocess.run(["pkill", "-TERM", "-f", f"http.server {port} --bind 127.0.0.1 --directory {folder}"])
    # Nothing listens and nothing is forwarded: the list says what to do next.
    for variant, look, width in (("", {}, "170x44"), ("-light", {"background": "eff1f5"}, "100x34")):
        caches += [tempfile.mkdtemp(prefix="cx")]
        empty = [["wait", 1.0], *command("Show Ports"), ["until", "No ports yet"], ["wait", 0.6]]
        shoot(f"175-ports-empty{variant}", empty, CODE_FILE, size=width,
              env=in_shell(caches[-1]), expect="No ports yet", **look)
    for cache in caches[-11:]:
        subprocess.run(["pkill", "-9", "-f", cache])
        shutil.rmtree(cache, ignore_errors=True)
    # A paper that doesn't build: its problem in the list, the pointer on it.
    with open(f"{ROOT}/docs/broken.tex", "w") as f:
        f.write("\\documentclass{article}\n\\begin{document}\nHello \\wrongmacro{} world.\n\\end{document}\n")
    # A loaded machine can take over a minute to build, so this one gets longer.
    problems = [["wait", 2.0], BUILD, ["wait", 100], ["click", *PROBLEM_COUNT], ["wait", 0.6],
                ["move", *PROBLEM_ROW], ["wait", 0.4]]
    shoot("109-problem-ask", problems, "docs/broken.tex", size="170x44", timeout=130)
    git_scenes(scratch)
    source_limit_scenes(scratch)
    # Agent Context: a project with instructions that disagree and an import, a user's own
    # instructions and skill, and a session's transcript, all in the throwaway home.
    CONTEXT = (1, 8) if CELLS else (14, 0)  # the fifth view's icon
    ctx = os.path.realpath(f"{scratch}/service")
    os.makedirs(f"{ctx}/src")
    claude_home = f"{HOME}/.claude"
    ctx_files = {
        f"{ctx}/CLAUDE.md": "@AGENTS.md\n@docs/STYLE.md\n",
        f"{ctx}/AGENTS.md": "# Working here\n\n## Rules\n\n**Never run `cargo build`, `test` directly.** Use `harness/x`.\n",
        f"{ctx}/src/routes.rs": "pub fn routes() {}\n",
        f"{ctx}/.claude/agents/reviewer.md": "---\nname: reviewer\ndescription: Reviews a diff before it lands\n---\n",
        f"{ctx}/.claude/settings.json": '{"hooks": {"PreToolUse": [{"matcher": "Bash", "hooks": [{"type": "command", "command": "bash harness/guard.sh"}]}]}}',
        f"{claude_home}/CLAUDE.md": "# How I like to work\n\n- Run tests with `cargo test` before saying it's done.\n",
        f"{claude_home}/skills/browser/SKILL.md": "---\nname: terminal-browser\ndescription: A real browser in the terminal\n---\n",
    }
    for path, text in ctx_files.items():
        os.makedirs(os.path.dirname(path), exist_ok=True)
        with open(path, "w") as f:
            f.write(text)
    git(ctx, "init", "-q", "-b", "main")
    sessions = f"{claude_home}/projects/" + "".join(c if c.isalnum() else "-" for c in ctx)
    os.makedirs(sessions, exist_ok=True)
    transcript = [
        {"type": "attachment", "attachment": {"type": "instructions", "files": [
            {"path": f"{claude_home}/CLAUDE.md", "type": "User", "content": ctx_files[f"{claude_home}/CLAUDE.md"]},
            {"path": f"{ctx}/CLAUDE.md", "type": "Project", "content": ctx_files[f"{ctx}/CLAUDE.md"]},
            {"path": f"{ctx}/AGENTS.md", "type": "Project", "content": ctx_files[f"{ctx}/AGENTS.md"]}]}},
        {"type": "attachment", "attachment": {"type": "skill_listing",
            "content": "- terminal-browser: A real browser in the terminal\n- cellix:cellix-review: Read the user's comments"}},
        {"type": "api-request-shape", "shape": {"system": [{"type": "text", "text": "You are Claude Code. " * 1800}],
            "tools": [{"name": "Read", "description": "Reads a file. " * 3800}]}},
        {"type": "user", "message": {"content": "Add a refund route"}},
        {"type": "assistant", "message": {"model": "claude-opus-5-5", "content": [
            {"type": "tool_use", "id": "t1", "name": "Read", "input": {"file_path": f"{ctx}/src/routes.rs"}},
            {"type": "tool_use", "id": "t2", "name": "Read", "input": {"file_path": f"{ctx}/AGENTS.md"}}],
            "usage": {"input_tokens": 12, "cache_read_input_tokens": 118000}}},
        {"type": "user", "message": {"content": [
            {"type": "tool_result", "tool_use_id": "t1", "content": "x" * 56000},
            {"type": "tool_result", "tool_use_id": "t2", "content": "y" * 4000}]}},
    ]
    with open(f"{sessions}/s1.jsonl", "w") as f:
        f.write("".join(json.dumps(line) + "\n" for line in transcript))
    show_context = [["click", *CONTEXT], ["wait", 1.2]]
    shoot("81-context", show_context, cwd=ctx, size="150x44")
    shoot("81-context-hover", [*show_context, ["move", *ON("1 CLAUDE.md", 3)], ["wait", 0.3]], cwd=ctx, size="150x44")
    # Checks wrap to however many rows their words take, so they're folded out of the way.
    fold_checks = [["click", *ON("CHECKS")], ["wait", 0.3]]
    shoot("81-context-open", [*show_context, *fold_checks, ["click", *ON("↳ AGENTS.md", 3)], ["wait", 1.0]], cwd=ctx, size="150x44")
    # The agent's name at the head of the view, which lists the others.
    shoot("81-context-codex", [*show_context, ["click", *ON("Claude Cod")], ["wait", 1.2]], cwd=ctx, size="150x44")

    # The workspace's shared to-dos: a parent with its children, one item under way with its
    # active form, owners' marks and the done folded away, in the sidebar and in the drawer
    # beside an agent at a crowded width.
    def seed_todos(discussion=False):
        shutil.rmtree(f"{ROOT}/.cellix", ignore_errors=True)
        os.makedirs(f"{ROOT}/.cellix", exist_ok=True)
        events = [
            {"kind": "add", "at": 1, "id": "t1", "text": "Fix the comment order", "owner": "you", "source": "you"},
            {"kind": "describe", "at": 1, "id": "t1", "text": "The two lists disagree about tie order.\n\n- Sort by name, then by time\n- Keep the newest first"},
            {"kind": "add", "at": 2, "id": "t2", "text": "Read the sort code", "owner": "you", "source": "you", "parent": "t1"},
            {"kind": "set", "at": 3, "id": "t2", "state": "done"},
            {"kind": "add", "at": 4, "id": "t3", "text": "Swap the two lists", "owner": "you", "source": "you", "parent": "t1"},
            {"kind": "add", "at": 5, "id": "t4", "text": "Run the tests", "owner": "you", "source": "you", "parent": "t1"},
            {"kind": "add", "at": 6, "id": "t5", "text": "Run the tour", "owner": "Claude Code", "source": "claude:s1", "active": "Running the tour"},
            {"kind": "set", "at": 7, "id": "t5", "state": "doing"},
            {"kind": "add", "at": 8, "id": "t6", "text": "Add the export button", "owner": "Codex", "source": "codex:s2"},
            {"kind": "add", "at": 9, "id": "t7", "text": "Write the release notes", "owner": "Compiler", "source": "you"},
            {"kind": "add", "at": 10, "id": "t8", "text": "Read the existing tests", "owner": "you", "source": "you"},
            {"kind": "set", "at": 11, "id": "t8", "state": "done"},
            {"kind": "add", "at": 12, "id": "t9", "text": "Ask Claude about the sort", "owner": "Claude Code", "source": "claude:s1"},
            {"kind": "set", "at": 13, "id": "t9", "state": "done"},
        ]
        if discussion:
            events[0]["comment"] = {"file": CODE_FILE, "comment": 1}
            with open(f"{ROOT}/.cellix/threads.json", "w") as f:
                json.dump([{"id": 1, "file": CODE_FILE, "line": 1, "quote": "A bounded queue",
                            "text": "Which list decides the order?"}], f)
        # Real times, a minute apart from 09:00 on 30 November 2026, as a dialog says when
        # each was made: their order is what the list goes by.
        for event in events:
            event["at"] = 1_796_029_200_000 + event["at"] * 60_000
        with open(f"{ROOT}/.cellix/todos.jsonl", "w") as f:
            for event in events:
                f.write(json.dumps(event) + "\n")
    seed_todos()
    shoot("160-todos", [*command("Show To-dos"), ["wait", 0.5]], CODE_FILE, cellix=True)
    seed_todos()
    shoot("161-todos-drawer", [*LIST_AGENTS, *command("Show To-dos"), ["wait", 0.5]], CODE_FILE,
          size="100x30", cellix=True)
    # The person's Desktop beside a browser (0.39.2): about 70 columns, so docked, a terminal
    # under the file and To-dos over it as a drawer. The panels' icons lead the pane's header
    # and the line under its tabs runs its whole width.
    seed_todos()
    shoot("161-todos-drawer-docked", [*command("New Terminal"), ["wait", 1.5], *command("Show To-dos"),
                                      ["until", "Swap the two lists"], ["wait", 0.5]],
          CODE_FILE, size="70x44", cellix=True)
    shoot("162-todos-empty", [*command("Show To-dos")], CODE_FILE)
    state_todos = [*command("Show To-dos"), ["until", "Run the tests"], ["wait", 0.5]]
    todo_menu = [*state_todos, ["right", *ON("Fix the", 2)], ["until", "Open Discussion"]]
    discussion = [*todo_menu, ["click", *ON("Open Discussion")], ["until", "Which list"]]
    for name, steps, extra in [
        ("160-state-todo-menu", todo_menu, {}),
        ("160-state-todo-menu-light", todo_menu, {"background": "eff1f5"}),
        ("160-state-todo-menu-narrow", todo_menu, {"size": "58x34"}),
        ("160-state-todo-discussion", discussion, {"size": "154x44"}),
        ("160-state-todo-discussion-narrow", discussion, {"size": "58x34"}),
    ]:
        seed_todos(discussion=True)
        shoot(name, [*steps, ["wait", 0.4]], CODE_FILE, cellix=True, env={"CELLIX_STATE": "on"}, **extra)
    for name, steps, extra in [
        ("160-state-sidebar-todos", [["until", "A bounded queue"], ["click", *([1, 10] if CELLS else [17, 0])],
                                     ["until", "Run the tests"]], {}),
        ("160-state-sidebar-files", [*state_todos, ["click", 1, 0], ["wait", 0.4]], {}),
        ("160-state-todos", state_todos, {}),
        ("160-state-outline-back", [*state_todos, ["click", *ON("Show 1", 2)],
                                    ["until", "Read the sort"], *state_outline, *state_todos,
                                    ["until", "Read the sort"]], {}),
        ("160-state-todos-beside", [*command("Show Comments"), ["until", "Comments"],
                                    *state_todos, ["until", "No comments yet"]], {"size": "100x30"}),
        ("160-state-todos-tip", [*state_todos, ["move", *ON("Fix the comm", 2)], ["until", "comment order"]], {}),
        ("160-state-todos-tip-light", [*state_todos, ["move", *ON("Fix the comm", 2)], ["until", "comment order"]], {"background":"eff1f5"}),
        ("160-state-todos-light", state_todos, {"background": "eff1f5"}),
        ("160-state-todos-children", [*state_todos, ["click", *ON("Show 1",2)], ["until", "Read the sort"]], {}),
        ("161-state-todos-narrow", state_todos, {"size": "64x34"}),
        ("161-state-todos-docked", [*command("New Terminal"), ["wait", 1.5], *state_todos], {"size": "70x44"}),
    ]:
        seed_todos()
        shoot(name, [*steps, ["wait", 0.4]], CODE_FILE, cellix=True, env={"CELLIX_STATE":"on"}, **extra)
    shoot("162-state-todos-empty", [*command("Show To-dos"), ["until","TO-DOS"], ["wait", 0.5]],
          CODE_FILE, env={"CELLIX_STATE":"on"})
    # Give on the row under the pointer, and its menu: the open tabs, a new agent of each kind,
    # and with a harness its lead and roles (to-do #58).
    give_row = [*state_todos, ["move", *ON("Add the export")], ["until", "Give"]]
    give_arrow = [["click", *ON("▾", 0, 0, -1)], ["until", "NEW"]]
    for name, steps, extra in [
        ("160-state-todo-give", give_row, {}),
        ("160-state-todo-give-menu", [*give_row, *give_arrow], {}),
        ("160-state-todo-give-menu-light", [*give_row, *give_arrow], {"background": "eff1f5"}),
    ]:
        seed_todos()
        shoot(name, [*steps, ["wait", 0.4]], CODE_FILE, cellix=True, env={"CELLIX_STATE": "on"}, **extra)
    seed_todos()
    shoot("160-todos-give", [*command("Show To-dos"), ["wait", 0.5], ["move", *ON("Add the export")],
                             ["until", "Give"], ["wait", 0.4]], CODE_FILE, cellix=True, expect="Give")
    seed_todos()
    shoot("160-todos-give-menu", [*command("Show To-dos"), ["wait", 0.5], ["move", *ON("Add the export")],
                                  ["until", "Give"], ["click", *ON("▾", 1, 0, -1)], ["until", "NEW"], ["wait", 0.4]],
          CODE_FILE, cellix=True, expect="NEW")
    seed_todos()
    shoot("163-todos-light", [*command("Show To-dos"), ["wait", 0.5]], CODE_FILE, cellix=True,
          background="eff1f5")
    # A to-do's dialog: its title, its owner and id, and what it's about, with the marks in
    # their own row over its buttons.
    shoot("164-todo-dialog",
          [*command("Show To-dos"), ["wait", 0.5], ["click", *ON("Fix the")],
           ["until", "Description"], ["wait", 0.4]],
          CODE_FILE, cellix=True)
    # A long description opens at its start; the wheel over its box scrolls it, with a thumb
    # at its right saying where it stands.
    seed_todos()
    long = "\n".join(f"Step {n}: check the region filter." for n in range(1, 13))
    with open(f"{ROOT}/.cellix/todos.jsonl", "a") as f:
        f.write(json.dumps({"kind": "describe", "at": 14, "id": "t1", "text": long}) + "\n")
    shoot("164-todo-dialog-long",
          [*command("Show To-dos"), ["wait", 0.5], ["click", *ON("Fix the")],
           ["until", "Step 1:"], ["wait", 0.4]],
          CODE_FILE, cellix=True, expect="Step 1:")
    seed_todos()
    with open(f"{ROOT}/.cellix/todos.jsonl", "a") as f:
        f.write(json.dumps({"kind": "describe", "at": 14, "id": "t1", "text": long}) + "\n")
    shoot("164-state-todo-scrolled",
          [*state_todos, ["click", *ON("Fix the")], ["until", "Step 1:"],
           ["wait", 0.4], ["wheel", *ON("Step 2:", 10), 4], ["wait", 0.4]],
          CODE_FILE, cellix=True, env={"CELLIX_STATE": "on"}, expect="Step 9:")
    shoot("164-todo-dialog-scrolled",
          [*command("Show To-dos"), ["wait", 0.5], ["click", *ON("Fix the")],
           ["until", "Step 1:"], ["wait", 0.4], ["wheel", *ON("Step 2:", 10), 4], ["wait", 0.4]],
          CODE_FILE, cellix=True, expect="Step 9:")
    # A narrow sidebar cuts the row short; the pointer over it shows the whole title, its id
    # and its owner.
    seed_todos()
    # The tip's words are painted, not in the cells, so the scene waits on the view and the
    # picture shows the tip.
    # The fold mark took a column from the parent's title at this width, so the place is
    # found by the words all three remainders keep.
    shoot("165-todo-title-tip",
          [*command("Show To-dos"), ["wait", 0.5], ["move", *ON("Fix the")],
           ["wait", 0.8]],
          CODE_FILE, size="100x30", cellix=True)

    # Every priority's mark, on rows sorted by it within their state, and the numbers before
    # the titles: the list's look in both themes.
    def seed_priorities():
        seed_todos()
        picks = [("t1", "high"), ("t3", "urgent"), ("t4", "low"), ("t5", "medium"),
                 ("t6", "urgent"), ("t7", "low")]
        with open(f"{ROOT}/.cellix/todos.jsonl", "a") as f:
            for at, (id, priority) in enumerate(picks):
                event = {"kind": "priority", "at": 20 + at, "id": id, "priority": priority}
                f.write(json.dumps(event) + "\n")
    seed_priorities()
    shoot("166-todo-priorities", [*command("Show To-dos"), ["wait", 0.5]], CODE_FILE, cellix=True)
    seed_priorities()
    shoot("167-todo-priorities-light", [*command("Show To-dos"), ["wait", 0.5]], CODE_FILE,
          cellix=True, background="eff1f5")
    # The dialog with the page's toolbar inside its description's box, its priority picked:
    # light, narrow (the bar folding into its More), and narrow light; then its heading menu
    # open over it.
    open_dialog = [*command("Show To-dos"), ["wait", 0.5], ["click", *ON("Fix the")],
                   ["until", "Description"], ["wait", 0.4]]
    seed_priorities()
    shoot("168-todo-dialog-light", open_dialog, CODE_FILE, cellix=True, background="eff1f5")
    # Narrow, the sidebar gives way, so the keyboard's list opens the first to-do.
    by_list = [*command("Open a To-do"), ["until", "Run the tour"], ["keys", "\r"],
               ["until", "Description"], ["wait", 0.4]]
    seed_priorities()
    shoot("169-todo-dialog-narrow", by_list, CODE_FILE, size="58x34", cellix=True)
    seed_priorities()
    shoot("170-todo-dialog-narrow-light", by_list, CODE_FILE, size="58x34", cellix=True,
          background="eff1f5")
    # Tab to the description, Tab to its toolbar, whose first tool is the heading menu.
    seed_priorities()
    shoot("171-todo-dialog-heading-menu", [*open_dialog, ["keys", "\t\t\r"], ["wait", 0.5]],
          CODE_FILE, cellix=True)
    # Use the task toolbar by keyboard. At 58 columns its twelfth step opens More.
    def task_tool(index, wait):
        return [*open_dialog, ["keys", "\t\t" + "\x1b[C" * index + "\r"], ["until", wait]]
    pictures = task_tool(12, "From This Project")
    small = {"size": "58x34"}
    light = {"background": "eff1f5"}
    for suffix, steps, extra in [
        ("heading", task_tool(0, "Heading 2"), {}),
        ("formula", task_tool(10, "Fraction"), {}),
        ("table", task_tool(11, "3 rows, 3 columns"), light),
        ("picture", pictures, {}),
        ("diagram", task_tool(13, "Flowchart"), light),
        ("picture-list", [*pictures, ["click", *ON("From This Project")], ["until", "loss.png"]], {}),
        ("path", [*pictures, ["click", *ON("Type a Path")], ["until", "Picture path"]], light),
        ("more", task_tool(12, "Divider"), small),
        ("table-narrow", task_tool(11, "3 rows, 3 columns"), small),
        ("formula-narrow", task_tool(10, "Fraction"), {**small, **light}),
        ("diagram-narrow", [*task_tool(12, "Divider"), ["click", *ON("Diagram")],
                             ["until", "Flowchart"]], small),
    ]:
        seed_priorities()
        shoot("171-state-task-" + suffix, [*steps, ["wait", 0.4]], CODE_FILE, cellix=True,
              env={"CELLIX_STATE": "on"}, **extra)
    # Delete at the foot's left, pressed: the foot asks in place, by the to-do's number and
    # its sub-tasks, with a red-outlined Delete and Keep it. Dark, light and narrow; then the
    # keyboard on Delete, four Tabs on from the title.
    # Half a row up: the foot's buttons are drawn lifted off the row their words are in.
    ask = [["click", *ON("Delete", 2, -0.5)], ["until", "Keep it"], ["wait", 0.4]]
    seed_priorities()
    for name, steps, extra in [
        ("164-state-todo-picker", [*command("Open a To-do"), ["until", "Run the tour"]], {}),
        ("164-state-todo-picker-light", [*command("Open a To-do"), ["keys", "sort"],
                                         ["until", "Read the sort code"]], {"background": "eff1f5"}),
        ("169-state-todo-picker", [*command("Open a To-do"), ["until", "Run the tour"]], {"size": "58x34"}),
        ("169-state-todo-picked", by_list, {"size": "58x34"}),
        ("164-state-todo-give-menu", [*open_dialog, ["keys", "\t" * 8 + "\r"], ["until", "NEW"]], {}),
        ("164-state-todo-give-menu-narrow", [*open_dialog, ["keys", "\t" * 8 + "\r"], ["until", "NEW"]],
                                             {"size": "58x34", "background": "eff1f5"}),
        ("164-state-todo-edit", open_dialog, {}),
        ("164-state-todo-new", [*state_todos, ["click", *ON("Add a To-do",3)], ["until", "New To-do"]], {}),
        ("168-state-todo-light", open_dialog, {"background":"eff1f5"}),
        ("169-state-todo-narrow", open_dialog, {"size":"58x34"}),
        ("170-state-todo-narrow-light", open_dialog, {"size":"58x34","background":"eff1f5"}),
        ("172-state-todo-delete", [*open_dialog,*ask], {}),
        ("172-state-todo-delete-light", [*open_dialog,*ask], {"background":"eff1f5"}),
        ("172-state-todo-delete-narrow", [*open_dialog,*ask], {"size":"58x34"}),
    ]:
        seed_priorities()
        shoot(name, [*steps, ["wait",0.4]], CODE_FILE, cellix=True, env={"CELLIX_STATE":"on"}, **extra)
    seed_priorities()
    shoot("172-todo-delete-ask", [*open_dialog, *ask], CODE_FILE, cellix=True)
    seed_priorities()
    shoot("172-todo-delete-ask-light", [*open_dialog, *ask], CODE_FILE, cellix=True,
          background="eff1f5")
    seed_priorities()
    shoot("172-todo-delete-ask-narrow", [*by_list, *ask], CODE_FILE, size="58x34", cellix=True)
    seed_priorities()
    shoot("172-todo-delete-focus", [*open_dialog, ["keys", "\t\t\t\t"], ["wait", 0.5]],
          CODE_FILE, cellix=True)

    # Programs with no built-in mark show these four initials in their tabs; the Agents view
    # lists work elsewhere, so the tabs are where they're seen.
    # The prompt is the scene's own: the screen's text drops the blank after "$ ", and the
    # editor's toolbar ends in a "$" of its own, so "$ " waited for a space no row keeps.
    names = ("check", "index", "join", "watch")
    programs = " && ".join(f"'{binary}' agent run --name {name} /bin/sleep 60" for name in names)
    started = [["keys", CTRL("j")], ["until", "sh$"],
               ["keys", programs + " && printf 'Badges %s\\n' ready\r"], ["until", "Badges ready"]]
    shoot("166-program-monograms",
          [*started, *LIST_AGENTS, ["until", "C  I  J  W"]],
          CODE_FILE, size="180x44", env={"PS1": "sh$ "})

    # Section 4, end to end in the exercise: the author takes Claude's correction, and the
    # turn that proposed it says so in the task's history.
    shoot("167-task-decision",
          [*command("try a document review"), ["until", "suggests a rewrite"], ["wait", 0.6],
           ["click", ["Accept Rewrite"]], ["wait", 0.8],
           *command("agent task"), ["until", "Accepted the rewrite"], ["wait", 0.6]],
          size="150x46")

    # The Project setup page: the questions, the team, the Review, and an existing project's
    # first screen, each wide and narrow, the Review in both themes too.
    question = "What should this project deliver?"
    shoot("230-project-harness-setup", [*command("Harness: Set up project"), ["until", question]],
          CODE_FILE, cwd=ROOT, size="150x44", expect=question)
    setup_scenes(scratch, binary)
    refused_approval_scenes(scratch, binary)
    science_scene = "256-harness-science-strategy"
    if not os.environ.get("TOUR_ONLY") or science_scene in os.environ["TOUR_ONLY"].split(","):
        research = os.path.join(scratch, "baseline-study")
        os.makedirs(research)
        with open(os.path.join(research, "PLAN.md"), "w") as plan:
            plan.write("# Baseline comparison\n")
        shoot(science_scene,
              [*command("Harness: Set up project"), ["until", question],
               ["keys", "Reproduce the baseline ranking metric"], ["click", ["Science"]],
               ["until", "Publication"], ["click", ["Publication"]], ["click", ["Next"]],
               ["until", "Who leads the work?"], ["click", ["Next"]],
               ["until", "The harness for baseline-study"]],
              "PLAN.md", cwd=research, size="150x58" if CELLS else "150x44", expect="A reviewer who didn't write it agrees")
    shoot("238-workspace-harness-choice",
          [*command("Open Folder as a Workspace"), ["until", "Folder or path"],
           ["keys", "./new-harness-project"], ["until", "Set up a project harness"]],
          CODE_FILE, cwd=ROOT, size="100x36", expect="Set up a project harness")
    adopt = os.path.join(scratch, "adoption-example")
    os.makedirs(adopt, exist_ok=True)
    with open(os.path.join(adopt, "AGENTS.md"), "w") as instructions:
        instructions.write("# Project instructions\nKeep the existing calibration protocol.\n")
    # No proposal yet: 240 writes one into the same folder.
    for old in ["cellix-harness.json", ".cellix/harness.json"]:
        if os.path.exists(os.path.join(adopt, old)):
            os.remove(os.path.join(adopt, old))
    shoot("239-compass-adopt-harness",
          [*command("Show Compass"), ["until", "Preview project brief"],
           ["click", ["Preview project brief"]], ["until", "No harness"],
           ["click", ["Set up"]], ["until", "Answer the questions"]],
          "AGENTS.md", cwd=adopt, size="150x44", expect="Answer the questions")
    if not os.environ.get("TOUR_ONLY") or "240-compass-untracked-brief" in os.environ["TOUR_ONLY"].split(","):
        os.makedirs(os.path.join(adopt, ".cellix"), exist_ok=True)
        with open(os.path.join(adopt, ".cellix", "harness.json"), "wb") as proposal:
            subprocess.run([binary, "harness", "preview", "--objective", "Review samples offline",
                            "--module", "engineering"], stdout=proposal, check=True)
        shoot("240-compass-untracked-brief",
              [*command("Show Compass"), ["until", "Preview project brief"],
               ["click", ["Preview project brief"]], ["until", "Review samples offline"],
               ["click", ["More"]], ["until", "Acceptance criteria"]],
              "AGENTS.md", cwd=adopt, size="150x44", expect="Read-only workspace preview")
    if not os.environ.get("TOUR_ONLY") or "244-compass-standard-project-page" in os.environ["TOUR_ONLY"].split(","):
        standard = os.path.join(scratch, "archive-import")
        os.makedirs(standard)
        with open(os.path.join(standard, "PLAN.md"), "w") as plan:
            plan.write("# Import plan\n\n## Objective\nReconcile both ledgers before publishing totals.\n")
        compass_home([], track=False)
        shoot("244-compass-standard-project-page",
              [*command("Show All Projects"), ["until", "Open brief"],
               ["click", *ON("Open brief")], ["until", "Project brief"],
               ["until", "Reconcile both ledgers"]], "PLAN.md", cwd=standard, size="100x40",
              expect="Read-only workspace preview")
    lead_review = os.path.join(scratch, "lead-review")
    os.makedirs(lead_review, exist_ok=True)
    lead_scene = "247-harness-lead-start"
    if not os.environ.get("TOUR_ONLY") or lead_scene in os.environ["TOUR_ONLY"].split(","):
        os.makedirs(os.path.join(lead_review, ".cellix"), exist_ok=True)
        with open(os.path.join(lead_review, ".cellix", "harness.json"), "wb") as proposal:
            subprocess.run([binary, "harness", "preview", "--objective", "Inspect pressure readings",
                            "--criterion", "Flag the failed sensor", "--lead", "claude"],
                           stdout=proposal, check=True, cwd=lead_review)
        shoot(lead_scene, [*command("Harness: Set up project"), ["until", "Approve"]],
              ".cellix/harness.json", cwd=lead_review, size="118x44",
              expect="Draft saved, not approved")
    # Approved while another start holds the lead's opening: the page says that it may be running.
    unclear_scene = "368-setup-approve-lead-unclear"
    if not os.environ.get("TOUR_ONLY") or unclear_scene in os.environ["TOUR_ONLY"].split(","):
        busy = os.path.join(scratch, "pressure-log")
        os.makedirs(os.path.join(busy, ".cellix"))
        with open(os.path.join(busy, ".cellix", "harness.json"), "wb") as proposal:
            subprocess.run([binary, "harness", "preview", "--objective", "Inspect pressure readings",
                            "--criterion", "Flag the failed sensor", "--lead", "claude"],
                           stdout=proposal, check=True, cwd=busy)
        approvals = HOME
        for part in (".config", "cellix", "harness-revisions"):
            approvals = os.path.join(approvals, part)
            os.makedirs(approvals, mode=0o700, exist_ok=True)
        with open(os.path.join(approvals, approval_key(busy) + ".opening"), "w") as held:
            os.chmod(held.name, 0o600)
            fcntl.flock(held, fcntl.LOCK_EX)
            shoot(unclear_scene,
                  [*command("Harness: Set up project"), ["until", "Approve"],
                   ["click", *FOOT("Approve")], ["until", "may be running"], ["wait", 0.4]],
                  ".cellix/harness.json", cwd=busy, size="118x44", expect="may be running")
    compass_scenes(scratch)

if FAILED:
    print(f"{len(FAILED)} of {len(SHOT) + len(FAILED)} scenes failed: {', '.join(FAILED)}", flush=True)
    sys.exit(1)
