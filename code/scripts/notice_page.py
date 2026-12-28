"""Build the offline third-party notice page from the installed payload."""
from html import escape
import json
from urllib.parse import quote

import cmark_notices
import pdfium_runtime
import print_runtime


def link(path, label):
    return f'<a href="{quote(path, safe="/")}">{escape(label)}</a>'


def file_list(items):
    return '<ul>' + ''.join(f'<li>{entry}</li>' for entry in items) + '</ul>'


def render(payload, target, version):
    root = payload / 'licenses'
    catalog = json.loads((root / 'rust/index.json').read_bytes())
    if (catalog['target'], catalog['version']) != (target, version):
        raise ValueError("声明页面与目标版本不符")
    release = tuple(map(int, version.split('.')))
    if release >= (0, 1, 129):
        product = 'Titora'
    else:
        product = 'titora' if release >= (0, 1, 127) else 'DocOne'
    rows = ['<!doctype html><html lang="zh-CN"><meta charset="utf-8">',
            '<meta name="viewport" content="width=device-width,initial-scale=1">',
            f'<title>第三方声明 · {product}</title>',
            '<style>:root{color-scheme:light dark}body{max-width:56rem;margin:auto;padding:1.5rem;'
            'font:1rem/1.6 system-ui,sans-serif;overflow-wrap:anywhere}h2{margin-top:2rem}'
            'h3{font-size:1.05rem;margin:0}article{border-top:1px solid GrayText;padding:1rem 0}'
            'p,ul{margin:.3rem 0}pre{white-space:pre-wrap}a{color:LinkText}</style>',
            '<main><h1>第三方声明</h1>', f'<p>{product} {escape(version)} · {escape(target)}</p>']
    if target == 'x86_64-unknown-linux-gnu':
        rows.append('<h2>OCR · PDF 表单</h2>')
        rows.append(file_list(link('office/' + file.name, file.name)
                              for file in sorted((root / 'office').glob('*.txt'))))
        pdf = root / 'pdfium'
        rows.append('<h2 id="pdfium">PDFium</h2>')
        rows.append(file_list(link(f.relative_to(root).as_posix(), f.relative_to(pdf).as_posix())
                              for f in sorted(pdf.rglob('*')) if f.is_file()))
        rows.append('<h2 id="markdown">Markdown</h2>')
        rows.append(file_list(link('markdown/' + file.name, file.name)
                              for file in sorted((root / 'markdown').glob('*.txt'))))
    if target == 'x86_64-pc-windows-msvc':
        pdfium_runtime.check_pinned_payload(payload)
        print_runtime.verify(payload)
        markdown = cmark_notices.verify(payload)
        rows.extend(['<nav><a href="#markdown">Markdown</a> · <a href="#pdfium">PDFium</a> · <a href="#print">排印组件</a> · '
                     '<a href="#rust">Rust 组件</a></nav>', '<h2 id="markdown">Markdown</h2>',
                     link('markdown/copyright.txt', 'cmark-gfm ' + markdown['version']),
                     '<h2 id="pdfium">PDFium</h2>'])
        pdf = root / 'pdfium'
        rows.append(file_list(link(f.relative_to(root).as_posix(), f.relative_to(pdf).as_posix())
                              for f in sorted(pdf.rglob('*')) if f.is_file()))
        rows.append('<h2 id="print">排印组件</h2>')
        records = json.loads((payload / print_runtime.MANIFEST).read_bytes())
        ports = sorted({(r['port'], r['version']) for r in records})
        rows.append(file_list(link(f'print/{port}/copyright', f'{port} {v}') for port, v in ports))
    rows.extend(['<h2 id="rust">Rust 组件</h2>',
                 link('rust/INDEX.txt', '完整索引、来源与校验值')])
    for item in catalog['packages']:
        name = escape(item['name'] + ' ' + item['version'])
        rows.extend([f'<article><h3>{name}</h3>', f'<p>{escape(item["license"] or "见原文")}</p>'])
        if not item['notices']:
            rows.append('<p>此版本尚缺独立许可文件。以下为发布归档中的原始声明及对应标准条款。</p>')
        for label, digest in item.get('declarations', {}).items():
            excerpt = (root / 'rust/texts' / (digest + '.txt')).read_text(encoding='utf-8')
            rows.append(f'<details><summary>{escape(label)}</summary><pre>{escape(excerpt)}</pre></details>')
        for field, prefix in [('notices', ''), ('standard_terms', '标准条款 · ')]:
            if refs := item.get(field):
                rows.append(file_list(link(f'rust/texts/{digest}.txt', prefix + label)
                                      for label, digest in sorted(refs.items())))
        rows.append('</article>')
    rows.append('</main></html>')
    return ('\n'.join(rows) + '\n').encode('utf-8')


def apply(payload, target, version, *, verify=False):
    if tuple(map(int, version.split('.'))) < (0, 1, 88):
        return
    path = payload / 'licenses/index.html'
    expected = render(payload, target, version)
    if verify:
        if path.read_bytes() != expected:
            raise ValueError("第三方声明页面与随包原文不符")
    else:
        path.write_bytes(expected)
