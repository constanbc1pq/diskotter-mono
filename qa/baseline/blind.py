"""New synthetic stress cases. Usage: python3 blind.py NEW_RESULTS_DIRECTORY"""
import csv,sys,tempfile,shutil,json
from pathlib import Path
from bench import run,fixture,digest,base,dec

def examine(w,exe):
    # No ordering preferences, known size, target count or reference file.
    pool={};reports=[]
    for size in [32768,65536,131072]:
        sub='try'+str(size)
        line=run([exe,'disk.img',str(size),sub],cwd=w).strip().replace('\n',' / ')
        reports.append(line)
        for p in (w/sub).glob('*.mp4'):
            pool[digest(p.read_bytes())]=p
    return pool,reports

def experiment(root,out):
    exe=root/'recover'
    run(['rustc','--edition','2021','-O',base/'recover.rs','-o',exe])
    rows=[];truth=[]
    for k,res in enumerate(['640x360','1280x720','1920x1080']):
        for v in range(4):
            a=root/'tmp.mp4'
            run(['ffmpeg','-v','error','-f','lavfi','-i',f'testsrc2=size={res}:rate=30,hue=h={v*61+23}',
                '-f','lavfi','-i',f'sine=frequency={580+173*v}:sample_rate=48000','-t',str(4+0.3*v),
                '-c:v','libx264','-threads:v','1','-preset','veryfast','-crf',str(21+v%2),'-g','60','-pix_fmt','yuv420p',
                '-c:a','aac',* ([] if v>=2 else ['-movflags','+faststart']),'-y',a])
            data=a.read_bytes()
            for b in (32768,65536,131072):
                seed=85232+k*229+v*27+b//1024
                name=f'{res}-{v}-{b}'
                w=root/name;w.mkdir()
                raw,_,maps=fixture('shuffle',[data],b,seed,mib=8)
                img=w/'disk.img';img.write_bytes(raw)
                candidates,logs=examine(w,exe)
                assert digest(img.read_bytes())==digest(raw)
                state='abstain' if not candidates else 'multiple' if len(candidates)>1 else 'exact' if digest(data) in candidates else 'wrong'
                rows.append([name,res,len(data),b,seed,'tail' if v>=2 else 'front',state,len(candidates),logs[[32768,65536,131072].index(b)],*logs])
                truth.append(dict(id=name,original_sha256=digest(data),image_sha256=digest(raw),allocation=maps,outputs=list(candidates)))
                print(name,len(data),state,rows[-1][8],flush=True)
                shutil.rmtree(w)
    with (out/'blind.csv').open('w',newline='') as f:
        writer=csv.writer(f);writer.writerow('id resolution bytes block_bytes seed moov state candidates matching_size_log try32 try64 try128'.split());writer.writerows(rows)
    (out/'blind.json').write_text(json.dumps(truth,indent=1))
if __name__=='__main__':
    out=Path(sys.argv[1]).absolute();out.mkdir(exist_ok=False)
    with tempfile.TemporaryDirectory(prefix='blind-',dir=out) as d:experiment(Path(d),out)
