"""Private scene environments for the terminal tour and Desktop captures."""
import os
from pathlib import Path
import pwd
import shutil
import subprocess
import sys
import tempfile


def private_home(root):
    """Use a fresh home even for helpers that don't pass an explicit env."""
    root = Path(root).resolve()
    home = root / "home"
    if home == Path(pwd.getpwuid(os.getuid()).pw_dir).resolve():
        raise ValueError("a scene needs a disposable home")
    home.mkdir(mode=0o700)
    for name in ("CELLIX_WORKSPACE", "CELLIX_AGENT", "CELLIX_HELD", "CELLIX_NAME",
                 "CELLIX_DESKTOP_PIXELS", "TERMINAL_BROWSER_TERMINAL_SOCKET",
                 "CLAUDE_CONFIG_DIR", "CODEX_HOME", "GEMINI_CLI_HOME", "CLAUDECODE",
                 "GIT_CONFIG_GLOBAL", "GIT_WORK_TREE", "GIT_DIR", "XDG_RUNTIME_DIR",
                 "SSH_AUTH_SOCK", "ENV", "BASH_ENV"):
        os.environ.pop(name, None)
    os.environ.update(HOME=str(home), TMPDIR=str(root),
                      XDG_CACHE_HOME=str(home / ".cache"),
                      XDG_CONFIG_HOME=str(home / ".config"),
                      XDG_DATA_HOME=str(home / ".local/share"),
                      XDG_STATE_HOME=str(home / ".local/state"))
    tempfile.tempdir = str(root)

    # Check the final environment, including overrides in a scene, before exec.
    # A few layout scenes use a second home within the same scratch folder.
    def check(event, args):
        if event != "subprocess.Popen":
            return
        env = os.environ if args[3] is None else args[3]
        for name in ("HOME", "XDG_CONFIG_HOME", "XDG_DATA_HOME", "XDG_CACHE_HOME",
                     "XDG_STATE_HOME", "TMPDIR"):
            path = Path(env.get(name, ""))
            if not path.is_absolute() or not path.resolve().is_relative_to(root):
                raise ValueError(f"scene {name} outside its scratch directory")
        for config in (Path(env["HOME"]) / ".config", Path(env["XDG_CONFIG_HOME"])):
            if not (config / "cellix/settings.json").resolve().is_relative_to(root):
                raise ValueError("scene settings outside its scratch directory")

    sys.addaudithook(check)
    return str(home)


def seed_tex(cache, home):
    """Copy package files only. No writable links back to a real cache."""
    for name in ("Tectonic", "TectonicProject.Tectonic"):
        source = cache / name
        if source.is_dir() and not source.is_symlink() and not (Path(home) / "Library/Caches" / name).exists():
            shutil.copytree(source, Path(home) / "Library/Caches" / name,
                            ignore=lambda base, names: [n for n in names
                                                       if (Path(base) / n).is_symlink()])


if __name__ == "__main__":
    with tempfile.TemporaryDirectory(prefix="cx-visual-", dir="/tmp") as root:
        private_home(root)
        sys.exit(subprocess.call(sys.argv[1:]))
