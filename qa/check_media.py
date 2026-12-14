"""Compare packet offsets to FFprobe and generate a normalized native reference."""
import sys, subprocess, json
from pathlib import Path

folder=Path(sys.argv[1])
exe=Path(sys.argv[2])
def run(cmd,path):
    return json.loads(subprocess.check_output([exe,cmd,path],timeout=10))

rows=json.loads((folder/'expected.json').read_text())
assert len(rows)==100 and sum(r['group']=='normal' for r in rows)==40
reports={}
packets=0
for row in rows:
    path=folder/row['name']
    report=run('inspect',path)
    assert report['checks']['structure']==row['expected'], (row['name'],report)
    assert report['checks']['decode']=='unchecked'
    assert int(report['coverage']['bytes_read'])<=64<<20
    if row['group']=='normal':
        assert run('packets',path)==row['packets'], row['name']
        packets+=len(row['packets'])
    reports[row['name']]=report
(folder/'native.json').write_text(json.dumps(reports,sort_keys=True))
print('100 native reports, 40 FFprobe controls,',packets,'packet extents OK')

# Widen the last (single-track, tail moov) movie without moving the mdat.
def extended(boxes):
    result=b''
    while boxes:
        n=int.from_bytes(boxes[:4],'big')
        assert 8<=n<=len(boxes)
        tag,body=boxes[4:8],boxes[8:n]
        boxes=boxes[n:]
        if tag in [b'moov',b'trak',b'mdia',b'minf',b'stbl']:
            body=extended(body)
        if tag==b'stco':
            tag=b'co64'
            body=body[:8]+b''.join(b'\0'*4+body[j:j+4] for j in range(8,len(body),4))
        if tag==b'ftyp':
            body=b'qt  '+body[4:]
        if tag==b'moov':
            result+=b'\0\0\0\1moov'+(16+len(body)).to_bytes(8,'big')+body
        else:
            result+=(8+len(body)).to_bytes(4,'big')+tag+body
    return result
control=folder/'extended.mov'
payload=extended((folder/'normal-00.mp4').read_bytes())
assert b'co64' in payload
if not control.exists():
    with control.open('xb') as f: f.write(payload)
assert control.read_bytes()==payload
assert run('inspect',control)['container']=='MOV'
assert run('packets',control)==rows[0]['packets']
print('extended moov, MOV brand and co64 OK')
