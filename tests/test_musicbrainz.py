"""MusicBrainz lookups without the network: what counts as a match, originals of versions, busy servers, and tagging."""

import io
import json
import sqlite3
import urllib.error

import pytest

from summit import known, musicbrainz as mb


def rec(id, title, artist="David Guetta", **kw):
    return {"id": id, "title": title, "artist-credit": [{"name": artist, "artist": {"id": "a-" + artist, "name": artist}}], **kw}


@pytest.fixture
def con():
    c = sqlite3.connect(":memory:")
    c.row_factory = sqlite3.Row
    c.execute("CREATE TABLE mb_cache (kind TEXT, id TEXT, data TEXT, at REAL, PRIMARY KEY (kind, id))")
    c.execute("CREATE TABLE ext_meta (track_id TEXT, source TEXT, data TEXT, fetched_at REAL, PRIMARY KEY (track_id, source))")
    c.execute("CREATE TABLE tracks (id TEXT PRIMARY KEY, path TEXT, artist TEXT, title TEXT, duration REAL, isrc TEXT, missing INTEGER DEFAULT 0)")
    return c


class Fake:
    """MusicBrainz with a few canned recordings."""

    def __init__(self, **kw):
        self.isrc, self.found, self.recs, self.works, self.people, self.log = {}, [], {}, {}, {}, []
        self.__dict__.update(kw)

    def __call__(self, contact, path, **params):
        self.log.append((path, params))
        kind, _, id_ = path.partition("/")
        if kind == "isrc":
            return {"recordings": self.isrc[id_]} if id_ in self.isrc else None
        if kind == "artist":
            return {"gender": self.people.get(id_)}
        if id_:
            return self.recs.get(id_) or next((r for r in self.found if r["id"] == id_), None)
        if "work" in params:
            return {"recordings": self.works.get(params["work"], [])}
        return {"recordings": self.found}


def use(monkeypatch, **kw):
    f = Fake(**kw)
    monkeypatch.setattr(mb, "call", f)
    return f


ORIG = rec("o1", "Titanium", length=245000, **{"first-release-date": "2011-08-24", "releases": [{}, {}]})
REMIX = rec("r1", "Titanium (Alesso remix)", length=403000, **{"first-release-date": "2011-11-21"})
DJMIX = rec("d1", "Titanium", disambiguation="part of “Essential Mix” DJ-mix", length=245000)
LIVE = rec("l1", "Titanium (live at the Iridium, 2015)")


def test_plain_track_skips_versions(monkeypatch, con):
    use(monkeypatch, found=[DJMIX, LIVE, REMIX, ORIG])
    d = mb.lookup("c", con, "David Guetta", "Titanium", 245)
    assert d["match"] == "exact" and d["recording"]["id"] == "o1" and d["original"] is None


def test_pool_edit_is_the_original(monkeypatch, con):
    use(monkeypatch, found=[REMIX, ORIG])
    d = mb.lookup("c", con, "David Guetta ft Sia", "Titanium (Clean Extended)", 300)
    assert d["match"] == "exact" and d["recording"]["id"] == "o1"


def test_remix_finds_itself_and_its_original(monkeypatch, con):
    use(monkeypatch, found=[ORIG, REMIX, LIVE])
    d = mb.lookup("c", con, "David Guetta", "Titanium (Alesso Remix) (Clean Extended)", 403)
    assert d["match"] == "remix" and d["recording"]["id"] == "r1"
    assert d["original"]["id"] == "o1" and d["original_how"] == "search"


def test_someone_elses_remix_is_not_this_one(monkeypatch, con):
    use(monkeypatch, found=[ORIG, REMIX])
    d = mb.lookup("c", con, "David Guetta", "Titanium (Some Nobody Remix)", 300)
    assert d["match"] == "original" and d["recording"] is None and d["original"]["id"] == "o1"


def test_original_by_link(monkeypatch, con):
    linked = REMIX | {"relations": [{"type": "remix", "direction": "forward", "recording": {"id": "o1", "title": "Titanium"}}]}
    use(monkeypatch, found=[REMIX], recs={"r1": linked, "o1": ORIG})
    d = mb.lookup("c", con, "David Guetta", "Titanium (Alesso Remix)", 403)
    assert d["original"]["id"] == "o1" and d["original_how"] == "link"


def test_other_versions_come_from_the_work_without_covers_or_djmixes(monkeypatch, con):
    withwork = REMIX | {"relations": [{"type": "performance", "work": {"id": "w1", "title": "Titanium"}, "attributes": []}]}
    cover = rec("c1", "Titanium", artist="Some Choir")
    use(monkeypatch, found=[REMIX], recs={"r1": withwork, "o1": ORIG | {"relations": withwork["relations"]}}, works={"w1": [ORIG, REMIX, DJMIX, LIVE, cover]})
    d = mb.lookup("c", con, "David Guetta", "Titanium (Alesso Remix)", 403)
    assert d["original"]["id"] == "o1" and d["original_how"] == "work"
    assert [v["id"] for v in d["others"]] == ["l1"]


def test_isrc_of_the_original_on_a_remix_is_not_a_remix_match(monkeypatch, con):
    use(monkeypatch, isrc={"GB28K1100036": [ORIG]}, found=[ORIG])
    d = mb.lookup("c", con, "David Guetta", "Titanium (Nobody Remix)", 300, "GB28K1100036")
    assert d["match"] == "original"


def test_isrc_must_agree_with_the_tags(monkeypatch, con):
    use(monkeypatch, isrc={"X": [rec("z", "Another Song", artist="Someone")]}, found=[ORIG])
    d = mb.lookup("c", con, "David Guetta", "Titanium", 245, "X")
    assert d["recording"]["id"] == "o1" and d["how"] == "search"


def test_first_release_is_the_songs_not_a_reissues(monkeypatch, con):
    use(monkeypatch, found=[ORIG, rec("o0", "Titanium", **{"first-release-date": "2011-08-05"}), DJMIX | {"first-release-date": "1999"}])
    d = mb.lookup("c", con, "David Guetta", "Titanium", 245)
    assert d["recording"]["id"] == "o1" and d["first"] == "2011-08-05" and mb.year(d, False) == 2011


def test_original_prefers_the_plain_cut(monkeypatch, con):
    ext = rec("e1", "Titanium (extended mix)", **{"releases": [{}] * 9})
    use(monkeypatch, found=[ext, ORIG, REMIX])
    assert mb.lookup("c", con, "David Guetta", "Titanium (Alesso Remix)", 403)["original"]["id"] == "o1"


def test_one_search_for_a_remix_and_its_original(monkeypatch, con):
    f = use(monkeypatch, found=[ORIG, REMIX])
    mb.lookup("c", con, "David Guetta", "Titanium (Alesso Remix)", 403)
    assert [p for p, q in f.log if "query" in q] == ["recording"]


def test_wrong_artist_is_no_match(monkeypatch, con):
    use(monkeypatch, found=[rec("q", "Titanium", artist="Boyce Avenue")])
    assert mb.lookup("c", con, "David Guetta", "Titanium", 245)["match"] is None


def test_mashup_finds_its_songs(monkeypatch, con):
    use(monkeypatch, found=[rec("a", "Set Fire to the Rain", artist="Adele"), rec("b", "Rain", artist="Fisher")])
    d = mb.lookup("c", con, "Adele, Fisher", "Set Fire To The Rain X Rain (Mashup)")
    assert [s["id"] for s in d["songs"]] == ["a", "b"] and d["match"] == "original"


def test_parse():
    assert mb.parse("salute", "pinkpantheress - Just For Me (salute Edit)")["artists"][0] == "pinkpantheress"
    p = mb.parse("DRAM ft. Lil Yachty", "Broccoli - Jake Shore & Proppa Remix (Dirty)")
    assert p["title"] == "Broccoli" and p["kind"] == "remix"
    assert mb.parse("Malaa & Koos", "Hell (Clean Extended)")["kind"] == "original"


# ---- a busy server ----

def test_busy_is_retried_then_raised(monkeypatch):
    n = []

    def busy(req, timeout=0):
        n.append(req)
        raise urllib.error.HTTPError(req.full_url, 503, "busy", {}, io.BytesIO())
    monkeypatch.setattr(mb.urllib.request, "urlopen", busy)
    monkeypatch.setattr(mb.time, "sleep", lambda s: None)
    with pytest.raises(mb.Busy):
        mb.call("me@example.com", "recording", query="x")
    assert len(n) == mb.TRIES and n[0].get_header("User-agent") == "Summit/0.1 ( me@example.com )"


def test_busy_tracks_are_left_for_later(monkeypatch, con):
    for k in "abcde":
        con.execute("INSERT INTO tracks VALUES (?,?,?,?,?,?,0)", (k, "/x", "Act", "Song " + k, 200, ""))

    def busy(*a, **k):
        raise mb.Busy("recording")
    monkeypatch.setattr(mb, "call", busy)
    out = mb.fetch(con, "c", log=lambda *_: None)
    assert out["busy"] == 3 and con.execute("SELECT COUNT(*) FROM ext_meta").fetchone()[0] == 0


def test_fetch_does_versions_first_and_resumes(monkeypatch, con):
    con.execute("INSERT INTO tracks VALUES ('a','/x','David Guetta','Titanium',245,'',0)")
    con.execute("INSERT INTO tracks VALUES ('b','/x','David Guetta','Titanium (Alesso Remix)',403,'',0)")
    use(monkeypatch, found=[ORIG, REMIX])
    mb.fetch(con, "c", limit=1, log=lambda *_: None)
    assert [r[0] for r in con.execute("SELECT track_id FROM ext_meta")] == ["b"]
    mb.fetch(con, "c", log=lambda *_: None)
    assert con.execute("SELECT COUNT(*) FROM ext_meta").fetchone()[0] == 2


# ---- tagging ----

def data(match="exact", **kw):
    r = {"id": "o1", "first": "2011-08-24", "genres": [], "groups": [], "artists": [], "people": [], "works": []} | kw
    return {"match": match, "recording": None if match == "original" else r, "original": r if match == "original" else None}


def test_artist_genres_never_count_as_agreement():
    names = known._genre_name_map()
    ev = mb.genre_evidence(data(artists=[{"genres": [["house", 5]]}]), names)
    assert ev == {"House": mb.ARTIST_WEIGHT}
    top, _, strong = known.decide({"file": {}, "musicbrainz": ev, "lastfm": {"House": 0.5}}, {"House": 1.0})
    assert top == "House" and not strong


def test_a_remix_doesnt_take_the_original_artists_genres():
    assert mb.genre_evidence(data("remix", artists=[{"genres": [["punk", 5]]}]), known._genre_name_map()) == {}


def test_recording_genres_count():
    ev = mb.genre_evidence(data(genres=[["deep house", 3], ["electronic", 9]]), known._genre_name_map())
    assert ev == {"Deep House": pytest.approx(12 / 13)}


def test_one_vote_cannot_confirm_alone():
    ev = mb.genre_evidence(data(genres=[["pop", 1]]), known._genre_name_map())
    assert ev == {"Pop": 0.5} and not known.decide({"file": {}, "musicbrainz": ev}, {"Pop": 1.0})[2]


def test_rejected_says_nothing():
    d = data(genres=[["house", 1]]) | {"rejected": True}
    assert mb.genre_evidence(d, known._genre_name_map()) == {} and mb.year(d, False) is None and mb.credits(d) == (set(), {})


def test_years():
    assert known.year_of(2019, None, False, data()) == 2011  # a compilation's year gives way to the first release
    assert known.year_of(2019, None, True, data("original")) == 2019  # an original's date isn't its remix's
    assert known.year_of(2019, None, True, data("remix")) == 2011


def test_vocals_need_this_recordings_credits():
    singer = {"type": "vocal", "attrs": ["lead vocals"], "gender": "Female", "id": "x", "name": "Sia"}
    assert mb.credits(data(people=[singer]))[0] == {"female vocal"}
    assert mb.credits(data("original", people=[singer])) == (set(), {})
    assert mb.credits(data(people=[singer | {"attrs": ["background vocals"]}]))[0] == set()
    assert mb.credits(data(people=[{"type": "instrument", "attrs": ["piano"], "id": "y", "name": "Z"}]))[1] == {"piano": 0.4}


def test_siblings_and_versions(con):
    for t in (("a", "David Guetta ft Sia", "Titanium"), ("b", "David Guetta", "Titanium (Alesso Remix)"), ("c", "Other Act", "Titanium")):
        con.execute("INSERT INTO tracks VALUES (?,'/x',?,?,200,'',0)", t)
    assert [s["id"] for s in mb.siblings(mb.library_index(con), "David Guetta", "Titanium (Alesso Remix)", "b")] == ["a"]
    con.execute("INSERT INTO ext_meta VALUES ('b','musicbrainz',?,0)", (json.dumps(data("original") | {"original": mb.brief(ORIG)}),))
    v = mb.versions(con)
    assert (v["total"], v["found"], v["in_library"]) == (1, 1, 1) and v["rows"][0]["have"] == "a"


def test_contact():
    assert mb.valid_contact("a@b.co") and mb.valid_contact("https://x.org") and not mb.valid_contact("nope") and not mb.valid_contact("a@b.co) evil")
