import os
from pathlib import Path
import plistlib
import shutil
import struct
import subprocess
import sys
import tempfile
import tomllib
import zipfile

ROOT = Path(__file__).resolve().parents[1]
DIST = ROOT / "dist"
SPEC = tomllib.loads((ROOT / "gizlet.toml").read_text(encoding="utf-8"))
VERSION = SPEC["version"]
MAC_FILE = DIST / f"Overeaten-{VERSION}-macOS-universal.dmg"
WIN_FILE = DIST / f"Overeaten-{VERSION}-Windows-x64.exe"


def run(*args, **kwargs):
    return subprocess.run([str(arg) for arg in args], check=True, **kwargs)


def unpack(target, folder):
    package = DIST / f"{SPEC['id']}-{VERSION}-{target}-full.gzl"
    with zipfile.ZipFile(package) as archive:
        archive.extractall(folder)


def mac_installer(work):
    arm, intel = work / "arm", work / "intel"
    unpack("aarch64-apple-darwin", arm)
    unpack("x86_64-apple-darwin", intel)
    image = work / "image"
    contents = image / "Overeaten.app/Contents"
    executable = contents / "MacOS/Overeaten"
    executable.parent.mkdir(parents=True)
    resources = contents / "Resources"
    for folder in ("assets", "licenses"):
        shutil.copytree(arm / folder, resources / folder)
    run("lipo", "-create", arm / "bin/overeaten", intel / "bin/overeaten", "-output", executable)
    executable.chmod(0o755)
    # Apple bundle versions use numeric components, even for a -dev.N distribution.
    marketing_version, _, build_number = VERSION.partition("-dev.")
    with (contents / "Info.plist").open("wb") as stream:
        plistlib.dump(dict(CFBundleIdentifier=SPEC["id"], CFBundleName="Overeaten",
                           CFBundleExecutable="Overeaten", CFBundlePackageType="APPL",
                           CFBundleShortVersionString=marketing_version, CFBundleVersion=build_number or VERSION,
                           NSHighResolutionCapable=True), stream)
    identity = os.getenv("MAC_SIGN_IDENTITY", "-")
    sign = ["codesign", "--force", "--sign", identity]
    if identity != "-":
        sign += ["--options", "runtime", "--timestamp"]
    run(*sign, contents.parent)
    run("codesign", "--verify", "--strict", contents.parent)
    (image / "Applications").symlink_to("/Applications")
    run("hdiutil", "create", "-ov", "-fs", "HFS+", "-format", "UDZO", "-volname", "Overeaten", "-srcfolder", image, MAC_FILE)
    if identity != "-":
        run(*sign, MAC_FILE)
        run("xcrun", "notarytool", "submit", MAC_FILE, "--keychain-profile", os.environ["MAC_NOTARY_PROFILE"], "--wait")
        run("xcrun", "stapler", "staple", MAC_FILE)


def windows_installer(work):
    unpack("x86_64-pc-windows-msvc", work)
    candidates = (Path(os.environ[key]) / folder / version / "ISCC.exe"
                  for key, folder in (("LOCALAPPDATA", "Programs"), ("ProgramFiles", ""), ("ProgramFiles(x86)", ""))
                  for version in ("Inno Setup 7", "Inno Setup 6"))
    compiler = shutil.which("iscc") or next((item for item in candidates if item.is_file()), None)
    if not compiler:
        raise SystemExit("Install Inno Setup 6 or 7 for Windows before building.")
    run(compiler, f"/DSource={work}", f"/DVersion={VERSION}", f"/O{DIST}",
        f"/F{WIN_FILE.stem}", ROOT / "scripts/overeaten.iss")


def play_installed(executable, work):
    run(executable, "--check-install", cwd=work, timeout=30)
    if os.getenv("OVEREATEN_HEADLESS_CHECK") == "1":
        return
    capture = work / "installed.png"
    environment = dict(os.environ, OVEREATEN_CAPTURE=str(capture), OVEREATEN_WINDOW="640x480",
                       OVEREATEN_SCENE="dining", GIZLET_SAVE_DIR=str(work / "saves"))
    if os.name == "nt" and os.environ.get("GIZLET_GL"):
        for library in Path(os.environ["GIZLET_GL"]).glob("*.dll"):
            shutil.copy2(library, executable.parent)
    run(executable, cwd=work, env=environment, timeout=120)
    data = capture.read_bytes()
    width, height = struct.unpack(">II", data[16:24])
    if data[:8] != b"\x89PNG\r\n\x1a\n" or width < 640 or width * 3 != height * 4 or len(data) < 16_384:
        raise SystemExit("The installed game did not render the dining room.")
    print(f"Installed game rendered {width}×{height}, {len(data)} PNG bytes.")


def test_mac(work, installer=MAC_FILE):
    mount = work / "volume"
    run("hdiutil", "attach", "-readonly", "-nobrowse", "-mountpoint", mount, installer)
    try:
        run("ditto", mount / "Overeaten.app", work / "Overeaten.app")
    finally:
        run("hdiutil", "detach", mount)
    binary = work / "Overeaten.app/Contents/MacOS/Overeaten"
    run("lipo", binary, "-verify_arch", "arm64", "x86_64")
    run("codesign", "--verify", "--strict", work / "Overeaten.app")
    play_installed(binary, work)


def test_windows(work, installer=WIN_FILE):
    installed = work / "installation"
    run(installer, "/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/NOICONS", f"/DIR={installed}", timeout=120)
    try:
        play_installed(installed / "bin/overeaten.exe", work)
    finally:
        uninstaller, = installed.glob("unins*.exe")
        run(uninstaller, "/VERYSILENT", "/NORESTART", timeout=120)


if __name__ == "__main__":
    commands = {("installer", "macos"): mac_installer, ("installer", "windows"): windows_installer,
                ("test-installer", "macos"): test_mac, ("test-installer", "windows"): test_windows}
    action = commands[tuple(sys.argv[1:3])]
    with tempfile.TemporaryDirectory() as directory:
        action(Path(directory), *(Path(arg).resolve() for arg in sys.argv[3:]))
