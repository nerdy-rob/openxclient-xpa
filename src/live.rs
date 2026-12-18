//! Live video for the page: one connection to the recording server per camera and kind of
//! picture, shared by everyone who watches it, and the WebSocket that carries it to a browser.
//!
//! The video is passed on as the camera made it (H.264 or H.265); nothing is decoded here. A
//! browser that cannot play it asks for pictures instead, which the recording server converts
//! to JPEG. A camera with a privacy mask is not shown at all.
//!
//! The life of a connection follows MilestoneMobile, lib/player/live_controller.dart, with what
//! was measured on a real XProtect 26.2: a camera without license or without connection is
//! answered by the recording server closing the socket right after `live`, so the camera is
//! asked about first (`GetCurrentDeviceStatus`) and looked at again every 15 seconds.

use std::collections::{HashMap, VecDeque};
use std::net::SocketAddr;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use base64::Engine as _;
use bytes::{BufMut, Bytes, BytesMut};
use futures::{SinkExt, StreamExt};
use serde_json::{json, Value};
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::{broadcast, watch};

use crate::h26x::{self, Codec, Params, Sets};
use crate::imageserver::{self, Client, Event, Picture};
use crate::milestone::{Milestone, MsError};
use crate::recorders::{self, Recorder, Recorders};
use crate::store::Store;
use crate::sync::Conn;

// ---------- limits and timing

/// How much is held and served at once.
#[derive(Debug, Clone)]
pub struct Limits {
    /// Connections to recording servers at once (settings key `liveMaxStreams`).
    pub max_upstreams: usize,
    /// People watching the same stream at once (settings key `liveMaxViewers`).
    pub max_viewers: usize,
    /// The pictures since the last key frame are kept for whoever joins, up to this much.
    pub gop_bytes: usize,
    pub gop_frames: usize,
}

impl Default for Limits {
    fn default() -> Limits {
        Limits { max_upstreams: 64, max_viewers: 8, gop_bytes: 8 * 1024 * 1024, gop_frames: 300 }
    }
}

/// How long things wait. One place, so the tests can hurry.
#[derive(Debug, Clone)]
pub struct Pace {
    /// A stream nobody watches is closed after this.
    pub linger: Duration,
    /// A camera that cannot be shown is looked at again after this.
    pub recheck: Duration,
    /// The recording server gets this long to take the connection, and again to answer `connect`.
    pub dial: Duration,
    /// Neither a picture nor a status for this long: the connection is dead.
    pub watchdog: Duration,
    /// Status but no picture for this long from a camera that is connected: the same.
    pub no_video: Duration,
    /// A stream that ran this long counts as healthy: the next failure starts the steps anew.
    pub healthy: Duration,
    /// A masked camera is looked at again after this.
    pub masked: Duration,
    /// The waits before connecting again after the 1st, 2nd … failure in a row.
    pub steps: [Duration; 5],
    /// A ping to the browser this often; one that says nothing for three of them is gone.
    pub ping: Duration,
    /// A browser that does not take a message within this is gone.
    pub send: Duration,
    /// How long somebody waits to hear from Milestone where a camera is recorded.
    pub place: Duration,
}

impl Default for Pace {
    fn default() -> Pace {
        let s = Duration::from_secs;
        Pace { linger: s(5), recheck: s(15), dial: s(5), watchdog: s(10), no_video: s(30), healthy: s(30), masked: s(60), steps: [s(1), s(2), s(5), s(10), s(15)], ping: s(20), send: s(10), place: s(10) }
    }
}

/// The wait before connecting again after this many failures in a row: 1, 2, 5, 10, then 15 seconds.
pub fn back_off(steps: &[Duration; 5], failures: u32) -> Duration {
    steps[(failures.max(1) as usize - 1).min(steps.len() - 1)]
}

/// Where a camera is recorded is asked again after this.
const PLACE_FOR: Duration = Duration::from_secs(300);
/// A camera whose video no browser can play is served as pictures for this long before its video is tried again.
const PICTURES_FOR: Duration = Duration::from_secs(600);
/// Key frames in a row whose parameter sets cannot be read before the stream is given up as video.
const UNREADABLE_KEYS: u32 = 10;
/// How many messages may wait for one browser before it is skipped ahead.
const QUEUE: usize = 128;
/// A browser that fell behind this often within `SLOW_WINDOW` is too slow for the stream.
const SLOW_LAGS: usize = 3;
const SLOW_WINDOW: Duration = Duration::from_secs(30);

const CONNECTING: &str = "Connecting to the camera…";
const TOO_SLOW: &str = "The connection is too slow for this video";
const PICTURES_ASKED: &str = "This browser cannot play the camera's video. Showing pictures converted by the recording server instead.";

// ---------- what a browser is told

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Connecting,
    Live,
    Offline,
    Unlicensed,
    Disabled,
    Unavailable,
    Masked,
    Limit,
    Error,
}

impl Kind {
    fn word(self) -> &'static str {
        match self {
            Kind::Connecting => "connecting",
            Kind::Live => "live",
            Kind::Offline => "offline",
            Kind::Unlicensed => "unlicensed",
            Kind::Disabled => "disabled",
            Kind::Unavailable => "unavailable",
            Kind::Masked => "masked",
            Kind::Limit => "limit",
            Kind::Error => "error",
        }
    }
}

/// How a stream is: a word for the page and a sentence for the person.
#[derive(Debug, Clone, PartialEq)]
pub struct State {
    pub kind: Kind,
    pub text: String,
    /// In how many seconds it is tried again by itself.
    pub retry_in: Option<u64>,
}

impl State {
    fn new(kind: Kind, text: impl Into<String>, retry: Option<Duration>) -> State {
        State { kind, text: text.into(), retry_in: retry.map(|d| d.as_secs_f64().ceil() as u64) }
    }

    fn json(&self) -> String {
        json!({ "type": "state", "state": self.kind.word(), "text": self.text, "retryIn": self.retry_in }).to_string()
    }
}

/// What a decoder has to be set up with. Every change gets the next `generation`, and the
/// pictures say which one they belong to.
#[derive(Debug, Clone, PartialEq)]
pub struct Config {
    pub codec: String,
    pub kind: &'static str,
    pub width: u32,
    pub height: u32,
    /// The `avcC` / `hvcC` record in base64, for a decoder that wants one.
    pub description: Option<String>,
    pub generation: u32,
}

impl Config {
    pub(crate) fn json(&self) -> String {
        json!({ "type": "config", "codec": self.codec, "kind": self.kind, "width": self.width, "height": self.height, "description": self.description, "generation": self.generation }).to_string()
    }
}

/// The number of the next decoder set-up. One count for all streams, so that a browser that is
/// moved from a camera's video to its pictures never sees a number twice.
static GENERATION: AtomicU32 = AtomicU32::new(0);

/// The number of the next decoder set-up, also for the pictures of recordings (archive.rs).
pub(crate) fn next_generation() -> u32 {
    GENERATION.fetch_add(1, Ordering::Relaxed) + 1
}

pub(crate) const VIDEO: u8 = 1;
pub(crate) const JPEG: u8 = 2;

/// A picture as it goes to the browser: 16 bytes (kind, flags, two reserved, the generation,
/// the time in milliseconds; big-endian), then the picture.
pub fn wire(kind: u8, key: bool, generation: u32, timestamp_ms: u64, parts: &[&[u8]]) -> Bytes {
    let mut out = BytesMut::with_capacity(16 + parts.iter().map(|p| p.len()).sum::<usize>());
    out.put_u8(kind);
    out.put_u8(key as u8);
    out.put_u16(0);
    out.put_u32(generation);
    out.put_u64(timestamp_ms);
    for part in parts {
        out.put_slice(part);
    }
    out.freeze()
}

#[derive(Debug, Clone)]
pub struct Frame {
    pub key: bool,
    pub generation: u32,
    pub wire: Bytes,
}

/// What a stream hands to those who watch it.
#[derive(Debug, Clone)]
pub enum Item {
    State(State),
    Config(Arc<Config>),
    Status { recording: bool, motion: bool },
    Frame(Frame),
    /// This camera cannot be shown as video: whoever watches moves to the pictures. With why.
    Fallback(String),
}

/// A message for the browser.
#[derive(Debug, Clone, PartialEq)]
pub enum Out {
    Text(String),
    Binary(Bytes),
}

/// What one browser has been sent, to decide what it gets next: a picture only for the decoder
/// set-up it knows, and after a gap nothing before the next key frame.
#[derive(Debug, Default)]
pub struct Relay {
    generation: Option<u32>,
    running: bool,
}

impl Relay {
    pub fn pass(&mut self, item: &Item) -> Option<Out> {
        match item {
            Item::State(state) => {
                self.running &= state.kind == Kind::Live;
                Some(Out::Text(state.json()))
            }
            Item::Config(config) if self.generation == Some(config.generation) => None,
            Item::Config(config) => {
                self.generation = Some(config.generation);
                self.running = false;
                Some(Out::Text(config.json()))
            }
            Item::Status { recording, motion } => Some(Out::Text(json!({ "type": "status", "recording": recording, "motion": motion }).to_string())),
            Item::Frame(frame) => {
                if Some(frame.generation) != self.generation {
                    self.running = false;
                    return None;
                }
                self.running |= frame.key;
                self.running.then(|| Out::Binary(frame.wire.clone()))
            }
            Item::Fallback(_) => None,
        }
    }

    /// Messages were lost on the way: nothing more before the next key frame.
    pub fn lagged(&mut self) {
        self.running = false;
    }
}

// ---------- one stream and what it keeps for whoever joins

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Mode {
    /// The camera's own video.
    Video,
    /// Pictures converted by the recording server.
    Jpeg,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Size {
    Tile,
    Full,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Key {
    pub camera: String,
    pub mode: Mode,
    pub size: Size,
}

impl Key {
    fn picture(&self) -> Picture {
        match (self.mode, self.size) {
            (Mode::Video, _) => Picture::Raw,
            (Mode::Jpeg, Size::Tile) => Picture::Jpeg { width: 640, height: 640 },
            (Mode::Jpeg, Size::Full) => Picture::Jpeg { width: 1280, height: 1280 },
        }
    }

    /// For a tile the recording server is asked for the smallest stream of the camera that covers it.
    fn hint(&self) -> Option<(u32, u32)> {
        (self.mode == Mode::Video && self.size == Size::Tile).then_some((480, 270))
    }
}

/// A new decoder set-up, before it has its generation.
pub(crate) struct Draft {
    pub codec: String,
    pub kind: &'static str,
    pub width: u32,
    pub height: u32,
    pub description: Option<String>,
}

/// Where `Feed` hands its pictures: a live stream, or the pictures of a recording.
pub(crate) trait Sink {
    /// Pictures were asked for: video that comes all the same is not handed on.
    fn pictures_only(&self) -> bool;
    /// One picture, with the new decoder set-up when it needs one.
    fn picture(&mut self, draft: Option<Draft>, kind: u8, key: bool, timestamp_ms: u64, parts: &[&[u8]]);
}

impl Sink for &Stream {
    fn pictures_only(&self) -> bool {
        self.key.mode == Mode::Jpeg
    }
    fn picture(&mut self, draft: Option<Draft>, kind: u8, key: bool, timestamp_ms: u64, parts: &[&[u8]]) {
        Stream::picture(self, draft, kind, key, timestamp_ms, parts)
    }
}

struct Shared {
    tx: broadcast::Sender<Item>,
    state: State,
    config: Option<Arc<Config>>,
    generation: u32,
    /// The pictures since the last key frame, that one first. Empty when there is none to start from.
    gop: Vec<Frame>,
    gop_bytes: usize,
    status: Option<(bool, bool)>,
    fallback: Option<String>,
}

pub struct Stream {
    pub key: Key,
    shared: Mutex<Shared>,
    viewers: watch::Sender<usize>,
    /// Who watches, and through how many connections each: the limit counts people, not connections.
    people: Mutex<HashMap<String, usize>>,
    gop_frames: usize,
    gop_bytes: usize,
}

impl Stream {
    fn new(key: Key, limits: &Limits) -> Stream {
        let shared = Shared { tx: broadcast::channel(QUEUE).0, state: State::new(Kind::Connecting, CONNECTING, None), config: None, generation: 0, gop: vec![], gop_bytes: 0, status: None, fallback: None };
        Stream { key, shared: Mutex::new(shared), viewers: watch::channel(0).0, people: Mutex::new(HashMap::new()), gop_frames: limits.gop_frames, gop_bytes: limits.gop_bytes }
    }

    fn items(shared: &Shared, pictures: bool) -> Vec<Item> {
        if let Some(why) = &shared.fallback {
            return vec![Item::Fallback(why.clone())];
        }
        let mut items = vec![Item::State(shared.state.clone())];
        items.extend(shared.config.clone().map(Item::Config));
        if pictures {
            items.extend(shared.gop.iter().cloned().map(Item::Frame));
        }
        items.extend(shared.status.map(|(recording, motion)| Item::Status { recording, motion }));
        items
    }

    /// How the stream is now: its state, the decoder set-up, and the status. For someone who
    /// fell behind; the pictures are left out, the next key frame is theirs.
    pub fn now(&self) -> Vec<Item> {
        Self::items(&self.shared.lock().unwrap(), false)
    }

    /// For someone who joins: what there is to show at once (state, decoder set-up, the pictures
    /// since the last key frame, status), and everything after it. Nothing is missed in between
    /// and nothing comes twice.
    fn subscribe(&self) -> (Vec<Item>, broadcast::Receiver<Item>) {
        let shared = self.shared.lock().unwrap();
        (Self::items(&shared, true), shared.tx.subscribe())
    }

    fn kind(&self) -> Kind {
        self.shared.lock().unwrap().state.kind
    }

    /// A state other than live: there is no picture to start from any more.
    fn state(&self, kind: Kind, text: impl Into<String>, retry: Option<Duration>) {
        let mut shared = self.shared.lock().unwrap();
        shared.state = State::new(kind, text, retry);
        shared.gop.clear();
        shared.gop_bytes = 0;
        let _ = shared.tx.send(Item::State(shared.state.clone()));
    }

    fn status(&self, recording: bool, motion: bool) {
        let mut shared = self.shared.lock().unwrap();
        if shared.status != Some((recording, motion)) {
            shared.status = Some((recording, motion));
            let _ = shared.tx.send(Item::Status { recording, motion });
        }
    }

    /// One picture. A key frame makes the stream live, and comes after a new decoder set-up.
    fn picture(&self, draft: Option<Draft>, kind: u8, key: bool, timestamp_ms: u64, parts: &[&[u8]]) {
        let mut shared = self.shared.lock().unwrap();
        let fresh = draft.map(|draft| {
            shared.generation = next_generation();
            let config = Arc::new(Config { codec: draft.codec, kind: draft.kind, width: draft.width, height: draft.height, description: draft.description, generation: shared.generation });
            shared.config = Some(config.clone());
            config
        });
        let frame = Frame { key, generation: shared.generation, wire: wire(kind, key, shared.generation, timestamp_ms, parts) };
        if key {
            if shared.state.kind != Kind::Live {
                shared.state = State::new(Kind::Live, "Live", None);
                let _ = shared.tx.send(Item::State(shared.state.clone()));
            }
            shared.gop.clear();
            shared.gop_bytes = 0;
        }
        if let Some(config) = fresh {
            let _ = shared.tx.send(Item::Config(config));
        }
        if key || !shared.gop.is_empty() {
            if shared.gop.len() < self.gop_frames && shared.gop_bytes + frame.wire.len() <= self.gop_bytes {
                shared.gop_bytes += frame.wire.len();
                shared.gop.push(frame.clone());
            } else {
                // Too much to keep: whoever joins now waits for the next key frame.
                shared.gop.clear();
                shared.gop_bytes = 0;
            }
        }
        let _ = shared.tx.send(Item::Frame(frame));
    }

    fn fallback(&self, why: &str) {
        let mut shared = self.shared.lock().unwrap();
        shared.fallback = Some(why.to_string());
        shared.gop.clear();
        shared.gop_bytes = 0;
        let _ = shared.tx.send(Item::Fallback(why.to_string()));
    }
}

/// Width and height of a JPEG, from its frame header.
pub fn jpeg_size(b: &[u8]) -> Option<(u32, u32)> {
    let mut at = 2;
    while at + 9 <= b.len() && b[at] == 0xFF {
        let marker = b[at + 1];
        if matches!(marker, 0xC0..=0xCF) && !matches!(marker, 0xC4 | 0xC8 | 0xCC) {
            return Some((u16::from_be_bytes([b[at + 7], b[at + 8]]) as u32, u16::from_be_bytes([b[at + 5], b[at + 6]]) as u32));
        }
        at += 2 + if matches!(marker, 0xD0..=0xD9 | 0x01 | 0xFF) { 0 } else { u16::from_be_bytes([b[at + 2], b[at + 3]]) as usize };
    }
    None
}

/// What the decoder was last set up for.
#[derive(PartialEq)]
enum Shown {
    Jpeg(u32, u32),
    Video(Params),
}

/// Turns what a recording server sends into what a stream hands on: finds the parameter sets,
/// says when the decoder has to be set up anew, and holds back what no decoder could start with.
#[derive(Default)]
pub(crate) struct Feed {
    codec: Option<Codec>,
    sets: Sets,
    shown: Option<Shown>,
    /// A key frame was handed on, so the pictures after it can be.
    started: bool,
    unreadable: u32,
}

impl Feed {
    /// A new connection, or a gap: nothing before the next key frame.
    pub(crate) fn reset(&mut self) {
        self.started = false;
    }

    /// Hands a picture on. Answers a sentence when this stream cannot be shown as video.
    pub(crate) fn take(&mut self, mut stream: impl Sink, event: Event) -> Option<String> {
        match event {
            Event::Jpeg { timestamp_ms, data } => {
                let (width, height) = jpeg_size(&data).unwrap_or((0, 0));
                let now = Shown::Jpeg(width, height);
                let draft = (self.shown.as_ref() != Some(&now)).then(|| Draft { codec: "jpeg".into(), kind: "jpeg", width, height, description: None });
                self.shown = Some(now);
                self.started = false;
                stream.picture(draft, JPEG, true, timestamp_ms, &[&data]);
                None
            }
            Event::Frame { .. } if stream.pictures_only() => None,
            Event::Frame { codec: codec @ (Codec::H264 | Codec::H265), key, timestamp_ms, data } => {
                if self.codec != Some(codec) {
                    (self.codec, self.sets, self.started) = (Some(codec), Sets::default(), false);
                }
                let carried = self.sets.take(&data, codec);
                if !h26x::has_picture(&data, codec) {
                    return None; // parameter sets sent on their own: kept, not handed on
                }
                if !key {
                    if self.started {
                        stream.picture(None, VIDEO, false, timestamp_ms, &[&data]);
                    }
                    return None;
                }
                let Some(params) = self.sets.build(codec) else {
                    self.started = false;
                    self.unreadable += 1;
                    return (self.unreadable >= UNREADABLE_KEYS).then(|| format!("The {} video of this camera cannot be read. Showing pictures converted by the recording server instead.", codec.name()));
                };
                self.unreadable = 0;
                // A decoder that is fed Annex B needs the parameter sets with the key frame.
                let front = params.annex_b(carried);
                let draft = (self.shown.as_ref().is_none_or(|shown| *shown != Shown::Video(params.clone()))).then(|| Draft {
                    codec: params.codec_string(),
                    kind: codec.kind(),
                    width: params.width,
                    height: params.height,
                    description: Some(base64::engine::general_purpose::STANDARD.encode(params.description())),
                });
                if draft.is_some() {
                    self.shown = Some(Shown::Video(params));
                }
                self.started = true;
                stream.picture(draft, VIDEO, true, timestamp_ms, &[&front, &data]);
                None
            }
            Event::Frame { codec, .. } => Some(format!("This camera sends its video as {}, which a browser cannot play. Showing pictures converted by the recording server instead.", codec.name())),
            _ => None,
        }
    }
}

// ---------- where a camera is recorded, and how it is

/// A camera's name and the recording server it belongs to.
#[derive(Debug, Clone)]
pub(crate) struct Place {
    pub name: String,
    pub recorder: Recorder,
}

pub(crate) type Problem = (Kind, String);

fn text_of(item: &Value, name: &str) -> String {
    item[name].as_str().unwrap_or("").trim().to_string()
}

/// The id of what an item of the configuration belongs to, when that is of the expected kind
/// and an id that can go into an address.
fn parent(item: &Value, kind: &str) -> Option<String> {
    let parent = &item["relations"]["parent"];
    let id = uuid::Uuid::parse_str(parent["id"].as_str()?.trim()).ok()?;
    parent["type"].as_str()?.eq_ignore_ascii_case(kind).then(|| id.to_string())
}

/// What is said of a camera Milestone does not have (any more).
pub(crate) const NO_SUCH_CAMERA: &str = "Milestone has no camera with this id.";

/// One item of the configuration. One that Milestone does not have is an answer, not a fault.
async fn configured(ms: &Milestone, path: &str) -> Result<Value, MsError> {
    let mut answer = ms.look_up(path).await?;
    Ok(answer["data"].take())
}

/// Camera → hardware → recording server: two requests, and the list of recording servers.
async fn locate(ms: &Milestone, conn: &Conn, camera: &str) -> Result<Place, Problem> {
    let unavailable = |e: MsError| (Kind::Unavailable, crate::api::said(&e));
    let item = configured(ms, &format!("cameras/{camera}")).await.map_err(|e| if e.status == Some(404) { (Kind::Error, NO_SUCH_CAMERA.to_string()) } else { unavailable(e) })?;
    let name = [text_of(&item, "displayName"), text_of(&item, "name")].into_iter().find(|n| !n.is_empty()).unwrap_or_else(|| camera.to_string());
    let hardware = parent(&item, "hardware").ok_or_else(|| (Kind::Error, format!("Milestone does not say which hardware {name} belongs to.")))?;
    let hardware = configured(ms, &format!("hardware/{hardware}")).await.map_err(unavailable)?;
    let recorder = parent(&hardware, "recordingServers").ok_or_else(|| (Kind::Error, format!("Milestone does not say which recording server records {name}.")))?;
    let recorder = conn.recorders().await.map_err(unavailable)?.into_iter().find(|r| r.id.eq_ignore_ascii_case(&recorder));
    let recorder = recorder.ok_or_else(|| (Kind::Unavailable, format!("Milestone does not list the recording server that records {name}.")))?;
    if recorder.uri.is_empty() {
        return Err((Kind::Unavailable, format!("Milestone gives no address for {}.", recorder.name)));
    }
    Ok(Place { name, recorder })
}

const SOAP: &str = "http://schemas.xmlsoap.org/soap/envelope/";
const STATUS_NS: &str = "http://videoos.net/2/XProtectCSRecorderStatus2";
const STATUS_PATH: &str = "RecorderStatusService/RecorderStatusService2.asmx";

/// `GetCurrentDeviceStatus` for one camera: the token in the body only.
fn device_envelope(token: &str, camera: &str) -> String {
    format!(
        "<soap:Envelope xmlns:soap=\"{SOAP}\"><soap:Body><GetCurrentDeviceStatus xmlns=\"{STATUS_NS}\"><token>{}</token><deviceIds><guid>{}</guid></deviceIds></GetCurrentDeviceStatus></soap:Body></soap:Envelope>",
        recorders::xml_escape(token),
        recorders::xml_escape(camera)
    )
}

/// What a recording server says about one camera.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Device {
    enabled: bool,
    started: bool,
    not_licensed: bool,
    no_connection: bool,
}

impl Device {
    /// Why this camera has no picture to show, when it has none.
    fn problem(&self) -> Option<Problem> {
        if !self.enabled {
            Some((Kind::Disabled, "This camera is disabled in Milestone.".into()))
        } else if self.not_licensed {
            Some((Kind::Unlicensed, "This camera has no license in Milestone.".into()))
        } else if self.no_connection {
            Some((Kind::Offline, "The recording server has no connection to this camera.".into()))
        } else {
            None
        }
    }
}

#[derive(Debug, PartialEq)]
enum Checked {
    Device(Device),
    /// The token was not taken.
    Refused(String),
    /// The recording server did not answer at all.
    Unreachable(String),
    /// An answer that says nothing about the camera. The video is tried anyway.
    Unknown(String),
}

/// Reads the reply of `GetCurrentDeviceStatus`: the `CameraDeviceStatus` with this `DeviceId`.
fn read_device(camera: &str, status: u16, body: &str) -> Checked {
    let doc = roxmltree::Document::parse(body.trim_start_matches('\u{feff}').trim()).ok();
    let named = |node: roxmltree::Node, name: &str| node.children().find(|n| n.is_element() && n.tag_name().name() == name).map(|n| n.descendants().filter_map(|t| if t.is_text() { t.text() } else { None }).collect::<String>().trim().to_string());
    if let Some(fault) = doc.as_ref().and_then(|d| d.descendants().find(|n| n.is_element() && n.tag_name().name() == "Fault")) {
        let said = named(fault, "faultstring").unwrap_or_else(|| "SOAP fault".into());
        let low = said.to_lowercase();
        let refused = matches!(status, 401 | 403) || low.contains("token") || low.contains("unauthori") || low.contains("not authori") || low.contains("access denied");
        return if refused { Checked::Refused(said) } else { Checked::Unknown(said) };
    }
    match status {
        200..=299 => {}
        401 | 403 => return Checked::Refused(status.to_string()),
        _ => return Checked::Unknown(format!("status {status}")),
    }
    let Some(doc) = doc else { return Checked::Unknown("the answer is not XML".into()) };
    let found = doc.descendants().find(|n| n.is_element() && n.tag_name().name() == "CameraDeviceStatus" && named(*n, "DeviceId").is_some_and(|id| id.eq_ignore_ascii_case(camera)));
    let Some(device) = found else { return Checked::Unknown("the camera is not in the answer".into()) };
    let flag = |name: &str, default: bool| named(device, name).map_or(default, |v| v.eq_ignore_ascii_case("true"));
    Checked::Device(Device { enabled: flag("Enabled", true), started: flag("Started", true), not_licensed: flag("ErrorNotLicensed", false), no_connection: flag("ErrorNoConnection", false) })
}

/// Whether a recording server's "no" to `connect` is about the token.
pub(crate) fn token_trouble(reason: &str) -> bool {
    let low = reason.to_lowercase();
    low.contains("token") || low.contains("expired") || low.contains("authenticat")
}

// ---------- the hub

/// How one try to show a camera ended.
enum End {
    /// Shown as it is, and looked at again after the wait.
    Problem(Kind, String, Duration),
    /// The connection is gone: connected again after the next step. With whether it had run well.
    Lost(String, bool),
    /// A new token was fetched: once more, at once.
    Again,
    /// Not to be shown as video: whoever watches moves to pictures.
    Fallback(String),
}

/// Why a socket ended when the service stops, for its line in the log.
pub(crate) const STOPPING: &str = "the service is stopping";
/// What the browser is told then: "going away", so that the page can tell it from a camera that ended.
pub(crate) const GOING_AWAY: (u16, &str) = (axum::extract::ws::close_code::AWAY, "The service is stopping");

/// The open sockets of one kind (live, recordings, PTZ, XVideo-Wall), and the word that the service is
/// stopping. A dropped task writes neither its entry in Activity nor its line in the log, and
/// stops no camera: so every socket hears the word and ends the way it always ends.
#[derive(Clone)]
pub(crate) struct Sockets(Arc<(watch::Sender<bool>, watch::Sender<usize>)>);

/// One open socket. Dropping it says that it is gone.
pub(crate) struct Door {
    sockets: Sockets,
    stopping: watch::Receiver<bool>,
}

impl Default for Sockets {
    fn default() -> Sockets {
        Sockets(Arc::new((watch::Sender::new(false), watch::Sender::new(0))))
    }
}

impl Sockets {
    pub(crate) fn enter(&self) -> Door {
        self.0 .1.send_modify(|n| *n += 1);
        Door { sockets: self.clone(), stopping: self.0 .0.subscribe() }
    }

    /// Tells every socket to end, waits until all are gone, `limit` at most, and writes the line
    /// about it. Answers how many are left. A socket that opens later ends at once. `harm`: what
    /// a socket that did not end can mean beyond itself, which makes its line an ERROR.
    pub(crate) async fn close_all(&self, kind: &str, limit: Duration, harm: Option<&str>) -> usize {
        self.0 .0.send_replace(true);
        let mut open = self.0 .1.subscribe();
        let before = *open.borrow();
        let _ = tokio::time::timeout(limit, open.wait_for(|n| *n == 0)).await;
        let left = *self.0 .1.borrow();
        match harm {
            _ if left == 0 => crate::info!("{kind} sockets ended for the stop open={before}"),
            Some(harm) => crate::error!("{kind} sockets did not all end in time, {harm} open={before} left={left} limit_s={}", limit.as_secs()),
            None => crate::warn!("{kind} sockets did not all end in time open={before} left={left} limit_s={}", limit.as_secs()),
        }
        left
    }
}

impl Door {
    /// Done when the service is stopping; never before.
    pub(crate) async fn stopping(&mut self) {
        if self.stopping.wait_for(|stopping| *stopping).await.is_err() {
            std::future::pending::<()>().await;
        }
    }
}

impl Drop for Door {
    fn drop(&mut self) {
        self.sockets.0 .1.send_modify(|n| *n = n.saturating_sub(1));
    }
}

/// The browser's end of a socket (live, recordings, PTZ, XVideo-Wall): how long it may take a message, and
/// what went to it, for the line at its end.
pub(crate) struct Browser {
    sink: futures::stream::SplitSink<WebSocket, Message>,
    within: Duration,
    pub sent: u64,
    pub bytes: u64,
}

impl Browser {
    pub(crate) fn new(sink: futures::stream::SplitSink<WebSocket, Message>, within: Duration) -> Browser {
        Browser { sink, within, sent: 0, bytes: 0 }
    }

    async fn put(&mut self, message: Message) -> bool {
        matches!(tokio::time::timeout(self.within, self.sink.send(message)).await, Ok(Ok(())))
    }

    /// Whether the browser took it; one that did not is gone or too slow.
    pub(crate) async fn send(&mut self, out: Out) -> bool {
        let (message, size) = match out {
            Out::Text(text) => {
                let text = crate::log::without_os_error(&text).into_owned();
                let size = text.len();
                (Message::Text(text.into()), size)
            }
            Out::Binary(data) => {
                let size = data.len();
                (Message::Binary(data), size)
            }
        };
        let went = self.put(message).await;
        if went {
            (self.sent, self.bytes) = (self.sent + 1, self.bytes + size as u64);
        }
        went
    }

    pub(crate) async fn say(&mut self, word: String) -> bool {
        self.send(Out::Text(word)).await
    }

    pub(crate) async fn ping(&mut self) -> bool {
        self.put(Message::Ping(Bytes::new())).await
    }

    /// Closes the socket, `with` a code and a reason where the page goes by them (`GOING_AWAY`).
    pub(crate) async fn close(&mut self, with: Option<(u16, &'static str)>) {
        let closing = async {
            if let Some((code, reason)) = with {
                let _ = self.sink.send(Message::Close(Some(axum::extract::ws::CloseFrame { code, reason: reason.into() }))).await;
            }
            let _ = self.sink.close().await;
        };
        let _ = tokio::time::timeout(Duration::from_secs(2), closing).await;
    }
}

/// An answer that is on its way, and a question that can be asked again and again.
pub(crate) type Asking<T> = std::pin::Pin<Box<dyn std::future::Future<Output = T> + Send>>;
pub(crate) type Ask<T> = Arc<dyn Fn() -> Asking<T> + Send + Sync>;

/// A question to Milestone that a socket asks now and then (whether its user still may). It is
/// asked beside the socket and never awaited in its loop: Milestone can take a minute to answer,
/// and pictures, pings and the stop of a moving camera do not wait for that. Until the answer
/// is there, the last one holds.
pub(crate) struct Recheck<T> {
    ask: Ask<T>,
    asked: Option<(Asking<T>, Instant)>,
    /// A question without an answer for this long is given up and asked anew.
    patience: Duration,
}

impl<T> Recheck<T> {
    pub(crate) fn new(ask: Ask<T>, patience: Duration) -> Recheck<T> {
        Recheck { ask, asked: None, patience }
    }

    /// Asks, unless an answer is still awaited.
    pub(crate) fn begin(&mut self) {
        if self.asked.as_ref().is_none_or(|(_, since)| since.elapsed() >= self.patience) {
            self.asked = Some(((self.ask)(), Instant::now()));
        }
    }

    /// The answer when it comes; never done while nothing is asked. Can be dropped while it
    /// waits without losing the question.
    pub(crate) async fn answer(&mut self) -> T {
        match self.asked.as_mut() {
            Some((asking, _)) => {
                let answer = asking.as_mut().await;
                self.asked = None;
                answer
            }
            None => std::future::pending().await,
        }
    }
}

/// Where one camera is recorded, and since when that is known. Each camera has a lock of its own:
/// two who ask for one ask Milestone once, and no camera waits for another.
type Known = Arc<tokio::sync::Mutex<Option<(Place, Instant)>>>;

/// All live streams, and what they need to reach a recording server.
pub struct Live {
    pub(crate) conn: Arc<Conn>,
    pub(crate) recorders: Arc<Recorders>,
    pub(crate) store: Arc<Store>,
    pub limits: Limits,
    pub(crate) pace: Pace,
    streams: Mutex<HashMap<Key, Arc<Stream>>>,
    /// By camera.
    places: Mutex<HashMap<String, Known>>,
    /// Cameras whose video no browser can play, with why and since when.
    pictures: Mutex<HashMap<String, (String, Instant)>>,
    /// Whose watching of which camera Activity already has, see `note_watching`.
    noted: Noted,
    sockets: Sockets,
    /// By camera: how far the time of its last key picture lay from the clock of the service, in
    /// ms, and when (ms since 1970). For the camera clock check; only of cameras watched live.
    clocks: Mutex<HashMap<String, (i64, i64)>>,
}

/// The most cameras whose clock is kept.
const CLOCKS_AT_MOST: usize = 20_000;

impl Live {
    /// Writes down how far the time of a picture of `camera` lies from the clock of the service.
    fn clock_seen(&self, camera: &str, picture_ms: u64) {
        let now = chrono::Utc::now().timestamp_millis();
        let Ok(picture) = i64::try_from(picture_ms) else { return };
        let camera = camera.to_lowercase();
        let mut clocks = self.clocks.lock().unwrap();
        if clocks.len() >= CLOCKS_AT_MOST && !clocks.contains_key(&camera) {
            return;
        }
        clocks.insert(camera, (picture.saturating_sub(now), now));
    }

    /// What `clock_seen` wrote, by camera id in small letters: (difference ms, when ms).
    pub fn clocks(&self) -> HashMap<String, (i64, i64)> {
        self.clocks.lock().unwrap().clone()
    }
}

/// One person watching one stream. Dropping it is leaving.
pub struct Viewer {
    live: Arc<Live>,
    who: String,
    pub stream: Arc<Stream>,
    /// What there was to show at the moment of joining.
    pub first: Vec<Item>,
    pub rx: broadcast::Receiver<Item>,
}

impl Drop for Viewer {
    fn drop(&mut self) {
        let _streams = self.live.streams.lock().unwrap();
        self.stream.viewers.send_modify(|n| *n = n.saturating_sub(1));
        let mut people = self.stream.people.lock().unwrap();
        if let Some(n) = people.get_mut(&self.who) {
            *n -= 1;
            if *n == 0 {
                people.remove(&self.who);
            }
        }
    }
}

/// Done when nobody has watched for `linger`.
async fn abandoned(viewers: &watch::Sender<usize>, linger: Duration) {
    let mut count = viewers.subscribe();
    loop {
        if count.wait_for(|n| *n == 0).await.is_err() {
            return;
        }
        tokio::select! {
            _ = tokio::time::sleep(linger) => return,
            _ = count.wait_for(|n| *n > 0) => {}
        }
    }
}

impl Live {
    pub fn new(conn: Arc<Conn>, recorders: Arc<Recorders>, store: Arc<Store>) -> Arc<Live> {
        let number = |key: &str, default: usize| store.setting(key).and_then(|v| v.trim().parse::<usize>().ok()).filter(|n| (1..=256).contains(n)).unwrap_or(default);
        let most = Limits::default();
        let limits = Limits { max_upstreams: number("liveMaxStreams", most.max_upstreams), max_viewers: number("liveMaxViewers", most.max_viewers), ..most };
        Live::with(conn, recorders, store, limits, Pace::default())
    }

    pub(crate) fn with(conn: Arc<Conn>, recorders: Arc<Recorders>, store: Arc<Store>, limits: Limits, pace: Pace) -> Arc<Live> {
        Arc::new(Live { conn, recorders, store, limits, pace, streams: Mutex::new(HashMap::new()), places: Mutex::new(HashMap::new()), pictures: Mutex::new(HashMap::new()), noted: Mutex::new(HashMap::new()), sockets: Sockets::default(), clocks: Mutex::new(HashMap::new()) })
    }

    /// How many streams are open and how many viewers they have together, with the limits.
    pub fn figures(&self) -> Value {
        let streams = self.streams.lock().unwrap();
        serde_json::json!({ "streams": streams.len(), "viewers": streams.values().map(|s| *s.viewers.borrow()).sum::<usize>(), "streamsAtMost": self.limits.max_upstreams, "viewersPerStreamAtMost": self.limits.max_viewers })
    }

    /// For the stop of the service: every live socket ends as it does when its browser leaves
    /// (its line in the log, its entry in Activity), within `limit`. Answers how many are left.
    pub async fn close_all(&self, limit: Duration) -> usize {
        self.sockets.close_all("live", limit, None).await
    }

    /// Starts watching a stream, opening it when nobody does yet. The error is the sentence for
    /// whoever cannot be let in.
    /// The limit of a camera counts people: one person with the camera in several windows or
    /// cells is one (a page shows a camera through one connection anyway), up to `OWN` connections.
    pub fn join(self: &Arc<Self>, key: &Key, who: &str) -> Result<Viewer, String> {
        const OWN: usize = 16;
        let mut streams = self.streams.lock().unwrap();
        let full = |stream: &Stream| { let people = stream.people.lock().unwrap(); match people.get(who) { Some(n) => *n >= OWN, None => people.len() >= self.limits.max_viewers } };
        let stream = match streams.get(key) {
            Some(stream) if full(stream) => return Err(format!("At most {} people can watch the same camera at once, and that many do. Try again when one of them has closed it.", self.limits.max_viewers)),
            Some(stream) => stream.clone(),
            None if streams.len() >= self.limits.max_upstreams => return Err(format!("At most {} camera streams can be open at once, and that many are. Close one of them to see this one.", self.limits.max_upstreams)),
            None => {
                let stream = Arc::new(Stream::new(key.clone(), &self.limits));
                streams.insert(key.clone(), stream.clone());
                // For everybody who watches this camera, not for the request of the first: no id.
                tokio::spawn(self.clone().run(stream.clone()));
                stream
            }
        };
        stream.viewers.send_modify(|n| *n += 1);
        *stream.people.lock().unwrap().entry(who.to_string()).or_insert(0) += 1;
        drop(streams);
        let (first, rx) = stream.subscribe();
        Ok(Viewer { live: self.clone(), who: who.to_string(), stream, first, rx })
    }

    /// Why this camera is served as pictures only, when it is.
    fn pictures_only(&self, camera: &str) -> Option<String> {
        let mut pictures = self.pictures.lock().unwrap();
        pictures.retain(|_, (_, since)| since.elapsed() < PICTURES_FOR);
        pictures.get(camera).map(|(why, _)| why.clone())
    }

    /// The name of a camera for the activity log; its id when Milestone does not say.
    pub(crate) async fn name(&self, camera: &str) -> String {
        self.place(camera).await.map_or_else(|_| camera.to_string(), |place| place.name)
    }

    pub(crate) async fn place(&self, camera: &str) -> Result<Place, Problem> {
        let slot = {
            let mut places = self.places.lock().unwrap();
            // Those that are asked for right now stay, the others as long as what they hold counts.
            places.retain(|_, slot| Arc::strong_count(slot) > 1 || slot.try_lock().is_ok_and(|known| known.as_ref().is_some_and(|(_, at)| at.elapsed() < PLACE_FOR)));
            places.entry(camera.to_string()).or_default().clone()
        };
        let late = || (Kind::Unavailable, "Milestone did not say in time where this camera is recorded.".to_string());
        let until = tokio::time::Instant::now() + self.pace.place;
        let mut known = tokio::time::timeout_at(until, slot.lock_owned()).await.map_err(|_| late())?;
        if let Some((place, _)) = known.as_ref().filter(|(_, at)| at.elapsed() < PLACE_FOR) {
            return Ok(place.clone());
        }
        let ms = self.conn.need().map_err(|e| (Kind::Unavailable, e.message))?;
        // Asked to its end on a task of its own: a request given up half way could be the one the
        // breaker waits for, and nobody's requests would go out until it stops waiting.
        let (conn, camera) = (self.conn.clone(), camera.to_string());
        let asking = crate::log::spawn(async move {
            let place = locate(&ms, &conn, &camera).await?;
            *known = Some((place.clone(), Instant::now()));
            Ok(place)
        });
        tokio::time::timeout_at(until, asking).await.ok().and_then(Result::ok).unwrap_or_else(|| Err(late()))
    }

    /// After a recording server could not be reached: where the camera is recorded is asked anew.
    pub(crate) fn forget(&self, camera: &str) {
        self.places.lock().unwrap().remove(camera);
    }

    /// Asks the recording server how one camera is. Three seconds at most.
    async fn device(&self, r: &Recorder, addresses: &[SocketAddr], stand_in: bool, camera: &str, token: &str) -> Checked {
        let trust = self.recorders.trust();
        let client = if stand_in { self.recorders.http_pinned(trust, &r.host.to_lowercase(), addresses) } else { self.recorders.http(trust) };
        let client = match client {
            Ok(client) => client,
            Err(e) => return Checked::Unknown(e),
        };
        let started = Instant::now();
        let request = client.post(format!("{}{STATUS_PATH}", r.uri)).header("Content-Type", "text/xml; charset=utf-8").header("SOAPAction", format!("\"{STATUS_NS}/GetCurrentDeviceStatus\"")).body(device_envelope(token, camera));
        let answer = async {
            let resp = request.send().await?;
            let status = resp.status().as_u16();
            Ok::<_, reqwest::Error>((status, resp.text().await?))
        };
        match answer.await {
            Ok((status, body)) => {
                let checked = read_device(camera, status, &body);
                crate::debug!("GetCurrentDeviceStatus camera={camera} {} ms={} {}", crate::log::kv("recorder", &r.name), started.elapsed().as_millis(), match &checked {
                    Checked::Device(d) => format!("enabled={} started={} not_licensed={} no_connection={}", d.enabled, d.started, d.not_licensed, d.no_connection),
                    Checked::Refused(said) | Checked::Unknown(said) | Checked::Unreachable(said) => crate::log::kv("said", &said.replace(token, "<token>")),
                });
                checked
            }
            Err(e) => {
                let mut why = e.to_string();
                let mut source = std::error::Error::source(&e);
                while let Some(inner) = source {
                    why = inner.to_string();
                    source = inner.source();
                }
                Checked::Unreachable(recorders::unreachable(&r.name, &r.uri, e.is_timeout(), &why))
            }
        }
    }

    /// The life of one stream: tries, waits and tries again for as long as someone watches.
    async fn run(self: Arc<Self>, stream: Arc<Stream>) {
        let key = &stream.key;
        crate::info!("live stream opening camera={} mode={:?} size={:?}", key.camera, key.mode, key.size);
        loop {
            tokio::select! {
                _ = abandoned(&stream.viewers, self.pace.linger) => {}
                _ = self.upstream(&stream) => {}
            }
            let mut streams = self.streams.lock().unwrap();
            if *stream.viewers.borrow() == 0 {
                streams.remove(key);
                break;
            }
        }
        crate::info!("live stream closed camera={} mode={:?} size={:?} reason=\"nobody watches it any more\"", key.camera, key.mode, key.size);
    }

    /// Never done by itself: it ends by being dropped.
    async fn upstream(&self, stream: &Stream) {
        let camera = &stream.key.camera;
        let mut feed = Feed::default();
        let mut failures = 0u32;
        // One token is fetched out of turn per trouble, not one per try.
        let mut forced = false;
        let mut said: Option<String> = None;
        loop {
            feed.reset();
            match self.attempt(stream, &mut feed, &mut forced).await {
                End::Again => {}
                End::Problem(kind, text, wait) => {
                    // Looked at again every few seconds: written to the log when it changes, not every time.
                    if said.as_deref() != Some(text.as_str()) {
                        crate::warn!("live stream has a problem camera={camera} state={} again_every_s={} {}", kind.word(), wait.as_secs(), crate::log::kv("said", &text));
                        said = Some(text.clone());
                    }
                    stream.state(kind, text, Some(wait));
                    tokio::time::sleep(wait).await;
                }
                End::Lost(text, healthy) => {
                    said = None;
                    failures = if healthy { 1 } else { failures + 1 };
                    let wait = back_off(&self.pace.steps, failures);
                    crate::warn!("live stream lost camera={camera} again_in_s={} failures={failures} {}", wait.as_secs(), crate::log::kv("said", &text));
                    stream.state(Kind::Connecting, format!("{}. Connecting again…", text.trim_end_matches('.')), Some(wait));
                    tokio::time::sleep(wait).await;
                }
                End::Fallback(why) => {
                    crate::warn!("live stream shows single pictures camera={camera} {}", crate::log::kv("said", &why));
                    self.pictures.lock().unwrap().insert(camera.clone(), (why.clone(), Instant::now()));
                    stream.fallback(&why);
                    std::future::pending::<()>().await;
                }
            }
        }
    }

    /// One try: where the camera is, how it is, the connection, and the pictures until they end.
    async fn attempt(&self, stream: &Stream, feed: &mut Feed, forced: &mut bool) -> End {
        let (camera, pace) = (&stream.key.camera, &self.pace);
        let again = |kind: Kind, text: String| End::Problem(kind, text, pace.recheck);
        let place = match self.place(camera).await {
            Ok(place) => place,
            Err((kind, text)) => return again(kind, text),
        };
        let r = &place.recorder;
        // Holding on to the news keeps the token renewed for as long as the connection is open.
        let mut news = self.recorders.token.subscribe();
        let mut token = match self.recorders.token.get().await {
            Ok(token) => token,
            Err(e) => return again(Kind::Unavailable, e.message),
        };
        news.borrow_and_update();
        let (addresses, via) = match self.recorders.addresses(r).await {
            Ok(found) => found,
            Err(text) => {
                self.recorders.note_failed(&r.id, &text);
                self.forget(camera);
                return again(Kind::Unavailable, text);
            }
        };

        // A camera that is disabled, unlicensed or not connected is not asked for video at all:
        // the recording server would only close the socket.
        let mut checked = self.device(r, &addresses, via.is_some(), camera, &token).await;
        if matches!(checked, Checked::Refused(_)) {
            if let Ok(fresh) = self.recorders.token.refused(&token).await {
                if fresh != token {
                    token = fresh;
                    checked = self.device(r, &addresses, via.is_some(), camera, &token).await;
                }
            }
        }
        match checked {
            Checked::Device(device) => {
                if let Some((kind, text)) = device.problem() {
                    return again(kind, text);
                }
            }
            Checked::Unreachable(text) => {
                self.recorders.note_failed(&r.id, &text);
                self.forget(camera);
                return again(Kind::Unavailable, text);
            }
            // Not an answer about the camera: the video connection will tell.
            Checked::Refused(_) | Checked::Unknown(_) => {}
        }

        // What was said about the camera stays until there is something new to say: a picture, or
        // why there is none. Only trouble with the connection is replaced by "connecting".
        if matches!(stream.kind(), Kind::Unavailable | Kind::Error) {
            stream.state(Kind::Connecting, CONNECTING, None);
        }
        let seconds = pace.dial.as_secs().max(1);
        let io = match imageserver::dial(&addresses, &r.host, r.tls, self.recorders.trust(), pace.dial).await {
            Ok(io) => io,
            Err(e) => {
                let text = if e.timed_out { format!("{} did not answer at {} within {seconds} seconds. OpenXClient needs a direct network path to the recording server on this port.", r.name, r.uri) } else { recorders::unreachable(&r.name, &r.uri, false, &e.why) };
                self.recorders.note_failed(&r.id, &text);
                self.forget(camera);
                return again(Kind::Unavailable, text);
            }
        };
        let mut client = Client::new(io, camera, stream.key.picture());
        match tokio::time::timeout(pace.dial, client.connect(&token)).await {
            Ok(Ok(Ok(()))) => {}
            Ok(Ok(Err(reason))) => {
                if token_trouble(&reason) && !*forced {
                    *forced = true;
                    if self.recorders.token.refused(&token).await.is_ok_and(|fresh| fresh != token) {
                        return End::Again;
                    }
                }
                return again(Kind::Error, format!("{} refused the camera: {}.", r.name, reason.replace(&token, "<token>").trim_end_matches('.')));
            }
            Ok(Err(why)) => return again(Kind::Unavailable, format!("{} did not answer the request for video. {why}", r.name)),
            Err(_) => return again(Kind::Unavailable, format!("{} did not answer the request for video within {seconds} seconds.", r.name)),
        }
        self.recorders.note_ok(&r.id);
        if let Err(why) = client.live(stream.key.hint()).await {
            return End::Lost(why, false);
        }

        let mut heard = false; // anything at all since `live`
        let mut lost = false; // the recording server says the camera is gone
        let mut running: Option<tokio::time::Instant> = None; // since the first key frame
        let mut last_packet = tokio::time::Instant::now();
        let mut last_picture = last_packet;
        loop {
            let healthy = running.is_some_and(|since| since.elapsed() >= pace.healthy);
            let quiet = if lost { last_packet + pace.watchdog } else { (last_packet + pace.watchdog).min(last_picture + pace.no_video) };
            tokio::select! {
                event = client.next() => match event {
                    // What the recording server does for a camera it has no picture of.
                    Event::Closed(_) if !heard => return again(Kind::Offline, "This camera is not available: the recording server closed the video connection without sending a picture.".into()),
                    Event::Closed(why) => return End::Lost(why, healthy),
                    Event::Mask(mask) => {
                        if imageserver::masked(&mask) {
                            return End::Problem(Kind::Masked, "This camera has a privacy mask. OpenXClient does not show masked cameras.".into(), pace.masked);
                        }
                    }
                    Event::Status(status) => {
                        (heard, last_packet) = (true, tokio::time::Instant::now());
                        stream.status(status.recording, status.motion);
                        if status.connection_lost && !lost {
                            // The socket stays: the pictures come back on it by themselves.
                            feed.reset();
                            stream.state(Kind::Offline, "The recording server has lost the connection to this camera.", None);
                        }
                        if lost && !status.connection_lost {
                            last_picture = last_packet;
                        }
                        lost = status.connection_lost;
                    }
                    Event::Reply { connected: Some(false), reason, .. } => {
                        let _ = self.recorders.token.refused(&token).await;
                        return End::Lost(format!("{} did not take the renewed token: {}.", r.name, reason.replace(&token, "<token>").trim_end_matches('.')), healthy);
                    }
                    Event::Reply { .. } | Event::Skipped(_) => last_packet = tokio::time::Instant::now(),
                    picture => {
                        if let Event::Frame { key: true, timestamp_ms, .. } | Event::Jpeg { timestamp_ms, .. } = &picture {
                            self.clock_seen(camera, *timestamp_ms);
                        }
                        heard = true;
                        last_packet = tokio::time::Instant::now();
                        last_picture = last_packet;
                        if let Some(why) = feed.take(stream, picture) {
                            return End::Fallback(why);
                        }
                        if running.is_none() && stream.kind() == Kind::Live {
                            running = Some(last_packet);
                            *forced = false;
                        }
                    }
                },
                _ = tokio::time::sleep_until(quiet) => {
                    return End::Lost(if heard { format!("{} stopped sending video.", r.name) } else { format!("{} sends no video for this camera.", r.name) }, healthy);
                }
                changed = news.changed() => {
                    if changed.is_err() {
                        return End::Lost("The service is no longer signed in at the recording servers.".into(), healthy);
                    }
                    let fresh = news.borrow_and_update().clone();
                    if let Some(fresh) = fresh.filter(|fresh| *fresh != token) {
                        token = fresh;
                        if let Err(why) = client.update_token(&token).await {
                            return End::Lost(why, healthy);
                        }
                        crate::debug!("live stream got the renewed token camera={camera} {}", crate::log::kv("recorder", &r.name));
                    }
                }
            }
        }
    }
}

// ---------- the WebSocket

/// `GET /api/live/{cameraId}?size=tile|full`, for a signed-in user: the WebSocket with the live
/// video of one camera. Browsers let any page open a WebSocket to any server and send the cookies
/// along, so a page of another site is told apart here as for a request that changes something
/// (`same_origin` in api.rs). `secure`: the service serves HTTPS.
/// `allowed`: asked now and then while the socket is open, whether who watches still may (see `Allowed`).
#[allow(clippy::too_many_arguments)] // what the route knows and the socket needs
pub fn upgrade(live: Arc<Live>, who: String, camera: &str, size: Option<&str>, headers: &HeaderMap, secure: bool, allowed: Allowed, ws: WebSocketUpgrade) -> Response {
    let fail = |status: StatusCode, sentence: &str| (status, Json(json!({ "error": sentence }))).into_response();
    if !crate::api::same_origin(headers, None, secure) {
        return fail(StatusCode::FORBIDDEN, "This request did not come from the page of this service");
    }
    let Ok(camera) = uuid::Uuid::parse_str(camera.trim()) else { return fail(StatusCode::BAD_REQUEST, "This is not the id of a camera") };
    let size = match size {
        None | Some("full") => Size::Full,
        Some("tile") => Size::Tile,
        Some(_) => return fail(StatusCode::BAD_REQUEST, "The size is 'tile' or 'full'"),
    };
    // The browser only ever sends a few words.
    // The socket lives on after the request: what it logs carries the id of the request that opened it.
    let rid = crate::log::rid();
    ws.max_message_size(4096).max_frame_size(4096).on_upgrade(move |socket| crate::log::with(rid, serve(live, socket, who, camera.to_string(), size, allowed)))
}

/// Whether who watches is still signed in and may still watch this camera: the video comes with
/// the login of the service, so the session and the user's own permission are asked again with
/// every ping to the browser.
pub type Allowed = Ask<bool>;

const NO_LONGER: &str = "The live view has ended: you are signed out, or Milestone no longer allows you to watch this camera.";

/// What a message of the browser asks for, when it asks for a mode.
fn wanted(text: &str) -> Option<Mode> {
    let message: Value = serde_json::from_str(text).ok()?;
    if message["type"] != "mode" {
        return None;
    }
    match message["want"].as_str()? {
        "jpeg" => Some(Mode::Jpeg),
        "video" => Some(Mode::Video),
        _ => None,
    }
}

/// How long someone watched, in words.
pub(crate) fn watched(time: Duration) -> String {
    let seconds = time.as_secs();
    match (seconds / 3600, seconds / 60 % 60, seconds % 60) {
        (0, 0, s) => format!("{s} s"),
        (0, m, s) => format!("{m} min {s} s"),
        (h, m, _) => format!("{h} h {m} min"),
    }
}

async fn recv(viewer: &mut Option<Viewer>) -> Result<Item, RecvError> {
    match viewer {
        Some(viewer) => viewer.rx.recv().await,
        None => std::future::pending().await,
    }
}

/// How long one user's watching of one camera is one entry in Activity. Every page with pictures
/// opens a view per camera and closes it when it is left: an entry for each start and each end
/// buried everything else. So a start is written down once in this time, and an end only of a
/// viewing that lasted longer than it.
pub(crate) const WATCH_NOTED: Duration = Duration::from_secs(600);
/// Who watched what (small letters), and when that was last written down.
pub(crate) type Noted = Mutex<HashMap<(String, String), Instant>>;

/// Whether this start of a viewing is to be written into Activity: the first of `who` on `camera`
/// in ten minutes.
pub(crate) fn note_watching(noted: &Noted, who: &str, camera: &str, now: Instant) -> bool {
    let mut noted = noted.lock().unwrap_or_else(|e| e.into_inner());
    noted.retain(|_, at| now.saturating_duration_since(*at) < WATCH_NOTED);
    let key = (who.to_lowercase(), camera.to_lowercase());
    if noted.contains_key(&key) {
        return false;
    }
    noted.insert(key, now);
    true
}

async fn serve(live: Arc<Live>, socket: WebSocket, who: String, camera: String, size: Size, allowed: Allowed) {
    let (sink, mut source) = socket.split();
    let pace = live.pace.clone();
    let mut page = Browser::new(sink, pace.send);
    let began = Instant::now();
    let mut door = live.sockets.enter();
    crate::info!("live socket open camera={camera} size={} {}", if size == Size::Tile { "tile" } else { "full" }, crate::log::kv("user", &who));
    // Why the socket ended, for the line at its end.
    let mut reason = "";
    // The name is asked for on the side, so that the picture does not wait for the activity log.
    let naming = {
        let (live, who, camera) = (live.clone(), who.clone(), camera.clone());
        crate::log::spawn(async move {
            let name = live.name(&camera).await;
            if note_watching(&live.noted, &who, &camera, Instant::now()) {
                live.store.audit(&who, "Live view started", &name, true);
            }
            name
        })
    };

    let mut want = Mode::Video;
    // The camera's video cannot be shown, whatever the browser can play.
    let mut pictures = false;
    let mut told = false;
    let mut viewer: Option<Viewer> = None;
    let mut relay = Relay::default();
    let mut retry_at: Option<tokio::time::Instant> = None;
    let mut lags: VecDeque<Instant> = VecDeque::new();
    let mut heard = Instant::now();
    let mut ping = tokio::time::interval_at(tokio::time::Instant::now() + pace.ping, pace.ping);
    let mut check = Recheck::new(allowed, pace.ping * 3);

    macro_rules! say {
        ($kind:expr, $text:expr, $retry:expr) => {
            page.say(State::new($kind, $text, $retry).json()).await
        };
    }

    let mut open = say!(Kind::Connecting, CONNECTING, None);
    'serve: while open {
        if viewer.is_none() && retry_at.is_none() {
            let only = live.pictures_only(&camera);
            let mode = if only.is_some() || pictures { Mode::Jpeg } else { want };
            if let (Some(why), false) = (&only, told) {
                told = true;
                if !say!(Kind::Connecting, why.as_str(), None) {
                    break;
                }
            }
            match live.join(&Key { camera: camera.clone(), mode, size }, &who) {
                Ok(mut joined) => {
                    relay = Relay::default();
                    let mut moved = false;
                    for item in std::mem::take(&mut joined.first) {
                        if let Item::Fallback(why) = &item {
                            (moved, pictures, told) = (true, true, true);
                            if !say!(Kind::Connecting, why.as_str(), None) {
                                break 'serve;
                            }
                            break;
                        }
                        if let Some(out) = relay.pass(&item) {
                            if !page.send(out).await {
                                break 'serve;
                            }
                        }
                    }
                    if !moved {
                        viewer = Some(joined);
                    }
                }
                Err(sentence) => {
                    if !say!(Kind::Limit, sentence, Some(pace.recheck)) {
                        break;
                    }
                    retry_at = Some(tokio::time::Instant::now() + pace.recheck);
                }
            }
            continue;
        }
        tokio::select! {
            item = recv(&mut viewer) => match item {
                Ok(Item::Fallback(why)) => {
                    (viewer, pictures, told) = (None, true, true);
                    open = say!(Kind::Connecting, why, None);
                }
                Ok(item) => {
                    if let Some(out) = relay.pass(&item) {
                        open = page.send(out).await;
                    }
                }
                Err(RecvError::Lagged(_)) => {
                    // This browser takes the pictures slower than they come: it is skipped ahead
                    // to the next key frame, and let go when that keeps happening.
                    let now = Instant::now();
                    lags.retain(|at| now.duration_since(*at) < SLOW_WINDOW);
                    lags.push_back(now);
                    if lags.len() >= SLOW_LAGS {
                        say!(Kind::Error, TOO_SLOW, None);
                        reason = "the browser takes the pictures too slowly";
                        break;
                    }
                    relay.lagged();
                    for item in viewer.as_ref().map(|v| v.stream.now()).unwrap_or_default() {
                        if let Some(out) = relay.pass(&item) {
                            if !page.send(out).await {
                                break 'serve;
                            }
                        }
                    }
                }
                Err(RecvError::Closed) => viewer = None,
            },
            _ = async { match retry_at { Some(at) => tokio::time::sleep_until(at).await, None => std::future::pending().await } } => retry_at = None,
            message = source.next() => match message {
                Some(Ok(Message::Text(text))) => {
                    heard = Instant::now();
                    if let Some(mode) = wanted(text.as_str()) {
                        // Asking for video again is also asking to try a camera's video again.
                        let only = live.pictures_only(&camera).is_some();
                        let before = if only || pictures { Mode::Jpeg } else { want };
                        (want, pictures) = (mode, false);
                        let after = if only { Mode::Jpeg } else { want };
                        if after != before {
                            (viewer, retry_at) = (None, None);
                            open = say!(Kind::Connecting, if after == Mode::Jpeg { PICTURES_ASKED } else { CONNECTING }, None);
                        }
                    }
                }
                Some(Ok(Message::Close(_))) => {
                    reason = "closed by the browser";
                    break;
                }
                Some(Err(_)) | None => {
                    reason = "the connection ended";
                    break;
                }
                Some(Ok(_)) => heard = Instant::now(),
            },
            _ = ping.tick() => {
                if heard.elapsed() > pace.ping * 3 {
                    reason = "the browser no longer answers";
                    break;
                }
                check.begin();
                open = page.ping().await;
            }
            still = check.answer() => {
                if !still {
                    say!(Kind::Error, NO_LONGER, None);
                    reason = "signed out or no longer allowed";
                    break;
                }
            }
            _ = door.stopping() => {
                reason = STOPPING;
                break;
            }
        }
    }
    drop(viewer);
    page.close((reason == STOPPING).then_some(GOING_AWAY)).await;
    let name = naming.await.unwrap_or_else(|_| camera.clone());
    crate::info!("live socket closed camera={camera} {} s={} sent={} bytes={} {}", crate::log::kv("user", &who), began.elapsed().as_secs(), page.sent, page.bytes, crate::log::kv("reason", if reason.is_empty() { "sending to the browser failed" } else { reason }));
    if began.elapsed() >= WATCH_NOTED {
        live.store.audit(&who, "Live view ended", &format!("{name}: watched for {}", watched(began.elapsed())), true);
    }
    drop(door);
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::h26x::samples::{annex_b, h264_delta, h264_key, h264_pps, h264_sps, h265_pps, h265_sps, h265_vps};
    use crate::imageserver::samples::{group, jpeg, reply, response, status, video, REAL_TIME};
    use crate::models::ConnectionSettings;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpStream;

    pub(crate) const CAMERA: &str = "638bc8f1-cf28-4329-b8e6-5bba37bdb48f";
    const HARDWARE: &str = "0d7c3a52-4b1e-4c57-9a35-2f6f3c1f7a10";
    const RECORDER: &str = "5f1c7a0e-93b4-4f0e-8a51-6f0a2b9d4c33";
    /// A camera on a recording server nobody listens at.
    pub(crate) const FAR_CAMERA: &str = "a3d1e0c4-7b62-4d0f-9e18-51c2f7a96b02";
    const FAR_HARDWARE: &str = "c9b8a7d6-e5f4-4321-8a9b-0c1d2e3f4a5b";
    const FAR_RECORDER: &str = "e1f2a3b4-c5d6-4e7f-8091-a2b3c4d5e6f7";

    fn key_of(camera: &str, mode: Mode, size: Size) -> Key {
        Key { camera: camera.into(), mode, size }
    }

    /// An item in a word, to compare what came in which order.
    fn word(item: &Item) -> String {
        match item {
            Item::State(state) => format!("state:{}", state.kind.word()),
            Item::Config(config) => format!("config:{}", config.kind),
            Item::Status { .. } => "status".into(),
            Item::Frame(frame) => (if frame.key { "key" } else { "delta" }).into(),
            Item::Fallback(_) => "fallback".into(),
        }
    }

    fn words(items: &[Item]) -> Vec<String> {
        items.iter().map(word).collect()
    }

    /// The time in the 16 bytes before a picture.
    fn time_of(frame: &Frame) -> u64 {
        u64::from_be_bytes(frame.wire[8..16].try_into().unwrap())
    }

    // ---------- the parts by themselves (all samples constructed)

    #[test]
    fn a_picture_goes_to_the_browser_behind_sixteen_bytes() {
        let bytes = wire(VIDEO, true, 0x01020304, REAL_TIME, &[&[0xAA, 0xBB], &[], &[0xCC]]);
        assert_eq!(bytes[..], [1, 1, 0, 0, 1, 2, 3, 4, 0x00, 0x00, 0x01, 0xA2, 0x5E, 0xEA, 0x5C, 0xCF, 0xAA, 0xBB, 0xCC]);
        let bytes = wire(JPEG, false, 7, 1, &[]);
        assert_eq!(bytes[..], [2, 0, 0, 0, 0, 0, 0, 7, 0, 0, 0, 0, 0, 0, 0, 1]);
    }

    #[test]
    fn the_waits_before_connecting_again_are_1_2_5_10_15_seconds() {
        let steps = Pace::default().steps;
        assert_eq!([0, 1, 2, 3, 4, 5, 6, 99].map(|n| back_off(&steps, n).as_secs()), [1, 1, 2, 5, 10, 15, 15, 15]);
        let pace = Pace::default();
        assert_eq!((pace.linger.as_secs(), pace.recheck.as_secs(), pace.dial.as_secs(), pace.watchdog.as_secs(), pace.healthy.as_secs(), pace.ping.as_secs()), (5, 15, 5, 10, 30, 20));
        let limits = Limits::default();
        assert_eq!((limits.max_upstreams, limits.max_viewers, limits.gop_bytes, limits.gop_frames), (64, 8, 8 * 1024 * 1024, 300));
    }

    #[test]
    fn the_messages_are_written_as_the_page_expects_them() {
        let connecting: Value = serde_json::from_str(&State::new(Kind::Connecting, CONNECTING, None).json()).unwrap();
        assert_eq!(connecting, json!({ "type": "state", "state": "connecting", "text": "Connecting to the camera…", "retryIn": null }));
        let offline: Value = serde_json::from_str(&State::new(Kind::Offline, "Gone.", Some(Duration::from_millis(14_200))).json()).unwrap();
        assert_eq!(offline, json!({ "type": "state", "state": "offline", "text": "Gone.", "retryIn": 15 }));
        let all = [Kind::Connecting, Kind::Live, Kind::Offline, Kind::Unlicensed, Kind::Disabled, Kind::Unavailable, Kind::Masked, Kind::Limit, Kind::Error];
        assert_eq!(all.map(Kind::word), ["connecting", "live", "offline", "unlicensed", "disabled", "unavailable", "masked", "limit", "error"]);
        let config = Config { codec: "avc1.640028".into(), kind: "h264", width: 1920, height: 1080, description: Some("AWQAKA==".into()), generation: 3 };
        assert_eq!(serde_json::from_str::<Value>(&config.json()).unwrap(), json!({ "type": "config", "codec": "avc1.640028", "kind": "h264", "width": 1920, "height": 1080, "description": "AWQAKA==", "generation": 3 }));
        let pictures = Config { codec: "jpeg".into(), kind: "jpeg", width: 640, height: 360, description: None, generation: 4 };
        assert_eq!(serde_json::from_str::<Value>(&pictures.json()).unwrap()["description"], Value::Null);
        let Some(Out::Text(status)) = Relay::default().pass(&Item::Status { recording: true, motion: false }) else { panic!("no text") };
        assert_eq!(serde_json::from_str::<Value>(&status).unwrap(), json!({ "type": "status", "recording": true, "motion": false }));
    }

    #[test]
    fn what_the_browser_says_is_read_and_anything_else_ignored() {
        assert_eq!(wanted("{\"type\":\"mode\",\"want\":\"jpeg\"}"), Some(Mode::Jpeg));
        assert_eq!(wanted(" { \"want\" : \"video\", \"type\" : \"mode\", \"more\": 1 } "), Some(Mode::Video));
        for other in ["", "jpeg", "{}", "[]", "{\"type\":\"mode\"}", "{\"type\":\"mode\",\"want\":\"mpeg\"}", "{\"type\":\"mode\",\"want\":7}", "{\"type\":\"other\",\"want\":\"jpeg\"}", "{\"type\":"] {
            assert_eq!(wanted(other), None, "{other}");
        }
        assert_eq!([0, 59, 60, 3599, 3600, 7325].map(|s| watched(Duration::from_secs(s))), ["0 s", "59 s", "1 min 0 s", "59 min 59 s", "1 h 0 min", "2 h 2 min"]);
    }

    #[test]
    fn watching_is_written_down_once_in_ten_minutes_per_user_and_camera() {
        let (t0, noted) = (Instant::now(), Noted::default());
        assert!(note_watching(&noted, "Anna", "cam-1", t0));
        assert!(!note_watching(&noted, "anna", "CAM-1", t0 + Duration::from_secs(5)), "the page was opened again");
        assert!(note_watching(&noted, "anna", "cam-2", t0) && note_watching(&noted, "ben", "cam-1", t0), "another camera, another user");
        assert!(!note_watching(&noted, "anna", "cam-1", t0 + WATCH_NOTED - Duration::from_secs(1)));
        assert!(note_watching(&noted, "anna", "cam-1", t0 + WATCH_NOTED));
    }

    #[test]
    fn the_size_of_a_jpeg_is_read_from_its_frame_header() {
        assert_eq!(jpeg_size(&jpeg(640, 360, 10)), Some((640, 360)));
        assert_eq!(jpeg_size(&jpeg(1280, 720, 0)), Some((1280, 720)));
        assert_eq!(jpeg_size(&[0xFF, 0xD8]), None);
        assert_eq!(jpeg_size(&[0xFF, 0xD8, 0xFF, 0xE0, 0xFF, 0xFF, 1, 2, 3, 4, 5, 6]), None);
        assert_eq!(jpeg_size(&[0xFF, 0xD8, 0x00, 0x00, 0, 0, 0, 0, 0, 0, 0, 0]), None);
    }

    /// Constructed after the data contract of the recorder status service (CameraDeviceStatus)
    /// and after how ASMX writes SOAP 1.1. Not captured from a server.
    fn device_reply(camera: &str, enabled: bool, not_licensed: bool, no_connection: bool) -> String {
        let other = "11111111-2222-4333-8444-555555555555";
        format!("<?xml version=\"1.0\" encoding=\"utf-8\"?><soap:Envelope xmlns:soap=\"http://schemas.xmlsoap.org/soap/envelope/\" xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\"><soap:Body><GetCurrentDeviceStatusResponse xmlns=\"http://videoos.net/2/XProtectCSRecorderStatus2\"><GetCurrentDeviceStatusResult><StatusTime>2026-12-10T09:15:02.123Z</StatusTime><CameraDeviceStatusArray><CameraDeviceStatus><DeviceId>{other}</DeviceId><Enabled>true</Enabled><Started>true</Started><Error>false</Error><ErrorNotLicensed>false</ErrorNotLicensed><ErrorNoConnection>false</ErrorNoConnection><Recording>false</Recording><Motion>false</Motion></CameraDeviceStatus><CameraDeviceStatus><DeviceId>{}</DeviceId><Enabled>{enabled}</Enabled><Started>{}</Started><Error>{}</Error><ErrorNotLicensed>{not_licensed}</ErrorNotLicensed><ErrorNoConnection>{no_connection}</ErrorNoConnection><Recording>true</Recording><Motion>false</Motion></CameraDeviceStatus></CameraDeviceStatusArray></GetCurrentDeviceStatusResult></GetCurrentDeviceStatusResponse></soap:Body></soap:Envelope>", camera.to_uppercase(), !no_connection, not_licensed || no_connection)
    }

    #[test]
    fn the_recording_server_says_how_a_camera_is() {
        let fine = Device { enabled: true, started: true, not_licensed: false, no_connection: false };
        assert_eq!(read_device(CAMERA, 200, &device_reply(CAMERA, true, false, false)), Checked::Device(fine));
        assert_eq!(fine.problem(), None);
        let Checked::Device(gone) = read_device(CAMERA, 200, &device_reply(CAMERA, true, false, true)) else { panic!("no device") };
        assert_eq!(gone, Device { started: false, no_connection: true, ..fine });
        assert_eq!(gone.problem(), Some((Kind::Offline, "The recording server has no connection to this camera.".into())));
        let Checked::Device(unlicensed) = read_device(CAMERA, 200, &device_reply(CAMERA, true, true, false)) else { panic!("no device") };
        assert_eq!(unlicensed.problem(), Some((Kind::Unlicensed, "This camera has no license in Milestone.".into())));
        // Disabled comes first: a disabled camera is neither licensed nor connected.
        let Checked::Device(disabled) = read_device(CAMERA, 200, &device_reply(CAMERA, false, true, true)) else { panic!("no device") };
        assert_eq!(disabled.problem(), Some((Kind::Disabled, "This camera is disabled in Milestone.".into())));

        // What says nothing about the camera does not keep its video from being tried.
        assert_eq!(read_device(FAR_CAMERA, 200, &device_reply(CAMERA, true, false, false)), Checked::Unknown("the camera is not in the answer".into()));
        assert!(matches!(read_device(CAMERA, 200, "<html></html>"), Checked::Unknown(_)));
        assert!(matches!(read_device(CAMERA, 200, ""), Checked::Unknown(_)));
        assert!(matches!(read_device(CAMERA, 500, "busy"), Checked::Unknown(_)));
        let fault = |said: &str| format!("<soap:Envelope xmlns:soap=\"http://schemas.xmlsoap.org/soap/envelope/\"><soap:Body><soap:Fault><faultcode>soap:Server</faultcode><faultstring>{said}</faultstring></soap:Fault></soap:Body></soap:Envelope>");
        assert_eq!(read_device(CAMERA, 500, &fault("Server was unable to process request. ---&gt; Invalid token")), Checked::Refused("Server was unable to process request. ---> Invalid token".into()));
        assert_eq!(read_device(CAMERA, 500, &fault("Object reference not set")), Checked::Unknown("Object reference not set".into()));
        assert_eq!(read_device(CAMERA, 401, ""), Checked::Refused("401".into()));

        let envelope = device_envelope("TOKEN#1&2#", CAMERA);
        assert_eq!(envelope, format!("<soap:Envelope xmlns:soap=\"http://schemas.xmlsoap.org/soap/envelope/\"><soap:Body><GetCurrentDeviceStatus xmlns=\"http://videoos.net/2/XProtectCSRecorderStatus2\"><token>TOKEN#1&amp;2#</token><deviceIds><guid>{CAMERA}</guid></deviceIds></GetCurrentDeviceStatus></soap:Body></soap:Envelope>"));
        assert!(token_trouble("Security token invalid") && token_trouble("authentication rejected") && token_trouble("Token expired"));
        assert!(!token_trouble("Camera not found") && !token_trouble(""));
    }

    #[test]
    fn where_a_camera_belongs_is_read_from_its_relations() {
        let item = json!({ "id": CAMERA, "relations": { "self": { "type": "cameras", "id": CAMERA }, "parent": { "type": "hardware", "id": HARDWARE.to_uppercase() } } });
        assert_eq!(parent(&item, "hardware").as_deref(), Some(HARDWARE));
        assert_eq!(parent(&item, "recordingServers"), None);
        assert_eq!(parent(&json!({ "relations": { "parent": { "type": "RecordingServers", "id": RECORDER } } }), "recordingServers").as_deref(), Some(RECORDER));
        // What is no id does not get into an address.
        assert_eq!(parent(&json!({ "relations": { "parent": { "type": "hardware", "id": "../sites" } } }), "hardware"), None);
        assert_eq!(parent(&json!({}), "hardware"), None);
    }

    fn stream_of(mode: Mode, limits: &Limits) -> Stream {
        Stream::new(key_of(CAMERA, mode, Size::Full), limits)
    }

    fn frame(key: bool, time: u64, payload: &[u8]) -> Event {
        Event::Frame { codec: Codec::H264, key, timestamp_ms: time, data: Bytes::copy_from_slice(payload) }
    }

    /// Everything that waits in a receiver.
    fn drain(rx: &mut broadcast::Receiver<Item>) -> Vec<Item> {
        let mut out = vec![];
        while let Ok(item) = rx.try_recv() {
            out.push(item);
        }
        out
    }

    #[test]
    fn whoever_joins_late_gets_state_set_up_and_the_pictures_since_the_key_frame() {
        let stream = stream_of(Mode::Video, &Limits::default());
        let mut feed = Feed::default();
        let (first, mut early) = stream.subscribe();
        assert_eq!(words(&first), ["state:connecting"]);

        // Pictures before the first key frame are of no use to a decoder.
        assert_eq!(feed.take(&stream, frame(false, 1, &h264_delta(10))), None);
        assert!(drain(&mut early).is_empty());
        stream.status(true, false);
        feed.take(&stream, frame(true, 2, &h264_key(1280, 720, 50)));
        feed.take(&stream, frame(false, 3, &h264_delta(10)));
        feed.take(&stream, frame(false, 4, &h264_delta(11)));
        assert_eq!(words(&drain(&mut early)), ["status", "state:live", "config:h264", "key", "delta", "delta"]);

        let (first, mut late) = stream.subscribe();
        assert_eq!(words(&first), ["state:live", "config:h264", "key", "delta", "delta", "status"]);
        let Item::Config(config) = &first[1] else { panic!("no config") };
        assert_eq!((config.codec.as_str(), config.width, config.height), ("avc1.640028", 1280, 720));
        let record = base64::engine::general_purpose::STANDARD.decode(config.description.as_deref().unwrap()).unwrap();
        assert_eq!(record[..6], [1, 0x64, 0x00, 0x28, 0xFF, 0xE1]);
        // The picture is what the recording server sent, behind the 16 bytes.
        let Item::Frame(key) = &first[2] else { panic!("no picture") };
        assert_eq!((key.wire[0], key.wire[1], key.generation, time_of(key)), (VIDEO, 1, config.generation, 2));
        assert_eq!(key.wire[4..8], config.generation.to_be_bytes());
        assert_eq!(key.wire[16..], h264_key(1280, 720, 50)[..]);
        // A browser is sent all of it, in this order.
        let mut relay = Relay::default();
        let sent: Vec<Out> = first.iter().filter_map(|item| relay.pass(item)).collect();
        assert_eq!(sent.len(), 6);
        assert!(matches!(&sent[0], Out::Text(t) if t.contains("\"state\":\"live\"")) && matches!(&sent[1], Out::Text(t) if t.contains("\"type\":\"config\"")));
        assert!(matches!(&sent[2], Out::Binary(b) if b[1] == 1) && matches!(&sent[3], Out::Binary(b) if b[1] == 0) && matches!(&sent[5], Out::Text(t) if t.contains("\"type\":\"status\"")));

        // What comes after joining comes once, to both.
        feed.take(&stream, frame(false, 5, &h264_delta(12)));
        assert_eq!((words(&drain(&mut early)), words(&drain(&mut late))), (vec!["delta".to_string()], vec!["delta".to_string()]));
        // The next key frame starts the kept pictures over; the same set-up is not sent again.
        feed.take(&stream, frame(true, 6, &h264_key(1280, 720, 50)));
        assert_eq!(words(&drain(&mut late)), ["key"]);
        assert_eq!(words(&stream.subscribe().0), ["state:live", "config:h264", "key", "status"]);
        // Status is told when it changes, not every few seconds.
        stream.status(true, false);
        stream.status(true, true);
        assert_eq!(words(&drain(&mut late)), ["status"]);
        // A state other than live leaves no picture to start from.
        stream.state(Kind::Offline, "Gone.", None);
        assert_eq!(words(&stream.subscribe().0), ["state:offline", "config:h264", "status"]);
        assert_eq!(words(&stream.now()), ["state:offline", "config:h264", "status"]);
    }

    #[test]
    fn the_decoder_is_set_up_anew_only_when_the_stream_changes() {
        let stream = stream_of(Mode::Video, &Limits::default());
        let mut feed = Feed::default();
        let mut rx = stream.subscribe().1;
        feed.take(&stream, frame(true, 1, &h264_key(1280, 720, 5)));
        feed.take(&stream, frame(true, 2, &h264_key(1280, 720, 5)));
        // After a new connection the same stream needs no new set-up, but a key frame first.
        feed.reset();
        feed.take(&stream, frame(false, 3, &h264_delta(5)));
        feed.take(&stream, frame(true, 4, &h264_key(1280, 720, 5)));
        let seen = drain(&mut rx);
        assert_eq!(words(&seen), ["state:live", "config:h264", "key", "key", "key"]);
        let Item::Config(first) = &seen[1] else { panic!("no config") };

        // Another size (the recording server switched to another stream of the camera).
        feed.take(&stream, frame(true, 5, &h264_key(640, 360, 5)));
        let seen = drain(&mut rx);
        assert_eq!(words(&seen), ["config:h264", "key"]);
        let (Item::Config(second), Item::Frame(key)) = (&seen[0], &seen[1]) else { panic!("no config") };
        assert!(second.generation > first.generation && key.generation == second.generation);
        assert_eq!((second.width, second.height), (640, 360));

        // Another codec: H.265 with its three sets.
        let h265 = annex_b(&[&h265_vps(), &h265_sps(1920, 1080), &h265_pps(), &[0x26, 1, 0xAF]]);
        feed.take(&stream, Event::Frame { codec: Codec::H265, key: true, timestamp_ms: 6, data: h265.clone().into() });
        let seen = drain(&mut rx);
        assert_eq!(words(&seen), ["config:h265", "key"]);
        let Item::Config(third) = &seen[0] else { panic!("no config") };
        assert_eq!((third.codec.as_str(), third.width, third.height), ("hev1.1.6.L120.90", 1920, 1080));
        assert_eq!(base64::engine::general_purpose::STANDARD.decode(third.description.as_deref().unwrap()).unwrap()[..2], [1, 1]);

        // A JPEG among the video (the first picture of a stream can be one), and video again.
        feed.take(&stream, Event::Jpeg { timestamp_ms: 7, data: jpeg(640, 360, 20).into() });
        feed.take(&stream, Event::Jpeg { timestamp_ms: 8, data: jpeg(640, 360, 21).into() });
        feed.take(&stream, Event::Frame { codec: Codec::H265, key: false, timestamp_ms: 9, data: annex_b(&[&[0x02, 1, 0xD0]]).into() });
        feed.take(&stream, Event::Frame { codec: Codec::H265, key: true, timestamp_ms: 10, data: h265.into() });
        let seen = drain(&mut rx);
        assert_eq!(words(&seen), ["config:jpeg", "key", "key", "config:h265", "key"]);
        let (Item::Config(pictures), Item::Frame(picture)) = (&seen[0], &seen[1]) else { panic!("no config") };
        assert_eq!((pictures.codec.as_str(), pictures.width, pictures.height, pictures.description.clone()), ("jpeg", 640, 360, None));
        assert_eq!((picture.wire[0], picture.wire[1], time_of(picture)), (JPEG, 1, 7));
        assert_eq!(picture.wire[16..], jpeg(640, 360, 20)[..]);
        // Whoever joins now starts from the last key frame only.
        assert_eq!(words(&stream.subscribe().0), ["state:live", "config:h265", "key"]);
    }

    #[test]
    fn parameter_sets_sent_on_their_own_are_put_in_front_of_the_key_frame() {
        let stream = stream_of(Mode::Video, &Limits::default());
        let mut feed = Feed::default();
        let mut rx = stream.subscribe().1;
        let bare_key = annex_b(&[&[0x65, 0x88, 0x84, 0x21]]);
        // A key frame without any sets known cannot start a decoder.
        feed.take(&stream, frame(true, 1, &bare_key));
        feed.take(&stream, frame(false, 2, &h264_delta(5)));
        assert!(drain(&mut rx).is_empty());
        // The sets alone are no picture and are not handed on.
        feed.take(&stream, frame(false, 3, &annex_b(&[&h264_sps(1280, 720), &h264_pps()])));
        assert!(drain(&mut rx).is_empty());
        feed.take(&stream, frame(true, 4, &bare_key));
        let seen = drain(&mut rx);
        assert_eq!(words(&seen), ["state:live", "config:h264", "key"]);
        let Item::Frame(key) = &seen[2] else { panic!("no picture") };
        assert_eq!(key.wire[16..], annex_b(&[&h264_sps(1280, 720), &h264_pps(), &[0x65, 0x88, 0x84, 0x21]])[..]);
        // A key frame that carries its sets goes on as it is.
        feed.take(&stream, frame(true, 5, &h264_key(1280, 720, 3)));
        let Some(Item::Frame(key)) = drain(&mut rx).pop() else { panic!("no picture") };
        assert_eq!(key.wire[16..], h264_key(1280, 720, 3)[..]);
    }

    #[test]
    fn video_a_browser_cannot_play_moves_everyone_to_pictures() {
        let stream = stream_of(Mode::Video, &Limits::default());
        let mut feed = Feed::default();
        let why = feed.take(&stream, Event::Frame { codec: Codec::Other(0x0080), key: true, timestamp_ms: 1, data: Bytes::from_static(&[1, 2, 3]) }).unwrap();
        assert_eq!(why, "This camera sends its video as MxPEG, which a browser cannot play. Showing pictures converted by the recording server instead.");
        assert!(feed.take(&stream, Event::Frame { codec: Codec::Other(0x0004), key: true, timestamp_ms: 1, data: Bytes::from_static(&[1]) }).unwrap().contains("a format of its own (0x0004)"));
        let mut rx = stream.subscribe().1;
        stream.fallback(&why);
        assert_eq!(words(&drain(&mut rx)), ["fallback"]);
        assert_eq!(words(&stream.subscribe().0), ["fallback"]);

        // Key frames whose parameter sets cannot be read: given up after ten in a row.
        let stream = stream_of(Mode::Video, &Limits::default());
        let mut feed = Feed::default();
        let broken = annex_b(&[&[0x67, 0x64, 0x00], &h264_pps(), &[0x65, 0x88]]);
        for n in 1..UNREADABLE_KEYS {
            assert_eq!(feed.take(&stream, frame(true, n as u64, &broken)), None, "{n}");
        }
        assert!(feed.take(&stream, frame(true, 99, &broken)).unwrap().starts_with("The H.264 video of this camera cannot be read."));

        // On a connection for pictures, video is passed over and pictures are handed on.
        let stream = stream_of(Mode::Jpeg, &Limits::default());
        let mut feed = Feed::default();
        let mut rx = stream.subscribe().1;
        assert_eq!(feed.take(&stream, frame(true, 1, &h264_key(640, 480, 5))), None);
        assert_eq!(feed.take(&stream, Event::Frame { codec: Codec::Other(4), key: true, timestamp_ms: 1, data: Bytes::from_static(&[1]) }), None);
        feed.take(&stream, Event::Jpeg { timestamp_ms: 2, data: jpeg(640, 360, 5).into() });
        assert_eq!(words(&drain(&mut rx)), ["state:live", "config:jpeg", "key"]);
    }

    #[test]
    fn the_kept_pictures_have_an_upper_limit() {
        let stream = stream_of(Mode::Video, &Limits { gop_frames: 4, gop_bytes: 10_000, ..Limits::default() });
        let mut feed = Feed::default();
        feed.take(&stream, frame(true, 1, &h264_key(640, 480, 10)));
        for n in 2..=4 {
            feed.take(&stream, frame(false, n, &h264_delta(10)));
        }
        assert_eq!(words(&stream.subscribe().0), ["state:live", "config:h264", "key", "delta", "delta", "delta"]);
        // One more than is kept: nothing to start from until the next key frame, and no memory held.
        feed.take(&stream, frame(false, 5, &h264_delta(10)));
        feed.take(&stream, frame(false, 6, &h264_delta(10)));
        assert_eq!(words(&stream.subscribe().0), ["state:live", "config:h264"]);
        feed.take(&stream, frame(true, 7, &h264_key(640, 480, 10)));
        assert_eq!(words(&stream.subscribe().0), ["state:live", "config:h264", "key"]);
        // The same by size.
        feed.take(&stream, frame(false, 8, &h264_delta(9_990)));
        assert_eq!(words(&stream.subscribe().0), ["state:live", "config:h264"]);
        // Those who watch get every picture all the same.
        let mut rx = stream.subscribe().1;
        feed.take(&stream, frame(false, 9, &h264_delta(10)));
        assert_eq!(words(&drain(&mut rx)), ["delta"]);
    }

    #[test]
    fn a_browser_that_falls_behind_is_skipped_ahead_to_the_next_key_frame() {
        let stream = stream_of(Mode::Video, &Limits::default());
        let mut feed = Feed::default();
        let (first, mut rx) = stream.subscribe();
        let mut relay = Relay::default();
        assert_eq!(first.iter().filter_map(|item| relay.pass(item)).count(), 1);
        feed.take(&stream, frame(true, 1, &h264_key(640, 480, 5)));
        for item in drain(&mut rx) {
            relay.pass(&item);
        }
        assert!(relay.running);
        // More pictures than may wait for one browser, with a key frame every 50.
        for n in 2..(2 * QUEUE as u64 + 30) {
            feed.take(&stream, frame(n % 50 == 0, n, &if n % 50 == 0 { h264_key(640, 480, 5) } else { h264_delta(5) }));
        }
        assert!(matches!(rx.try_recv(), Err(broadcast::error::TryRecvError::Lagged(_))));
        relay.lagged();
        // It is told how things are now, without the set-up it already has and without pictures.
        let told: Vec<Out> = stream.now().iter().filter_map(|item| relay.pass(item)).collect();
        assert!(matches!(&told[..], [Out::Text(state)] if state.contains("\"state\":\"live\"")));
        // Of what still waits, nothing is sent before a key frame, and from there everything.
        let waiting = drain(&mut rx);
        let sent: Vec<u64> = waiting.iter().filter_map(|item| relay.pass(item).map(|_| if let Item::Frame(f) = item { time_of(f) } else { 0 })).collect();
        let next_key = waiting.iter().find_map(|item| if let Item::Frame(f) = item { f.key.then(|| time_of(f)) } else { None }).unwrap();
        assert!(sent[0] == next_key && next_key % 50 == 0 && sent.len() > 1);
        assert!(sent.windows(2).all(|pair| pair[1] == pair[0] + 1), "no picture is left out after the key frame");
        assert_eq!(*sent.last().unwrap(), 2 * QUEUE as u64 + 29);

        // A picture for a set-up the browser was not sent is held back, and so is what follows it.
        let mut relay = Relay::default();
        let wire = wire(VIDEO, true, 5, 1, &[&[1]]);
        assert_eq!(relay.pass(&Item::Frame(Frame { key: true, generation: 5, wire: wire.clone() })), None);
        let config = Arc::new(Config { codec: "avc1.640028".into(), kind: "h264", width: 1, height: 1, description: None, generation: 5 });
        assert!(relay.pass(&Item::Config(config.clone())).is_some());
        assert_eq!(relay.pass(&Item::Config(config)), None, "the same set-up is not sent twice");
        assert_eq!(relay.pass(&Item::Frame(Frame { key: false, generation: 5, wire: wire.clone() })), None);
        assert_eq!(relay.pass(&Item::Frame(Frame { key: true, generation: 5, wire: wire.clone() })), Some(Out::Binary(wire.clone())));
        assert!(relay.pass(&Item::Frame(Frame { key: false, generation: 5, wire: wire.clone() })).is_some());
        // After a state other than live, a key frame first.
        relay.pass(&Item::State(State::new(Kind::Offline, "Gone.", None)));
        assert_eq!(relay.pass(&Item::Frame(Frame { key: false, generation: 5, wire })), None);
    }

    // ---------- the whole way, against a stand-in for Milestone and a recording server on 127.0.0.1

    /// What the stand-in recording server does after `live`.
    #[derive(Clone, Copy, PartialEq)]
    pub(crate) enum Does {
        /// A status, a key frame, then a picture every 10 ms with a key frame every tenth.
        Stream,
        /// Closes the socket without a word, as a real one does for a camera it has no picture of.
        Close,
        /// Says nothing and keeps the socket open.
        Nothing,
        /// Sends video in a codec no browser plays.
        Mpeg4,
    }

    pub(crate) struct Script {
        pub does: Does,
        /// The pictures carry a privacy mask: said with the first picture after it changed.
        pub mask: bool,
        /// The camera has lost its connection: status says so, and no pictures come.
        lost: bool,
        /// An open stream stops sending anything.
        quiet: bool,
        /// What the status service says of the camera: enabled, not licensed, no connection.
        pub device: (bool, bool, bool),
        /// A token `connect` does not take.
        pub refuse: Option<String>,
        pub logins: usize,
        checks: usize,
        pub connects: Vec<String>,
        lives: Vec<String>,
        pub updates: Vec<String>,
        /// Sockets that are streaming or waiting after `live`.
        open: usize,
        /// The recordings: the start of every group of pictures, in order. Each group holds
        /// `group_pictures` pictures, 40 ms apart.
        pub recorded: Vec<u64>,
        pub group_pictures: u64,
        /// What was asked on connections for recordings ("goto 1000", "next"), and how many are open.
        pub asked: Vec<String>,
        pub playing: usize,
        /// Every call of the command service: "PTZMoveStart pan=0.5 tilt=0 zoom=0 by TOKEN#1#…".
        pub commands: Vec<String>,
        /// The command service answers PTZ calls with this fault (error, sub error).
        pub ptz_fault: Option<(u32, u32)>,
        /// This many `PTZMoveStop` are answered with an error that is no fault (500, no XML).
        pub stops_fail: u32,
        /// Calls of this method are done (written down) but answered only after this long.
        pub late: Option<(&'static str, Duration)>,
        /// From this picture on the pictures of a group of recordings have another size.
        pub resized_from: Option<u64>,
        /// After this many requests for recordings nothing more is answered.
        pub silent_after: Option<usize>,
        /// A renewed token (`connectupdate`) is refused on connections for recordings.
        pub refuse_update: bool,
        /// The ids of the cameras asked for through the configuration.
        pub looked_up: Vec<String>,
    }

    pub(crate) struct Fake {
        pub base: String,
        pub script: Arc<Mutex<Script>>,
    }

    impl Fake {
        pub(crate) async fn start() -> Fake {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let base = format!("http://{}", listener.local_addr().unwrap());
            let script = Arc::new(Mutex::new(Script { does: Does::Stream, mask: false, lost: false, quiet: false, device: (true, false, false), refuse: None, logins: 0, checks: 0, connects: vec![], lives: vec![], updates: vec![], open: 0, recorded: vec![], group_pictures: 5, asked: vec![], playing: 0, commands: vec![], ptz_fault: None, stops_fail: 0, late: None, resized_from: None, silent_after: None, refuse_update: false, looked_up: vec![] }));
            let (its_base, its_script) = (base.clone(), script.clone());
            tokio::spawn(async move {
                while let Ok((socket, _)) = listener.accept().await {
                    tokio::spawn(Fake::serve(socket, its_base.clone(), its_script.clone()));
                }
            });
            Fake { base, script }
        }

        pub(crate) fn set(&self, change: impl FnOnce(&mut Script)) {
            change(&mut self.script.lock().unwrap());
        }

        pub(crate) fn get<T>(&self, read: impl FnOnce(&Script) -> T) -> T {
            read(&self.script.lock().unwrap())
        }

        /// Waits until something is so, at most five seconds.
        pub(crate) async fn until(&self, what: &str, so: impl Fn(&Script) -> bool) {
            let started = Instant::now();
            while !self.get(&so) {
                assert!(started.elapsed() < Duration::from_secs(5), "waited in vain for: {what}");
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        }

        /// The next block up to an empty line, taken out of what was read.
        async fn block(socket: &mut TcpStream, seen: &mut Vec<u8>) -> Option<String> {
            loop {
                if let Some(end) = seen.windows(4).position(|w| w == b"\r\n\r\n") {
                    let text = String::from_utf8_lossy(&seen[..end]).to_string();
                    seen.drain(..end + 4);
                    return Some(text);
                }
                let mut chunk = [0u8; 2048];
                match socket.read(&mut chunk).await {
                    Ok(n) if n > 0 => seen.extend_from_slice(&chunk[..n]),
                    _ => return None,
                }
            }
        }

        /// One port for everything, as a recording server has: what starts with XML is the image
        /// protocol, the rest is HTTP.
        async fn serve(mut socket: TcpStream, base: String, script: Arc<Mutex<Script>>) {
            let mut seen = vec![];
            let Some(head) = Fake::block(&mut socket, &mut seen).await else { return };
            if head.starts_with("<?xml") {
                return Fake::recorder(socket, seen, head, script).await;
            }
            let length = head.lines().find_map(|l| l.to_lowercase().strip_prefix("content-length:").and_then(|v| v.trim().parse::<usize>().ok())).unwrap_or(0);
            while seen.len() < length {
                let mut chunk = [0u8; 2048];
                match socket.read(&mut chunk).await {
                    Ok(n) if n > 0 => seen.extend_from_slice(&chunk[..n]),
                    _ => return,
                }
            }
            let (status, text) = Fake::answer(&head, &String::from_utf8_lossy(&seen), &base, &script);
            let late = script.lock().unwrap().late.filter(|(method, _)| head.contains(&format!("/{method}\"")) || head.lines().next().is_some_and(|line| line.contains(method)));
            if let Some((_, wait)) = late {
                tokio::time::sleep(wait).await;
            }
            let _ = socket.write_all(format!("HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{text}", text.len()).as_bytes()).await;
        }

        fn answer(head: &str, body: &str, base: &str, script: &Mutex<Script>) -> (u16, String) {
            let line = head.lines().next().unwrap_or("");
            if let Some(id) = line.split("/cameras/").nth(1).and_then(|rest| rest.split([' ', '?', '/']).next()) {
                script.lock().unwrap().looked_up.push(id.to_string());
            }
            let item = |id: &str, name: &str, parent_kind: &str, parent: &str| (200, json!({ "data": { "id": id, "name": name, "displayName": name, "enabled": true, "relations": { "self": { "type": "x", "id": id }, "parent": { "type": parent_kind, "id": parent } } } }).to_string());
            if line.contains("/API/IDP/connect/token") {
                (200, "{\"access_token\":\"oauth-secret\",\"expires_in\":3600}".into())
            } else if line.contains("/api/rest/v1/sites") {
                (200, "{\"array\":[{\"name\":\"stand-in\",\"version\":\"26.2\"}]}".into())
            } else if line.contains("/api/rest/v1/recordingServers") {
                (200, json!({ "array": [
                    { "id": RECORDER, "name": "Recorder", "enabled": true, "hostName": "ignored", "webServerUri": format!("{base}/") },
                    { "id": FAR_RECORDER, "name": "Far recorder", "enabled": true, "hostName": "127.0.0.1", "webServerUri": "http://127.0.0.1:9/" }
                ] }).to_string())
            } else if line.contains(&format!("/api/rest/v1/cameras/{CAMERA}")) {
                item(CAMERA, "Front door", "hardware", HARDWARE)
            } else if line.contains(&format!("/api/rest/v1/cameras/{FAR_CAMERA}")) {
                item(FAR_CAMERA, "Far camera", "hardware", FAR_HARDWARE)
            } else if line.contains(&format!("/api/rest/v1/hardware/{HARDWARE}")) {
                item(HARDWARE, "Front door hardware", "recordingServers", RECORDER)
            } else if line.contains(&format!("/api/rest/v1/hardware/{FAR_HARDWARE}")) {
                item(FAR_HARDWARE, "Far hardware", "recordingServers", FAR_RECORDER)
            } else if line.to_lowercase().contains("/managementserver/servercommandserviceoauth.svc") {
                let mut script = script.lock().unwrap();
                script.logins += 1;
                (200, format!("<s:Envelope xmlns:s=\"http://schemas.xmlsoap.org/soap/envelope/\"><s:Body><LoginResponse xmlns=\"http://videoos.net/2/XProtectCSServerCommand\"><LoginResult><TimeToLive><MicroSeconds>14400000000</MicroSeconds></TimeToLive><Token>TOKEN#{}#stand-in//ServerConnector#</Token></LoginResult></LoginResponse></s:Body></s:Envelope>", script.logins))
            } else if line.contains("/RecorderStatusService/RecorderStatusService2.asmx") {
                assert!(head.contains("\"http://videoos.net/2/XProtectCSRecorderStatus2/GetCurrentDeviceStatus\"") && !head.to_lowercase().contains("authorization:"));
                assert!(body.contains("<token>TOKEN#") && body.contains(&format!("<deviceIds><guid>{CAMERA}</guid></deviceIds>")));
                let mut script = script.lock().unwrap();
                script.checks += 1;
                let (enabled, not_licensed, no_connection) = script.device;
                (200, device_reply(CAMERA, enabled, not_licensed, no_connection))
            } else if line.contains("/RecorderCommandService/RecorderCommandService.asmx") {
                Fake::command(head, body, script)
            } else {
                (404, String::new())
            }
        }

        /// The command service: every call is written down with what it asks and whose token it
        /// carries. PTZ calls answer with nothing, or with the fault of the script.
        fn command(head: &str, body: &str, script: &Mutex<Script>) -> (u16, String) {
            const NS: &str = "http://videoos.net/2/XProtectCSRecorderCommand";
            let method = head.lines().find_map(|l| l.to_lowercase().starts_with("soapaction:").then(|| l.rsplit('/').next().unwrap_or("").trim().trim_matches('"').to_string())).unwrap_or_default();
            assert!(body.contains(&format!("<{method} xmlns=\"{NS}\"><token>TOKEN#")) && !head.to_lowercase().contains("authorization:"), "a call carries its token in the body only: {body}");
            let text = |tag: &str| body.split(&format!("<{tag}>")).nth(1).and_then(|rest| rest.split(&format!("</{tag}>")).next()).unwrap_or("").to_string();
            let pairs = |list: &str| body.split(&format!("<{list}>")).skip(1).map(|rest| format!("{}={}", rest.split("<name>").nth(1).and_then(|n| n.split('<').next()).unwrap_or(""), rest.split("<value>").nth(1).and_then(|n| n.split('<').next()).unwrap_or(""))).collect::<Vec<_>>().join(" ");
            let what = match method.as_str() {
                "PTZMoveStart" | "PTZMoveRelative" | "PTZMoveAbsolute" => format!("{} | speed {} | normalized {}", pairs("movement"), pairs("speed"), text("Normalized")),
                "PTZCenter" => format!("{}x{} at {},{} zoom {}", text("refWidth"), text("refHeight"), text("centerX"), text("centerY"), text("zoom")),
                "PresetMoveTo" => text("presetName"),
                "PTZActivatePatrollingSchema" | "PTZDeactivatePatrollingSchema" => text("patrollingSchemaId"),
                "TimeLineInformationGet" => format!("{} x{} every {}", text("timeLineInformationBeginTime"), text("timeLineInformationCount"), text("MicroSeconds")),
                "SequencesGetAround" => format!("{} -{} +{}", text("centerTime"), text("maxCountBefore"), text("maxCountAfter")),
                _ => String::new(),
            };
            let mut script = script.lock().unwrap();
            script.commands.push(format!("{method} {what} by {}", text("token")).replace("  ", " "));
            let envelope = |inner: String| format!("<?xml version=\"1.0\" encoding=\"utf-8\"?><soap:Envelope xmlns:soap=\"http://schemas.xmlsoap.org/soap/envelope/\"><soap:Body>{inner}</soap:Body></soap:Envelope>");
            if method == "PTZMoveStop" && script.stops_fail > 0 {
                script.stops_fail -= 1;
                return (500, "boom".into());
            }
            if let (Some((error, sub)), true) = (script.ptz_fault, method.starts_with("PTZ") || method.starts_with("Preset")) {
                return (500, envelope(format!("<soap:Fault><faultcode>soap:Server</faultcode><faultstring>Error processing message</faultstring><detail><ErrorNumber>{error}</ErrorNumber><SubErrorNumber>{sub}</SubErrorNumber></detail></soap:Fault>")));
            }
            let inner = match method.as_str() {
                "PTZGetSessionInfo" => {
                    let on = script.commands.iter().rev().find_map(|c| c.strip_prefix("PTZActivatePatrollingSchema ").map(|rest| Some(rest.split(' ').next().unwrap_or("").to_string())).or(c.starts_with("PTZDeactivate").then_some(None))).flatten();
                    let none = "00000000-0000-0000-0000-000000000000";
                    format!("<PTZGetSessionInfoResult><DeviceId>{CAMERA}</DeviceId><PatrollingProfileId>{none}</PatrollingProfileId><ManualPatrollingProfileId>{}</ManualPatrollingProfileId><Priority>0</Priority><Reserved>false</Reserved><IsPatrolling>{}</IsPatrolling></PTZGetSessionInfoResult>", on.as_deref().unwrap_or(none), on.is_some())
                }
                "TimeLineInformationGet" => {
                    // One mark per interval: recorded where a group of pictures starts in it; motion in every second of those.
                    let begin = chrono::DateTime::parse_from_rfc3339(&text("timeLineInformationBeginTime")).map(|t| t.timestamp_millis() as u64).unwrap_or(0);
                    let (every, count) = (text("MicroSeconds").parse::<u64>().unwrap_or(1) / 1000, text("timeLineInformationCount").parse::<u64>().unwrap_or(0));
                    let recorded: String = (0..count).map(|i| if script.recorded.iter().any(|t| (begin + i * every..begin + (i + 1) * every).contains(t)) { '1' } else { '0' }).collect();
                    let motion: String = recorded.chars().enumerate().map(|(i, c)| if i % 2 == 0 { c } else { '0' }).collect();
                    let data = |kind: &str, marks: &str| format!("<TimeLineInformationData><DeviceId>{CAMERA}</DeviceId><Type>{kind}</Type><BeginTime>{}</BeginTime><Interval><MicroSeconds>{}</MicroSeconds></Interval><Count>{count}</Count><Data>{marks}</Data></TimeLineInformationData>", text("timeLineInformationBeginTime"), every * 1000);
                    format!("<TimeLineInformationGetResult>{}{}</TimeLineInformationGetResult>", data("78289503-cbf4-43be-9dc3-9f34a8b60e6d", &recorded), data("f445ce14-0038-4302-994e-39d99e4c0733", &motion))
                }
                _ => String::new(),
            };
            (200, envelope(format!("<{method}Response xmlns=\"{NS}\">{inner}</{method}Response>")))
        }

        /// A connection for recordings: every `goto`, `next` and `previous` is answered with the
        /// group of pictures it lands on (as JPEG: with its first picture alone).
        async fn recordings(socket: &mut TcpStream, mut seen: Vec<u8>, mut request: String, as_jpeg: bool, script: &Mutex<Script>) {
            let mut at = 0usize;
            loop {
                let text = |tag: &str| request.split(&format!("<{tag}>")).nth(1).and_then(|rest| rest.split('<').next()).unwrap_or("").to_string();
                let (id, method) = (text("requestid").parse::<u32>().unwrap_or(0), text("methodname"));
                let out = {
                    let mut script = script.lock().unwrap();
                    if method == "connectupdate" {
                        script.updates.push(request.clone());
                        reply("connectupdate", !script.refuse_update, "")
                    } else {
                        script.asked.push(format!("{method} {}", text("time")).trim().to_string());
                        let last = script.recorded.len().saturating_sub(1);
                        at = match method.as_str() {
                            "goto" => script.recorded.iter().rposition(|start| *start <= text("time").parse::<u64>().unwrap_or(0)).unwrap_or(0),
                            "next" => (at + 1).min(last),
                            "previous" => at.saturating_sub(1),
                            "begin" => 0,
                            _ => last,
                        };
                        let silent = script.silent_after.is_some_and(|n| script.asked.len() > n);
                        match script.recorded.get(at).copied().filter(|_| !silent) {
                            None => vec![], // nothing recorded: a real one says nothing either
                            Some(start) => {
                                let (prev, next) = (script.recorded[at.saturating_sub(1)], script.recorded[(at + 1).min(last)]);
                                if as_jpeg {
                                    let picture = jpeg(640, 360, 300);
                                    [format!("ImageResponse\r\nRequestId: {id}\r\nPrev: {prev}\r\nCurrent: {start}\r\nNext: {next}\r\nContent-length: {}\r\nContent-type: image/jpeg\r\n\r\n", picture.len()).into_bytes(), picture].concat()
                                } else {
                                    let resized = script.resized_from;
                                    let packets: Vec<Vec<u8>> = (0..script.group_pictures).map(|i| video(0x000A, i == 0 || resized == Some(i), start + i * 40, &if i == 0 { h264_key(1280, 720, 400) } else if resized == Some(i) { h264_key(640, 480, 400) } else { h264_delta(100) })).collect();
                                    group(id, prev, start, next, if script.mask { "PrivacyMask: <mask><rect x=\"0\" y=\"0\"/></mask>\r\n" } else { "PrivacyMask: none\r\n" }, &packets)
                                }
                            }
                        }
                    }
                };
                if socket.write_all(&out).await.is_err() {
                    return;
                }
                match Fake::block(socket, &mut seen).await {
                    Some(next) => request = next,
                    None => return,
                }
            }
        }

        async fn recorder(mut socket: TcpStream, mut seen: Vec<u8>, connect: String, script: Arc<Mutex<Script>>) {
            let refused = {
                let mut script = script.lock().unwrap();
                script.connects.push(connect.clone());
                script.refuse.as_ref().is_some_and(|token| connect.contains(&format!("connectiontoken={token}<")))
            };
            if refused {
                let _ = socket.write_all(&reply("connect", false, "Security token invalid")).await;
                let _ = Fake::block(&mut socket, &mut seen).await;
                return;
            }
            let _ = socket.write_all(&reply("connect", true, "Success")).await;
            let Some(live) = Fake::block(&mut socket, &mut seen).await else { return };
            if !live.contains("<methodname>live</methodname>") {
                script.lock().unwrap().playing += 1;
                Fake::recordings(&mut socket, seen, live, connect.contains("<alwaysstdjpeg>yes"), &script).await;
                script.lock().unwrap().playing -= 1;
                return;
            }
            let does = {
                let mut script = script.lock().unwrap();
                script.lives.push(live);
                script.open += 1;
                script.does
            };
            match does {
                Does::Close => {}
                Does::Nothing => {
                    let _ = Fake::block(&mut socket, &mut seen).await;
                }
                _ => Fake::pictures(&mut socket, seen, connect.contains("<alwaysstdjpeg>yes"), does == Does::Mpeg4, &script).await,
            }
            script.lock().unwrap().open -= 1;
        }

        async fn pictures(socket: &mut TcpStream, mut inbox: Vec<u8>, as_jpeg: bool, mpeg4: bool, script: &Mutex<Script>) {
            let mut tick = tokio::time::interval(Duration::from_millis(10));
            let mut n = 0u64;
            let mut was_masked = false;
            let mut chunk = [0u8; 2048];
            loop {
                tokio::select! {
                    _ = tick.tick() => {
                        let (mask, lost, quiet) = { let script = script.lock().unwrap(); (script.mask, script.lost, script.quiet) };
                        if quiet {
                            continue;
                        }
                        let time = REAL_TIME + n * 33;
                        let mut out = vec![];
                        let begins = n.is_multiple_of(10);
                        if begins {
                            out.extend(status(true, false, true, lost));
                        }
                        if !lost {
                            // The header comes with the first picture and when the mask changes.
                            let extra = if mask != was_masked { "PrivacyMask: <mask><rect x=\"0\" y=\"0\"/></mask>\r\n" } else if n == 0 { "PrivacyMask: none\r\n" } else { "" };
                            was_masked = mask;
                            let body = if as_jpeg {
                                jpeg(640, 360, 300)
                            } else if mpeg4 {
                                video(0x0004, begins, time, &[0, 0, 1, 0xB0, 1, 2, 3])
                            } else {
                                video(0x000A, begins, time, &if begins { h264_key(1280, 720, 400) } else { h264_delta(100) })
                            };
                            out.extend(response(time, extra, &body));
                        }
                        n += 1;
                        if socket.write_all(&out).await.is_err() {
                            return;
                        }
                    }
                    read = socket.read(&mut chunk) => match read {
                        Ok(k) if k > 0 => {
                            inbox.extend_from_slice(&chunk[..k]);
                            while let Some(end) = inbox.windows(4).position(|w| w == b"\r\n\r\n") {
                                let text = String::from_utf8_lossy(&inbox[..end]).to_string();
                                inbox.drain(..end + 4);
                                if text.contains("<methodname>connectupdate</methodname>") {
                                    script.lock().unwrap().updates.push(text);
                                    let _ = socket.write_all(&reply("connectupdate", true, "")).await;
                                }
                            }
                        }
                        _ => return,
                    }
                }
            }
        }
    }

    /// Everything waits a fraction of what it waits in service.
    pub(crate) fn fast() -> Pace {
        let ms = Duration::from_millis;
        Pace { linger: ms(300), recheck: ms(300), dial: ms(3000), watchdog: ms(400), no_video: ms(1500), healthy: ms(30_000), masked: ms(300), steps: [ms(50), ms(100), ms(150), ms(200), ms(250)], ping: ms(20_000), send: ms(10_000), place: ms(10_000) }
    }

    pub(crate) struct Bench {
        pub fake: Fake,
        pub live: Arc<Live>,
        pub store: Arc<Store>,
        pub recorders: Arc<Recorders>,
    }

    pub(crate) async fn bench(limits: Limits) -> Bench {
        let fake = Fake::start().await;
        let store = Arc::new(Store::open(&std::env::temp_dir().join(format!("oxc-live-{}.db", uuid::Uuid::new_v4().simple()))).unwrap());
        let conn = Arc::new(Conn::new(store.clone()));
        conn.connect(ConnectionSettings { server_url: fake.base.clone(), username: "service".into(), password: Some("x".into()), ..Default::default() }).await.unwrap();
        let recorders = Arc::new(Recorders::new(conn.clone(), store.clone()));
        let live = Live::with(conn, recorders.clone(), store.clone(), limits, fast());
        Bench { fake, live, store, recorders }
    }

    /// Someone watching: what they were handed on joining first, then what comes.
    struct Watch {
        viewer: Viewer,
        first: VecDeque<Item>,
    }

    impl Watch {
        fn join(live: &Arc<Live>, key: &Key) -> Watch {
            let mut viewer = live.join(key, "ann").unwrap();
            let first = std::mem::take(&mut viewer.first).into();
            Watch { viewer, first }
        }

        async fn next(&mut self) -> Item {
            if let Some(item) = self.first.pop_front() {
                return item;
            }
            tokio::time::timeout(Duration::from_secs(8), self.viewer.rx.recv()).await.expect("nothing came for 8 seconds").expect("the stream is gone or this viewer fell behind")
        }

        /// Everything up to and with the first item of this word.
        async fn until(&mut self, wanted: &str) -> Vec<Item> {
            let mut seen = vec![];
            loop {
                seen.push(self.next().await);
                if word(seen.last().unwrap()) == wanted {
                    return seen;
                }
            }
        }

        /// Everything that comes within this time.
        async fn during(&mut self, time: Duration) -> Vec<Item> {
            let mut seen: Vec<Item> = self.first.drain(..).collect();
            let end = tokio::time::Instant::now() + time;
            while let Ok(Ok(item)) = tokio::time::timeout_at(end, self.viewer.rx.recv()).await {
                seen.push(item);
            }
            seen
        }
    }

    fn state_of(item: &Item) -> &State {
        let Item::State(state) = item else { panic!("not a state: {}", word(item)) };
        state
    }

    fn without_status(items: &[Item]) -> Vec<String> {
        words(items).into_iter().filter(|w| w != "status").collect()
    }

    fn ends_with(items: &[Item], end: &[&str]) -> bool {
        without_status(items).ends_with(&end.iter().map(|w| w.to_string()).collect::<Vec<_>>())
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn one_connection_serves_everyone_and_closes_after_the_last_one_left() {
        let b = bench(Limits::default()).await;
        let key = key_of(CAMERA, Mode::Video, Size::Full);
        let mut one = Watch::join(&b.live, &key);
        let seen = one.until("delta").await;
        // The state at once, then live, the decoder set-up, the key frame, and the pictures after it.
        assert_eq!(without_status(&seen), ["state:connecting", "state:live", "config:h264", "key", "delta"]);
        assert_eq!(*state_of(&seen[0]), State { kind: Kind::Connecting, text: CONNECTING.into(), retry_in: None });
        let config = seen.iter().find_map(|item| if let Item::Config(c) = item { Some(c.clone()) } else { None }).unwrap();
        assert_eq!((config.codec.as_str(), config.kind, config.width, config.height), ("avc1.640028", "h264", 1280, 720));
        let key_frame = seen.iter().find_map(|item| if let Item::Frame(f) = item { f.key.then(|| f.clone()) } else { None }).unwrap();
        assert_eq!(key_frame.wire[..8], [&[VIDEO, 1, 0, 0][..], &config.generation.to_be_bytes()].concat()[..]);
        assert_eq!(time_of(&key_frame), REAL_TIME);
        assert_eq!(key_frame.wire[16..], h264_key(1280, 720, 400)[..], "the picture is what the recording server sent");
        // The status of the camera came along.
        assert!(seen.iter().any(|item| matches!(item, Item::Status { recording: true, motion: false })));

        // A second person gets a picture at once, from what is kept, and then what comes, once.
        one.until("key").await;
        one.until("delta").await;
        let mut two = Watch::join(&b.live, &key);
        let first: Vec<Item> = two.first.iter().cloned().collect();
        assert_eq!(words(&first)[..4], ["state:live", "config:h264", "key", "delta"]);
        assert_eq!(words(&first).last().unwrap(), "status");
        assert!(matches!(&first[1], Item::Config(c) if c.generation == config.generation));
        let mut times = vec![];
        for _ in 0..(first.len() + 25) {
            if let Item::Frame(frame) = two.next().await {
                times.push(time_of(&frame));
            }
        }
        assert!(times.len() > 20 && times.windows(2).all(|pair| pair[1] == pair[0] + 33), "every picture once and in order: {times:?}");
        assert_eq!(b.fake.get(|s| (s.connects.len(), s.lives.len(), s.open)), (1, 1, 1), "one connection for both");
        assert_eq!(b.fake.get(|s| s.checks), 1);
        let (connect, live) = b.fake.get(|s| (s.connects[0].clone(), s.lives[0].clone()));
        assert!(connect.contains(&format!("<cameraid>{CAMERA}</cameraid><alwaysstdjpeg>no</alwaysstdjpeg><connectparam>id={CAMERA}&amp;connectiontoken=TOKEN#1#stand-in//ServerConnector#</connectparam>")));
        assert!(live.contains("<methodname>live</methodname><compressionrate>100</compressionrate>") && !live.contains("adaptivestreaming"));

        // A renewed token is handed to the open connection.
        let token = b.recorders.token.get().await.unwrap();
        let fresh = b.recorders.token.refused(&token).await.unwrap();
        assert_eq!(fresh, "TOKEN#2#stand-in//ServerConnector#");
        b.fake.until("the renewed token", |s| s.updates.len() == 1).await;
        assert!(b.fake.get(|s| s.updates[0].clone()).contains(&format!("<connectparam>id={CAMERA}&amp;connectiontoken={fresh}</connectparam>")));
        one.until("key").await;
        assert_eq!(b.fake.get(|s| s.connects.len()), 1);

        // One leaves: nothing changes. Both left: the connection stays a moment, then closes.
        drop(one);
        tokio::time::sleep(fast().linger * 2).await;
        two.during(Duration::from_millis(50)).await;
        two.until("key").await;
        assert_eq!(b.fake.get(|s| s.open), 1);
        drop(two);
        tokio::time::sleep(fast().linger / 3).await;
        assert_eq!((b.fake.get(|s| s.open), b.live.streams.lock().unwrap().len()), (1, 1), "not closed at once");
        b.fake.until("the connection to close", |s| s.open == 0).await;
        let started = Instant::now();
        while !b.live.streams.lock().unwrap().is_empty() {
            assert!(started.elapsed() < Duration::from_secs(2));
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        // Whoever comes after that gets a new connection.
        let mut three = Watch::join(&b.live, &key);
        assert_eq!(without_status(&three.until("key").await), ["state:connecting", "state:live", "config:h264", "key"]);
        assert_eq!(b.fake.get(|s| s.connects.len()), 2);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_camera_without_connection_is_not_asked_for_video_and_comes_back_by_itself() {
        let b = bench(Limits::default()).await;
        b.fake.set(|s| s.device = (true, false, true));
        let mut one = Watch::join(&b.live, &key_of(CAMERA, Mode::Video, Size::Full));
        let seen = one.until("state:offline").await;
        assert_eq!(words(&seen), ["state:connecting", "state:offline"]);
        assert_eq!(*state_of(&seen[1]), State { kind: Kind::Offline, text: "The recording server has no connection to this camera.".into(), retry_in: Some(1) });
        // Looked at again and again, at its pace, without ever opening the video socket.
        let seen = one.during(fast().recheck * 3 + Duration::from_millis(100)).await;
        assert!((2..=4).contains(&seen.len()) && seen.iter().all(|item| word(item) == "state:offline"), "{:?}", words(&seen));
        assert!(b.fake.get(|s| s.connects.is_empty()));
        assert!((3..=5).contains(&b.fake.get(|s| s.checks)));

        // Unlicensed and disabled are told the same way.
        b.fake.set(|s| s.device = (true, true, false));
        assert_eq!(state_of(one.until("state:unlicensed").await.last().unwrap()).text, "This camera has no license in Milestone.");
        b.fake.set(|s| s.device = (false, true, true));
        assert_eq!(state_of(one.until("state:disabled").await.last().unwrap()).text, "This camera is disabled in Milestone.");
        // Whoever joins meanwhile is told the same, at once.
        let two = Watch::join(&b.live, &key_of(CAMERA, Mode::Video, Size::Full));
        assert_eq!(words(&two.first.iter().cloned().collect::<Vec<_>>()), ["state:disabled"]);
        assert!(b.fake.get(|s| s.connects.is_empty()));

        // The camera is back: the picture comes without anyone asking, and nothing is said in between.
        b.fake.set(|s| s.device = (true, false, false));
        let seen = one.until("key").await;
        assert!(ends_with(&seen, &["state:live", "config:h264", "key"]) && !words(&seen).contains(&"state:connecting".to_string()), "{:?}", words(&seen));
        assert_eq!(b.fake.get(|s| s.connects.len()), 1);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_socket_closed_right_after_live_means_the_camera_is_not_available() {
        let b = bench(Limits::default()).await;
        b.fake.set(|s| s.does = Does::Close);
        let mut one = Watch::join(&b.live, &key_of(CAMERA, Mode::Video, Size::Full));
        let seen = one.until("state:offline").await;
        assert_eq!(words(&seen), ["state:connecting", "state:offline"]);
        assert_eq!(*state_of(&seen[1]), State { kind: Kind::Offline, text: "This camera is not available: the recording server closed the video connection without sending a picture.".into(), retry_in: Some(1) });
        // Not hammered: tried again at the pace of looking again, not at the pace of a lost connection.
        let seen = one.during(fast().recheck * 3 + Duration::from_millis(100)).await;
        let lives = b.fake.get(|s| s.lives.len());
        assert!((3..=5).contains(&lives), "{lives} tries in three waits");
        assert!(seen.iter().all(|item| word(item) == "state:offline"), "{:?}", words(&seen));
        // The camera is back.
        b.fake.set(|s| s.does = Does::Stream);
        let seen = one.until("key").await;
        assert!(ends_with(&seen, &["state:live", "config:h264", "key"]) && !words(&seen).contains(&"state:connecting".to_string()), "{:?}", words(&seen));
        assert_eq!(b.live.streams.lock().unwrap().len(), 1);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_mask_that_appears_stops_the_video_at_once() {
        let b = bench(Limits::default()).await;
        let key = key_of(CAMERA, Mode::Video, Size::Full);
        let mut one = Watch::join(&b.live, &key);
        one.until("delta").await;
        b.fake.set(|s| s.mask = true);
        let seen = one.until("state:masked").await;
        assert_eq!(*state_of(seen.last().unwrap()), State { kind: Kind::Masked, text: "This camera has a privacy mask. OpenXClient does not show masked cameras.".into(), retry_in: Some(1) });
        // No picture after that, to nobody: not to who watches, not to who joins. (The stand-in
        // says the mask again with the first picture of every new connection.)
        let seen = one.during(fast().masked * 3).await;
        assert!(!seen.is_empty() && seen.iter().all(|item| word(item) == "state:masked"), "{:?}", words(&seen));
        let mut two = Watch::join(&b.live, &key);
        let first: Vec<Item> = two.first.drain(..).collect();
        assert_eq!(words(&first), ["state:masked", "config:h264", "status"]);
        assert!(!two.during(fast().masked * 2).await.iter().any(|item| matches!(item, Item::Frame(_))));
        assert!(b.fake.get(|s| s.connects.len()) >= 3, "the camera is looked at again, in case the mask is taken away");
        // The mask is gone: the video comes back by itself.
        b.fake.set(|s| s.mask = false);
        let seen = one.until("key").await;
        assert!(ends_with(&seen, &["state:live", "key"]) && !words(&seen).contains(&"state:connecting".to_string()), "{:?}", words(&seen));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_refused_token_is_renewed_once_and_the_video_comes() {
        let b = bench(Limits::default()).await;
        b.fake.set(|s| s.refuse = Some("TOKEN#1#stand-in//ServerConnector#".into()));
        let mut one = Watch::join(&b.live, &key_of(CAMERA, Mode::Video, Size::Full));
        let seen = one.until("key").await;
        assert_eq!(without_status(&seen), ["state:connecting", "state:live", "config:h264", "key"], "no failure is shown for a token that could be renewed");
        let (logins, connects) = b.fake.get(|s| (s.logins, s.connects.clone()));
        assert_eq!((logins, connects.len()), (2, 2));
        assert!(connects[0].contains("connectiontoken=TOKEN#1#") && connects[1].contains("connectiontoken=TOKEN#2#"));

        // A token that stays refused is told, with what the recording server said, and not renewed over and over.
        b.fake.set(|s| s.refuse = Some("TOKEN#2#stand-in//ServerConnector#".into()));
        let mut two = Watch::join(&b.live, &key_of(CAMERA, Mode::Video, Size::Tile));
        let seen = two.until("state:error").await;
        assert_eq!(*state_of(seen.last().unwrap()), State { kind: Kind::Error, text: "Recorder refused the camera: Security token invalid.".into(), retry_in: Some(1) });
        let seen = [seen, two.during(fast().recheck * 2).await].concat();
        assert_eq!(b.fake.get(|s| s.logins), 2, "the token was renewed out of turn a moment ago");
        assert!(!format!("{seen:?}").contains("TOKEN#"));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_recording_server_that_cannot_be_reached_is_told_with_its_address() {
        let b = bench(Limits::default()).await;
        let mut one = Watch::join(&b.live, &key_of(FAR_CAMERA, Mode::Video, Size::Full));
        let seen = one.until("state:unavailable").await;
        let state = state_of(seen.last().unwrap());
        assert!(state.text.starts_with("Far recorder is not reachable at http://127.0.0.1:9/: ") || state.text.starts_with("Far recorder did not answer at http://127.0.0.1:9/ within"), "{}", state.text);
        assert_eq!(state.retry_in, Some(1));
        assert_eq!(b.recorders.reach(FAR_RECORDER).last_error.as_deref(), Some(state.text.as_str()));
        assert!(b.fake.get(|s| s.connects.is_empty()));

        // A camera Milestone does not know.
        let unknown = "00000000-0000-4000-8000-000000000001";
        let mut two = Watch::join(&b.live, &key_of(unknown, Mode::Video, Size::Full));
        assert_eq!(state_of(two.until("state:error").await.last().unwrap()).text, "Milestone has no camera with this id.");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn silence_is_noticed_and_the_connection_made_again() {
        let b = bench(Limits::default()).await;
        // Nothing at all after `live`.
        b.fake.set(|s| s.does = Does::Nothing);
        let mut one = Watch::join(&b.live, &key_of(CAMERA, Mode::Video, Size::Full));
        one.next().await;
        let seen = one.until("state:connecting").await;
        assert_eq!(*state_of(seen.last().unwrap()), State { kind: Kind::Connecting, text: "Recorder sends no video for this camera. Connecting again…".into(), retry_in: Some(1) });
        b.fake.until("a second try", |s| s.connects.len() >= 2).await;
        b.fake.set(|s| s.does = Does::Stream);
        one.until("key").await;

        // A stream that goes silent in the middle.
        let before = b.fake.get(|s| s.connects.len());
        b.fake.set(|s| s.quiet = true);
        let seen = one.until("state:connecting").await;
        assert_eq!(state_of(seen.last().unwrap()).text, "Recorder stopped sending video. Connecting again…");
        b.fake.set(|s| s.quiet = false);
        let seen = one.until("key").await;
        assert!(ends_with(&seen, &["state:live", "key"]), "the decoder is not set up anew for the same stream: {:?}", words(&seen));
        assert!(b.fake.get(|s| s.connects.len()) > before);

        // The camera loses its connection: told as offline, on the same socket, and back by itself.
        one.until("delta").await;
        let before = b.fake.get(|s| s.connects.len());
        b.fake.set(|s| s.lost = true);
        let seen = one.until("state:offline").await;
        assert_eq!(*state_of(seen.last().unwrap()), State { kind: Kind::Offline, text: "The recording server has lost the connection to this camera.".into(), retry_in: None });
        let seen = one.during(fast().watchdog * 3).await;
        assert!(!seen.iter().any(|item| matches!(item, Item::Frame(_) | Item::State(_))), "{:?}", words(&seen));
        b.fake.set(|s| s.lost = false);
        let seen = one.until("key").await;
        assert!(ends_with(&seen, &["state:live", "key"]) && !words(&seen).contains(&"delta".to_string()), "{:?}", words(&seen));
        assert_eq!(b.fake.get(|s| s.connects.len()), before, "the socket was kept");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn the_limits_are_told_in_a_sentence() {
        let b = bench(Limits { max_upstreams: 2, max_viewers: 2, ..Limits::default() }).await;
        let key = key_of(CAMERA, Mode::Video, Size::Full);
        let (_one, two) = (b.live.join(&key, "ann").unwrap(), b.live.join(&key, "bob").unwrap());
        // A person counts once, however many cells or windows show the camera.
        let _again = (b.live.join(&key, "ann").unwrap(), b.live.join(&key, "ann").unwrap());
        assert_eq!(b.live.join(&key, "cy").err().unwrap(), "At most 2 people can watch the same camera at once, and that many do. Try again when one of them has closed it.");
        drop(two);
        let _two = b.live.join(&key, "cy").unwrap();
        let _tile = b.live.join(&key_of(CAMERA, Mode::Video, Size::Tile), "ann").unwrap();
        assert_eq!(b.live.join(&key_of(CAMERA, Mode::Jpeg, Size::Full), "ann").err().unwrap(), "At most 2 camera streams can be open at once, and that many are. Close one of them to see this one.");
        // The tile asks for a small stream of the camera, once, with its `live`.
        b.fake.until("both streams", |s| s.lives.len() == 2).await;
        assert_eq!(b.fake.get(|s| s.lives.iter().filter(|l| l.contains("<adaptivestreaming><resolution><widthhint>480</widthhint><heighthint>270</heighthint></resolution></adaptivestreaming>")).count()), 1);
        // The settings can change the limits.
        b.store.set_setting("liveMaxStreams", "3");
        b.store.set_setting("liveMaxViewers", "nonsense");
        let other = Live::new(b.live.conn.clone(), b.recorders.clone(), b.store.clone());
        assert_eq!((other.limits.max_upstreams, other.limits.max_viewers), (3, 8));
    }

    type Socket = tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<TcpStream>>;

    /// The next message that is text or a picture, as (JSON, picture).
    async fn message(ws: &mut Socket) -> (Value, Vec<u8>) {
        use tokio_tungstenite::tungstenite::Message as Sent;
        loop {
            match tokio::time::timeout(Duration::from_secs(8), ws.next()).await.expect("nothing came for 8 seconds").expect("closed").unwrap() {
                Sent::Text(text) => return (serde_json::from_str(text.as_str()).unwrap(), vec![]),
                Sent::Binary(bytes) => return (Value::Null, bytes.to_vec()),
                _ => {}
            }
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn the_websocket_carries_it_all_to_a_browser() {
        use axum::extract::{Path, Query, State as Hub};
        use tokio_tungstenite::tungstenite::client::IntoClientRequest;
        use tokio_tungstenite::tungstenite::{Error as WsError, Message as Sent};

        let b = bench(Limits::default()).await;
        let route = |Hub(live): Hub<Arc<Live>>, Path(camera): Path<String>, Query(q): Query<HashMap<String, String>>, headers: HeaderMap, ws: WebSocketUpgrade| async move { upgrade(live, "tester".into(), &camera, q.get("size").map(String::as_str), &headers, false, Arc::new(|| Box::pin(async { true })), ws) };
        let app = axum::Router::new().route("/api/live/{camera}", axum::routing::get(route)).with_state(b.live.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let at = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await });

        // A page of another site, an id that is none, a size that is none: no WebSocket.
        let refused = |path: String, origin: Option<&'static str>| async move {
            let mut request = format!("ws://{at}{path}").into_client_request().unwrap();
            if let Some(origin) = origin {
                request.headers_mut().insert("Origin", origin.parse().unwrap());
            }
            match tokio_tungstenite::connect_async(request).await {
                Err(WsError::Http(response)) => (response.status().as_u16(), String::from_utf8_lossy(response.body().as_deref().unwrap_or_default()).to_string()),
                other => panic!("not refused: {:?}", other.map(|_| ())),
            }
        };
        assert_eq!(refused(format!("/api/live/{CAMERA}"), Some("https://evil.example")).await, (403, "{\"error\":\"This request did not come from the page of this service\"}".into()));
        assert_eq!(refused("/api/live/not-a-camera".into(), None).await.0, 400);
        assert_eq!(refused(format!("/api/live/{CAMERA}?size=huge"), None).await.0, 400);
        assert!(b.fake.get(|s| s.connects.is_empty()) && b.store.audit_page("Live view", 0, 10).0.is_empty());

        // The page of this service.
        let mut request = format!("ws://{at}/api/live/{CAMERA}?size=tile").into_client_request().unwrap();
        request.headers_mut().insert("Origin", format!("http://{at}").parse().unwrap());
        let (mut ws, _) = tokio_tungstenite::connect_async(request).await.unwrap();
        assert_eq!(message(&mut ws).await.0, json!({ "type": "state", "state": "connecting", "text": CONNECTING, "retryIn": null }));
        let mut order = vec![];
        let (config, key) = loop {
            let (text, picture) = message(&mut ws).await;
            assert!(picture.is_empty(), "a picture before the decoder was set up");
            order.push(if text["type"] == "state" { format!("state:{}", text["state"].as_str().unwrap()) } else { text["type"].as_str().unwrap().to_string() });
            if text["type"] == "config" {
                break (text, message(&mut ws).await.1);
            }
        };
        order.retain(|w| w != "status");
        assert_eq!(order, ["state:connecting", "state:live", "config"]);
        assert_eq!((config["codec"].as_str(), config["kind"].as_str(), config["width"].as_u64(), config["height"].as_u64()), (Some("avc1.640028"), Some("h264"), Some(1280), Some(720)));
        let generation = config["generation"].as_u64().unwrap() as u32;
        assert_eq!(key[..16], [&[VIDEO, 1, 0, 0][..], &generation.to_be_bytes(), &REAL_TIME.to_be_bytes()].concat()[..]);
        assert_eq!(key[16..], h264_key(1280, 720, 400)[..]);
        assert!(b.fake.get(|s| s.lives[0].contains("<widthhint>480</widthhint>")));

        // The browser cannot decode this: pictures instead, from a connection of their own.
        // What is not understood on the way is ignored.
        for text in ["not json", "{\"type\":\"nonsense\"}", "{\"type\":\"mode\",\"want\":\"jpeg\"}"] {
            ws.send(Sent::Text(text.into())).await.unwrap();
        }
        let why = loop {
            let (text, _) = message(&mut ws).await;
            if text["type"] == "state" && text["state"] == "connecting" {
                break text;
            }
        };
        assert_eq!(why["text"], PICTURES_ASKED);
        let (pictures, picture) = loop {
            let (text, picture) = message(&mut ws).await;
            assert!(picture.is_empty(), "no picture between asking for pictures and their set-up");
            if text["type"] == "config" {
                break (text, message(&mut ws).await.1);
            }
        };
        assert_eq!((pictures["codec"].as_str(), pictures["kind"].as_str(), pictures["width"].as_u64(), pictures["height"].as_u64(), &pictures["description"]), (Some("jpeg"), Some("jpeg"), Some(640), Some(360), &Value::Null));
        let second = pictures["generation"].as_u64().unwrap() as u32;
        assert!(second > generation, "a number the browser has not seen");
        assert_eq!(picture[..8], [&[JPEG, 1, 0, 0][..], &second.to_be_bytes()].concat()[..]);
        assert_eq!(picture[16..], jpeg(640, 360, 300)[..]);
        let connect = b.fake.get(|s| s.connects.last().unwrap().clone());
        assert!(connect.contains("<alwaysstdjpeg>yes</alwaysstdjpeg><transcode><allframes>yes</allframes><width>640</width><height>640</height><keepaspectratio>yes</keepaspectratio>"));

        // Closing it ends the watching: both connections go, and the activity says who watched what:
        // one entry for the start, none for the end of a look this short.
        ws.close(None).await.unwrap();
        drop(ws);
        b.fake.until("the connections to close", |s| s.open == 0).await;
        tokio::time::sleep(Duration::from_millis(300)).await;
        let entries = b.store.audit_page("Live view", 0, 10).0;
        assert_eq!(entries.iter().map(|e| (e.user.as_str(), e.action.as_str(), e.detail.as_str())).collect::<Vec<_>>(), [("tester", "Live view started", "Front door")]);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_camera_no_browser_can_play_is_shown_as_pictures_by_itself() {
        let b = bench(Limits::default()).await;
        b.fake.set(|s| s.does = Does::Mpeg4);
        // Directly at the hub: the stream says that it cannot be shown, to who watches and who joins.
        let key = key_of(CAMERA, Mode::Video, Size::Full);
        let mut one = Watch::join(&b.live, &key);
        let seen = one.until("fallback").await;
        let Some(Item::Fallback(why)) = seen.last() else { panic!("no reason") };
        assert_eq!(why, "This camera sends its video as a format of its own (0x0004), which a browser cannot play. Showing pictures converted by the recording server instead.");
        assert!(!seen.iter().any(|item| matches!(item, Item::Frame(_) | Item::Config(_))));
        assert_eq!(b.live.pictures_only(CAMERA).as_deref(), Some(why.as_str()));
        assert_eq!(words(&b.live.join(&key, "ann").unwrap().first), ["fallback"]);
        drop(one);

        // Through the WebSocket: the browser is told why and gets pictures without asking.
        let live = b.live.clone();
        let route = move |headers: HeaderMap, ws: WebSocketUpgrade| async move { upgrade(live, "tester".into(), CAMERA, None, &headers, false, Arc::new(|| Box::pin(async { true })), ws) };
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let at = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, axum::Router::new().route("/live", axum::routing::get(route))).await });
        let (mut ws, _) = tokio_tungstenite::connect_async(format!("ws://{at}/live")).await.unwrap();
        let mut texts = vec![];
        let picture = loop {
            let (text, picture) = message(&mut ws).await;
            if !picture.is_empty() {
                break picture;
            }
            texts.push(text);
        };
        assert_eq!((picture[0], picture[1]), (JPEG, 1));
        assert!(texts.iter().any(|t| t["type"] == "state" && t["state"] == "connecting" && t["text"] == why.as_str()), "{texts:?}");
        assert_eq!(texts.last().unwrap()["codec"], "jpeg");
        assert!(b.fake.get(|s| s.connects.last().unwrap().contains("<alwaysstdjpeg>yes</alwaysstdjpeg>")));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn pictures_go_on_while_milestone_does_not_say_whether_the_viewer_still_may_and_the_stop_of_the_service_ends_the_socket() {
        use tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode;
        use tokio_tungstenite::tungstenite::Message as Sent;
        let b = bench(Limits::default()).await;
        // Every ping begins a question whether the viewer still may. A ping every 100 ms: the
        // socket lets a browser be silent for 300 ms, room enough for a test starved of the CPU.
        let live = Live::with(b.live.conn.clone(), b.recorders.clone(), b.store.clone(), Limits::default(), Pace { ping: Duration::from_millis(100), ..fast() });
        let hub = live.clone();
        // Whether the viewer still may is never answered. A name of its own finds its lines in the log.
        const WHO: &str = "unanswered-viewer";
        let route = move |headers: HeaderMap, ws: WebSocketUpgrade| async move { upgrade(hub, WHO.into(), CAMERA, None, &headers, false, Arc::new(|| Box::pin(std::future::pending::<bool>())), ws) };
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let at = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, axum::Router::new().route("/live", axum::routing::get(route))).await });
        let (mut ws, _) = tokio_tungstenite::connect_async(format!("ws://{at}/live")).await.unwrap();
        let lines = || crate::log::seen().into_iter().filter(|l| l.contains(&format!("user={WHO}"))).collect::<Vec<_>>();
        // Counted in what happens, not in time: the pings after the first picture (each one a
        // question without an answer), and the pictures after the third of them. Reading answers the pings.
        let (mut pictures, mut pings, mut late) = (0u32, 0u32, 0u32);
        let began = Instant::now();
        while pings < 4 || late < 5 {
            assert!(began.elapsed() < Duration::from_secs(30), "pictures {pictures}, pings {pings}, pictures after the third ping {late}; {:?}", lines());
            match tokio::time::timeout(Duration::from_secs(8), ws.next()).await {
                Ok(Some(Ok(Sent::Ping(_)))) if pictures > 0 => pings += 1,
                Ok(Some(Ok(Sent::Binary(_)))) => {
                    pictures += 1;
                    late += (pings >= 3) as u32;
                }
                Ok(Some(Ok(_))) => {}
                other => panic!("the socket ended after {pictures} pictures and {pings} pings: {other:?}; {:?}", lines()),
            }
        }
        assert!(!lines().iter().any(|l| l.contains("the browser no longer answers")), "{:?}", lines());
        // The answer to the last ping goes out, and the service reads it, before the stop: a pong
        // written to a socket the service has closed makes Windows drop what is still to be read,
        // the frame that closes it among it.
        let mut owed = true;
        loop {
            use futures::SinkExt;
            if owed {
                ws.flush().await.unwrap();
            }
            match tokio::time::timeout(Duration::from_secs(8), ws.next()).await {
                Ok(Some(Ok(Sent::Ping(_)))) => owed = true,
                // A picture after the answer went out: the service had time to read it.
                Ok(Some(Ok(Sent::Binary(_)))) if !owed => break,
                Ok(Some(Ok(_))) => owed = false,
                other => panic!("the socket ended before the stop: {other:?}; {:?}", lines()),
            }
        }

        // The service stops: the socket ends by itself, with the code for going away, and its end is in the log.
        assert_eq!(live.close_all(Duration::from_secs(5)).await, 0);
        let closed = loop {
            match tokio::time::timeout(Duration::from_secs(5), ws.next()).await.expect("the socket is closed") {
                Some(Ok(Sent::Close(frame))) => break frame.map(|f| f.code),
                Some(Ok(_)) => {}
                other => panic!("closed without a word: {other:?}"),
            }
        };
        assert_eq!(closed, Some(CloseCode::Away));
        assert!(lines().iter().any(|line| line.contains("live socket closed") && line.contains(&format!("camera={CAMERA}")) && line.contains("reason=\"the service is stopping\"")), "{:?}", lines());
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_camera_milestone_is_slow_to_find_holds_up_no_other_and_is_asked_for_once() {
        let b = bench(Limits::default()).await;
        // Milestone takes its time for the hardware of the far camera.
        b.fake.set(|s| s.late = Some((FAR_HARDWARE, Duration::from_millis(1500))));
        let slow = |live: Arc<Live>| tokio::spawn(async move { live.place(FAR_CAMERA).await.map(|p| p.name).map_err(|(_, text)| text) });
        let (one, two) = (slow(b.live.clone()), slow(b.live.clone()));
        b.fake.until("the far camera is asked for", |s| !s.looked_up.is_empty()).await;
        assert_eq!(b.live.place(CAMERA).await.map(|p| p.name).map_err(|(_, text)| text).unwrap(), "Front door");
        b.live.forget(CAMERA);
        assert!(!one.is_finished() && !two.is_finished(), "another camera waited for the slow one");
        assert_eq!((one.await.unwrap().unwrap(), two.await.unwrap().unwrap()), ("Far camera".to_string(), "Far camera".to_string()));
        assert_eq!(b.fake.get(|s| s.looked_up.iter().filter(|id| *id == FAR_CAMERA).count()), 1, "who waits for the same camera takes the same answer");

        // Who waits gives up in time; the question goes on, and its answer serves the next.
        let hasty = Live::with(b.live.conn.clone(), b.recorders.clone(), b.store.clone(), Limits::default(), Pace { place: Duration::from_millis(200), ..fast() });
        assert_eq!(hasty.place(FAR_CAMERA).await.map(|p| p.name).map_err(|(_, text)| text).unwrap_err(), "Milestone did not say in time where this camera is recorded.");
        let began = Instant::now();
        while hasty.place(FAR_CAMERA).await.map(|p| p.name).ok().as_deref() != Some("Far camera") {
            assert!(began.elapsed() < Duration::from_secs(8), "the answer never came");
        }
        assert_eq!(b.fake.get(|s| s.looked_up.iter().filter(|id| *id == FAR_CAMERA).count()), 2);
        // A camera Milestone does not have is said as such, not as a failed request.
        assert_eq!(b.live.place("00000000-0000-0000-0000-00000000dead").await.map(|p| p.name).map_err(|(_, text)| text).unwrap_err(), NO_SUCH_CAMERA);
    }
}
