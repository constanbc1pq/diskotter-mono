"""Local operator interface. Never expose these operations through WSGI."""
import argparse
import json
import sqlite3
from pathlib import Path
from service import CONFIG, Merchant, identifier, require

def operate(merchant, action, oid=None, destination=None, confirm=None):
    with sqlite3.connect(merchant.db) as conn:
        if action=='queue':
            return [dict(order=o,reason=r,updated=t) for o,r,t in
                    conn.execute('SELECT local,reason,updated FROM reviews WHERE closed=0 ORDER BY updated')]
        row=conn.execute('SELECT task FROM checkout WHERE local=?',(identifier(oid),)).fetchone()
        require(row)
        task=row[0]
        if action=='review':
            merchant.record(oid,'support_requested')
            return 'queued'
        if action=='refund':
            require(confirm==oid)
            result=merchant.refund(task,oid)
            merchant.record(oid,'refund_'+result.lower())
            return result
        result=merchant.refresh(task,oid)
        if action=='close':
            require(confirm==oid)
            conn.execute('UPDATE reviews SET closed=1 WHERE local=?',(oid,))
        if action=='reissue':
            require(result['state']=='Paid' and result['receipt'] and destination)
            with destination.open('x',encoding='utf8') as out:
                json.dump(result['receipt'],out)
            merchant.record(oid,'reissued')
        return {k:result[k] for k in ('order','state','amount','currency','delivered')}

if __name__=='__main__':
    p=argparse.ArgumentParser()
    p.add_argument('operation',choices=['queue','status','review','refund','reissue','close'])
    p.add_argument('--order')
    p.add_argument('--output',type=Path)
    p.add_argument('--confirm-order')
    args=p.parse_args()
    try:
        print(json.dumps(operate(Merchant(json.loads(CONFIG.read_bytes())),args.operation,
                                 args.order,args.output,args.confirm_order)))
    except Exception:
        raise SystemExit('Order unchanged or requires reconciliation. Check provider status before retrying.') from None
