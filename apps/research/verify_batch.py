"""Re-read a DiskOtter export without accessing the source. Python 3.10+."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import stat
import sys


def check(ok):
    if not ok:
        raise ValueError('invalid path, file or report')


def direct(path):
    info=path.lstat()
    check(not stat.S_ISLNK(info.st_mode) and not getattr(info,'st_file_attributes',0)&0x400)
    return info


def load(path,limit):
    info=direct(path)
    check(stat.S_ISREG(info.st_mode) and info.st_size<=limit)
    with path.open('rb') as f:
        value=json.loads(f.read(limit+1))
    check(value['version']==1)
    return value


def verify(root):
    info=direct(root)
    check(stat.S_ISDIR(info.st_mode))
    root=root.resolve(strict=True)
    items=load(root/'DiskOtter-selection.json',32768)['selection']
    check(isinstance(items,list) and 1<=len(items)<=1000)
    check(all(type(i) is int and 0<=i<20000 for i in items) and items==sorted(set(items)))
    files=load(root/'DiskOtter-verified.json',16<<20)['files']
    check(len(items)==len(files))
    failed=[]
    total=0
    for index,entry in zip(items,files):
        check(entry['item']==index and entry['verification']=='copy_matches_selected_bytes')
        check(re.fullmatch('[a-f0-9]{64}',entry['sha256']))
        parts=re.split(r'[/\\]',entry['relative_output'])
        check(1<=len(parts)<=129 and parts[-1].startswith(f'{index+1:05}-'))
        check(all(re.fullmatch('d-[0-9a-f]{10}-.*',part) for part in parts[:-1]))
        target=root
        try:
            for part in parts:
                check(part not in ('','.','..') and ':' not in part)
                target=target/part
                leaf=direct(target)
                check(leaf.st_dev==info.st_dev)
            check(stat.S_ISREG(leaf.st_mode) and leaf.st_nlink==1)
            check(target.resolve(strict=True).is_relative_to(root))
            check(leaf.st_size==int(entry['bytes']))
            digest=hashlib.sha256()
            with target.open('rb') as file:
                snapshot=os.fstat(file.fileno())
                check(os.path.samestat(snapshot,leaf))
                for chunk in iter(lambda:file.read(1<<20),b''):
                    digest.update(chunk)
                check(snapshot.st_mtime_ns==os.fstat(file.fileno()).st_mtime_ns)
            check(digest.hexdigest()==entry['sha256'])
            total+=leaf.st_size
        except (OSError,ValueError):
            failed.append(index)
    return {'items':len(items),'failed_items':failed,'bytes_matching_report':total,
            'proof_of_original_content':False}


if __name__=='__main__':
    parser=argparse.ArgumentParser(description='Check local batch copies against an existing report')
    parser.add_argument('folder',type=Path)
    try:
        result=verify(parser.parse_args().folder)
        print(json.dumps(result))
        sys.exit(int(bool(result['failed_items'])))
    except (KeyError,OSError,TypeError,ValueError):
        raise SystemExit('Cannot validate this batch. Keep the files and check the report.') from None
