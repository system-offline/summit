"""Partial decoder for SoundSwitch 2.10 per-track .ssfile scripts (format magic AA AA 09 55, v3).
Finds per-fixture blocks: intensity curve (17-byte keyframes, ms) and colour clips (36-byte records).
usage: ssfile.py file.ssfile venue.json [out.json]"""
import sys,struct,json
b=open(sys.argv[1],'rb').read()
venue=json.load(open(sys.argv[2]))
ids={i['id']:(i['venue'],i['name']) for i in venue['instances'] if i['id']}
assert b[:4]==b'\xaa\xaa\x09\x55', 'bad magic'
def curve_at(o):
    fid,a,c,d,e,n=struct.unpack_from('<6I',b,o)
    if (a,c,d,e)!=(4,1,1,0) or not (0<n<100000): return None
    nodes=[];p=o+24;prev=-1
    for k in range(n):
        ty,t1,t2,v,fl=struct.unpack_from('<IIIIB',b,p)
        if ty>8 or t1<prev or t2<t1: return None
        nodes.append((t1,v/0xffffffff));prev=t1;p+=17
    return fid,nodes,p
blocks=[];o=0
while o<len(b)-24:
    r=curve_at(o)
    if r and r[0] in ids: blocks.append((o,)+r); o=r[2]; continue
    o+=1
out=[]
for k,(start,fid,nodes,end) in enumerate(blocks):
    limit=blocks[k+1][0] if k+1<len(blocks) else len(b)
    clips=[]
    p=end
    while p<limit-40:
        n=struct.unpack_from('<I',b,p)[0]
        if 0<n<5000 and struct.unpack_from('<3I',b,p+4)==(1,2,1):
            q=p+4
            for j in range(n):
                x,y,z,s,e=struct.unpack_from('<5I',b,q); c1=b[q+20:q+28]; c2=b[q+28:q+36]
                if (x,z)!=(1,1) or e<s: break
                clips.append(dict(s=s,e=e,c1=list(c1),c2=list(c2))); q+=36
            break
        p+=1
    v,name=ids[fid]
    out.append(dict(fixture_id=fid,venue=v,name=name,intensity=nodes,colour_clips=clips))
    print(f'{fid:5d} {v:5s} {name:34s} intensity keys={len(nodes):4d} t={nodes[0][0]/1000:.1f}-{nodes[-1][0]/1000:.1f}s  colour clips={len(clips)}', file=sys.stderr)
if len(sys.argv)>3: json.dump(out,open(sys.argv[3],'w'))
