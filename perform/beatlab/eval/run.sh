#!/bin/sh
# One command: leaderboard (RESULTS.md) + plots (plots/). Arguments go to beateval.py (see its docstring).
cd "$(dirname "$0")" || exit 1
[ -d cache/synth/truth ] || .venv/bin/python synth.py
exec .venv/bin/python beateval.py "$@"
