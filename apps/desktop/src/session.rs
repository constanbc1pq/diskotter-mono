//! All source data stays in the worker. The merchant receives random IDs only.
//! A checkpoint is a recipe for comparing a fresh scan, never a list of extents.
use crate::{
    export::{self, disk, Workspace},
    jobs::{Job, Mode},
};
use diskotter_delivery::{Proof, Receipt, Session};
use ed25519_dalek::VerifyingKey;
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    io::{Read, Write},
    path::Path,
    sync::OnceLock,
    time::Duration,
};
use uuid::Uuid;
type Result<T> = std::result::Result<T, &'static str>;
const SESSION: &str = "DiskOtter-task.json";
const ORDER: &str = "order.json";
const GRANT: &str = "authorization.json";
const REFUND: &str = "refunded.json";
const DELIVERED: &str = "export-completed.json";
#[derive(Deserialize)]
pub struct Settings {
    pub export_policy: String,
    purchase_enabled: bool,
    mac_export_policy: String,
    mac_approved_configurations: Vec<String>,
    mac_purchase_enabled: bool,
    checkout_mode: String,
    receipt_verification_key_hex: String,
    checkout_origin: String,
    approved_configurations: Vec<String>,
    disabled_configurations: Vec<String>,
    #[cfg(any(windows, target_os = "macos"))]
    pub disabled_buses: Vec<String>,
    #[cfg(any(windows, target_os = "macos"))]
    pub disabled_models: Vec<String>,
    support_url: String,
    feedback_url: String,
}
pub fn settings() -> &'static Settings {
    static S: OnceLock<Settings> = OnceLock::new();
    S.get_or_init(|| {
        serde_json::from_str(include_str!("../../../config/public.json"))
            .expect("public configuration")
    })
}
#[cfg(all(test, target_os = "macos"))]
thread_local! {static FIXTURE_KEY:std::cell::Cell<Option<VerifyingKey>>=const{std::cell::Cell::new(None)};}
fn key() -> Result<VerifyingKey> {
    #[cfg(all(test, target_os = "macos"))]
    if let Some(k) = FIXTURE_KEY.get() {
        return Ok(k);
    }
    let s = &settings().receipt_verification_key_hex;
    if s.len() != 64 || !s.is_ascii() {
        return Err("checkout_disabled");
    }
    let mut bytes = [0; 32];
    for (i, v) in bytes.iter_mut().enumerate() {
        *v = u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).map_err(|_| "checkout_disabled")?;
    }
    VerifyingKey::from_bytes(&bytes)
        .ok()
        .filter(|k| !k.is_weak())
        .ok_or("checkout_disabled")
}
fn origin() -> Result<String> {
    let s = &settings().checkout_origin;
    let url = reqwest::Url::parse(s).map_err(|_| "checkout_disabled")?;
    if url.scheme() != "https" || url.origin().ascii_serialization() != *s {
        return Err("checkout_disabled");
    }
    Ok(s.clone())
}
fn export_policy() -> &'static str {
    if cfg!(target_os = "macos") {
        &settings().mac_export_policy
    } else {
        &settings().export_policy
    }
}
pub fn preview() -> bool {
    export_policy() == "preview"
}
fn enabled() -> bool {
    let s = settings();
    (if cfg!(target_os = "macos") {
        s.mac_purchase_enabled
    } else {
        s.purchase_enabled
    }) && matches!(s.checkout_mode.as_str(), "pilot" | "test")
        && export_policy() == "licensed"
        && key().is_ok()
        && origin().is_ok()
}
pub fn public() -> Value {
    let s = settings();
    json!({"mac":cfg!(target_os="macos"),"preview":preview(),"can_buy":enabled(),"can_retry":key().is_ok(),
 "pilot":s.checkout_mode=="pilot","support":s.support_url,"feedback":s.feedback_url,"version":env!("CARGO_PKG_VERSION")})
}
impl Workspace {
    fn load<T: DeserializeOwned>(&self, name: &str) -> Result<Option<T>> {
        let path = self.folder.join(name);
        if !path.try_exists().map_err(|_| "invalid_batch")? {
            return Ok(None);
        }
        if path.is_symlink() || !path.is_file() || disk(&path)? != self.destination {
            return Err("invalid_batch");
        }
        let file = std::fs::File::open(path).map_err(|_| "invalid_batch")?;
        if file.metadata().map_err(|_| "invalid_batch")?.len() > 65536 {
            return Err("invalid_batch");
        }
        serde_json::from_reader(file.take(65537))
            .map(Some)
            .map_err(|_| "invalid_batch")
    }
    fn write<T: Serialize>(&self, name: &str, value: &T) -> Result<()> {
        if disk(&self.folder)? != self.destination {
            return Err("unknown_disk");
        }
        let mut tmp = tempfile::NamedTempFile::new_in(&self.folder).map_err(|_| "cannot_create")?;
        serde_json::to_writer(&mut tmp, value).map_err(|_| "write_failed")?;
        tmp.as_file().sync_all().map_err(|_| "write_failed")?;
        if disk(&self.folder)? != self.destination {
            return Err("unknown_disk");
        }
        tmp.persist_noclobber(self.folder.join(name))
            .map_err(|_| "cannot_commit")?;
        Ok(())
    }
    fn identity(&self, job: &Job, layout: usize) -> Result<([u8; 32], Vec<u8>)> {
        let set = serde_json::to_vec(&(job.mode, job.input_type(), layout, &self.hash))
            .map_err(|_| "invalid_batch")?;
        Ok((Sha256::digest(self.hash.as_bytes()).into(), set))
    }
    fn ticket(&self, job: &Job, layout: usize, create: bool) -> Result<Session> {
        let (input, set) = self.identity(job, layout)?;
        match self.load::<Session>(SESSION)? {
            Some(s) if s.matches(input, &set) => Ok(s),
            None if create => {
                let s = Session::new(input, &set);
                self.write(SESSION, &s)?;
                Ok(s)
            }
            _ => Err("invalid_batch"),
        }
    }
    fn revoked(&self) -> Result<bool> {
        Ok(self.load::<Uuid>(REFUND)?.is_some())
    }
    fn grant(&self, s: &Session, order: Uuid, job: &Job, layout: usize) -> Result<()> {
        let r = self.load::<Receipt>(GRANT)?.ok_or("unpaid")?;
        let (input, set) = self.identity(job, layout)?;
        if !s.retry(&key()?, &r, order, input, &set, self.revoked()?) {
            return Err("invalid_authorization");
        }
        Ok(())
    }
}
pub(crate) fn save_hint(job: &Job, layout: usize, items: &[usize], ws: &Workspace) -> Result<()> {
    if ws.load::<Value>("scan.json")?.is_none() {
        ws.write(
            "scan.json",
            &json!({"version":2,"mode":job.mode,"input":job.input_type(),"layout":layout,
    "recursive":job.scope.get().map(|s|s.2),"count":items.len()}),
        )?;
    }
    Ok(())
}
fn configuration(job: &Job) -> &'static str {
    if job.input_type() == "history" {
        return "local_history";
    }
    #[cfg(target_os = "macos")]
    if let Some(class) = job.mac_class() {
        return class;
    }
    match job.mode {
        Mode::Folder if job.scope.get().is_some_and(|s| s.2) => "ntfs_recursive",
        Mode::Folder => "ntfs_direct",
        Mode::Formatted => "ntfs_formatted",
        Mode::Deleted => "ntfs_deleted",
        Mode::Card => "card",
        _ => "diagnostics",
    }
}
fn inspect(job: &Job, layout: usize, items: &[usize], ws: &Workspace) -> Result<Value> {
    let results = job.results()?;
    let group = &results[layout];
    let policy = settings();
    let base = configuration(job);
    let mac_class;
    let class = if cfg!(target_os = "macos") {
        let prefix = if base.starts_with("mac_") { "" } else { "mac_" };
        let scope = match job.scope.get() {
            Some((_, _, true)) => "recursive",
            Some(_) => "direct",
            _ => "volume",
        };
        mac_class = format!("{prefix}{base}/{}/{scope}", job.input_type());
        mac_class.as_str()
    } else {
        base
    };
    let mut total = 0u64;
    let mut safe = !group.limited;
    let mut rows = Vec::new();
    if disk(&ws.folder)? != ws.destination {
        return Err("unknown_disk");
    }
    let mut log = std::fs::File::create_new(
        ws.folder
            .join(format!("validation-{}.jsonl", Uuid::new_v4())),
    )
    .map_err(|_| "cannot_create")?;
    for &item in items {
        job.check()?;
        let f = &group.candidates[item];
        let bytes = f.length.parse::<u64>().map_err(|_| "invalid_size")?;
        total = total.checked_add(bytes).ok_or("invalid_size")?;
        let evidence = f.validate(job);
        let video = evidence.format == "MP4 / MOV"
            || f.profile.is_some()
            || f.samples.is_some()
            || matches!(
                f.name
                    .rsplit('.')
                    .next()
                    .unwrap_or("")
                    .to_ascii_lowercase()
                    .as_str(),
                "mp4" | "mov" | "m4v" | "avi" | "mkv" | "mts" | "h264" | "mxf" | "3gp" | "webm"
            );
        let mut data = Vec::new();
        let decode = video && bytes <= 32 << 20 && evidence.result == "index_checked";
        let mut count = 0u64;
        let matched = f
            .stream(job, |b| {
                count = count.saturating_add(b.len() as u64);
                if count > bytes || job.check().is_err() {
                    return false;
                }
                if decode {
                    data.extend_from_slice(b)
                }
                true
            })
            .is_ok()
            && count == bytes
            && bytes > 0;
        job.check()?;
        let decoded = (matched && decode)
            .then(|| diskotter_inspect::decode::memory(data, || job.check().is_ok()));
        let ok = decoded.as_ref().is_some_and(|v| v.status == "decoded");
        let audio = decoded.as_ref().is_some_and(|v| v.audio_tracks > 0);
        let profile = if video {
            let Some(t) = evidence.tracks.iter().find(|t| t.kind == "video") else {
                let row = json!({"item":item,"result":"video_unverified","matched":matched,"eligible":false});
                writeln!(log, "{row}")
                    .and_then(|_| log.sync_data())
                    .map_err(|_| "write_failed")?;
                rows.push(row);
                safe = false;
                continue;
            };
            let (w, h) = t.dimensions.unwrap_or_default();
            safe &= w > 0 && h > 0;
            format!("{class}/{}-{w}x{h}", t.codec)
        } else {
            class.to_string()
        };
        let approved = (if cfg!(target_os = "macos") {
            &policy.mac_approved_configurations
        } else {
            &policy.approved_configurations
        })
        .contains(&profile)
            && !policy
                .disabled_configurations
                .iter()
                .any(|x| x == &profile || x == class);
        let known = matches!(
            f.origin,
            "deleted_record"
                | "recycle_pair"
                | "apfs_snapshot_deleted"
                | "apfs_snapshot_version"
                | "prior_layout"
                | "fat32_live"
                | "exfat_live"
                | "exfat_deleted_chain"
                | "exfat_deleted_contiguous"
        );
        let content = match evidence.result {
            "image_decoded" | "required_parts_checked" | "index_checked" => true,
            "unchecked" => !matches!(
                f.name
                    .rsplit('.')
                    .next()
                    .unwrap_or("")
                    .to_ascii_lowercase()
                    .as_str(),
                "jpg" | "jpeg" | "docx" | "xlsx"
            ),
            _ => false,
        };
        let proof = Proof {
            approved_configuration: approved,
            complete_bytes: matched,
            conflict: !known || !content,
            copy_verified: matched,
            attribution_verified: f.path.is_some() && known,
            video,
            proxy_or_excerpt: f.name.to_ascii_lowercase().ends_with(".lrv")
                || f.name
                    .to_ascii_lowercase()
                    .split(['_', '-', '.'])
                    .any(|p| p == "proxy")
                || f.samples.is_some()
                || f.profile.as_ref().is_some_and(|p| p.possible_proxy),
            decode_complete: ok,
            audio_expected: video,
            audio_complete: ok && audio,
            joins_verified: known && f.samples.is_none() && f.profile.is_none(),
        };
        let eligible = proof.eligible(true);
        safe &= eligible;
        let row = json!({"item":item,"format":evidence.format,"result":evidence.result,"detail":evidence.detail,"thumbnail":evidence.thumbnail,
    "decode":decoded,"matched":matched,"configuration":profile,"eligible":eligible});
        writeln!(log, "{row}")
            .and_then(|_| log.sync_data())
            .map_err(|_| "write_failed")?;
        rows.push(row);
    }
    job.confirm_source()?;
    let room = fs2::available_space(&ws.folder).map_err(|_| "space_unknown")?;
    let enough = room >= total.saturating_add(2 << 20);
    Ok(
        json!({"state":"Checked","rows":rows,"bytes":total.to_string(),"space":room.to_string(),"enough":enough,
 "eligible":safe&&enough&&enabled(),"configuration":class,"batch":&ws.hash[..24]}),
    )
}
fn post(endpoint: &str, task: Uuid, order: Option<Uuid>) -> Result<Value> {
    let mut body = json!({"task":task});
    if let Some(id) = order {
        body["order"] = json!(id)
    }
    let client = reqwest::blocking::Client::builder()
        .https_only(true)
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(25))
        .build()
        .map_err(|_| "offline")?;
    let reply = client
        .post(format!("{}/{endpoint}", origin()?))
        .header("X-DiskOtter-Mode", &settings().checkout_mode)
        .json(&body)
        .send()
        .map_err(|_| "offline")?;
    if !reply.status().is_success() {
        return Err("order_review");
    }
    let mut bytes = Vec::new();
    reply
        .take(32769)
        .read_to_end(&mut bytes)
        .map_err(|_| "offline")?;
    if bytes.len() > 32768 {
        return Err("order_review");
    }
    serde_json::from_slice(&bytes).map_err(|_| "order_review")
}
pub fn handle(
    job: &Job,
    layout: usize,
    mut items: Vec<usize>,
    folder: &Path,
    action: &str,
    output: Option<&Path>,
) -> Result<Value> {
    items.sort_unstable();
    items.dedup();
    let ws = export::prepare(job, layout, &items, folder, action == "check")?;
    let s = ws.ticket(job, layout, action == "check")?;
    if action == "check" {
        return inspect(job, layout, &items, &ws);
    }
    let old = ws.load::<Uuid>(ORDER)?;
    if ws.revoked()? {
        return Err("refunded");
    }
    if action == "retry" {
        let order = old.ok_or("unpaid")?;
        ws.grant(&s, order, job, layout)?;
        let n = export::save(job, layout, items, output.ok_or("invalid_folder")?)?;
        if ws.load::<Uuid>(DELIVERED)?.is_none() {
            ws.write(DELIVERED, &order)?
        }
        return Ok(json!({"state":"Saved","count":n,"order":order}));
    }
    let (route, oid) = match action {
        "begin" => {
            if !enabled() {
                return Err("checkout_disabled");
            }
            if old.is_some() && ws.load::<Receipt>(GRANT)?.is_some() {
                return Err("use_retry");
            }
            if inspect(job, layout, &items, &ws)?["eligible"] != true {
                return Err("ineligible");
            }
            ("begin", None)
        }
        "recover" if old.is_none() => ("lookup", None),
        "recover" | "cancel" => (action, Some(old.ok_or("unpaid")?)),
        "confirm" => {
            let order = old.ok_or("unpaid")?;
            ws.grant(&s, order, job, layout)?;
            if ws.load::<Uuid>(DELIVERED)? != Some(order) {
                return Err("not_delivered");
            }
            ("confirm-delivered", Some(order))
        }
        _ => return Err("invalid_selection"),
    };
    job.check()?;
    let reply = post(route, s.task, oid)?;
    let id: Uuid = serde_json::from_value(reply["order"].clone()).map_err(|_| "order_review")?;
    if id.is_nil() || old.is_some_and(|v| v != id) {
        return Err("order_review");
    }
    if old.is_none() {
        ws.write(ORDER, &id)?
    }
    let state = reply["state"].as_str().ok_or("order_review")?;
    let mut checkout = None;
    match state {
        "Paid" => {
            let receipt: Receipt = serde_json::from_value(reply["receipt"].clone())
                .map_err(|_| "invalid_authorization")?;
            if !receipt.valid(&key()?, s.task, id) {
                return Err("invalid_authorization");
            }
            match ws.load::<Receipt>(GRANT)? {
                None => ws.write(GRANT, &receipt)?,
                Some(v) if v == receipt => {}
                _ => return Err("invalid_authorization"),
            }
        }
        "Refunded" => ws.write(REFUND, &id)?,
        "Pending" if action == "begin" => {
            let link = reply["checkout"].as_str().ok_or("order_review")?;
            if !link.starts_with("https://checkout.stripe.com/")
                || link.chars().any(char::is_whitespace)
            {
                return Err("order_review");
            }
            checkout = Some(link)
        }
        "Pending" | "Cancelled" | "Failed" => {}
        _ => return Err("order_review"),
    }
    Ok(json!({"state":state,"order":id,"checkout":checkout,"delivered":reply["delivered"]==true}))
}

#[cfg(all(test, target_os = "macos"))]
#[test]
#[ignore = "uses scratch directories and generated image only"]
fn signed_retry_matrix() {
    use crate::export::lab::{BEFORE_COMMIT, TARGETS};
    use crate::jobs::Jobs;
    use ed25519_dalek::{Signer, SigningKey};
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let tasks = root.join("sessions");
    let outputs = root.join("outputs");
    std::fs::create_dir(&tasks).unwrap();
    std::fs::create_dir(&outputs).unwrap();
    TARGETS.set(Some((tasks.clone(), outputs.clone())));
    let signing = SigningKey::from_bytes(&Sha256::digest(Uuid::new_v4().as_bytes()).into());
    FIXTURE_KEY.set(Some(signing.verifying_key()));
    let src = root.join("sample.img");
    std::fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../qa/generated/PRIVATE_MARKER_NTFS.img"),
        &src,
    )
    .unwrap();
    for i in 0..30 {
        let mode = if i >= 20 {
            Mode::Apple
        } else if i % 2 == 0 {
            Mode::Deleted
        } else {
            Mode::Formatted
        };
        let scan = || {
            let jobs = Jobs::default();
            let token = jobs.open(mode, &src).unwrap();
            let job = jobs.find(&token.id).unwrap();
            if mode == Mode::Apple {
                job.mac_views().unwrap();
                job.mac_scan(Some(0), None, true, false).unwrap();
            } else {
                job.run(None).unwrap();
            }
            job
        };
        let dir = tasks.join(i.to_string());
        let out = outputs.join(i.to_string());
        std::fs::create_dir(&dir).unwrap();
        std::fs::create_dir(&out).unwrap();
        let job = scan();
        let checked = handle(&job, 0, vec![0], &dir, "check", None).unwrap();
        assert_eq!(checked["rows"][0]["matched"], true);
        assert_eq!(checked["eligible"], false);
        let ws = export::prepare(&job, 0, &[0], &dir, false).unwrap();
        let task = ws.ticket(&job, 0, false).unwrap();
        let order = Uuid::new_v4();
        ws.write(ORDER, &order).unwrap();
        let grant = diskotter_delivery::Grant {
            task: task.task,
            order,
            version: 1,
        };
        let receipt = Receipt {
            grant,
            signature: signing.sign(&grant.message()).to_bytes().to_vec(),
        };
        ws.write(GRANT, &receipt).unwrap();
        let err = [
            "cancelled",
            "no_space",
            "cannot_create",
            "source_changed",
            "write_failed",
        ][i % 5];
        BEFORE_COMMIT.set(Some(err));
        let retry = |j: &Job| handle(j, 0, vec![0], &ws.folder, "retry", Some(&out));
        assert_eq!(retry(&job), Err(err));
        assert!(!ws.folder.join(DELIVERED).exists());
        drop(job);
        let new = scan();
        assert_eq!(retry(&new).unwrap()["count"], 1);
        assert_eq!(retry(&new).unwrap()["count"], 1);
        assert_eq!(ws.load::<Uuid>(DELIVERED).unwrap(), Some(order));
        if i % 2 == 0 {
            ws.write(REFUND, &order).unwrap();
            assert_eq!(retry(&new), Err("refunded"));
        } else {
            let mut corrupt = receipt;
            corrupt.signature[0] ^= 1;
            std::fs::write(ws.folder.join(GRANT), serde_json::to_vec(&corrupt).unwrap()).unwrap();
            assert_eq!(retry(&new), Err("invalid_authorization"));
        }
    }
    FIXTURE_KEY.set(None);
    TARGETS.set(None);
}
