# Partial decoder for SoundSwitchVenues.bin: venues, patched fixtures (universe, address), fixture instances (id->name)
import sys,struct,uuid,re,json
b=open(sys.argv[1],'rb').read()
def s16(i):
    n=struct.unpack_from('<I',b,i)[0]
    if not(2<=n<120): return None
    try: t=b[i+4:i+4+2*n].decode('utf-16-le')
    except: return None
    return t[:-1] if t.endswith('\0') and t[:-1].isprintable() else None
# profile names: GUID -> nearest preceding name string
strings=[]
i=0
while i<len(b)-8:
    t=s16(i)
    if t: strings.append((i,t)); i+=4+2*(len(t)+1); continue
    i+=1
venues=[(o,t) for o,t in strings if t in ('MAIN','home')]
out={'patch':[],'instances':[]}
for o,t in strings:
    if re.fullmatch(r'Fixture \d+',t):
        e=o+4+2*(len(t)+1)
        rel=0x120-0x30-4-2*(len(t)+1)  # fixed layout observed
        # search GUID followed by u8,u32,u32 within record
        for k in range(e,e+0x140):
            flag=b[k+16]; uni,addr=struct.unpack_from('<II',b,k+17)
            if b[k+16] in (0,1) and uni<8 and addr<512 and b[k-12:k]==b'\0'*12 and b[k:k+4]!=b'\0\0\0\0':
                venue=[v for vo,v in venues if vo<o][-1]
                out['patch'].append(dict(venue=venue,name=t,profile=str(uuid.UUID(bytes_le=b[k:k+16])),flag=flag,universe=uni,address=addr+1))
                break
    if t.startswith(('Rockwedge LED 54W RGBWA+UV - ','224LED Bar','Gobo')):
        fid=struct.unpack_from('<I',b,o-8)[0]
        venue=[v for vo,v in venues if vo<o][-1]
        out['instances'].append(dict(venue=venue,id=fid,name=t))
json.dump(out,sys.stdout,indent=0)
