"""Pack the native app with the CLI from the same commit, beside its executable."""
from pathlib import Path
import os
import plistlib
import runpy
import shutil
import subprocess
import sys
import tarfile
import tempfile


def package(cli_target, desktop_target, version, native):
    mac = desktop_target.endswith("-apple-darwin")
    windows = desktop_target.endswith("-windows-msvc")
    suffix = ".exe" if windows else ""
    name = f"cellix-desktop-{desktop_target}"
    with tempfile.TemporaryDirectory() as tmp:
        # Helper sandbox extensions need the physical path on macOS
        # (the default temporary folder often starts with /var).
        if mac:
            tmp = str(Path(tmp).resolve())
        root = Path(tmp) / ("Cellix.app" if mac else "Cellix")
        binaries = root / "Contents/MacOS" if mac else root
        resources = root / "Contents/Resources" if mac else root
        binaries.mkdir(parents=True)
        resources.mkdir(parents=True, exist_ok=True)
        for doc in ["LICENSE-APACHE", "LICENSE-MIT", "README.md", "GUIDE.md"]:
            shutil.copyfile(doc, resources / doc)
        if Path("desktop/README.md").is_file():
            shutil.copyfile("desktop/README.md", resources / "DESKTOP.md")
        if not (mac or windows):
            shutil.copyfile("desktop/assets/cellix.png", resources / "cellix.png")
        cli = binaries / ("cellix" + suffix)
        gui = binaries / ("cellix-desktop" + suffix)
        shutil.copy2(Path("target") / cli_target / "release" / cli.name, cli)
        shutil.copy2(Path("target/desktop") / desktop_target / "release" / gui.name, gui)
        if mac:
            shutil.copyfile("desktop/assets/Cellix.icns", resources / "Cellix.icns")
            with (root / "Contents/Info.plist").open("wb") as file:
                plistlib.dump({
                    "CFBundleName": "Cellix",
                    "CFBundleDevelopmentRegion": "en",
                    "CFBundleIconFile": "Cellix.icns",
                    "CFBundleIdentifier": "com.quill27f.cellix",
                    "CFBundleExecutable": gui.name,
                    "CFBundlePackageType": "APPL",
                    "CFBundleShortVersionString": version,
                    "CFBundleVersion": version,
                    "NSHighResolutionCapable": True,
                }, file)
            # The workspace already strips the CLI. Desktop builds in a
            # separate Cargo workspace. Strip the copy before signing.
            subprocess.run(["xcrun", "strip", "-x", "-S", gui], check=True)
            cef = runpy.run_path("harness/cef.py")
            cef["check"]()
            cef["bundle"](root, desktop_target, version)
            # Sign from the nested helpers out to the enclosing app.
            for path in [cli, root]:
                subprocess.run(["codesign", "--force", "--sign", "-", path], check=True)
            subprocess.run(["codesign", "--verify", "--deep", "--strict", root], check=True)
        if native:
            for exe in [cli, gui]:
                subprocess.run([exe, "--version"], check=True, timeout=30, cwd=tmp)
        if mac:
            if native:
                # Even macOS preferences and caches for the launch check
                # belong to this temporary directory.
                home = Path(tmp) / "home"
                home.mkdir(mode=0o700)
                env = dict(os.environ, HOME=str(home), CFFIXED_USER_HOME=str(home), TMPDIR=tmp)
                subprocess.run([gui, "--check-browser"], check=True, timeout=40, cwd=tmp, env=env)
            subprocess.run(["ditto", "-c", "-k", "--keepParent", root, name + ".zip"], check=True)
        elif windows:
            shutil.make_archive(name, "zip", tmp, root.name)
        else:
            with tarfile.open(name + ".tar.gz", "w:gz") as archive:
                archive.add(root, arcname=root.name)


if __name__ == "__main__":
    cli_target, desktop_target, version, host = sys.argv[1:]
    package(cli_target, desktop_target, version, desktop_target == host.strip())
