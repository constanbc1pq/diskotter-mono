"""Small offline HFS+/HFSX and APFS research cases. No device interface."""
import argparse, hashlib, json, struct, subprocess, tempfile
from pathlib import Path
from apple_fixtures import U,create,seal,put

def be(b,pos,fmt,*values):
    struct.pack_into('>'+fmt,b,pos,*values)
def fork(b,pos,start,n):
    blocks=(n+U-1)//U
    be(b,pos,'QIIII',n,0,blocks,start,blocks)
def cat(parent,name,id,start=None):
    text=name.encode('utf-16-be')
    row=struct.pack('>HIH',len(text)+6,parent,len(text)//2)+text
    data=bytearray(248 if start else 88)
    be(data,0,'H',2 if start else 1)
    be(data,8,'III',id,id,id)
    if start:
        be(data,42,'H',0x81a4)
        fork(data,88,start,6)
        fork(data,168,start+1,6)
    return row+data
def node(rows):
    b=bytearray(U)
    be(b,8,'BBH',255,1,len(rows))
    p=14
    for i,r in enumerate(rows):
        be(b,U-2-2*i,'H',p)
        b[p:p+len(r)]=r
        p+=len(r)
    be(b,U-2-2*len(rows),'H',p)
    return b
def hfs(case):
    d=bytearray(96*U)
    be(d,1024,'2sHI',b'HX' if case else b'H+',5 if case else 4,256)
    be(d,1064,'II',U,96)
    fork(d,1024+112,2,12)
    fork(d,1024+272,3,U*3)
    d[2*U:2*U+5]=b'\xff'*5
    header=bytearray(106)
    be(header,10,'IIHHI',1,1,U,512,3)
    header[37]=188 if case else 207
    root=node([header,bytes(128),b'\xc0'])
    be(root,8,'BB',1,0)
    d[3*U:4*U]=root
    d[4*U:5*U]=node([cat(1,'Travel',2),cat(2,'Photos',3)]+[cat(3,f'live{i}',10+i,20+i*2) for i in range(10)])
    d[5*U:6*U]=node([cat(3,f'old{i}',30+i,40+i*2) for i in range(10)]+[cat(3,'reused',10,60)])
    for i in range(20,62):
        d[i*U:i*U+6]=f'{i:06}'.encode()
    return d

def run(cli):
    with tempfile.TemporaryDirectory() as tmp:
        f=Path(tmp)/'controlled.img'
        def ask(action,*args):
            return json.loads(subprocess.check_output([cli,action,f,*map(str,args)]))
        for case in [False,True]:
            data=hfs(case)
            f.write_bytes(data)
            views=ask('mac-list')['views']
            assert [v['kind'] for v in views]==['current','deleted']
            for view in [0,1]:
                items=ask('mac-scan',view,0)['candidates']
                expected={hashlib.sha256(f'{20+20*view+i:06}'.encode()).hexdigest() for i in range(20)}
                assert len(items)==20 and {x['sha256'] for x in items}==expected
                assert sum(x['name'].endswith('.rsrc') for x in items)==10
            data[1028:1032]=bytes(4)
            f.write_bytes(data)
            assert not ask('mac-list')['views']
        for scenario in ['erase','deleted','partition']:
            for k in range(5):
                data,hashes=create(bool(k%2),False)
                if scenario=='erase':
                    data[:U]=bytes(U)
                if scenario=='deleted':
                    for pos in [0,3*U]:
                        b=data[pos:pos+U]
                        put(b,184,'Q',0)
                        data[pos:pos+U]=seal(b)
                if scenario=='partition':
                    data=bytes((k+1)*U)+data
                f.write_bytes(data)
                views=ask('mac-lost')['views']
                idx=next(i for i,v in enumerate(views) if v['kind']==('erased' if scenario=='deleted' else 'residual'))
                recovered=ask('mac-research',idx)['candidates']
                assert {x['sha256'] for x in recovered}=={hashes[n] for n in ['one.txt','楼.txt','lost.txt']}
                assert not any(x['name']=='overwritten.txt' for x in recovered)
        data,_=create(True,False)
        movie=b''.join(struct.pack('>I4s',16,t)+bytes(8) for t in [b'ftyp',b'mdat',b'moov'])
        data[99*U:99*U+len(movie)]=movie
        f.write_bytes(data)
        [hit]=ask('mac-deep')['candidates']
        assert not hit.get('path') and hit['sha256']==hashlib.sha256(movie).hexdigest()
    print('Synthetic HFS+/HFSX forks and dirty-volume refusal, 15 APFS research images, anonymous extent OK')

if __name__=='__main__':
    parser=argparse.ArgumentParser()
    parser.add_argument('--cli',type=Path,required=True)
    run(parser.parse_args().cli)
