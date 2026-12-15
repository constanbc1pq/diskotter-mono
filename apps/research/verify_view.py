"""Rehash the approved image and a sealed set of original payloads on separate accounts."""
import argparse,csv,hashlib,json
from pathlib import Path
from field import require,sha

def verify(table,root,column):
    seen=set()
    errors=[]
    total=0
    hashes=set()
    with table.open(encoding='utf-8-sig',newline='') as f:
        for row in csv.DictReader(f):
            if 'consent' in row and row['consent']!='1':
                continue
            key=row['case_id']
            require(key not in seen and key and all(c.isalnum() or c in '_-' for c in key),'case label')
            seen.add(key)
            value=row[column]
            if column=='original_sha256' and not value and row.get('incident')=='interrupted':
                continue
            path=root/key
            if not path.is_file() or path.is_symlink() or sha(path)!=value:
                errors.append(key)
            elif value not in hashes:
                hashes.add(value)
                total+=path.stat().st_size
    return dict(table=sha(table),cases=len(seen),distinct_verified=len(hashes),distinct_bytes=total,
                rejected=errors,complete=bool(hashes) and not errors)

if __name__=='__main__':
    p=argparse.ArgumentParser()
    p.add_argument('table',type=Path)
    p.add_argument('fixtures',type=Path)
    p.add_argument('--originals',action='store_true')
    a=p.parse_args()
    result=verify(a.table,a.fixtures,'original_sha256' if a.originals else 'source_sha256')
    print(json.dumps(result,indent=2))
    raise SystemExit(0 if result['complete'] else 1)
