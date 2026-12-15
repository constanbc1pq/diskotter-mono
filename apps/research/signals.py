"""No telemetry. Summarize only consented, anonymous records supplied by operators."""
from collections import Counter,defaultdict
import argparse,csv,json
from pathlib import Path
from field import rows,require,unique
from report import Funnel,INTENTS,STAGES,DIMENSIONS

def rate(n,d):
    return n/d if d else None

def demand(root,keywords=None):
    groups=defaultdict(Counter)
    kept=Counter()
    seen=set()
    for r in rows(root,'interviews'):
        cohort=r['cohort']
        require(cohort in ('initial','extension') and all(r.values()),'interview fields')
        if r['case_id'] in seen:
            continue
        seen.add(r['case_id'])
        for k in ['kept','recursive','retest','sample_permission','quote_permission']:
            require(r[k] in ('0','1','unknown'),'authorization or status')
        g=groups[cohort]
        g['cases']+=1
        for k in ('channel','incident','media','target','readable','severity','attempted'):
            g[k+'/'+r[k]]+=1
        for k in ['kept','recursive','retest','sample_permission','quote_permission']:
            g[k]+=r[k]=='1'
        if cohort=='initial' and r['kept']=='1':
            kept[r['incident']]+=1
    vocab=Counter()
    queries=set()
    if keywords:
        with keywords.open(encoding='utf-8-sig') as f:
            for r in csv.DictReader(f):
                word=r['查询词'].casefold().strip()
                if word and word not in queries:
                    queries.add(word)
                    vocab[r['语言']+'/'+r['分组']]+=1
    base=groups['initial']
    ext=groups['extension']
    return dict(cohorts=groups,query_count=len(queries),keyword_classes=vocab,
                initial_evidence=base['cases']>=5 and len(queries)>=24,
                retained=kept,retest_evidence=base['cases']>=10 and max(kept.values(),default=0)>=3 and base['retest']>=2,
                extension_evidence=ext['cases']>=10,extension_folder_share=rate(ext['target/folder'],ext['cases']))

def aggregate(root,keywords=None):
    survey=demand(root,keywords)
    events=Funnel()
    with (root/'events.jsonl').open(encoding='utf8') as f:
        for line in f:
            require(0<len(line)<=1024,'event size')
            events.accept(json.loads(line))
    diagnosed=defaultdict(Counter)
    seen=set()
    for r in rows(root,'diagnoses'):
        unique(seen,r['case_id'])
        require(r['copy_outcome'] in ('not_offered','declined','unsupported','failure','saved','unknown'),
                'copy status')
        diagnosed['/'.join(r[k] for k in ('channel','language','version'))][r['reason']+'/'+r['copy_outcome']]+=1
    trials=defaultdict(Counter)
    seen=set()
    for r in rows(root,'trial'):
        if r['environment']!='pilot':
            continue
        unique(seen,r['case_id'])
        require(r['intent'] in INTENTS and r['currency'] in ('CNY','USD') and r['market'] in ('cn','other','unknown'),
                'trial dimensions')
        require(all(r[k] in ('0','1') for k in ('paid','confirmed','refunded','settled','complaint')),
                'trial status')
        require(r['paid']=='1' or r['confirmed']==r['refunded']==r['settled']=='0','trial sequence')
        nums={}
        for key in ('support_minutes','collected_minor','refunded_minor','fee_minor'):
            require(r[key].isdigit(),'trial units')
            nums[key]=int(r[key])
        require(nums['refunded_minor']<=nums['collected_minor'] and (nums['collected_minor']>0)==(r['paid']=='1')
            and (nums['refunded_minor']>0)==(r['refunded']=='1'),'amounts')
        dims=tuple(r[k] for k in ('market','channel','intent','version','currency'))
        c=trials[dims]
        c['total']+=1
        for k in ('paid','confirmed','refunded','settled','complaint'):
            c[k]+=r[k]=='1'
        c['net']+=r['confirmed']==r['settled']=='1' and r['refunded']=='0'
        c.update(nums)
    result=[]
    for dims,c in sorted(trials.items()):
        result.append(dict(dimensions=dims,counts=c,net_share=rate(c['net'],c['paid']),
                       receipts_after_fees_minor=c['collected_minor']-c['refunded_minor']-c['fee_minor']))
    summary=sum(trials.values(),Counter())
    reasons=[]
    if not summary['paid']:reasons.append('no_paid_tasks')
    if summary['complaint']:reasons.append('unresolved_complaints')
    if summary['net']<8:reasons.append('insufficient_settled_deliveries')
    if not survey['extension_evidence']:reasons.append('extension_interviews_pending')
    suggestions=['retain_preview','review_extended_media','limit_scope']
    return dict(demand=survey,diagnostics=diagnosed,anonymous_funnel=[dict(zip([*DIMENSIONS,*STAGES,'net_delivered'],r))
                    for r in events.totals()],trial=result,confirmed=summary['confirmed'],net=summary['net'],
                support_per_delivery_minutes=rate(summary['support_minutes'],summary['net']),
                numeric_minima=summary['paid']>=10 and summary['confirmed']>=9 and summary['net']>=8 and not summary['complaint'],
                review=['independent organic buyers','refund window','open incidents','extension holdout','costs'],
                review_gaps=reasons,options=suggestions,decision=None)

if __name__=='__main__':
    p=argparse.ArgumentParser()
    p.add_argument('root',type=Path)
    p.add_argument('--keywords',type=Path)
    args=p.parse_args()
    print(json.dumps(aggregate(args.root,args.keywords),ensure_ascii=False,indent=2))
