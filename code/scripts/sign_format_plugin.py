"""Package a local format manifest with a detached macOS Developer ID signature."""
import argparse
import json
from pathlib import Path
import subprocess
import tempfile


def package(source, output, identity):
    manifest = source.read_text(encoding="utf-8")
    plugin = json.loads(manifest)
    with tempfile.TemporaryDirectory() as folder:
        raw = Path(folder) / "manifest"
        signature = Path(folder) / "signature"
        raw.write_bytes(manifest.encode())
        subprocess.run(["/usr/bin/codesign", "--sign", identity, "--timestamp",
                        "--identifier", plugin["id"], "--detached", signature, raw], check=True)
        output.write_text(json.dumps({"manifest": manifest, "signature": signature.read_bytes().hex()},
                                     ensure_ascii=False) + "\n", encoding="utf-8")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("manifest", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--identity", required=True)
    args = parser.parse_args()
    package(args.manifest, args.output, args.identity)
