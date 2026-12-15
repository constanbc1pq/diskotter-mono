"""Private Stripe checkout WSGI adapter. Never starts a listener on import."""
import hashlib
import hmac
import json
import os
from pathlib import Path
import re
import sqlite3
import subprocess
import time
import urllib.parse
import urllib.request
import uuid

ROOT = Path(__file__).resolve().parents[2]
CONFIG = ROOT / 'config/merchant.local.json'
DATABASE = ROOT / 'var/orders.sqlite'
BRIDGE = ROOT / 'target/release' / ('merchant.exe' if os.name == 'nt' else 'merchant')
LIMIT = 256 * 1024


def require(ok):
    if not ok:
        raise ValueError('request refused')


def identifier(value):
    key = uuid.UUID(value)
    require(key.int and str(key) == value)
    return value


class NoRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, *args):
        return None


def stripe(key, endpoint, fields=None, token=None):
    require(key.startswith(('sk_test_', 'sk_live_')))
    headers = {'Authorization': 'Bearer ' + key}
    if token:
        headers['Idempotency-Key'] = token
    data = urllib.parse.urlencode(fields).encode() if fields else None
    req = urllib.request.Request('https://api.stripe.com/v1/' + endpoint, data, headers)
    with urllib.request.build_opener(NoRedirect()).open(req, timeout=10) as resp:
        raw = resp.read(LIMIT+1)
    require(len(raw) <= LIMIT)
    obj = json.loads(raw)
    require(obj.get('livemode') is key.startswith('sk_live_'))
    return obj


def signed_event(secret, header, body, live=False):
    require(secret.startswith('whsec_') and 0 < len(body) <= LIMIT and len(header) <= 4096)
    parts = [item.strip().partition('=') for item in header.split(',')]
    stamps = [v for k, _, v in parts if k == 't']
    require(len(stamps) == 1 and abs(time.time() - int(stamps[0])) <= 300)
    digest = hmac.digest(secret.encode(), stamps[0].encode() + b'.' + body, 'sha256').hex()
    require(any(hmac.compare_digest(v, digest) for k, _, v in parts if k == 'v1'))
    event = json.loads(body)
    require(event['livemode'] is live and event['object'] == 'event')
    return event


class Merchant:
    def __init__(self, config, db=DATABASE, bridge=BRIDGE, request=stripe):
        self.db, self.bridge, self.request = db, bridge, request
        self.config = config
        self.live = config.get('mode','test') == 'pilot'
        require(config.get('mode','test') in ('test','pilot'))
        if self.live:
            require(request is stripe and config.get('pilot_key','').startswith('sk_live_'))
            self.db = db.with_name('pilot-' + db.name)
        else:
            require(config['stripe_test_key'].startswith('sk_test_'))
        self.seed = bytes.fromhex(config['pilot_receipt_seed_hex' if self.live else 'receipt_seed_hex'])
        if self.live:
            require(self.seed!=bytes.fromhex(config.get('receipt_seed_hex','')))
        require(len(self.seed) == 32 and any(self.seed))
        self.db.parent.mkdir(exist_ok=True, mode=0o700)
        with sqlite3.connect(self.db) as conn:
            conn.execute('''CREATE TABLE IF NOT EXISTS checkout(
                local TEXT PRIMARY KEY,task TEXT NOT NULL,remote TEXT UNIQUE,
                created INTEGER NOT NULL,charge TEXT UNIQUE)''')

            conn.execute('''CREATE TABLE IF NOT EXISTS reviews(
                local TEXT NOT NULL,reason TEXT NOT NULL,updated INTEGER NOT NULL,
                closed INTEGER NOT NULL DEFAULT 0,PRIMARY KEY(local,reason))''')

    def accepting(self):
        if not self.live:
            return self.config['enable_new_test_orders'] is True
        return (self.config.get('enable_pilot') is True and
                self.config.get('paid_gate_reviewed') is True and
                self.config.get('ntfs_delivery_reviewed') is True)

    def record(self, order, reason):
        with sqlite3.connect(self.db) as conn:
            conn.execute('INSERT OR REPLACE INTO reviews VALUES (?,?,?,0)',
                         (identifier(order), reason, int(time.time())))

    def lookup(self, task):
        with sqlite3.connect(self.db) as conn:
            row=conn.execute('SELECT local FROM checkout WHERE task=?',(identifier(task),)).fetchone()
        require(row is not None)
        return self.refresh(task, row[0])

    def cancel(self, task, order):
        state=self.refresh(task, order)
        if state['state'] != 'Pending':
            return state
        with sqlite3.connect(self.db) as conn:
            sid,=conn.execute('SELECT remote FROM checkout WHERE local=? AND task=?',(order,task)).fetchone()
        self.api('checkout/sessions/'+sid+'/expire',{},'cancel-'+order)
        return self.refresh(task, order)

    def call(self, action, task, **args):
        command = dict(action=action, task=identifier(task), **args)
        envelope = dict(seed=list(self.seed), accepting=self.accepting(),
                        command=command)
        proc = subprocess.run([self.bridge, self.db], input=json.dumps(envelope).encode(),
                              capture_output=True, timeout=10, check=True)
        return json.loads(proc.stdout)

    def api(self, *args):
        return self.request(self.config['pilot_key' if self.live else 'stripe_test_key'], *args)

    def begin(self, task):
        c = self.config
        require(self.accepting()
                and c['stripe_webhook_secret'].startswith('whsec_'))
        origin = c['return_origin']
        require(re.fullmatch(r'https://[a-z0-9.-]+', origin))
        result = self.call('create', task, quote=c['quote'])
        local = result['order']
        if result['state'] != 'Pending':
            return result
        with sqlite3.connect(self.db) as con:
            con.execute('INSERT OR IGNORE INTO checkout(local,task,created) VALUES (?,?,?)',
                        (local, task, int(time.time())))
            remote, created = con.execute('SELECT remote,created FROM checkout WHERE local=? AND task=?',
                                          (local, task)).fetchone()
        if remote:
            checkout = self.api('checkout/sessions/' + remote)
        else:
            # Do not retry a lost creation response after the idempotency window.
            require(0 <= time.time()-created < 23*3600)
            checkout = self.api('checkout/sessions', {
                'mode': 'payment', 'client_reference_id': local,
                'line_items[0][price_data][unit_amount]': result['amount'],
                'line_items[0][price_data][currency]': result['currency'].lower(),
                'line_items[0][price_data][product_data][name]': 'DiskOtter task export' if self.live else 'DiskOtter test export',
                'line_items[0][quantity]': 1,
                'payment_intent_data[metadata][order]': local,
                'success_url': origin + '/checkout/return/',
                'cancel_url': origin + '/checkout/cancel/'
            }, 'checkout-' + local)
        sid = checkout['id']
        require(re.fullmatch(r'cs_live_[a-zA-Z0-9]+' if self.live else r'cs_test_[a-zA-Z0-9]+',sid) and checkout['client_reference_id'] == local)
        require(checkout['amount_total'] == result['amount'] and checkout['currency'].upper() == result['currency'])
        with sqlite3.connect(self.db) as con:
            require(con.execute('UPDATE checkout SET remote=? WHERE local=? AND (remote IS NULL OR remote=?)',
                                (sid, local, sid)).rowcount == 1)
        if checkout['status'] != 'open':
            return self.refresh(task, local)
        require(checkout['url'].startswith('https://checkout.stripe.com/'))
        return {'order': local, 'checkout': checkout['url'], 'state': 'Pending'}

    def refresh(self, task, order):
        try:
            return self._refresh(task,order)
        except (ValueError,KeyError,subprocess.SubprocessError,TypeError):
            with sqlite3.connect(self.db) as conn:
                valid=conn.execute('SELECT 1 FROM checkout WHERE local=? AND task=?',
                                   (identifier(order),identifier(task))).fetchone()
            if valid:
                self.record(order,'provider_mismatch')
            raise

    def _refresh(self, task, order):
        order = identifier(order)
        with sqlite3.connect(self.db) as con:
            sid, = con.execute('SELECT remote FROM checkout WHERE local=? AND task=?',
                               (order, identifier(task))).fetchone()
        require(re.fullmatch(r'cs_live_[a-zA-Z0-9]+' if self.live else r'cs_test_[a-zA-Z0-9]+',sid))
        current = self.api('checkout/sessions/' + sid + '?expand[]=payment_intent.latest_charge')
        require(current['id'] == sid and current['client_reference_id'] == order
                and current['mode'] == 'payment')
        amount = current['amount_total']
        currency = current['currency']
        state = 'Pending'
        if current['status'] == 'expired':
            state = 'Cancelled'
        elif (current['status']=='complete' and current['payment_status']=='unpaid'
              and (current.get('payment_intent') or {}).get('status') in ('requires_payment_method','canceled')):
            state='Failed'
            self.record(order,'failed')
        elif current['status'] == 'complete' and current['payment_status'] == 'paid':
            intent = current['payment_intent']
            charge = intent['latest_charge']
            require(intent['status'] == 'succeeded' and intent['metadata']['order'] == order
                    and charge['paid'] is True and charge['captured'] is True
                    and charge['disputed'] is False and charge['currency'] == currency
                    and charge['amount_captured'] == amount and charge['livemode'] is self.live
                    and re.fullmatch(r'ch_[A-Za-z0-9]+', charge['id']))
            if charge['refunded'] is True and charge['amount_refunded'] == amount:
                state = 'Refunded'
            elif charge['refunded'] is False and charge['amount_refunded'] == 0:
                state = 'Paid'
            else:
                raise ValueError('partial refund requires review')
            with sqlite3.connect(self.db) as con:
                require(con.execute('UPDATE checkout SET charge=? WHERE local=? AND (charge IS NULL OR charge=?)',
                                    (charge['id'], order, charge['id'])).rowcount == 1)
        event = str(uuid.uuid5(uuid.NAMESPACE_URL, sid + '/' + state))
        return self.call('verified', task, order=order, amount=amount,
                         currency=currency.upper(), event=event, state=state)

    def webhook(self, header, body):
        event = signed_event(self.config['stripe_webhook_secret'], header, body, self.live)
        data = event['data']['object']
        if event['type'] in ('checkout.session.completed', 'checkout.session.expired',
                              'checkout.session.async_payment_succeeded','checkout.session.async_payment_failed'):
            order = identifier(data['client_reference_id'])
        elif event['type'] == 'charge.refunded':
            order = identifier(data['metadata']['order'])
        else:
            return
        with sqlite3.connect(self.db) as con:
            task, remote = con.execute('SELECT task,remote FROM checkout WHERE local=?', (order,)).fetchone()
        if event['type'].startswith('checkout.'):
            require(data['id'] == remote)
        # The event is only a trigger. Always retrieve a fresh session and charge.
        self.refresh(task, order)

    def refund(self, task, order):
        # Local operator only, never exposed on the public WSGI routes.
        result = self.refresh(task, order)
        if result['state'] == 'Refunded':
            return 'refunded'
        require(result['state'] == 'Paid')
        with sqlite3.connect(self.db) as con:
            charge, = con.execute('SELECT charge FROM checkout WHERE local=? AND task=?',
                                  (order, task)).fetchone()
        refund = self.api('refunds', {'charge':charge}, 'refund-' + order)
        require(refund['charge'] == charge)
        return self.refresh(task, order)['state']


def dispatch(merchant, path, header, body):
    if path == '/webhook':
        merchant.webhook(header, body)
        return {'accepted': True}
    require(len(body) <= 512)
    args = json.loads(body)
    if path == '/lookup':
        require(set(args)=={'task'})
        return merchant.lookup(args['task'])
    if path == '/begin':
        require(set(args) == {'task'})
        return merchant.begin(args['task'])
    require(set(args) == {'task','order'})
    task, order = identifier(args['task']), identifier(args['order'])
    if path == '/cancel':
        return merchant.cancel(task,order)
    if path == '/confirm-delivered':
        actual = merchant.refresh(task,order)
        if actual['state']!='Paid':
            return actual
        return merchant.call('confirm', task, order=order)
    if path == '/recover':
        return merchant.refresh(task, order)
    raise ValueError('unknown endpoint')


def application(env, start):
    headers = [('Content-Type','application/json'), ('Cache-Control','no-store')]
    try:
        require(env['REQUEST_METHOD'] == 'POST')
        n = int(env['CONTENT_LENGTH'])
        require(0 < n <= LIMIT)
        if not CONFIG.exists():
            start('503 Service Unavailable', headers)
            return [b'{"error":"not_configured"}']
        merchant = Merchant(json.loads(CONFIG.read_bytes()))
        if env['PATH_INFO']!='/webhook':
            require(env.get('HTTP_X_DISKOTTER_MODE','test')==('pilot' if merchant.live else 'test'))
        result = dispatch(merchant, env['PATH_INFO'], env.get('HTTP_STRIPE_SIGNATURE',''),
                          env['wsgi.input'].read(n))
        start('200 OK', headers)
        return [json.dumps(result).encode()]
    except (OSError, sqlite3.Error, subprocess.SubprocessError):
        start('503 Service Unavailable', headers)
        return [b'{"error":"retry_later"}']
    except (KeyError, ValueError, TypeError, AttributeError):
        start('400 Bad Request', headers)
        return [b'{"error":"review_required"}']
