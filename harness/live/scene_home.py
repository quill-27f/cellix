"""Private scene environments for the terminal tour and Desktop captures."""
from contextlib import contextmanager
import os
from pathlib import Path
import pwd
import shutil
import signal
import subprocess
import sys
import tempfile
import time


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


def server_pids(processes, binary, root):
    """Match only this binary serving a project under this tour's private root."""
    prefix = f"{Path(binary).resolve()} serve {Path(root).resolve()}/"
    for line in processes.splitlines():
        fields = line.strip().split(None, 1)
        if len(fields) == 2 and fields[1].startswith(prefix):
            yield int(fields[0])


@contextmanager
def tour_root(binary):
    with tempfile.TemporaryDirectory(prefix="cx", dir="/tmp") as root:
        try:
            yield root
        finally:
            # A detached server names its project on the command line, not
            # its cache. Killing the session hosts alone left it writing
            # sessions/*/state.json while TemporaryDirectory removed the tree.
            sent = set()
            deadline = time.monotonic() + 10
            while True:
                processes = subprocess.check_output(["ps", "-Aww", "-o", "pid=,command="],
                                                    text=True, errors="replace")
                pids = set(server_pids(processes, binary, root))
                if not pids:
                    break
                for pid in pids - sent:
                    try:
                        os.kill(pid, signal.SIGTERM)
                    except ProcessLookupError:
                        continue
                    sent.add(pid)
                if time.monotonic() > deadline:
                    raise RuntimeError(f"scene servers still writing to {root}: {sorted(pids)}")
                time.sleep(0.1)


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
        if "--visual=offer-installed-dark" in sys.argv:
            # The first look only records the stamp. The scene touches it after opening.
            program = Path(root) / "installed"
            program.write_text("#!/bin/sh\necho cellix 0.99.0\n")
            program.chmod(0o700)
            os.environ["CELLIX_INSTALLED_FOR_TEST"] = str(program)
        sys.exit(subprocess.call(sys.argv[1:]))
