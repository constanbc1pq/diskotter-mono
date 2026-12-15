"""Operator-driven sandbox client. No user files or file hashes enter HTTPS requests."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import secrets
import tempfile
import urllib.request
import uuid

from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PublicKey

from service import ROOT, NoRedirect, require, identifier


def atomic(path, data):
    with tempfile.NamedTemporaryFile(dir=path.parent, delete=False) as out:
        tmp = Path(out.name)
        try:
            out.write(json.dumps(data).encode())
            out.flush()
            os.fsync(out.fileno())
        except Exception:
            out.close()
            tmp.unlink(missing_ok=True)
            raise
    try:
        tmp.replace(path)
    finally:
        tmp.unlink(missing_ok=True)


def bind(batch, nonce):
    # A random, domain-separated commitment to this verified export. A rewritten
    # selection or scope yields a different task, even with an edited sidecar.
    digest = hashlib.sha256(b'diskotter/test-batch/v1\0'+bytes.fromhex(nonce))
    for name, limit in [('DiskOtter-selection.json',32768), ('DiskOtter-verified.json',16<<20)]:
        path = batch/name
        require(path.is_file() and not path.is_symlink() and path.stat().st_size <= limit)
        data = path.read_bytes()
        require(json.loads(data)['version']==1)
        digest.update(hashlib.sha256(data).digest())
    return str(uuid.UUID(bytes=digest.digest()[:16], version=4))


def exchange(config, path, args):
    origin = config['checkout_origin']
    require(re.fullmatch(r'https://[a-z0-9.-]+',origin))
    req = urllib.request.Request(origin + path, json.dumps(args).encode(), {'Content-Type':'application/json'})
    with urllib.request.build_opener(NoRedirect()).open(req,timeout=20) as res:
        return json.loads(res.read(8193))


def operate(action, batch, config, send=exchange):
    key = Ed25519PublicKey.from_public_bytes(bytes.fromhex(config['receipt_verification_key_hex']))
    state = batch/'DiskOtter-test-order.json'
    require(not state.is_symlink() and batch.is_dir())
    if not state.exists():
        require(action=='begin')
        with state.open('x') as file:
            json.dump(dict(version=1,nonce=secrets.token_hex(32)),file)
    require(state.is_file() and state.stat().st_size<=8192)
    cache = json.loads(state.read_bytes())
    require(cache['version']==1 and len(cache['nonce'])==64)
    task = bind(batch,cache['nonce'])
    require(cache.get('task',task)==task)
    if action=='offline':
        response=cache
    else:
        args={'task':task}
        if action!='begin':
            args['order']=identifier(cache['order'])
        response=send(config,'/'+action,args)
    order=identifier(response['order'])
    require(cache.get('order',order)==order)
    data=dict(version=1,nonce=cache['nonce'],task=task,order=order,state=response['state'])
    if data['state']=='Paid':
        receipt=response['receipt']
        require(receipt['grant']==dict(version=1,task=task,order=order))
        message=b'diskotter/task-export/v1\0'+uuid.UUID(task).bytes+uuid.UUID(order).bytes+b'\x01'
        key.verify(bytes(receipt['signature']),message)
        data['receipt']=receipt
    if action!='offline':
        atomic(state,data)
    if 'checkout' in response:
        require(response['checkout'].startswith('https://checkout.stripe.com/'))
        return response['checkout']
    return data['state']


if __name__=='__main__':
    p=argparse.ArgumentParser(description='Test-mode receipts for a completed preview batch')
    p.add_argument('action',choices=['begin','recover','offline'])
    p.add_argument('batch',type=Path)
    args=p.parse_args()
    try:
        print(operate(args.action,args.batch,json.loads((ROOT/'config/public.json').read_bytes())))
    except Exception:
        raise SystemExit('Receipt unavailable. Check the task and sandbox configuration.') from None
