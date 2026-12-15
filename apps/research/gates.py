"""Decision support for a single candidate build. Never changes policy or publishes."""
import argparse
from collections import defaultdict
import json
from pathlib import Path
from statistics import median
from field import require,rows,unique,digest,sha,score,CAMERA

CHECKS={
 'io':('aliases','unresolved_destination','same_disk','unexpected_write','removal','swap','cancel','full','permissions','target_lost','large_128gib','restart'),
 'ntfs':('base','deleted','raw','same_clusters','changed_clusters','reused','overwritten','missing','unreadable','folder_image','recursive','direct','siblings','stale_folder','reparse','system_volume','physical','same_source','delivery_delete','delivery_format','delivery_folder'),
 'security':('permission','privacy','readonly','crash','job_isolation'),
 'pay':('success','duplicate','out_of_order','cancel','wrong_amount','refund','offline','switch_target','full','disable'),
 'release':('signed_setup','signed_update','licenses','damaged_update','offline','migration','rollback','old_grant','stop_orders','install','uninstall','scope_match'),
 'extension':('image_batch','cancellation','resume','old_workflow'),
}
def minimum(group,case):
    if group=='pay' and case in CHECKS[group][:6]:
        return 5
    if case in ('delivery_delete','delivery_format','restart','image_batch'):
        return 10
    if case in ('install','uninstall'):
        return 2
    return 1

def audit(root,build):
    active=defaultdict(set)
    failed=set()
    stale=0
    seen=set()
    for r in rows(root,'audit'):
        if r['build']!=build:
            stale+=1
            continue
        g,s=r['group'],r['scenario']
        require(s in CHECKS.get(g,()) and r['batch'] and r['device'] and r['reviewer'] and
                digest(r['evidence_sha256']) and r['status'] in ('pass','fail'),'audit evidence')
        key=(g,s)
        unique(seen,(key,r['batch'],r['device']))
        if r['status']=='fail' or any(r[n]!='0' for n in ('source_writes','source_changed','escaped')):
            failed.add(key)
        active[key].add(r['device'] if s in ('install','uninstall') else r['evidence_sha256'])
    report={}
    for g,tests in CHECKS.items():
        missing={s:minimum(g,s)-len(active[g,s]) for s in tests if len(active[g,s])<minimum(g,s)}
        errors=sorted(s for group,s in failed if group==g)
        report[g]=dict(failed=errors,missing=missing,state='failed' if errors else 'pending' if missing else 'review')
    return dict(groups=report,stale_ignored=stale)

def performance(root,build):
    by=defaultdict(lambda:defaultdict(list))
    seen=set()
    soak=False
    for r in rows(root,'performance'):
        if r['build']!=build:
            continue
        size,reader,media,phase=r['gib'],r['reader'],r['medium'],r['phase']
        require(reader and media and r['trial'] and phase in ('baseline','image','index','solve','decode','export','soak'),
            'performance dimensions')
        unique(seen,(size,reader,media,phase,r['trial']))
        by[media,reader,size][phase].append(r)
        soak|=phase=='soak' and float(r['hours'])>=8 and r['growth_bounded']=='1' and r['outcome']=='ok'
    report=[]
    qualified=defaultdict(set)
    for (media,reader,size),phases in by.items():
        missing=[p for p in ('baseline','image','index','solve','decode','export') if len(phases[p])<3]
        items=[r for phase in phases.values() for r in phase]
        throughput={p:median(float(r['mbps']) for r in batch) for p,batch in phases.items() if batch}
        ratio=throughput['image']/throughput['baseline'] if throughput.get('baseline',0)>0 and 'image' in throughput else None
        first=[int(r['first_ms']) for r in phases['index'] if r['first_ms']]
        if size=='32' and len(first)!=len(phases['index']):
            missing.append('first_result')
        fail=any(r['outcome']!='ok' or not 0<int(r['rss_bytes'])<=2<<30 or float(r['mbps'])<0 or
                not 0<=int(r['index_bytes'])<=int(size)*(1<<30)*.05 or
                (r['phase']=='soak' and r['growth_bounded']!='1') for r in items)
        fail|=ratio is not None and ratio<.70 or size=='32' and any(n<0 or n>30000 for n in first)
        ready=not missing and not fail and size in ('32','128') and ratio is not None
        if ready:
            qualified[reader].add(size)
        report.append(dict(medium=media,reader=reader,gib=size,median_mbps=throughput,ratio=ratio,missing=missing,
                state='failed' if fail else 'review' if ready else 'pending'))
    return dict(matrix=report,soak=soak,ready=soak and sum(s=={'32','128'} for s in qualified.values())>=2
                 and not any(x['state']=='failed' for x in report))

def regressions(root,build):
    seen=set()
    groups=defaultdict(list)
    for r in rows(root,'regression'):
        if r['build']!=build:
            continue
        config=r['config']
        unique(seen,(config,r['case_id']))
        concerns=[k for k in ('start','middle','end','audio','proxy','joins','gaps','delivery','status') if r[k]!='pass']
        groups[config].append((r['case_id'],concerns))
    return {c:dict(total=len(v),risks={k:risks for k,risks in v if risks},
        enabled_for_review=len(seen)>=30 and not any(flags for _,flags in v)) for c,v in groups.items()}

def compare(root,build,previous):
    if not previous:
        return None
    require(digest(previous) and build!=previous,'distinct previous build hash')
    pairs=defaultdict(dict)
    for row in rows(root,'regression'):
        if row['build'] in (previous,build):
            name=row['config'],row['case_id']
            require(row['build'] not in pairs[name],'duplicate regression')
            pairs[name][row['build']]=row
    result=defaultdict(lambda:{'paired':0,'new_risks':{},'missing':[]})
    for (cfg,case),items in pairs.items():
        out=result[cfg]
        if len(items)!=2:
            out['missing'].append(case)
            continue
        out['paired']+=1
        changes=[k for k in ('start','middle','end','audio','proxy','joins','gaps','delivery','status')
                 if items[previous][k]=='pass' and items[build][k]!='pass']
        if changes:
            out['new_risks'][case]=changes
    return dict(result)

def evaluate(root,exe,seal=None,previous=None):
    build=sha(exe)
    result=score(root,seal) if seal else {'groups':[],'inventory':{}}
    require(result.get('build',build)==build,'score binary mismatch')
    audit_report=audit(root,build)
    perf=performance(root,build)
    regression=regressions(root,build)
    delta=compare(root,build,previous)
    incidents=[r for r in rows(root,'incident') if r['build']==build]
    unresolved=[r['case_id'] for r in incidents if r['closed']!='1' or r['old_task_ok']!='1'
                or not r['recovered_seconds'].isdigit()]
    ntfs=[g for g in result['groups'] if g['kind']=='ntfs']
    ntfs_checks={}
    for category in ('delete','format','direct','recursive'):
        required=[('holdout',channel) for channel in ('HDD','USB')]
        if category in ('delete','format'):
            required.append(('final',None))
        missing=[]
        failed=[]
        for split,medium in required:
            group=[g for g in ntfs if g['incident']==category and g['split']==split and
                   (medium is None or g['medium']==medium)]
            label=split+'-'+(medium or 'new_batch')
            if any(g['result']=='failed' for g in group):
                failed.append(label)
            elif not group or any(g['result']!='threshold_met' for g in group):
                missing.append(label)
        ntfs_checks[category]=dict(missing=missing,failed=failed,state='failed' if failed else 'pending' if missing else 'review')
    blocked=bool(unresolved or not perf['ready'] or any(v['state']!='review' for g,v in audit_report['groups'].items()
            if g!='extension') or any(v['state']!='review' for v in ntfs_checks.values()))
    disabled=[]
    candidates=[]
    camera=result['inventory'].get('configurations',{})
    for cfg in sorted(set(camera)|set(regression)):
        good={(g['split'],g['incident']) for g in result['groups'] if g['kind']=='camera' and
              g['config']==cfg and g['result']=='threshold_met'}
        enough=all((s,i) in good for s in ('holdout','final') for i in CAMERA)
        eligible=not blocked and enough and camera.get(cfg,{}).get('new_batches') and camera[cfg]['baseline'] and regression.get(cfg,{}).get('enabled_for_review')
        if delta is not None and (cfg not in delta or delta[cfg]['missing'] or delta[cfg]['new_risks']):
            eligible=False
        (candidates if eligible else disabled).append(cfg)
    return dict(build=build,version_comparison=delta,audit=audit_report,performance=perf,ntfs=ntfs_checks,regression=regression,
        incidents_open=unresolved,disabled_configurations=disabled,review_candidates=candidates,
        blocked=blocked,manual_review_required=True,automatic_release=False)

if __name__=='__main__':
    p=argparse.ArgumentParser()
    p.add_argument('root',type=Path)
    p.add_argument('exe',type=Path)
    p.add_argument('--seal')
    p.add_argument('--previous')
    p.add_argument('--cases',action='store_true')
    a=p.parse_args()
    print(json.dumps(({g:{s:minimum(g,s) for s in v} for g,v in CHECKS.items()} if a.cases else
                      evaluate(a.root,a.exe,a.seal,a.previous)),indent=2))
