//! The system status: every recording server with its storages, and every camera with how it
//! is, kept in memory and filled only while someone looks at it. A request for the status
//! counts as looking for 90 seconds; after that nothing is asked any more, of anybody.
//!
//! What there is comes from the configuration API (three lists, every five minutes; never a
//! task); how it is comes from each recording server itself, over SOAP (recorders.rs): its state
//! every 30 s, its storages every 60 s, its cameras every 15 s, their streams every 30 s. A
//! recording server that does not answer is left alone as recorders.rs says, and the rest of
//! its round is skipped. Every figure carries the time it is from, and what could not be read
//! says so in a sentence.
//!
//! Modelled on the System Status plugin of mscp (Background/SystemStatusBackgroundPlugin.Health.cs,
//! HealthModels.cs): probe first, the same calls, the same thresholds for a full storage.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::{Extension, Json};
use chrono::{DateTime, Utc};
use futures::future::join_all;
use futures::StreamExt;
use serde::Serialize;
use serde_json::{json, Value};
use tokio::sync::{watch, Notify};

use crate::api::{AppState, Me};
use crate::milestone::{Milestone, Visible};
use crate::recorders::{field, Checked, DeviceStatistics, DeviceStatus, Recorder, Recorders, StorageStatus};
use crate::sync::Conn;

/// A request for the status keeps the polling going for this long.
const WATCHED_FOR: Duration = Duration::from_secs(90);
/// While watched, what is due is looked for this often.
const TICK: Duration = Duration::from_secs(5);
/// While nobody looks, a round every minute all the same: the downtime of cameras (`downtime.rs`)
/// is known only from what the rounds saw.
pub const UNWATCHED_EVERY: Duration = Duration::from_secs(60);
const INVENTORY_EVERY: Duration = Duration::from_secs(300);
/// After the lists could not be read they are tried again this much later.
const INVENTORY_RETRY: Duration = Duration::from_secs(30);
const STORAGE_CONFIG_EVERY: Duration = Duration::from_secs(1800);
const STORAGE_CONFIG_RETRY: Duration = Duration::from_secs(300);
const STATE_EVERY: Duration = Duration::from_secs(30);
const STORAGE_EVERY: Duration = Duration::from_secs(60);
const DEVICE_STATUS_EVERY: Duration = Duration::from_secs(15);
const STATISTICS_EVERY: Duration = Duration::from_secs(30);
/// "Refresh" asks everything at once, but not more often than this.
const REFRESH_EVERY: Duration = Duration::from_secs(5);
/// How long "Refresh" waits for its round before it answers with what there is.
const REFRESH_WAIT: Duration = Duration::from_secs(20);
/// At most this many recording servers are polled at once.
const MAX_PARALLEL: usize = 4;
/// A storage this full is worth a warning, and this full is critical (the plugin's thresholds).
pub const ALERT_PERCENT: f64 = 90.0;
pub const CRITICAL_PERCENT: f64 = 95.0;

pub const DEFAULT_TAKE: usize = 16;
pub const MAX_TAKE: usize = 200;

// ---------- when something is asked

/// Whether someone is looking: the last request for the status is not older than 90 seconds.
pub fn watched(last_request: Option<Instant>, now: Instant) -> bool {
    last_request.is_some_and(|at| now.saturating_duration_since(at) <= WATCHED_FOR)
}

/// Whether something asked `every` so often is due: never tried, or tried that long ago.
pub fn due(tried: Option<Instant>, every: Duration, now: Instant) -> bool {
    tried.is_none_or(|at| now.saturating_duration_since(at) >= every)
}

// ---------- what there is: cameras with their hardware and recording server

/// One camera of the configuration with where it belongs. Ids are kept as Milestone writes them.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Camera {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    pub hardware_id: String,
    pub hardware_name: String,
    pub address: String,
    /// False only when the hardware is known and switched off.
    pub hardware_enabled: bool,
    /// The camera's own switch "Recording" (`recordingEnabled`); true when Milestone does not say.
    pub recording_enabled: bool,
    /// Empty when the hardware or its recording server is not in the lists.
    pub recorder_id: String,
    pub recorder_name: String,
}

/// The id of what an item belongs to, when that is a `kind` ("hardware", "recordingServers").
fn parent(item: &Value, kind: &str) -> String {
    let parent = &item["relations"]["parent"];
    if parent["type"].as_str().is_some_and(|t| !t.eq_ignore_ascii_case(kind)) {
        return String::new();
    }
    parent["id"].as_str().unwrap_or("").trim().to_string()
}

fn switched_on(item: &Value) -> bool {
    !field(item, "enabled").eq_ignore_ascii_case("false")
}

/// Camera → hardware → recording server, out of the three lists, by name. A camera whose
/// hardware or recording server is missing stays, with no recording server.
pub fn join(recorders: &[Recorder], hardware: &[Value], cameras: &[Value]) -> Vec<Camera> {
    let recorders: HashMap<String, &Recorder> = recorders.iter().map(|r| (r.id.to_lowercase(), r)).collect();
    let hardware: HashMap<String, &Value> = hardware.iter().filter(|h| h.is_object()).map(|h| (field(h, "id").to_lowercase(), h)).collect();
    let mut all: Vec<Camera> = cameras
        .iter()
        .filter(|c| c.is_object() && !field(c, "id").is_empty())
        .map(|c| {
            let id = field(c, "id");
            let name = [field(c, "name"), field(c, "displayName"), id.clone()].into_iter().find(|n| !n.is_empty()).unwrap_or_default();
            let hardware_id = parent(c, "hardware");
            let hw = hardware.get(&hardware_id.to_lowercase());
            let recorder = hw.and_then(|h| recorders.get(&parent(h, "recordingServers").to_lowercase()));
            Camera {
                id,
                name,
                enabled: switched_on(c),
                hardware_id,
                hardware_name: hw.map(|h| field(h, "name")).unwrap_or_default(),
                address: hw.map(|h| field(h, "address")).unwrap_or_default(),
                hardware_enabled: hw.is_none_or(|h| switched_on(h)),
                recording_enabled: !field(c, "recordingEnabled").eq_ignore_ascii_case("false"),
                recorder_id: recorder.map(|r| r.id.clone()).unwrap_or_default(),
                recorder_name: recorder.map(|r| r.name.clone()).unwrap_or_default(),
            }
        })
        .collect();
    all.sort_by_cached_key(|a| (natural_key(&a.name), a.id.clone()));
    all
}

/// One hardware (the device cameras belong to) as the tree lists it, with the ids of its cameras.
#[derive(Debug, Clone, PartialEq, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HardwareRow {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    pub address: String,
    pub model: String,
    /// Empty when its recording server is not in the list.
    pub recorder_id: String,
    pub camera_ids: Vec<String>,
}

/// The hardware list with where each belongs and which of the joined cameras are its own, by name.
pub fn hardware_rows(recorders: &[Recorder], hardware: &[Value], cameras: &[Camera]) -> Vec<HardwareRow> {
    let mut all: Vec<HardwareRow> = hardware
        .iter()
        .filter(|h| h.is_object() && !field(h, "id").is_empty())
        .map(|h| {
            let id = field(h, "id");
            let on = parent(h, "recordingServers");
            HardwareRow {
                name: [field(h, "name"), field(h, "displayName"), id.clone()].into_iter().find(|n| !n.is_empty()).unwrap_or_default(),
                enabled: switched_on(h),
                address: field(h, "address"),
                model: field(h, "model"),
                recorder_id: recorders.iter().find(|r| !on.is_empty() && r.id.eq_ignore_ascii_case(&on)).map(|r| r.id.clone()).unwrap_or_default(),
                camera_ids: cameras.iter().filter(|c| c.hardware_id.eq_ignore_ascii_case(&id)).map(|c| c.id.clone()).collect(),
                id,
            }
        })
        .collect();
    all.sort_by_cached_key(|a| (natural_key(&a.name), natural_key(&a.address), a.id.clone()));
    all
}

/// `maxSize` (MB) and `retainMinutes` of each storage a recording server is configured with, by id.
fn storage_config(list: &[Value]) -> HashMap<String, (Option<u64>, Option<u64>)> {
    list.iter().filter(|s| s.is_object()).map(|s| (field(s, "id").to_lowercase(), (field(s, "maxSize").parse().ok(), field(s, "retainMinutes").parse().ok()))).collect()
}

// ---------- how a camera is

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum CamState {
    Online,
    Offline,
    Unlicensed,
    Disabled,
    #[default]
    Unknown,
}

impl CamState {
    pub(crate) fn name(self) -> &'static str {
        match self {
            CamState::Online => "online",
            CamState::Offline => "offline",
            CamState::Unlicensed => "unlicensed",
            CamState::Disabled => "disabled",
            CamState::Unknown => "unknown",
        }
    }

    /// Everything that is neither fine nor switched off on purpose.
    pub fn problem(self) -> bool {
        !matches!(self, CamState::Online | CamState::Disabled)
    }

    /// For sorting by state: what needs attention first.
    fn rank(self) -> u8 {
        match self {
            CamState::Offline => 0,
            CamState::Unlicensed => 1,
            CamState::Unknown => 2,
            CamState::Online => 3,
            CamState::Disabled => 4,
        }
    }
}

/// What is known from the recording server of a camera.
#[derive(Debug, Clone, Copy)]
pub enum Link<'a> {
    /// The lists do not say which recording server the camera belongs to.
    NoRecorder,
    /// The recording server is switched off in Milestone.
    RecorderOff,
    /// Milestone gave no token to ask recording servers with.
    NoToken,
    /// The recording server does not answer.
    Down,
    /// It was not asked yet.
    Waiting,
    /// It answered, without this camera.
    Missing,
    Says(&'a DeviceStatus),
}

/// The state of a camera and why, as a short sentence (empty when it is fine). What the
/// configuration switches off is `disabled` whatever else is known.
/// Why a camera's state is not known when its recording server does not answer.
pub const RECORDER_DOWN: &str = "The recording server does not answer";

pub fn derive(enabled: bool, hardware_enabled: bool, link: Link) -> (CamState, &'static str) {
    if !enabled {
        return (CamState::Disabled, "Disabled");
    }
    if !hardware_enabled {
        return (CamState::Disabled, "The hardware is disabled");
    }
    let s = match link {
        Link::NoRecorder => return (CamState::Unknown, "Milestone does not say which recording server this camera belongs to"),
        Link::RecorderOff => return (CamState::Unknown, "The recording server is disabled"),
        Link::NoToken => return (CamState::Unknown, "Milestone gave the service no token for the recording servers"),
        Link::Down => return (CamState::Unknown, RECORDER_DOWN),
        Link::Waiting => return (CamState::Unknown, "No status yet"),
        // Measured on 2026 R2: the recording server leaves cameras it is not running out of its answer,
        // and closes a video connection to them at once. So this is a camera without video, not an unknown.
        Link::Missing => return (CamState::Offline, "Not running on the recording server: it reports no status for this camera"),
        Link::Says(s) => s,
    };
    if s.not_licensed {
        (CamState::Unlicensed, "Not licensed")
    } else if !s.enabled {
        (CamState::Disabled, "Disabled on the recording server")
    } else if s.no_connection {
        (CamState::Offline, "No connection to the camera")
    } else if s.error && !s.started {
        (CamState::Offline, "Not started because of an error")
    } else if s.error {
        // Started, and still an error: not what "online" promises.
        (CamState::Offline, if s.overflow { "Media overflow" } else if s.writing_gop { "The recording server cannot write to its database" } else { "The recording server reports an error" })
    } else if !s.started {
        (CamState::Offline, "Not started")
    } else {
        (CamState::Online, "")
    }
}

/// One camera as the page lists it. Figures of the stream are those of the default live stream.
#[derive(Debug, Clone, PartialEq, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct DeviceRow {
    pub id: String,
    pub name: String,
    pub recorder_id: String,
    pub recorder_name: String,
    pub hardware_id: String,
    pub hardware_name: String,
    pub address: String,
    pub enabled: bool,
    pub state: CamState,
    pub reason: String,
    pub recording: bool,
    /// The camera is switched on and its own switch "Recording" is off: it never records.
    pub recording_off: bool,
    pub motion: bool,
    pub overflow: bool,
    pub db_repair: bool,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub codec: Option<String>,
    pub fps: Option<f64>,
    pub fps_requested: Option<f64>,
    pub bytes_per_second: Option<u64>,
    pub used_bytes: Option<u64>,
    /// When the recording server said how the camera is. None when it never did.
    pub at: Option<String>,
}

// ---------- storages and what is wrong

/// How full a storage is, in percent of what is used and free together. None when both are zero.
pub fn percent(used: u64, free: u64) -> Option<f64> {
    let total = used as f64 + free as f64;
    (total > 0.0).then(|| used as f64 / total * 100.0)
}

/// "ok", "warn" from 90 %, "bad" from 95 % or when the storage is not available.
pub fn level(available: bool, percent: Option<f64>) -> &'static str {
    match percent {
        _ if !available => "bad",
        Some(p) if p >= CRITICAL_PERCENT => "bad",
        Some(p) if p >= ALERT_PERCENT => "warn",
        _ => "ok",
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StorageOut {
    pub id: String,
    pub name: String,
    pub path: String,
    pub archive: bool,
    pub available: bool,
    pub used: u64,
    pub free: u64,
    pub total: u64,
    /// Rounded to one decimal.
    pub percent: Option<f64>,
    pub level: &'static str,
    pub max_size_mb: Option<u64>,
    pub retain_minutes: Option<u64>,
}

fn storage_out(s: &StorageStatus, archive: bool, config: Option<&(Option<u64>, Option<u64>)>) -> StorageOut {
    let full = percent(s.used, s.free);
    StorageOut {
        id: s.id.clone(),
        name: s.name.clone(),
        path: s.path.clone(),
        archive,
        available: s.available,
        used: s.used,
        free: s.free,
        total: s.used.saturating_add(s.free),
        percent: full.map(|p| (p * 10.0).round() / 10.0),
        level: level(s.available, full),
        max_size_mb: config.and_then(|c| c.0),
        retain_minutes: config.and_then(|c| c.1),
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecorderOut {
    pub id: String,
    pub name: String,
    pub host: String,
    pub uri: String,
    pub version: String,
    pub enabled: bool,
    /// Attached and connected, as far as is known now.
    pub ok: bool,
    pub attach: Option<String>,
    pub connection: Option<String>,
    /// Why there is no current state, as a sentence.
    pub error: Option<String>,
    /// When the recording server was last asked for its state.
    pub at: Option<String>,
    pub cameras: usize,
    pub cameras_online: usize,
    pub cameras_offline: usize,
    /// Of all streams of its cameras together. None while it does not answer.
    pub bytes_per_second: Option<u64>,
    pub storages: Vec<StorageOut>,
    pub storages_at: Option<String>,
    /// It was asked and did not answer (as opposed to: switched off, or no token to ask with).
    #[serde(skip)]
    pub unreachable: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Problem {
    pub severity: &'static str,
    pub kind: &'static str,
    pub subject: String,
    pub recorder_id: Option<String>,
    pub count: Option<usize>,
    pub text: String,
}

/// What is wrong, the worst first: a source that is down, recording servers that do not answer
/// or are not connected, storages that are gone or full, cameras that are offline (one entry
/// per recording server).
pub fn problems(inventory_error: Option<&str>, token_error: Option<&str>, recorders: &[RecorderOut]) -> Vec<Problem> {
    let mut all = vec![];
    if let Some(e) = inventory_error {
        all.push(Problem { severity: "bad", kind: "sourceDown", subject: "Milestone".into(), recorder_id: None, count: None, text: e.to_string() });
    }
    if let Some(e) = token_error {
        all.push(Problem { severity: "bad", kind: "sourceDown", subject: "Token for the recording servers".into(), recorder_id: None, count: None, text: e.to_string() });
    }
    for r in recorders.iter().filter(|r| r.enabled) {
        let id = Some(r.id.clone());
        if r.unreachable {
            let text = r.error.clone().unwrap_or_else(|| format!("{} does not answer.", r.name));
            all.push(Problem { severity: "bad", kind: "recorderUnreachable", subject: r.name.clone(), recorder_id: id.clone(), count: Some(r.cameras), text });
        } else if let (false, Some(attach), Some(connection)) = (r.ok, &r.attach, &r.connection) {
            if token_error.is_none() {
                let text = format!("{} says it is {attach} / {connection}, not Attached / Connected.", r.name);
                all.push(Problem { severity: "bad", kind: "recorderUnreachable", subject: r.name.clone(), recorder_id: id.clone(), count: Some(r.cameras), text });
            }
        }
        for s in r.storages.iter().filter(|s| s.level != "ok") {
            let what = if s.archive { "The archive" } else { "The storage" };
            let (kind, text) = match s.percent {
                _ if !s.available => ("storageUnavailable", format!("{what} {} of {} is not available.", s.name, r.name)),
                p => ("storageHigh", format!("{what} {} of {} is {:.1}\u{a0}% full.", s.name, r.name, p.unwrap_or(0.0))),
            };
            all.push(Problem { severity: s.level, kind, subject: s.name.clone(), recorder_id: id.clone(), count: None, text });
        }
        if r.cameras_offline > 0 {
            let text = if r.cameras_offline == 1 { format!("1 camera of {} is offline.", r.name) } else { format!("{} cameras of {} are offline.", r.cameras_offline, r.name) };
            all.push(Problem { severity: "warn", kind: "camerasOffline", subject: r.name.clone(), recorder_id: id, count: Some(r.cameras_offline), text });
        }
    }
    let rank = |p: &Problem| (p.severity != "bad", ["sourceDown", "recorderUnreachable", "storageUnavailable", "storageHigh", "camerasOffline"].iter().position(|k| *k == p.kind));
    all.sort_by(|a, b| rank(a).cmp(&rank(b)).then_with(|| a.subject.to_lowercase().cmp(&b.subject.to_lowercase())));
    all
}

// ---------- which cameras a page asks for

#[derive(Debug, Clone, PartialEq)]
pub enum Wanted {
    Any,
    /// Everything that is not online and not disabled.
    Problem,
    State(CamState),
    /// Online, and the recording server says it does not record now (normal for a camera that records on motion).
    NotRecording,
    /// Switched on, with its own switch "Recording" off.
    RecordingOff,
}

impl Wanted {
    pub fn takes(&self, r: &DeviceRow) -> bool {
        match self {
            Wanted::Any => true,
            Wanted::Problem => r.state.problem(),
            Wanted::State(s) => r.state == *s,
            Wanted::NotRecording => r.state == CamState::Online && !r.recording,
            Wanted::RecordingOff => r.recording_off,
        }
    }
}

/// What `GET /api/status/devices` was asked: `recorder`, `hardware`, `state`, `q`, `page`, `take`, `sort`.
#[derive(Debug, Clone, PartialEq)]
pub struct Ask {
    pub recorder: String,
    /// Only the cameras of this hardware, for its page.
    pub hardware: String,
    pub state: Wanted,
    pub q: String,
    pub page: usize,
    pub take: usize,
    pub sort: Sort,
}

/// The order of a list of cameras: by name, by state (problems first), or by the space their
/// recordings use (most first, then by name; a camera the recording server said nothing of last).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sort {
    Name,
    State,
    Used,
}

impl Ask {
    /// The error is a sentence for the page.
    pub fn parse(q: &HashMap<String, String>) -> Result<Ask, String> {
        let get = |name: &str| q.get(name).map(|v| v.trim()).filter(|v| !v.is_empty());
        let state = match get("state").map(|s| s.to_lowercase()).as_deref() {
            None | Some("all") => Wanted::Any,
            Some("problem") => Wanted::Problem,
            Some("notrecording") => Wanted::NotRecording,
            Some("recordingoff") => Wanted::RecordingOff,
            Some(name) => Wanted::State(*[CamState::Online, CamState::Offline, CamState::Unlicensed, CamState::Disabled, CamState::Unknown].iter().find(|s| s.name() == name).ok_or("The state must be online, offline, unlicensed, disabled, unknown, problem, notrecording or recordingoff")?),
        };
        let sort = match get("sort") {
            None | Some("name") => Sort::Name,
            Some("state") => Sort::State,
            Some("used") => Sort::Used,
            Some(_) => return Err("The list is sorted by name, by state or by the space used".into()),
        };
        let page = match get("page") {
            None => 0,
            Some(n) => n.parse().map_err(|_| "The page must be a number from 0")?,
        };
        let take = match get("take") {
            None => DEFAULT_TAKE,
            Some(n) => n.parse::<usize>().ok().filter(|n| (1..=MAX_TAKE).contains(n)).ok_or(format!("A page has 1 to {MAX_TAKE} rows"))?,
        };
        Ok(Ask { recorder: get("recorder").unwrap_or("").to_lowercase(), hardware: get("hardware").unwrap_or("").to_lowercase(), state, q: get("q").unwrap_or("").chars().take(200).collect::<String>().to_lowercase(), page, take, sort })
    }
}

/// The rows of one page and how many rows match in all. The text is looked for in the names
/// of camera, hardware and recording server and in the address.
pub fn select(mut rows: Vec<DeviceRow>, ask: &Ask) -> (Vec<DeviceRow>, usize) {
    rows.retain(|r| {
        (ask.recorder.is_empty() || r.recorder_id.to_lowercase() == ask.recorder)
            && (ask.hardware.is_empty() || r.hardware_id.to_lowercase() == ask.hardware)
            && ask.state.takes(r)
            && (ask.q.is_empty() || [&r.name, &r.hardware_name, &r.recorder_name, &r.address].iter().any(|t| t.to_lowercase().contains(&ask.q)))
    });
    let name = |r: &DeviceRow| (natural_key(&r.name), r.id.clone());
    match ask.sort {
        Sort::State => rows.sort_by_cached_key(|r| (r.state.rank(), name(r))),
        Sort::Used => rows.sort_by_cached_key(|r| (std::cmp::Reverse(r.used_bytes), name(r))),
        Sort::Name => rows.sort_by_cached_key(name),
    }
    let total = rows.len();
    (rows.into_iter().skip(ask.page.saturating_mul(ask.take)).take(ask.take).collect(), total)
}

// ---------- the snapshot

/// What is known from one recording server, and when each thing was last tried.
#[derive(Default)]
struct RecLive {
    state_tried: Option<Instant>,
    storage_tried: Option<Instant>,
    status_tried: Option<Instant>,
    statistics_tried: Option<Instant>,
    /// When its storage configuration was tried, at which count of `Conn::changes`, and whether that worked.
    config_tried: Option<(Instant, u64, bool)>,
    /// The last answer to "how are you", or why there was none.
    checked: Option<Checked>,
    /// Why it does not answer now. None after a call that worked.
    down: Option<String>,
    storages: Vec<(StorageStatus, bool)>,
    storages_at: Option<DateTime<Utc>>,
    /// When it last said how its cameras are.
    status_at: Option<DateTime<Utc>>,
    config: HashMap<String, (Option<u64>, Option<u64>)>,
}

#[derive(Default)]
struct DevLive {
    status: Option<(DeviceStatus, DateTime<Utc>)>,
    statistics: Option<DeviceStatistics>,
}

#[derive(Default)]
struct Inner {
    /// The connection all of this was read through: another one starts from nothing.
    of: Option<Weak<Milestone>>,
    /// A round finished since someone started looking.
    ready: bool,
    at: Option<DateTime<Utc>>,
    recorders: Vec<Recorder>,
    cameras: Vec<Camera>,
    hardware: Vec<HardwareRow>,
    by_id: HashMap<String, usize>,
    inventory_at: Option<DateTime<Utc>>,
    inventory_error: Option<String>,
    /// When the lists were tried, at which count of `Conn::changes`, and whether it worked.
    inventory_tried: Option<(Instant, u64, bool)>,
    token_error: Option<String>,
    rec: HashMap<String, RecLive>,
    dev: HashMap<String, DevLive>,
}

impl Inner {
    fn recorder(&self, id: &str) -> Option<&Recorder> {
        self.recorders.iter().find(|r| !id.is_empty() && r.id.eq_ignore_ascii_case(id))
    }

    fn row(&self, c: &Camera) -> DeviceRow {
        let live = self.dev.get(&c.id.to_lowercase());
        let rec = self.rec.get(&c.recorder_id.to_lowercase());
        let link = match (self.recorder(&c.recorder_id), live.and_then(|l| l.status.as_ref())) {
            (None, _) => Link::NoRecorder,
            (Some(r), _) if !r.enabled => Link::RecorderOff,
            _ if self.token_error.is_some() => Link::NoToken,
            _ if rec.is_some_and(|r| r.down.is_some()) => Link::Down,
            _ if rec.is_none_or(|r| r.status_at.is_none()) => Link::Waiting,
            (_, None) => Link::Missing,
            (_, Some((status, _))) => Link::Says(status),
        };
        let (state, reason) = derive(c.enabled, c.hardware_enabled, link);
        // What the recording server said counts only as long as it answers.
        let said = match link {
            Link::Says(s) => Some(s),
            _ => None,
        };
        let statistics = said.and(live).and_then(|l| l.statistics.as_ref());
        let stream = statistics.and_then(|s| s.streams.iter().find(|s| s.live_default).or(s.streams.first()));
        DeviceRow {
            id: c.id.clone(),
            name: c.name.clone(),
            recorder_id: c.recorder_id.clone(),
            recorder_name: c.recorder_name.clone(),
            hardware_id: c.hardware_id.clone(),
            hardware_name: c.hardware_name.clone(),
            address: c.address.clone(),
            enabled: c.enabled,
            state,
            reason: reason.to_string(),
            recording: said.is_some_and(|s| s.recording),
            recording_off: state != CamState::Disabled && !c.recording_enabled,
            motion: said.is_some_and(|s| s.motion),
            overflow: said.is_some_and(|s| s.overflow),
            db_repair: said.is_some_and(|s| s.db_repair),
            width: stream.and_then(|s| s.size).map(|s| s.0),
            height: stream.and_then(|s| s.size).map(|s| s.1),
            codec: stream.map(|s| s.format.clone()).filter(|f| !f.is_empty()),
            fps: stream.map(|s| s.fps),
            fps_requested: stream.map(|s| s.fps_requested),
            bytes_per_second: stream.map(|s| s.bps),
            used_bytes: statistics.map(|s| s.used),
            at: live.and_then(|l| l.status.as_ref()).map(|(_, at)| at.to_rfc3339()),
        }
    }

    /// The cameras `seen` may read; all of them without it (an administrator).
    fn rows(&self, seen: Option<&Visible>) -> Vec<DeviceRow> {
        self.cameras.iter().filter(|c| seen.is_none_or(|s| s.cameras.contains(&c.id.to_lowercase()))).map(|c| self.row(c)).collect()
    }

    fn recorder_out(&self, r: &Recorder, rows: &[DeviceRow]) -> RecorderOut {
        let live = self.rec.get(&r.id.to_lowercase());
        let state = live.and_then(|l| l.checked.as_ref()).and_then(|c| c.state.as_ref());
        let down = live.and_then(|l| l.down.clone());
        let known = r.enabled && self.token_error.is_none() && down.is_none();
        let own = || rows.iter().filter(|row| row.recorder_id.eq_ignore_ascii_case(&r.id));
        let bytes = || own().filter_map(|row| self.dev.get(&row.id.to_lowercase())?.statistics.as_ref()).flat_map(|s| s.streams.iter()).map(|s| s.bps).sum::<u64>();
        RecorderOut {
            id: r.id.clone(),
            name: r.name.clone(),
            host: r.host.clone(),
            uri: r.uri.clone(),
            version: r.version.clone(),
            enabled: r.enabled,
            ok: known && state.is_some_and(|s| s.ok()),
            attach: state.map(|s| s.attach.clone()),
            connection: state.map(|s| s.connection.clone()),
            error: if !r.enabled { Some("Disabled in Milestone.".into()) } else { down.clone().or_else(|| self.token_error.clone()) },
            at: live.and_then(|l| l.checked.as_ref()).map(|c| c.at.to_rfc3339()),
            cameras: own().count(),
            cameras_online: own().filter(|row| row.state == CamState::Online).count(),
            cameras_offline: own().filter(|row| row.state == CamState::Offline).count(),
            bytes_per_second: known.then(bytes),
            storages: live.map(|l| l.storages.iter().map(|(s, archive)| storage_out(s, *archive, l.config.get(&s.id))).collect()).unwrap_or_default(),
            storages_at: live.and_then(|l| l.storages_at).map(|t| t.to_rfc3339()),
            unreachable: r.enabled && down.is_some(),
        }
    }

    /// For a user who is no administrator only the recording servers and cameras that user may
    /// read, and the figures and problems of those.
    fn system(&self, seen: Option<&Visible>) -> Value {
        let rows = self.rows(seen);
        let recorders: Vec<RecorderOut> = self.recorders.iter().filter(|r| seen.is_none_or(|s| s.recorders.contains(&r.id.to_lowercase()))).map(|r| self.recorder_out(r, &rows)).collect();
        let count = |state: CamState| rows.iter().filter(|r| r.state == state).count();
        json!({
            "at": self.at.unwrap_or_else(Utc::now).to_rfc3339(),
            "ready": self.ready,
            "sources": {
                "inventory": { "ok": self.inventory_at.is_some() && self.inventory_error.is_none(), "at": self.inventory_at.map(|t| t.to_rfc3339()), "error": self.inventory_error },
                "token": { "ok": self.token_error.is_none(), "error": self.token_error },
            },
            "counts": {
                "recorders": recorders.len(), "recordersOk": recorders.iter().filter(|r| r.ok).count(), "cameras": rows.len(),
                "online": count(CamState::Online), "offline": count(CamState::Offline), "unlicensed": count(CamState::Unlicensed), "disabled": count(CamState::Disabled), "unknown": count(CamState::Unknown),
                "recording": rows.iter().filter(|r| r.recording).count(),
                "notRecording": rows.iter().filter(|r| Wanted::NotRecording.takes(r)).count(),
                "recordingOff": rows.iter().filter(|r| r.recording_off).count(),
                "storageAlerts": recorders.iter().flat_map(|r| r.storages.iter()).filter(|s| s.level != "ok").count(),
            },
            "problems": problems(self.inventory_error.as_deref(), self.token_error.as_deref(), &recorders),
            "recorders": recorders,
        })
    }
}

/// The snapshot and what keeps it filled. One per service.
pub struct SysStatus {
    inner: Mutex<Inner>,
    /// When the status was last asked for.
    asked: Mutex<Option<Instant>>,
    wake: Notify,
    /// The next round asks everything, due or not.
    force: AtomicBool,
    refreshed: Mutex<Option<Instant>>,
    /// Counts the rounds that asked everything, for whoever waits for one.
    done: watch::Sender<u64>,
}

impl Default for SysStatus {
    fn default() -> SysStatus {
        SysStatus { inner: Mutex::new(Inner::default()), asked: Mutex::new(None), wake: Notify::new(), force: AtomicBool::new(false), refreshed: Mutex::new(None), done: watch::channel(0).0 }
    }
}

impl SysStatus {
    /// Someone looks: the polling goes on for another 90 seconds, or starts.
    pub fn touch(&self) {
        let now = Instant::now();
        let was = self.asked.lock().unwrap().replace(now);
        if !watched(was, now) {
            self.wake.notify_one();
        }
    }

    fn is_watched(&self) -> bool {
        watched(*self.asked.lock().unwrap(), Instant::now())
    }

    /// When the last round ended, None while there is no whole round to go by: not connected, the lists
    /// or the token of the recording servers could not be had. Does not count as looking.
    pub fn checked_at(&self) -> Option<DateTime<Utc>> {
        let inner = self.inner.lock().unwrap();
        (inner.ready && inner.inventory_error.is_none() && inner.token_error.is_none() && inner.inventory_at.is_some()).then_some(inner.at).flatten()
    }

    /// One camera out of the snapshot: as old as its `at` says, None when it is not known (yet).
    /// Does not count as looking.
    pub fn device(&self, camera_id: &str) -> Option<DeviceRow> {
        let inner = self.inner.lock().unwrap();
        inner.by_id.get(&camera_id.to_lowercase()).and_then(|i| inner.cameras.get(*i)).map(|c| inner.row(c))
    }

    /// What `GET /api/status/system` answers.
    pub fn system(&self, seen: Option<&Visible>) -> Value {
        self.inner.lock().unwrap().system(seen)
    }

    /// What `GET /api/status/devices` answers.
    pub fn devices(&self, ask: &Ask, seen: Option<&Visible>) -> Value {
        let (rows, at) = {
            let inner = self.inner.lock().unwrap();
            (inner.rows(seen), inner.at)
        };
        let (rows, total) = select(rows, ask);
        json!({ "rows": rows, "total": total, "page": ask.page, "take": ask.take, "at": at.unwrap_or_else(Utc::now).to_rfc3339() })
    }

    /// What `GET /api/status/hardware` answers: the hardware of one recording server, or all of it.
    pub fn hardware(&self, recorder: Option<&str>, seen: Option<&Visible>) -> Value {
        let inner = self.inner.lock().unwrap();
        let mut rows: Vec<HardwareRow> = inner.hardware.iter().filter(|h| recorder.is_none_or(|r| h.recorder_id.eq_ignore_ascii_case(r)) && seen.is_none_or(|s| s.hardware.contains(&h.id.to_lowercase()))).cloned().collect();
        if let Some(seen) = seen {
            rows.iter_mut().for_each(|h| h.camera_ids.retain(|id| seen.cameras.contains(&id.to_lowercase())));
        }
        json!({ "rows": rows, "at": inner.inventory_at.map(|t| t.to_rfc3339()) })
    }

    /// Every camera the user may see with the model of its hardware, by name: the camera report.
    pub fn report(&self, seen: Option<&Visible>) -> Vec<(DeviceRow, String)> {
        let inner = self.inner.lock().unwrap();
        let mut rows: Vec<(DeviceRow, String)> = inner.rows(seen).into_iter().map(|r| {
            let model = inner.hardware.iter().find(|h| h.id.eq_ignore_ascii_case(&r.hardware_id)).map(|h| h.model.clone()).unwrap_or_default();
            (r, model)
        }).collect();
        rows.sort_by_cached_key(|(r, _)| (natural_key(&r.name), r.id.clone()));
        rows
    }

    /// Every recording server with its storages and figures, as the Overview has them: the health reports.
    pub fn recorders(&self) -> Vec<RecorderOut> {
        let inner = self.inner.lock().unwrap();
        let rows = inner.rows(None);
        inner.recorders.iter().map(|r| inner.recorder_out(r, &rows)).collect()
    }

    /// Every hardware of the snapshot: the health reports.
    pub fn hardware_all(&self) -> Vec<HardwareRow> {
        self.inner.lock().unwrap().hardware.clone()
    }

    /// One hardware out of the snapshot, None when it is not known (yet). Does not count as looking.
    pub fn hardware_one(&self, id: &str) -> Option<HardwareRow> {
        self.inner.lock().unwrap().hardware.iter().find(|h| h.id.eq_ignore_ascii_case(id)).cloned()
    }

    /// Asks everything now and waits for it, unless that was done within the last five seconds.
    pub async fn refresh(&self) {
        self.touch();
        {
            let mut last = self.refreshed.lock().unwrap();
            if last.is_some_and(|at| at.elapsed() < REFRESH_EVERY) {
                return;
            }
            *last = Some(Instant::now());
        }
        let mut done = self.done.subscribe();
        self.force.store(true, Ordering::SeqCst);
        self.wake.notify_one();
        let _ = tokio::time::timeout(REFRESH_WAIT, done.changed()).await;
    }

    /// Asks about one camera now: for something that was just added or enabled, which the page
    /// follows every few seconds until it runs. The lists are read again only when something was
    /// changed since they were read; then its recording server is asked about this camera alone,
    /// at most every two seconds.
    pub async fn refresh_device(&self, conn: &Conn, recorders: &Recorders, id: &str) {
        self.touch();
        let Some(ms) = conn.client() else { return };
        self.inventory(conn, &ms, false).await;
        let id = id.to_lowercase();
        let recorder = {
            let inner = self.inner.lock().unwrap();
            let fresh = inner.dev.get(&id).and_then(|d| d.status.as_ref()).is_some_and(|(_, at)| Utc::now() - *at < chrono::Duration::seconds(2));
            inner.by_id.get(&id).map(|at| &inner.cameras[*at]).filter(|c| !fresh && c.enabled && c.hardware_enabled && uuid::Uuid::parse_str(&c.id).is_ok())
                .and_then(|c| inner.recorder(&c.recorder_id)).filter(|r| r.enabled && !r.uri.is_empty()).cloned()
        };
        let Some(r) = recorder else { return };
        if recorders.token.get().await.is_err() {
            return;
        }
        if let Ok(said) = recorders.device_status(&r, std::slice::from_ref(&id)).await {
            let at = Utc::now();
            self.inner.lock().unwrap().dev.entry(id.clone()).or_default().status = said.into_iter().find(|s| s.id == id).map(|s| (s, at));
        }
    }

    /// Keeps the snapshot filled while someone looks, and asks nothing while nobody does.
    pub async fn supervise(&self, conn: &Conn, recorders: &Recorders) {
        loop {
            let forced = self.force.swap(false, Ordering::SeqCst);
            self.cycle(conn, recorders, forced).await;
            if forced {
                self.done.send_modify(|n| *n += 1);
            }
            // Nobody looks: a round a minute, what is due in it (states, storage, cameras), for the
            // downtime of cameras. Whoever starts looking wakes it at once.
            let pause = if self.is_watched() { TICK } else { UNWATCHED_EVERY };
            tokio::select! {
                _ = self.wake.notified() => {}
                _ = tokio::time::sleep(pause) => {}
            }
        }
    }

    /// One round: whatever is due, or everything when `forced`.
    async fn cycle(&self, conn: &Conn, recorders: &Recorders, forced: bool) {
        let Some(ms) = conn.client() else {
            // Without a connection nothing is kept: what was read belongs to no server any more.
            let why = conn.state().last_error.unwrap_or_else(|| "Not connected to Milestone.".into());
            *self.inner.lock().unwrap() = Inner { ready: true, at: Some(Utc::now()), inventory_error: Some(why), ..Inner::default() };
            return;
        };
        {
            let mut inner = self.inner.lock().unwrap();
            if !inner.of.as_ref().is_some_and(|of| std::ptr::eq(of.as_ptr(), Arc::as_ptr(&ms))) {
                *inner = Inner { of: Some(Arc::downgrade(&ms)), ..Inner::default() };
            }
        }
        self.inventory(conn, &ms, forced).await;
        self.storage_configuration(conn, &ms).await;
        let token = recorders.token.get().await.map(|_| ()).map_err(|e| e.message);
        self.inner.lock().unwrap().token_error = token.clone().err();
        if token.is_ok() {
            let todo: Vec<(Recorder, Vec<String>)> = {
                let inner = self.inner.lock().unwrap();
                // Only GUIDs are asked for: anything else would fail the call for all of them.
                let ids = |r: &Recorder| -> Vec<String> { inner.cameras.iter().filter(|c| c.enabled && c.hardware_enabled && c.recorder_id.eq_ignore_ascii_case(&r.id) && uuid::Uuid::parse_str(&c.id).is_ok()).map(|c| c.id.to_lowercase()).collect() };
                inner.recorders.iter().filter(|r| r.enabled).map(|r| (r.clone(), ids(r))).collect()
            };
            futures::stream::iter(todo).for_each_concurrent(MAX_PARALLEL, |(r, ids)| async move { self.poll(recorders, &r, &ids, forced).await }).await;
        }
        let mut inner = self.inner.lock().unwrap();
        inner.ready = true;
        inner.at = Some(Utc::now());
    }

    /// Recording servers, hardware and cameras: three requests, when they are due.
    async fn inventory(&self, conn: &Conn, ms: &Milestone, forced: bool) {
        let (now, changes) = (Instant::now(), conn.changes());
        {
            let mut inner = self.inner.lock().unwrap();
            let is_due = forced || inner.inventory_tried.is_none_or(|(at, of, ok)| of != changes || due(Some(at), if ok { INVENTORY_EVERY } else { INVENTORY_RETRY }, now));
            if !is_due {
                return;
            }
            inner.inventory_tried = Some((now, changes, false));
        }
        let (recorders, cameras, hardware) = tokio::join!(conn.recorders(), ms.cameras_all(), ms.hardware_all());
        let read = recorders.and_then(|r| Ok((r, cameras?, hardware?)));
        let mut inner = self.inner.lock().unwrap();
        match read {
            Ok((recorders, cameras, hardware)) => {
                inner.cameras = join(&recorders, &hardware, &cameras);
                inner.hardware = hardware_rows(&recorders, &hardware, &inner.cameras);
                inner.by_id = inner.cameras.iter().enumerate().map(|(i, c)| (c.id.to_lowercase(), i)).collect();
                inner.recorders = recorders;
                // What is gone from Milestone is gone from here.
                let Inner { by_id, recorders, rec, dev, .. } = &mut *inner;
                dev.retain(|id, _| by_id.contains_key(id));
                rec.retain(|id, _| recorders.iter().any(|r| r.id.to_lowercase() == *id));
                inner.inventory_at = Some(Utc::now());
                inner.inventory_error = None;
                inner.inventory_tried = Some((now, changes, true));
            }
            // What was read before stays, with its time; the sentence says it is not current.
            Err(e) => inner.inventory_error = Some(e.message),
        }
    }

    /// `maxSize` and `retainMinutes` of the storages: one request per recording server, every half
    /// hour and after a change (a storage whose size or retention was just set says so at once).
    async fn storage_configuration(&self, conn: &Conn, ms: &Milestone) {
        let (now, changes) = (Instant::now(), conn.changes());
        let todo: Vec<String> = {
            let mut inner = self.inner.lock().unwrap();
            let Inner { recorders, rec, .. } = &mut *inner;
            let mut todo = vec![];
            for r in recorders.iter().filter(|r| r.enabled && uuid::Uuid::parse_str(&r.id).is_ok()) {
                let live = rec.entry(r.id.to_lowercase()).or_default();
                if live.config_tried.is_none_or(|(at, of, ok)| of != changes || due(Some(at), if ok { STORAGE_CONFIG_EVERY } else { STORAGE_CONFIG_RETRY }, now)) {
                    live.config_tried = Some((now, changes, false));
                    todo.push(r.id.clone());
                }
            }
            todo
        };
        let lists = join_all(todo.iter().map(|id| ms.recorder_storages(id))).await;
        let mut inner = self.inner.lock().unwrap();
        for (id, list) in todo.iter().zip(lists) {
            // A failure is in the log; the storages are then shown without these two figures.
            if let (Ok(list), Some(live)) = (list, inner.rec.get_mut(&id.to_lowercase())) {
                live.config = storage_config(&list);
                live.config_tried = Some((now, changes, true));
            }
        }
    }

    fn live<T>(&self, r: &Recorder, change: impl FnOnce(&mut RecLive) -> T) -> T {
        change(self.inner.lock().unwrap().rec.entry(r.id.to_lowercase()).or_default())
    }

    /// One recording server: its state first, and when it does not answer, nothing else this round.
    async fn poll(&self, recorders: &Recorders, r: &Recorder, ids: &[String], forced: bool) {
        let now = Instant::now();
        if r.uri.is_empty() {
            return self.live(r, |l| l.down = Some(format!("Milestone gives no address for {}.", r.name)));
        }
        // Left alone after failures, whoever noted them; a person who presses "Refresh" is answered.
        let reach = recorders.reach(&r.id);
        if !forced && reach.wait().is_some() {
            return self.live(r, |l| l.down = l.down.take().or(reach.last_error).or_else(|| Some(format!("{} does not answer.", r.name))));
        }
        let (state, storage, status, statistics) = self.live(r, |l| {
            (forced || l.down.is_some() || due(l.state_tried, STATE_EVERY, now), forced || due(l.storage_tried, STORAGE_EVERY, now), forced || due(l.status_tried, DEVICE_STATUS_EVERY, now), forced || due(l.statistics_tried, STATISTICS_EVERY, now))
        });
        if state {
            let checked = recorders.check(r).await;
            let failed = checked.error.is_some();
            self.live(r, |l| {
                l.state_tried = Some(now);
                l.down = checked.error.clone();
                l.checked = Some(checked);
            });
            if failed {
                return;
            }
        }
        let fail = |said: String| self.live(r, |l| l.down = Some(said));
        if storage {
            self.live(r, |l| l.storage_tried = Some(now));
            let recording = match recorders.storage_status(r, false).await {
                Ok(list) => list,
                Err(said) => return fail(said),
            };
            let archives = match recorders.storage_status(r, true).await {
                Ok(list) => list,
                Err(said) => return fail(said),
            };
            self.live(r, |l| {
                l.storages = recording.into_iter().map(|s| (s, false)).chain(archives.into_iter().map(|s| (s, true))).collect();
                l.storages_at = Some(Utc::now());
            });
        }
        if status {
            self.live(r, |l| l.status_tried = Some(now));
            let said = match recorders.device_status(r, ids).await {
                Ok(list) => list,
                Err(said) => return fail(said),
            };
            let at = Utc::now();
            let mut said: HashMap<String, DeviceStatus> = said.into_iter().map(|s| (s.id.clone(), s)).collect();
            let mut inner = self.inner.lock().unwrap();
            for id in ids {
                inner.dev.entry(id.clone()).or_default().status = said.remove(id).map(|s| (s, at));
            }
            inner.rec.entry(r.id.to_lowercase()).or_default().status_at = Some(at);
        }
        if statistics {
            self.live(r, |l| l.statistics_tried = Some(now));
            let said = match recorders.device_statistics(r, ids).await {
                Ok(list) => list,
                Err(said) => return fail(said),
            };
            let mut said: HashMap<String, DeviceStatistics> = said.into_iter().map(|s| (s.id.clone(), s)).collect();
            let mut inner = self.inner.lock().unwrap();
            for id in ids {
                inner.dev.entry(id.clone()).or_default().statistics = said.remove(id);
            }
        }
    }
}

/// Runs for as long as the service does. Nothing in a round is meant to panic; should one
/// anyway, it is written down and the polling starts again, with nothing kept.
pub async fn run(app: Arc<AppState>) {
    loop {
        let of = app.clone();
        let ended = tokio::spawn(async move { of.sysstatus.supervise(&of.conn, &of.recorders).await }).await;
        crate::error!("the system status stopped unexpectedly and starts again {}", crate::log::kv("said", &ended.err().map(|e| e.to_string()).unwrap_or_default()));
        *app.sysstatus.inner.lock().unwrap_or_else(|e| e.into_inner()) = Inner::default();
        app.sysstatus.inner.clear_poison();
        tokio::time::sleep(Duration::from_secs(5)).await;
    }
}

// ---------- the routes

fn sentence(status: StatusCode, sentence: &str) -> Response {
    (status, Json(json!({ "error": sentence }))).into_response()
}

// What these answer was read with the login of the service, for everyone. Who is no administrator
// gets of it what their own login may read (`Me::sees`): recording servers, hardware and cameras.

/// `GET /api/status/system`: answers at once with what there is; `ready` says whether that is current.
pub async fn get_system(State(app): State<Arc<AppState>>, Extension(me): Extension<Me>) -> Json<Value> {
    app.sysstatus.touch();
    let seen = me.sees(&app, false).await;
    Json(app.sysstatus.system(seen.as_deref()))
}

/// `GET /api/status/devices`: the cameras, filtered, sorted and cut into pages here.
pub async fn get_devices(State(app): State<Arc<AppState>>, Extension(me): Extension<Me>, Query(q): Query<HashMap<String, String>>) -> Response {
    app.sysstatus.touch();
    let seen = me.sees(&app, false).await;
    match Ask::parse(&q) {
        Ok(ask) => Json(app.sysstatus.devices(&ask, seen.as_deref())).into_response(),
        Err(said) => sentence(StatusCode::BAD_REQUEST, &said),
    }
}

/// How often in a minute one user has a recording server asked about single cameras out of turn.
/// The page follows what was just added or switched on with four requests at a time every three
/// seconds (80 a minute); three times that leaves room for a second window.
const FRESH_PER_MINUTE: u32 = 240;
/// How often in a minute one user asks for everything anew. The page asks up to twelve times in
/// eighteen seconds after a change (40 a minute when one change follows the other).
const REFRESH_PER_MINUTE: u32 = 60;

/// `GET /api/status/devices/{id}`: one camera. One the user may not read is not known.
/// With `?fresh` its recording server is asked about it first (see `refresh_device`), unless
/// this user asked for that too often in this minute: then the answer is what is known, which
/// the rounds in the background keep current anyway. Never an error for it: the page that
/// follows a camera would take one for "not known yet".
pub async fn get_device(State(app): State<Arc<AppState>>, Extension(me): Extension<Me>, Path(id): Path<String>, Query(q): Query<HashMap<String, String>>) -> Response {
    app.sysstatus.touch();
    let seen = me.sees(&app, false).await;
    if q.contains_key("fresh") && seen.as_ref().is_none_or(|s| s.cameras.contains(&id.to_lowercase())) && crate::api::not_too_often(&me.user, "a fresh camera status", FRESH_PER_MINUTE).is_ok() {
        app.sysstatus.refresh_device(&app.conn, &app.recorders, &id).await;
    }
    match app.sysstatus.device(&id).filter(|_| seen.is_none_or(|s| s.cameras.contains(&id.to_lowercase()))) {
        Some(row) => Json(json!(row)).into_response(),
        None => sentence(StatusCode::NOT_FOUND, "This camera is not known (yet)"),
    }
}

/// `GET /api/status/hardware[?recorder=]`: the hardware with the ids of its cameras, out of the same
/// three lists as the cameras: no request to Milestone of its own.
pub async fn get_hardware(State(app): State<Arc<AppState>>, Extension(me): Extension<Me>, Query(q): Query<HashMap<String, String>>) -> Json<Value> {
    app.sysstatus.touch();
    let seen = me.sees(&app, false).await;
    Json(app.sysstatus.hardware(q.get("recorder").map(|r| r.trim()).filter(|r| !r.is_empty()), seen.as_deref()))
}

/// `POST /api/status/refresh`: asks everything now, at most once in five seconds, and answers as
/// `GET /api/status/system`. What the user may see is asked again too, with the user's own login
/// every time: so one user gets this only so often in a minute (429 beyond).
pub async fn post_refresh(State(app): State<Arc<AppState>>, Extension(me): Extension<Me>) -> Response {
    if let Err(too_often) = crate::api::not_too_often(&me.user, "a refresh of the status", REFRESH_PER_MINUTE) {
        return too_often.into_response();
    }
    let (_, seen) = tokio::join!(app.sysstatus.refresh(), me.sees(&app, true));
    Json(app.sysstatus.system(seen.as_deref())).into_response()
}

/// A name as it is ordered everywhere, like the pages order theirs: without regard to capitals,
/// and a number in it counts as a number ("Camera 2" before "Camera 10").
pub(crate) fn natural_key(name: &str) -> String {
    let mut key = String::with_capacity(name.len() + 16);
    let mut digits = String::new();
    for c in name.to_lowercase().chars().chain(std::iter::once('\0')) {
        if c.is_ascii_digit() {
            digits.push(c);
            continue;
        }
        if !digits.is_empty() {
            let number = digits.trim_start_matches('0');
            // Longer numbers are greater: the count of digits goes first.
            key.push_str(&format!("{:04}{number}", number.len()));
            digits.clear();
        }
        if c != '\0' {
            key.push(c);
        }
    }
    key
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_ordered_with_their_numbers_as_numbers() {
        let mut names = vec!["Fake Dev 127.0.0.1:89", "camera 10", "Camera 2", "Fake Dev 127.0.0.1:81", "Camera 002b", "Camera", "Fake Dev 127.0.0.1:100"];
        names.sort_by_cached_key(|n| natural_key(n));
        assert_eq!(names, ["Camera", "Camera 2", "Camera 002b", "camera 10", "Fake Dev 127.0.0.1:81", "Fake Dev 127.0.0.1:89", "Fake Dev 127.0.0.1:100"]);
    }
    use crate::models::ConnectionSettings;
    use crate::recorders::tests::{stand_in, temp_store, ASMX_FAULT, DEVICE_STATISTICS_REPLY, DEVICE_STATUS_REPLY, LOGIN_REPLY, NO_ARCHIVES_REPLY, STATUS_REPLY, STORAGE_REPLY};
    use crate::recorders::State as RecState;

    // Everything below is constructed: the lists follow the fields a probe saw on 26.2
    // (recordingServers, hardware, cameras, storages), none of it is copied from a server.
    const R1: &str = "11111111-0000-4000-8000-000000000001";
    const H1: &str = "22222222-0000-4000-8000-000000000001";
    const H2: &str = "22222222-0000-4000-8000-000000000002";
    const C1: &str = "33333333-0000-4000-8000-000000000001";
    const C2: &str = "33333333-0000-4000-8000-000000000002";
    const C3: &str = "33333333-0000-4000-8000-000000000003";
    const C4: &str = "33333333-0000-4000-8000-000000000004";
    const C5: &str = "33333333-0000-4000-8000-000000000005";
    const C6: &str = "33333333-0000-4000-8000-000000000006";
    const S1: &str = "44444444-0000-4000-8000-000000000001";

    fn recorder(id: &str, name: &str) -> Recorder {
        Recorder { id: id.into(), name: name.into(), enabled: true, host: "rec".into(), port: 7563, uri: "http://rec:7563/".into(), tls: false, version: "26.2".into() }
    }

    fn hardware_list() -> Value {
        json!([
            { "id": H1, "name": "Axis north", "enabled": true, "address": "http://192.0.2.11/", "model": "AXIS P1375", "relations": { "parent": { "type": "recordingServers", "id": R1 } } },
            { "id": H2, "name": "Bosch yard", "enabled": false, "address": "http://192.0.2.12/", "relations": { "parent": { "type": "recordingServers", "id": R1.to_uppercase() } } },
            { "id": "h-lost", "name": "Lost", "enabled": true, "address": "http://192.0.2.13/", "relations": { "parent": { "type": "recordingServers", "id": "gone" } } },
            "not an item"
        ])
    }

    fn camera_list() -> Value {
        let camera = |id: &str, name: &str, enabled: bool, hw: &str| json!({ "id": id, "name": name, "displayName": name, "enabled": enabled, "channel": 0, "recordingEnabled": true, "relations": { "parent": { "type": "hardware", "id": hw } } });
        json!([
            camera(C2, "gate", true, H1), camera(C1, "Door", true, H1), camera(C3, "Hall", false, H1), camera(C4, "Yard", true, H2),
            camera(C5, "Roof", true, "unknown-hardware"), camera(C6, "Cellar", true, "h-lost"),
            { "id": "c-odd", "displayName": "Odd", "relations": { "parent": { "type": "cameraGroups", "id": H1 } } },
            { "name": "no id" }, null
        ])
    }

    #[test]
    fn cameras_are_joined_to_their_hardware_and_recording_server() {
        let recorders = [recorder(R1, "Rec one")];
        let all = join(&recorders, hardware_list().as_array().unwrap(), camera_list().as_array().unwrap());
        assert_eq!(all.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), ["Cellar", "Door", "gate", "Hall", "Odd", "Roof", "Yard"]);
        let by = |name: &str| all.iter().find(|c| c.name == name).unwrap().clone();
        assert_eq!(by("Door"), Camera { id: C1.into(), name: "Door".into(), enabled: true, hardware_id: H1.into(), hardware_name: "Axis north".into(), address: "http://192.0.2.11/".into(), hardware_enabled: true, recording_enabled: true, recorder_id: R1.into(), recorder_name: "Rec one".into() });
        assert!(!by("Hall").enabled && by("Hall").hardware_enabled);
        // Hardware that is switched off, found whatever case the id of its recording server is written in.
        let yard = by("Yard");
        assert!(yard.enabled && !yard.hardware_enabled && yard.recorder_id == R1 && yard.hardware_name == "Bosch yard");
        // An orphan: hardware that is not in the list, a recording server that is not, a parent that is no hardware.
        let roof = by("Roof");
        assert!(roof.recorder_id.is_empty() && roof.hardware_name.is_empty() && roof.hardware_enabled && roof.hardware_id == "unknown-hardware");
        let cellar = by("Cellar");
        assert!(cellar.recorder_id.is_empty() && cellar.hardware_name == "Lost" && cellar.address == "http://192.0.2.13/");
        let odd = by("Odd");
        assert!(odd.hardware_id.is_empty() && odd.recorder_id.is_empty() && odd.enabled);
        assert!(join(&recorders, &[], &[]).is_empty());

        // The hardware with its cameras: by name, the cameras in the order of the camera list.
        let hw = hardware_rows(&recorders, hardware_list().as_array().unwrap(), &all);
        assert_eq!(hw.iter().map(|h| h.name.as_str()).collect::<Vec<_>>(), ["Axis north", "Bosch yard", "Lost"]);
        assert_eq!(hw[0], HardwareRow { id: H1.into(), name: "Axis north".into(), enabled: true, address: "http://192.0.2.11/".into(), model: "AXIS P1375".into(), recorder_id: R1.into(), camera_ids: vec![C1.into(), C2.into(), C3.into()] });
        assert!(!hw[1].enabled && hw[1].recorder_id == R1 && hw[1].camera_ids == [C4] && hw[1].model.is_empty());
        assert!(hw[2].recorder_id.is_empty() && hw[2].camera_ids == [C6]);
        assert_eq!(json!(hw[1])["cameraIds"], json!([C4]));

        let config = storage_config(json!([{ "id": S1.to_uppercase(), "name": "Local default", "diskPath": "C:\\MediaDatabase", "retainMinutes": 4320, "maxSize": 30720, "isDefault": true }, { "id": "x", "maxSize": "many" }, 5]).as_array().unwrap());
        assert_eq!(config.get(S1), Some(&(Some(30720), Some(4320))));
        assert_eq!(config.get("x"), Some(&(None, None)));
    }

    fn says(change: impl FnOnce(&mut DeviceStatus)) -> DeviceStatus {
        let mut s = DeviceStatus { enabled: true, started: true, ..Default::default() };
        change(&mut s);
        s
    }

    #[test]
    fn the_state_of_a_camera_follows_the_table() {
        let of = |s: &DeviceStatus| derive(true, true, Link::Says(s));
        assert_eq!(of(&says(|_| {})), (CamState::Online, ""));
        assert_eq!(of(&says(|s| { s.recording = true; s.motion = true; s.db_repair = true; s.db_move = true })), (CamState::Online, ""));
        // As measured: unlicensed is enabled, not started, with all three errors.
        assert_eq!(of(&says(|s| { s.started = false; s.error = true; s.not_licensed = true; s.no_connection = true })), (CamState::Unlicensed, "Not licensed"));
        assert_eq!(of(&says(|s| s.not_licensed = true)), (CamState::Unlicensed, "Not licensed"));
        // As measured: without connection it is started, with two errors.
        assert_eq!(of(&says(|s| { s.error = true; s.no_connection = true })), (CamState::Offline, "No connection to the camera"));
        assert_eq!(of(&says(|s| s.no_connection = true)), (CamState::Offline, "No connection to the camera"));
        assert_eq!(of(&says(|s| { s.started = false; s.error = true })), (CamState::Offline, "Not started because of an error"));
        assert_eq!(of(&says(|s| s.started = false)), (CamState::Offline, "Not started"));
        assert_eq!(of(&says(|s| { s.error = true; s.overflow = true })), (CamState::Offline, "Media overflow"));
        assert_eq!(of(&says(|s| { s.error = true; s.writing_gop = true })), (CamState::Offline, "The recording server cannot write to its database"));
        assert_eq!(of(&says(|s| s.error = true)), (CamState::Offline, "The recording server reports an error"));
        assert_eq!(of(&says(|s| s.enabled = false)), (CamState::Disabled, "Disabled on the recording server"));
        // The configuration wins over whatever the recording server says, or does not say.
        let fine = says(|_| {});
        for link in [Link::Says(&fine), Link::Down, Link::Waiting, Link::NoRecorder] {
            assert_eq!(derive(false, true, link), (CamState::Disabled, "Disabled"));
            assert_eq!(derive(true, false, link), (CamState::Disabled, "The hardware is disabled"));
        }
        assert_eq!(derive(false, false, Link::Down), (CamState::Disabled, "Disabled"));
        // Nothing to go by: unknown, and why.
        assert_eq!(derive(true, true, Link::Down), (CamState::Unknown, "The recording server does not answer"));
        assert_eq!(derive(true, true, Link::Waiting), (CamState::Unknown, "No status yet"));
        assert_eq!(derive(true, true, Link::Missing).0, CamState::Offline);
        assert_eq!(derive(true, true, Link::NoToken), (CamState::Unknown, "Milestone gave the service no token for the recording servers"));
        assert_eq!(derive(true, true, Link::RecorderOff), (CamState::Unknown, "The recording server is disabled"));
        assert_eq!(derive(true, true, Link::NoRecorder).0, CamState::Unknown);

        assert_eq!([CamState::Online, CamState::Offline, CamState::Unlicensed, CamState::Disabled, CamState::Unknown].map(|s| s.problem()), [false, true, true, false, true]);
        assert_eq!(json!(CamState::Unlicensed), "unlicensed");
    }

    #[test]
    fn a_storage_is_full_from_90_and_critical_from_95_percent() {
        assert_eq!(percent(0, 0), None);
        assert_eq!(percent(0, 10), Some(0.0));
        assert_eq!(percent(10, 0), Some(100.0));
        assert_eq!(percent(u64::MAX, u64::MAX), Some(50.0));
        assert_eq!([Some(0.0), Some(89.99), Some(90.0), Some(94.99), Some(95.0), Some(100.0), None].map(|p| level(true, p)), ["ok", "ok", "warn", "warn", "bad", "bad", "ok"]);
        assert_eq!(level(false, Some(10.0)), "bad");
        assert_eq!(level(false, None), "bad");
        // The figures of the contract: 31.4 GB used, 0.79 GB free.
        let out = storage_out(&StorageStatus { id: S1.into(), name: "Local default".into(), path: "C:\\MediaDatabase".into(), available: true, used: 31_418_307_979, free: 793_946_741 }, false, Some(&(Some(30720), Some(4320))));
        assert_eq!(json!(out), json!({ "id": S1, "name": "Local default", "path": "C:\\MediaDatabase", "archive": false, "available": true, "used": 31_418_307_979u64, "free": 793_946_741, "total": 32_212_254_720u64, "percent": 97.5, "level": "bad", "maxSizeMb": 30720, "retainMinutes": 4320 }));
        let empty = storage_out(&StorageStatus::default(), true, None);
        assert_eq!((empty.percent, empty.level, empty.max_size_mb, empty.archive), (None, "bad", None, true));
    }

    fn recorder_out(name: &str) -> RecorderOut {
        RecorderOut { id: format!("id-{name}"), name: name.into(), host: "h".into(), uri: "http://h:7563/".into(), version: String::new(), enabled: true, ok: true, attach: Some("Attached".into()), connection: Some("Connected".into()), error: None, at: None, cameras: 10, cameras_online: 10, cameras_offline: 0, bytes_per_second: Some(0), storages: vec![], storages_at: None, unreachable: false }
    }

    fn storage(name: &str, available: bool, used: u64) -> StorageOut {
        storage_out(&StorageStatus { id: name.into(), name: name.into(), path: String::new(), available, used, free: 1000 - used }, false, None)
    }

    #[test]
    fn what_is_wrong_is_listed_the_worst_first() {
        assert!(problems(None, None, &[recorder_out("Fine")]).is_empty());
        let mut gone = recorder_out("Zeta");
        (gone.ok, gone.unreachable, gone.error) = (false, true, Some("Zeta did not answer at http://h:7563/ within 3 seconds.".into()));
        gone.storages = vec![storage("Old", true, 990)]; // what was read before it went away still counts
        let mut busy = recorder_out("Alpha");
        busy.cameras_offline = 20;
        busy.storages = vec![storage("Warm", true, 900), storage("Hot", true, 975), storage("Cool", true, 899), storage("Lost", false, 0)];
        let mut loose = recorder_out("Mid");
        (loose.ok, loose.connection, loose.cameras_offline) = (false, Some("Disconnected".into()), 1);
        let mut off = recorder_out("Off");
        (off.enabled, off.ok, off.cameras_offline, off.unreachable) = (false, false, 3, true);
        let all = problems(Some("https://vms did not answer: timed out."), None, &[gone, busy, loose, off]);
        let short: Vec<(&str, &str, &str)> = all.iter().map(|p| (p.severity, p.kind, p.subject.as_str())).collect();
        assert_eq!(short, [
            ("bad", "sourceDown", "Milestone"),
            ("bad", "recorderUnreachable", "Mid"),
            ("bad", "recorderUnreachable", "Zeta"),
            ("bad", "storageUnavailable", "Lost"),
            ("bad", "storageHigh", "Hot"),
            ("bad", "storageHigh", "Old"),
            ("warn", "storageHigh", "Warm"),
            ("warn", "camerasOffline", "Alpha"),
            ("warn", "camerasOffline", "Mid"),
        ]);
        assert_eq!(all[0].text, "https://vms did not answer: timed out.");
        assert_eq!(all[1].text, "Mid says it is Attached / Disconnected, not Attached / Connected.");
        assert_eq!((all[2].text.as_str(), all[2].count, all[2].recorder_id.as_deref()), ("Zeta did not answer at http://h:7563/ within 3 seconds.", Some(10), Some("id-Zeta")));
        assert_eq!(all[3].text, "The storage Lost of Alpha is not available.");
        assert_eq!(all[4].text, "The storage Hot of Alpha is 97.5\u{a0}% full.");
        assert_eq!((all[7].text.as_str(), all[7].count), ("20 cameras of Alpha are offline.", Some(20)));
        assert_eq!(all[8].text, "1 camera of Mid is offline.");
        assert_eq!(json!(all[7]), json!({ "severity": "warn", "kind": "camerasOffline", "subject": "Alpha", "recorderId": "id-Alpha", "count": 20, "text": "20 cameras of Alpha are offline." }));

        // Without a token nothing current is known of a recording server: one problem, not one each.
        let mut stale = recorder_out("Stale");
        stale.ok = false;
        let all = problems(None, Some("Milestone gave no token for the recording servers (503)"), &[stale]);
        assert_eq!(all.iter().map(|p| (p.kind, p.subject.as_str())).collect::<Vec<_>>(), [("sourceDown", "Token for the recording servers")]);
    }

    #[test]
    fn a_camera_that_records_on_motion_is_not_recording_now_and_one_with_recording_switched_off_never_does() {
        let mut quiet = row("Quiet", CamState::Online, "r", "");
        assert!(Wanted::NotRecording.takes(&quiet) && !Wanted::RecordingOff.takes(&quiet));
        quiet.recording = true;
        assert!(!Wanted::NotRecording.takes(&quiet));
        // Offline is said as offline, not as "not recording".
        assert!(!Wanted::NotRecording.takes(&row("Gone", CamState::Offline, "r", "")));
        let mut off = row("Off", CamState::Online, "r", "");
        off.recording_off = true;
        assert!(Wanted::RecordingOff.takes(&off));
        // The switch "Recording" of a camera Milestone leaves out is on; of one it names as off, off.
        let recorders = [recorder(R1, "Rec one")];
        let mut cams = camera_list();
        cams[0]["recordingEnabled"] = json!(false);
        let all = join(&recorders, hardware_list().as_array().unwrap(), cams.as_array().unwrap());
        assert!(!all.iter().find(|c| c.name == "gate").unwrap().recording_enabled && all.iter().find(|c| c.name == "Odd").unwrap().recording_enabled);
    }

    fn row(name: &str, state: CamState, recorder: &str, address: &str) -> DeviceRow {
        DeviceRow { id: format!("id-{name}"), name: name.into(), recorder_id: recorder.into(), recorder_name: format!("Rec {recorder}"), hardware_id: format!("Hw-{}", recorder.to_uppercase()), hardware_name: format!("hw of {name}"), address: address.into(), enabled: state != CamState::Disabled, state, reason: String::new(), recording: false, recording_off: false, motion: false, overflow: false, db_repair: false, width: None, height: None, codec: None, fps: None, fps_requested: None, bytes_per_second: None, used_bytes: None, at: None }
    }

    fn ask(pairs: &[(&str, &str)]) -> Result<Ask, String> {
        Ask::parse(&pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect())
    }

    #[test]
    fn cameras_are_filtered_sorted_and_cut_into_pages() {
        assert_eq!(ask(&[]).unwrap(), Ask { recorder: String::new(), hardware: String::new(), state: Wanted::Any, q: String::new(), page: 0, take: 16, sort: Sort::Name });
        assert_eq!(ask(&[("recorder", " R-A "), ("hardware", " H-1 "), ("state", "Offline"), ("q", " Door "), ("page", "2"), ("take", "200"), ("sort", "state")]).unwrap(), Ask { recorder: "r-a".into(), hardware: "h-1".into(), state: Wanted::State(CamState::Offline), q: "door".into(), page: 2, take: 200, sort: Sort::State });
        assert_eq!(ask(&[("sort", "used")]).unwrap().sort, Sort::Used);
        assert!(ask(&[("sort", "size")]).is_err());
        assert_eq!(ask(&[("state", "problem"), ("q", ""), ("sort", "name")]).unwrap().state, Wanted::Problem);
        assert_eq!(ask(&[("state", "NotRecording")]).unwrap().state, Wanted::NotRecording);
        assert_eq!(ask(&[("state", "recordingoff")]).unwrap().state, Wanted::RecordingOff);
        for bad in [("state", "broken"), ("take", "0"), ("take", "201"), ("take", "x"), ("page", "-1"), ("sort", "size")] {
            assert!(ask(&[bad]).is_err(), "{bad:?}");
        }

        let rows = || vec![
            row("delta", CamState::Online, "A", "http://192.0.2.4/"), row("Alpha", CamState::Offline, "A", "http://192.0.2.1/"), row("charlie", CamState::Disabled, "B", "http://192.0.2.3/"),
            row("Bravo", CamState::Unknown, "B", "http://192.0.2.2/"), row("echo", CamState::Unlicensed, "a", "http://198.51.100.5/"), row("Foxtrot", CamState::Online, "B", "http://198.51.100.6/"),
        ];
        let names = |pairs: &[(&str, &str)]| {
            let (rows, total) = select(rows(), &ask(pairs).unwrap());
            (rows.iter().map(|r| r.name.clone()).collect::<Vec<_>>().join(" "), total)
        };
        assert_eq!(names(&[]), ("Alpha Bravo charlie delta echo Foxtrot".into(), 6));
        assert_eq!(names(&[("sort", "state")]), ("Alpha echo Bravo delta Foxtrot charlie".into(), 6));
        assert_eq!(names(&[("state", "problem")]), ("Alpha Bravo echo".into(), 3));
        assert_eq!(names(&[("state", "online")]), ("delta Foxtrot".into(), 2));
        assert_eq!(names(&[("state", "disabled")]), ("charlie".into(), 1));
        assert_eq!(names(&[("state", "unknown")]), ("Bravo".into(), 1));
        assert_eq!(names(&[("state", "unlicensed")]), ("echo".into(), 1));
        assert_eq!(names(&[("state", "offline")]), ("Alpha".into(), 1));
        assert_eq!(names(&[("recorder", "A")]), ("Alpha delta echo".into(), 3));
        assert_eq!(names(&[("recorder", "b"), ("state", "problem")]), ("Bravo".into(), 1));
        assert_eq!(names(&[("recorder", "none")]), (String::new(), 0));
        assert_eq!(names(&[("hardware", "hw-b"), ("state", "online")]), ("Foxtrot".into(), 1));
        assert_eq!(names(&[("hardware", "hw")]), (String::new(), 0));
        // Text: in the name, the hardware, the recording server or the address.
        assert_eq!(names(&[("q", "ALPHA")]), ("Alpha".into(), 1));
        assert_eq!(names(&[("q", "hw of e")]), ("echo".into(), 1));
        assert_eq!(names(&[("q", "rec b")]), ("Bravo charlie Foxtrot".into(), 3));
        assert_eq!(names(&[("q", "198.51.100.")]), ("echo Foxtrot".into(), 2));
        // Pages: the total is that of all pages; past the end there is nothing.
        assert_eq!(names(&[("take", "4")]), ("Alpha Bravo charlie delta".into(), 6));
        assert_eq!(names(&[("take", "4"), ("page", "1")]), ("echo Foxtrot".into(), 6));
        assert_eq!(names(&[("take", "4"), ("page", "2")]), (String::new(), 6));
        assert_eq!(names(&[("take", "1"), ("page", "2"), ("sort", "state")]), ("Bravo".into(), 6));
        assert_eq!(names(&[("page", "99999999999999999")]), (String::new(), 6));
    }

    #[test]
    fn nothing_is_asked_90_seconds_after_the_last_request() {
        let start = Instant::now();
        let after = |s: u64| start + Duration::from_secs(s);
        assert!(!watched(None, start));
        assert!(watched(Some(start), start));
        assert!(watched(Some(start), after(90)));
        assert!(!watched(Some(start), after(91)));
        assert!(watched(Some(after(5)), start), "a request noted a moment later still counts");
        // Each thing at its own pace, on a look every five seconds.
        assert!(due(None, STATE_EVERY, start));
        let asked = |every: Duration| (0..=60).step_by(5).filter(|s| due(Some(start), every, after(*s))).min().unwrap();
        assert_eq!([DEVICE_STATUS_EVERY, STATE_EVERY, STATISTICS_EVERY, STORAGE_EVERY].map(asked), [15, 30, 30, 60]);
        assert!(!due(Some(start), INVENTORY_EVERY, after(299)) && due(Some(start), INVENTORY_EVERY, after(300)));
        assert!(!due(Some(start), STORAGE_CONFIG_EVERY, after(1799)) && due(Some(start), STORAGE_CONFIG_EVERY, after(1800)));
        assert!(!due(Some(after(10)), STATE_EVERY, start));

        let status = SysStatus::default();
        assert!(!status.is_watched());
        status.touch();
        assert!(status.is_watched());
        *status.asked.lock().unwrap() = Instant::now().checked_sub(Duration::from_secs(91));
        assert!(!status.is_watched());
        // Looking something up for another module is not looking at the page.
        assert!(status.device(C1).is_none());
        assert!(!status.is_watched());
        let empty = status.system(None);
        assert_eq!((&empty["ready"], &empty["counts"]["cameras"], &empty["sources"]["inventory"]["ok"]), (&json!(false), &json!(0), &json!(false)));
    }

    /// A snapshot as a round leaves it, without any request.
    fn filled() -> SysStatus {
        let status = SysStatus::default();
        let at = Utc::now();
        {
            let mut inner = status.inner.lock().unwrap();
            let mut off = recorder("r-off", "Rec off");
            off.enabled = false;
            inner.recorders = vec![off, recorder(R1, "Rec one")];
            inner.cameras = join(&inner.recorders, hardware_list().as_array().unwrap(), camera_list().as_array().unwrap());
            inner.by_id = inner.cameras.iter().enumerate().map(|(i, c)| (c.id.to_lowercase(), i)).collect();
            inner.hardware = hardware_rows(&inner.recorders, hardware_list().as_array().unwrap(), &inner.cameras);
            inner.inventory_at = Some(at);
            let live = inner.rec.entry(R1.into()).or_default();
            live.checked = Some(Checked { address: "http://rec:7563/".into(), via: None, state: Some(RecState { attach: "Attached".into(), connection: "Connected".into() }), error: None, at });
            live.status_at = Some(at);
            live.storages = vec![(StorageStatus { id: S1.into(), name: "Local default".into(), path: "C:\\MediaDatabase".into(), available: true, used: 920, free: 80 }, false)];
            live.storages_at = Some(at);
            live.config.insert(S1.into(), (Some(30720), Some(4320)));
            let stream = |name: &str, live_default: bool, bps: u64, size: Option<(u32, u32)>| crate::recorders::StreamStatistics { id: name.into(), name: name.into(), recording: !live_default, live: true, live_default, bps, fps: 25.0, size, format: "H264".into(), image_bytes: 30_000, fps_requested: 30.0 };
            inner.dev.insert(C1.into(), DevLive { status: Some((says(|s| s.recording = true), at)), statistics: Some(DeviceStatistics { id: C1.into(), used: 123, streams: vec![stream("Record", false, 1000, Some((3840, 2160))), stream("Live", true, 300, Some((1920, 1080)))] }) });
            inner.dev.insert(C2.into(), DevLive { status: Some((says(|s| { s.error = true; s.no_connection = true }), at)), statistics: Some(DeviceStatistics { id: C2.into(), used: 7, streams: vec![stream("Only", false, 50, None)] }) });
            inner.ready = true;
            inner.at = Some(at);
        }
        status
    }

    #[test]
    fn who_is_no_administrator_gets_what_their_own_login_may_read() {
        let status = filled();
        let set = |ids: &[&str]| ids.iter().map(|id| id.to_lowercase()).collect::<std::collections::HashSet<_>>();
        // Two cameras of the first hardware (one of them offline), the hardware and its recording server; not the one that is off.
        let seen = Visible { cameras: set(&[C1, C2]), live: set(&[C1]), hardware: set(&[H1]), recorders: set(&[R1]), ..Default::default() };
        let part = status.system(Some(&seen));
        assert_eq!(part["counts"], json!({ "recorders": 1, "recordersOk": 1, "cameras": 2, "online": 1, "offline": 1, "unlicensed": 0, "disabled": 0, "unknown": 0, "recording": 1, "notRecording": 0, "recordingOff": 0, "storageAlerts": 1 }));
        assert_eq!(part["recorders"].as_array().unwrap().iter().map(|r| (r["name"].as_str().unwrap(), r["cameras"].as_u64().unwrap())).collect::<Vec<_>>(), [("Rec one", 2)]);
        let names = |v: &Value| v["rows"].as_array().unwrap().iter().map(|r| r["name"].as_str().unwrap().to_string()).collect::<Vec<_>>();
        let rows = status.devices(&ask(&[]).unwrap(), Some(&seen));
        assert_eq!((names(&rows), &rows["total"]), (vec!["Door".to_string(), "gate".to_string()], &json!(2)));
        let hardware = status.hardware(None, Some(&seen));
        assert_eq!(names(&hardware), ["Axis north"]);
        assert_eq!(hardware["rows"][0]["cameraIds"], json!([C1, C2]), "and of its cameras only those");
        // Whoever may read nothing gets nothing: no recording server, no camera, no problem of a camera.
        let nothing = status.system(Some(&Visible::default()));
        assert_eq!((&nothing["counts"]["recorders"], &nothing["counts"]["cameras"], nothing["recorders"].as_array().map(Vec::len)), (&json!(0), &json!(0), Some(0)));
        assert!(names(&status.devices(&ask(&[]).unwrap(), Some(&Visible::default()))).is_empty() && names(&status.hardware(None, Some(&Visible::default()))).is_empty());
        // An administrator: all of it.
        assert_eq!((&status.system(None)["counts"]["cameras"], names(&status.hardware(None, None)).len()), (&json!(7), 3));
    }

    #[test]
    fn the_snapshot_adds_up() {
        let status = filled();
        let door = status.device(&C1.to_uppercase()).unwrap();
        assert_eq!((door.state, door.reason.as_str(), door.recording, door.recorder_name.as_str()), (CamState::Online, "", true, "Rec one"));
        // The figures are those of the default live stream, not of the first one.
        assert_eq!((door.width, door.height, door.codec.as_deref(), door.fps, door.fps_requested, door.bytes_per_second, door.used_bytes), (Some(1920), Some(1080), Some("H264"), Some(25.0), Some(30.0), Some(300), Some(123)));
        assert!(door.at.is_some());
        // Without a default stream the first one, and no resolution when the recording server gives none.
        let gate = status.device(C2).unwrap();
        assert_eq!((gate.state, gate.reason.as_str(), gate.width, gate.bytes_per_second), (CamState::Offline, "No connection to the camera", None, Some(50)));
        assert_eq!(status.device(C3).unwrap().state, CamState::Disabled);
        assert_eq!(status.device(C4).unwrap().reason, "The hardware is disabled");
        assert_eq!(status.device(C5).unwrap().state, CamState::Unknown);
        // The hardware of one recording server, of all, and one of them.
        let names = |v: Value| v["rows"].as_array().unwrap().iter().map(|h| h["name"].as_str().unwrap().to_string()).collect::<Vec<_>>();
        assert_eq!(names(status.hardware(Some(&R1.to_uppercase()), None)), ["Axis north", "Bosch yard"]);
        assert_eq!(names(status.hardware(None, None)).len(), 3);
        assert!(names(status.hardware(Some("r-off"), None)).is_empty());
        assert_eq!(status.hardware_one(&H2.to_uppercase()).unwrap().name, "Bosch yard");
        assert!(status.hardware_one("nobody").is_none());

        let all = status.system(None);
        assert_eq!(all["counts"], json!({ "recorders": 2, "recordersOk": 1, "cameras": 7, "online": 1, "offline": 1, "unlicensed": 0, "disabled": 2, "unknown": 3, "recording": 1, "notRecording": 0, "recordingOff": 0, "storageAlerts": 1 }));
        assert_eq!(all["sources"], json!({ "inventory": { "ok": true, "at": all["sources"]["inventory"]["at"], "error": null }, "token": { "ok": true, "error": null } }));
        let one = &all["recorders"][1];
        assert_eq!((&one["name"], &one["ok"], &one["attach"], &one["connection"], &one["error"]), (&json!("Rec one"), &json!(true), &json!("Attached"), &json!("Connected"), &Value::Null));
        assert_eq!((&one["cameras"], &one["camerasOnline"], &one["camerasOffline"], &one["bytesPerSecond"]), (&json!(4), &json!(1), &json!(1), &json!(1350)));
        assert_eq!(one["storages"], json!([{ "id": S1, "name": "Local default", "path": "C:\\MediaDatabase", "archive": false, "available": true, "used": 920, "free": 80, "total": 1000, "percent": 92.0, "level": "warn", "maxSizeMb": 30720, "retainMinutes": 4320 }]));
        assert!(one.get("unreachable").is_none());
        let off = &all["recorders"][0];
        assert_eq!((&off["enabled"], &off["ok"], &off["error"], &off["bytesPerSecond"]), (&json!(false), &json!(false), &json!("Disabled in Milestone."), &Value::Null));
        assert_eq!(all["problems"].as_array().unwrap().iter().map(|p| p["kind"].as_str().unwrap()).collect::<Vec<_>>(), ["storageHigh", "camerasOffline"]);

        let page = status.devices(&ask(&[("state", "problem"), ("take", "2")]).unwrap(), None);
        assert_eq!((&page["total"], &page["page"], &page["take"], page["rows"].as_array().unwrap().len()), (&json!(4), &json!(0), &json!(2), 2));
        assert_eq!(page["rows"][1], json!(status.device(C2).unwrap()));
        assert_eq!(page["rows"][1]["fpsRequested"], json!(30.0));

        // The recording server stops answering: what it said no longer counts, but its time stays.
        status.inner.lock().unwrap().rec.get_mut(R1).unwrap().down = Some("Rec one did not answer at http://rec:7563/ within 3 seconds.".into());
        let door = status.device(C1).unwrap();
        assert_eq!((door.state, door.reason.as_str(), door.recording, door.bytes_per_second), (CamState::Unknown, "The recording server does not answer", false, None));
        assert!(door.at.is_some());
        assert_eq!(status.device(C3).unwrap().state, CamState::Disabled);
        let all = status.system(None);
        assert_eq!((&all["counts"]["recordersOk"], &all["counts"]["unknown"], &all["recorders"][1]["ok"], &all["recorders"][1]["bytesPerSecond"]), (&json!(0), &json!(5), &json!(false), &Value::Null));
        assert_eq!(all["problems"][0], json!({ "severity": "bad", "kind": "recorderUnreachable", "subject": "Rec one", "recorderId": R1, "count": 4, "text": "Rec one did not answer at http://rec:7563/ within 3 seconds." }));
        // And without a token nothing is known of any camera that is switched on.
        let mut inner = status.inner.lock().unwrap();
        inner.rec.get_mut(R1).unwrap().down = None;
        inner.token_error = Some("Milestone gave no token for the recording servers (503)".into());
        assert_eq!(inner.row(&inner.cameras[1]).reason, "Milestone gave the service no token for the recording servers");
        assert_eq!(inner.system(None)["sources"]["token"], json!({ "ok": false, "error": "Milestone gave no token for the recording servers (503)" }));
    }

    // ---------- the whole way, against a stand-in server on 127.0.0.1

    #[tokio::test]
    async fn a_round_against_a_stand_in_server() {
        let seen = Arc::new(Mutex::new(Vec::<String>::new()));
        let noted = seen.clone();
        let own = Arc::new(Mutex::new(String::new()));
        let own_base = own.clone();
        let logins = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let base = stand_in(move |head, body| {
            let line = head.lines().next().unwrap_or("").to_string();
            let path = line.split(' ').nth(1).unwrap_or("").to_string();
            let low = head.to_lowercase();
            if path.contains("/API/IDP/connect/token") {
                (200, "{\"access_token\":\"oauth-secret\",\"expires_in\":3600}".into())
            } else if path.ends_with("/api/rest/v1/sites") {
                (200, "{\"array\":[{\"name\":\"stand-in\",\"version\":\"26.2\"}]}".into())
            } else if path.to_lowercase().contains("servercommandserviceoauth.svc") {
                (200, LOGIN_REPLY.replace("TOKEN#0a1b2c3d", &format!("TOKEN#{}a1b2c3d", logins.fetch_add(1, Ordering::SeqCst) + 1)))
            } else if let Some(rest) = path.strip_prefix("/api/rest/v1/") {
                assert!(!rest.contains("task="), "the status never runs a task");
                noted.lock().unwrap().push(rest.to_string());
                let me = own_base.lock().unwrap().clone();
                match rest {
                    "recordingServers" => (200, json!({ "array": [
                        { "id": R1, "name": "Rec one", "displayName": "Rec one", "enabled": true, "hostName": "ignored", "portNumber": 7563, "webServerUri": format!("{me}/"), "activeWebServerUri": "", "version": "26.2", "relations": { "parent": { "type": "sites", "id": "s" } } },
                        { "id": "11111111-0000-4000-8000-000000000002", "name": "Rec gone", "enabled": true, "hostName": "127.0.0.1", "webServerUri": "http://127.0.0.1:9/" }
                    ] }).to_string()),
                    "cameras?disabled" => (200, json!({ "array": camera_list() }).to_string()),
                    "hardware?disabled" => (200, json!({ "array": hardware_list() }).to_string()),
                    _ if rest == format!("recordingServers/{R1}/storages") => (200, json!({ "array": [{ "id": S1, "name": "Local default", "diskPath": "C:\\MediaDatabase", "retainMinutes": 4320, "maxSize": 30720, "isDefault": true }] }).to_string()),
                    _ => (404, String::new()),
                }
            } else if path.contains("/RecorderStatusService/RecorderStatusService2.asmx") {
                assert!(!low.contains("authorization:"), "the token goes in the body only");
                assert!(body.contains("<token>TOKEN#"));
                let method = ["GetRecorderStatus", "GetRecordingStorageStatus", "GetArchiveStorageStatus", "GetCurrentDeviceStatus", "GetVideoDeviceStatistics"].into_iter().find(|m| head.contains(&format!("\"http://videoos.net/2/XProtectCSRecorderStatus2/{m}\""))).unwrap_or("?");
                noted.lock().unwrap().push(format!("soap {method}"));
                assert!(body.contains(&format!("<{method} xmlns=\"http://videoos.net/2/XProtectCSRecorderStatus2\">")));
                match method {
                    "GetRecorderStatus" => (200, STATUS_REPLY.into()),
                    "GetRecordingStorageStatus" => (200, STORAGE_REPLY.into()),
                    "GetArchiveStorageStatus" => (200, NO_ARCHIVES_REPLY.into()),
                    // Only the cameras that are switched on are asked for, each once.
                    "GetCurrentDeviceStatus" => {
                        assert_eq!(body.matches("<guid>").count(), 2, "{body}");
                        assert!(body.contains(&format!("<deviceIds><guid>{C1}</guid><guid>{C2}</guid></deviceIds>")));
                        (200, DEVICE_STATUS_REPLY.into())
                    }
                    // A token that ran out early: refused once, taken after the renewal.
                    "GetVideoDeviceStatistics" if body.contains("<token>TOKEN#1a1b2c3d") => (500, ASMX_FAULT.into()),
                    "GetVideoDeviceStatistics" => (200, DEVICE_STATISTICS_REPLY.into()),
                    _ => (404, String::new()),
                }
            } else {
                (404, String::new())
            }
        });
        *own.lock().unwrap() = base.clone();

        let store = temp_store("sysstatus");
        let conn = Arc::new(Conn::new(store.clone()));
        let recorders = Arc::new(Recorders::new(conn.clone(), store.clone()));
        let status = Arc::new(SysStatus::default());
        let (s, c, r) = (status.clone(), conn.clone(), recorders.clone());
        let supervisor = tokio::spawn(async move { s.supervise(&c, &r).await });

        // Nobody looks: a round a minute (for the downtime of cameras). The first ran before the connection,
        // so nothing was asked, and the next waits its minute.
        conn.connect(ConnectionSettings { server_url: base.clone(), username: "service".into(), password: Some("x".into()), ..Default::default() }).await.unwrap();
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert!(seen.lock().unwrap().is_empty(), "{:?}", seen.lock().unwrap());
        assert!(status.checked_at().is_none(), "a round without a connection is no reading");

        // Someone looks: one round, and the answer is there.
        status.touch();
        let ready = async {
            while status.checked_at().is_none() {
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        };
        tokio::time::timeout(Duration::from_secs(15), ready).await.expect("the first round finishes");
        let all = status.system(None);
        assert_eq!(all["sources"]["inventory"]["error"], Value::Null, "{all}");
        assert_eq!(all["sources"]["token"], json!({ "ok": true, "error": null }));
        assert_eq!(all["counts"], json!({ "recorders": 2, "recordersOk": 1, "cameras": 7, "online": 1, "offline": 1, "unlicensed": 0, "disabled": 2, "unknown": 3, "recording": 1, "notRecording": 0, "recordingOff": 0, "storageAlerts": 1 }), "{all}");
        let (gone, one) = (&all["recorders"][0], &all["recorders"][1]);
        assert_eq!((&one["id"], &one["ok"], &one["attach"], &one["connection"], &one["error"], &one["uri"]), (&json!(R1), &json!(true), &json!("Attached"), &json!("Connected"), &Value::Null, &json!(format!("{base}/"))));
        assert_eq!((&one["cameras"], &one["camerasOnline"], &one["camerasOffline"], &one["bytesPerSecond"]), (&json!(4), &json!(1), &json!(1), &json!(868_400)));
        assert_eq!(one["storages"], json!([{ "id": S1, "name": "Local default", "path": "C:\\MediaDatabase", "archive": false, "available": true, "used": 31_418_307_979u64, "free": 793_946_741, "total": 32_212_254_720u64, "percent": 97.5, "level": "bad", "maxSizeMb": 30720, "retainMinutes": 4320 }]));
        assert!(one["at"].is_string() && one["storagesAt"].is_string());
        assert_eq!((&gone["name"], &gone["ok"], &gone["attach"], &gone["cameras"]), (&json!("Rec gone"), &json!(false), &Value::Null, &json!(0)));
        assert!(gone["error"].as_str().unwrap().starts_with("Rec gone "), "{gone}");
        assert_eq!(all["problems"].as_array().unwrap().iter().map(|p| (p["severity"].as_str().unwrap(), p["kind"].as_str().unwrap(), p["subject"].as_str().unwrap())).collect::<Vec<_>>(), [("bad", "recorderUnreachable", "Rec gone"), ("bad", "storageHigh", "Local default"), ("warn", "camerasOffline", "Rec one")]);
        assert!(!all.to_string().contains("TOKEN"), "the token never leaves the service");

        let door = status.device(C1).unwrap();
        assert_eq!((door.state, door.recording, door.motion, door.width, door.height, door.codec.as_deref(), door.fps, door.bytes_per_second, door.used_bytes), (CamState::Online, true, true, Some(1920), Some(1080), Some("H264"), Some(25.0), Some(770_000), Some(1_234_567_890)));
        let gate = status.device(C2).unwrap();
        assert_eq!((gate.state, gate.reason.as_str(), gate.width, gate.codec.as_deref()), (CamState::Offline, "No connection to the camera", None, None));

        // What was asked: three lists and one storage configuration, each SOAP call once, and
        // the statistics twice because the first token was refused.
        let asked = seen.lock().unwrap().clone();
        let count = |what: &str| asked.iter().filter(|a| *a == what).count();
        assert_eq!(["recordingServers", "cameras?disabled", "hardware?disabled"].map(count), [1, 1, 1], "{asked:?}");
        assert_eq!(count(&format!("recordingServers/{R1}/storages")), 1);
        assert_eq!(asked.iter().filter(|a| a.ends_with("/storages")).count(), 2);
        assert_eq!(["soap GetRecorderStatus", "soap GetRecordingStorageStatus", "soap GetArchiveStorageStatus", "soap GetCurrentDeviceStatus", "soap GetVideoDeviceStatistics"].map(count), [1, 1, 1, 1, 2], "{asked:?}");

        // "Refresh" asks everything again, the recording server that is being left alone too;
        // pressed again at once it answers with what there is.
        let before = seen.lock().unwrap().len();
        tokio::time::timeout(Duration::from_secs(15), status.refresh()).await.unwrap();
        let asked = seen.lock().unwrap()[before..].to_vec();
        let count = |what: &str| asked.iter().filter(|a| *a == what).count();
        // (The state may be answered from the one asked a moment ago.)
        assert_eq!(["soap GetRecordingStorageStatus", "soap GetArchiveStorageStatus", "soap GetCurrentDeviceStatus", "soap GetVideoDeviceStatistics", "cameras?disabled", "hardware?disabled"].map(count), [1, 1, 1, 1, 1, 1], "{asked:?}");
        assert!(!asked.iter().any(|a| a.ends_with("/storages")), "the storage configuration is good for half an hour while nothing is changed");
        let before = seen.lock().unwrap().len();
        status.refresh().await;
        assert_eq!(seen.lock().unwrap().len(), before);
        // A change through the service may be one of a storage: its size and retention are asked again at the next round.
        conn.invalidate();
        status.wake.notify_one();
        let again = async {
            while !seen.lock().unwrap()[before..].contains(&format!("recordingServers/{R1}/storages")) {
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        };
        tokio::time::timeout(Duration::from_secs(15), again).await.expect("the storage configuration is read again");
        status.touch();
        tokio::time::sleep(Duration::from_millis(500)).await;
        let before = seen.lock().unwrap().len();

        // Nobody has looked for 91 seconds: the rounds go on, a minute apart, and ask only what is due (nothing, this soon).
        *status.asked.lock().unwrap() = Instant::now().checked_sub(Duration::from_secs(91));
        status.wake.notify_one();
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert_eq!(status.system(None)["ready"], true);
        assert!(status.checked_at().is_some());
        assert_eq!(seen.lock().unwrap().len(), before);
        assert_eq!(status.device(C1).unwrap().state, CamState::Online, "what is kept can still be looked up");
        supervisor.abort();
    }
}
