"""Exercise real release signatures. Platform certificate check is simulated."""
import json
from pathlib import Path
import secrets
import sys
import tempfile

from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
sys.path.insert(0,str(Path(__file__).resolve().parents[1]))
from apps.release.manage import Releases, read, sign
sys.path.insert(0,str(Path(__file__).resolve().parents[1]/'apps/release'))
from rollout import activate,selected,pause
from uuid import uuid4


with tempfile.TemporaryDirectory() as folder:
    root=Path(folder)
    key=secrets.token_bytes(32)
    public=Ed25519PrivateKey.from_private_bytes(key).public_key().public_bytes_raw().hex()
    cfg=dict(windows_publisher_thumbprint='',update_verification_key_hex=public)
    versions=Releases(root/'releases',cfg,lambda exe,thumb:None)
    src=root/'payload'
    manifest=root/'release.json'
    installed=root/'DiskOtter.exe'
    task=root/'DiskOtter-selection.json'
    original=b'{"version":1,"selection":[3]}'
    task.write_bytes(original)
    for build in (1,2):
        src.write_bytes(secrets.token_bytes(512))
        manifest.write_text(json.dumps(sign(src,build,key)))
        assert versions.stage(src,manifest).read_bytes()==src.read_bytes()
        if build==1:
            installed.write_bytes(src.read_bytes())
    cohort=str(uuid4())
    assert not selected({'rollout_percent':0},cohort,2)
    assert selected({'rollout_percent':100},cohort,2)
    assert activate(versions,installed)==2
    assert installed.read_bytes()==src.read_bytes()
    for mode in ('old','damaged','missing'):
        if mode=='damaged':
            src.write_bytes(b'bad')
        if mode=='missing':
            src.unlink()
        try:
            versions.stage(src,manifest)
            raise AssertionError(mode)
        except ValueError:
            pass
        assert read(versions.state)['current']==2
    assert activate(versions,installed,True)==1
    assert installed.read_bytes()==versions.validate(1).read_bytes()
    assert task.read_bytes()==original
    merchant=root/'test.json'
    merchant.write_text('{"enable_pilot":true,"enable_new_test_orders":true}')
    pause(merchant)
    assert not any(read(merchant).values())
    manifest.write_text(json.dumps(sign(installed,2,key,'installer')))
    assert versions.verify(installed,manifest,'installer')==2
    try:
        versions.verify(installed,manifest)
        raise AssertionError('installer as update')
    except ValueError:
        pass
    assert read(versions.state)['highest']==2
    print('Signature, damaged update, stale version, missing file and rollback passed. Publisher check simulated.')
