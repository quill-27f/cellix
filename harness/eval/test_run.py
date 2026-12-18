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

    def test_a_run_is_made_where_it_is_rescored(self):
        with mock.patch.dict(os.environ, {"EVAL_SCRATCH": "/scratch"}):
            self.assertEqual(run.run_dir("before", "export", 2, "opus"),
                             "/scratch/before-export-2-opus")
            self.assertEqual(run.run_dir("before", "export", 2, "sonnet"),
                             "/scratch/before-export-2")


if __name__ == "__main__":
    unittest.main()
