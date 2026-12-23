from pathlib import Path
import struct,math,zlib
def dist(x,y,a,b,c,d):
    vx=c-a; vy=d-b
    t=min(1,max(0,((x-a)*vx+(y-b)*vy)/(vx*vx+vy*vy)))
    return (x-a-t*vx)**2+(y-b-t*vy)**2
def paint(x,y):
    if max(0,abs(x-32)-16)**2+max(0,abs(y-32)-16)**2>14**2: return (0,0,0,0)
    t=0.37*x/64+0.63*y/64
    bg=(int(76-44*t),int(154-92*t),int(255-26*t),255)
    if min(dist(x,y,17,20,29,31),dist(x,y,29,31,17,42))<3.1**2:return (255,255,255,255)
    if dist(x,y,34,43,47,43)<3**2:return (137,248,232,255)
    if dist(x,y,37,18,46,18)<2.3**2:return (172,210,255,255)
    return bg
def image(n):
    b=bytearray()
    for y in range(n):
        for x in range(n):
            a=[paint((x+(p+.5)/3)*64/n,(y+(q+.5)/3)*64/n) for p in range(3) for q in range(3)]
            b.extend(sum(v)//9 for v in zip(*a))
    if n==64:Path('assets/icon.rgba').write_bytes(b)
    def chunk(k,x):return struct.pack('>I',len(x))+k+x+struct.pack('>I',zlib.crc32(k+x))
    return b'\x89PNG\r\n\x1a\n'+chunk(b'IHDR',struct.pack('>IIBBBBB',n,n,8,6,0,0,0))+chunk(b'IDAT',zlib.compress(b''.join(b'\0'+b[i:i+n*4] for i in range(0,len(b),n*4))))+chunk(b'IEND',b'')
sizes=[16,24,32,48,64,128,256]
hd=struct.pack('<HHH',0,1,len(sizes));payload=b''
for n in sizes:
    b=image(n);hd+=struct.pack('<BBBBHHII',n%256,n%256,0,0,1,32,len(b),6+len(sizes)*16+len(payload));payload+=b
Path('assets/macbuild.ico').write_bytes(hd+payload)
