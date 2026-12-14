"""Generated filesystem structures only, no OS disk or mount commands."""
from pathlib import Path
import hashlib, json, struct, subprocess, sys, tempfile

def put(b,o,fmt,*args):struct.pack_into('<'+fmt,b,o,*args)
def checksum(b,bits):
    v=0
    for x in b:v=(((v>>1)|((v&1)<<(bits-1)))+x)&((1<<bits)-1)
    return v
def image(ex):
    sectors=8192
    src=bytearray(sectors*512)
    src[510:512]=b'\x55\xaa'
    table=24 if ex else 32
    heap=table+64
    count=sectors-heap
    def pos(c):return (heap+c-2)*512
    def fat(c,n=0xffffffff):put(src,table*512+4*c,'I',n)
    fat(0);fat(1)
    for c in range(2,19):fat(c,c+1 if c<18 else 0xffffffff)
    if ex:
        src[3:11]=b'EXFAT   '
        put(src,72,'QIIIII',sectors,table,64,heap,count,2)
        put(src,108,'BBB',9,0,1)
        check=checksum((n for i,n in enumerate(src[:11*512]) if i not in [106,107,112]),32)
        src[11*512:12*512]=struct.pack('<I',check)*128
        fat(19,20);fat(20)
        for c in range(2,21):src[pos(19)+(c-2)//8]|=1<<((c-2)%8)
        directory=bytearray(32);directory[0]=129
        put(directory,20,'IQ',19,(count+7)//8)
    else:
        put(src,11,'HBHB',512,1,table,1)
        put(src,32,'IIHHI',sectors,64,0,0,2)
        src[82:90]=b'FAT32   '
        directory=bytearray()
    expected={}
    for i in range(55):
        deleted=i>=30
        used=i<30 or i>=50
        name=f'旅行-{i:02d}.mp4'
        first=64+5*i
        payload=hashlib.sha256(name.encode()).digest()*23
        second=first+(3 if not ex and not deleted else 1)
        src[pos(first):pos(first)+512]=payload[:512]
        src[pos(second):pos(second)+224]=payload[512:]
        if used:
            if ex:
                for c in [first,second]:src[pos(19)+(c-2)//8]|=1<<((c-2)%8)
            else:fat(first,second);fat(second)
        if ex:
            rec=bytearray(96)
            rec[0:2]=bytes([133,2])
            rec[32:36]=bytes([192,3,0,len(name)])
            put(rec,40,'Q',len(payload));put(rec,52,'IQ',first,1024)
            rec[64]=193
            rec[66:66+2*len(name)]=name.encode('utf-16-le')
            put(rec,2,'H',checksum(rec[:2]+rec[4:],16))
            if deleted:
                for x in [0,32,64]:rec[x]&=127
        else:
            rec=bytearray(64)
            short=f'FILE{i:04d}MP4'.encode()
            rec[0]=65;rec[11]=15;rec[13]=checksum(short,8)
            wide=(name+'\0').encode('utf-16-le').ljust(26,b'\xff')
            rec[1:11]=wide[:10];rec[14:26]=wide[10:22];rec[28:32]=wide[22:]
            rec[32:43]=short
            put(rec,58,'HI',first,len(payload))
            if deleted:rec[0]=rec[32]=229
        directory+=rec
        if i<50:expected[name]=hashlib.sha256(payload).hexdigest()
    src[pos(2):pos(2)+len(directory)]=directory
    return src,expected

with tempfile.TemporaryDirectory(dir=sys.argv[2]) as work:
    for ex in (False,True):
        raw,expected=image(ex)
        file=Path(work)/'test.img';file.write_bytes(raw)
        layout=json.loads(subprocess.check_output([sys.argv[1],'card-files',file]))
        assert len(layout['candidates'])==50 and layout['withheld']==5
        assert {f['path']:f['sha256'] for f in layout['candidates']}==expected
        print('exFAT' if ex else 'FAT32','30 live / 20 deleted matched, 5 conflicts withheld')
