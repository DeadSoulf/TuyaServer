"""Public PWA metadata and deterministic icons. No credentials or device data."""
from functools import lru_cache
import struct
import zlib

def manifest():
    return {
        "id": "/", "name": "TuyaServer — умный дом", "short_name": "TuyaServer",
        "description": "Локальное управление умным домом",
        "lang": "ru", "start_url": "/", "scope": "/", "display": "standalone",
        "background_color": "#111827", "theme_color": "#111827",
        "icons": [{"src": f"/app-icon-{s}.png", "sizes": f"{s}x{s}", "type": "image/png", "purpose": "any"} for s in (192,512)],
        "prefer_related_applications": False,
    }

def segment(x,y,ax,ay,bx,by,width):
    dx,dy=bx-ax,by-ay
    t=max(0,min(1,((x-ax)*dx+(y-ay)*dy)/(dx*dx+dy*dy)))
    return (x-ax-t*dx)**2+(y-ay-t*dy)**2 <= width**2

@lru_cache(maxsize=2)
def icon(size):
    if size not in (192,512):raise ValueError("Unsupported size")
    # Brand purple rounded house silhouette, with a green connectivity mark.
    bg=(17,24,39); purple=(167,139,250); mint=(82,223,182)
    lines=((26,49,50,28),(50,28,74,49),(32,46,32,71),(32,71,68,71),(68,71,68,46))
    rows=[]
    for py in range(size):
        y=(py+.5)*100/size
        row=bytearray([0])
        for px in range(size):
            x=(px+.5)*100/size
            color=bg
            if any(segment(x,y,*line,2.7) for line in lines):color=purple
            if (x-50)**2+(y-53)**2<=4.5**2:color=mint
            row.extend(color)
        rows.append(bytes(row))
    def chunk(kind,data):
        return struct.pack(">I",len(data))+kind+data+struct.pack(">I",zlib.crc32(kind+data)&0xffffffff)
    return b"\x89PNG\r\n\x1a\n"+chunk(b"IHDR",struct.pack(">IIBBBBB",size,size,8,2,0,0,0))+chunk(b"IDAT",zlib.compress(b"".join(rows),9))+chunk(b"IEND",b"")
