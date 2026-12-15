"""Small, synthetic-only exercise of a blind freeze and incomplete submission."""
from pathlib import Path
import csv,json,sys,tempfile
from uuid import uuid4
sys.path.insert(0,str(Path(__file__).resolve().parents[1]/'apps/research'))
from field import init,freeze,score,sha,SCHEMAS
from gates import evaluate
from handoff import exchange
from signals import aggregate
from verify_view import verify

def add(root,key,**row):
    assert set(row)==set(SCHEMAS[key].split())
    with (root/(key+'.csv')).open('a',newline='') as f:
        csv.DictWriter(f,fieldnames=SCHEMAS[key].split()).writerow(row)

with tempfile.TemporaryDirectory() as tmp:
    top=Path(tmp)
    vault,worker=top/'private',top/'jobs'
    init(vault)
    exe=top/'binary'
    exe.write_bytes(b'fixture')
    build=sha(exe)
    assert evaluate(vault,exe)['blocked']
    assert aggregate(vault)['support_per_delivery_minutes'] is None
    for name in ('one','two'):
        add(vault,'reference',case_id=name,config='one',device='generated',firmware='x',filesystem='NTFS',
            settings='test',batch='one',split='holdout',kind='synthetic',media='HDD',incident='delete',
            readable='1',cluster='na',path_token='',original_sha256=build,original_group=build,
            allocation_sha256=build,source_sha256=build,clock_ref='none',isolated='1',consent='1')
    seal=freeze(vault,exe,worker,'Other')['seal_sha256']
    assert 'original' not in (worker/'jobs.csv').read_text()
    assert not verify(worker/'jobs.csv',worker,'source_sha256')['complete']
    for name in ('one','two'):
        (worker/name).write_bytes(b'fixture')
    assert verify(worker/'jobs.csv',worker,'source_sha256')['complete']
    add(vault,'observed',case_id='one',tool='DiskOtter',version=build,copy_sha256=build,path_token='',
        elapsed_ms=99,playable_ms=0,missing_ms=0,status='saved',risk='none',outside_reads=0,delivered=1)
    scored=score(vault,seal)
    assert scored['groups'][0]['counts']['missing_results']==1
    assert scored['groups'][0]['result']=='pending' and evaluate(vault,exe,seal)['blocked']
    with (vault/'reference.csv').open('a') as f:
        f.write('\n')
    try:
        score(vault,seal)
        raise AssertionError('changed truth')
    except ValueError:
        pass
    token=dict(consent=True,session=str(uuid4()),channel='search',market='cn',intent='ntfs-recursive',
               version='0.2.0',language='zh',stage='visit')
    db=top/'codes.sqlite'
    code=exchange(db,'issue',token,0)
    request=dict(consent=True,stage='desktop',code=code)
    assert exchange(db,'redeem',request,15)['session']==token['session']
    assert exchange(db,'redeem',request,16) is None
    request['code']=exchange(db,'issue',token,0)
    assert exchange(db,'redeem',request,901) is None
    print('Synthetic freeze, omissions, build gates, truth tamper and single-use handoff checked.')
