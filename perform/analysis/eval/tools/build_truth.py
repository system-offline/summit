"""Research tool: labels.txt (the hand-written labels, in bars) + per-beat features -> sections_truth/<uid>.json.
  python build_truth.py FEAT_DIR labels.txt OUT_DIR
labels.txt:
  @<track id> <confidence high|medium|low> <group> [vg=<version group>]
  <bar>[.<beat 1-4>] <label> <lclass peak|build|groove|low>[|<second acceptable lclass>] [?] [!] [; note]
      ? = uncertain boundary   ! = a drop-like entry the lights must hit (chorus entry, re-entry after a bridge, last chorus)
  end <bar>
  ev <riser|stop|fill|pickup|crash> <bar>[.<beat>] <bar>[.<beat>]
  # evidence notes (free text, kept)
"""
import sys, os, json, struct, sqlite3, numpy as np
fd, lab, out = sys.argv[1:4]
os.makedirs(out, exist_ok=True)

def flush(cur):
    if not cur: return
    tid = cur['id']; M = json.load(open(f'{fd}/{tid}.json')); F = np.load(f'{fd}/{tid}.npz')
    bt = F['beats']; st = np.where(F['bib'] == 1)[0]; bars = bt[st] * 1000
    per = np.diff(bars).mean() / 4
    def ms(tok):
        b, _, q = tok.partition('.'); b = int(b); q = int(q) - 1 if q else 0
        base = bars[b] if b < len(bars) else bars[-1] + (b - len(bars) + 1) * 4 * per
        nxt = bars[b + 1] if b + 1 < len(bars) else base + 4 * per
        return float(base + (nxt - base) * q / 4)
    secs = [dict(start_ms=round(ms(t), 1), start_bar=int(t.split('.')[0]), label=l, lclass=c.split('|')[0], alt=(c.split('|')[1] if '|' in c else None), uncertain=u, note=n, **({'must_hit': True} if m else {})) for t, l, c, u, n, m in cur['secs']]
    spans = []
    if 'vocals' in F:
        v = 10 * np.log10(np.maximum(F['vocals'], 1e-12)); act = v > np.percentile(v, 95) - 14
        i = 0; n = len(act); edges = np.concatenate([bt, [bt[-1] + per / 1000]])
        while i < n:
            if act[i]:
                j = i
                while j + 1 < n and (act[j + 1] or (j + 2 < n and act[j + 2])): j += 1
                while not act[j]: j -= 1
                if j - i >= 1: spans.append((round(float(edges[i]) * 1000, 1), round(float(edges[j + 1]) * 1000, 1)))
                i = j + 1
            else: i += 1
    g = M['grid']; markers = []
    if g['dynamic']:
        # every bar line as a marker (bpm to the next): what the scorer builds its BeatGrid from
        for k in range(len(bars)):
            nb = bars[k + 1] if k + 1 < len(bars) else bars[k] + 4 * per
            markers.append((round(float(bars[k]), 2), round(240000.0 / float(nb - bars[k]), 4), 1))
    T = dict(id=tid, uid=M['uid'], title=M['title'], artist=M['artist'], genre=M['genre'] or '', group=cur['group'], path=M['path'],
             duration_ms=round(M['duration_ms'], 1),
             grid=dict(source=g['source'] + ('-dynamic' if g['dynamic'] else ''), bpm=round(g['bpm'], 4), first_downbeat_ms=round(float(bars[0]), 2), markers=markers),
             bars_ms=[round(float(b), 1) for b in bars], sections=secs, end_ms=round(min(ms(cur['end']), M['duration_ms']), 1),
             events=[dict(kind=k, start_ms=round(ms(a), 1), end_ms=round(ms(b), 1)) for k, a, b in cur['ev']],
             vocal_spans_ms=spans, confidence=cur['conf'], evidence=' '.join(cur['notes']), version_group=cur['vg'],
             labelled_by='evidence', user_cue_hints=[dict(slot=c['slot'], ms=round(c['ms'], 1)) for c in M['cues']])
    if g['source'] == 'truth-override':
        T['grid_analysed'] = dict(bpm=round(g['analysed_bpm'], 4), first_downbeat_ms=round(g['analysed_first_ms'], 2))
    txt = json.dumps(T, indent=1, ensure_ascii=False)
    import re
    txt = re.sub(r'\[\s*([-\d.,\s]+?)\s*\]', lambda m: '[' + ', '.join(m.group(1).split(',')).replace('\n', '').replace('  ', ' ') + ']', txt)
    txt = re.sub(r'\[([^\[\]{}]*)\]', lambda m: '[' + ' '.join(m.group(1).split()) + ']', txt)
    json.loads(txt)
    open(f"{out}/{M['uid']}.json", 'w').write(txt + '\n')
    return M['uid']

cur = None; index = []
for line in open(lab):
    line = line.rstrip('\n')
    if not line.strip(): continue
    if line.startswith('@'):
        u = flush(cur); index += [u] if u else []
        p = line[1:].split(); cur = dict(id=int(p[0]), conf=p[1], group=p[2], vg=next((x[3:] for x in p if x.startswith('vg=')), ''), secs=[], ev=[], notes=[], end=None)
    elif line.startswith('#'): cur['notes'].append(line[1:].strip())
    elif line.startswith('end'): cur['end'] = line.split()[1]
    elif line.startswith('ev '): _, k, a, b = line.split(); cur['ev'].append((k, a, b))
    else:
        body, _, note = line.partition(';'); p = body.split()
        assert all(x in ('peak', 'build', 'groove', 'low') for x in p[2].split('|')), line
        cur['secs'].append((p[0], p[1], p[2], '?' in p[3:], note.strip(), '!' in p[3:]))
u = flush(cur); index += [u] if u else []
json.dump(index, open(f'{out}/index.json', 'w'), indent=0)
print(len(index), 'tracks')
