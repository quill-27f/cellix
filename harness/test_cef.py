"""Offline checks for the Chromium release gate."""
import datetime
import os
import tempfile
from unittest import mock
from pathlib import Path
import runpy
import unittest

cef = runpy.run_path(str(Path(__file__).with_name("cef.py")))
start = cef["RELEASED"]


def release(version, day):
    return {"version": version, "serving": {"startTime": day.isoformat() + "T12:00:00Z"}}


class Chromium(unittest.TestCase):
    def test_warn_only_after_four_weeks(self):
        for days, warning in [(28, False), (29, True)]:
            now = start + datetime.timedelta(days=days)
            line, warn = cef["age"]([release("205.1.2.3", now)], now)
            self.assertIn(f"{days} days old", line)
            self.assertEqual(warn, warning)

    def test_latest_patch_beats_early_rollout_and_fraction_changes(self):
        patch = start + datetime.timedelta(days=30)
        now = patch + datetime.timedelta(days=2)
        data = [
            release("201.0.0.1", start),
            release("201.0.0.1", now),
            release("200.0.1.9", patch),
            release("202.0.0.1", now + datetime.timedelta(days=1)),
        ]
        line, warn = cef["age"](data, now)
        self.assertIn("Mac stable 200.0.1.9", line)
        self.assertTrue(warn)

    def test_mac_bundle_preserves_english_metal_and_sandbox_on_both_architectures(self):
        skip = cef["skip_files"]
        common = {"en.lproj", "icudtl.dat", "gpu_shader_cache.bin", "resources.pak",
                  "chrome_100_percent.pak", "chrome_200_percent.pak"}
        for arch in ["arm64", "x86_64"]:
            keep = common | {f"v8_context_snapshot.{arch}.bin", f"webui_code_cache.{arch}.pak"}
            other = {"fr.lproj", "en_GB.lproj", "ja_FEMININE.lproj"}
            self.assertEqual(skip("/bundle/Resources", keep | other), other)
        optional = {"libvk_swiftshader.dylib", "vk_swiftshader_icd.json", "libvulkan.dylib"}
        keep = {"libcef_sandbox.dylib", "unknown.dylib"}
        self.assertEqual(skip("/bundle/Libraries", keep | optional), optional)
        self.assertFalse(skip("/bundle/Versions/A", {"Chromium Embedded Framework", "Libraries"}))

    @unittest.skipIf(os.name != "posix", "macOS packaging uses flock")
    def test_signed_bundle_is_reused_but_verified_and_launched_in_a_fresh_home(self):
        pack = Path(__file__).resolve().parents[1] / ".github/package-desktop.py"
        script = runpy.run_path(str(pack))
        package = script["package"]
        target = "aarch64-apple-darwin"
        cli = Path("target") / target / "release/cellix"
        gui = Path("target/desktop") / target / "release/cellix-desktop"
        with tempfile.TemporaryDirectory() as work:
            old = Path.cwd()
            os.chdir(work)
            try:
                for path in [cli, gui, Path("harness/cef.py"), Path("sdk/.sha256"),
                             Path("helper"), Path("desktop/assets/Cellix.icns")]:
                    path.parent.mkdir(parents=True, exist_ok=True)
                    path.write_bytes(b"fixture")
                for name in script["DOCS"]:
                    Path(name).write_text(name)
                roots, verified, homes = [], [], []

                def run(cmd, **kwargs):
                    if cmd[:2] == ["codesign", "--verify"]:
                        self.assertEqual(cmd[2:4], ["--deep", "--strict"])
                        verified.append(cmd[-1])
                    if cmd[1] == "--check-browser":
                        homes.append(kwargs["env"]["HOME"])

                fake = {"cache": lambda _: Path("."), "check": lambda: None,
                        "bundle": lambda root, *_: roots.append(root)}
                with mock.patch("runpy.run_path", return_value=fake), mock.patch("subprocess.run", run):
                    package(target, target, "1", True)
                    package(target, target, "1", True)
                    self.assertEqual(len(roots), 1)
                    self.assertEqual(verified, roots * 2)
                    self.assertEqual(len(set(homes)), 2)
                    self.assertTrue(all(not Path(home).exists() for home in homes))
                    gui.write_bytes(b"changed")
                    package(target, target, "1", True)
                    package(target, target, "2", True)
                    Path("helper").write_bytes(b"updated")
                    package(target, target, "2", True)
                    self.assertEqual(len(set(roots)), 4)
                    self.assertEqual(verified[1:], roots)
            finally:
                os.chdir(old)

    def test_both_release_targets_have_a_digest(self):
        self.assertEqual(set(cef["TARGETS"].values()), {"arm64", "x64"})
        for arch in cef["TARGETS"].values():
            self.assertEqual(len(bytes.fromhex(cef["SHA256"][arch])), 32)


if __name__ == "__main__":
    unittest.main()
