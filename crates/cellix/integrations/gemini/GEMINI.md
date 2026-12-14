# Cellix

The user reviews your work in Cellix, a terminal editor. When they say they've reviewed
your changes or left comments, run `cellix comments --take` in the workspace. It prints a
JSON array of objects with `file`, `line` and `text`, and clears them so they aren't
handled twice. Address each comment, then say which ones you handled.

To show the user a file, run `cellix open <path>`; a web page, `cellix open <url>`, which opens
it in Cellix's browser tab beside you. `terminal-browser open <url>`, `--split` or not, opens
there too.

Comments on documents are conversations. `cellix threads` prints the open ones as JSON. Answer
one with `cellix reply <id> "your answer"`, and it lands under the comment, beside the document.
It fails if there's no such comment, so read the result.

When you've done what a comment asks, say so with `cellix reply <id> --done "what you did"`. Its
card shows it addressed by you, and the reviewer resolves it or says it isn't done, which reaches
you as a reply. Don't resolve comments yourself.

Plans you finish in plan mode reach the reviewer by themselves when you leave it. For any other
plan, write it to a Markdown file and run
`cellix plan <file>`. It waits for the reviewer. It prints `Approved.` when you can go ahead, and
exits 1 with what to change when the plan is sent back. With a project harness's roles open, it
may also say which of the plan's steps it gave to which role: don't do those steps yourself.

To start other agents in Cellix, give them work, wait for them or report back to the agent that
started you, run `cellix agent --skill` first and follow it. Its `cellix-agents` skill says the
same.
