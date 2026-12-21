"""Create a compressed Apple Silicon DMG from a signed Titora application."""
import argparse
import os
from pathlib import Path
import plistlib
import subprocess
import tempfile

from build_desktop import mac_application_signer, verify_arm


def pack(app, output):
    info = plistlib.loads((app / "Contents/Info.plist").read_bytes())
    if (app / "Contents/Helpers/calibre.app").exists():
        raise ValueError("calibre 应按需安装，请移除内置副本")
    verify_arm(app / "Contents/MacOS" / info["CFBundleExecutable"])
    signer = mac_application_signer(app)
    if output.suffix != ".dmg" or output.exists():
        raise ValueError("请选择一个尚未使用的 .dmg 文件名")
    output.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=output.parent) as temp:
        work = Path(temp)
        payload = work / "payload"
        payload.mkdir()
        copy = payload / app.name
        subprocess.run(["ditto", "--arch", "arm64", app, copy], check=True)
        subprocess.run(["codesign", "--verify", "--deep", "--strict", copy], check=True)
        (payload / "Applications").symlink_to("/Applications")
        image = work / output.name
        subprocess.run(["hdiutil", "create", "-srcfolder", payload, "-fs", "HFS+",
                        "-volname", "Titora", "-format", "ULMO", image], check=True)
        subprocess.run(["codesign", "--sign", signer, "--timestamp", image], check=True)
        subprocess.run(["codesign", "--verify", "--strict", image], check=True)
        subprocess.run(["hdiutil", "verify", image], check=True)
        os.link(image, output)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("app", type=Path)
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    pack(args.app.resolve(), args.output.resolve())
