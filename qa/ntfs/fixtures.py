"""Synthetic NTFS record-level fixtures only. No OS volume or device operations.

The writer accepts an absent output folder. Only its generated files are mutated.
Images intentionally omit mount-time structures such as the journal and indexes.
"""
import collections
import hashlib
import json
import os
from pathlib import Path
import secrets
import struct
import subprocess
import sys

SIZE=8<<20
MFT=64<<10
STRIDE=1024
MFT_SIZE=256*STRIDE
def digest(data):return hashlib.sha256(data).hexdigest()
def pack(fmt,*values):return struct.pack('<'+fmt,*values)
def put(data,pos,fmt,*values):struct.pack_into('<'+fmt,data,pos,*values)
def align(n):return (n+7)&~7
def ref(index,seq=1):return index|(seq<<48)
def resident(kind,body,ident):
    length=align(24+len(body))
    return (pack('IIBBHHHIHBB',kind,length,0,0,0,0,ident,len(body),24,0,0)+body).ljust(length,b'\0')
def runlist(runs,length,cluster,ident):
    encoded=bytearray()
    prev=0
    for start,n in runs:
        encoded+=pack('BBi',0x41,n,start-prev)
        prev=start
    encoded.append(0)
    total=sum(n for _,n in runs)
    b=bytearray(align(64+len(encoded)))
    put(b,0,'IIBBHHHQQHHIQQQ',0x80,len(b),1,0,0,0,ident,0,total-1,64,0,0,total*cluster,length,length)
    b[64:64+len(encoded)]=encoded
    return bytes(b)

def record(idx,name,parent,attrs=(),directory=False,seq=1):
    encoded=name.encode('utf-16-le')
    fn=bytearray(66)+encoded
    put(fn,0,'Q',ref(parent))
    put(fn,56,'I',0x10000000 if directory else 0x20)
    put(fn,64,'BB',len(encoded)//2,1)
    prefix=resident(0x10,bytes(72),0)+resident(0x30,fn,1)
    payload=prefix+b''.join(attrs)+b'\xff'*4+bytes(4)
    assert len(payload)<=STRIDE-56
    b=bytearray(STRIDE)
    put(b,0,'4sHHQHHHHIIQHHI',b'FILE',48,3,0,seq,1,56,3 if directory else 1,56+len(payload),STRIDE,0,2+len(attrs),0,idx)
    b[56:56+len(payload)]=payload
    b[48:54]=b'\xac\xce'+b[510:512]+b[1022:1024]
    b[510:512]=b[1022:1024]=b[48:50]
    return b,56+len(prefix)+24

def boot(cluster,where):
    b=bytearray(512)
    b[:11]=b'\xebR\x90NTFS    '
    put(b,11,'HB',512,cluster//512)
    b[21]=0xf8
    put(b,40,'QQQ',SIZE//512-1,where//cluster,2)
    put(b,64,'b',-10)
    put(b,68,'b',-12)
    b[510:]=b'\x55\xaa'
    return b

def filesystem(image,c,where):
    image[:512]=image[-512:]=boot(c,where)
    def write(num,name,parent=5,attrs=(),directory=False,seq=1):
        rec,ro=record(num,name,parent,attrs,directory,seq)
        off=where+num*STRIDE
        image[off:off+STRIDE]=rec
        return off+ro
    write(0,'$MFT',attrs=[runlist([(where//c,MFT_SIZE//c)],MFT_SIZE,c,2)])
    write(5,'.',directory=True)
    return write

def materialize(blob,extents):
    return b''.join(blob[o:o+n] for o,n in extents)
def private(path,data):
    with path.open('x') as f:json.dump(data,f,sort_keys=True,ensure_ascii=False,indent=1)
    path.chmod(0o600)

def build(out,media):
    out.mkdir(mode=0o700,parents=True,exist_ok=False)
    images=out/'inputs'
    truth=out/'scorer'
    images.mkdir()
    truth.mkdir(mode=0o700)
    seed=secrets.token_bytes(32)
    rows=[]
    totals=collections.Counter()
    manifest=[]
    for key,group,c,new_c,n in [
        ('base','BASE',4096,4096,80),('del','DEL',4096,4096,60),
        ('safe','SAFE',4096,4096,20),('raw','RAW',4096,4096,10),
        *[(f'format{i}','FMT',4096,4096 if i<3 else 8192,10) for i in range(6)]
    ]:
        image=bytearray(SIZE)
        write=filesystem(image,c,MFT)
        image_id=secrets.token_hex(8)
        local=[]
        def folder(idx,name,parent=5):
            write(idx,name,parent,directory=True)
        folder(25,'Archive')
        folder(26,'镜头')
        folder(27,'Long-'+'a'*148,25)
        folder(28,'Nested-'+'b'*120,27)
        folder(29,'Retired')
        folder(30,"$Recycle.Bin")
        allocated=set(range((MFT+MFT_SIZE)//c))
        gaps=[]
        for i in range(n):
            idx=32+i
            off=MFT+idx*STRIDE
            trusted=group=='BASE' or group=='DEL' and i<40 or group=='FMT' and i<5
            parent=29 if not trusted else [25,26,28][i%3]
            base={25:'Archive',26:'镜头',28:'Archive/Long-'+'a'*148+'/Nested-'+'b'*120,29:'Retired'}[parent]
            name=f'片段-{i//3:03d}.bin' if parent!=29 else f'clip-{i:03d}.bin'
            label=group
            if group=='DEL':label=['shift_delete','empty_bin','application'][i//20]
            if group=='SAFE':label=['reused','overwritten','missing_extent','unreadable'][i//5]
            if group=='FMT':label='same_cluster' if c==new_c else 'changed_cluster'
            small=group=='BASE' and i%4==0
            payload=hashlib.shake_256(seed+pack('II',len(rows),i)).digest(36+i if small else c+203+i)
            if group=='RAW':
                label='jpeg' if i<5 else 'mp4'
                name=f'raw-{i}.{label}'
                sample=media/f'normal-{i:02d}.mp4'
                if i<5:
                    payload=subprocess.check_output(['ffmpeg','-nostdin','-loglevel','error','-i',sample,'-frames:v','1','-c:v','mjpeg','-f','image2pipe','-'])
                else:payload=sample.read_bytes()
            if small:
                pos=write(idx,name,parent,attrs=[resident(0x80,payload,2)])
                assert pos//512==(pos+len(payload)-1)//512
                extents=[(pos,len(payload))]
                runs=[]
            else:
                a=320+i*(120 if group=='RAW' else 4)+(int(key[-1])*7 if group=='FMT' else 0)
                runs=[(a,(len(payload)+c-1)//c)] if group=='RAW' else [(a+2,1),(a,1)]
                write(idx,name,parent,attrs=[runlist(runs,len(payload),c,2)])
                extents=[]
                pos=0
                for start,num in runs:
                    data=payload[pos:pos+c*num]
                    assert (start+num)*c<SIZE
                    for cluster in range(start,start+num):
                        assert cluster not in allocated
                        allocated.add(cluster)
                    image[start*c:start*c+len(data)]=data
                    extents.append((start*c,len(data)))
                    pos+=len(data)
            assert materialize(image,extents)==payload
            local.append(dict(image=image_id,group=group,case=label,number=idx,slot=off,
                              path=base+'/'+name,sha256=digest(payload),length=len(payload),
                              extents=extents,runs=runs,trusted_path=trusted))
        def bitmap(bits,cluster,writer):
            alloc=bytearray(SIZE//cluster//8)
            for bit in bits:alloc[bit//8]|=1<<(bit%8)
            writer(6,'$Bitmap',attrs=[resident(0x80,alloc,2)])
        bitmap(allocated,c,write)
        before=digest(image)
        private(truth/(image_id+'-before.json'),dict(before=before,cluster=c,records=local))
        # Mutate only the bytearray after the answer key has been frozen.
        if group in ('DEL','SAFE'):
            write(29,'Replacement',directory=True,seq=2)
            for row in local:
                off=row['slot']
                if row['case']=='empty_bin':
                    # Paired $I and $R record remnants, with a version 2 path.
                    suffix=f"{row['number']:06d}.bin"
                    original=('D:'+chr(92)+row['path'].replace('/',chr(92))+chr(0)).encode('utf-16-le')
                    istream=pack('QQQI',2,row['length'],0,len(original)//2)+original
                    write(row['number'],'$R'+suffix,30,[runlist(row['runs'],row['length'],c,2)])
                    write(row['number']+80,'$I'+suffix,30,[resident(0x80,istream,2)])
                    put(image,off+80*STRIDE+22,'H',0)
                put(image,off+22,'H',0)
                for first,count in row['runs']:
                    allocated.difference_update(range(first,first+count))
                pos=row['extents'][0][0]
                if row['case']=='reused':
                    write(row['number'],'new-'+str(row['number']),25,[resident(0x80,b'new',2)],seq=2)
                if row['case']=='overwritten':
                    image[pos:pos+128]=bytes(128)
                    allocated.add(pos//c)
                if row['case'] in ('missing_extent','unreadable'):
                    a,k=row['extents'][int(row['case']=='missing_extent')]
                    image[a:a+k]=bytes(k)
                    gaps.append((a,k))
            bitmap(allocated,c,write)
        if group=='FMT':
            # Model a new boot sector, MFT and bitmap, with an old MFT remnant.
            new_offset=(512+32*int(key[-1]))*1024
            write(29,'Replacement',directory=True,seq=2)
            current=filesystem(image,new_c,new_offset)
            bitmap(set(range(4))|set(range(new_offset//new_c,(new_offset+MFT_SIZE)//new_c)),new_c,current)
        if group=='RAW':
            image[MFT+32*STRIDE:MFT+42*STRIDE]=bytes(10*STRIDE)
            bitmap(set(range((MFT+MFT_SIZE)//c)),c,write)
        for row in local:
            row['body_preserved']=digest(materialize(image,row['extents']))==row['sha256']
            row['readable']=not any(e in gaps for e in row['extents'])
            if group!='SAFE':assert row['body_preserved'] and row['readable']
            totals[(group,row['case'])]+=1
        rows.extend(local)
        with (images/(image_id+'.img')).open('xb') as f:f.write(image)
        (images/(image_id+'.img')).chmod(0o444)
        private(images/(image_id+'.gaps.json'),gaps)
        manifest.append(dict(id=image_id,before=before,after=digest(image),old_cluster=c,new_cluster=new_c))
    assert len(rows)==230 and len(manifest)==10
    assert sum(r['trusted_path'] for r in rows if r['group']=='DEL')==40
    assert sum(r['trusted_path'] for r in rows if r['group']=='FMT')==30
    private(truth/'answers.json',dict(images=manifest,rows=rows))
    for (group,case),count in totals.items():print(group,case,count)
    print('scoring manifest SHA-256',digest((truth/'answers.json').read_bytes()))
if __name__=='__main__':
    os.umask(0o077)
    build(Path(sys.argv[1]),Path(sys.argv[2]))
