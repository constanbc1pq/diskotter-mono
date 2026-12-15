"""Only temporary generated data is used."""
import hashlib
import json
from pathlib import Path
import sys
import tempfile
sys.path.insert(0,str(Path(__file__).resolve().parents[1]))
from apps.research.verify_batch import verify

with tempfile.TemporaryDirectory() as tmp:
    root=Path(tmp)
    (root/'DiskOtter-selection.json').write_text(json.dumps(dict(version=1,selection=[0])))
    folder=root/'d-0123456789-test'
    folder.mkdir()
    path=folder/'00001-sample.txt'
    path.write_bytes(b'example')
    entry=dict(item=0,verification='copy_matches_selected_bytes',relative_output=str(path.relative_to(root)),
               bytes='7',sha256=hashlib.sha256(path.read_bytes()).hexdigest())
    (root/'DiskOtter-verified.json').write_text(json.dumps(dict(version=1,files=[entry])))
    assert verify(root)['bytes_matching_report']==7
    path.write_bytes(b'changed')
    assert verify(root)['failed_items']==[0]
    path.unlink()
    assert verify(root)['failed_items']==[0]
    if sys.platform!='win32':
        another=root/'other'
        another.write_bytes(b'example')
        path.symlink_to(another)
        assert verify(root)['failed_items']==[0]
    print('Readback, same-size edit, missing file and redirected path checked.')
