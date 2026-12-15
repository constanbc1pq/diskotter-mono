"""Operator-side, consent-only one-time handoff across devices. No filenames or contacts."""
import argparse,hashlib,json,secrets,sqlite3,time
from pathlib import Path
from report import Funnel,STAGES,require

def exchange(db,action,payload,now):
    with sqlite3.connect(db) as conn:
        conn.execute('CREATE TABLE IF NOT EXISTS handoff (token TEXT PRIMARY KEY, event TEXT, expires INTEGER)')
        conn.execute('DELETE FROM handoff WHERE expires<=?',(now,))
        if action=='issue':
            require(Funnel().accept(payload))
            code=secrets.token_urlsafe(18)
            conn.execute('INSERT INTO handoff VALUES (?,?,?)',(hashlib.sha256(code.encode()).hexdigest(),
                         json.dumps(payload),now+900))
            return code
        require(action=='redeem' and set(payload)=={'consent','code','stage'} and payload['consent'] is True and
                payload['stage'] in STAGES and len(payload['code'])==24)
        key=hashlib.sha256(payload['code'].encode()).hexdigest()
        row=conn.execute('SELECT event FROM handoff WHERE token=? AND expires>?',(key,now)).fetchone()
        if not row:
            return None
        require(conn.execute('DELETE FROM handoff WHERE token=?',(key,)).rowcount==1)
        event=json.loads(row[0])
        event['stage']=payload['stage']
        require(Funnel().accept(event))
        return event

if __name__=='__main__':
    import sys
    parser=argparse.ArgumentParser()
    parser.add_argument('action',choices=['issue','redeem'])
    parser.add_argument('database',type=Path)
    a=parser.parse_args()
    result=exchange(a.database,a.action,json.loads(sys.stdin.buffer.read(1025)),int(time.time()))
    if result is None:
        sys.exit('Expired or consumed')
    print(result if type(result) is str else json.dumps(result))
