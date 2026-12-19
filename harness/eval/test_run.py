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

    def test_a_run_is_made_where_it_is_rescored(self):
        with mock.patch.dict(os.environ, {"EVAL_SCRATCH": "/scratch"}):
            for model, named in (("opus", "before-export-2-opus"), ("sonnet", "before-export-2")):
                with mock.patch.object(run, "MODEL", model):
                    self.assertEqual(run.run_dir("before", "export", 2, model),
                                     "/scratch/" + named)


if __name__ == "__main__":
    unittest.main()
