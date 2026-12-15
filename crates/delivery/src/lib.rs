//! Offline verification and task binding. Only random task/order IDs are
//! visible to the order service. No file or hardware identifiers leave the app.
#![forbid(unsafe_code)]
use ed25519_dalek::{Signature, VerifyingKey};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use uuid::Uuid;

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Grant {
    pub task: Uuid,
    pub order: Uuid,
    pub version: u8,
}
impl Grant {
    pub fn message(&self) -> Vec<u8> {
        let mut m = b"diskotter/task-export/v1\0".to_vec();
        m.extend(self.task.as_bytes());
        m.extend(self.order.as_bytes());
        m.push(self.version);
        m
    }
}
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Receipt {
    pub grant: Grant,
    pub signature: Vec<u8>,
}
impl Receipt {
    pub fn valid(&self, key: &VerifyingKey, task: Uuid, order: Uuid) -> bool {
        self.grant
            == Grant {
                task,
                order,
                version: 1,
            }
            && !task.is_nil()
            && !order.is_nil()
            && Signature::from_slice(&self.signature)
                .is_ok_and(|sig| key.verify_strict(&self.grant.message(), &sig).is_ok())
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Session {
    pub task: Uuid,
    version: u8,
    input: [u8; 32],
    nonce: Uuid,
    manifest: [u8; 32],
}
impl Session {
    fn binding(nonce: Uuid, input: [u8; 32], manifest: [u8; 32]) -> Uuid {
        let mut hash = Sha256::new();
        hash.update(b"diskotter/batch-binding/v2\0");
        hash.update(nonce.as_bytes());
        hash.update(input);
        hash.update(manifest);
        let digest = hash.finalize();
        let mut key = [0u8; 16];
        key.copy_from_slice(&digest[..16]);
        uuid::Builder::from_random_bytes(key).into_uuid()
    }
    pub fn new(input: [u8; 32], verified_set: &[u8]) -> Self {
        let nonce = Uuid::new_v4();
        let manifest = Sha256::digest(verified_set).into();
        Self {
            task: Self::binding(nonce, input, manifest),
            version: 2,
            input,
            nonce,
            manifest,
        }
    }
    pub fn matches(&self, input: [u8; 32], set: &[u8]) -> bool {
        self.version == 2
            && !self.nonce.is_nil()
            && input == self.input
            && self.manifest == <[u8; 32]>::from(Sha256::digest(set))
            && self.task == Self::binding(self.nonce, input, self.manifest)
    }
    pub fn retry(
        &self,
        key: &VerifyingKey,
        receipt: &Receipt,
        order: Uuid,
        input: [u8; 32],
        verified_set: &[u8],
        revoked: bool,
    ) -> bool {
        !revoked && self.matches(input, verified_set) && receipt.valid(key, self.task, order)
    }
}

#[derive(Clone, Copy, Default)]
pub struct Proof {
    pub approved_configuration: bool,
    pub complete_bytes: bool,
    pub conflict: bool,
    pub copy_verified: bool,
    pub attribution_verified: bool,
    pub video: bool,
    pub proxy_or_excerpt: bool,
    pub decode_complete: bool,
    pub audio_expected: bool,
    pub audio_complete: bool,
    pub joins_verified: bool,
}
impl Proof {
    pub fn eligible(&self, sales_enabled: bool) -> bool {
        sales_enabled
            && self.approved_configuration
            && self.complete_bytes
            && !self.conflict
            && self.copy_verified
            && self.attribution_verified
            && !self.proxy_or_excerpt
            && (!self.video
                || self.decode_complete
                    && self.joins_verified
                    && (!self.audio_expected || self.audio_complete))
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Update {
    pub build: u64,
    pub minimum_session: u8,
    pub sha256: [u8; 32],
}
impl Update {
    pub fn message(&self) -> Vec<u8> {
        let mut m = b"diskotter/update/windows-x64/v1\0".to_vec();
        m.extend(self.build.to_be_bytes());
        m.push(self.minimum_session);
        m.extend(self.sha256);
        m
    }
    pub fn verified(
        &self,
        key: &VerifyingKey,
        current: u64,
        signature: &[u8],
        download: &[u8],
    ) -> bool {
        self.build > current
            && self.minimum_session <= 1
            && !download.is_empty()
            && self.sha256 == <[u8; 32]>::from(Sha256::digest(download))
            && Signature::from_slice(signature)
                .is_ok_and(|s| key.verify_strict(&self.message(), &s).is_ok())
    }
}
#[test]
fn fail_closed() {
    let mut v = Proof {
        approved_configuration: true,
        complete_bytes: true,
        copy_verified: true,
        attribution_verified: true,
        ..Default::default()
    };
    assert!(v.eligible(true));
    assert!(!v.eligible(false));
    v.video = true;
    v.audio_expected = true;
    assert!(!v.eligible(true));
    v.decode_complete = true;
    v.joins_verified = true;
    assert!(!v.eligible(true));
    v.audio_complete = true;
    assert!(v.eligible(true));
    v.proxy_or_excerpt = true;
    assert!(!v.eligible(true));
}

#[test]
fn edited_local_commitment_does_not_rebind_a_signed_task() {
    let mut original = Session::new([1; 32], b"file-list");
    assert!(original.matches([1; 32], b"file-list"));
    original.input = [3; 32];
    assert!(!original.matches([3; 32], b"file-list"));
    original.manifest = Sha256::digest(b"different").into();
    assert!(!original.matches([3; 32], b"different"));
}
#[test]
fn reject_thirty_incomplete_proofs() {
    let full = Proof {
        approved_configuration: true,
        complete_bytes: true,
        copy_verified: true,
        attribution_verified: true,
        video: true,
        decode_complete: true,
        audio_expected: true,
        audio_complete: true,
        joins_verified: true,
        ..Default::default()
    };
    for mask in 1..=30 {
        let mut candidate = full;
        candidate.proxy_or_excerpt = mask & 1 != 0;
        candidate.audio_complete = mask & 2 == 0;
        candidate.joins_verified = mask & 4 == 0;
        candidate.decode_complete = mask & 8 == 0;
        candidate.conflict = mask & 16 != 0;
        assert!(!candidate.eligible(true));
        assert!(!candidate.eligible(false));
    }
    assert!(!full.eligible(false));
    assert!(full.eligible(true));
}
