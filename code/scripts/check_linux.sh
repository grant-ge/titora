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
titora "$note" &
pid=$!
for attempt in {1..60}; do
  kill -0 "$pid"
  if xdotool search --onlyvisible --name '^Titora$'; then
    sleep 3
    timeout 20 titora "$fixtures/commented-contract.docx" "$fixtures/quote.xlsx"
    sleep 3
    kill -0 "$pid"
    xdotool search --onlyvisible --name '^Titora$' getwindowgeometry
    exit 0
  fi
  sleep 0.5
done
echo "Titora window did not appear" >&2
exit 1
