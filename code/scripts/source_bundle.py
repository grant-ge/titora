"""Create a portable source snapshot for native Titora installer acceptance."""
import argparse
import hashlib
import os
from pathlib import Path
import tempfile
import tomllib
from zipfile import ZIP_DEFLATED, ZipFile, ZipInfo

PROJECT = Path(__file__).resolve().parents[2]
FILES = ("code/Cargo.toml", "code/Cargo.lock", "code/.gitattributes", "code/.gitignore",
         "docs/原生工程包复核.md", "docs/验收数据/0.1.104-五千行报价.xlsx")
DIRECTORIES = ("code/crates", "code/vendor", "code/packaging", "code/scripts", "code/demo")


def digest(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def bundle(output):
    version = tomllib.loads((PROJECT / "code/crates/desktop/Cargo.toml").read_text(encoding="utf-8"))["package"]["version"]
    name = f"titora-{version}-source"
    paths = [PROJECT / item for item in FILES]
    for folder in DIRECTORIES:
        for path in (PROJECT / folder).rglob("*"):
            if "__pycache__" in path.parts or path.name == ".DS_Store" or path.suffix == ".pyc":
                continue
            if path.is_symlink():
                raise ValueError(f"源码快照遇到符号链接 · {path.relative_to(PROJECT)}")
            if path.is_file():
                paths.append(path)
    output.mkdir(exist_ok=True, parents=True)
    target = output / (name + ".zip")
    with tempfile.TemporaryDirectory(dir=output) as work:
        archive = Path(work) / target.name
        with ZipFile(archive, "x") as package:
            for path in sorted(paths, key=lambda p: p.relative_to(PROJECT).as_posix()):
                member = ZipInfo(name + "/" + path.relative_to(PROJECT).as_posix())
                member.create_system = 3
                member.external_attr = (0o100755 if path.suffix == ".sh" else 0o100644) << 16
                package.writestr(member, path.read_bytes(), compress_type=ZIP_DEFLATED, compresslevel=9)
        checksum = digest(archive)
        try:
            os.link(archive, target)
        except FileExistsError:
            if digest(target) != checksum:
                raise ValueError(f"已有同版本源码包，内容不同 · {target}")
    return target, checksum


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output", type=Path, default=PROJECT / "code/target/candidates")
    path, checksum = bundle(parser.parse_args().output.resolve())
    print(f"{path}  SHA-256 {checksum}")
