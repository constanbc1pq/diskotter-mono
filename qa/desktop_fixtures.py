"""Create fixed-name debug test inputs without touching user media."""
from pathlib import Path
p=Path('qa/generated')
p.mkdir(exist_ok=True)
img=bytearray(65536)
img[3:11]=b'NTFS    '
img[512:526]=b'PRIVATE_MARKER'
for file,data in [('PRIVATE_MARKER.img',img),('PRIVATE_MARKER.mp4',b'\0\0\0\0mdatPRIVATE_MARKER')]:
    path=p/file
    if path.exists():
        assert path.read_bytes()==data
    else:
        with path.open('xb') as f: f.write(data)

# Tiny NTFS workflow covering a deleted record and an older table in one image.
from ntfs.fixtures import filesystem, resident, put, SIZE, MFT
raw=bytearray(SIZE)
for where in [MFT,512*1024]:
    write=filesystem(raw,4096,where)
    write(6,'$Bitmap',attrs=[resident(0x80,bytes(256),2)])
    write(33,'sample.txt',attrs=[resident(0x80,b'local preview',2)])
    if where!=MFT:put(raw,where+33*1024+22,'H',0)
file=p/'PRIVATE_MARKER_NTFS.img'
if file.exists():assert file.read_bytes()==raw
else:
    with file.open('xb') as f:f.write(raw)


import subprocess, sys
subprocess.run([sys.executable,'qa/ntfs/folder_fixture.py',p/'FOLDER.img'],check=True)

if sys.platform=='darwin':
    from apple_fixtures import create
    apple=p/'APPLE.img'
    data,_=create(True,False)
    if apple.exists():
        assert apple.read_bytes()==data
    else:
        with apple.open('xb') as f:
            f.write(data)
