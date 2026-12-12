"""Generate the macOS Desktop cask from the two published ZIP archives."""
import hashlib
from pathlib import Path
import re
import sys


def cask(version, folder):
    if not re.fullmatch(r"[0-9]+\.[0-9]+\.[0-9]+", version):
        raise ValueError("expected a Cellix release version")

    def checksum(arch):
        archive = folder / f"cellix-desktop-{arch}-apple-darwin.zip"
        with archive.open("rb") as stream:
            digest = hashlib.sha256()
            for chunk in iter(lambda: stream.read(1024 * 1024), b""):
                digest.update(chunk)
            return digest.hexdigest()

    return f'''cask "cellix-desktop" do
  arch arm: "aarch64", intel: "x86_64"

  version "{version}"
  sha256 arm:   "{checksum('aarch64')}",
         intel: "{checksum('x86_64')}"

  url "https://github.com/quill-27f/cellix/releases/download/v#{{version}}/cellix-desktop-#{{arch}}-apple-darwin.zip"
  name "Cellix Desktop"
  desc "Workspace manager and terminal for coding agents"
  homepage "https://github.com/quill-27f/cellix"

  app "Cellix.app"
end
'''


if __name__ == "__main__":
    version, folder, dest = sys.argv[1:]
    Path(dest).write_text(cask(version, Path(folder)), encoding="utf-8")
