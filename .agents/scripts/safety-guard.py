#!/usr/bin/env python3
"""Antigravity PreToolUse safety guard for Summit.

Enforces the non-negotiable data and hardware safety rules from CLAUDE.md / AGENTS.md:
- Music / iTunes library and Auto-Add folder are READ-ONLY for agents.
- rekordbox database and ~/Library/[Application Support/]Pioneer are off-limits.
- Never install over /Applications/Summit.app.
- Never write directly to ~/summit/data/summit-core.db or ~/summit/data/summit.db.
"""

import json
import os
import re
import shlex
import sys

HOME = os.path.expanduser("~")
REAL_HOME = os.path.realpath(HOME)


def emit(decision: str, reason: str = "") -> None:
    payload = {"decision": decision}
    if reason:
        payload["reason"] = reason
    sys.stdout.write(json.dumps(payload) + "\n")
    sys.exit(0)


def normalize_path(raw: str) -> str:
    if not raw:
        return ""
    p = raw.replace("$HOME", HOME).replace("${HOME}", HOME)
    p = os.path.expanduser(p)
    return os.path.normpath(p)


def is_under(path: str, prefix: str) -> bool:
    norm_p = normalize_path(path)
    norm_pre = normalize_path(prefix)
    return norm_p == norm_pre or norm_p.startswith(norm_pre + os.sep)


def check_write_path(raw_path: str) -> None:
    p = normalize_path(raw_path)
    if not p:
        return

    music_root = os.path.join(HOME, "Music")
    if is_under(p, music_root):
        emit(
            "deny",
            "Blocked by Summit safety guard: Music/iTunes files and Apple Music Auto-Add are READ-ONLY for agents.",
        )

    for pioneer_dir in (
        os.path.join(HOME, "Library", "Pioneer"),
        os.path.join(HOME, "Library", "Application Support", "Pioneer"),
    ):
        if is_under(p, pioneer_dir):
            emit(
                "deny",
                "Blocked by Summit safety guard: rekordbox/Pioneer directories are off-limits (export-only).",
            )

    if is_under(p, "/Applications/Summit.app"):
        emit(
            "deny",
            "Blocked by Summit safety guard: never write or install over /Applications/Summit.app.",
        )

    live_db_prefixes = (
        os.path.join(HOME, "summit", "data", "summit-core.db"),
        os.path.join(HOME, "summit", "data", "summit.db"),
    )
    for db_prefix in live_db_prefixes:
        if p == db_prefix or p.startswith(db_prefix + "-"):
            emit(
                "deny",
                "Blocked by Summit safety guard: never write directly to the live Summit database; use a scratch copy via SUMMIT_CORE_DB.",
            )


def expand_cmd(cmd: str) -> str:
    out = cmd.replace("${HOME}", HOME).replace("$HOME", HOME)
    out = re.sub(r"(^|[\s\"'=:(\[,])~(?=/|\s|$|[\"'])", rf"\1{HOME}", out)
    return out


def is_pure_code_search(cmd: str) -> bool:
    stripped = cmd.strip()
    return bool(re.match(r"^(rg|grep|git\s+(grep|log|diff|show|status))\b", stripped))


def check_command(raw_cmd: str) -> None:
    if not raw_cmd:
        return
    cmd = expand_cmd(raw_cmd)

    # Allow pure repo search/history commands that may mention protected path names as patterns.
    if is_pure_code_search(cmd):
        return

    # 1. Pioneer / rekordbox database paths (read or write forbidden; MidiMappings in rekordbox.app allowed).
    pioneer_patterns = (
        re.escape(os.path.join(HOME, "Library", "Pioneer")),
        re.escape(os.path.join(HOME, "Library", "Application Support", "Pioneer")),
        r"Library/(Application Support/)?Pioneer",
    )
    for pat in pioneer_patterns:
        if re.search(pat, cmd):
            emit(
                "deny",
                "Blocked by Summit safety guard: accessing ~/Library/[Application Support/]Pioneer is forbidden (rekordbox is export-only).",
            )
    if re.search(r"\bmaster\.db\b", cmd) and re.search(r"(Pioneer|rekordbox)", cmd, re.I):
        emit(
            "deny",
            "Blocked by Summit safety guard: opening rekordbox master.db is forbidden.",
        )

    # 2. Music / iTunes files: allow read-only inspection (e.g. ls in .bin/train), block mutations.
    music_markers = (
        re.escape(os.path.join(HOME, "Music")) + r"(/|\b)",
        r"Media\.localized",
        r"Music Library\.musiclibrary",
        r"iTunes Library\.xml",
        r"Automatically Add to Music",
    )
    touches_music = any(re.search(pat, cmd) for pat in music_markers)
    if touches_music:
        mutating_music_cmd = re.search(
            r"(^|[;&|]\s*|\s)(rm|mv|chmod|chown|touch|truncate|dd|tee|ln|unlink|ditto|rsync|ffmpeg)\b"
            r"|sed\s+-i|perl\s+-i|mutagen|>>?\s*[^\s]*(Music|Media\.localized|iTunes|Automatically Add)"
            r"|\bfind\b[^\n]*(-delete|-exec\s+(rm|mv|chmod|chown))",
            cmd,
        )
        # Also block cp/ditto/rsync whose destination is inside ~/Music
        cp_into_music = False
        if re.search(r"(^|[;&|]\s*)cp\b", cmd):
            try:
                tokens = shlex.split(cmd)
            except ValueError:
                tokens = cmd.split()
            if tokens and any(is_under(tok, os.path.join(HOME, "Music")) for tok in tokens[-1:]):
                cp_into_music = True
        if mutating_music_cmd or cp_into_music:
            emit(
                "deny",
                "Blocked by Summit safety guard: Music/iTunes files and Apple Music Auto-Add are READ-ONLY for agents.",
            )

    # 3. Never overwrite /Applications/Summit.app.
    if "/Applications/Summit.app" in cmd:
        mutating_app = re.search(
            r"(^|[;&|]\s*|\s)(rm|mv|cp|ditto|rsync|install|ln|chmod|chown|codesign|touch|tee)\b|>>?",
            cmd,
        )
        if mutating_app:
            emit(
                "deny",
                "Blocked by Summit safety guard: never install over or modify /Applications/Summit.app.",
            )

    # 4. Never write directly to ~/summit/data/summit-core.db or summit.db.
    live_dbs = (
        os.path.join(HOME, "summit", "data", "summit-core.db"),
        os.path.join(HOME, "summit", "data", "summit.db"),
    )
    touches_live_db = any(db in cmd for db in live_dbs)
    if touches_live_db:
        # Allow read-only copy FROM the live DB to a scratch path (last arg is not the live DB).
        is_safe_copy = False
        if re.match(r"^\s*(cp|ls|stat|file|wc|du)\b", cmd) and not re.search(r"[;&|<>]", cmd):
            try:
                tokens = shlex.split(cmd)
            except ValueError:
                tokens = cmd.split()
            if tokens and tokens[0] in ("ls", "stat", "file", "wc", "du"):
                is_safe_copy = True
            elif tokens and tokens[0] == "cp" and len(tokens) >= 3:
                dest = normalize_path(tokens[-1])
                if not any(dest == db or dest.startswith(db + "-") for db in live_dbs):
                    is_safe_copy = True
        if not is_safe_copy:
            emit(
                "deny",
                "Blocked by Summit safety guard: never write or point tests directly at ~/summit/data/summit-core.db or summit.db (copy to a scratch path first and pass SUMMIT_CORE_DB).",
            )


def main() -> None:
    try:
        data = json.load(sys.stdin)
    except Exception:
        emit("allow")

    tool_call = data.get("toolCall") or {}
    name = tool_call.get("name", "")
    args = tool_call.get("args") or {}

    if name in ("write_file", "edit_file"):
        check_write_path(args.get("Path", ""))
    elif name == "run_command":
        check_command(args.get("CommandLine", ""))

    emit("allow")


if __name__ == "__main__":
    main()
