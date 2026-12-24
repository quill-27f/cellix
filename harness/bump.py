#!/usr/bin/env python3
"""Sets the version everywhere it's written: the workspace, the crates' dependencies on each
other, Cargo.lock and the three agent plugins. Pushing the result to main releases it.

    bump.py <version>
"""
import json, os, re, sys

root = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
new = sys.argv[1]
if not re.fullmatch(r"\d+\.\d+\.\d+", new):
    sys.exit(f"not a version: {new}")


# Every edit is worked out before any file is written, so a file that can't be changed leaves
# the tree as it was rather than half bumped.
edits = {}


def edit(path, change):
    path = os.path.join(root, path)
    with open(path) as f:
        text = f.read()
    changed = change(text)
    if changed == text:
        sys.exit(f"nothing to change in {path}, so nothing was written")
    edits[path] = changed


with open(os.path.join(root, "Cargo.toml")) as f:
    old = re.search(r'(?m)^version = "([^"]+)"', f.read()).group(1)
if old == new:
    sys.exit(f"already {new}")

edit("Cargo.toml", lambda t: t.replace(f'version = "{old}"', f'version = "{new}"', 1))
edit("desktop/Cargo.toml", lambda t: t.replace(f'version = "{old}"', f'version = "{new}"', 1))
# crates/ also holds test_env.rs, which is no crate.
crates = sorted(c for c in os.listdir(os.path.join(root, "crates"))
                if os.path.exists(os.path.join(root, "crates", c, "Cargo.toml")))
for crate in crates:
    manifest = f"crates/{crate}/Cargo.toml"
    with open(os.path.join(root, manifest)) as f:
        if f'version = "{old}"' not in f.read():
            continue
    # Only the dependencies on the workspace's own crates, which carry a path.
    edit(manifest, lambda t: "\n".join(
        line.replace(f'version = "{old}"', f'version = "{new}"') if "path =" in line else line
        for line in t.split("\n")))


def lock_versions(text):
    # Desktop also depends on the workspace's renderer and wire crates by path.
    local = "|".join(map(re.escape, [*crates, "cellix-desktop"]))
    return re.sub(
        r'(name = "(?:%s)"\nversion = )"%s"' % (local, re.escape(old)),
        rf'\1"{new}"', text)


edit("Cargo.lock", lock_versions)
edit("desktop/Cargo.lock", lock_versions)
for plugin in ["claude-code/.claude-plugin/plugin.json", "codex/plugin.json", "gemini/gemini-extension.json"]:
    edit(f"crates/cellix/integrations/{plugin}",
         lambda t: t.replace(f'"version": "{old}"', f'"version": "{new}"', 1))
for path, text in edits.items():
    with open(path, "w") as f:
        f.write(text)

changelog = os.path.join(root, "CHANGELOG.md")
if not os.path.exists(changelog) or f"## [{new}]" not in open(changelog).read():
    print(f"CHANGELOG.md needs a '## [{new}] - <date>' section before this is pushed.")
print(f"{old} -> {new}")
