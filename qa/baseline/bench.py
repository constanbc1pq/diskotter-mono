"""Generates synthetic byte arrays only. Uses a fresh sandbox. No device I/O.
Required: Python 3.10+, rustc, FFmpeg with libx264, PhotoRec 7.2.
Run python3 bench.py /path/to/photorec NEW_RESULTS_DIRECTORY
"""
import csv, hashlib, io, json, os, random, shutil, subprocess, sys, tempfile
from pathlib import Path
from collections import Counter
base=Path(__file__).resolve().parent
def run(args,**kw):
    return subprocess.run(args, check=True, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,timeout=90,env={**os.environ,"TERM":"xterm"},**kw).stdout.decode(errors="replace")
def digest(b):return hashlib.sha256(b).hexdigest()
def generate(d,i,tail):
    a=d/'tmp.mp4'
    run(['ffmpeg','-v','error','-f','lavfi','-i',f'testsrc2=size=640x360:rate=30,hue=h={i*29}',
        '-f','lavfi','-i',f'sine=frequency={410+57*i}:sample_rate=48000','-t',str(7+i*0.62),
        '-c:v','libx264','-threads:v','1','-preset','veryfast','-crf',str(21+i%4),'-g','30','-pix_fmt','yuv420p',
        '-c:a','aac',* ([] if tail else ['-movflags','+faststart']),'-y',a])
    return a.read_bytes()
def blocks(s,b):return [s[p:p+b].ljust(b,b'\0') for p in range(0,len(s),b)]
def fixture(kind,pair,b,seed,mib=4):
    rng=random.Random(seed)
    # No FS, deletion state, partitions or real camera device. One artificial allocation unit per slot.
    raw=bytearray(rng.randbytes(mib*1024*1024))
    slots=list(range(2,len(raw)//b-1));rng.shuffle(slots)
    targets=pair if kind=='two' else pair[:1]
    maps=[]
    for data in targets:
        c=blocks(data,b);assert len(c)<len(slots)
        if kind=='linear':loc=list(range(2,len(c)+2))
        elif kind=='two':loc=list(range(2+len(maps),2+len(maps)+2*len(c),2))
        else:loc=[slots.pop() for _ in c]
        for j,idx in enumerate(loc):raw[idx*b:(idx+1)*b]=c[j]
        mid=loc[len(loc)//2]*b
        if kind=='erase':raw[mid:mid+b]=bytes(b)
        if kind=='nometa':
            off=data.index(b'moov');i=loc[off//b]*b+off%b;raw[i:i+4]=b'XXXX'
        if kind=='ambiguous':
            i=slots.pop()*b;raw[i:i+b]=raw[mid:mid+b];raw[i+b//2]^=255
        if kind=='bitflip': raw[mid+b//2]^=255
        maps.append(loc)
    return raw,targets,maps
def dec(p):
    # Strict decoding is not proof of equality.
    try:
        proc=subprocess.run(['ffmpeg','-nostdin','-loglevel','error','-xerror','-threads','1','-i',p,'-map','0:v:0','-map','0:a:0','-f','null','-'],capture_output=True,timeout=25)
        return proc.returncode==0 and not proc.stderr
    except subprocess.TimeoutExpired:return False
def grade(files,targets):
    expected=[digest(t) for t in targets];keys=[digest(p.read_bytes()) for p in files]
    good=len(set(keys)&set(expected))
    loose=[p for p,k in zip(files,keys) if k not in expected]
    return [good,len(files),len(loose),sum(dec(p) for p in loose)]
def main(root):
    exe=root/'recover'
    run(['rustc','--edition','2021','-O',base/'recover.rs','-o',exe])
    results=[];truth=[]
    for i in range(6):
        b=[32768,65536,131072][i%3];tail=i>=3
        pair=[generate(root,i,tail),generate(root,i+1,tail)]
        for j,kind in enumerate(['linear','two','shuffle','erase','nometa','ambiguous','bitflip']):
            seed=43027+101*i+j
            raw,targets,maps=fixture(kind,pair,b,seed)
            case=f'{kind}-{i+1}'
            w=root/case;w.mkdir()
            img=w/'disk.img';img.write_bytes(raw)
            # Supply NO original, map or checksum. Only report the known synthetic block size.
            result=run([exe,'disk.img',str(b),'candidates'],cwd=w)
            r=grade(list((w/'candidates').glob('*.mp4')),targets)
            # Movie family only. No partition table, entire image. No manual edits.
            run([pr,'/log','/d','found','/cmd','disk.img','partition_none,fileopt,everything,disable,mov,enable,wholespace,search'],cwd=w)
            log=(w/'photorec.log').read_text(errors='replace')
            assert 'PhotoRec exited normally' in log
            files=[p for p in w.glob('found.*/*') if p.is_file() and p.name!='report.xml']
            ph=grade(files,targets)
            assert digest(img.read_bytes())==digest(raw)
            results.append([case,kind,'tail' if tail else 'front',b,seed,len(targets),*r,*ph,result.strip().replace('\n',' / ')])
            truth.append(dict(id=case,original_sha256=[digest(t) for t in targets],image_sha256=digest(raw),allocation=maps,
                rust=[digest(p.read_bytes()) for p in (w/'candidates').glob('*.mp4')],photo=[digest(p.read_bytes()) for p in files]))
            if i==1 and kind=='shuffle':
                for p in (w/'candidates').glob('map*'):shutil.copy(p,out/'sample-map.csv')
            print(case, r,ph,results[-1][-1],flush=True)
            shutil.rmtree(w)
    with (out/'cases.csv').open('w',newline='') as f:
        w=csv.writer(f); w.writerow('id group moov block_bytes seed originals rust_exact rust_output rust_unmatched rust_unmatched_decodable photorec_exact photorec_output photorec_unmatched photorec_unmatched_decodable rust_status'.split())
        w.writerows(results)
    (out/'manifest.json').write_text(json.dumps(truth,indent=1))
    (out/'versions.txt').write_text(run(['rustc','--version'])+run(['ffmpeg','-version']).splitlines()[0]+'\n'+run([pr,'/version'],cwd=root)[:600])
if __name__=='__main__':
    pr=Path(sys.argv[1]).resolve(strict=True)
    out=Path(sys.argv[2]).absolute()
    out.mkdir(exist_ok=False)
    with tempfile.TemporaryDirectory(prefix='carve-lab-',dir=out) as temp:main(Path(temp))
