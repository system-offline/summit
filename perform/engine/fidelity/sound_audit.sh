#!/bin/sh
# The whole sound audit in one command, with a table of what moved since the saved "before" run.
#
#   perform/engine/fidelity/sound_audit.sh [LABEL] [MUSIC_LIST.txt]
#
# LABEL       name of this run (default "after"); "before" saves the run the next ones are compared with.
# MUSIC_LIST  "style | file | start seconds | BPM" per line; files are only read.
#             Default: $AUDIT_DIR/audit-music.txt
# AUDIT_DIR   where the results go (default ~/Documents/Summit Sound/Research): audit-LABEL.json,
#             audit-LABEL.txt (every measurement), audit-LABEL-vs-before.txt (the table).
# AUDIT_WORK  scratch folder for the renders (default: a new folder under $TMPDIR).
#
# Offline only: never opens an audio device. Low priority, three renders at a time. About 5 minutes.
set -e
HERE="$(cd "$(dirname "$0")" && pwd)"
PERFORM="$(cd "$HERE/../.." && pwd)"
LABEL="${1:-after}"
AUDIT_DIR="${AUDIT_DIR:-$HOME/Documents/Summit Sound/Research}"
LIST="${2:-$AUDIT_DIR/audit-music.txt}"
WORK="${AUDIT_WORK:-$(mktemp -d "${TMPDIR:-/tmp}/summit-sound-audit.XXXXXX")}"
export PATH="$HOME/.cargo/bin:$PATH"
[ -f "$LIST" ] || { echo "no music list at $LIST (style | file | start seconds | BPM per line)"; exit 2; }
mkdir -p "$AUDIT_DIR" "$WORK"
cd "$PERFORM"
if [ -z "$FIDELITY_BIN" ]; then
  taskpolicy -c utility cargo build --profile fasttest -j 3 -p perform_engine --example fidelity --example audit_extras --example stems_gain_audit 2>&1 | grep -E "^error|Finished" || true
  FIDELITY_BIN="$PERFORM/target/fasttest/examples/fidelity"
fi
export FIDELITY_BIN
{
  taskpolicy -c utility uv run --no-project --with numpy --with scipy --with soundfile python -I "$HERE/sound_audit.py" "$WORK" all "$LIST" 2>&1 | grep -v "^Installed\|Warning\|^  [a-z]"
  "$(dirname "$FIDELITY_BIN")/stems_gain_audit" 2>/dev/null || true
} > "$AUDIT_DIR/audit-$LABEL.txt"
cp "$WORK/results-all.json" "$AUDIT_DIR/audit-$LABEL.json"
echo "every measurement: $AUDIT_DIR/audit-$LABEL.txt"
if [ "$LABEL" != before ] && [ -f "$AUDIT_DIR/audit-before.json" ]; then
  uv run --no-project --with numpy --with scipy --with soundfile python -I "$HERE/sound_audit.py" compare "$AUDIT_DIR/audit-before.json" "$AUDIT_DIR/audit-$LABEL.json" 2>&1 | grep -v "^Installed" | tee "$AUDIT_DIR/audit-$LABEL-vs-before.txt"
fi
