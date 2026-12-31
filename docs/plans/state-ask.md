# Ask about selected words in a state window (#504)

## Opening the card

With wire 1.107 negotiated, offer Ask beside Comment on text, pages and
sheets. Use the same card drawing and hits as frames in cellix-components.
Open the field and quick choices locally. Only submission starts a job.
With either peer older, keep the existing controls and exchange no Ask
messages.

Bind the card to the pane, file, revision and byte range presented with
the bar. Recheck them on press. Send a new question with the document id
in `Act.target`, its revision in `Act.revision`, and the half-open UTF-8 byte
range and question in `Action::Ask`. The turn id is `Act.serial` within this
connection. Check the asking link's watch, file, exact revision and byte
boundaries as for Mention. Read the selected bytes from the host buffer.
On refusal say why and keep the typed question.

## One side conversation per document

Use the frame's agent choice, prompt preparation and read-only
`ask::start` runner, including its environment and `CELLIX_SIDE_QUESTION`.
Use the same missing-agent and sign-in messages and offer Open Integrations.
Allow one running question per link and four state runs per host. Explain
when all slots are busy.

Share `side_kept` and `asks.json` with frames. Resume the document's saved
session for the same CLI. Compare `ask::version` to decide whether to
resend the document. Retry a forgotten session once afresh as frames do.
If another window or frame is using the conversation, start fresh and
leave its saved session alone.

An edit after submission leaves the answer streaming and the card usable.
Follow Up names only the file and that link's last turn, with the new
question. Continue in that session even if the selection or text changed.

## Private delivery

Keep `ask::Running` on the asking link. Only it receives `Change::Ask`,
with the turn, byte offset and progress, append, replacement, completion
or failure. Keep CLI session ids on the host. Coalesce updates per batch.
For a slow reader retain the latest answer and a cursor, replacing from
zero if the prefix changes. Send UTF-8 pieces up to 16 KiB, then completion.

Limit selection, question and answer to 1 MiB, 8 KiB and 256 KiB respectively.
Reject oversized inputs before launch. Stop on answer overflow and explain
the limit. Keep the 240-second timeout. Stop uses `CancelAsk` for this
link's matching turn only. Dismissal, file closure and disconnect stop
the run and release its slot. Ignore late events. Never replay on reconnect.

## Delivery and tests

A covers the field, quick questions, streaming, Stop, Copy, Follow Up,
Try Again and Dismiss. B adds Preview, asking in a copy of the working
conversation and Make a Comment, which names the turn and uses the host's
answer. Terminal output and PDFs, including Keep in Notes, remain outside
this piece.

Use fake CLIs and two StateClients to test private delivery, concurrent
sessions, resume, editing during a run, cancellation, limits, close,
reconnect and a slow reader. Check the 1.107 golden and silence on 1.106.
