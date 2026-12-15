"""Regression for a Compass scene updating the account's last-viewed times."""
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parent))
import scene_home


class SceneHome(unittest.TestCase):
    def test_cleanup_targets_only_servers_in_this_tour(self):
        binary = Path("/tmp/build folder/cellix").resolve()
        root = Path("/tmp/cx123").resolve()
        processes = f"""
            40 {binary} serve {root}/home/dev/a project
            41 {binary} serve {root}4/home/dev/other
            42 {binary} serve /Users/person/dev/project
            43 /usr/local/bin/cellix serve {root}/home/dev/queue
            44 sh -c {binary} serve {root}/home/dev/queue
            45 {binary} attach {root}/home/dev/queue
        """
        self.assertEqual(list(scene_home.server_pids(processes, binary, root)), [40])

    def test_helpers_and_scenes_cannot_follow_the_account_settings(self):
        with tempfile.TemporaryDirectory() as account, tempfile.TemporaryDirectory() as root:
            settings = Path(".config/cellix/settings.json")
            original = Path(account) / settings
            original.parent.mkdir(parents=True)
            original.write_text("unread")
            os.environ.update(HOME=account, XDG_CONFIG_HOME=str(original.parent.parent),
                              CELLIX_WORKSPACE=account, CODEX_HOME=account)
            home = Path(scene_home.private_home(root))
            self.assertNotIn("CELLIX_WORKSPACE", os.environ)
            self.assertNotIn("CODEX_HOME", os.environ)
            command = [sys.executable, "-I", "-c",
                       "from pathlib import Path\n"
                       "p = Path.home() / '.config/cellix/settings.json'\n"
                       "p.parent.mkdir(parents=True, exist_ok=True)\n"
                       "p.write_text('seen')"]
            subprocess.run(command, check=True)
            self.assertEqual((home / settings).read_text(), "seen")
            for override in ({"HOME": account}, {"XDG_CONFIG_HOME": account},
                             {"XDG_CACHE_HOME": account}):
                with self.assertRaisesRegex(ValueError, "outside"):
                    subprocess.run(command, env={**os.environ, **override}, check=True)
            # Even a TeX build must have no writable link to the package cache.
            packages = Path(account) / "Library/Caches/Tectonic"
            packages.mkdir(parents=True)
            (packages / "package").write_text("installed")
            (packages / "link").symlink_to(original)
            scene_home.seed_tex(packages.parent, home)
            copied = home / "Library/Caches/Tectonic"
            self.assertFalse((copied / "link").is_symlink())
            self.assertEqual((copied / "package").read_text(), "installed")
            (copied / "package").write_text("temporary")
            self.assertEqual((packages / "package").read_text(), "installed")
            (home / settings).unlink()
            (home / settings).symlink_to(original)
            with self.assertRaisesRegex(ValueError, "outside"):
                subprocess.run(command, check=True)
            self.assertEqual(original.read_text(), "unread")


if __name__ == "__main__":
    unittest.main()
