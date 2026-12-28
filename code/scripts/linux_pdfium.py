"""Prepare the pinned x86-64 Linux PDFium runtime and its redistribution notices."""
from pathlib import Path
import hashlib
import sys
import urllib.request
import zipfile

from pdfium_runtime import install_member, check_notices, LICENSE_PREFIX, NOTICES

ROOT = Path(__file__).resolve().parents[1] / 'target/dependencies/pdfium-linux'
WHEEL = 'pypdfium2-5.13.0-py3-none-manylinux_2_17_x86_64.manylinux2014_x86_64.whl'
URL = 'https://files.pythonhosted.org/packages/d3/7c/74a2fb48e5b0d2402d9ca64b39074c722d67e9a8a2c58449a843a8c2329a/' + WHEEL
SHA256 = '81df25c1ab4c13ff773102d3cbea1967511d079123b067fc077bd0c4d57d91d8'


def stage(package=None):
    ROOT.mkdir(parents=True, exist_ok=True)
    wheel = ROOT / WHEEL
    if package is None and not wheel.exists():
        with urllib.request.urlopen(URL, timeout=90) as response:
            data = response.read()
        if hashlib.sha256(data).hexdigest() != SHA256:
            raise ValueError('Unexpected PDFium download')
        wheel.write_bytes(data)
    if hashlib.sha256(wheel.read_bytes()).hexdigest() != SHA256:
        raise ValueError('Unexpected PDFium archive')
    with zipfile.ZipFile(wheel) as archive:
        member = 'pypdfium2_raw/libpdfium.so'
        if package is None:
            install_member(archive, member, ROOT / 'libpdfium.so')
            return
        if (ROOT / 'libpdfium.so').read_bytes() != archive.read(member):
            raise ValueError('PDFium link input differs from the package')
        install_member(archive, member, package / 'usr/lib/titora/libpdfium.so')
        doc = package / 'usr/share/doc/titora'
        for name in archive.namelist():
            if name.startswith(LICENSE_PREFIX) and not name.endswith('/'):
                install_member(archive, name, doc / NOTICES / name.removeprefix(LICENSE_PREFIX))
        check_notices(doc)


if __name__ == '__main__':
    stage(Path(sys.argv[1]) if len(sys.argv) > 1 else None)
