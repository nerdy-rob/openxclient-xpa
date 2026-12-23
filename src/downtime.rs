//! Downtime of cameras: when each camera was down and for how long, as the service saw it. Milestone
//! keeps no such history the service can read on every version (its system log needs 2026 R1 and the
//! API Gateway), so the service writes its own from the rounds of the system status (`sysstatus.rs`),
//! which go on once a minute while nobody looks. Nothing is asked of Milestone for it and nothing is
//! written there. An outage is a row of the table `downtime`: it begins at the first round that saw the
//! camera down and ends at the first that saw it otherwise. Kept 90 days.

use std::collections::HashMap;
use std::sync::Arc;

use axum::extract::{Query, State};
use axum::response::{IntoResponse, Response};
use axum::{Extension, Json};
use chrono::Utc;
use serde::Serialize;
use serde_json::{json, Value};

use crate::api::{AppState, Me};
use crate::sysstatus::{CamState, DeviceRow, RECORDER_DOWN, UNWATCHED_EVERY};

/// Outages that ended longer ago than this are forgotten.
pub const KEEP_DAYS: i64 = 90;
/// A round older than this is no reading of now (the service could not reach Milestone).
const STALE_MS: i64 = 3 * 60_000;
/// Readings further apart than this left a gap: outages open across it end where it began, as cut.
const GAP_MS: i64 = 5 * 60_000;
/// When the service last saw the cameras, in milliseconds: where an outage open at a start ends.
const SEEN: &str = "downtime.seen";
/// Since when the service follows the downtime, in milliseconds.
const SINCE: &str = "downtime.since";
/// The most outages one request or report reads.
pub const READ_AT_MOST: usize = 20_000;
/// The most outages one answer of the page lists.
const LISTED_AT_MOST: usize = 200;

/// One outage of a camera. Times in milliseconds; `ended` None while it lasts.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Outage {
    pub camera: String,
    pub name: String,
    pub recorder: String,
    pub reason: String,
    pub began: i64,
    pub ended: Option<i64>,
    /// The service did not see the end: it was stopped or could not reach Milestone meanwhile.
    pub cut: bool,
}

/// Whether a camera counts as down: switched on, and without video or with its recording server away.
/// A disabled or unlicensed camera is not down; neither is one whose state is not known for another
/// reason (no token of the service, no status yet).
pub fn is_down(row: &DeviceRow) -> bool {
    row.enabled && (row.state == CamState::Offline || (row.state == CamState::Unknown && row.reason == RECORDER_DOWN))
}

/// What one reading changes: the outages that begin, and the ids of the open ones that end (their camera
/// is up, switched off or gone). `open` holds the open outages by camera id in small letters.
pub fn changes(open: &HashMap<String, i64>, rows: &[DeviceRow], now: i64) -> (Vec<Outage>, Vec<i64>) {
    let mut down: HashMap<String, &DeviceRow> = HashMap::new();
    for r in rows.iter().filter(|r| is_down(r)) {
        down.insert(r.id.to_lowercase(), r);
    }
    let begin = down
        .iter()
        .filter(|(id, _)| !open.contains_key(*id))
        .map(|(id, r)| Outage { camera: id.clone(), name: r.name.clone(), recorder: r.recorder_name.clone(), reason: r.reason.clone(), began: now, ended: None, cut: false })
        .collect();
    let end = open.iter().filter(|(id, _)| !down.contains_key(*id)).map(|(_, row)| *row).collect();
    (begin, end)
}

/// The downtime of one camera within a span.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Sum {
    pub camera: String,
    pub name: String,
    pub recorder: String,
    pub outages: usize,
    /// Milliseconds down within the span.
    pub down_ms: i64,
    pub longest_ms: i64,
    pub last_began: i64,
    pub down_now: bool,
    pub reason: String,
}

/// The outages summed per camera within `from` to `to`, most downtime first, then by name.
pub fn sums(outages: &[Outage], from: i64, to: i64) -> Vec<Sum> {
    let mut by: HashMap<&str, Sum> = HashMap::new();
    for o in outages {
        let (a, b) = (o.began.max(from), o.ended.unwrap_or(to).min(to));
        if b < a {
            continue;
        }
        let s = by.entry(&o.camera).or_insert_with(|| Sum { camera: o.camera.clone(), name: o.name.clone(), recorder: o.recorder.clone(), outages: 0, down_ms: 0, longest_ms: 0, last_began: 0, down_now: false, reason: String::new() });
        s.outages += 1;
        s.down_ms = s.down_ms.saturating_add(b - a);
        s.longest_ms = s.longest_ms.max(b - a);
        if o.began >= s.last_began {
            s.last_began = o.began;
            s.name = o.name.clone();
            s.recorder = o.recorder.clone();
            s.reason = o.reason.clone();
        }
        s.down_now |= o.ended.is_none();
    }
    let mut all: Vec<Sum> = by.into_values().collect();
    all.sort_by(|a, b| b.down_ms.cmp(&a.down_ms).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())));
    all
}

/// Ends the open outages at `at` as cut: the service did not see the cameras in between.
fn cut_open(app: &AppState, at: i64) {
    for (id, _) in app.store.open_outages() {
        let _ = app.store.try_end_outage(id, at, true);
    }
}

/// The background work: one reading a minute of what the rounds of the system status saw.
pub async fn run(app: Arc<AppState>) {
    let now = Utc::now().timestamp_millis();
    if app.store.setting(SINCE).is_none() {
        let _ = app.store.try_set_setting(SINCE, &now.to_string());
    }
    // Outages open at the stop end where the service last saw the cameras.
    let mut seen: Option<i64> = app.store.setting(SEEN).and_then(|s| s.parse().ok());
    let open = app.store.open_outages().len();
    if open > 0 {
        cut_open(&app, seen.unwrap_or(now).min(now));
        crate::info!("camera outages open at the last stop were ended where the service last saw them {}", crate::log::kv("outages", &open.to_string()));
    }
    let mut tidied = 0i64;
    loop {
        tokio::time::sleep(UNWATCHED_EVERY).await;
        let now = Utc::now().timestamp_millis();
        if now - tidied > 3_600_000 {
            app.store.forget_outages_before(now - KEEP_DAYS * 86_400_000);
            tidied = now;
        }
        let Some(at) = app.sysstatus.checked_at().map(|t| t.timestamp_millis()).filter(|at| now - at <= STALE_MS) else {
            crate::log::trouble("downtime", "reading", "the downtime of cameras is not followed: the system status has no current round");
            continue;
        };
        crate::log::recovered("downtime", "reading", "following the downtime of cameras");
        if let Some(last) = seen.filter(|last| at - last > GAP_MS) {
            cut_open(&app, last);
        }
        let rows: Vec<DeviceRow> = app.sysstatus.report(None).into_iter().map(|(r, _)| r).collect();
        let open: HashMap<String, i64> = app.store.open_outages().into_iter().map(|(id, camera)| (camera, id)).collect();
        let (begin, end) = changes(&open, &rows, at);
        for o in &begin {
            if app.store.try_begin_outage(o).is_ok() {
                crate::info!("camera down {} {} {}", crate::log::kv("camera", &o.name), crate::log::kv("server", &o.recorder), crate::log::kv("reason", &o.reason));
            }
        }
        for id in &end {
            if app.store.try_end_outage(*id, at, false).is_ok() {
                let camera = open.iter().find(|(_, row)| *row == id).map(|(c, _)| c.as_str()).unwrap_or_default();
                let name = rows.iter().find(|r| r.id.eq_ignore_ascii_case(camera)).map(|r| r.name.as_str()).unwrap_or(camera);
                crate::info!("camera back {}", crate::log::kv("camera", name));
            }
        }
        if app.store.try_set_setting(SEEN, &at.to_string()).is_ok() {
            seen = Some(at);
        }
    }
}

/// How many days back a span asked for goes: 1, 7, 30 or 90.
fn days(q: &HashMap<String, String>) -> Result<i64, &'static str> {
    match q.get("days").map(String::as_str) {
        None | Some("7") => Ok(7),
        Some("1") => Ok(1),
        Some("30") => Ok(30),
        Some("90") => Ok(90),
        _ => Err("The downtime is shown for 1, 7, 30 or 90 days"),
    }
}

/// The outages of a span that the user may see: `seen` None is everything.
fn read(app: &AppState, from: i64, seen: Option<&crate::milestone::Visible>) -> Vec<Outage> {
    app.store.outages_since(from, READ_AT_MOST).into_iter().filter(|o| seen.is_none_or(|s| s.cameras.contains(&o.camera))).collect()
}

/// `GET /api/status/downtime?days=1|7|30|90`: per camera the user may see, its downtime within the
/// span (most first), and the newest outages. `since` is when the service began to follow it.
pub async fn get(State(app): State<Arc<AppState>>, Extension(me): Extension<Me>, Query(q): Query<HashMap<String, String>>) -> Response {
    let days = match days(&q) {
        Ok(d) => d,
        Err(said) => return (axum::http::StatusCode::BAD_REQUEST, Json(json!({ "error": said }))).into_response(),
    };
    let seen = me.sees(&app, false).await;
    let now = Utc::now().timestamp_millis();
    let from = now - days * 86_400_000;
    let outages = read(&app, from, seen.as_deref());
    Json(answer(&outages, from, now, app.store.setting(SINCE).and_then(|s| s.parse().ok()))).into_response()
}

fn answer(outages: &[Outage], from: i64, now: i64, since: Option<i64>) -> Value {
    let mut newest: Vec<&Outage> = outages.iter().collect();
    newest.sort_by_key(|o| std::cmp::Reverse(o.began));
    newest.truncate(LISTED_AT_MOST);
    json!({ "from": from, "to": now, "since": since, "cameras": sums(outages, from, now), "outages": newest, "more": outages.len() > LISTED_AT_MOST })
}

/// The rows of the CSV report "Camera downtime": every outage of the last 30 days, oldest first.
pub fn report_rows(app: &AppState) -> Vec<Vec<String>> {
    let now = Utc::now().timestamp_millis();
    rows_of(&read(app, now - 30 * 86_400_000, None), now)
}

fn rows_of(outages: &[Outage], now: i64) -> Vec<Vec<String>> {
    let mut rows = vec![["Camera", "Recording server", "Down from", "Back at", "Minutes down", "Why", "Note"].iter().map(|c| c.to_string()).collect::<Vec<_>>()];
    for o in outages {
        let minutes = (o.ended.unwrap_or(now) - o.began).max(0) as f64 / 60_000.0;
        let note = match (o.ended, o.cut) {
            (None, _) => "Still down",
            (Some(_), true) => "The service did not see the end: it was stopped or could not reach Milestone",
            _ => "",
        };
        rows.push(vec![o.name.clone(), o.recorder.clone(), crate::models::moment(o.began), o.ended.map(crate::models::moment).unwrap_or_default(), format!("{minutes:.0}"), o.reason.clone(), note.into()]);
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(id: &str, state: CamState, reason: &str) -> DeviceRow {
        DeviceRow { id: id.into(), name: format!("Camera {id}"), recorder_name: "Recorder".into(), enabled: true, state, reason: reason.into(), ..DeviceRow::default() }
    }

    #[test]
    fn a_camera_offline_or_behind_a_silent_recording_server_is_down_and_nothing_else_is() {
        assert!(is_down(&row("a", CamState::Offline, "No connection to the camera")));
        assert!(is_down(&row("a", CamState::Unknown, RECORDER_DOWN)));
        assert!(!is_down(&row("a", CamState::Unknown, "No status yet")));
        assert!(!is_down(&row("a", CamState::Online, "")));
        assert!(!is_down(&row("a", CamState::Unlicensed, "Not licensed")));
        assert!(!is_down(&DeviceRow { enabled: false, ..row("a", CamState::Offline, "") }));
    }

    #[test]
    fn an_outage_begins_when_a_camera_goes_down_and_ends_when_it_is_up_switched_off_or_gone() {
        let rows = [row("A", CamState::Offline, "No connection to the camera"), row("b", CamState::Online, ""), row("c", CamState::Offline, "Not started")];
        let open: HashMap<String, i64> = [("b".to_string(), 1), ("c".to_string(), 2), ("gone".to_string(), 3)].into();
        let (begin, mut end) = changes(&open, &rows, 1000);
        assert_eq!(begin.len(), 1);
        assert_eq!((begin[0].camera.as_str(), begin[0].began, begin[0].reason.as_str()), ("a", 1000, "No connection to the camera"));
        end.sort();
        assert_eq!(end, vec![1, 3]);
    }

    #[test]
    fn downtime_is_summed_per_camera_within_the_span_most_first() {
        let o = |camera: &str, began: i64, ended: Option<i64>| Outage { camera: camera.into(), name: camera.to_uppercase(), recorder: "R".into(), reason: "why".into(), began, ended, cut: false };
        let all = [o("a", 0, Some(500)), o("a", 600, Some(700)), o("b", 800, None), o("c", 10, Some(50))];
        let s = sums(&all, 100, 1000);
        assert_eq!(s.iter().map(|s| (s.camera.as_str(), s.down_ms, s.outages)).collect::<Vec<_>>(), vec![("a", 500, 2), ("b", 200, 1)]);
        assert_eq!(s[0].longest_ms, 400);
        assert!(s[1].down_now && !s[0].down_now);
    }

    #[test]
    fn the_report_says_an_outage_still_lasting_and_one_whose_end_was_not_seen() {
        let o = |ended: Option<i64>, cut: bool| Outage { camera: "a".into(), name: "Gate".into(), recorder: "R".into(), reason: "why".into(), began: 0, ended, cut };
        let rows = rows_of(&[o(Some(120_000), false), o(None, false), o(Some(60_000), true)], 180_000);
        assert_eq!(rows.len(), 4);
        assert_eq!((rows[1][4].as_str(), rows[1][6].as_str()), ("2", ""));
        assert_eq!((rows[2][4].as_str(), rows[2][6].as_str()), ("3", "Still down"));
        assert!(rows[3][6].starts_with("The service did not see the end"));
    }

    #[test]
    fn the_span_is_one_of_four_lengths() {
        let q = |v: &str| [("days".to_string(), v.to_string())].into_iter().collect::<HashMap<_, _>>();
        assert_eq!(days(&HashMap::new()), Ok(7));
        assert_eq!(days(&q("30")), Ok(30));
        assert!(days(&q("2")).is_err());
    }
}
