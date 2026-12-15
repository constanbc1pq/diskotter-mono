//! Private stdin bridge. Never serve it directly or put secrets in argv.
#![forbid(unsafe_code)]
use diskotter_orders::{Ledger, Quote, State};
use ed25519_dalek::SigningKey;
use rusqlite::Connection;
use serde::Deserialize;
use serde_json::Value;
use std::io::Read;
use uuid::Uuid;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    seed: [u8; 32],
    #[serde(default)]
    accepting: bool,
    command: Task,
}
#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
enum Task {
    Create {
        task: Uuid,
        quote: Quote,
    },
    Status {
        task: Uuid,
        order: Uuid,
    },
    Confirm {
        task: Uuid,
        order: Uuid,
    },
    Verified {
        task: Uuid,
        order: Uuid,
        event: Uuid,
        amount: u32,
        currency: String,
        state: State,
    },
}
fn run() -> Result<Value, Box<dyn std::error::Error>> {
    let path = std::env::args_os().nth(1).ok_or("database required")?;
    let mut raw = Vec::new();
    std::io::stdin().take(4097).read_to_end(&mut raw)?;
    if raw.len() > 4096 {
        return Err("request too large".into());
    }
    let req: Input = serde_json::from_slice(&raw)?;
    if req.seed == [0; 32] {
        return Err("issuer unavailable".into());
    }
    let issuer = SigningKey::from_bytes(&req.seed);
    let db = Connection::open(path)?;
    db.busy_timeout(std::time::Duration::from_secs(4))?;
    let mut ledger = Ledger::new(db, issuer.verifying_key(), issuer)?;
    ledger.accepting = req.accepting;
    let (task, order) = match req.command {
        Task::Create { task, quote } => (task, ledger.order(task, quote)?),
        Task::Status { task, order } => (task, order),
        Task::Confirm { task, order } => {
            ledger.summary(order, task)?;
            ledger.delivered_with_consent(order, true)?;
            (task, order)
        }
        Task::Verified {
            task,
            order,
            event,
            amount,
            currency,
            state,
        } => {
            ledger.summary(order, task)?;
            ledger.record_provider_state(event, order, amount, currency, state)?;
            (task, order)
        }
    };
    ledger.summary(order, task)
}
fn main() {
    match run() {
        Ok(v) => println!("{}", v),
        Err(_) => {
            eprintln!("order unavailable or inconsistent");
            std::process::exit(1)
        }
    }
}
