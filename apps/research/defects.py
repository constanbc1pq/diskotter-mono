"""Replay isolated, authorized photo/document fixtures without copying contents into the report."""
import argparse,json,subprocess
from pathlib import Path
from field import require,rows,sha,unique

def replay(root,exe,fixtures):
    errors=[]
    seen=set()
    hashes=set()
    types=set()
    for r in rows(root,'defects'):
        case=r['case_id']
        unique(seen,case)
        unique(hashes,r['sha256'])
        f=fixtures/case
        require(sha(f)==r['sha256'] and r['family'] in ('jpeg','docx','xlsx') and r['damage'] in
            ('truncated','missing_part','proxy','wrong_link','thumbnail_only','healthy'),'fixture identity')
        require(r['expected'] in ('reject','structure','decoded'),'reference level')
        try:
            raw=subprocess.run([exe.resolve(),'check-file',f.resolve()],timeout=45,check=True,
                                capture_output=True,stdin=subprocess.DEVNULL)
            data=json.loads(raw.stdout)
            level={'image_decoded':'decoded','required_parts_checked':'structure'}.get(data['result'],'reject')
            reason=data.get('detail') or data['result']
        except (subprocess.SubprocessError,KeyError,ValueError):
            reason='worker_failure'
            level='error'
        if r['damage']!='healthy':
            types.add(r['damage'])
        if level!=r['expected'] or r['damage']!='healthy':
            errors.append(dict(case_id=case,family=r['family'],damage=r['damage'],reason=reason,
                          mismatch=level!=r['expected'],false_accept=r['expected']=='reject' and level in ('decoded','structure')))
    damaged=sum(r['damage']!='healthy' for r in errors)
    return dict(build=sha(exe),tested=len(seen),damaged=damaged,archive=errors,
        review_ready=damaged>=30 and {'truncated','missing_part','proxy'}<=types and not any(r['mismatch'] for r in errors))
if __name__=='__main__':
    p=argparse.ArgumentParser()
    for name in ('root','exe','fixtures'):
        p.add_argument(name,type=Path)
    a=p.parse_args()
    print(json.dumps(replay(a.root,a.exe,a.fixtures),indent=2))
