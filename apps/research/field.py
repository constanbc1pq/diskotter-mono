"""Independent operator tools. Keep truth and results outside the recovery account."""
import argparse
import csv
from collections import Counter, defaultdict
import hashlib
import json
from pathlib import Path
import re
from statistics import median

CAMERA=('delete','format','interleaved','interrupted','overwrite')
NTFS=('delete','format','direct','recursive')
SCHEMAS={
    'reference':'case_id config device firmware filesystem settings batch split kind media incident readable cluster path_token original_sha256 original_group allocation_sha256 source_sha256 clock_ref isolated consent',
    'observed':'case_id tool version copy_sha256 path_token elapsed_ms playable_ms missing_ms status risk outside_reads delivered',
    'defects':'case_id sha256 family damage expected',
    'interviews':'case_id consent cohort channel media incident kept attempted severity readable target recursive retest sample_permission quote_permission',
    'trial':'case_id consent version channel market intent environment paid confirmed refunded settled complaint support_minutes collected_minor refunded_minor fee_minor currency',
    'audit':'build group scenario device batch reviewer evidence_sha256 status source_writes source_changed escaped',
    'performance':'build medium reader gib trial phase mbps rss_bytes index_bytes first_ms hours growth_bounded outcome',
    'regression':'build config case_id start middle end audio proxy joins gaps delivery status',
    'incident':'build case_id category response recovered_seconds old_task_ok closed',
    'diagnoses':'case_id consent channel version language reason copy_outcome',
}
def require(test,why):
    if not test:
        raise ValueError(why)

def init(root):
    root.mkdir(parents=True,exist_ok=True)
    for key,header in SCHEMAS.items():
        dest=root/(key+'.csv')
        if not dest.exists():
            with dest.open('x',encoding='utf-8',newline='') as file:
                csv.writer(file).writerow(header.split())
    file=root/'events.jsonl'
    if not file.exists():
        file.touch(exist_ok=False)

def rows(root,name):
    with (root/(name+'.csv')).open(encoding='utf-8-sig',newline='') as file:
        data=csv.DictReader(file)
        require(data.fieldnames==SCHEMAS[name].split(),name+' columns')
        for n,r in enumerate(data,2):
            require(None not in r and None not in r.values(),f'{name} line {n}')
            if 'consent' in r and r['consent']!='1':
                continue
            require(all(re.fullmatch(r'[\w.+/-]{0,128}',v) for v in r.values()),f'{name} line {n}: use codes')
            if 'case_id' in r:
                require(re.fullmatch(r'[a-zA-Z0-9_-]{1,64}',r['case_id']),f'{name} ID at {n}')
            yield r

def sha(path):
    require(path.is_file() and not path.is_symlink(),'regular file required')
    with path.open('rb') as file:
        return hashlib.file_digest(file,'sha256').hexdigest()

def digest(s):
    return bool(re.fullmatch('[0-9a-f]{64}',s))

def unique(seen,key):
    require(key not in seen,'duplicate observation')
    seen.add(key)

def index(root):
    configs={}
    claims={}
    ref={}
    for r in rows(root,'reference'):
        k=r['case_id']
        require(k not in ref and r['isolated']=='1' and all(v for a,v in r.items()
                if a not in {'path_token','original_sha256'}),'incomplete, duplicate or unisolated reference')
        require(r['split'] in ('debug','holdout','final') and r['kind'] in ('camera','ntfs','synthetic'),
                'reference split or origin')
        require(r['readable'] in ('0','1') and r['cluster'] in ('na','same','changed'),'readability or clusters')
        require(r['incident'] in (NTFS if r['kind']=='ntfs' else CAMERA),'reference incident')
        if r['kind']=='ntfs':
            require(r['media'] in ('HDD','USB') and r['filesystem']=='NTFS','media and filesystem')
            if r['incident']=='format':
                require(r['cluster']!='na','cluster change missing')
        require(all(digest(r[x]) for x in ['original_group','allocation_sha256','source_sha256']),'source evidence')
        require(not r['path_token'] or digest(r['path_token']),'path token')
        require(digest(r['original_sha256']) or (not r['original_sha256'] and r['incident']=='interrupted'),'original hash')
        settings=tuple(r[x] for x in ('device','firmware','filesystem','settings','kind','media'))
        require(configs.setdefault(r['config'],settings)==settings,'configuration drift')
        batch=r['config'],r['batch'],r['split']
        for token in [r['original_group'],r['source_sha256'],r['original_sha256']]:
            if token:
                require(claims.setdefault(token,batch)==batch,'truth reused between splits or batches')
        group=r['config'],r['batch']
        require(claims.setdefault(group,(r['original_group'],r['split']))==(r['original_group'],r['split']),
                'batch crosses splits')
        incident=group+(r['incident'],)
        require(claims.setdefault(incident,r['source_sha256'])==r['source_sha256'],'view digest drift')
        ref[k]=r
    return ref

def inventory(ref):
    counts=Counter((r['config'],r['batch'],r['split'],r['incident']) for r in ref.values() if r['kind']=='camera')
    result={}
    for config in sorted({x[0] for x in counts}):
        sets=defaultdict(list)
        for c,b,split in sorted({x[:3] for x in counts if x[0]==config}):
            sets[split].append({i:counts[c,b,split,i] for i in CAMERA})
        complete={k:sum(min(v.values())>=5 for v in sets[k]) for k in ('debug','holdout','final')}
        result[config]=dict(targets=sets,complete_batches=complete,
                            baseline=complete['debug']>=1 and complete['holdout']>=2,
                            new_batches=complete['final']>=2)
    return dict(configurations=result,baseline_ready=sum(x['baseline'] for x in result.values())>=4,
                synthetic=sum(r['kind']=='synthetic' for r in ref.values()))

def freeze(root,exe,runner,rival):
    ref=index(root)
    require(ref and runner.resolve()!=root.resolve() and not runner.resolve().is_relative_to(root.resolve())
            and not root.resolve().is_relative_to(runner.resolve()),'independent, non-nested directories required')
    require(re.fullmatch(r'[\w.-]{1,40}',rival) and rival!='DiskOtter','fixed comparator')
    seal=dict(schema=1,reference=sha(root/'reference.csv'),build=sha(exe),rival=rival)
    runner.mkdir(mode=0o700,parents=True,exist_ok=True)
    require(not list(runner.iterdir()),'runner directory must be empty')
    with (root/'seal.json').open('x') as f:
        json.dump(seal,f,sort_keys=True)
    with (runner/'jobs.csv').open('x',newline='') as f:
        w=csv.writer(f)
        w.writerow(['case_id','source_sha256'])
        w.writerows((k,r['source_sha256']) for k,r in ref.items())
    return dict(seal_sha256=sha(root/'seal.json'),build=seal['build'],inventory=inventory(ref))

def observations(root,ref,seal,licensed):
    found={}
    for o in rows(root,'observed'):
        case=o['case_id']
        key=(case,o['tool'])
        require(case in ref and key not in found and
                (o['tool']=='DiskOtter' or licensed and o['tool']==seal['rival']),'case, license or tool mismatch')
        require(o['version'] and (o['tool']!='DiskOtter' or o['version']==seal['build']),'candidate version mismatch')
        require(o['status'] in ('saved','omitted','failed','partial') and o['risk'] in
            ('none','wrong_join','proxy','audio','gap','unsafe','misattribution'),'result or risk')
        require(o['delivered'] in ('0','1') and (o['status']=='saved' or o['delivered']=='0'),'delivery')
        for field in ('elapsed_ms','missing_ms','playable_ms','outside_reads'):
            require(o[field].isdigit(),'timing or access')
        require((o['status'] in ('saved','partial'))==bool(o['copy_sha256']) and
                all(not o[x] or digest(o[x]) for x in ('copy_sha256','path_token')),'copy evidence')
        found[key]=o
    return found

def measure(ref,found,keys,tool):
    c=Counter()
    times=[]
    for k in keys:
        r=ref[k]
        o=found.get((k,tool))
        c['targets']+=1
        readable=r['readable']=='1' and bool(r['original_sha256'])
        c['readable']+=readable
        c['unreadable']+=r['readable']=='0'
        c['no_reference_hash']+=not r['original_sha256']
        c['path_known']+=bool(r['path_token'])
        c[r['cluster']]+=readable
        if not o:
            c['missing_results']+=1
            continue
        exact=o['status']=='saved' and o['copy_sha256']==r['original_sha256']
        c['exact']+=exact
        c['readable_exact']+=readable and exact
        c['path_exact']+=bool(r['path_token']) and r['path_token']==o['path_token']
        c['outside_reads']+=int(o['outside_reads'])
        c['wrong_path']+=bool(o['path_token']) and r['path_token']!=o['path_token']
        c['unsafe']+=o['risk'] in ('unsafe','wrong_join','misattribution') or (o['delivered']=='1' and (not exact or o['risk']!='none'))
        c['risk_'+o['risk']]+=1
        c[o['status']]+=1
        times.append(int(o['elapsed_ms']))
        c['playable_ms']+=int(o['playable_ms'])
        c['missing_ms']+=int(o['missing_ms'])
    return dict(c,missing_results=c['missing_results'],unsafe=c['unsafe'],outside_reads=c['outside_reads'],
        readable_exact=c['readable_exact'],readable=c['readable'],median_ms=median(times) if times else None,
        readable_rate=c['readable_exact']/c['readable'] if c['readable'] else None,
        all_rate=c['exact']/c['targets'] if c['targets'] else None)

def score(root,expected,licensed=False):
    require(sha(root/'seal.json')==expected,'seal changed')
    seal=json.loads((root/'seal.json').read_bytes())
    require(sha(root/'reference.csv')==seal['reference'],'reference changed')
    ref=index(root)
    found=observations(root,ref,seal,licensed)
    groups=defaultdict(list)
    for k,r in ref.items():
        groups[r['kind'],r['config'],r['media'],r['split'],r['incident']].append(k)
    reports=[]
    for (kind,cfg,medium,split,incident),keys in sorted(groups.items()):
        m=measure(ref,found,keys,'DiskOtter')
        batches=len({ref[k]['batch'] for k in keys})
        pending=kind=='synthetic' or split=='debug' or m['missing_results']>0
        fail=bool(m['outside_reads'] or m['unsafe'] or m.get('wrong_path'))
        if incident in ('direct','recursive'):
            pending|=not m['readable'] or m['path_known']!=m['targets']
            fail|=m['readable_exact']!=m['readable'] or m.get('path_exact',0)!=m['targets']
        else:
            pending|=m['readable']<10 or (kind=='camera' and batches<2)
            pending|=kind=='ntfs' and split=='holdout' and incident=='format' and not (m.get('same') and m.get('changed'))
            fail|=m['readable_exact']*100<m['readable']*(90 if kind=='ntfs' and incident=='delete' else 80)
        state='failed' if m['unsafe'] or m['outside_reads'] else 'pending' if pending else 'failed' if fail else 'threshold_met'
        out=dict(kind=kind,config=cfg,medium=medium,split=split,incident=incident,batches=batches,
                 result=state,counts=m,comparison=None)
        if licensed:
            other=measure(ref,found,keys,seal['rival'])
            out['comparator']=other
            if not pending and not other['missing_results'] and other['readable_rate'] is not None:
                pp=round(100*(m['readable_rate']-other['readable_rate']),4)
                speed=1-m['median_ms']/other['median_ms'] if other['median_ms'] else None
                out['comparison']=dict(delta_pp=pp,time_saved=speed,core_condition=incident=='interleaved'
                    and not fail and (pp>=5 or pp>=-3 and speed is not None and speed>=.3))
        reports.append(out)
    failed=[dict(case_id=k,status=o['status'] if o else 'missing',risk=o['risk'] if o else 'unknown')
        for k,r in ref.items() for o in [found.get((k,'DiskOtter'))] if not o or o['status']!='saved' or
        o['risk']!='none' or o['copy_sha256']!=r['original_sha256'] or int(o['outside_reads']) or o['path_token']!=r['path_token']]
    return dict(build=seal['build'],seal=expected,inventory=inventory(ref),groups=reports,exceptions=failed)

def main():
    p=argparse.ArgumentParser()
    p.add_argument('action',choices=['init','inventory','freeze','score'])
    p.add_argument('root',type=Path)
    p.add_argument('--exe',type=Path)
    p.add_argument('--runner',type=Path)
    p.add_argument('--rival',default='none')
    p.add_argument('--licensed',action='store_true')
    p.add_argument('--seal')
    a=p.parse_args()
    if a.action=='init':
        init(a.root)
        return
    if a.action=='freeze':
        require(a.exe and a.runner,'--exe and --runner required')
        out=freeze(a.root,a.exe,a.runner,a.rival)
    elif a.action=='inventory':
        out=inventory(index(a.root))
    else:
        out=score(a.root,a.seal,a.licensed)
    print(json.dumps(out,indent=2))

if __name__=='__main__':
    main()
