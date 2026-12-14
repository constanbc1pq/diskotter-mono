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
