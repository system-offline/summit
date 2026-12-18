"""Usage (in a scratch dir): python3 prep.py N [offset] [out.json]
Build the evaluation set: SoundSwitch-scripted tracks (active project) with a rekordbox grid.
Writes tracks.json (path, bpm, rb first downbeat) and gt/<guid>.json (MAIN fixture timelines). Read-only on all sources."""
import json, random, sqlite3, struct, sys, os, urllib.parse
import xml.etree.ElementTree as ET
SS='/Users/wlauer/Music/SoundSwitch/grant-sarah-2027 export.ssproj'
import pathlib
HERE=str(pathlib.Path(__file__).resolve().parent)
# SUMMIT_DB: a read-only path to summit.db (default: the live one, opened read-only)
DB=os.environ.get('SUMMIT_DB', os.path.expanduser('~/summit/data/summit.db'))
m=json.load(open(HERE+'/matched.json'))
venue=json.load(open(HERE+'/venue.json'))
ids={i['id']:(i['venue'],i['name']) for i in venue['instances'] if i['id']}
db=sqlite3.connect(f'file:{DB}?mode=ro',uri=True)
rb={}
for t in ET.parse('/Users/wlauer/Documents/rekordbox.xml').getroot().iter('TRACK'):
    tm=t.findall('TEMPO')
    if not tm: continue
    loc=urllib.parse.unquote(t.get('Location','').replace('file://localhost',''))
    rb[loc]=[(float(x.get('Inizio')),float(x.get('Bpm')),int(x.get('Battito'))) for x in tm]
cands=[]
for x in m:
    if not (x.get('ssfile') and x.get('exists')): continue
    p=x['summit_path'] or x['path']
    if p not in rb: continue
    if not os.path.exists(f"{SS}/{{{x['guid']}}}.ssfile"): continue
    r=db.execute('select bpm,duration,genre from tracks where id=?',(x['summit_id'],)).fetchone()
    if not r or not r[0]: continue
    cands.append(dict(guid=x['guid'],title=x['title'],artist=x['artist'],path=p,bpm=r[0],duration=r[1],genre=r[2],rb=rb[p]))
print(len(cands),'candidates',file=sys.stderr)
random.seed(7); random.shuffle(cands)
N=int(sys.argv[1]) if len(sys.argv)>1 else 60
OFF=int(sys.argv[2]) if len(sys.argv)>2 else 0
sel=cands[OFF:OFF+N]
def decode(fn):
    b=open(fn,'rb').read()
    assert b[:4]==b'\xaa\xaa\x09\x55'
    def curve_at(o):
        fid,a,c,d,e,n=struct.unpack_from('<6I',b,o)
        if (a,c,d,e)!=(4,1,1,0) or not (0<n<100000) or fid not in ids: return None
        nodes=[];p=o+24;prev=-1
        if p+17*n>len(b): return None
        for k in range(n):
            ty,t1,t2,v,fl=struct.unpack_from('<IIIIB',b,p)
            if ty>8 or t1<prev or t2<t1: return None
            nodes.append((t1,v/0xffffffff));prev=t1;p+=17
        return fid,nodes,p
    blocks=[];o=0
    # fast scan: candidate positions where the 4,1,1,0 pattern follows
    pat=struct.pack('<4I',4,1,1,0)
    i=b.find(pat,4)
    while i!=-1:
        o=i-4
        r=curve_at(o) if o>=0 else None
        if r: blocks.append((o,)+r)
        i=b.find(pat,i+1)
    out=[]
    for k,(start,fid,nodes,end) in enumerate(blocks):
        limit=blocks[k+1][0] if k+1<len(blocks) else len(b)
        clips=[];p=end
        while p<limit-40:
            n=struct.unpack_from('<I',b,p)[0]
            if 0<n<5000 and struct.unpack_from('<3I',b,p+4)==(1,2,1):
                q=p+4
                for j in range(n):
                    x,y,z,s,e=struct.unpack_from('<5I',b,q); c1=b[q+20:q+28]; c2=b[q+28:q+36]
                    if (x,z)!=(1,1) or e<s: break
                    clips.append((s,e,list(c1[:3]),list(c2[:3]))); q+=36
                break
            p+=1
        v,name=ids[fid]
        if v=='MAIN': out.append(dict(id=fid,name=name,intensity=nodes,clips=clips))
    return out
os.makedirs('gt',exist_ok=True)
keep=[]
for x in sel:
    g=decode(f"{SS}/{{{x['guid']}}}.ssfile")
    if len(g)<10: print('skip (no MAIN)',x['title'],len(g),file=sys.stderr); continue
    json.dump(g,open(f"gt/{x['guid']}.json",'w'))
    keep.append(x)
json.dump(keep,open(sys.argv[3] if len(sys.argv)>3 else 'tracks.json','w'),indent=0)
print(len(keep),'tracks',file=sys.stderr)
