"""Apple Silicon preview builder and operator-controlled, signed installation lifecycle."""
import argparse
import hashlib
import json
import os
import plistlib
from pathlib import Path
import re
import shutil
import subprocess
import tempfile
import zipfile

ROOT=Path(__file__).resolve().parents[2]
APP='app.diskotter.desktop'
READER='app.diskotter.reader'
BUNDLE='DiskOtter.app'
CONFIG=json.loads((ROOT/'config/public.json').read_text())
TEAM=CONFIG['apple_team_id']

def require(ok):
    if not ok:
        raise ValueError('Missing credentials, invalid artifact or unverified installation state.')

def run(*cmd):
    subprocess.run(cmd,check=True,cwd=ROOT)

def digest(file):
    require(file.is_file() and not file.is_symlink() and 0<file.stat().st_size<512<<20)
    with file.open('rb') as f:
        return hashlib.file_digest(f,'sha256').hexdigest()

def message(build,sha):
    require(type(build) is int and 0<build<2**63 and re.fullmatch('[a-f0-9]{64}',sha))
    return b'diskotter/update/macos-arm64/v1\0'+build.to_bytes(8,'big')+bytes.fromhex(sha)

def verify_archive(archive):
    from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PublicKey
    data=json.loads(archive.with_suffix('.json').read_bytes())
    require(data['platform']=='macos-arm64' and digest(archive)==data['sha256'])
    key=Ed25519PublicKey.from_public_bytes(bytes.fromhex(CONFIG['update_verification_key_hex']))
    key.verify(bytes.fromhex(data['signature']),message(data['build'],data['sha256']))
    return data['build']

def reader(app):
    return app/'Contents/Library/LaunchServices'/READER

def verify_app(app):
    require(re.fullmatch('[A-Z0-9]{10}',TEAM) and app.is_dir() and not app.is_symlink())
    for target,identifier in [(reader(app),READER),(app,APP)]:
        req=f'anchor apple generic and identifier "{identifier}" and certificate leaf[subject.OU] = "{TEAM}" and certificate 1[field.1.2.840.113635.100.6.2.6] exists and certificate leaf[field.1.2.840.113635.100.6.1.13] exists'
        run('codesign','--verify','--strict','-R='+req,target)
        meta=subprocess.check_output(['codesign','-dv','--verbose=4',target],stderr=subprocess.STDOUT)
        require(b'runtime' in meta)
    run('xcrun','stapler','validate',app)
    run('spctl','--assess','--type','execute',app)
    data=plistlib.loads((app/'Contents/Info.plist').read_bytes())
    require(data['CFBundleIdentifier']==APP and data['CFBundleExecutable']=='DiskOtter')
    return int(data['CFBundleVersion'])

def pack(app,archive):
    run('ditto','-c','-k','--keepParent','--norsrc',app,archive)

def build_preview(out,build,signed):
    require(type(build) is int and 0<build<2**63)
    out.mkdir(parents=True,exist_ok=True)
    archive=out/f'DiskOtter-macOS-arm64-{build}.zip'
    if signed:
        require(not archive.exists() and not archive.with_suffix('.json').exists())
        private=json.loads((ROOT/'config/release.local.json').read_bytes())
        identity=private['developer_id_identity']
        profile=private['notary_keychain_profile']
        require(re.fullmatch('[A-Z0-9]{10}',TEAM) and identity.startswith('Developer ID Application: ') and profile)
        from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
        key=Ed25519PrivateKey.from_private_bytes(bytes.fromhex(private['update_seed_hex']))
        require(key.public_key().public_bytes_raw().hex()==CONFIG['update_verification_key_hex'])
    else:
        require(not TEAM and not CONFIG['mac_purchase_enabled'] and CONFIG['mac_export_policy']=='preview')
        identity='-'
    run('cargo','build','--locked','--release','--manifest-path','apps/desktop/Cargo.toml')
    with tempfile.TemporaryDirectory(dir=out) as tmp:
        app=Path(tmp)/(BUNDLE if signed else 'DiskOtter Preview.app')
        root=app/'Contents'
        exe=root/'MacOS/DiskOtter'
        exe.parent.mkdir(parents=True)
        shutil.copy2(ROOT/'apps/desktop/target/release/diskotter-desktop',exe)
        run('lipo',exe,'-verify_arch','arm64')
        version=json.loads((ROOT/'apps/desktop/tauri.conf.json').read_bytes())['version']
        info=dict(CFBundleIdentifier=APP,CFBundleVersion=str(build),CFBundleName=app.stem,CFBundleExecutable='DiskOtter',
                  CFBundleShortVersionString=version,CFBundlePackageType='APPL',LSMinimumSystemVersion='13.0',
                  NSHighResolutionCapable=True,NSRemovableVolumesUsageDescription='Read selected external media and save verified copies on another disk.',
                  NSDocumentsFolderUsageDescription='Read a selected file or backup folder.',
                  NSDownloadsFolderUsageDescription='Read the selected local image or backup.',
                  NSDesktopFolderUsageDescription='Read a selected local copy.')
        info.update(CFBundleDevelopmentRegion='en',CFBundleLocalizations=['en','zh-Hans'])
        (root/'Info.plist').write_bytes(plistlib.dumps(info))
        # These prompts belong to macOS and follow its per-app language.
        chinese=dict(NSRemovableVolumesUsageDescription='读取所选外接设备，并将已核验的副本保存到另一块磁盘。',
                     NSDocumentsFolderUsageDescription='读取你选择的文件或备份文件夹。',
                     NSDownloadsFolderUsageDescription='读取你选择的本地镜像或备份。',
                     NSDesktopFolderUsageDescription='读取你选择的本地副本。')
        for locale,labels in [('en',{k:info[k] for k in chinese}),('zh-Hans',chinese)]:
            path=root/'Resources'/(locale+'.lproj')/'InfoPlist.strings'
            path.parent.mkdir(parents=True,exist_ok=True)
            path.write_bytes(plistlib.dumps(labels))
            run('plutil','-lint',path)
        if signed:
            helper=reader(app)
            helper.parent.mkdir(parents=True)
            run('xcrun','clang','-arch','arm64','-mmacosx-version-min=13','-fobjc-arc','-fblocks','-O2',
                '-DOTTER_SERVICE=1',f'-DOTTER_TEAM="{TEAM}"','crates/macread/native/Reader.m',
                '-framework','AppKit','-framework','Foundation','-framework','DiskArbitration','-framework','IOKit','-o',helper)
            daemon=root/'Library/LaunchDaemons'/(READER+'.plist')
            daemon.parent.mkdir(parents=True)
            daemon.write_bytes(plistlib.dumps(dict(Label=READER,BundleProgram=str(helper.relative_to(app)),
                MachServices={READER:True},ProcessType='Background')))
            run('codesign','--force','--timestamp','--options','runtime','--identifier',READER,'--sign',identity,helper)
        run('codesign','--force','--timestamp' if signed else '--timestamp=none','--options','runtime','--sign',identity,app)
        run('codesign','--verify','--strict','--deep',app)
        if signed:
            draft=Path(tmp)/'submission.zip'
            pack(app,draft)
            run('xcrun','notarytool','submit',draft,'--keychain-profile',profile,'--wait')
            run('xcrun','stapler','staple',app)
            require(verify_app(app)==build)
            pack(app,archive)
            sha=digest(archive)
            manifest=dict(platform='macos-arm64',build=build,sha256=sha,signature=key.sign(message(build,sha)).hex())
            archive.with_suffix('.json').write_text(json.dumps(manifest,indent=2))
            require(verify_archive(archive)==build)
        else:
            require(not (out/app.name).exists())
            app.rename(out/app.name)
            pack(out/app.name,archive)
        print(digest(archive),archive.name)

def manage(action,root,archive):
    require(root.is_absolute() and root.resolve()==root and root.is_dir())
    live=root/BUNDLE
    backup=root/'DiskOtter Previous.app'
    require(not live.is_symlink() and not backup.is_symlink())
    current=verify_app(live) if live.exists() else 0
    previous=verify_app(backup) if backup.exists() else 0
    with tempfile.TemporaryDirectory(dir=root) as tmp:
        temp=Path(tmp)
        candidate=temp/BUNDLE
        if action=='install':
            require(archive and archive.is_file())
            src=temp/'update.zip'
            shutil.copyfile(archive,src)
            shutil.copyfile(archive.with_suffix('.json'),src.with_suffix('.json'))
            build=verify_archive(src)
            require(build>max(current,previous))
            with zipfile.ZipFile(src) as z:
                require(sum(i.file_size for i in z.infolist())<512<<20)
                for i in z.infolist():
                    require(i.filename.startswith(BUNDLE+'/') and '..' not in Path(i.filename).parts
                            and (i.external_attr>>16)&0o170000!=0o120000)
            run('ditto','-x','-k',src,temp)
            require(verify_app(candidate)==build)
        elif action=='rollback':
            require(current and previous and previous<current)
            shutil.copytree(backup,candidate)
            require(verify_app(candidate)==previous)
        else:
            require(current)
        if current:
            run(live/'Contents/MacOS/DiskOtter','--unregister-reader')
        if action=='uninstall':
            live.rename(temp/'removed.app')
            if previous:
                backup.rename(temp/'former.app')
            return
        # Keep one verified fallback. An interrupted install can be retried
        # when only the backup exists. Never overwrite an unidentified bundle.
        if current:
            if previous:
                backup.rename(temp/'older.app')
            live.rename(backup)
        try:
            candidate.rename(live)
            verify_app(live)
        except Exception:
            if live.exists():
                live.rename(temp/'rejected.app')
            if current:
                backup.rename(live)
            raise

if __name__=='__main__':
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument('action',choices=['preview','release','install','rollback','uninstall','verify'])
    p.add_argument('directory',type=Path)
    p.add_argument('--archive',type=Path)
    p.add_argument('--build',type=int)
    args=p.parse_args()
    try:
        if args.action in ('preview','release'):
            build_preview(args.directory.absolute(),args.build,args.action=='release')
        elif args.action=='verify':
            print('Verified build',verify_app(args.directory))
        else:
            manage(args.action,args.directory.absolute(),args.archive)
    except (OSError,KeyError,ValueError,subprocess.CalledProcessError,TypeError):
        raise SystemExit('Mac operation stopped. Verify the build, signing configuration and application folder.') from None
