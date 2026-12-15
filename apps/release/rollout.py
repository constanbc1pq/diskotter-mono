"""Explicit local release operations. No downloader, telemetry or unattended launches."""
import argparse,hashlib,json,os,subprocess,tempfile,shutil
from pathlib import Path
from uuid import UUID
from manage import ROOT,Releases,read,check,digest

def selected(config,cohort,build):
    percent=config['rollout_percent']
    check(type(percent) is int and 0<=percent<=100 and UUID(cohort).version==4)
    material=b'DiskOtter/rollout/v1'+UUID(cohort).bytes+build.to_bytes(8,'big')
    return int.from_bytes(hashlib.sha256(material).digest()[:8],'big')%100<percent

def replace_verified(versions,installed,build):
    check(installed.name=='DiskOtter.exe' and installed.is_file() and not installed.is_symlink())
    versions.verify_platform(installed,versions.thumb)
    source=versions.validate(build)
    parent=installed.parent
    # Replacement is on one volume. Never edit stored sessions or the staged original.
    with tempfile.TemporaryDirectory(dir=parent) as d:
        pending=Path(d)/installed.name
        shutil.copyfile(source,pending)
        check(versions.verify(pending,source.with_name('release.json'))==build)
        os.replace(pending,installed)
    check(digest(installed)==digest(source))

def activate(versions,installed,rollback=False):
    state=read(versions.state)
    current=state['current']
    target=state['previous'] if rollback else current
    check(type(target) is int)
    known=[current,state.get('previous')]
    check(any(digest(versions.validate(b))==digest(installed) for b in known if b))
    replace_verified(versions,installed,target)
    if rollback:
        versions.rollback()
    return target

def pause(config):
    # This server-only operation changes no receipt, key, existing order or task.
    obj=read(config)
    obj.update(enable_pilot=False,enable_new_test_orders=False)
    with tempfile.NamedTemporaryFile(dir=config.parent,delete=False) as out:
        out.write(json.dumps(obj,indent=2).encode())
        out.flush()
        os.fsync(out.fileno())
    os.replace(out.name,config)

def main():
    p=argparse.ArgumentParser()
    p.add_argument('operation',choices=['check-installer','install','activate','rollback','pause'])
    p.add_argument('--directory',type=Path)
    p.add_argument('--installer',type=Path)
    p.add_argument('--manifest',type=Path)
    p.add_argument('--cohort')
    a=p.parse_args()
    if a.operation=='pause':
        pause(ROOT/'config/merchant.local.json')
        print('New orders paused. Reconciliation remains available.')
        return
    config=read(ROOT/'config/public.json')
    versions=Releases(a.directory,config)
    if a.operation in ('check-installer','install'):
        build=versions.verify(a.installer,a.manifest,'installer')
        if a.operation=='install':
            check(selected(config,a.cohort,build))
            if versions.state.exists():
                check(build>read(versions.state)['highest'])
            subprocess.run([a.installer.resolve()],check=True)
        print('Verified installer build',build)
        return
    if a.operation=='activate':
        check(selected(config,a.cohort,read(versions.state)['current']))
    installed=Path(os.environ['LOCALAPPDATA'])/'Programs'/'DiskOtter'/'DiskOtter.exe'
    print('Selected build',activate(versions,installed,a.operation=='rollback'))

if __name__=='__main__':
    try:
        main()
    except Exception:
        raise SystemExit('Release action was not confirmed. Check the staged versions and installed digest.') from None
