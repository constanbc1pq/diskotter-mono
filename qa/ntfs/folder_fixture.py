"""Build a small NTFS record fixture. Never mount or change a live volume."""
from pathlib import Path
from fixtures import filesystem, resident, runlist, put, SIZE, STRIDE, MFT
import sys

def build():
    raw=bytearray(SIZE)
    write=filesystem(raw,4096,MFT)
    write(6,'$Bitmap',attrs=[resident(0x80,bytes(256),2)])
    for idx,name,parent in [(24,'Photos',5),(25,'2025',24),(26,'旅行',25),(27,'Photos-old',5),
                            (28,'Empty',5),(29,'Other',5),(30,'$Recycle.Bin',5),(31,'S-1-5-21-1',30)]:
        write(idx,name,parent,directory=True)
    write(32,'Reused',24,directory=True,seq=2)
    def mark(idx):
        put(raw,MFT+idx*STRIDE+22,'H',0)
    for idx,parent,name in [(40,24,'notes.txt'),(41,25,'notes.txt'),(42,26,'日程.txt'),
                           (43,27,'notes.txt'),(44,29,'notes.txt'),(45,32,'stale.txt'),
                           (46,31,'$R01.txt'),(47,31,'$R02.txt')]:
        data=('local preview '+str(idx)+' · '+name).encode()
        lcn=400+idx
        raw[lcn*4096:lcn*4096+len(data)]=data
        write(idx,name,parent,[runlist([(lcn,1)],len(data),4096,2)])
        mark(idx)
        if idx in [46,47]:
            folder='Photos' if idx==46 else 'Photos-old'
            text=('D:'+chr(92)+folder+chr(92)+'recycled.txt'+chr(0)).encode('utf-16-le')
            meta=bytearray(28)
            put(meta,0,'QQQI',2,len(data),0,len(text)//2)
            write(idx+10,name.replace('$R','$I'),31,[resident(0x80,meta+text,2)])
            mark(idx+10)
    return raw
if __name__=='__main__':
    out=Path(sys.argv[1])
    data=build()
    if out.exists():assert data==out.read_bytes()
    else:
        with out.open('xb') as f:f.write(data)
