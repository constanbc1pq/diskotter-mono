"""Create transient MBR and GPT wrappers over a frozen BASE volume. Verify identical manifests."""
import json,struct,zlib
import tempfile
from pathlib import Path
import sys
from audit import audit,sha
import subprocess

def wrapped(volume,gpt):
    sectors=len(volume)//512
    disk=bytearray(len(volume)+(2048+34)*512)
    disk[2048*512:2048*512+len(volume)]=volume
    disk[510:512]=b'\x55\xaa'
    disk[450]=0xee if gpt else 7
    struct.pack_into('<II',disk,454,1 if gpt else 2048,len(disk)//512-1 if gpt else sectors)
    if gpt:
        entries=bytearray(128*128)
        entries[:16]=bytes.fromhex('a2a0d0ebe5b9334487c068b6b72699c7')
        entries[16:32]=bytes(range(16))
        struct.pack_into('<QQ',entries,32,2048,2048+sectors-1)
        last=len(disk)//512-1
        for current,other,offset in [(1,last,2),(last,1,last-32)]:
            disk[offset*512:offset*512+len(entries)]=entries
            h=bytearray(92)
            struct.pack_into('<8sIIIIQQQQ16sQIII',h,0,b'EFI PART',65536,92,0,0,current,other,34,last-33,
                             bytes(range(16)),offset,128,128,zlib.crc32(entries))
            struct.pack_into('<I',h,16,zlib.crc32(h))
            disk[current*512:current*512+92]=h
    return disk

def test(root,exe):
    keys=(root/'scorer').resolve()
    answers=json.loads((keys/'answers.json').read_text())
    base=[r for r in answers['rows'] if r['group']=='BASE']
    expected={(r['path'],r['sha256']) for r in base}
    volume=(root/'inputs'/(base[0]['image']+'.img')).read_bytes()
    policy='(version 1)(allow default)(deny network*)(deny file-write*)(deny file-read* (subpath '+json.dumps(str(keys))+'))'
    with tempfile.TemporaryDirectory() as temp:
        p=Path(temp)/'wrapper.img'
        def run(b):
            p.write_bytes(b)
            proc=subprocess.run(['sandbox-exec','-p',policy,exe,'ntfs-index',p],capture_output=True,timeout=20)
            assert sha(p.read_bytes())==sha(b)
            return proc
        for gpt in (False,True):
            disk=wrapped(volume,gpt)
            r=run(disk)
            assert r.returncode==0 and {(e['path'],e['sha256']) for e in json.loads(r.stdout)}==expected
            print('GPT' if gpt else 'MBR','wrapper 80/80')
            if gpt:
                disk[1024+21]^=1
                assert run(disk).returncode!=0
        torn=bytearray(volume)
        torn[base[0]['slot']+510]^=1
        assert run(torn).returncode!=0
        print('Invalid GPT CRC and torn FILE rejected')
if __name__=='__main__':test(Path(sys.argv[1]),sys.argv[2])
