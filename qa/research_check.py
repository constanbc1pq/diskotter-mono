import sys
from pathlib import Path
import uuid
sys.path.insert(0,str(Path(__file__).resolve().parents[1]))
from apps.research.report import Funnel, INTENTS, STAGES

report=Funnel()
assert not report.accept({'consent':False})
for intent in INTENTS:
    for n in range(3):
        key=str(uuid.uuid4())
        attrs=dict(session=key,market='unknown',language='zh',version='0.1.0',intent=intent,channel='search',consent=True)
        for stage in STAGES[:[7,9,10][n]]:
            event=dict(attrs,stage=stage)
            assert report.accept(event) and not report.accept(event)
        token=report.handoff(key,1000)
        assert report.redeem(token,1100)==key
        assert report.redeem(token,1100) is None
        assert report.redeem(report.handoff(key,1000),2000) is None
        try:
            report.accept(dict(attrs,stage='preview',filename='reject'))
            raise AssertionError()
        except ValueError:
            pass
assert len(report.sessions)==3*len(INTENTS)
assert all(row[-1]==1 and row[-2]==1 and row[-3]==2 for row in report.totals())
print('Consent, redaction, repeat, handoff expiry, separate intents and refund exclusion passed.')
