"""Format-level fixtures only. No mounted volumes, external devices or system tools."""
import argparse, hashlib, json, struct, subprocess, tempfile
from pathlib import Path
U=4096
def le(fmt,*values):
    return struct.pack('<'+fmt,*values)
def put(b,offset,fmt,*values):
    struct.pack_into('<'+fmt,b,offset,*values)
def obj(oid,xid,kind,sub=0):
    b=bytearray(U)
    put(b,8,'QQII',oid,xid,kind,sub)
    return b
def seal(b):
    a=c=0
    mod=2**32-1
    for (x,) in struct.iter_unpack('<I',b[8:]):
        a=(a+x)%mod
        c=(c+a)%mod
    lo=mod-(a+c)%mod
    put(b,0,'II',lo,mod-(lo+a)%mod)
    return b
def tree(oid,tx,kind,rows,fixed=False,branch=False,root=True):
    b=obj(oid,tx,(2 if root else 3)|(0x40000000 if kind!=14 else 0),kind)
    stride=4 if fixed else 8
    table=(stride*len(rows)+7)&~7
    put(b,32,'HHIHH',(1 if root else 0)|(0 if branch else 2)|(4 if fixed else 0),int(branch),len(rows),0,table)
    end=U-(40 if root else 0)
    if root:put(b,end,'IIIIIIIIQ',0,U,16 if fixed else 0,16 if fixed else 0,0,0,len(rows),0,1)
    key=val=0
    for i,(k,v) in enumerate(rows):
        at=56+table+key
        val+=(len(v)+7)&~7
        assert at+len(k)<=end-val
        b[at:at+len(k)]=k
        b[end-val:end-val+len(v)]=v
        if fixed:put(b,56+stride*i,'HH',key,val)
        else:put(b,56+stride*i,'HHHH',key,len(k),val,len(v))
        key+=(len(k)+7)&~7
    return b
def inode(parent,id,folder=False,length=0):
    value=bytearray(92 if folder else 140)
    put(value,0,'QQQQ',parent,id,123+id,987)
    put(value,56,'I',1)
    put(value,80,'H',0o40755 if folder else 0o100600)
    if not folder:
        put(value,92,'HHBBHQQ',1,40,8,0,40,length,U)
    return le('Q',3<<60|id),value
def edge(parent,id,name,folder,sensitive):
    raw=name.encode()+b'\0'
    k=le('Q',9<<60|parent)+le('H' if sensitive else 'I',len(raw))+raw
    return k,le('QQH',id,0,4 if folder else 8)

def create(sensitive=True,shot=True,second=False):
    disk=bytearray(256*U)
    hashes={}
    def block(p,b):
        assert len(b)==U
        disk[p*U:(p+1)*U]=seal(b)
    def omap(p,t,entries):
        b=obj(p,t,0x4000000b)
        put(b,40,'IIQ',0x40000002,0,p+1)
        block(p,b)
        block(p+1,tree(p+1,t,11,[(le('QQ',k,x),le('IIQ',0,U,v)) for k,x,v in entries],True))
    def nx(tx,mp):
        b=obj(1,tx,0x80000001)
        put(b,32,'4sIQ',b'NXSB',U,256)
        put(b,64,'Q',2)
        b[72:88]=b'A'*16
        put(b,104,'IIQQ',6,2,1,7)
        put(b,128,'IIII',3,0,0,3)
        put(b,152,'QQ',100,mp)
        put(b,180,'IQQ',100,200,201 if second else 0)
        return b
    def apsb(tx,oid,mp,has_snap=False):
        b=obj(oid,tx,13)
        put(b,32,'4s',b'APSB')
        put(b,56,'Q',0 if sensitive else 1)
        put(b,116,'IIIQQQQ',2,0x40000002,0x40000002,mp,400,0,50 if has_snap else 0)
        b[240:256]=bytes([oid])*16
        put(b,264,'Q',1)
        b[704:711]=b'Archive'
        return b
    def files(at,tx,old=False):
        rows=[]
        for parent,id,name in [(1,2,''),(2,3,'Photos'),(3,4,'Trip'),(2,5,'Photos2')]:
            rows.append(inode(parent,id,True))
            if name:rows.append(edge(parent,id,name,True,sensitive))
        if old:
            rows.extend([inode(3,6,True),edge(3,6,'Gone',True,sensitive)])
        specs=[(3,20,'before.txt' if old else 'renamed.txt',80),(5,21,'outside.txt',81)]
        if old:
            specs.extend([(3,22,'one.txt',82),(4,23,'楼.txt',83),(6,24,'lost.txt',84),(3,25,'overwritten.txt',86 if shot else 85)])
        else:
            specs.append((5,26,'reused.txt',85))
        for parent,id,name,address in specs:
            raw=('demo '+str(id)).encode()
            disk[U*address:U*address+len(raw)]=raw
            hashes[name]=hashlib.sha256(raw).hexdigest()
            rows.extend([inode(parent,id,False,len(raw)),edge(parent,id,name,False,sensitive),
                         (le('QQ',8<<60|id,0),le('QQQ',U,address,0))])
        block(at,tree(400,tx,14,[(le('Q',2),le('Q',401))],branch=True))
        block(at+1,tree(401,tx,14,rows,root=False))
    block(0,nx(20,12))
    block(1,nx(10,10))
    block(3,nx(20,12))
    m=obj(2,20,0x4000000c)
    put(m,36,'I',1)
    put(m,40,'IIIIQQQ',0x80000005,0,U,0,0,100,7)
    block(2,m)
    sm=obj(100,20,0x80000005)
    put(sm,32,'II',U,U*8)
    put(sm,48,'QQIIQI',256,1,1,0,0,512)
    put(sm,512,'Q',8)
    block(7,sm)
    cib=obj(8,20,0x40000007)
    used=set(range(80))|{80,81,85}
    if shot:used|={82,83,84,86}
    put(cib,36,'IQQIIQ',1,20,0,256,256-len(used),9)
    block(8,cib)
    for i in used:disk[9*U+i//8]|=1<<(i%8)
    omap(10,10,[(200,10,16)]+([(201,10,18)] if second else []))
    omap(12,20,[(200,20,17)]+([(201,20,19)] if second else []))
    block(16,apsb(10,200,22))
    block(17,apsb(20,200,24,shot))
    if second:
        block(18,apsb(10,201,22));block(19,apsb(20,201,24))
    omap(22,10,[(400,10,30),(401,10,31)])
    omap(24,20,[(400,10,30),(400,20,32),(401,10,31),(401,20,33)])
    if shot:
        block(50,tree(50,20,16,[(le('Q',1<<60|10),le('QQQQQIIH',0,16,0,0,0,0,0,5)+b'demo\0')]))
    files(30,10,True)
    files(32,20)
    return disk,hashes

def main():
    p=argparse.ArgumentParser()
    p.add_argument('--cli',type=Path)
    p.add_argument('--images',type=Path)
    p.add_argument('--truth',type=Path)
    args=p.parse_args()
    if args.images:
        assert args.truth and args.images.resolve()!=args.truth.resolve()
        args.images.mkdir(parents=True,exist_ok=True)
        args.truth.mkdir(parents=True,exist_ok=True)
    with tempfile.TemporaryDirectory() as scratch:
        root=args.images or Path(scratch)
        for i in range(4):
            shot=i%2==0
            data,hashes=create(i<2,shot,i>=2)
            f=root/f'case{i}.img'
            f.write_bytes(data)
            if args.truth:
                (args.truth/f'case{i}.json').write_text(json.dumps(dict(files=hashes,sha256=hashlib.sha256(data).hexdigest(),snapshot=shot,xid=[10,20],directory=[3,4,6],blocks=[82,83,84])))
            if args.cli:
                def query(action,*flags):
                    return json.loads(subprocess.check_output([args.cli,action,f,*map(str,flags)]))
                report=query('mac-list')
                assert report==query('mac-list')
                assert len(report['views'])>=2,report
                v=next((k for k,r in enumerate(report['views']) if r['kind']==('snapshot' if shot else 'residual')),None)
                assert v is not None,report
                folder=next(k for k,r in enumerate(report['views'][v]['folders']) if r['path']=='Photos')
                for recursive in (False,True):
                    found=query('mac-scan',v,folder,*([] if recursive else ['--direct']))['candidates']
                    names={r['name'] for r in found}
                    assert 'outside.txt' not in names and 'one.txt' in names
                    assert ('lost.txt' in names)==('楼.txt' in names)==recursive
                    if not shot:assert 'overwritten.txt' not in names
                    assert all(r['sha256']==hashes[r['name']] for r in found if r['name']!='overwritten.txt')
                assert query('mac-lost')['views']
                assert f.read_bytes()==data
    print('Four synthetic APFS fixtures. Metadata, two-level trees, historical scopes and read-only checks.')
if __name__=='__main__':
    main()
