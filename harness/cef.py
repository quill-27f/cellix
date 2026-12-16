"""Pin, check and package Chromium for the two macOS Desktop builds."""
import argparse
import datetime
import hashlib
import json
from pathlib import Path
import plistlib
import shutil
import subprocess
import sys
import tempfile
import urllib.parse
import urllib.request

ROOT = Path(__file__).resolve().parents[1]
VERSION = "158.0.7+g8900448+chromium-158.0.8127.108"
RELEASED = datetime.date(2026, 12, 3)
SHA256 = {
    "arm64": "45a375d112040bd5b1aa38df1dedb6152b5bc44fd5cf5ee5fca85a3050aa7647",
    "x64": "6f1e4bd48023e639dbdca3fa16beaffcefe2903fdace7cb45a1e5a0a7295acd8",
}
TARGETS = {"aarch64-apple-darwin": "arm64", "x86_64-apple-darwin": "x64"}
FRAMEWORK = "Chromium Embedded Framework"
HELPERS = ("", "Alerts", "GPU", "Plugin", "Renderer")
STABLE = "https://versionhistory.googleapis.com/v1/chrome/platforms/mac/channels/stable/versions/all/releases?pageSize=500"


def age(releases, today):
    """Use the first rollout date of each version, not later percentage changes."""
    version = VERSION.split("chromium-")[1]
    dates = {}
    for entry in releases:
        date = datetime.date.fromisoformat(entry["serving"]["startTime"][:10])
        name = entry["version"]
        if date <= today:
            dates[name] = min(dates.get(name, date), date)
    # Early rollout cohorts can have a higher major than the latest
    # stable patch. Compare release dates first, then version numbers.
    current = max(dates, key=lambda v: (dates[v], tuple(map(int, v.split(".")))))
    lag = (dates[current] - RELEASED).days
    return (f"Chromium {version} ({RELEASED}, {(today - RELEASED).days} days old), "
            f"Mac stable {current} ({dates[current]}), lag {max(lag, 0)} days", lag > 28)


def check():
    today = datetime.datetime.now(datetime.timezone.utc).date()
    try:
        with urllib.request.urlopen(STABLE, timeout=15) as response:
            message, warn = age(json.load(response)["releases"], today)
    except (OSError, ValueError, KeyError) as error:
        print(f"WARNING: failed to check Mac stable against CEF {VERSION} "
              f"({(today - RELEASED).days} days old): {error}", file=sys.stderr)
        return
    print(message, file=sys.stderr)
    if warn:
        print("WARNING: Chromium is more than four weeks behind stable. "
              "Check security fixes and refresh the CEF pin before release.", file=sys.stderr)


def run(*args):
    subprocess.run(args, check=True, stdout=sys.stderr)


def download(folder, arch):
    name = f"cef_binary_{VERSION}_macos{arch}_minimal.tar.bz2"
    source = "https://cef-builds.spotifycdn.com/" + urllib.parse.quote(name)
    sdk = folder / "sdk"
    if (sdk / ".sha256").is_file() and (sdk / ".sha256").read_text() == SHA256[arch]:
        return
    with tempfile.TemporaryDirectory(dir=folder) as temp:
        archive = Path(temp) / name
        run("curl", "--fail", "--silent", "--show-error", "--location", "--proto", "=https",
            "--retry", "2", "--output", archive, source)
        digest = hashlib.sha256()
        with archive.open("rb") as source_file:
            for chunk in iter(lambda: source_file.read(1024 * 1024), b""):
                digest.update(chunk)
        if digest.hexdigest() != SHA256[arch]:
            raise RuntimeError(f"Unverified Chromium archive {name}")
        work = Path(temp) / "sdk"
        work.mkdir()
        run("tar", "-xjf", archive, "--strip-components=1", "-C", work)
        (work / ".sha256").write_text(SHA256[arch])
        work.rename(sdk)


def cache(target):
    return ROOT / "target" / "cef" / VERSION / TARGETS[target]


def prepare(target, development=False):
    """Called under Cargo's build guard. Nothing is downloaded at application startup."""
    import fcntl
    folder = cache(target)
    folder.mkdir(parents=True, exist_ok=True)
    with (folder / "lock").open("a") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        arch = TARGETS[target]
        download(folder, arch)
        cpu = {"x64": "x86_64", "arm64": "arm64"}[arch]
        sdk = folder / "sdk"
        build = folder / "build"
        wrapper = build / "libcef_dll_wrapper/libcef_dll_wrapper.a"
        if not wrapper.is_file():
            run("cmake", "-S", sdk, "-B", build, "-DCMAKE_BUILD_TYPE=Release",
                "-DPROJECT_ARCH=" + cpu, "-DCMAKE_OSX_ARCHITECTURES=" + cpu)
            run("cmake", "--build", build, "--target", "libcef_dll_wrapper", "--parallel", "2")
        helper = folder / "helper"
        main = ROOT / "desktop/src/browser/helper.cc"
        if not helper.is_file() or helper.stat().st_mtime < max(main.stat().st_mtime, wrapper.stat().st_mtime):
            run("xcrun", "clang++", "-arch", cpu, "-std=c++20", "-mmacosx-version-min=13.0",
                "-DNDEBUG", "-fno-exceptions", "-fno-rtti", "-I", sdk, main, wrapper,
                "-framework", "AppKit", "-Wl,-dead_strip", "-o", helper)
        if development:
            # Debug executables launched outside an app bundle still need a
            # private, signed framework and matching sandbox helpers.
            root = folder / "dev/Cellix.app"
            if not root.is_dir() or root.stat().st_mtime < max(helper.stat().st_mtime, Path(__file__).stat().st_mtime):
                with tempfile.TemporaryDirectory(dir=folder) as temp:
                    stage = Path(temp) / "Cellix.app"
                    (stage / "Contents/Resources").mkdir(parents=True)
                    with (stage / "Contents/Info.plist").open("wb") as file:
                        plistlib.dump({"CFBundleIdentifier": "com.quill27f.cellix.development",
                                       "CFBundleName": "Cellix", "CFBundlePackageType": "APPL",
                                       "CFBundleExecutable": "cellix-desktop",
                                       "CFBundleVersion": "1"}, file)
                    bundle(stage, target, "1")
                    root.parent.mkdir(exist_ok=True)
                    if root.exists():
                        root.rename(Path(temp) / "previous")
                    stage.rename(root)
        print(folder)


def skip_files(folder, names):
    # Cellix ships in English. CEF's default en-US strings live in en.lproj.
    # Keep ICU, both image scales and ANGLE's Metal shader cache. Neither
    # supported Mac architecture uses SwANGLE's optional Vulkan renderer.
    if Path(folder).name == "Resources":
        return {name for name in names if name.endswith(".lproj") and name != "en.lproj"}
    if Path(folder).name == "Libraries":
        return set(names).intersection({"libvk_swiftshader.dylib", "vk_swiftshader_icd.json",
                                        "libvulkan.dylib"})
    return set()


def sign(path):
    run("codesign", "--force", "--sign", "-", path)


def bundle(root, target, version):
    """Nested code must be signed from the inside out before signing Cellix.app."""
    folder = cache(target)
    source = folder / "sdk"
    frameworks = root / "Contents/Frameworks"
    framework = frameworks / (FRAMEWORK + ".framework")
    current = framework / "Versions/A"
    shutil.copytree(source / "Release" / framework.name, current, symlinks=True, ignore=skip_files)
    if not (current / "Resources/en.lproj/locale.pak").is_file():
        raise RuntimeError("Missing Chromium English resources")
    if not (current / "Libraries/libcef_sandbox.dylib").is_file():
        raise RuntimeError("Missing Chromium helper sandbox")
    (framework / "Versions/Current").symlink_to("A")
    for item in (FRAMEWORK, "Libraries", "Resources"):
        (framework / item).symlink_to("Versions/Current/" + item)
    for library in sorted((current / "Libraries").glob("*.dylib")):
        sign(library)
    sign(framework)
    for kind in HELPERS:
        name = "Cellix Helper" + (f" ({kind})" if kind else "")
        app = frameworks / (name + ".app")
        binary = app / "Contents/MacOS" / name
        binary.parent.mkdir(parents=True)
        shutil.copy2(folder / "helper", binary)
        run("xcrun", "strip", "-x", "-S", binary)
        with (app / "Contents/Info.plist").open("wb") as file:
            plistlib.dump({
                "CFBundleName": name,
                "CFBundleIdentifier": "com.quill27f.cellix.helper" + ("." + kind.lower() if kind else ""),
                "CFBundleExecutable": name,
                "CFBundlePackageType": "APPL",
                "CFBundleVersion": version,
                "CFBundleShortVersionString": version,
                "LSUIElement": True,
                "NSHighResolutionCapable": True,
            }, file)
        sign(app)
    for doc in ["LICENSE.txt", "CREDITS.html"]:
        shutil.copyfile(source / doc, root / "Contents/Resources" / ("Chromium-" + doc))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--prepare", choices=TARGETS)
    parser.add_argument("--development", action="store_true")
    args = parser.parse_args()
    if args.prepare:
        prepare(args.prepare, args.development)
    else:
        check()
