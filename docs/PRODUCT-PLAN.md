# Cellix product plan

Approved sequencing · 27 November 2026

**Proposed goal.** Authors can revise drafts with agents. Reviewers can evaluate someone else’s document, request evidence and return anchored feedback. Both can resume at the exact passage needing a decision. Both roles carry equal weight.

**Delivery order.** One implementation session owns the whole plan: the Claude Code (DeepSeek) session that built the To-do work, now the sole implementer for sections 1–5 after the parallel implementers stopped. The performance instrumentation, program badges, Agent Task header, project-command naming and their tests and scenes they left are integrated on `implementation/document-release`, reviewed and gated here. Sections 1–3 are finished and verified first — with their screenshots read, in both themes where the surfaces reach, and the measured evidence for section 2 taken on this machine — then section 4, then section 5, each in subtasks with a verified commit apiece. A partial release is not published: the entire scope ships together. The measurements, screenshots and competitor comparisons are in the [product review](PRODUCT-REVIEW.md).

## 1. Make shared Tasks and To-dos dependable

- Bind Open, Remove and Copy ID to the selected to-do’s stable ID. A menu can stay open while another agent changes the list.
- Save only fields the author edited. Keep a concurrent agent rename when the author changes the description. Surface same-field conflicts and make a failed save safe to retry.
- Make the parent checkbox, CLI and sidebar agree after the children are completed individually. Accept the displayed ID when pasted into a command, and copy an unambiguous ID.

**Acceptance.** Open B’s menu, have an agent remove A above it, then remove B. C must survive. In a second test, edit B’s Markdown description while an agent renames B. Reopen the workspace and verify both edits. Repeat a failed create and verify that exactly one item exists.

## 2. Keep the foreground responsive while agents work

The first hidden writer delivered 203 and 258 of 600 expected updates in two working-tree runs. Both missed the existing 70% threshold. Measure producer writes, PTY reads, session-host delivery and UI consumption against a bare PTY control before choosing a fix.

Add input-to-visible-response measurements for typing in a paper, selecting a passage, opening a to-do and scrolling while four agents print. Include a 5,000-item list and a small list backed by a long event history.

**Acceptance.** Every writer clears the existing threshold on repeated runs, queued output stays bounded, and local p95 input-to-visible-response is at most 50 ms on the agreed reference machine. Record p99 and worst stalls. Report SSH results separately with the measured round-trip time.

## 3. Fix the small visual defects people encounter every day

- Center the visible letter inside the program badge. In the reported screenshot the C has about 3 px of left padding and 6 px of right padding. Test C, I, J and W at several cell sizes and row heights.
- Give the To-do formatting toolbar its own space below the description border. Expose the full title and owner from a narrow sidebar using either mouse or keyboard.
- Wrap the narrow Agent Task header so the task name and approval state remain readable. Rename **Run Task…** to **Run Project Command…** and retain the old search term in the palette.

**Acceptance.** Review actual screenshots at narrow and normal widths, in light and dark themes. Centered badge initials have opposing padding within one device pixel. Click the center and edges of raised controls. Repeat the workflow using keyboard input on the cell tier.

## 4. Connect the document review from start to finish

Use a sample methods section in which an agent changes the reported sample size. From the Inbox, open the changed sentence, follow its cited table, return to the sentence and ask for a correction. Let the author turn that comment into a linked to-do. When the agent replies, show the proposed wording beside the passage and record the author’s decision in the turn history.

Offer this as a local **Try a document review** exercise with a prepared agent response. Keep one unresolved comment so the reviewer can quit, reopen the project and resume at its passage.

**Acceptance.** At least four of five first-time users complete the exercise without assistance in three minutes. Each can identify the accepted change, the evidence they checked and the remaining decision. Test an author accepting a correction and an independent reviewer returning feedback. Record outcomes separately for each role and include both mouse-first and keyboard-first users.

## 5. Prove professional writing and handoff

Use one Markdown report and one multi-file LaTeX paper to exercise reading, editing, references, tracked changes and export. Compare the intended edit against the saved source. Follow a citation and return to the same paragraph. Search an older agent transcript for evidence before the current 16 MB tail.

Deliver all three handoffs together: a paper with citations, a shared document with anchored comments and an editable Word file with tracked changes. Open each result in its recipient application and verify the citation, anchor or tracked change. Exercise the shared-document path with one real provider. Select the second of two identical sentences, post a comment, then move the passage in the remote document. Verify where the comment landed and recover cleanly if the passage is ambiguous.

**Acceptance.** Unrelated source survives save and reopen. Equations, footnotes and references survive the supported exports. Full-history Find locates an early match and can be cancelled. Retrying a remote post after a lost response leaves exactly one comment on the intended passage or an explicit conflict for the reviewer.

## Approved release decisions

1. **Primary users.** Authors and reviewers have equal priority. Both workflows are release requirements.
2. **Sequence.** Sections 1–3 may proceed in parallel. Complete them before implementing section 4, then implement section 5.
3. **Release scope.** Release all five sections and the three document handoffs together.
