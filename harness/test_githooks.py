"""The commit hooks refuse what `harness/x verify` didn't pass, a merge git commits by itself
included, and accept a merge whose tree verify already stamped (a release's --no-ff merge)."""
import os
import subprocess
import tempfile
import unittest

HOOKS = os.path.join(os.path.dirname(os.path.abspath(__file__)), "githooks")


def git(repo, *args, check=True):
    env = {**os.environ, "GIT_AUTHOR_NAME": "t", "GIT_AUTHOR_EMAIL": "t@t",
           "GIT_COMMITTER_NAME": "t", "GIT_COMMITTER_EMAIL": "t@t"}
    return subprocess.run(["git", "-C", repo, *args], capture_output=True, text=True,
                          env=env, check=check)


class Hooks(unittest.TestCase):
    def setUp(self):
        self.dir = tempfile.TemporaryDirectory()
        self.repo = self.dir.name
        git(self.repo, "init", "-q", "-b", "main")
        git(self.repo, "config", "core.hooksPath", HOOKS)
        git(self.repo, "config", "commit.gpgsign", "false")
        self.stamps = os.path.join(self.repo, ".git", "cellix-guard", "verified.d")
        os.makedirs(self.stamps)
        self.write("a.txt", "one\n")
        self.commit("first")

    def tearDown(self):
        self.dir.cleanup()

    def write(self, name, text):
        with open(os.path.join(self.repo, name), "w") as f:
            f.write(text)
        git(self.repo, "add", name)

    def stamp(self):
        tree = git(self.repo, "write-tree").stdout.strip()
        open(os.path.join(self.stamps, tree), "w").close()

    def commit(self, message):
        self.stamp()
        git(self.repo, "commit", "-q", "-m", message)

    def test_an_unverified_commit_is_refused_and_a_stamped_one_lands(self):
        self.write("a.txt", "two\n")
        refused = git(self.repo, "commit", "-q", "-m", "unverified", check=False)
        self.assertNotEqual(refused.returncode, 0)
        self.assertIn("hasn't passed", refused.stderr)
        self.commit("verified")

    def test_a_clean_merge_is_refused_until_its_tree_is_stamped(self):
        git(self.repo, "checkout", "-q", "-b", "side")
        self.write("b.txt", "side\n")
        self.commit("side")
        git(self.repo, "checkout", "-q", "main")
        self.write("c.txt", "main\n")
        self.commit("main")
        # Nothing to resolve: git commits the merge itself, through pre-merge-commit.
        refused = git(self.repo, "merge", "--no-edit", "side", check=False)
        self.assertNotEqual(refused.returncode, 0, refused.stdout)
        self.assertIn("hasn't passed", refused.stderr)
        self.assertEqual(git(self.repo, "rev-list", "--count", "HEAD").stdout.strip(), "2")
        # Verified as merged, it lands.
        git(self.repo, "merge", "--abort", check=False)
        git(self.repo, "merge", "--no-commit", "--no-ff", "side")
        self.stamp()
        git(self.repo, "merge", "--abort")
        git(self.repo, "merge", "--no-edit", "side")
        self.assertEqual(git(self.repo, "rev-list", "--count", "HEAD").stdout.strip(), "4")

    def test_a_no_ff_merge_of_a_verified_branch_lands_as_a_release_does(self):
        git(self.repo, "checkout", "-q", "-b", "side")
        self.write("b.txt", "verified there\n")
        self.commit("verified on the branch")
        git(self.repo, "checkout", "-q", "main")
        # main hasn't moved: the merged tree is the branch's, which verify stamped.
        git(self.repo, "merge", "--no-ff", "--no-edit", "side")
        self.assertEqual(git(self.repo, "log", "-1", "--format=%P").stdout.count(" "), 1)


if __name__ == "__main__":
    unittest.main()
