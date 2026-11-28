"""MusicBrainz lookups (no key; a contact address in data/keys.json goes in each request, as MusicBrainz asks), and the
version finder: for a remix, edit, mashup or live take, the original song and the other versions of it.

A track is found by the ISRC in its file when there is one, else by title and artist. Either way the match must agree on
title and artist (and, for a remix, on who remixed it), so a pool edit tagged with the original's ISRC isn't taken for a
different recording. Originals come from MusicBrainz's "remix of" links, then the shared work, then a search.

MusicBrainz often answers "busy" (503). That is retried, and if it persists the track is left for the next run: a busy
server is never stored as "not found". Audio files are only read.
"""

import difflib
import json
import re
import time
import unicodedata
import urllib.error
import urllib.parse
import urllib.request
from collections import defaultdict

from . import db

API = "https://musicbrainz.org/ws/2"
GAP = 1.1  # seconds between requests: one a second is the limit
TRIES = 8
SEARCH_LIMIT = 100
OTHERS = 30  # other versions kept per track
SOURCE = "musicbrainz"


class Busy(Exception):
    """MusicBrainz (or the network) kept failing: try again later."""


# ---------------------------------------------------------------- HTTP

_last = 0.0


def user_agent(contact: str) -> str:
    return f"Summit/0.1 ( {contact} )"


def valid_contact(s: str) -> bool:
    return bool(re.fullmatch(r"[^@\s()]+@[^@\s()]+\.[^@\s()]+|https?://[^\s()]+", s or ""))


def _reset(headers) -> float:
    """Seconds until MusicBrainz takes requests again, from a busy reply (30 if it doesn't say)."""
    try:
        if headers.get("Retry-After"):
            return min(30.0, max(1.0, float(headers["Retry-After"])))
        return min(30.0, max(1.0, float(headers["X-RateLimit-Reset"]) - time.time() + 0.5))
    except (TypeError, ValueError, KeyError):
        return 30.0


def call(contact: str, path: str, **params) -> dict | None:
    """One request, paced. None if MusicBrainz doesn't have it; Busy if it keeps failing."""
    global _last
    url = f"{API}/{path}?{urllib.parse.urlencode({'fmt': 'json', **params})}"
    for k in range(TRIES):
        wait = min(30, 2 ** (k + 1))
        d = _last + GAP - time.monotonic()
        if d > 0:
            time.sleep(d)
        _last = time.monotonic()
        try:
            req = urllib.request.Request(url, headers={"User-Agent": user_agent(contact), "Accept": "application/json"})
            with urllib.request.urlopen(req, timeout=30) as r:
                return json.loads(r.read())
        except urllib.error.HTTPError as e:
            if e.code in (400, 404):  # 400: a malformed ISRC or id
                return None
            if e.code not in (429, 500, 502, 503, 504):
                raise
            wait = min(wait, _reset(e.headers))
        except (urllib.error.URLError, TimeoutError, ConnectionError, ValueError):
            pass
        time.sleep(wait)
    raise Busy(path.split("/")[0])


# ---------------------------------------------------------------- names

_VERSION = re.compile(r"\b(remix(?:ed)?|rmx|mix|edit|bootleg|flip|vip|rework|refix|re-?edit|transition|mash-?\s?(?:up|boot)|remode|"
                      r"dub|version|live|instrumental|acap+ella|karaoke|cover|demo|extended|reprise|medley|unplugged|acoustic|"
                      r"megamix|sped up|slowed|clean|dirty|quick hit|short)\b", re.I)
# Words that say how a version was cut, not who made it.
_CUT = {"remix", "remixed", "rmx", "mix", "edit", "bootleg", "flip", "vip", "rework", "refix", "re-edit", "reedit", "transition", "mashup", "mash-up",
        "remode", "dub", "version", "live", "instrumental", "acapella", "acappella", "extended", "radio", "club", "clean", "dirty",
        "original", "short", "quick", "hit", "intro", "outro", "the", "a", "and", "x", "vs", "feat", "ft", "explicit", "hard", "main",
        "vocal", "hype", "wordplay", "throwback", "unofficial", "official", "mash", "up", "boot", "mixed", "of", "by"}
_SPLIT_ARTISTS = re.compile(r"\s*(?:,|;|/|&|\+|\b(?:feat|ft|featuring|vs|with|and|x)\b\.?)\s*", re.I)
_SPLIT_MASH = re.compile(r"\s+(?:x|vs\.?)\s+", re.I)
_FEAT = re.compile(r"\s*[\(\[]?\b(?:feat|ft|featuring)\b\.?\s+[^\)\]]*[\)\]]?", re.I)


def norm(s: str | None) -> str:
    """Comparable text: no accents, case, punctuation; '&' as 'and'. Keeps non-Latin letters."""
    s = unicodedata.normalize("NFKD", (s or "").replace("&", " and ").replace("’", "'"))
    s = "".join(c for c in s if not unicodedata.combining(c)).lower()
    return re.sub(r"[^\w]+", "", s.replace("_", ""))


def base(title: str) -> str:
    """A title without brackets, featured artists and ' - version' tails."""
    t = _FEAT.sub("", title or "")
    t = re.sub(r"\s*[\(\[][^\)\]]*[\)\]]", "", t)
    if " - " in t:
        head, tail = t.split(" - ", 1)
        if _VERSION.search(tail):
            t = head
    return t.strip()


def artists_of(artist: str) -> list[str]:
    """Every credited name, the whole field first ("Above & Beyond" is one act)."""
    whole = re.split(r"\s+(?:feat|ft|featuring)\b\.?\s+|\s+vs\.?\s+", artist or "", flags=re.I)[0].strip()
    first = re.split(r",\s*| x | X ", whole)[0].strip()
    out = [whole, first] + [p.strip() for p in _SPLIT_ARTISTS.split(artist or "")]
    return [a for a in dict.fromkeys(out) if a]


def credit_words(credit: str | None) -> set[str]:
    """Who made a version: 'Moto Blanco Radio Remix' → {moto, blanco}."""
    words = re.findall(r"[^\W_]+", unicodedata.normalize("NFKC", credit or "").lower().replace("’", "'"))
    return {norm(w) for w in words if w not in _CUT and not w.isdigit() and len(norm(w)) > 1}


def parse(artist: str, title: str) -> dict:
    """What to look for: {artists, title, credit, kind, parts}. kind: original | remix | edit / bootleg | mashup | live;
    parts are a mashup's songs. Pool versions (Clean Extended…) are the original song."""
    from .known import clean, edits_of

    main, bare, credit = clean(artist, title)
    kinds = edits_of(title)
    kind = next((k for k in kinds if k != "extended"), "original")
    names = artists_of(artist)
    stripped = _FEAT.sub("", title or "")
    head = re.sub(r"\s*[\(\[][^\)\]]*[\)\]]", "", stripped)
    # "salute – pinkpantheress - Just For Me (salute Edit)": the remixer is the artist and the title names the act.
    if " - " in head and kind != "original":
        left, right = (x.strip() for x in head.split(" - ", 1))
        if not _VERSION.search(right) and credit and credit_words(artist) & credit_words(credit):
            names, bare = artists_of(left) + names, right
    title_ = base(bare) or bare
    parts = [p for p in _SPLIT_MASH.split(title_) if p] if kind in ("mashup", "edit / bootleg") else [title_]
    return {"artists": names, "title": title_, "credit": credit, "kind": kind, "parts": parts if len(parts) > 1 else [],
            "main": main}


# ---------------------------------------------------------------- matching


def _credits(rec: dict) -> list[str]:
    out = []
    for c in rec.get("artist-credit") or []:
        if isinstance(c, dict):
            a = c.get("artist") or {}
            out += [c.get("name"), a.get("name")] + [x.get("name") for x in a.get("aliases") or []]
    return [x for x in out if x]


def credit_name(rec: dict) -> str:
    return "".join((c.get("name") or "") + (c.get("joinphrase") or "") for c in rec.get("artist-credit") or [] if isinstance(c, dict))


def same_artist(names: list[str], rec: dict) -> bool:
    want, got = {norm(n) for n in names} - {""}, {norm(n) for n in _credits(rec)} - {""}
    whole = norm(credit_name(rec))
    return bool(want & got) or any(w == whole for w in want)


def same_title(a: str, b: str) -> bool:
    x, y = norm(base(a)), norm(base(b))
    return bool(x) and (x == y or (min(len(x), len(y)) >= 6 and difflib.SequenceMatcher(None, x, y).ratio() >= 0.92))


def _extra(rec: dict) -> str:
    """The version part of a recording's name: bracketed text, ' - ' tails and its disambiguation."""
    t = _FEAT.sub("", rec.get("title") or "")
    parts = re.findall(r"[\(\[]([^\)\]]*)[\)\]]", t)
    bare = re.sub(r"\s*[\(\[][^\)\]]*[\)\]]", "", t)
    if " - " in bare:
        parts.append(bare.split(" - ", 1)[1])
    return " | ".join(parts + [rec.get("disambiguation") or ""])


_PLAIN = re.compile(r"\b(album|single|original|explicit|clean|main|radio|extended|remaster(?:ed)?)\b(?:\s+(?:mix|version|edit))?|\b(?:19|20)\d\d\b", re.I)


def is_version(rec: dict) -> bool:
    """A remix, live take, cover, DJ-mix segment… rather than the song itself (its radio or extended cut counts as it)."""
    return bool(_VERSION.search(_PLAIN.sub(" ", _extra(rec))))


def is_credit(rec: dict, credit: str | None) -> bool:
    """Whether a recording is the version `credit` names: the same remixer, by name."""
    want = credit_words(credit)
    extra = {norm(w) for w in re.findall(r"[^\W_]+", _extra(rec).lower())}
    return bool(want) and want <= extra and bool(_VERSION.search(_extra(rec)))


def _rank(rec: dict, duration: float | None) -> tuple:
    ms = rec.get("length")
    off = abs(ms / 1000 - duration) if ms and duration else 60
    date = rec.get("first-release-date") or "9999"
    djmix = "dj" in (rec.get("disambiguation") or "").lower()
    return (djmix, off > 8, bool(_extra(rec).strip(" |")), -len(rec.get("releases") or []), date)


def _quote(s: str) -> str:
    return re.sub(r'(["\\])', r"\\\1", s)


def find(contact: str, title: str, names: list[str], extra: str = "") -> tuple[list[dict], int]:
    """Recordings of `title` (any version) by any of `names`, and how many MusicBrainz has in all. One request."""
    who = " OR ".join(f'artist:"{_quote(n)}"' for n in names[:4])
    if not (title and who):
        return [], 0
    r = call(contact, "recording", query=f'recording:"{_quote(title)}" AND ({who}){extra}', limit=SEARCH_LIMIT) or {}
    return [x for x in r.get("recordings", []) if same_title(title, x.get("title")) and same_artist(names, x)], r.get("count", 0)


def pick(recs: list[dict], test, duration: float | None = None) -> dict | None:
    hits = [x for x in recs if test(x)]
    return min(hits, key=lambda x: _rank(x, duration)) if hits else None


def earliest(recs: list[dict]) -> str | None:
    """When a song first came out: the earliest date among its recordings that aren't other versions."""
    return min((x["first-release-date"] for x in recs if x.get("first-release-date") and not is_version(x)), default=None)


# ---------------------------------------------------------------- lookups

_INC = "artist-credits+artist-rels+recording-rels+work-rels+genres+releases+release-groups+isrcs"


def _cached(con, kind: str, id_: str, fetch):
    row = con.execute("SELECT data FROM mb_cache WHERE kind=? AND id=?", (kind, id_)).fetchone()
    if row:
        return json.loads(row[0])
    data = fetch()
    con.execute("INSERT OR REPLACE INTO mb_cache VALUES (?,?,?,?)", (kind, id_, json.dumps(data), db.now()))
    con.commit()
    return data


def _genres(d: dict) -> list[list]:
    return sorted(([g["name"], g.get("count", 1)] for g in d.get("genres") or [] if g.get("count", 1) > 0), key=lambda g: -g[1])[:8]


def brief(rec: dict) -> dict:
    return {"id": rec["id"], "title": rec.get("title"), "artist": credit_name(rec), "first": rec.get("first-release-date") or None,
            "length": rec.get("length"), "note": rec.get("disambiguation") or None}


def details(contact: str, con, rid: str) -> dict | None:
    """A recording with its genres (its own, its releases', its artists'), credits, works and linked recordings."""
    def get():
        d = call(contact, f"recording/{rid}", inc=_INC)
        if not d:
            return None
        rg = {}
        for rel in d.get("releases") or []:
            g = rel.get("release-group") or {}
            if g.get("id") and "Compilation" not in (g.get("secondary-types") or []):
                rg[g["id"]] = {"type": g.get("primary-type"), "genres": _genres(g)}
        people, linked, works = [], [], []
        for x in d.get("relations") or []:
            attrs = list(x.get("attributes") or [])
            if x.get("artist"):
                people.append({"type": x["type"], "attrs": attrs, "id": x["artist"]["id"], "name": x["artist"].get("name")})
            elif x.get("recording"):
                linked.append({"type": x["type"], "dir": x.get("direction"), "id": x["recording"]["id"], "title": x["recording"].get("title")})
            elif x.get("work"):
                works.append({"id": x["work"]["id"], "title": x["work"].get("title"), "attrs": attrs})
        arts = [{"id": c["artist"]["id"], "name": c.get("name"), "type": c["artist"].get("type"), "genres": _genres(c["artist"])}
                for c in d.get("artist-credit") or [] if isinstance(c, dict) and c.get("artist")]
        return brief(d) | {"isrcs": d.get("isrcs") or [], "genres": _genres(d), "groups": [g for g in rg.values() if g["genres"]][:6],
                           "artists": arts, "people": people[:40], "linked": linked[:40], "works": works[:4]}
    return _cached(con, "recording", rid, get)


def gender(contact: str, con, aid: str) -> str | None:
    return _cached(con, "artist", aid, lambda: {"gender": (call(contact, f"artist/{aid}") or {}).get("gender")})["gender"]


def work_versions(contact: str, con, wid: str) -> list[dict]:
    """Recordings of a work (its first 100): the song, its remixes, live takes and covers."""
    return _cached(con, "work", wid, lambda: [
        brief(r) | {"names": sorted(set(_credits(r))), "version": is_version(r)}
        for r in (call(contact, "recording", work=wid, limit=100, inc="artist-credits") or {}).get("recordings", [])])


def original_of(contact: str, con, p: dict, rec: dict | None, recs: list[dict]) -> tuple[dict | None, str | None]:
    """The song a version was made from, and how it was found: 'link' (MusicBrainz says so), 'work' or 'search'."""
    if rec:
        for x in rec.get("linked", []):
            if x["type"] in ("remix", "edit", "mashes up") and x["dir"] == "forward" and same_title(p["title"], x["title"] or ""):
                d = details(contact, con, x["id"])
                if d:
                    return d, "link"
        for w in rec.get("works", []):
            vs = [v for v in work_versions(contact, con, w["id"]) if not v["version"] and {norm(n) for n in v["names"]} & {norm(a) for a in p["artists"]}]
            if vs:
                best = min(vs, key=lambda v: ("dj" in (v["note"] or "").lower(), v["first"] or "9999"))
                d = details(contact, con, best["id"])
                if d:
                    return d, "work"
    hit = pick(recs, lambda r: not is_version(r))
    return (details(contact, con, hit["id"]), "search") if hit else (None, None)


def lookup(contact: str, con, artist: str, title: str, duration: float | None = None, isrc: str | None = None) -> dict:
    """→ {match, how, query, version, recording, original, …}. match: exact (this recording), remix (this version),
    original (only the song it was made from), None. Raises Busy rather than guessing."""
    p = parse(artist, title)
    version = p["kind"] != "original"
    out = {"match": None, "how": None, "query": [p["artists"][0] if p["artists"] else "", p["title"], p["credit"]],
           "isrc": isrc or None, "kind": p["kind"], "first": None, "recording": None, "original": None, "others": []}
    fits = (lambda r: is_credit(r, p["credit"]) or (p["kind"] == "live" and re.search(r"\blive\b", _extra(r), re.I) is not None)) if version else (lambda r: not is_version(r))
    rec = None
    if isrc:
        r = call(contact, f"isrc/{urllib.parse.quote(isrc)}", inc="artist-credits")
        hits = [x for x in (r or {}).get("recordings", []) if same_title(p["title"], x.get("title")) and same_artist(p["artists"], x)]
        good = [x for x in hits if fits(x)] if version else hits  # a remix tagged with the original's ISRC isn't the remix
        if good:
            rec, out["how"] = min(good, key=lambda x: _rank(x, duration)), "isrc"
    recs = []
    if not p["parts"] and (version or not rec):  # one search serves the version and its original
        recs, count = find(contact, p["title"], p["artists"])
        if not rec:
            rec = pick(recs, fits, duration)
            if not rec and version and count > SEARCH_LIMIT and credit_words(p["credit"]):
                more, _ = find(contact, p["title"], p["artists"], " AND recording:(" + " AND ".join(f'"{_quote(w)}"' for w in sorted(credit_words(p["credit"]))) + ")")
                rec = pick(more, fits, duration)
            out["how"] = "search" if rec else None
    out["first"] = earliest(recs)
    if rec:
        out["recording"] = details(contact, con, rec["id"])
        out["match"] = "remix" if version else "exact" if out["recording"] else None
        out["match"] = out["match"] if out["recording"] else None
    if version:
        if p["parts"]:  # a mashup's songs, each by whichever of the credited acts recorded it
            songs = []
            for part in p["parts"][:3]:
                hit = pick(find(contact, part, p["artists"])[0], lambda r: not is_version(r))
                if hit:
                    songs.append(brief(hit))
            out["songs"], out["original"], how = songs, (details(contact, con, songs[0]["id"]) if songs else None), "search"
        else:
            out["original"], how = original_of(contact, con, p, out["recording"], recs)
        if out["original"]:
            out["original_how"] = how
            out["match"] = out["match"] or "original"
        src = out["original"] or out["recording"]
        for w in (src or {}).get("works", [])[:1]:
            names = {norm(a) for a in p["artists"]}
            seen = {x["id"] for x in (out["recording"], out["original"]) if x}
            vs = [v for v in work_versions(contact, con, w["id"]) if v["id"] not in seen and names & {norm(n) for n in v["names"]}
                  and "dj" not in (v["note"] or "").lower()]
            uniq = {}
            for v in sorted(vs, key=lambda v: (not v["version"], v["first"] or "9999")):
                uniq.setdefault(norm(v["title"]) + "|" + norm(v["note"]), v)
            out["others"] = [{k: v[k] for k in ("id", "title", "artist", "first", "length", "version")} for v in uniq.values()][:OTHERS]
    # Singers' genders, for Vocals.
    for x in ((out["recording"] if out["match"] != "original" else None) or {}).get("people", []):
        if x["type"] == "vocal" and "gender" not in x:
            x["gender"] = gender(contact, con, x["id"])
    return out


# ---------------------------------------------------------------- what it says about tags

# MusicBrainz genre names that aren't Discogs styles or taxonomy genres (known._genre_name_map covers those).
GENRE_EXTRA = {"edm": None, "electronic": None, "dance": None, "club": None, "big room house": "Big Room / Mainstage",
               "big room": "Big Room / Mainstage", "melodic house": "Melodic House & Techno", "melodic techno": "Melodic House & Techno",
               "future bass": "Future Bass", "future house": "Future House", "bass house": "Bass House", "slap house": "Bass House",
               "brazilian bass": "Bass House", "trap edm": "EDM Trap", "edm trap": "EDM Trap", "afro house": "Afro House",
               "drum and bass": "Drum & Bass", "liquid funk": "Drum & Bass", "jump up": "Drum & Bass", "neurofunk": "Drum & Bass",
               "brostep": "Dubstep", "melodic dubstep": "Dubstep", "2-step": "UK Garage", "future garage": "UK Garage",
               "uk funky": "UK Garage", "french house": "Nu Disco / Disco", "nu disco": "Nu Disco / Disco", "funky house": "House",
               "minimal techno": "Minimal / Deep Techno", "dub techno": "Minimal / Deep Techno", "hip hop": "@Hip Hop & R&B",
               "r&b": "R&B / Soul", "contemporary r&b": "R&B / Soul", "alternative r&b": "R&B / Soul", "pop rap": "Hip Hop",
               "electropop": "Synth-pop", "synthpop": "Synth-pop", "new wave": "Synth-pop", "art pop": "Indie Pop",
               "rock": "@Rock", "moombahton": "Latin / Reggaeton", "reggaeton": "Latin / Reggaeton", "k-pop": "K-pop",
               "psytrance": "Trance", "uplifting trance": "Trance", "progressive trance": "Trance", "downtempo": "Downtempo / Ambient",
               "trip hop": "Downtempo / Ambient", "hardcore punk": "Punk / Hard Rock", "electro": None, "pop": "Pop"}
ARTIST_WEIGHT = 0.25  # an artist's genres nudge; they never count as a source agreeing (decide needs 0.3)


def genre_evidence(data: dict | None, names: dict) -> dict:
    """{genre: weight}: the recording's genres, else its releases', else (barely) its artists'."""
    from .known import ORIGINAL_WEIGHT, _expand, _norm

    if not data or data.get("rejected") or not data.get("match"):
        return {}
    rec = data.get("recording") or data.get("original")
    if not rec:
        return {}
    vocab = names | GENRE_EXTRA

    def tally(pairs):
        ev = defaultdict(float)
        for name, n in pairs:
            for g, x in _expand(vocab.get(name.lower()), n).items():
                ev[g] += x
        return _norm(ev)

    ev = defaultdict(float)
    groups = sorted(rec["groups"], key=lambda g: g["type"] not in ("Single", "EP"))
    released = [p for x in groups[:2] for p in x["genres"]]
    for g, w in tally(rec["genres"]).items():
        ev[g] += w
    for g, w in tally(released).items():
        ev[g] += 0.6 * w
    votes = sum(n for _, n in rec["genres"] + released)  # one person's vote can back another source, never decide alone
    ev = {g: w * votes / (votes + 1) for g, w in _norm(ev).items()}
    if not ev and data["match"] == "exact":  # not for a remix: its credited artist is the original's
        ev = {g: w * ARTIST_WEIGHT for g, w in tally([p for a in rec["artists"][:1] for p in a["genres"]]).items()}
    return {g: w * ORIGINAL_WEIGHT for g, w in ev.items()} if data["match"] == "original" else dict(ev)


def year(data: dict | None, remix: bool) -> int | None:
    """First release year. A remix needs its own recording; everything else may use the original's date."""
    if not data or data.get("rejected") or not data.get("match"):
        return None
    recs = [data.get("recording")] + ([] if remix else [data.get("original")])
    dates = [r.get("first") for r in recs if r] + ([] if remix else [data.get("first")])
    ys = [int(m[0]) for d in dates if (m := re.match(r"(?:19[2-9]\d|20[0-4]\d)", d or ""))]
    return min(ys) if ys else None


_LEAD = {"piano": "piano", "electric piano": "piano", "rhodes piano": "piano", "grand piano": "piano", "strings": "strings", "violin": "strings",
         "cello": "strings", "viola": "strings", "guitar": "guitar", "electric guitar": "guitar", "acoustic guitar": "guitar",
         "saxophone": "brass / sax", "alto saxophone": "brass / sax", "tenor saxophone": "brass / sax", "trumpet": "brass / sax",
         "trombone": "brass / sax", "brass": "brass / sax", "horn": "brass / sax", "organ": "organ", "hammond organ": "organ"}


def credits(data: dict | None) -> tuple[set[str], dict[str, float]]:
    """(Vocals stated by the credits, {Lead sound: weight}). Only this very recording's credits count: an original's
    singer may be gone from its remix, and an instrument played isn't necessarily the lead (so Lead is never confirmed)."""
    if not data or data.get("rejected") or data.get("match") not in ("exact", "remix") or not data.get("recording"):
        return set(), {}
    vocals, lead = set(), {}
    rec = data["recording"]
    for x in rec["people"]:
        attrs = " ".join(x["attrs"]).lower()
        if x["type"] == "vocal" and "background" not in attrs:
            if "choir" in attrs:
                vocals.add("choir / group")
            elif "spoken" in attrs:
                vocals.add("spoken word")
            elif "rap" in re.findall(r"\w+", attrs):
                vocals.add("rap")
            elif x.get("gender") in ("Male", "Female"):
                vocals.add(x["gender"].lower() + " vocal")
        elif x["type"] == "instrument":
            for a in x["attrs"]:
                if a.lower() in _LEAD:
                    lead[_LEAD[a.lower()]] = 0.4
    if not vocals and any("instrumental" in w["attrs"] for w in rec["works"]):
        vocals.add("instrumental")
    return (vocals if len(vocals) <= 2 else set()), lead


# ---------------------------------------------------------------- fetch


def read_isrc(path: str) -> str:
    """The ISRC in a file's tags, '' if none. Read only."""
    import mutagen

    try:
        f = mutagen.File(path)
        for k in (f.tags or {}) if f is not None else {}:
            if str(k).upper().startswith(("TSRC", "ISRC")) or str(k).lower().endswith(":isrc"):
                v = f.tags[k]
                v = v.text[0] if hasattr(v, "text") else v[0] if isinstance(v, list) else v
                v = (v.decode(errors="ignore") if isinstance(v, bytes) else str(v)).upper().replace("-", "").strip()
                if re.fullmatch(r"[A-Z]{2}[A-Z0-9]{3}\d{7}", v):
                    return v
    except Exception:
        pass
    return ""


def backfill_isrc(con, log=print) -> int:
    rows = con.execute("SELECT id, path FROM tracks WHERE missing=0 AND isrc IS NULL").fetchall()
    for n, (tid, path) in enumerate(rows, 1):
        con.execute("UPDATE tracks SET isrc=? WHERE id=?", (read_isrc(path), tid))
        if n % 100 == 0:
            con.commit()
        if n % 500 == 0:
            log(f"  {n}/{len(rows)} · reading ISRCs")
    con.commit()
    return len(rows)


def fetch(con, contact: str, limit: int | None = None, log=print) -> dict:
    """Look up tracks not looked up yet, remixes and edits first. Resumable; stops if MusicBrainz stays down."""
    from .known import _usable

    backfill_isrc(con, log)
    done = {r[0] for r in con.execute("SELECT track_id FROM ext_meta WHERE source=?", (SOURCE,))}
    todo = [r for r in con.execute("SELECT id, artist, title, duration, isrc FROM tracks WHERE missing=0 ORDER BY id") if r["id"] not in done]
    todo.sort(key=lambda r: parse(r["artist"] or "", r["title"] or "")["kind"] == "original")
    todo = todo[:limit] if limit else todo
    log(f"{SOURCE}: {len(todo)} tracks to look up")
    found = busy = row = 0
    t0 = time.time()
    for n, r in enumerate(todo, 1):
        if not _usable(r["artist"], r["title"]):
            data = {"match": None, "skipped": "no artist/title"}
        else:
            try:
                data, row = lookup(contact, con, r["artist"], r["title"], r["duration"], r["isrc"] or None), 0
            except Busy:
                busy, row = busy + 1, row + 1
                if row >= 3:
                    log(f"MusicBrainz is busy: stopped at {n}/{len(todo)}. Run it again later to go on from here.")
                    break
                continue
        found += data["match"] is not None
        con.execute("INSERT OR REPLACE INTO ext_meta VALUES (?,?,?,?)", (r["id"], SOURCE, json.dumps(data), db.now()))
        con.commit()
        if n % 10 == 0 or n == len(todo):
            log(f"  {n}/{len(todo)} · {found} matched · {(time.time() - t0) / n:.1f}s/track" + (f" · {busy} left for later (busy)" if busy else ""))
    return {"looked": len(todo), "found": found, "busy": busy}


# ---------------------------------------------------------------- versions in your library


def library_index(con) -> dict[str, list[dict]]:
    """Normalised song title → your tracks of it, for `siblings`."""
    out = defaultdict(list)
    for r in con.execute("SELECT id, artist, title FROM tracks WHERE missing=0"):
        p = parse(r["artist"] or "", r["title"] or "")
        e = {"id": r["id"], "artist": r["artist"], "title": r["title"], "kind": p["kind"],
             "names": {norm(a) for a in p["artists"]} | {norm(a) for a in artists_of(" & ".join(re.findall(r"\b(?:feat|ft|featuring)\b\.?\s+([^\)\]]+)", r["title"] or "", re.I)))}}
        for t in [p["title"], *p["parts"]]:
            if norm(t):
                out[norm(t)].append(e)
    return out


def siblings(index: dict, artist: str, title: str, tid: str) -> list[dict]:
    """Your other versions of a song: the same title by one of the same acts; originals first."""
    p = parse(artist or "", title or "")
    names = {norm(a) for a in p["artists"]} - {""}
    hits = {e["id"]: e for t in [p["title"], *p["parts"]] for e in index.get(norm(t), []) if e["id"] != tid and names & e["names"]}
    return sorted(({k: e[k] for k in ("id", "artist", "title", "kind")} for e in hits.values()), key=lambda e: (e["kind"] != "original", e["title"]))


def versions(con) -> dict:
    """Tools › Known tags: every remix / edit / mashup / live track, whether its original was found and whether you have it."""
    index = library_index(con)
    ext = {t: json.loads(d) for t, d in con.execute("SELECT track_id, data FROM ext_meta WHERE source=?", (SOURCE,))}
    out = {"total": 0, "looked": 0, "found": 0, "in_library": 0, "rows": []}
    for r in con.execute("SELECT id, artist, title FROM tracks WHERE missing=0 ORDER BY artist COLLATE NOCASE, title COLLATE NOCASE"):
        p = parse(r["artist"] or "", r["title"] or "")
        if p["kind"] == "original":
            continue
        d = ext.get(r["id"])
        have = [s for s in siblings(index, r["artist"], r["title"], r["id"]) if s["kind"] == "original"]
        orig = d.get("original") if d and not d.get("rejected") else None
        out["total"] += 1
        out["looked"] += d is not None
        out["found"] += bool(orig)
        out["in_library"] += bool(have)
        out["rows"].append({"id": r["id"], "kind": p["kind"], "looked": d is not None, "have": have[0]["id"] if have else None,
                            "original": {k: orig[k] for k in ("id", "title", "artist", "first")} if orig else None})
    return out
