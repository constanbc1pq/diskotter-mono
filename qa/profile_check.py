"""Focused AVC check on generated images. Run from repo root with CLI and scratch parent."""
import json, resource, subprocess, sys, tempfile, time
from pathlib import Path
sys.path.insert(0, str(Path(__file__).parent/'baseline'))
from bench import digest, fixture, run

exe = Path(sys.argv[1]).resolve(strict=True)
with tempfile.TemporaryDirectory(dir=sys.argv[2]) as tmp:
    root = Path(tmp)
    def encode(width, duration):
        path = root/'generated.mp4'
        run(['ffmpeg','-nostdin','-v','error','-f','lavfi','-i','testsrc2=size=640x360:rate=30',
             '-f','lavfi','-i','sine=frequency=1024:sample_rate=48000','-t',str(duration),
             '-vf',f'scale={width}:-2','-c:v','libx264','-threads:v','1','-preset','veryfast',
             '-crf','22','-g','30','-pix_fmt','yuv420p','-c:a','aac','-movflags','+faststart','-y',path])
        return path.read_bytes()
    main, low, other = encode(640,4), encode(320,4), encode(320,5)
    for case, inputs, expected in [('paired',[main,low],1), ('unpaired',[low],0),
                                    ('different duration',[main,other],0)]:
        img, targets, _ = fixture('two',inputs,65536,19821,mib=4)
        source = root/'clips.img'
        source.write_bytes(img)
        tic = time.monotonic()
        result = json.loads(subprocess.check_output([exe,'video-fragments',source],timeout=30))
        elapsed = round(1000*(time.monotonic()-tic))
        candidates = [c for l in result for c in l['candidates'] if c.get('profile')]
        complete = [c for c in candidates if not c.get('samples')]
        excerpts = [c for c in candidates if c.get('samples')]
        assert {c['sha256'] for c in complete} <= set(map(digest,targets)),case
        assert digest(targets[-1]) in {c['sha256'] for c in complete},case
        assert len({c['record_id'] for c in candidates})==len(targets),case
        small = [c for c in candidates if c['profile']['possible_proxy']]
        assert len(small)==expected and all(c['sha256']==digest(low) for c in small)
        print(case, len(complete), 'matching files,',len(excerpts),'silent excerpts,',len(small),'proxy hints,',elapsed,'ms')
    # High-water mark for all children, including the encoder.
    print('Child RSS high-water, native platform units', resource.getrusage(resource.RUSAGE_CHILDREN).ru_maxrss)
