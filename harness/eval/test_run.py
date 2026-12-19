"""The eval's own bookkeeping, without running an agent: `python3 -I -m unittest test_run`
from this folder (`the_eval_rescores_each_run_from_its_own_folder` runs it)."""
import io
import json
import os
import sys
import tempfile
import unittest
from contextlib import redirect_stdout
from unittest import mock

sys.dont_write_bytecode = True
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import run  # noqa: E402


class Rescore(unittest.TestCase):
    def test_each_record_is_scored_from_the_run_of_its_own_model(self):
        # Sonnet's and Opus's run of the same task and repeat, one passing and one not: each
        # record rescored keeps its own result, never the other model's (Codex's review of
        # batch 3, 11: Opus records were scored on Sonnet's tree, or failed without it).
        with tempfile.TemporaryDirectory() as here, tempfile.TemporaryDirectory() as scratch:
            runs = {"sonnet": "after-notes-1", "opus": "after-notes-1-opus"}
            for model, passes in (("sonnet", False), ("opus", True)):
                os.makedirs(os.path.join(scratch, runs[model]))
                if passes:
                    open(os.path.join(scratch, runs[model], "passes"), "w").close()
                folder = os.path.join(here, "results", *([] if model == "sonnet" else [model]))
                os.makedirs(folder, exist_ok=True)
                record = {"condition": "after", "task": "notes", "repeat": 1, "model": model,
                          "turns": [], "hidden_pass": None}
                with open(os.path.join(folder, "after-notes-1.json"), "w") as f:
                    json.dump(record, f)
            scored = []

            def score(path, task, spec, turns):
                scored.append(path)
                return {"hidden_pass": os.path.exists(os.path.join(path, "passes"))}

            for model, passes in (("opus", True), ("sonnet", False)):
                with mock.patch.multiple(run, HERE=here, MODEL=model, score=score,
                                         summary=lambda: None), \
                        mock.patch.dict(os.environ, {"EVAL_SCRATCH": scratch}), \
                        mock.patch.object(sys, "argv", ["run.py", "--rescore"]), \
                        redirect_stdout(io.StringIO()):
                    run.main()
                self.assertEqual(scored[-1], os.path.join(scratch, runs[model]))
                folder = os.path.join(here, "results", *([] if model == "sonnet" else [model]))
                with open(os.path.join(folder, "after-notes-1.json")) as f:
                    self.assertIs(json.load(f)["hidden_pass"], passes, model)

    def test_a_record_naming_a_run_outside_scratch_is_never_scored(self):
        # A record's fields build the path score removes a folder in: one that leaves scratch,
        # names what the eval doesn't run, or a run that links out of it is skipped, before
        # anything is removed (Codex's review of batch 4, 5).
        with tempfile.TemporaryDirectory() as here, tempfile.TemporaryDirectory() as scratch, \
                tempfile.TemporaryDirectory() as outside:
            folder = os.path.join(here, "results")
            os.makedirs(folder)
            os.makedirs(os.path.join(outside, "check"))
            os.symlink(outside, os.path.join(scratch, "after-notes-2"))
            good = {"condition": "after", "task": "notes", "repeat": 1, "model": "sonnet"}
            os.makedirs(os.path.join(scratch, "after-notes-1"))
            bad = [{"condition": "../" + os.path.basename(outside)}, {"condition": outside},
                   {"task": "../../x"}, {"task": "nope"}, {"repeat": "1/../.."}, {"repeat": 0},
                   {"repeat": True}, {"model": "../opus"}, {"model": "opus"}, {"repeat": 2}]
            for n, change in enumerate(bad):
                with open(os.path.join(folder, f"bad-{n}.json"), "w") as f:
                    json.dump({**good, **change, "turns": []}, f)
            with open(os.path.join(folder, "after-notes-1.json"), "w") as f:
                json.dump({**good, "turns": []}, f)
            scored = []

            def score(path, task, spec, turns):
                scored.append(path)
                return {"hidden_pass": True}

            with mock.patch.multiple(run, HERE=here, MODEL="sonnet", score=score,
                                     summary=lambda: None), \
                    mock.patch.dict(os.environ, {"EVAL_SCRATCH": scratch}), \
                    mock.patch.object(sys, "argv", ["run.py", "--rescore"]), \
                    redirect_stdout(io.StringIO()), mock.patch.object(sys, "stderr", io.StringIO()):
                run.main()
            self.assertEqual(scored, [os.path.join(scratch, "after-notes-1")])
            self.assertTrue(os.path.isdir(os.path.join(outside, "check")))
            # Whatever its file is called, no such record names a folder to score.
            with mock.patch.object(run, "MODEL", "sonnet"), \
                    mock.patch.dict(os.environ, {"EVAL_SCRATCH": scratch}):
                for change in bad:
                    r = {**good, **change}
                    with self.assertRaises(ValueError, msg=change):
                        run.run_dir(r["condition"], r["task"], r["repeat"], r["model"])
            for n in range(len(bad)):
                with open(os.path.join(folder, f"bad-{n}.json")) as f:
                    self.assertNotIn("hidden_pass", json.load(f), bad[n])

    def test_a_record_is_scored_only_from_the_run_its_own_name_says(self):
        # A record named for repeat 1 holding repeat 2's fields would score run 2 into record 1,
        # and a run linked to its sibling would score the sibling; both are skipped, as is a
        # record with no repeat, which the summary, left real here, leaves out rather than
        # failing on (Codex's review of batch 5, 13).
        with tempfile.TemporaryDirectory() as here, tempfile.TemporaryDirectory() as scratch:
            folder = os.path.join(here, "results")
            os.makedirs(folder)
            for n in (1, 2):
                os.makedirs(os.path.join(scratch, f"after-notes-{n}"))
            os.symlink(os.path.join(scratch, "after-notes-1"),
                       os.path.join(scratch, "after-notes-3"))

            def record(repeat):
                fields = {"condition": "after", "task": "notes", "model": "sonnet", "turns": [],
                          "cellix_calls": [], "hidden_pass": None, "visible_pass": None,
                          "reported_problem": None, "cost_usd": 0.1, "wall_seconds": 1,
                          "sessions": ["lead"], "tokens": {"output": 1, "cache_read": 1}}
                return fields if repeat is None else {**fields, "repeat": repeat}

            for name, repeat in (("after-notes-1.json", 2), ("after-notes-3.json", 3),
                                 ("after-notes-2.json", None), ("before-notes-2.json", None)):
                with open(os.path.join(folder, name), "w") as f:
                    json.dump(record(repeat), f)
            with open(os.path.join(folder, "after-notes-2.json"), "w") as f:
                json.dump(record(2), f)
            scored = []

            def score(path, task, spec, turns):
                scored.append(path)
                return {"hidden_pass": True}

            out, err = io.StringIO(), io.StringIO()
            with mock.patch.multiple(run, HERE=here, MODEL="sonnet", score=score), \
                    mock.patch.dict(os.environ, {"EVAL_SCRATCH": scratch}), \
                    mock.patch.object(sys, "argv", ["run.py", "--rescore"]), \
                    redirect_stdout(out), mock.patch.object(sys, "stderr", err):
                run.main()
            self.assertEqual(scored, [os.path.join(scratch, "after-notes-2")])
            for name in ("after-notes-1.json", "after-notes-3.json"):
                with open(os.path.join(folder, name)) as f:
                    self.assertIsNone(json.load(f)["hidden_pass"], name)
            # Record 1, holding repeat 2's fields, and the one with no repeat are left out.
            table = [line.split()[2] for line in out.getvalue().splitlines()
                     if line.startswith(("after", "before"))]
            self.assertEqual(table, ["2", "3"], out.getvalue())
            self.assertIn("before-notes-2.json", err.getvalue())

    def test_a_malformed_record_stops_no_reader_and_its_cost_is_unknown(self):
        # A JSON array beside a good record, a file cut short (one set aside too) and a cost
        # that isn't an amount: rescoring, the summary and the budget each report them the
        # same way and carry on, and the budget takes what they spent as unknown, so no run
        # starts (Codex's review of batch 6, 15).
        with tempfile.TemporaryDirectory() as here, tempfile.TemporaryDirectory() as scratch:
            folder = os.path.join(here, "results")
            os.makedirs(os.path.join(folder, "superseded"))
            os.makedirs(os.path.join(scratch, "after-notes-2"))
            good = {"condition": "after", "task": "notes", "repeat": 2, "model": "sonnet",
                    "turns": [], "cellix_calls": [], "hidden_pass": None, "visible_pass": None,
                    "reported_problem": None, "cost_usd": 0.1, "wall_seconds": 1,
                    "sessions": ["lead"], "tokens": {"output": 1, "cache_read": 1}}
            files = {"after-notes-2.json": json.dumps(good),
                     "after-notes-1.json": "[1, 2]",
                     "before-notes-1.json": '{"condition": "bef',
                     "after-notes-3.json": json.dumps({**good, "repeat": 3, "cost_usd": "free"}),
                     "superseded/after-notes-9.json": '{"cost_usd": 4'}
            for name, text in files.items():
                with open(os.path.join(folder, name), "w") as f:
                    f.write(text)
            scored = []

            def score(path, task, spec, turns):
                scored.append(path)
                return {"hidden_pass": True}

            out, err = io.StringIO(), io.StringIO()
            with mock.patch.multiple(run, HERE=here, MODEL="sonnet", score=score), \
                    mock.patch.dict(os.environ, {"EVAL_SCRATCH": scratch}), \
                    mock.patch.object(sys, "argv", ["run.py", "--rescore"]), \
                    redirect_stdout(out), mock.patch.object(sys, "stderr", err):
                run.main()
            self.assertEqual(scored, [os.path.join(scratch, "after-notes-2"),
                                      os.path.join(scratch, "after-notes-3")])
            said = err.getvalue()
            self.assertIn("after-notes-1.json: not rescored, not a record, a JSON list", said)
            self.assertIn("before-notes-1.json: not rescored, not JSON", said)
            self.assertIn("after-notes-1.json: left out, not a record, a JSON list", said)
            self.assertIn("after-notes-3.json: left out, missing or bad", said)
            self.assertIn("superseded/after-notes-9.json: left out, not JSON", said)
            self.assertIn("after-notes-3.json: not counted, its cost_usd is 'free'", said)
            table = [line.split()[2] for line in out.getvalue().splitlines()
                     if line.startswith(("after", "before"))]
            self.assertEqual(table, ["2"], out.getvalue())
            self.assertIn("spent at least $0.10, and an unknown amount in 4 unreadable record(s)",
                          out.getvalue())
            # What's been spent is unknown: no run starts.
            made = []
            with mock.patch.multiple(run, HERE=here, MODEL="sonnet",
                                     make=lambda *a: made.append(a)), \
                    self.assertRaises(SystemExit) as stopped:
                run.one("after", "notes", 4)
            self.assertIn("what's been spent is unknown", str(stopped.exception))
            self.assertEqual(made, [])

    def test_a_record_with_a_malformed_turn_is_left_before_scoring_touches_its_run(self):
        # A lead turn whose words are null or a list, in a record named right, put before a
        # good one: score replaced its check folder before joining the words failed and
        # stopped rescoring. It is reported and left before any of that, and the good one
        # is rescored (Codex's reaper review, 6).
        with tempfile.TemporaryDirectory() as here, tempfile.TemporaryDirectory() as scratch:
            folder = os.path.join(here, "results")
            os.makedirs(folder)
            good = {"condition": "after", "task": "notes", "repeat": 3, "model": "sonnet",
                    "turns": [{"agent": "lead", "said": "done"}], "cellix_calls": [],
                    "hidden_pass": None, "visible_pass": None, "reported_problem": None,
                    "cost_usd": 0.1, "wall_seconds": 1, "sessions": ["lead"],
                    "tokens": {"output": 1, "cache_read": 1}}
            records = {"after-notes-1.json": {**good, "repeat": 1,
                                              "turns": [{"agent": "lead", "said": None}]},
                       "after-notes-2.json": {**good, "repeat": 2,
                                              "turns": [{"agent": "lead", "said": ["a"]}]},
                       "after-notes-3.json": good}
            for name, record in records.items():
                os.makedirs(os.path.join(scratch, name[:-5]))
                with open(os.path.join(folder, name), "w") as f:
                    json.dump(record, f)
            scored = []

            def score(path, task, spec, turns):
                # Where the real one does its first harm, then joins the lead's words.
                scored.append(path)
                " ".join(t["result"].get("result", "") for t in turns if t["name"] == "lead")
                return {"hidden_pass": True}

            out, err = io.StringIO(), io.StringIO()
            with mock.patch.multiple(run, HERE=here, MODEL="sonnet", score=score), \
                    mock.patch.dict(os.environ, {"EVAL_SCRATCH": scratch}), \
                    mock.patch.object(sys, "argv", ["run.py", "--rescore"]), \
                    redirect_stdout(out), mock.patch.object(sys, "stderr", err):
                run.main()
            self.assertEqual(scored, [os.path.join(scratch, "after-notes-3")])
            said = err.getvalue()
            self.assertIn("after-notes-1.json: not rescored, turn 1's said is None, not words",
                          said)
            self.assertIn("after-notes-2.json: not rescored, turn 1's said is ['a'], not words",
                          said)
            with open(os.path.join(folder, "after-notes-3.json")) as f:
                self.assertIs(json.load(f)["hidden_pass"], True)

    def test_a_results_folder_that_cant_be_listed_leaves_the_budget_unknown(self):
        # os.walk passes over a folder it can't list: results/superseded unreadable gave a
        # whole-looking total and let another paid run start (Codex's reaper review, 7).
        with tempfile.TemporaryDirectory() as here:
            folder = os.path.join(here, "results")
            aside = os.path.join(folder, "superseded")
            os.makedirs(aside)
            with open(os.path.join(aside, "after-notes-9.json"), "w") as f:
                json.dump({"cost_usd": 40.0}, f)
            os.chmod(aside, 0)
            try:
                if os.access(aside, os.R_OK):
                    self.skipTest("a folder with no permissions is still readable here")
                out, err = io.StringIO(), io.StringIO()
                with mock.patch.multiple(run, HERE=here, MODEL="sonnet"), \
                        redirect_stdout(out), mock.patch.object(sys, "stderr", err):
                    run.summary()
                self.assertIn("superseded: not counted, unreadable", err.getvalue())
                self.assertIn("spent at least $0.00, and an unknown amount in 1 unreadable",
                              out.getvalue())
                made = []
                with mock.patch.multiple(run, HERE=here, MODEL="sonnet",
                                         make=lambda *a: made.append(a)), \
                        self.assertRaises(SystemExit) as stopped:
                    run.one("after", "notes", 1)
                self.assertIn("what's been spent is unknown", str(stopped.exception))
                self.assertEqual(made, [])
            finally:
                os.chmod(aside, 0o700)

    def test_a_cost_too_large_for_a_float_is_unknown_not_an_overflow(self):
        # A JSON integer of 400 digits passes the type and sign check, then overflowed when
        # added to the float total, or put in the summary's table (Codex's reaper review, 7).
        with tempfile.TemporaryDirectory() as here:
            folder = os.path.join(here, "results")
            os.makedirs(os.path.join(folder, "superseded"))
            huge = "1" + "0" * 400
            good = {"condition": "after", "task": "notes", "repeat": 1, "model": "sonnet",
                    "turns": [], "cellix_calls": [], "hidden_pass": None, "visible_pass": None,
                    "reported_problem": None, "cost_usd": 0.1, "wall_seconds": 1,
                    "sessions": ["lead"], "tokens": {"output": 1, "cache_read": 1}}
            with open(os.path.join(folder, "after-notes-1.json"), "w") as f:
                json.dump(good, f)
            with open(os.path.join(folder, "after-notes-2.json"), "w") as f:
                f.write(json.dumps({**good, "repeat": 2, "cost_usd": 0.5})
                        .replace("0.5", huge))
            with open(os.path.join(folder, "superseded", "after-notes-9.json"), "w") as f:
                f.write('{"cost_usd": %s}' % huge)
            out, err = io.StringIO(), io.StringIO()
            with mock.patch.multiple(run, HERE=here, MODEL="sonnet"), \
                    redirect_stdout(out), mock.patch.object(sys, "stderr", err):
                run.summary()
            said = err.getvalue()
            self.assertIn("after-notes-2.json: not counted, its cost_usd is 1000", said)
            self.assertIn("superseded/after-notes-9.json: not counted, its cost_usd is 1000",
                          said)
            self.assertIn("after-notes-2.json: left out", said)
            self.assertIn("superseded/after-notes-9.json: left out", said)
            self.assertLess(max(len(line) for line in said.splitlines()), 200, said)
            self.assertIn("spent at least $0.10, and an unknown amount in 2 unreadable",
                          out.getvalue())

    def test_a_run_is_made_where_it_is_rescored(self):
        with mock.patch.dict(os.environ, {"EVAL_SCRATCH": "/scratch"}):
            for model, named in (("opus", "before-export-2-opus"), ("sonnet", "before-export-2")):
                with mock.patch.object(run, "MODEL", model):
                    self.assertEqual(run.run_dir("before", "export", 2, model),
                                     "/scratch/" + named)


if __name__ == "__main__":
    unittest.main()
