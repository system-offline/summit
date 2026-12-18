"""For the Rust port's parity check: per harness track write
   parity/<id>.coarse.json  {"beats": [...], "downbeats": [...]}   (Beat This small0, as sbt.py caches them)
   parity/<id>.wav          symlink to the summit_codec-decoded mono source the Python read
   parity/<id>.py.json      the Python result (sbt.analyze)
and `compare` prints Rust-vs-Python beat differences for parity/<id>.rs.json files.

  .venv/bin/python dump_coarse.py dump [id-substr ...]
  .venv/bin/python dump_coarse.py compare
"""
import sys, os, json, glob, hashlib, numpy as np
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "eval"))
import sbt, blcommon
OLD = '/Users/wlauer/summit/perform/beatlab/eval/cache'
if not os.path.isdir(os.path.join(blcommon.CACHE, 'synth')) and os.path.isdir(OLD): blcommon.CACHE = OLD
OUT = os.path.join(sbt.HERE, "parity")
if sys.argv[1] == "dump":
    os.makedirs(OUT, exist_ok=True)
    for id_, t in blcommon.load_truths(sys.argv[2:] or None).items():
        if not t.audio or not os.path.exists(t.audio): continue
        x, sr = sbt.load_audio(t.audio)
        cb, cdb = sbt.coarse_beats(x, sr, id_)
        json.dump(dict(beats=cb.tolist(), downbeats=cdb.tolist()), open(f"{OUT}/{id_}.rawcoarse.json", "w"))   # Beat This as is
        import coarse_fix
        cb, cdb, _ = coarse_fix.condition(x, sr, cb, cdb)   # the Rust fine stage takes the conditioned coarse beats
        json.dump(dict(beats=cb.tolist(), downbeats=cdb.tolist()), open(f"{OUT}/{id_}.coarse.json", "w"))
        src = t.audio
        if os.path.splitext(src)[1].lower() != ".wav":
            src = os.path.join(sbt.CACHE, "pcm", hashlib.sha1(os.path.abspath(src).encode()).hexdigest()[:16] + ".wav")
        dst = f"{OUT}/{id_}.wav"
        if os.path.lexists(dst): os.remove(dst)
        os.symlink(src, dst)
        r = sbt.analyze(t.audio, key=id_)
        json.dump(r, open(f"{OUT}/{id_}.py.json", "w"))
        print(id_, r["klass"], len(r["beats"]))
else:
    for f in sorted(glob.glob(f"{OUT}/*.rs.json")):
        id_ = os.path.basename(f)[:-8]
        a = json.load(open(f)); b = json.load(open(f"{OUT}/{id_}.py.json"))
        ra, rb = np.array(a["beats"]), np.array(b["beats"])
        j = np.clip(np.searchsorted(rb, ra), 1, len(rb) - 1)
        d = np.abs(np.where(np.abs(rb[j - 1] - ra) < np.abs(rb[j] - ra), rb[j - 1], rb[j]) - ra) * 1000
        print(f"{id_:22s} rs {a.get('klass'):14s} py {b.get('klass'):14s} n {len(ra):5d}/{len(rb):5d} markers {len(a.get('markers', []))}/{len(b.get('markers', []))} |d| med {np.median(d):.4f} p99 {np.percentile(d, 99):.3f} max {d.max():.3f} ms")
