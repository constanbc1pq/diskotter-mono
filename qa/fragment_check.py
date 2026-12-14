"""Single pass over the existing A/B layouts with the shipping native parser.
Private hashes and source data stay in this temporary fixture generator.
Results are engineering measurements, not independent camera evidence.
"""
import json,sys,tempfile,time,subprocess
from collections import Counter
from pathlib import Path
sys.path.insert(0,str(Path(__file__).parent/'baseline'))
from bench import generate,fixture,digest,run

exe=Path(sys.argv[1]).resolve(strict=True)
scores=Counter()
def check(folder,kind,videos,block,seed,group):
    img,targets,_=fixture(kind,videos,block,seed,mib=4 if group=='A' else 8)
    input_file=folder/'source.img'
    input_file.write_bytes(img)
    expected={digest(p) for p in targets}
    result=json.loads(subprocess.check_output([exe,'video-fragments',input_file],timeout=30))
    out={f['sha256'] for l in result for f in l['candidates'] if f['origin'].startswith('avc_')}
    if kind in ['linear','two','shuffle']:
        scores[group+'_targets']+=len(targets)
        scores[group+'_exact']+=len(expected&out)
        scores[group+'_wrong']+=len(out-expected)
    else:
        scores[kind+'_cases']+=1
        scores[kind+'_full_candidates']+=len(out)
        scores[kind+'_decode_failed']+=sum(f['origin']=='avc_decode_failed' for l in result for f in l['candidates'])
        scores[kind+'_excerpt_count']+=sum(f['origin']=='silent_avc_excerpt_unverified' for l in result for f in l['candidates'])

with tempfile.TemporaryDirectory(dir=sys.argv[2]) as scratch:
    root=Path(scratch)
    for i in range(6):
        pair=[generate(root,i,i>=3),generate(root,i+1,i>=3)]
        for j,kind in enumerate(['linear','two','shuffle','erase','nometa','ambiguous','bitflip']):
            check(root,kind,pair,[32768,65536,131072][i%3],43027+101*i+j,'A')
    print('A',dict(scores),flush=True)
    for k,res in enumerate(['640x360','1280x720','1920x1080']):
        for v in range(4):
            movie=root/'clip.mp4'
            run(['ffmpeg','-v','error','-f','lavfi','-i',f'testsrc2=size={res}:rate=30,hue=h={v*61+23}',
                '-f','lavfi','-i',f'sine=frequency={580+173*v}:sample_rate=48000','-t',str(4+0.3*v),
                '-c:v','libx264','-threads:v','1','-preset','veryfast','-crf',str(21+v%2),'-g','60','-pix_fmt','yuv420p',
                '-c:a','aac',* ([] if v>=2 else ['-movflags','+faststart']),'-y',movie])
            for block in [32768,65536,131072]:
                check(root,'shuffle',[movie.read_bytes()],block,85232+k*229+v*27+block//1024,'B')
    print(json.dumps(scores,sort_keys=True))

