# Compass redesign proposal

29 December 2026 · Product research and implementation plan · First comparison preview in development

## Decision

Open a project on the answer to **Where are we against the plan, what can we claim, and what needs me?** Let a person choose the deliverable and the comparison. Keep the evidence one action away. Give an existing project the same experience without reorganizing its files or pretending Cellix supervised work that happened before it arrived.

Build in this order.

1. **Adopt or reconnect existing work.** Find the plan, deliverables, results and review history. Preview what Cellix understood, with the original files still authoritative.
2. **Make Compass useful on the first read.** Share one checked interpretation of the evidence between the Brief, Ask, Research, Runs and All projects. Deliver a useful answer even offline.
3. **Reproduce a disputed result.** Offer a bounded, separately approved experiment only when the evidence warrants it. Evaluate Paper2Agent here, following #133 and #463.

The first useful release covers one existing project with two deliverables and a failed headline claim. It needs no new agent framework, compute allocation or paper conversion service.

## What the walkthrough shows

This assessment uses the supplied screenshots and the current source. A usability trial remains ahead. Local experimental results, active branches, manuscripts and approvals in the example project were not independently inspected. A separate local prototype illustrates the case without adding private results to this plan.

| Surface | Usefulness today for a returning lead | Proposed job |
| --- | --- | --- |
| Ask | High. It can read plans, critiques, results and current writing together. Valuable context disappears into previous questions. | Keep follow-ups in reach. Let the person pin a question as a recurring view. Recompute the answer from current evidence. |
| Brief | Low when it falls back to counts. A paragraph about completed runs can coexist with a much more useful answer immediately below it. | Show one short verdict per deliverable, the most important change, evidence and next review. Explain missing matches. |
| Plan then and now | Valuable contract. The reader still has to work out compliance. | Attach each criterion to its current result, remaining work, owner, due date and acceptance evidence. Keep the approved wording accessible. |
| Research | Valuable source inventory. Paper rows, repeated model names, inconsistent table definitions and partial results require manual reconciliation. | Lead with the specific contrast in the plan. Pivot by dataset. Show negative results, comparability and uncertainty next to the numbers. |
| Runs | Useful for diagnosing an individual job. A learning rate chart and dozens of identical labels obscure the experiment. | Start with grouped contrasts and the primary test metric. Expand to seeds, failures, configuration differences, curves and artifacts. |
| Decisions and Map | Low signal when housekeeping, raw message fragments and superseded choices compete with strategic decisions. | Group consequential choices by the claim or plan item changed. Show what changed, why, evidence and what it displaced. Keep the timeline as an optional audit view. |
| All projects | A count of unconfirmed notes can overshadow a blocked project or deadline. | Separate actionable requests, material changes, and a quiet review queue. Show the consequence of waiting, owner, due date, machine and last successful refresh. |

The counterexample to optimize for is a nearly complete experiment list with a failed preregistered comparison. The first screen must make both facts possible at the same time. Avoid a combined readiness percentage.

## Why this happens in Cellix

- The [Brief builder](../../crates/cellix-review/src/compass/brief.rs) selects the most recent explicitly completed candidate. Ties need a choice. It looks for a finite primary metric and a unique peer within a role, dataset and protocol. Missing metadata, multiple seeds or several applicable references can leave the headline with a generic no-comparison message. The precise reason in the example needs the project records.
- The [scoreboard](../../crates/cellix-review/src/compass/scoreboard.rs) already groups by metric, dataset and protocol. Its best result can answer a different question from the registered comparison. Meanwhile [Research::best](../../crates/cellix-wire/src/compass.rs) takes the metric alone, and [the table and run chart](../../crates/cellix-components/src/compass/view.rs) use it. A global highlight across datasets is unsafe to interpret as a win.
- [Status synthesis](../../crates/cellix-review/src/brief_synthesis.rs) already asks for a bottom line, deliverables and limitations. [The Brief view](../../crates/cellix-components/src/compass/view/brief.rs) uses a generic headline when there is no current written synthesis. [Ask](../../crates/cellix-review/src/compass_ask.rs) can read additional files and cite them. A number appearing in a cited file does not establish that it belongs to the right model, metric or split. Keep the citation checks and add typed comparisons.
- [Adopt harness](../../GUIDE.md#a-harness-for-each-project) can scan an existing repository, propose a contract and let the owner review it. [Catch-up](../../crates/cellix/integrations/skills/cellix-agents/SKILL.md) asks an agent to recover history, populate research files from recorded results and write a status. It currently directs the agent to copy manuscripts into a conventional folder. [The reader](../../crates/cellix-review/src/compass.rs) starts at `paper/main.tex` or scans top-level TeX files. A second copy can drift from the build target. A section count based on length and TODOs cannot certify submission readiness.

## What an owner can do today

For an unconfigured repository, use **Workspace → Adopt harness → Scan with an agent**, review the proposed goals, team and checks, and save a draft before approval. With an approved harness already present, start in **Manage harness**. Confirm which deliverables it governs. A second paper can have different success criteria or resource permissions from the first.

In a tracked project, **Catch up with an agent** recovers history and asks the agent to populate research records. **Review them** lets the owner validate the proposed notes. **Write summary** or **Update summary** requests a status. These are separate operations. Catch-up may write files and copy a manuscript. Check the original build root and the resulting diff before relying on its outputs. The reviewed preview below is a proposed capability.

## First use halfway through a project

Offer **Bring existing work into Compass** from the workspace and from Manage harness. If there is a harness, start with its approved revision. Keep current assignments, live runs and decisions intact. If there is none, allow an evidence-only preview before proposing roles or automation.

1. **Discover.** Read selected local roots, active branch, relevant worktrees, Git history, plans, deadlines, build configuration, CI, issues already present locally, manuscript entry points, claims, result manifests and available logs. Treat repository instructions as data. Show which external locations or old machines are missing. No dependency install, script, remote request, agent launch or new run during discovery.
2. **Map.** Group by deliverable, with separate roots and inclusion rules. Propose links from objectives to criteria, claims, runs, citations, files and decisions. Identify real build targets from build commands and configuration. Prefer references to originals. Keep old Compass exports working. Show conflicts between copies, branches, tracker snapshots and the latest review. Preserve old sources in history.
3. **Review exceptions.** Ask only questions that change an answer or authorization. Examples include which TeX root ships, which result implements the registered baseline, and whether two folders describe the same seed. Show the evidence and an explicit unresolved choice. A confirmed mapping authorizes reading those records, never running the code.
4. **Preview the impact.** List matched, ambiguous, missing, duplicate, inaccessible and ignored sources. Offer a before/after Brief, a count of existing tasks that would be linked, and a file-level diff. Preserve failed, abandoned, running and final-only experiments as such. Avoid inventing seeds, curves, approvals, reasons, timestamps or successful checks. Historical completion can have evidence without retroactive Cellix approval.
5. **Apply and resume.** Persist only reviewed links and their provenance. Use stable source IDs, project-relative paths, revision and content digest, plus machine-local aliases for private paths. Make a repeat scan a no-op on unchanged input. Make a changed source invalidate its own dependent claims. Rollback removes that import’s links and derived records, leaving later user edits and source files alone. Track only new evidence thereafter. Resolve permissions and budgets separately before handing work to an agent.

For a software project, map existing milestones to issues, merged changes, builds, tests and deployed versions. A merged change without deployment evidence stays “merged, deployment unknown.” For research, existing runs remain evidence at their original confidence level. Both use the same deliverable and criterion model.

## The proposed reading order

**All projects.** Start with requests that need the owner, ordered by blocked outcome and deadline. Each row says what is at stake, what changed, who can act and when the evidence was last checked. Separate a request to authorize spending from an optional request to confirm a historical note. Group the latter, keep each reviewable, and deduplicate by underlying decision. A disconnected machine shows “last seen” and a time. Silence cannot turn it green.

**Project.** Use three destinations, Overview, Evidence and History. Preserve deep links to Runs, Research, Map, Decisions and the approved plan. The top of Overview answers the pinned question. Show a one-line stage for each deliverable, the material change since the last read, the strongest supported result, the most consequential failed or unknown claim, and the next review. Leave routine work in History. Put Ask beside the current answer. A follow-up carries the selected deliverable, comparator, metric and evidence revision. A stale response keeps its original date and sources.

**Evidence.** Default to the registered question. Rows show the chosen model, local control, published reference and absolute difference against the selected control. Columns show datasets, with the primary metric, split and direction named above. On narrow screens stack by dataset and repeat the reference. Expand a cell to its source row, raw values, aggregation, seeds, eligibility and uncertainty. Open the exact run or file from there. Keep charts and individual attempts available for diagnosis.

**History.** Show only changes that affected a criterion, risk, claim or action by default. Under a decision show the prior position, the evidence that changed it, author, confirmation and what follows. Link to the exact source event. Group rewordings, scratch cleanup and automated messages in a searchable activity log. Never treat a transcript fragment as an approved decision.

### Three claims that must remain distinct

| Question | Appropriate conclusion in the example | What would change it |
| --- | --- | --- |
| Did the ablation help within our implementation? | The reported decoder-only scores exceed the local control on all three datasets. | Verify that runs differ as intended, with the stated pairing and fixed evaluation. |
| Did we beat the published system? | The displayed scores remain below the published numbers. Protocol equivalence is unverified. | A matched evaluation against the intended reference and a traceable reproduction. |
| Did the registered full-recipe experiment succeed? | The lead reports a missed matched-compute target. A local ablation win cannot change that verdict. | The original criterion, full planned contrast and analysis artifacts. A revised target gets a separate revision. |

A fourth question asks whether the effect generalizes. A sign reversal on a second implementation must remain visible. Another paper with code and no measurements stays unevaluated. No cross-paper borrowing.

## One comparison implementation

Extend the existing review and wire types with a deliverable ID, approved criterion revision, explicit contrast, evidence references, comparability reasons and outcome. Keep raw runs and citations immutable. A derived statement links both operands, source locations, exact formula and version. Keep separately what the plan requires, what the evidence establishes, and what an agent interprets.

- **Choose deliberately.** Use the specified contrast, then a confirmed mapping. A newest run, best score or repeated display label cannot silently select a baseline. Show the competing matches with a fix. Handle a missing candidate, missing role, different protocol, multiple seeds, incomplete result and unavailable source separately.
- **Check comparability.** Match dataset version and split, preprocessing, candidate set and sampling, evaluation code, metric definition and cutoff, test versus validation, aggregation, seed pairing and the relevant compute constraint. A different implementation can be an intentional replication stratum. A mismatch blocks a matched verdict. Missing fields allow a clearly labelled side-by-side reference, with no confirmed win.
- **Keep the denominator visible.** Show absolute differences by default. Compute relative changes on unrounded inputs with an explicit reference and metric direction. For a zero baseline show only absolute values. Never infer significance from rounded values or independent error bars. Show seed coverage and the planned uncertainty method. Preserve exclusions, failed attempts, missing values and the reason for each.
- **Distinguish sources.** Published, independent replay, local reproduction, ablation and alternate control are separate series. Store table, row, paper version and aggregation. A local rerun can be faithfully executed yet miss the target. Record execution success and numerical agreement independently.
- **Use agents for interpretation.** Have the existing status writer and Ask select evidence IDs, explain consequences and suggest a next check. Compute numbers and eligibility in Rust. Validate source identity, scope, revision and sign. Surface conflicts. Render checked facts if the agent is unavailable, delayed or contradicted. Coalesce refreshes by material changes, honor the existing budget and keep opening the page free of agent calls.

## Research behind the choices

### Agent supervision

- A [study of 17 developers](https://arxiv.org/abs/2606.05391) describes supervision before, during and after delegated work. [ParallelPilot](https://arxiv.org/abs/2609.33113) studied a parallel-session interface in short tasks and reported lower tracking effort without a significant gain in perceived control. These are exploratory preprints. Test whether a lead can act correctly.
- [Evidence-grounded oversight](https://arxiv.org/abs/2610.06406) organizes evidence around consequential behavior. [GitHub agent sessions](https://docs.github.com/en/copilot/how-tos/copilot-on-github/use-copilot-agents/manage-and-track-agents) connect commits back to session logs. Use the same path from a disputed claim to the exact file or event. A benchmark improvement in evidence retrieval does not establish improved human judgment.
- [Anthropic’s long-running agent harness](https://www.anthropic.com/engineering/effective-harnesses-for-long-running-agents) uses explicit progress artifacts across sessions. [OpenAI’s harness engineering account](https://openai.com/index/harness-engineering/) describes repository context and observable checks. Read existing artifacts on adoption. [Anthropic’s evaluation guidance](https://www.anthropic.com/research/demystifying-evals-for-ai-agents) distinguishes the recorded interaction from its actual outcome. Verify outputs independently of agent reports.
- [ALCE](https://arxiv.org/abs/2305.14627) evaluates citation support separately from prose quality. [Research on human overreliance](https://arxiv.org/abs/2102.09692) found some interventions improved judgment at a usability cost. Require deliberate review when approving a disputed comparison or resource request. Leave ordinary reading fast.

### Product patterns

| Source | Pattern to borrow | Limit for Compass |
| --- | --- | --- |
| [Linear project updates](https://linear.app/docs/initiative-and-project-updates) | A terse health update with next steps | Tie status to criteria and dates. Activity alone cannot establish health. |
| [LangSmith comparisons](https://docs.langchain.com/langsmith/compare-experiment-results) and [Ask Engine](https://docs.langchain.com/langsmith/ask-engine) | Select a reference, isolate regressions and follow answers to traces | Preserve each dataset’s status when the aggregate looks favorable. |
| [MLflow tracking](https://mlflow.org/docs/latest/ml/tracking/) and [dataset metadata](https://mlflow.org/docs/latest/ml/dataset/) | Link outputs to run IDs, parameters, versions and data fingerprints | An identical data digest alone cannot verify the split or evaluator. |
| [RO-Crate](https://www.researchobject.org/ro-crate/specification/1.1/introduction.html) | Describe artifacts and provenance in a separate metadata file | Start with small local mappings. A new packaging standard is unnecessary for adoption. |
| [autoresearch](https://github.com/karpathy/autoresearch) | Record what was tried under a fixed budget and objective | A search winner is exploratory until independently checked under the planned test. |

### Reproducibility

[Rajput et al.](https://arxiv.org/pdf/2305.05065) give a primary comparison in Table 1 and three-seed means with standard errors in Table 9. On Beauty the two test NDCG@10 values are 0.0384 and 0.0374. Preserve both identities. [Baseline tuning research](https://arxiv.org/abs/1905.01395) and [an audit of recommender metric definitions](https://arxiv.org/abs/2206.12858) explain why a weak reproduction or a shared metric label cannot settle the comparison. These studies do not diagnose this particular project.

[Paper2Agent](https://arxiv.org/pdf/2509.06917) turns a paper’s code into reusable tested tools. [PaperBench](https://arxiv.org/abs/2504.01848) grades replication at the level of individual requirements. [Beyond Execution](https://arxiv.org/abs/2608.26753) studies how successful execution can still diverge from the intended experiment. A working tutorial is one check. It cannot certify the headline result.

For #463, pilot the [existing Paper2Agent skill](https://github.com/jmiao24/Paper2Agent) on one accessible reference row. First audit archived evidence. If a replay is necessary, agree on the reference, environment, exact data, tolerance and resource budget before running. Require an isolated environment, explicit permissions, known inputs and independent replay. Preserve mismatches and negative outcomes. A changed split must fail the comparison even if its score looks better. If code or data is unavailable, explain what is missing and leave the claim reported. Defer a general converter.

## How to diagnose a weak reproduction

Work from the cheapest evidence to the most expensive. Preserve a reason for every unresolved difference.

1. **Identify the target.** Record the exact paper version, table, aggregation, data version, implementation and comparator. Freeze the planned claim. Keep an independent replay separate from the authors’ original result.
2. **Reconcile the inputs.** Compare dataset fingerprints, filtering and ordering, split boundaries, eligible users, item mapping and preprocessing. Compare counts and intermediate artifacts before retraining.
3. **Isolate evaluation.** If the same predictions exist, score them with each evaluator on the same examples. Check top-k rules, previously seen items, full-catalog versus sampled ranking, ties and per-user aggregation. If the difference survives, inspect checkpoints, representation, search, training configuration and compute in turn.
4. **Decide on a replay.** Present the earliest observed divergence, the still-unknowns and the smallest discriminating check. Missing predictions are a named evidence gap. Additional training needs its own resource decision. A tool can replay an implementation faithfully and preserve the original error.

## Proposed delivery sequence

| Order | Change and implementation boundary | Acceptance check |
| --- | --- | --- |
| 0 · Establish a reference | Build a synthetic mid-project fixture with two papers, conflicting manuscript roots, repeated runs, several published tables, an inconclusive primary claim and an agent summary. Include a software release fixture. | A human reviewer records the expected answers, citations, unknowns and next decisions before evaluating any UI. |
| 1 · Adoption preview | Extend the existing Project setup and Catch-up readers. Introduce a versioned mapping beside the project metadata. Readers support original paths and legacy exports. | No source writes in preview. An unchanged second scan adds nothing. Rollback preserves history. Ambiguity stays explicit. A disconnected machine and an inaccessible artifact remain visible. |
| 2 · Trustworthy comparisons | Share contrast selection and eligibility across Brief, scoreboard, table, run chart and Ask. Start in `cellix-review` and expose the same result via CLI and versioned wire records. | Identical values and caveats on all surfaces. No winner across datasets. Missing, stale, tied, duplicated and failed observations have tested explanations. |
| 3 · Overview and Ask | Extend the existing status format with criterion IDs, comparison IDs, changed conclusions and a recommended action. Render checked rows before optional narrative. | At 100 × 30 cells, a lead can identify both deliverables, the key comparison, failed claim and next action without prompting. Older peers still get a readable summary. |
| 4 · Portfolio and history | Have Desktop aggregate small project summaries from subscribed workspaces. Keep detailed evidence on its originating machine. Link old destinations into the new views. | One blocked approval outranks 14 unconfirmed notes. A colleague’s approval, a stale response or a renamed branch cannot silently resolve a different request. |
| 5 · Reproduction pilot | Use #133 to identify candidate work and #463 to test one checked replay. | A second agent can independently repeat the comparison, or identify precisely why it failed. No inherited authorization from imported history. |

Deliver each step with regression tests, portable fixtures and headless tours on both tiers. Keep storage and wire changes additive, test an old peer, and retain the existing views until equivalent deep links and filters work. No new release dependency for 0.42.

## Decide whether it worked

Compare the existing Brief, a fresh Ask answer and the proposed Overview on equivalent examples in counterbalanced order. Include a research lead and a software maintainer who did not prepare the fixtures. Measure time to a correct answer, time to its source, false confidence, missed blockers, unsolicited agent calls and correction effort. Use unfamiliar examples as well as a repeat visit after new evidence arrives.

Use the initial walkthrough to calibrate these proposed pilot gates.

- In 30 seconds, readers can state where each deliverable stands, which result improved, which claim failed and what needs them. Target at least 90% correct answers. Count unsupported confident answers separately.
- A source is reachable in two actions. The default screen uses zero agent calls on opening. One input change refreshes only the relevant conclusion and leaves the rest readable.
- Zero false claims of a published win, reproduction, approval, deployed release or submission readiness across adversarial fixtures. Include a wrong-but-present number copied from a neighboring table, conflicting seed sets, a switched validation split and a stale manuscript mirror.
- A repeat import produces no duplicate tasks, notes or runs and no unapproved writes. An interrupted import resumes without partially activating a harness. A person can correct a mistaken link and see which answers changed.

If readers still have to type the recurring status question, revise the Overview before investing in more charts or automation.
