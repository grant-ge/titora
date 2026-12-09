"""Exercise the signed macOS format-plugin contract against one Titora executable."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import signal
import subprocess
import tempfile
import time


def check(executable, work):
    packages = Path(__file__).resolve().parents[1] / "plugins" / "srt"
    env = {**os.environ, "TITORA_DATA_DIR": str(work / "state")}
    prefix = [str(executable), "--format-plugin"]
    plugin = "app.titora.subtitles"

    def invoke(*args, ok=True):
        result = subprocess.run([*prefix, *args], env=env, capture_output=True, text=True, timeout=20)
        if (result.returncode == 0) != ok:
            raise AssertionError((args, result.returncode, result.stderr))
        return result.stdout

    digest = hashlib.sha256(executable.read_bytes()).digest()
    v1, v2 = (packages / f"subrip-v{i}.titoraplugin" for i in (1, 2))
    source = work / "Cues.SRT"
    clock = "00:00:01.000 --> 00:00:02.000"
    original = f"1\r\n{clock}\r\nHarbor 港口\r\nSecond line\r\n".encode()
    source.write_bytes(original)
    assert invoke("list") == ""
    invoke("preview", source, ok=False)
    invoke("install", v1)
    assert invoke("list").strip() == plugin + " v1"
    assert invoke("preview", source).startswith("1\n")
    invoke("install", v2)
    assert invoke("preview", source) == clock + "\nHarbor 港口\nSecond line"
    assert "Harbor" in invoke("find", source, "Harbor")
    altered = work / "changed.titoraplugin"
    package = json.loads(v2.read_text())
    package["manifest"] = package["manifest"].replace('"version": 2', '"version": 3')
    altered.write_text(json.dumps(package))
    invoke("install", altered, ok=False)
    assert invoke("list").strip() == plugin + " v2"
    invoke("rollback", plugin)
    assert invoke("preview", source).startswith("1\n")
    invoke("install", v2)
    # Terminate the worker for a real pending open. Check its direct parent
    # and exact binary/argument before targeting the disposable child.
    long_source = work / "Many.srt"
    long_source.write_bytes(original * (1900000 // len(original)))
    with subprocess.Popen([*prefix, "preview", long_source], env=env, stdout=subprocess.DEVNULL,
                          stderr=subprocess.PIPE) as host:
        deadline = time.monotonic() + 12
        killed = False
        while time.monotonic() < deadline and host.poll() is None:
            children = subprocess.run(["/usr/bin/pgrep", "-P", str(host.pid)], capture_output=True, text=True)
            for child in children.stdout.split():
                args = subprocess.run(["/bin/ps", "-p", child, "-o", "command="], capture_output=True, text=True)
                if args.stdout.strip() == f"{executable} --format-worker":
                    try:
                        os.kill(int(child), signal.SIGKILL)
                        killed = True
                    except ProcessLookupError:
                        pass
            if killed:
                break
        assert killed and host.wait(timeout=12) != 0, "Expected one interrupted real worker"
    assert invoke("preview", source).startswith(clock)
    invoke("remove", plugin)
    assert invoke("list") == ""
    assert invoke("preview", source) == original.decode().replace("\r\n", "\n")
    assert source.read_bytes() == original
    assert hashlib.sha256(executable.read_bytes()).digest() == digest
    print("Install, update, signature rejection, rollback, worker termination, retry and missing-provider source passed.")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("executable", type=Path)
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as tmp:
        check(args.executable.resolve(), Path(tmp))
