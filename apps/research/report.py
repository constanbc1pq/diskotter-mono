"""Offline, consent-only funnel reducer. No network, cookies or storage identifiers."""
from collections import Counter
import csv
import json
from pathlib import Path
import re
import secrets
import sys
from uuid import UUID

INTENTS={'mp4-check','wont-play','missing-frames','ntfs-deleted','ntfs-format','windows','mac','ntfs-direct','ntfs-recursive','card','hardware','document','photo'}
STAGES=('visit','start','diagnosed','supported','desktop','preview','paid','saved','settled','refunded')
DIMENSIONS=('market','channel','intent','version','language')


def require(ok):
    if not ok:
        raise ValueError('invalid anonymous event')


class Funnel:
    def __init__(self):
        self.sessions={}
        self.codes={}

    def handoff(self, session, now):
        require(session in self.sessions)
        token=secrets.token_urlsafe(18)
        self.codes[token]=(session,now+900)
        return token

    def redeem(self, token, now):
        session,until=self.codes.pop(token,(None,0))
        return session if session in self.sessions and now<until else None

    def accept(self,row):
        if row.get('consent') is not True:
            return False
        require(set(row)==set(DIMENSIONS)|{'consent','session','stage'})
        require(row['market'] in ('cn','other','unknown'))
        require(row['channel'] in ('search','community','direct','referral','unknown'))
        require(row['language'] in ('zh','en'))
        require(row['intent'] in INTENTS)
        require(re.fullmatch(r'[0-9]{1,4}\.[0-9]{1,4}\.[0-9]{1,4}',row['version']))
        key=row['session']
        require(str(UUID(key))==key and UUID(key).version==4)
        stage=row['stage']
        require(stage in STAGES)
        attrs=tuple(row[k] for k in DIMENSIONS)
        old,seen=self.sessions.setdefault(key,(attrs,set()))
        require(old==attrs)
        if stage in seen:
            return False
        seen.add(stage)
        return True

    def totals(self):
        table={}
        for labels,seen in self.sessions.values():
            count=table.setdefault(labels,Counter())
            count.update(seen)
            if 'refunded' not in seen and {'paid','saved','settled'}<=seen:
                count['net_delivered']+=1
        for labels,c in sorted(table.items()):
            yield [*labels,*[c[k] for k in STAGES],c['net_delivered']]


def export(file, stream):
    reducer=Funnel()
    with file.open() as rows:
        for i,line in enumerate(rows,1):
            try:
                require(len(line)<=1024)
                reducer.accept(json.loads(line))
            except Exception:
                raise ValueError(f'Invalid row {i}') from None
    out=csv.writer(stream)
    out.writerow([*DIMENSIONS,*STAGES,'net_delivered'])
    out.writerows(reducer.totals())


if __name__=='__main__':
    export(Path(sys.argv[1]),sys.stdout)
