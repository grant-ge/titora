"""Isolated Poppler worker. Never run PDF actions. Only write a staged copy."""
from pathlib import Path
import json
import resource
import sys

resource.setrlimit(resource.RLIMIT_AS, (1536 << 20, 1536 << 20))
import gi
gi.require_version('Poppler', '0.18')
from gi.repository import Poppler as P


def require(ok):
    if not ok:
        raise ValueError('Unsupported form')


def render(doc, page, edge):
    import cairo
    gi.require_foreign("cairo")
    pg = doc.get_page(page - 1)
    w, h = pg.get_size()
    scale = edge / max(w, h)
    surface = cairo.ImageSurface(cairo.FORMAT_RGB24, max(1, round(w * scale)), max(1, round(h * scale)))
    ctx = cairo.Context(surface)
    ctx.set_source_rgb(1, 1, 1)
    ctx.paint()
    ctx.scale(scale, scale)
    pg.render(ctx)
    surface.write_to_png(sys.stdout.buffer)


def scan(doc, path):
    # Poppler GLib does not expose required flags, export values or XFA.
    # Check those independently before accepting the Poppler field mapping.
    from pypdf import PdfReader
    pdf = PdfReader(path)
    require(not pdf.is_encrypted and not doc.has_javascript() and not doc.get_n_signatures())
    root = pdf.root_object
    form = root['/AcroForm']
    require(not any(k in root for k in ('/Perms', '/AA', '/OpenAction')))
    require(not any(k in form for k in ('/XFA', '/CO', '/SigFlags')))
    require('/Names' not in root or '/JavaScript' not in root['/Names'])
    require(doc.get_n_pages() == len(pdf.pages) <= 500)
    result = []
    for i, page in enumerate(pdf.pages):
        require('/AA' not in page)
        widgets = [a.get_object() for a in (page.annotations or [])
                   if a.get_object().get('/Subtype') == '/Widget']
        pg = doc.get_page(i)
        fields = sorted((m.field for m in pg.get_form_field_mapping()), key=lambda f: f.get_id())
        for widget, f in zip(widgets, fields, strict=True):
            obj = widget
            flags = None
            names = []
            for _ in range(32):
                require('/AA' not in obj and '/A' not in obj)
                if flags is None and '/Ff' in obj:
                    flags = int(obj['/Ff'])
                if '/T' in obj:
                    names.append(str(obj['/T']))
                if '/Parent' not in obj:
                    break
                obj = obj['/Parent']
            else:
                raise ValueError('Invalid field tree')
            flags = flags or 0
            name = f.get_name()
            require(name and len(name) <= 256 and name == '.'.join(reversed(names)))
            option = ''
            if f.get_field_type() == P.FormFieldType.TEXT:
                require(f.text_get_text_type() == P.FormTextType.NORMAL and not f.text_is_password()
                        and not f.text_is_rich_text() and not flags & ((1 << 20) | (3 << 24)))
                kind = 'text'
                value = f.text_get_text() or ''
            else:
                require(f.get_field_type() == P.FormFieldType.BUTTON)
                kind = {P.FormButtonType.CHECK: 'check', P.FormButtonType.RADIO: 'radio'}[f.button_get_button_type()]
                options = [str(k)[1:] for k in widget['/AP']['/N'] if k != '/Off']
                require(len(options) == 1 and len(options[0]) <= 256)
                option = options[0]
                value = '1' if f.button_get_state() else '0'
            require(len(value.encode()) <= 4096 and len(result) < 64)
            result.append((f, dict(page=i+1, name=name, kind=kind, option=option, value=value,
                                   locked=f.is_read_only() or bool(flags & 1), required=bool(flags & 2))))
    require(result)
    return result


def main():
    path = Path(sys.argv[1])
    doc = P.Document.new_from_file(path.as_uri(), None)
    if sys.argv[2] == 'render':
        render(doc, int(sys.argv[3]), int(sys.argv[4]))
        return
    sys.path.insert(0, sys.argv[3])
    fields = scan(doc, path)
    if sys.argv[2] == 'scan':
        json.dump([info for _, info in fields], sys.stdout, ensure_ascii=False)
        return
    updates = json.load(sys.stdin)
    for (f, info), value in zip(fields, updates, strict=True):
        if value == info['value']:
            continue
        require(not info['locked'])
        if info['kind'] == 'text':
            require(f.text_get_max_len() <= 0 or len(value) <= f.text_get_max_len())
            f.text_set_text(value)
        elif info['kind'] != 'radio' or value == '1':
            f.button_set_state(value == '1')
    require(doc.save(Path(sys.argv[4]).as_uri()))


main()
