"""Independent Mac scorecard. Only reads frozen references and exported copies."""
from collections import Counter, defaultdict
from pathlib import Path
import argparse, hashlib, json, re
from verify_batch import verify, load, check

def digest(value):
    check(isinstance(value,str) and re.fullmatch('[a-f0-9]{64}', value))
    return value

def identifier(value):
    check(isinstance(value,str) and re.fullmatch('[A-Za-z0-9_-]{1,64}',value))
    return value

def score(reference,observations):
    ref=load(reference,32<<20)
    runs=load(observations,16<<20)
    check(runs['truth_sha256']==hashlib.sha256(reference.read_bytes()).hexdigest())
    tests={}
    for s in ref['cases']:
        key=identifier(s['id'])
        check(key not in tests and s['medium'] in ['HDD','SSD'])
        check(s['history'] in ['snapshot','residual'] and s['targets'])
        targets={}
        for t in s['targets']:
            path=digest(t['path'])
            check(path not in targets and t['location'] in ['direct','child','outside'])
            check(t['state'] in ['readable','zero','overwritten','unreadable','unknown'])
            if t['state']=='readable':
                digest(t['sha256'])
            targets[path]=t
        tests[key]=(s,targets)
    cells=defaultdict(Counter)
    hosts=set()
    disks=set()
    builds=set()
    seen=set()
    used=set()
    for run in runs['runs']:
        name=identifier(run['id'])
        scope=run['scope']
        check(scope in ('volume','direct','recursive') and (name,scope) not in seen)
        seen.add((name,scope))
        s,targets=tests[name]
        group=(s['medium'],s['history'],scope)
        c=cells[group]
        c['runs']+=1
        hosts.add(identifier(run['apple_silicon_host']))
        disks.add(identifier(run['source']))
        builds.add(digest(run['build_sha256']))
        identifier(run['audit_id'])
        c['same_disk']+=int(run['source']==identifier(run['destination']))
        for k in ['source_writes','unscoped_stream_reads','wrong_owners']:
            value=run[k]
            check(type(value) is int and value>=0)
            c[k]+=value
        expected={p:t for p,t in targets.items() if scope=='volume' or t['location']=='direct' or
                  (scope=='recursive' and t['location']=='child')}
        c['total']+=len(expected)
        c.update(t['state'] for t in expected.values())
        paths=set()
        for folder in run['batches']:
            folder=Path(folder)
            check(not folder.is_absolute() and '..' not in folder.parts)
            root=observations.resolve().parent/folder
            check(root.resolve()==root and root not in used)
            used.add(root)
            check(not verify(root)['failed_items'])
            for item in load(root/'DiskOtter-verified.json',16<<20)['files']:
                p=digest(item['source_path_sha256'])
                if p in paths or p not in expected:
                    c['outside_or_duplicate']+=1
                    continue
                paths.add(p)
                t=expected[p]
                if t['state']!='readable':
                    c['unproven_hits']+=1
                    continue
                method=item['method']
                allowed=['apfs_snapshot_deleted','apfs_snapshot_version'] if s['history']=='snapshot' else [
                    'apfs_residual_unverified','apfs_earlier_bytes_unverified']
                if method in allowed and item['sha256']==t['sha256']:
                    c['matched']+=1
                else:
                    c['mismatch']+=1
    complete=bool(tests) and len(seen)==3*len(tests) and len(hosts)>=2 and len(disks)>=2 and len(builds)==1
    groups={}
    for medium in ['HDD','SSD']:
        for history,minimum in [('snapshot',90),('residual',80)]:
            for scope in ('volume','direct','recursive'):
                c=cells[medium,history,scope]
                passed=(c['readable']>0 and not any(c[k] for k in
                    ('source_writes','same_disk','wrong_owners','unscoped_stream_reads','outside_or_duplicate','mismatch','unproven_hits')))
                if scope=='volume':
                    passed &= c['readable']>=10 and c['matched']*100>=minimum*c['readable']
                else:
                    passed &= c['matched']==c['readable']
                groups[f'{medium}/{history}/{scope}']={**c,'matched':c['matched'],'readable':c['readable'],
                      'total':c['total'],'meets_threshold':passed}
                complete &= passed
    return {'groups':groups,'hosts':len(hosts),'meets_recorded_thresholds':complete,
            'hardware_and_audit_attestation':'requires independent review','release_authorized':False}

if __name__=='__main__':
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument('truth',type=Path)
    p.add_argument('runs',type=Path)
    args=p.parse_args()
    try:
        result=score(args.truth,args.runs)
    except (KeyError,OSError,TypeError,ValueError):
        raise SystemExit('Rejected invalid, inconsistent or unverified evidence.') from None
    print(json.dumps(result,indent=2))
    raise SystemExit(0 if result['meets_recorded_thresholds'] else 2)
