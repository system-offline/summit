#!/usr/bin/env python3
"""Codemod: make Summit's Swift sources English only (the user dropped Japanese, 2026-12-19).

Build-time tool; the app never runs it. Deterministic and re-runnable: a second run changes nothing.

    python3 mac/scripts/strip-japanese.py            # rewrite mac/Sources and mac/Tests in place
    python3 mac/scripts/strip-japanese.py --check    # list what would change, exit 1 if anything would

What it does, on a real Swift lexer (strings with escapes, interpolation, multi-line and raw literals,
nested block comments):
  1. Removes every `ja:` call argument and its value, whatever the value is (a literal, a ternary, a
     concatenation, a multi-line literal, `nil`, a variable), keeping comments that sit before it.
  2. Finds positional helpers declared with an `_ ja:` parameter (`T(key, en, ja)`, the per-screen
     `t(k, en, ja)`, ...), drops that parameter from the declaration and the matching argument from every
     call in scope (the file for private/fileprivate helpers, the module otherwise).
  3. Collapses all-string-literal tuples whose last element is Japanese, e.g. `("Add", "追加")` → `"Add"` and
     `("k", "Name", "名前")` → `("k", "Name")`; Strings+Web's table type becomes `[String: String]`.
  4. Writes the English-only Localization.swift and KitText.swift.
What's left (the language picker, `Localizer` reads, `lang == .ja` branches, data fields such as `name_ja`)
is a small hand edit; the build and JapaneseFreeTests point at anything missed.
"""
import os
import re
import sys

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), ".."))
DIRS = ["Sources", "Tests"]
JP = re.compile(r"[぀-ヿㇰ-ㇿ㐀-䶿一-鿿豈-﫿ｦ-ﾟ]")

# ----------------------------------------------------------------------------------------------- lexer

class Tok:
    __slots__ = ("kind", "s", "e", "text")

    def __init__(self, kind, s, e, text):
        self.kind, self.s, self.e, self.text = kind, s, e, text

    def __repr__(self):
        return f"{self.kind}:{self.text!r}"


def lex(src):
    """Tokens: ws, comment, str, ident, num, punct. Strings are whole literals (interpolation included)."""
    toks, i, n = [], 0, len(src)
    while i < n:
        c = src[i]
        if c in " \t\r\n":
            j = i
            while j < n and src[j] in " \t\r\n":
                j += 1
            toks.append(Tok("ws", i, j, src[i:j])); i = j
        elif src.startswith("//", i):
            j = src.find("\n", i)
            j = n if j < 0 else j
            toks.append(Tok("comment", i, j, src[i:j])); i = j
        elif src.startswith("/*", i):
            j, depth = i + 2, 1
            while j < n and depth:
                if src.startswith("/*", j): depth += 1; j += 2
                elif src.startswith("*/", j): depth -= 1; j += 2
                else: j += 1
            toks.append(Tok("comment", i, j, src[i:j])); i = j
        elif c == '"' or (c == "#" and re.match(r'#+"', src[i:])):
            j = scan_string(src, i)
            toks.append(Tok("str", i, j, src[i:j])); i = j
        elif c.isalpha() or c == "_" or c == "`" or c == "$" or ord(c) > 127 and c.isidentifier():
            j = i + 1
            if c == "`":
                j = src.index("`", i + 1) + 1
            else:
                while j < n and (src[j].isalnum() or src[j] == "_" or (ord(src[j]) > 127 and src[j].isidentifier())):
                    j += 1
            toks.append(Tok("ident", i, j, src[i:j])); i = j
        elif c.isdigit():
            j = i + 1
            while j < n and (src[j].isalnum() or src[j] in "._"):
                if src[j] == "." and not (j + 1 < n and src[j + 1].isdigit()):
                    break
                j += 1
            toks.append(Tok("num", i, j, src[i:j])); i = j
        else:
            toks.append(Tok("punct", i, i + 1, c)); i += 1
    return toks


def scan_string(src, i):
    """End index of the string literal starting at i (handles #raw#, \"\"\" multi-line and \\( interpolation )."""
    hashes = 0
    while src[i] == "#":
        hashes += 1; i += 1
    multi = src.startswith('"""', i)
    i += 3 if multi else 1
    close = ('"""' if multi else '"') + "#" * hashes
    esc = "\\" + "#" * hashes
    n = len(src)
    while i < n:
        if src.startswith(close, i):
            return i + len(close)
        if src.startswith(esc, i):
            k = i + len(esc)
            if k < n and src[k] == "(":
                i = skip_interp(src, k + 1)
            else:
                i = k + 1
            continue
        if not multi and src[i] == "\n" and hashes == 0:
            raise ValueError(f"unterminated string at {i}")
        i += 1
    raise ValueError("unterminated string")


def skip_interp(src, i):
    """i is just past the `(` of an interpolation; returns the index just past its matching `)`."""
    depth, n = 1, len(src)
    while i < n:
        c = src[i]
        if c == '"' or (c == "#" and re.match(r'#+"', src[i:])):
            i = scan_string(src, i); continue
        if c == "(":
            depth += 1
        elif c == ")":
            depth -= 1
            if depth == 0:
                return i + 1
        i += 1
    raise ValueError("unterminated interpolation")


OPEN, CLOSE = "([{", ")]}"


def sig(toks, k, step):
    """Index of the next significant (non-ws, non-comment) token from k in direction step, or -1."""
    while 0 <= k < len(toks):
        if toks[k].kind not in ("ws", "comment"):
            return k
        k += step
    return -1


def arg_end(toks, k):
    """Starting at token k (first token of an argument value), index of the terminating `,` / closer at depth 0."""
    depth = 0
    while k < len(toks):
        t = toks[k]
        if t.kind == "punct":
            if t.text in OPEN:
                depth += 1
            elif t.text in CLOSE:
                if depth == 0:
                    return k
                depth -= 1
            elif t.text == "," and depth == 0:
                return k
        k += 1
    raise ValueError("argument runs off the end of the file")


def matching(toks, k):
    """Index of the closer matching the opener at token k."""
    depth = 0
    for j in range(k, len(toks)):
        t = toks[j]
        if t.kind == "punct" and t.text in OPEN:
            depth += 1
        elif t.kind == "punct" and t.text in CLOSE:
            depth -= 1
            if depth == 0:
                return j
    raise ValueError("unbalanced brackets")


def args_of(toks, open_k):
    """[(first_token, terminator_token)] for each top-level argument of the bracket opened at open_k."""
    close_k = matching(toks, open_k)
    out, k = [], open_k + 1
    if sig(toks, k, 1) == close_k:
        return out, close_k
    while True:
        end = arg_end(toks, k)
        out.append((k, end))
        if end >= close_k:
            return out, close_k
        k = end + 1

# ------------------------------------------------------------------------------------------- deletions

def delete_arg(toks, args, idx):
    """A (start, end) char span that removes argument idx (its label and value) and one separating comma.
    Comments between the previous argument and this one are kept."""
    first, term = args[idx]
    a = sig(toks, first, 1)                       # first significant token of the argument
    last = sig(toks, term - 1, -1)                # last significant token of the argument
    if idx > 0:
        comma = args[idx - 1][1]                  # the `,` ending the previous argument
        between = toks[comma + 1:a]
        if any(t.kind == "comment" for t in between):
            # Keep `// note` lines: drop the comma and the argument (with the whitespace right before it).
            ws = a - 1 if toks[a - 1].kind == "ws" else a
            return [(toks[comma].s, toks[comma].e), (toks[ws].s, toks[last].e)]
        return [(toks[comma].s, toks[last].e)]
    # First argument: remove it, its comma and the whitespace after.
    if term < len(toks) and toks[term].text == ",":
        nxt = sig(toks, term + 1, 1)
        return [(toks[a].s, toks[nxt].s)]
    return [(toks[a].s, toks[last].e)]


def interps(lit):
    """(start, end) of each interpolated expression inside a string literal's text."""
    out, i = [], 0
    hashes = len(lit) - len(lit.lstrip("#"))
    esc = "\\" + "#" * hashes + "("
    while True:
        i = lit.find(esc, i)
        if i < 0:
            return out
        # Skip escaped backslashes (\\( is a literal backslash then "(").
        k, bs = i - 1, 0
        while k >= 0 and lit[k] == "\\":
            bs += 1; k -= 1
        if bs % 2:
            i += 1; continue
        start = i + len(esc)
        end = skip_interp(lit, start)
        out.append((start, end - 1))
        i = end


def recurse(src, toks, fn):
    """Edits that apply pass fn inside every string interpolation."""
    edits = []
    for t in toks:
        if t.kind != "str" or "(" not in t.text:
            continue
        for s, e in interps(t.text):
            inner = t.text[s:e]
            new = fn(inner)
            if new != inner:
                edits.append((t.s + s, t.s + e, new))
    return edits


def apply(src, edits):
    """Apply (start, end, replacement) edits; deletions are (start, end, ""). Overlapping deletions merge."""
    merged = []
    for s, e, txt in sorted(set(edits)):
        if merged and s < merged[-1][1]:
            ps, pe, ptxt = merged[-1]
            merged[-1] = (ps, max(e, pe), ptxt + txt)
        else:
            merged.append((s, e, txt))
    out, at = [], 0
    for s, e, txt in merged:
        out.append(src[at:s]); out.append(txt); at = e
    out.append(src[at:])
    return "".join(out)


def dels(spans):
    return [(s, e, "") for s, e in spans]

# --------------------------------------------------------------------------------------------- passes

def call_open(toks, k):
    """If token k is a callee name followed by `(`, the index of that `(`; else -1."""
    nk = k + 1
    if nk < len(toks) and toks[nk].kind == "punct" and toks[nk].text == "(":
        return nk
    return -1


def is_label(toks, a, name):
    b = sig(toks, a + 1, 1)
    return toks[a].kind == "ident" and toks[a].text == name and b > 0 and toks[b].text == ":" \
        and not (b + 1 < len(toks) and toks[b + 1].text == ":")


def pass_ja_labels(src):
    """Remove every `ja:` labelled argument (calls) or parameter (declarations)."""
    toks = lex(src)
    edits = recurse(src, toks, pass_ja_labels)
    for k, t in enumerate(toks):
        if t.kind != "punct" or t.text != "(":
            continue
        args, _ = args_of(toks, k)
        for idx, (first, _term) in enumerate(args):
            if is_label(toks, sig(toks, first, 1), "ja"):
                edits += dels(delete_arg(toks, args, idx))
    return apply(src, edits) if edits else src


def find_helpers(src):
    """Positional helpers declared with an `_ ja:` parameter: [(name, index, file_scoped)]."""
    toks = lex(src)
    out = []
    for k, t in enumerate(toks):
        if t.kind != "ident" or t.text != "func":
            continue
        name_k = sig(toks, k + 1, 1)
        open_k = sig(toks, name_k + 1, 1)
        if toks[name_k].kind != "ident" or toks[open_k].text != "(":
            continue
        args, _ = args_of(toks, open_k)
        for idx, (first, _term) in enumerate(args):
            a = sig(toks, first, 1)
            if toks[a].text == "_" and is_label(toks, sig(toks, a + 1, 1), "ja"):
                line_start = src.rfind("\n", 0, t.s) + 1
                out.append((toks[name_k].text, idx, "private" in src[line_start:t.s]))
    return out


def pass_positional(src, helpers):
    """Drop the `_ ja:` parameter from helper declarations and the matching argument from their calls."""
    if not helpers:
        return src
    toks = lex(src)
    edits = recurse(src, toks, lambda s: pass_positional(s, helpers))
    for k, t in enumerate(toks):
        if t.kind != "ident" or t.text not in helpers:
            continue
        prev = sig(toks, k - 1, -1)
        if prev >= 0 and toks[prev].text == ".":
            continue                              # x.t(...) is someone else's method
        open_k = call_open(toks, k)
        if open_k < 0:
            continue
        args, _ = args_of(toks, open_k)
        if prev >= 0 and toks[prev].text == "func":
            for i, (first, _term) in enumerate(args):
                a = sig(toks, first, 1)
                if toks[a].text == "_" and is_label(toks, sig(toks, a + 1, 1), "ja"):
                    edits += dels(delete_arg(toks, args, i))
        elif len(args) > helpers[t.text]:
            edits += dels(delete_arg(toks, args, helpers[t.text]))
    return apply(src, edits) if edits else src


def pass_tuples(src, any_pair=False):
    """`("en", "ja")` → `"en"`; `("k", "en", "ja")` → `("k", "en")`: all-literal tuples whose last element (only)
    is Japanese. With any_pair (the (en, ja) string table), every all-literal pair collapses to its first element,
    Japanese or not (`("BPM", "BPM")`)."""
    toks = lex(src)
    edits = recurse(src, toks, lambda x: pass_tuples(x, any_pair))
    for k, t in enumerate(toks):
        if t.kind != "punct" or t.text != "(":
            continue
        prev = sig(toks, k - 1, -1)
        if prev >= 0 and toks[prev].kind == "ident" and toks[prev].text not in ("return", "in", "case", "where"):
            continue                              # a call, not a tuple
        if prev >= 0 and toks[prev].text in (")", "]", "?", "!", ">"):
            continue                              # a call on an expression / generic
        args, close_k = args_of(toks, k)
        if len(args) < 2:
            continue
        items = [(sig(toks, first, 1), sig(toks, term - 1, -1)) for first, term in args]
        if not all(a == z and toks[a].kind == "str" for a, z in items):
            continue
        if any_pair and len(items) == 2:
            pass
        elif not JP.search(toks[items[-1][0]].text) or any(JP.search(toks[a].text) for a, _ in items[:-1]):
            continue
        if len(items) == 2:
            edits.append((t.s, toks[close_k].e, toks[items[0][0]].text))
        else:
            edits += dels(delete_arg(toks, args, len(args) - 1))
    return apply(src, edits) if edits else src

# ------------------------------------------------------------------------------------------ templates

LOCALIZATION = '''import Foundation
import SwiftUI

/// Namespace for string tables. `Strings.web` is the table carried over from the retired web UI (Strings+Web.swift).
/// Screens put their own strings in `Strings+<Screen>.swift` as computed properties:
///
///     extension Strings {
///         static var performSync: String { L("perform.sync", en: "Sync") }
///     }
///
/// Summit is English only (the user dropped Japanese on 2026-12-19; mac/scripts/strip-japanese.py did the removal).
/// The keys stay: they name each string for grep and for tests.
public enum Strings {}

/// A string from the web's table, filling `{name}` placeholders: `L("libTodo", ["n": 12])`.
/// Unknown keys come back as the key itself (visible in screenshots, easy to spot).
@MainActor
public func L(_ key: String, _ vars: [String: CustomStringConvertible] = [:]) -> String {
    fill(Strings.web[key] ?? key, vars)
}

/// An inline string (for keys the web never had): `L("perform.sync", en: "Sync")`. The key is documentation/grep-ability.
@MainActor
public func L(_ key: String, en: String, _ vars: [String: CustomStringConvertible] = [:]) -> String {
    fill(en, vars)
}

func fill(_ s: String, _ vars: [String: CustomStringConvertible]) -> String {
    guard !vars.isEmpty else { return s }
    var out = s
    for (k, v) in vars { out = out.replacingOccurrences(of: "{\\(k)}", with: v.description) }
    return out
}

public extension Text {
    /// `Text(L: "library")`: a string from the web table.
    @MainActor init(L key: String, _ vars: [String: CustomStringConvertible] = [:]) { self.init(verbatim: SummitUI.L(key, vars)) }
}
'''

KITTEXT = '''import Foundation

/// Text for SummitKit's own messages (toasts, undo names). SummitKit can't see the app's string table
/// (SummitUI's `L`), so the app installs it at launch: `KitText.localize = { L($0, en: $1, $2) }`.
/// Without it, English with `{name}` placeholders filled.
public enum KitText {
    @MainActor public static var localize: (_ key: String, _ en: String, _ vars: [String: String]) -> String = { _, en, vars in
        fill(en, vars)
    }

    public static func fill(_ s: String, _ vars: [String: String]) -> String {
        var out = s
        for (k, v) in vars { out = out.replacingOccurrences(of: "{\\(k)}", with: v) }
        return out
    }
}

/// `T("pl.created", "Created “{name}”", ["name": n])`
@MainActor func T(_ key: String, _ en: String, _ vars: [String: String] = [:]) -> String {
    KitText.localize(key, en, vars)
}
'''

TEMPLATES = {
    "Sources/SummitUI/Strings/Localization.swift": LOCALIZATION,
    "Sources/SummitKit/KitText.swift": KITTEXT,
}


def web_table(src):
    src = src.replace("/// key → (English, Japanese)", "/// key → English")
    return src.replace("static let web: [String: (String, String)]", "static let web: [String: String]")

# ------------------------------------------------------------------------------------------------ main

def swift_files():
    for d in DIRS:
        for dp, dn, fn in os.walk(os.path.join(ROOT, d)):
            dn.sort()
            for f in sorted(fn):
                if f.endswith(".swift"):
                    yield os.path.join(dp, f)


def module_of(path):
    rel = os.path.relpath(path, ROOT).split(os.sep)
    return "/".join(rel[:2])


def main():
    check = "--check" in sys.argv
    files = {p: open(p, encoding="utf-8").read() for p in swift_files()}
    # Positional helpers, by scope.
    scoped = {}                                   # file or module → {name: index}
    for p, src in files.items():
        for name, idx, private in find_helpers(src):
            scoped.setdefault(p if private else module_of(p), {})[name] = idx
    changed = []
    for p, src in files.items():
        rel = os.path.relpath(p, ROOT)
        if rel in TEMPLATES:
            new = TEMPLATES[rel]
        else:
            helpers = dict(scoped.get(module_of(p), {}))
            helpers.update(scoped.get(p, {}))
            new = pass_positional(src, helpers)
            new = pass_ja_labels(new)
            new = pass_tuples(new, any_pair=rel.endswith("Strings+Web.swift"))
            if rel.endswith("Strings+Web.swift"):
                new = web_table(new)
        if new != src:
            changed.append(rel)
            if not check:
                with open(p, "w", encoding="utf-8") as f:
                    f.write(new)
    for r in changed:
        print(("would change " if check else "changed ") + r)
    print(f"{len(changed)} file(s) {'would change' if check else 'changed'}", file=sys.stderr)
    return 1 if (check and changed) else 0


if __name__ == "__main__":
    sys.exit(main())
