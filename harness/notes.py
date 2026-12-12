#!/usr/bin/env python3
"""Prints a release's notes: its section of CHANGELOG.md, then how to install it. Exits 1 when
the changelog has no section for the version, which CI checks before anything is released.

    notes.py <version> [CHANGELOG.md]
"""
import re, sys

version = sys.argv[1]
path = sys.argv[2] if len(sys.argv) > 2 else "CHANGELOG.md"
with open(path) as f:
    text = f.read()
found = re.search(r"(?ms)^## \[%s\][^\n]*\n(.*?)(?=^## \[|^\[[^\]]+\]: |\Z)" % re.escape(version), text)
if not found or not found.group(1).strip():
    sys.exit(f"{path} has no section for {version}")

DOWNLOAD = "https://github.com/quill-27f/cellix/releases/download/v{}/cellix-{}.{}"
targets = [
    ("macOS, Apple silicon", "aarch64-apple-darwin", "tar.gz"),
    ("macOS, Intel", "x86_64-apple-darwin", "tar.gz"),
    ("Linux, ARM64", "aarch64-unknown-linux-musl", "tar.gz"),
    ("Linux, x86-64", "x86_64-unknown-linux-musl", "tar.gz"),
    ("Windows, x86-64", "x86_64-pc-windows-msvc", "zip"),
]
print(found.group(1).strip())
print("""
## Install

Cellix Desktop includes the matching CLI. On macOS, use Homebrew.

```sh
brew install --cask quill-27f/tap/cellix-desktop
# For an existing installation
brew upgrade --cask quill-27f/tap/cellix-desktop
```

| Machine | Desktop with CLI | Standalone CLI |
|---|---|---|""")
for name, target, kind in targets:
    desktop = "desktop-" + target.replace("-linux-musl", "-linux-gnu")
    archive = "tar.gz" if "linux" in target else "zip"
    gui = DOWNLOAD.format(version, desktop, archive)
    cli = DOWNLOAD.format(version, target, kind)
    print(f"| {name} | [Desktop ({archive})]({gui}) | [CLI ({kind})]({cli}) |")
print(f"""
Check the archive against the SHA-256 digest in `checksums.txt`. Linux Desktop
uses glibc. The standalone Linux CLI is statically linked.

### Standalone CLI

Choose Homebrew or Cargo.

```sh
brew install quill-27f/tap/cellix
cargo install --locked --git https://github.com/quill-27f/cellix --tag v{version} cellix
```

Run `cellix setup claude`, `cellix setup codex` or `cellix setup gemini` to connect your agent.""")
