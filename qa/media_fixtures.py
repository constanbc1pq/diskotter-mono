"""Manufacture owned, deterministic short test clips. Never reads a user file."""
import hashlib
import json
from pathlib import Path
import subprocess
import sys


def encode(path, i, small):
    size = '96x64' if small else ['320x180', '352x198', '384x216'][i % 3]
    args = ['ffmpeg', '-nostdin', '-loglevel', 'error', '-f', 'lavfi', '-i',
            f'testsrc2=size={size}:rate={12+i%5},hue=h={i*7}']
    if i % 3:
        args += ['-f', 'lavfi', '-i', f'sine=frequency={500+i*3}', '-c:a', 'aac']
    args += ['-t', str(1+i/100), '-c:v', 'libx264', '-threads:v', '1', '-g', '10',
             '-pix_fmt', 'yuv420p', '-preset', 'ultrafast']
    if i % 2:
        args += ['-movflags', '+faststart']
    subprocess.run([*args, path], check=True)
    return path.read_bytes()


def reference(path):
    data = subprocess.check_output(['ffprobe','-v','error','-of','json','-show_packets',
                                    '-show_entries','packet=stream_index,pos,size',path])
    return sorted([int(p['stream_index']),int(p['pos']),int(p['size'])]
                  for p in json.loads(data)['packets'])


def generate(folder):
    folder.mkdir(parents=True, exist_ok=False)
    rows = []
    for group, n, expected in [('normal',40,'structure_readable'), ('proxy',10,'structure_readable'),
                              ('truncated',20,'suspicious'),('mismatched',15,'suspicious'),
                              ('unknown',10,'unsupported'),('over_limit',5,'unchecked')]:
        for i in range(n):
            name = f'{group}-{i:02d}.mp4'
            p = folder / name
            if group in ('normal','proxy'):
                data = encode(p,i,group=='proxy')
            elif group=='unknown':
                data = bytes([0x41+i])*100
            elif group=='over_limit':
                # Sparse file with an out-of-budget movie table.
                data = b'\0\0\0\x10ftypisom\0\0\0\0'+(65*1024*1024+i).to_bytes(4,'big')+b'moov'
                with p.open('xb') as f:
                    f.write(data)
                    f.truncate(16+65*1024*1024+i)
            else:
                src = (folder/f'normal-{i:02d}.mp4').read_bytes()
                if group=='truncated':
                    data=src[:-11-i]
                else:
                    # A valid table from one file referring into another clip's metadata.
                    other=(folder/f'normal-{i+1:02d}.mp4').read_bytes()
                    off=src.index(b'stco')+12
                    data=src[:off]+other.index(b'ftyp').to_bytes(4,'big')+src[off+4:]
            if not p.exists():
                p.write_bytes(data)
            rows.append(dict(name=name,group=group,expected=expected,size=p.stat().st_size,
                             prefix_sha256=hashlib.sha256(data[:24]).hexdigest(),
                             packets=reference(p) if group=='normal' else []))
    (folder/'expected.json').write_text(json.dumps(rows))
    print('generated',len(rows),'cases')


if __name__=='__main__':
    generate(Path(sys.argv[1]))

