#!/usr/bin/env bash
# Run in an isolated X11 session, e.g. dbus-run-session -- xvfb-run -a bash scripts/check_linux.sh
set -euo pipefail
cd "$(dirname "$0")/.."
test "$(dpkg-query -W -f='${Architecture}' titora)" = amd64
export TITORA_DATA_DIR
TITORA_DATA_DIR=$(mktemp -d)
trap 'if [[ -n "${pid:-}" ]]; then kill "$pid" 2>/dev/null || true; fi; rm -rf "$TITORA_DATA_DIR"' EXIT
fixtures="$PWD/crates/core/tests/fixtures"
note="$TITORA_DATA_DIR/Linux check.md"
printf '# Titora on Linux\n\nMarkdown check 123\n' > "$note"
titora --format-plugin preview "$note" | diff - "$note"
titora --format-plugin find "$note" 'Markdown check' | grep 'Markdown check'
titora --format-plugin preview "$fixtures/commented-contract.docx"
titora --format-plugin preview "$fixtures/quote.xlsx"
titora --format-plugin preview "$fixtures/reader.pdf"
/usr/bin/python3 - <<'PYTHON'
import io, json, subprocess
from PIL import Image, ImageDraw, ImageFont
img = Image.new('RGB', (1250, 260), 'white')
draw = ImageDraw.Draw(img)
draw.text((55, 20), '合同金额', font=ImageFont.truetype('/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc', 72, index=2), fill='black')
draw.text((55, 140), 'Invoice 128000', font=ImageFont.truetype('/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf', 65), fill='black')
buf = io.BytesIO()
img.save(buf, 'PNG')
lines = json.loads(subprocess.check_output(['titora', '--ocr-page-v1'], input=buf.getvalue(), timeout=20))
print('Installed OCR:', lines)
text = ''.join(row['text'] for row in lines).replace(' ', '')
assert '合同金额' in text and 'Invoice128000' in text
PYTHON
# Xvfb has no window manager. Advertise the same frame capabilities GPUI
# expects from a compositing X11 desktop, keeping the X connection alive.
/usr/bin/python3 - <<'PYTHON'
from Xlib import display, Xatom
d = display.Display()
root = d.screen().root
root.change_property(d.intern_atom('_NET_SUPPORTING_WM_CHECK'), Xatom.WINDOW, 32, [root.id])
root.change_property(d.intern_atom('_NET_SUPPORTED'), Xatom.ATOM, 32, [d.intern_atom('_GTK_FRAME_EXTENTS')])
d.sync()
PYTHON
titora "$note" &
pid=$!
for attempt in {1..60}; do
  kill -0 "$pid"
  if xdotool search --onlyvisible --name '^Titora$'; then
    sleep 3
    timeout 20 titora "$fixtures/reader.pdf" "$fixtures/commented-contract.docx" "$fixtures/quote.xlsx"
    sleep 3
    kill -0 "$pid"
    wid=$(xdotool search --onlyvisible --name '^Titora$' | head -1)
    xdotool getwindowgeometry "$wid"
    width=$(xdotool getwindowgeometry --shell "$wid" | sed -n 's/^WIDTH=//p')
    import -window "$wid" target/ubuntu-window.png
    xdotool mousemove --window "$wid" "$((width - 30))" 30
    sleep 0.5
    xdotool click 1
    timeout 15 tail --pid="$pid" -f /dev/null
    wait "$pid"
    unset pid
    python3 - "$TITORA_DATA_DIR/session.json" <<'PYTHON'
import json, sys
from pathlib import Path
files = {Path(t['path']).name for t in json.loads(Path(sys.argv[1]).read_text())['tabs']}
print("Window closed, persisted tabs:", files)
assert {'Linux check.md', 'reader.pdf', 'commented-contract.docx', 'quote.xlsx'} <= files
PYTHON
    exit 0
  fi
  sleep 0.5
done
echo "Titora window did not appear" >&2
exit 1
