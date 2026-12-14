"""Recompute scores from frozen hashes, without running a recovery engine."""
from collections import Counter
import csv
import json
import re
from pathlib import Path
import sys

root = Path(sys.argv[1]) if len(sys.argv)>1 else Path(__file__).parent / 'results'

def check(label, rel, single):
    folder = root / label / rel
    blind = rel == 'blind'
    rows = list(csv.DictReader((folder / ('blind.csv' if blind else 'cases.csv')).open()))
    truth = json.loads((folder / ('blind.json' if blind else 'manifest.json')).read_text())
    assert len(rows)==len(truth)==len(set(x['id'] for x in rows))==(36 if blind else 42)
    summary = Counter()
    for r, t in zip(rows, truth, strict=True):
        assert r['id']==t['id']
        expected = {t['original_sha256']} if blind else set(t['original_sha256'])
        got = t['outputs'] if blind else t['rust']
        assert all(re.fullmatch('[0-9a-f]{64}', value) for value in [*expected,*got,t['image_sha256']])
        if blind:
            state = ('abstain' if not got else 'multiple' if len(got)>1 else
                     'exact' if got[0] in expected else 'wrong')
            assert r['state']==state
            summary[state]+=1
        else:
            for k, files in [('rust',got), ('photorec',t['photo'])]:
                count=len(set(files) & expected)
                assert count==int(r[k+'_exact']) and len(files)==int(r[k+'_output'])
                if r['group'] in ('linear','two','shuffle'):
                    summary[k]+=count
                elif r['group']=='bitflip' and k=='rust':
                    assert count==0 and len(files)==1 and int(r['rust_unmatched_decodable'])==0
                    summary['wrong_candidate']+=1
                elif k=='rust':
                    assert not files
                    summary['abstain']+=1
    target = (Counter(exact=30 if single else 23,abstain=6 if single else 13) if blind
              else Counter(rust=24,photorec=6,wrong_candidate=6,abstain=18))
    assert summary==target, summary
    print(label, rel, dict(summary))
    return {r['id']:r['image_sha256'] for r in truth}

if __name__=='__main__':
    if not __debug__:
        raise RuntimeError('Run without -O')
    for group in ['paired','blind']:
        assert check('.', group, False)==check('one',group,True)

