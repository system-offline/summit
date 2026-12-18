"""Native PoC: render a decoded SoundSwitch script to DMX and send Art-Net to 127.0.0.1:6454 at 44 Hz,
following a fake playhead (start, seek, tempo change). usage: play_artnet.py decoded.json venue_name"""
import json,socket,struct,sys,time,bisect
script=json.load(open(sys.argv[1])); VENUE=sys.argv[2]
# home venue patch (decoded from SoundSwitchVenues.bin; instance->patch order assumed)
PATCH={3:(1,1),4:(1,11),5:(1,21),6:(1,31),7:(1,41),14:(0,260),15:(0,207),16:(0,154),17:(0,101)}
fx=[f for f in script if f['venue']==VENUE and f['fixture_id'] in PATCH]
for f in fx:
    f['kt']=[k[0] for k in f['intensity']]; f['cs']=[c['s'] for c in f['colour_clips']]
def intensity(f,t):
    k=f['intensity']; i=bisect.bisect_right(f['kt'],t)-1
    if i<0: return 0.0
    if i>=len(k)-1: return k[-1][1]
    (t0,v0),(t1,v1)=k[i],k[i+1]
    return v0 if t1==t0 else v0+(v1-v0)*(t-t0)/(t1-t0)
def colour(f,t):
    i=bisect.bisect_right(f['cs'],t)-1
    if i<0: return [0]*8
    c=f['colour_clips'][i]
    if t>c['e']: return [0]*8
    a=(t-c['s'])/max(1,c['e']-c['s'])
    return [round(x+(y-x)*a) for x,y in zip(c['c1'],c['c2'])]
def render(t):
    u={0:bytearray(512),1:bytearray(512)}
    for f in fx:
        uni,addr=PATCH[f['fixture_id']]; d=round(intensity(f,t)*255); r,g,b,_,w,am,uv,_=colour(f,t)
        a=addr-1
        if f['fixture_id']<10:  # Rockwedge 10ch: dim R G B W A UV strobe func speed
            u[uni][a:a+7]=bytes([d,r,g,b,w,am,uv])
        else:                   # 224LED bar 53ch: dim + 16x RGB
            u[uni][a]=d
            for s in range(16): u[uni][a+1+3*s:a+4+3*s]=bytes([r,g,b])
    return u
def artdmx(uni,data,seq):
    return b'Art-Net\0'+struct.pack('<H',0x5000)+struct.pack('>H',14)+bytes([seq,0])+struct.pack('<H',uni)+struct.pack('>H',512)+bytes(data)
sock=socket.socket(socket.AF_INET,socket.SOCK_DGRAM)
# fake playhead: (wall seconds from start, action)
plan=[(0,'play',60000,1.0),(8,'seek',120000,1.0),(14,'rate',None,1.06),(20,'stop',None,0)]
log=open(sys.argv[3],'w'); seq=0; t0=time.time(); pos=0; rate=0; last=t0; pi=0
while True:
    now=time.time(); el=now-t0; pos+=(now-last)*1000*rate; last=now
    while pi<len(plan) and el>=plan[pi][0]:
        _,act,p,r=plan[pi]; pi+=1
        if act=='stop': log.close(); sys.exit(0)
        if p is not None: pos=p
        rate=r; print(f'{el:5.2f}s playhead {act} pos={pos/1000:.2f}s rate={rate}',flush=True)
    u=render(pos); seq=seq%255+1
    for uni,data in u.items(): sock.sendto(artdmx(uni,data,seq),('127.0.0.1',6454))
    log.write(json.dumps({'wall':now,'pos':pos,'u0':list(u[0][100:110]),'u1':list(u[1][:50])})+'\n')
    time.sleep(max(0,1/44-(time.time()-now)))
