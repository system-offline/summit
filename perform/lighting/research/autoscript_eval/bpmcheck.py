import json
T=json.load(open('tracks.json'))
ok=0;n=0
for t in T:
    a=json.load(open(f"out/{t['guid']}.analysis.json"))
    rb=t['rb'][0][1]; n+=1
    r=a['bpm']/rb
    good=min(abs(r-1),abs(r-2),abs(r-0.5))<0.0007
    ok+=good
    if not good: print(f"{t['title'][:30]:30s} summit {t['bpm']:.2f} mine {a['bpm']:.3f} rb {rb} n_rb {len(t['rb'])}")
print(ok,'/',n,'within 0.07% of rekordbox')
