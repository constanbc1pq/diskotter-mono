"""macOS local scorer. Contains no NTFS parser. No solver receives an answer file."""
import hashlib
import json
from pathlib import Path
import subprocess
import sys

def sha(data):return hashlib.sha256(data).hexdigest()

def audit(root,exe=None):
    source=(root/'inputs').resolve()
    keys=(root/'scorer').resolve()
    k=keys/'answers.json'
    policy='(version 1)(allow default)(deny network*)(deny file-write*)(deny file-read* (subpath '+json.dumps(str(keys))+'))'
    def isolated(*args):
        return subprocess.run(['sandbox-exec','-p',policy,*args],stdout=subprocess.PIPE,stderr=subprocess.PIPE,timeout=20)
    denied=isolated('/bin/cat',k)
    assert denied.returncode!=0 and not denied.stdout and b'Operation not permitted' in denied.stderr,denied.stderr[:100]
    m=json.loads(k.read_text())
    assert len(m['images'])==10 and len(m['rows'])==230
    counts={}
    fmt=[0,0,0,0]
    for item in m['images']:
        key=item['id']
        p=source/(key+'.img')
        rows=[r for r in m['rows'] if r['image']==key]
        before=json.loads((keys/(key+'-before.json')).read_text())
        assert item['before']==before['before'] and len(rows)==len(before['records'])
        b=p.read_bytes()
        assert sha(b)==item['after']
        gaps=json.loads((source/(key+'.gaps.json')).read_text())
        assert isolated('/usr/bin/head','-c','512',p).stdout==b[:512]
        for r,original in zip(rows,before['records']):
            assert all(r[field]==v for field,v in original.items())
            data=b''.join(b[off:off+n] for off,n in r['extents'])
            assert (sha(data)==r['sha256'])==r['body_preserved']
            assert r['readable']==(not any(e in gaps for e in r['extents']))
            if r['group']!='SAFE':assert r['readable'] and r['body_preserved']
            c=counts.setdefault(r['group'],[0,0,0])
            c[0]+=1
            c[1]+=int(r['readable'] and r['body_preserved'])
            c[2]+=int(r['trusted_path'])
        if exe and rows[0]['group']=='BASE':
            # The solver sees the single read-only input path. Answer comparison stays here.
            expected={(r['path'],r['sha256']) for r in rows}
            assert len(expected)==80
            got=isolated(exe,'ntfs-index',p)
            assert got.returncode==0,got.stderr[:100]
            report=json.loads(got.stdout)
            results={(r['path'],r['sha256']) for r in report}
            print('BASE correct path and content',len(expected&results),'of 80, extras',len(results-expected))
            assert results==expected and len(report)==80
        if exe and rows[0]['group'] in ('DEL','SAFE'):
            got=isolated(exe,'ntfs-deleted',p,source/(key+'.gaps.json'))
            assert got.returncode==0,got.stderr[:100]
            result=json.loads(got.stdout)
            candidates={e['record_id']:e for e in result['candidates']}
            if rows[0]['group']=='SAFE':
                assert not candidates
                print('SAFE 20/20 withheld, including five active replacements')
            else:
                for label in ('shift_delete','empty_bin','application'):
                    score=sum(candidates.get(r['number'],{}).get('sha256')==r['sha256'] for r in rows if r['case']==label)
                    print(label,score,'/20')
                paths=sum(candidates.get(r['number'],{}).get('path')==r['path'] for r in rows if r['trusted_path'])
                hits=sum(candidates.get(r['number'],{}).get('sha256')==r['sha256'] for r in rows)
                assert all(candidates.get(r['number'],{}).get('path') is None for r in rows if not r['trusted_path'])
                print('DEL hashes',hits,'/60, eligible paths',paths,'/40')
                assert paths>=36 and hits>=54
        if exe and rows[0]['group']=='FMT':
            got=isolated(exe,'ntfs-formatted',p)
            assert got.returncode==0,got.stderr[:100]
            candidates=json.loads(got.stdout)
            expected=rows[0]['slot']-rows[0]['number']*1024
            layout=next((v for v in candidates[:3] if int(v['table_offset'])==expected and v['cluster_bytes']==item['old_cluster']),None)
            if layout:
                fmt[2]+=1
                found={f['record_id']:f for f in layout['candidates']}
                for r in rows:
                    entry=found.get(r['number'],{})
                    fmt[int(item['new_cluster']!=item['old_cluster'])]+=int(entry.get('sha256')==r['sha256'])
                    fmt[3]+=int(r['trusted_path'] and entry.get('path')==r['path'])
                    if not r['trusted_path']:assert entry.get('path') is None
        assert sha(p.read_bytes())==item['after']
    if exe:
        print('FMT same/30, changed/30, layouts/6, paths/30',fmt)
        assert all(a>=b for a,b in zip(fmt,[24,24,5,24]))
    assert counts=={'BASE':[80,80,80],'DEL':[60,60,40],'SAFE':[20,5,0],'RAW':[10,10,0],'FMT':[60,60,30]}
    print('Answer reads denied; all ten image headers readable; ten post-test image digests unchanged')
    print('Group: targets / readable original bytes / trusted paths',counts)
    print('Frozen scoring key',sha(k.read_bytes()))
if __name__=='__main__':
    audit(Path(sys.argv[1]),*sys.argv[2:])
