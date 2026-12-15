"""Operator tool to stage and select verified Windows binaries. No auto-execution."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import struct
import subprocess
import tempfile

from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey, Ed25519PublicKey

ROOT = Path(__file__).resolve().parents[2]
LIMIT = 256 << 20


def check(value):
    if not value:
        raise ValueError('invalid or unsupported release')


def signature_input(build, schema, sha, kind="update"):
    check(kind in ('update','installer'))
    return ('diskotter/'+kind+'/windows-x64/v1\0').encode() + struct.pack('>QB',build,schema) + bytes.fromhex(sha)


def digest(path):
    check(not path.is_symlink() and path.is_file() and 0 < path.stat().st_size <= LIMIT)
    with path.open('rb') as file:
        return hashlib.file_digest(file,'sha256').hexdigest()


def sign(exe, build, seed, kind="update"):
    check(type(build) is int and build>0 and len(seed)==32 and any(seed))
    sha=digest(exe)
    sig=Ed25519PrivateKey.from_private_bytes(seed).sign(signature_input(build,1,sha,kind))
    return dict(kind=kind,build=build,minimum_session=1,sha256=sha,signature=sig.hex())


def publisher(exe, thumbprint):
    check(os.name=='nt' and len(thumbprint)==40 and all(c in '0123456789ABCDEFabcdef' for c in thumbprint))
    ps=Path(os.environ['SystemRoot'])/'System32/WindowsPowerShell/v1.0/powershell.exe'
    cmd="""$ErrorActionPreference='Stop'
    $r=Get-AuthenticodeSignature -LiteralPath $env:DISKOTTER_PACKAGE
    if ($r.Status -ne 'Valid' -or $r.SignerCertificate.Thumbprint -ne $env:DISKOTTER_PUBLISHER) { exit 1 }"""
    subprocess.run([ps,'-NonInteractive','-NoProfile','-Command',cmd],
                   env=dict(os.environ,DISKOTTER_PACKAGE=str(exe.resolve()),DISKOTTER_PUBLISHER=thumbprint),
                   capture_output=True,check=True,timeout=30)


def read(path):
    check(path.is_file() and not path.is_symlink() and path.stat().st_size<=4096)
    return json.loads(path.read_bytes())


class Releases:
    def __init__(self, directory, config, verify_platform=publisher):
        self.root=directory
        self.key=Ed25519PublicKey.from_public_bytes(bytes.fromhex(config['update_verification_key_hex']))
        self.thumb=config['windows_publisher_thumbprint']
        self.verify_platform=verify_platform
        self.root.mkdir(exist_ok=True,parents=True)
        check(not self.root.is_symlink())
        self.state=self.root/'versions.json'

    def verify(self, exe, manifest, kind="update"):
        m=read(manifest)
        check(m.get('kind','update')==kind)
        build=m['build']
        check(type(build) is int and build>0 and m['minimum_session']==1)
        sha=digest(exe)
        check(sha==m['sha256'])
        self.key.verify(bytes.fromhex(m['signature']),signature_input(build,1,sha,kind))
        self.verify_platform(exe,self.thumb)
        return build

    def validate(self, build):
        check(type(build) is int and build>0)
        path=self.root/str(build)
        check(not path.is_symlink())
        exe=path/'DiskOtter.exe'
        check(self.verify(exe,path/'release.json')==build)
        return exe

    def commit(self, data):
        with tempfile.NamedTemporaryFile(dir=self.root,delete=False) as handle:
            handle.write(json.dumps(data).encode())
            handle.flush()
            os.fsync(handle.fileno())
        Path(handle.name).replace(self.state)

    def stage(self, source, manifest):
        old=read(self.state) if self.state.exists() else dict(current=None,highest=0)
        if old['current']:
            self.validate(old['current'])
        with tempfile.TemporaryDirectory(dir=self.root) as scratch:
            candidate=Path(scratch)/'staged'
            candidate.mkdir()
            digest(source)
            read(manifest)
            exe=candidate/'DiskOtter.exe'
            meta=candidate/'release.json'
            shutil.copyfile(source,exe)
            shutil.copyfile(manifest,meta)
            build=self.verify(exe,meta)
            check(build>old['highest'])
            target=self.root/str(build)
            if target.exists():
                # Recover an interrupted move only when signed content agrees.
                check(digest(self.validate(build))==digest(exe))
            else:
                candidate.rename(target)
        selected=self.validate(build)
        self.commit(dict(current=build,previous=old['current'],highest=build))
        return selected

    def rollback(self):
        old=read(self.state)
        selected=self.validate(old['previous'])
        self.commit(dict(current=old['previous'],previous=None,highest=old['highest']))
        return selected


if __name__=='__main__':
    p=argparse.ArgumentParser()
    p.add_argument('operation',choices=['sign','stage','rollback','current'])
    p.add_argument('--source',type=Path)
    p.add_argument('--manifest',type=Path)
    p.add_argument('--kind',choices=['update','installer'],default='update')
    p.add_argument('--build',type=int)
    p.add_argument('--directory',type=Path)
    args=p.parse_args()
    try:
        if args.operation=='sign':
            private=read(ROOT/'config/release.local.json')
            data=sign(args.source,args.build,bytes.fromhex(private['update_seed_hex']),args.kind)
            config=read(ROOT/'config/public.json')
            public=Ed25519PublicKey.from_public_bytes(bytes.fromhex(config['update_verification_key_hex']))
            public.verify(bytes.fromhex(data['signature']),signature_input(args.build,1,data['sha256'],args.kind))
            publisher(args.source,config['windows_publisher_thumbprint'])
            with args.manifest.open('x') as file:
                json.dump(data,file)
        else:
            versions=Releases(args.directory,read(ROOT/'config/public.json'))
            if args.operation=='stage':
                print(versions.stage(args.source,args.manifest))
            elif args.operation=='rollback':
                print(versions.rollback())
            else:
                print(versions.validate(read(versions.state)['current']))
    except Exception:
        raise SystemExit('Version could not be verified or selected.') from None
