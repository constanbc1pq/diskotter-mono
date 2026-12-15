//! SQLite order state machine for a test merchant. No network or live keys.
//! A signed callback alone cannot issue a grant. Require an independent
//! signed status lookup from the provider with the same revision and quote.
#![forbid(unsafe_code)]
use diskotter_delivery::{Grant, Receipt};
use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
#[derive(Clone, Copy, Serialize, Deserialize, Debug, PartialEq, Eq)]
pub enum Quote {
    Cny49,
    Cny79,
    Usd29,
}
impl Quote {
    pub fn price(self) -> (u32, &'static str) {
        match self {
            Self::Cny49 => (4900, "CNY"),
            Self::Cny79 => (7900, "CNY"),
            Self::Usd29 => (2900, "USD"),
        }
    }
}
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Pending,
    Paid,
    Cancelled,
    Failed,
    Refunded,
}
#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Status {
    pub order: Uuid,
    pub amount: u32,
    pub currency: String,
    pub revision: u32,
    pub state: State,
}
impl Status {
    pub fn message(&self, event: Option<Uuid>) -> Vec<u8> {
        let mut m = b"diskotter/sandbox-status/v1\0".to_vec();
        m.extend(serde_json::to_vec(&(event, self)).expect("typed transaction"));
        m
    }
}
pub struct Ledger {
    db: Connection,
    provider: VerifyingKey,
    issuer: SigningKey,
    pub accepting: bool,
}
impl Ledger {
    pub fn new(db: Connection, provider: VerifyingKey, issuer: SigningKey) -> Result<Self> {
        db.execute_batch("CREATE TABLE IF NOT EXISTS orders(
            id TEXT PRIMARY KEY,task TEXT UNIQUE NOT NULL,amount INTEGER NOT NULL,currency TEXT NOT NULL,
            revision INTEGER NOT NULL DEFAULT 0,status TEXT NOT NULL DEFAULT 'Pending',
            grant_json TEXT,delivered INTEGER NOT NULL DEFAULT 0);
            CREATE TABLE IF NOT EXISTS events(id TEXT PRIMARY KEY,order_id TEXT NOT NULL,revision INTEGER NOT NULL);")?;
        Ok(Self {
            db,
            provider,
            issuer,
            accepting: false,
        })
    }
    pub fn order(&self, task: Uuid, quote: Quote) -> Result<Uuid> {
        if task.is_nil() {
            return Err("invalid task".into());
        }
        let key = task.to_string();
        let old: Option<String> = self
            .db
            .query_row("SELECT id FROM orders WHERE task=?1", [&key], |r| r.get(0))
            .optional()?;
        if let Some(id) = old {
            return Ok(id.parse()?);
        }
        if !self.accepting {
            return Err("checkout disabled".into());
        }
        let id = Uuid::new_v4();
        let (amount, currency) = quote.price();
        self.db.execute(
            "INSERT INTO orders(id,task,amount,currency) VALUES(?1,?2,?3,?4)",
            params![id.to_string(), key, amount, currency],
        )?;
        Ok(id)
    }
    pub fn recover(&self, id: Uuid) -> Result<Option<Receipt>> {
        let data: Option<String> = self
            .db
            .query_row(
                "SELECT grant_json FROM orders WHERE id=?1 AND status='Paid'",
                [id.to_string()],
                |r| r.get(0),
            )
            .optional()?
            .flatten();
        Ok(data.map(|s| serde_json::from_str(&s)).transpose()?)
    }
    pub fn reconcile(
        &mut self,
        event: Uuid,
        notice: &Status,
        signature: &[u8],
        lookup: &Status,
        proof: &[u8],
    ) -> Result<Option<Receipt>> {
        if event.is_nil() || notice != lookup || notice.revision == 0 || notice.currency.len() != 3
        {
            return Err("inconsistent callback".into());
        }
        self.provider.verify_strict(
            &notice.message(Some(event)),
            &Signature::from_slice(signature)?,
        )?;
        self.provider
            .verify_strict(&lookup.message(None), &Signature::from_slice(proof)?)?;
        self.record(event, notice)
    }
    /// Only callable by the local merchant adapter after webhook authentication
    /// and a fresh lookup over the provider's authenticated transport.
    pub fn record_provider_state(
        &mut self,
        event: Uuid,
        order: Uuid,
        amount: u32,
        currency: String,
        state: State,
    ) -> Result<Option<Receipt>> {
        if event.is_nil() || order.is_nil() {
            return Err("invalid identifier".into());
        }
        // Provider events can arrive out of order. Assign a monotone rank to
        // the *retrieved* checkout state, never the browser's return status.
        let revision = match state {
            State::Pending => 1,
            State::Failed => 2,
            State::Cancelled => 3,
            State::Paid => 4,
            State::Refunded => 5,
        };
        self.record(
            event,
            &Status {
                order,
                amount,
                currency,
                state,
                revision,
            },
        )
    }
    fn record(&mut self, event: Uuid, notice: &Status) -> Result<Option<Receipt>> {
        let tx = self.db.transaction()?;
        let key = notice.order.to_string();
        let (task, amount, currency, revision, state): (String, u32, String, u32, String) = tx
            .query_row(
                "SELECT task,amount,currency,revision,status FROM orders WHERE id=?1",
                [&key],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
            )?;
        if amount != notice.amount || currency != notice.currency {
            return Err("quote mismatch".into());
        }
        let inserted = tx.execute(
            "INSERT OR IGNORE INTO events VALUES(?1,?2,?3)",
            params![event.to_string(), key, notice.revision],
        )?;
        if inserted == 0 {
            let (old, seq): (String, u32) = tx.query_row(
                "SELECT order_id,revision FROM events WHERE id=?1",
                [event.to_string()],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?;
            if old != key || seq != notice.revision {
                return Err("event conflict".into());
            }
        }
        if notice.revision == revision && format!("{:?}", notice.state) != state {
            return Err("revision conflict".into());
        }
        if inserted == 1 && notice.revision > revision && state != "Refunded" {
            if state == "Paid" && !matches!(notice.state, State::Refunded | State::Paid) {
                return Err("manual review".into());
            }
            if state == "Cancelled" && notice.state == State::Paid {
                return Err("manual review".into());
            }
            let receipt = if notice.state == State::Paid {
                let grant = Grant {
                    order: notice.order,
                    task: task.parse()?,
                    version: 1,
                };
                let signature = self.issuer.sign(&grant.message()).to_bytes().to_vec();
                Some(serde_json::to_string(&Receipt { grant, signature })?)
            } else {
                None
            };
            tx.execute(
                "UPDATE orders SET status=?1,revision=?2,grant_json=?3 WHERE id=?4",
                params![format!("{:?}", notice.state), notice.revision, receipt, key],
            )?;
        }
        tx.commit()?;
        self.recover(notice.order)
    }
    pub fn summary(&self, order: Uuid, task: Uuid) -> Result<serde_json::Value> {
        let key = order.to_string();
        let (amount, currency, status, delivered): (u32, String, String, bool) =
            self.db.query_row(
                "SELECT amount,currency,status,delivered FROM orders WHERE id=?1 AND task=?2",
                params![key, task.to_string()],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )?;
        let receipt = self.recover(order)?;
        if receipt
            .as_ref()
            .is_some_and(|v| !v.valid(&self.issuer.verifying_key(), task, order))
        {
            return Err("untrusted grant".into());
        }
        Ok(
            serde_json::json!({"order":order,"amount":amount,"currency":currency,"state":status,"delivered":delivered,"receipt":receipt}),
        )
    }
    pub fn delivered_with_consent(&self, order: Uuid, consent: bool) -> Result<bool> {
        if !consent {
            return Ok(false);
        }
        Ok(self.db.execute(
            "UPDATE orders SET delivered=1 WHERE id=?1 AND status='Paid' AND delivered=0",
            [order.to_string()],
        )? == 1)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use diskotter_delivery::Session;
    fn key() -> SigningKey {
        let mut bytes = [0; 32];
        bytes[..16].copy_from_slice(Uuid::new_v4().as_bytes());
        bytes[16..].copy_from_slice(Uuid::new_v4().as_bytes());
        SigningKey::from_bytes(&bytes)
    }
    #[test]
    fn thirty_sandbox_orders() {
        let provider = key();
        let issuer = key();
        let public = issuer.verifying_key();
        let mut db = Ledger::new(
            Connection::open_in_memory().unwrap(),
            provider.verifying_key(),
            issuer,
        )
        .unwrap();
        for i in 0..30 {
            let session = Session::new([i; 32], b"verified");
            let task = session.task;
            db.accepting = false;
            assert!(db.order(task, Quote::Cny49).is_err());
            db.accepting = true;
            let order = db.order(task, Quote::Cny49).unwrap();
            let status = Status {
                order,
                amount: 4900,
                currency: "CNY".into(),
                revision: 2,
                state: State::Paid,
            };
            let mut send = |s: Status, id: Uuid| {
                db.reconcile(
                    id,
                    &s,
                    &provider.sign(&s.message(Some(id))).to_bytes(),
                    &s,
                    &provider.sign(&s.message(None)).to_bytes(),
                )
            };
            let event = Uuid::new_v4();
            match i % 6 {
                0 => {
                    send(status, event).unwrap().unwrap();
                }
                1 => {
                    let first = send(status.clone(), event).unwrap();
                    assert_eq!(first, send(status, event).unwrap())
                }
                2 => {
                    let first = send(status.clone(), event).unwrap();
                    assert_eq!(
                        first,
                        send(
                            Status {
                                revision: 1,
                                state: State::Failed,
                                ..status
                            },
                            Uuid::new_v4()
                        )
                        .unwrap()
                    )
                }
                3 => {
                    assert!(send(
                        Status {
                            state: State::Cancelled,
                            ..status
                        },
                        event
                    )
                    .unwrap()
                    .is_none());
                    continue;
                }
                4 => {
                    assert!(send(
                        Status {
                            amount: 1,
                            ..status
                        },
                        event
                    )
                    .is_err());
                    continue;
                }
                _ => {
                    send(status.clone(), event).unwrap();
                    assert!(send(
                        Status {
                            revision: 3,
                            state: State::Refunded,
                            ..status
                        },
                        Uuid::new_v4()
                    )
                    .unwrap()
                    .is_none());
                    continue;
                }
            }
            db.accepting = false;
            assert_eq!(order, db.order(task, Quote::Usd29).unwrap());
            let mut proof = db.recover(order).unwrap().unwrap();
            assert!(session.retry(&public, &proof, order, [i; 32], b"verified", false));
            assert!(!session.retry(&public, &proof, order, [i; 32], b"changed", false));
            proof.signature[1] ^= 1;
            assert!(!session.retry(&public, &proof, order, [i; 32], b"verified", false));
            assert!(!db.delivered_with_consent(order, false).unwrap());
            assert!(db.delivered_with_consent(order, true).unwrap());
        }
    }
}
