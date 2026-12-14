"""Keep all expected hashes in this harness. Only a generated image goes to the CLI."""
from pathlib import Path
from tempfile import TemporaryDirectory
import hashlib, json, subprocess, sys
from fixtures import filesystem, resident, SIZE, MFT

with TemporaryDirectory(dir=sys.argv[2]) as directory:
    work=Path(directory)
    raw=bytearray(SIZE)
    write=filesystem(raw,4096,MFT)
    bitmap=bytearray(256)
    expected=[]
    for i in range(11):
        photo=i%2==0
        options=['-frames:v','1','-f','image2','-c:v','mjpeg'] if photo else ['-t','1','-c:v','libx264','-pix_fmt','yuv420p']
        target=work/(str(i)+('.jpg' if photo else '.mp4'))
        subprocess.run(['ffmpeg','-v','error','-f','lavfi','-i',f'testsrc2=size={128+i*4}x96:rate=12',*options,str(target)],check=True)
        b=target.read_bytes()
        cluster=128+32*i
        assert len(b)<32*4096
        raw[cluster*4096:cluster*4096+len(b)]=b
        if i==10: bitmap[cluster//8]|=1<<(cluster%8)
        else: expected.append(hashlib.sha256(b).hexdigest())
    write(6,'$Bitmap',attrs=[resident(0x80,bytes(bitmap),2)])
    path=work/'raw.img'
    path.write_bytes(raw)
    layouts=json.loads(subprocess.check_output([sys.argv[1],'ntfs-formatted',path]))
    files=[f for l in layouts for f in l['candidates']]
    assert all(f['path'] is None and f['origin']=='anonymous_content' for f in files)
    assert sorted(f['sha256'] for f in files)==sorted(expected)
    print('Anonymous free-space extraction: 5 JPEG, 5 MP4 hashes matched; 1 allocated decoy excluded.')
