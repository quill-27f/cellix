"""Pack the native app with the CLI from the same commit, beside its executable."""
from pathlib import Path
import contextlib
import hashlib
import os
import plistlib
import runpy
import shutil
import subprocess
import sys
import tarfile
import tempfile


DOCS = ["LICENSE-APACHE", "LICENSE-MIT", "README.md", "GUIDE.md"]


def bundle_key(cli, gui, target, version, sdk):
    """Cover the binaries, exact packaging recipe, resources and pinned SDK."""
    digest = hashlib.sha256()
    for part in (version, target):
        digest.update(part.encode() + b"\0")
    files = [cli, gui, Path(__file__), Path("harness/cef.py"), sdk / "helper",
             sdk / "sdk/.sha256", Path("desktop/assets/Cellix.icns"), *map(Path, DOCS)]
    if Path("desktop/README.md").is_file():
        files.append(Path("desktop/README.md"))
    for source in files:
        h = hashlib.sha256()
        with source.open("rb") as f:
            for chunk in iter(lambda: f.read(1024 * 1024), b""):
                h.update(chunk)
        digest.update(h.digest())
    return digest.hexdigest()


def package(cli_target, desktop_target, version, native):
    mac = desktop_target.endswith("-apple-darwin")
    windows = desktop_target.endswith("-windows-msvc")
    suffix = ".exe" if windows else ""
    name = f"cellix-desktop-{desktop_target}"
    source_cli = Path("target") / cli_target / "release" / ("cellix" + suffix)
    source_gui = Path("target/desktop") / desktop_target / "release" / ("cellix-desktop" + suffix)
    with tempfile.TemporaryDirectory() as tmp, contextlib.ExitStack() as locks:
        tmp = str(Path(tmp).resolve())
        if mac:
            # Give a build one physical path. Re-signing identical helpers
            # under random paths makes macOS assess every one again.
            cef = runpy.run_path("harness/cef.py")
            cef["check"]()
            key = bundle_key(source_cli, source_gui, desktop_target, version,
                             cef["cache"](desktop_target))
            folder = source_gui.resolve().parent / "packaged" / key
            folder.mkdir(mode=0o700, parents=True, exist_ok=True)
            import fcntl
            lock = locks.enter_context((folder / "lock").open("a"))
            fcntl.flock(lock, fcntl.LOCK_EX)
            root = folder / "Cellix.app"
            complete = folder / "signed"
        else:
            root = Path(tmp) / "Cellix"
        binaries = root / "Contents/MacOS" if mac else root
        resources = root / "Contents/Resources" if mac else root
        cli = binaries / source_cli.name
        gui = binaries / source_gui.name
        if not mac or not (root.is_dir() and complete.is_file()):
            if mac and root.exists():
                # Interrupted during a previous build of these inputs.
                shutil.rmtree(root)
            binaries.mkdir(parents=True)
            resources.mkdir(parents=True, exist_ok=True)
            for doc in DOCS:
                shutil.copyfile(doc, resources / doc)
            if Path("desktop/README.md").is_file():
                shutil.copyfile("desktop/README.md", resources / "DESKTOP.md")
            if not (mac or windows):
                shutil.copyfile("desktop/assets/cellix.png", resources / "cellix.png")
            shutil.copy2(source_cli, cli)
            shutil.copy2(source_gui, gui)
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
                cef["bundle"](root, desktop_target, version)
                # Sign from the nested helpers out to the enclosing app.
                for path in [cli, root]:
                    subprocess.run(["codesign", "--force", "--sign", "-", path], check=True)
        if mac:
            # Repeat the gate even on a hit. Never run or ship a broken cache entry.
            try:
                subprocess.run(["codesign", "--verify", "--deep", "--strict", root], check=True)
            except subprocess.CalledProcessError:
                complete.unlink(missing_ok=True)
                raise
            if not complete.exists():
                complete.touch()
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
                # The first launch asks WebKit for old profiles; 0.39.0 died there.
                subprocess.run([gui, "--check-webkit"], check=True, timeout=40, cwd=tmp, env=env)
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
