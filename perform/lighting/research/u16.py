import sys,struct
b=open(sys.argv[1],'rb').read()
i=0
while i<len(b)-8:
    n=struct.unpack_from('<I',b,i)[0]
    if 2<=n<300 and i+4+2*n<=len(b):
        s=b[i+4:i+4+2*n]
        try:
            t=s.decode('utf-16-le')
            if t.endswith('\x00') and t[:-1].isprintable() and len(t)>1:
                print(hex(i),repr(t[:-1])); i+=4+2*n; continue
        except: pass
    i+=1
