import struct, sys, uuid, json
b = open(sys.argv[1],'rb').read()
def rd_str(o):
    if o+8>len(b): return None
    f,n = struct.unpack_from('<II', b, o)
    if f!=1 or n>2000: return None
    s = b[o+8:o+8+2*n]
    try: t = s.decode('utf-16-le')
    except: return None
    return t, o+8+2*n
out=[]; i=0
while i < len(b)-60:
    r1 = rd_str(i+16)
    if r1:
        r2 = rd_str(r1[1])
        if r2:
            r3 = rd_str(r2[1])
            if r3 and r3[0].startswith('/'):
                g = uuid.UUID(bytes_le=b[i:i+16])
                out.append({'guid':str(g).upper(),'title':r1[0],'artist':r2[0],'path':r3[0],'off':i})
                i = r3[1]; continue
    i+=1
json.dump(out, open(sys.argv[2],'w'), indent=1)
print(len(out))
