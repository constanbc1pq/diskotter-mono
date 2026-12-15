"""Fake only the provider transport. Exercise the real bridge, SQLite and callbacks."""
import hmac
import json
import secrets
import subprocess
import sys
import tempfile
import time
import uuid
from pathlib import Path
sys.path.insert(0,str(Path(__file__).resolve().parents[1]))
from apps.merchant.service import Merchant, dispatch, signed_event, ROOT


def run(scratch):
    config=dict(receipt_seed_hex=secrets.token_hex(32), stripe_test_key='sk_test_fixture',
                stripe_webhook_secret='whsec_'+secrets.token_hex(32),return_origin='https://example.invalid',
                enable_new_test_orders=True,quote='Usd29')
    charge=dict(id='ch_mock',paid=True,captured=True,disputed=False,currency='usd',amount_captured=2900,
                refunded=False,amount_refunded=0,livemode=False)
    current=dict(id='cs_test_mock',mode='payment',amount_total=2900,currency='usd',status='open',
                 url='https://checkout.stripe.com/fixture',payment_status='unpaid')
    def mock(key,path,fields=None,token=None):
        if path=='checkout/sessions':
            current['client_reference_id']=fields['client_reference_id']
            assert token=='checkout-'+current['client_reference_id']
        if path.endswith('/expire'):
            current.update(status='expired')
        if path=='refunds':
            assert fields=={'charge':charge['id']}
            charge.update(refunded=True,amount_refunded=2900)
            return dict(charge=charge['id'])
        return current

    def instance():
        return Merchant(config, scratch/'merchant.sqlite', ROOT/'target/debug/merchant',mock)
    app=instance()
    sys.path.insert(0,str(ROOT/'apps/merchant'))
    from client import operate
    from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
    public=Ed25519PrivateKey.from_private_bytes(bytes.fromhex(config["receipt_seed_hex"])).public_key().public_bytes_raw()
    client=dict(receipt_verification_key_hex=public.hex())
    for name in ('DiskOtter-selection.json','DiskOtter-verified.json'):
        (scratch/name).write_text('{"version":1}')
    def send(conf, route, args):
        return dispatch(instance(),route,'',json.dumps(args).encode())
    assert operate('begin',scratch,client,send).startswith('https://checkout.stripe.com/')
    task=json.loads((scratch/'DiskOtter-test-order.json').read_text())['task']
    started=app.begin(task)
    assert app.begin(task)==started
    order=started['order']
    current.update(status='complete',payment_status='paid',
                   payment_intent=dict(status='succeeded',metadata=dict(order=order),latest_charge=charge))
    event=dict(livemode=False,object='event',type='checkout.session.completed',
               data=dict(object=dict(id=current['id'],client_reference_id=order)))
    data=json.dumps(event).encode()
    now=str(int(time.time()))
    sig=hmac.digest(config['stripe_webhook_secret'].encode(),now.encode()+b'.'+data,'sha256').hex()
    header='t='+now+',v1='+sig
    for bad in (data+b' ',b'{}'):
        try:
            signed_event(config['stripe_webhook_secret'],header,bad)
            raise AssertionError('forgery')
        except ValueError:
            pass
    for _ in range(2):
        assert dispatch(app,'/webhook',header,data)['accepted']
    from support import operate as service
    assert dispatch(instance(),'/lookup','',json.dumps({'task':task}).encode())['state']=='Paid'
    current.update(amount_total=999)
    try:
        instance().refresh(task,order)
        raise AssertionError('wrong price')
    except ValueError:
        pass
    assert service(app,'queue')[0]['reason']=='provider_mismatch'
    current.update(amount_total=2900)
    dest=scratch/'reissue.json'
    service(app,'reissue',order,dest)
    assert json.loads(dest.read_bytes())==app.refresh(task,order)['receipt']
    config['enable_new_test_orders']=False
    args=json.dumps(dict(order=order,task=task)).encode()
    old=dispatch(instance(),'/recover','',args)
    assert operate('recover',scratch,client,send)=='Paid'
    assert operate('offline',scratch,client)=='Paid'
    manifest=scratch/'DiskOtter-selection.json'
    manifest.write_text('{"version":1,"selection":[3]}')
    try:
        operate('offline',scratch,client)
        raise AssertionError('changed selection')
    except ValueError:
        pass
    manifest.write_text('{"version":1}')
    assert old['state']=='Paid' and old['receipt'] and not old['delivered']
    try:
        app.begin(str(uuid.uuid4()))
        raise AssertionError('open checkout')
    except ValueError:
        pass
    assert dispatch(app,'/confirm-delivered','',args)['delivered']
    assert dispatch(instance(),'/recover','',args)['receipt']==old['receipt']
    try:
        dispatch(app,'/recover','',json.dumps(dict(order=order,task=str(uuid.uuid4()))).encode())
        raise AssertionError('unrelated task')
    except (ValueError,TypeError,subprocess.SubprocessError):
        pass
    assert app.refund(task,order)=='Refunded'
    assert operate('recover',scratch,client,send)=='Refunded'
    assert operate('offline',scratch,client)=='Refunded'
    assert not dispatch(app,'/recover','',args)['receipt']
    charge.update(refunded=False,amount_refunded=0)
    dispatch(app,'/webhook',header,data)
    assert dispatch(instance(),'/recover','',args)['state']=='Refunded'
    config['enable_new_test_orders']=True
    for case in ('cancel','failure'):
        current.update(status='open',payment_status='unpaid',id='cs_test_'+case)
        new_task=str(uuid.uuid4())
        new_order=app.begin(new_task)['order']
        if case=='cancel':
            assert dispatch(app,'/cancel','',json.dumps(dict(task=new_task,order=new_order)).encode())['state']=='Cancelled'
        else:
            current.update(status='complete',payment_intent=dict(status='requires_payment_method'))
            assert app.refresh(new_task,new_order)['state']=='Failed'
    print('Local checkout, replay, restart, delivery, disable and refund passed. Provider simulated.')


with tempfile.TemporaryDirectory() as scratch:
    run(Path(scratch))
