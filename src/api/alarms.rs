//! Alarms of Milestone (the Alarm Manager): the open ones of who is signed in, what changed since
//! a moment, one alarm with its history, and acknowledging, holding, closing, assigning (to whom:
//! `assignees.rs`), changing the priority and commenting. Every call goes out with the signed-in user's own login, so Milestone decides
//! which alarms they see and may change. What all share and is configuration (the states, the
//! priorities, the alarm definitions with their related cameras, the reasons for closing) is
//! read with the service's login and kept a few minutes; the cameras of an alarm are filtered to
//! what the user may see (`Me::sees`).

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::extract::{Path, Query, State};
use axum::http::{Method, StatusCode};
use axum::{Extension, Json};
use chrono::{DateTime, SecondsFormat, Utc};
use serde::Deserialize;
use serde_json::{json, Value};
use uuid::Uuid;

use super::{bad, fail, not_too_often, said, ApiError, App, Me, R};
use crate::milestone::{Milestone, MsError, Visible};
use crate::models::cut;

/// The most alarms one list holds (Milestone takes 1 to 2000 a page; measured on 2026 R2).
const LIST_AT_MOST: u32 = 1000;
/// The most changed alarms one reading of the changes brings; the next reading goes on from the last.
const CHANGES_AT_MOST: u32 = 500;
/// How often a user may ask in a minute: the page asks for the changes every 5 s, for a whole list
/// when the filter changes, and for one alarm when it is opened.
const LISTS_A_MINUTE: u32 = 20;
const CHANGES_A_MINUTE: u32 = 30;
pub(super) const DETAILS_A_MINUTE: u32 = 60;
const ACTS_A_MINUTE: u32 = 30;
/// The most alarms one request changes, and the longest comment and reason.
pub(crate) const ACT_AT_MOST: usize = 100;
pub(crate) const COMMENT_AT_MOST: usize = 1000;
const REASON_AT_MOST: usize = 200;
/// The changes are read from a little before the last change seen: two changes in the same
/// moment, one of them written a little later, are both read. The page takes an alarm twice as once.
const OVERLAP: Duration = Duration::from_secs(2);
/// How long the states, priorities, definitions and reasons are kept, and after a failed reading.
const BOOK_FOR: Duration = Duration::from_secs(300);
const BOOK_RETRY: Duration = Duration::from_secs(15);
const ZERO: &str = "00000000-0000-0000-0000-000000000000";

pub(crate) const NOT_ALLOWED: &str = "Milestone does not allow you to see alarms.";
pub(crate) const NOT_THIS_ONE: &str = "Milestone does not allow you to see this alarm.";
pub(crate) const NO_ALARMS: &str = "Milestone does not offer alarms here: the Alarm Manager is not part of its licence, or the alarm service does not run.";

/// The built-in states an action sets, by their level (New is 1; the levels are the same on every
/// system, the ids are not).
const IN_PROGRESS: u64 = 4;
const ON_HOLD: u64 = 9;
const CLOSED: u64 = 11;

/// What a list may be filtered by, as the filter of Milestone (`state.level`, measured on 2026 R2:
/// `lt:` and a plain number work, `eq:` does not).
fn state_filter(asked: &str) -> Result<&'static str, ApiError> {
    Ok(match asked {
        "open" => "state.level=lt:11",
        "new" => "state.level=1",
        "inprogress" => "state.level=4",
        "onhold" => "state.level=9",
        "closed" => "state.level=11",
        _ => return Err(bad("This is not a state alarms can be filtered by")),
    })
}

fn alarm_id(id: &str) -> Result<String, ApiError> {
    Uuid::parse_str(id.trim()).map(|id| id.to_string()).map_err(|_| bad("This is not the id of an alarm"))
}

/// A moment as Milestone takes it in a filter: in single quotes, UTC, with milliseconds.
fn quoted(t: DateTime<Utc>) -> String {
    format!("'{}'", t.to_rfc3339_opts(SecondsFormat::Millis, true))
}

/// What the page sends back as `since`: a moment it was given by the service.
fn since_moment(since: &str) -> Result<DateTime<Utc>, ApiError> {
    let t = DateTime::parse_from_rfc3339(since.trim()).map_err(|_| bad("This is not a moment the changes of alarms can be read from"))?.with_timezone(&Utc);
    if t.timestamp() < 946_684_800 || t > Utc::now() + chrono::Duration::days(1) {
        return Err(bad("This is not a moment the changes of alarms can be read from"));
    }
    Ok(t)
}

/// The filter for `since`: read from a little before it.
fn since_filter(since: &str) -> Result<String, ApiError> {
    Ok(quoted(since_moment(since)? - chrono::Duration::from_std(OVERLAP).unwrap_or_default()))
}

/// What a reading of one alarm answers when Milestone does not give it: measured on 2026 R2, an
/// alarm the user may not see is a 403 (with an empty body), not a 404.
pub(super) fn not_this_one(e: MsError) -> ApiError {
    match e.status {
        Some(404) => super::not_found("This alarm"),
        Some(403) | Some(401) if e.retry_in().is_none() => fail(StatusCode::FORBIDDEN, NOT_THIS_ONE),
        _ => e.into(),
    }
}

/// What a list answers when Milestone does not give it.
fn unreadable(e: MsError) -> ApiError {
    match e.status {
        Some(403) | Some(401) if e.retry_in().is_none() => fail(StatusCode::FORBIDDEN, NOT_ALLOWED),
        Some(404) => fail(StatusCode::NOT_FOUND, NO_ALARMS),
        _ => e.into(),
    }
}

// ---------- what all share: states, priorities, definitions, reasons for closing

#[derive(Default, Debug)]
pub(crate) struct Definition {
    /// The related cameras (lower case), without maps and other items.
    cameras: Vec<String>,
    reason: bool,
    comment: bool,
    /// Administrators are among the people its alarms may be assigned to.
    admins: bool,
}

#[derive(Default, Debug)]
pub(crate) struct Book {
    /// (level, id, name) of every state and every priority.
    states: Vec<(u64, String, String)>,
    priorities: Vec<(u64, String, String)>,
    /// By the id of the definition, lower case.
    definitions: HashMap<String, Definition>,
    /// The reasons for closing, when Milestone has them switched on.
    reasons: Option<Vec<String>>,
}

impl Book {
    fn state(&self, level: u64) -> Option<&str> {
        self.states.iter().find(|(l, ..)| *l == level).map(|(_, id, _)| id.as_str())
    }

    pub(super) fn assignable_to_admins(&self, definition: Option<&str>) -> bool {
        definition.and_then(|id| self.definitions.get(id)).is_some_and(|d| d.admins)
    }

    fn name_of(list: &[(u64, String, String)], level: u64) -> Option<String> {
        list.iter().find(|(l, ..)| *l == level).map(|(.., name)| name.clone())
    }
}

/// The level, id and name of each entry of `alarmStates` / `alarmPriorities`.
fn levels(v: &Value) -> Vec<(u64, String, String)> {
    v["array"].as_array().map(|a| a.iter().filter_map(|s| Some((s["level"].as_u64()?, s["id"].as_str()?.to_lowercase(), s["name"].as_str().unwrap_or("").to_string()))).collect()).unwrap_or_default()
}

/// The definitions by their id: the related cameras and what closing asks for.
fn definitions(v: &Value) -> HashMap<String, Definition> {
    let flag = |d: &Value, key: &str| d[key].as_bool().unwrap_or_else(|| d[key].as_str().is_some_and(|s| s.eq_ignore_ascii_case("true")));
    v["array"].as_array().map(|a| a.iter().filter_map(|d| {
        let cameras = d["relatedCameraList"].as_array().map(|l| l.iter().filter(|c| c["type"] == "cameras").filter_map(|c| c["id"].as_str()).map(str::to_lowercase).filter(|id| id != ZERO).collect()).unwrap_or_default();
        Some((d["id"].as_str()?.to_lowercase(), Definition { cameras, reason: flag(d, "requireReasonOnClose"), comment: flag(d, "requireCommentOnClose"), admins: flag(d, "assignableToAdmins") }))
    }).collect()).unwrap_or_default()
}

/// `alarmCloseReasons`: `{"data":{"enabled":false,"reasons":[]}}` on 2026 R2.
fn reasons(v: &Value) -> Option<Vec<String>> {
    let data = if v["data"].is_object() { &v["data"] } else { v };
    data["enabled"].as_bool().filter(|on| *on).map(|_| data["reasons"].as_array().map(|r| r.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default())
}

/// The book one login read: the last one read (when, whether all of it could be read),
/// and the one reading that may run at a time.
#[derive(Default)]
struct Shelf {
    kept: std::sync::Mutex<Option<(Instant, bool, Arc<Book>)>>,
    reading: Arc<tokio::sync::Mutex<()>>,
}

/// By the login that read it (`login_key`: management server and user), as the kept lists of `rules.rs`.
static BOOKS: std::sync::LazyLock<std::sync::Mutex<HashMap<String, Arc<Shelf>>>> = std::sync::LazyLock::new(Default::default);

/// The book of the management server, read with the service's login (with the user's own when
/// the service is not connected) and kept for five minutes. What cannot be read is empty.
pub(super) async fn book(app: &App, me: &Me) -> Arc<Book> {
    let client: Arc<Milestone> = app.conn.client().unwrap_or_else(|| me.client.clone());
    let shelf = BOOKS.lock().unwrap().entry(client.login_key()).or_default().clone();
    kept_or_read(&shelf, move || read_book(client)).await
}

/// Forgets the books of the management server at `base`, of every login: the next request reads
/// anew, and a reading that is on its way ends on a shelf nobody looks at any more.
pub(crate) fn forget_book(base: &str) {
    let of = format!("{}|", base.to_lowercase());
    BOOKS.lock().unwrap().retain(|login, _| !login.starts_with(&of));
}

/// Whether a book of the management server at `base` is kept and fresh.
pub(crate) fn keeps_book(base: &str) -> bool {
    let of = format!("{}|", base.to_lowercase());
    BOOKS.lock().unwrap().iter().any(|(login, shelf)| login.starts_with(&of) && shelf.kept.lock().unwrap().as_ref().is_some_and(|(at, _, _)| at.elapsed() < BOOK_FOR))
}

/// The names of the alarm priorities by id in small letters, from the kept book.
pub(crate) async fn priority_names(app: &App, me: &Me) -> Vec<(String, String)> {
    book(app, me).await.priorities.iter().map(|(_, id, name)| (id.clone(), name.clone())).collect()
}

/// The kept book while it is fresh. One that is old is handed out as it is while one reading
/// renews it in the background: no request waits for Milestone (four readings, each with its
/// retries) because of it, and no lock is held across a reading. Before the first book of a
/// server there is nothing to hand out, and a book whose reading failed in part is no answer
/// (a change of an alarm would be refused by it although Milestone answers again): then the
/// requests wait for the one reading. A failed book is kept `BOOK_RETRY` so a Milestone that
/// does not answer is not asked by every request.
async fn kept_or_read<F, Fut>(shelf: &Arc<Shelf>, read: F) -> Arc<Book>
where
    F: FnOnce() -> Fut,
    Fut: std::future::Future<Output = (bool, Book)> + Send + 'static,
{
    let kept = shelf.kept.lock().unwrap().clone();
    match kept {
        Some((at, ok, book)) if at.elapsed() < if ok { BOOK_FOR } else { BOOK_RETRY } => book,
        Some((_, true, book)) => {
            if let Ok(reading) = shelf.reading.clone().try_lock_owned() {
                let (shelf, read) = (shelf.clone(), read());
                crate::log::spawn(async move {
                    let (ok, fresh) = read.await;
                    *shelf.kept.lock().unwrap() = Some((Instant::now(), ok, Arc::new(fresh)));
                    drop(reading);
                });
            }
            book
        }
        _ => {
            let _reading = shelf.reading.lock().await;
            // Read by another request while this one waited (or failed again just now).
            if let Some((_, _, book)) = shelf.kept.lock().unwrap().clone().filter(|(at, ok, _)| *ok || at.elapsed() < BOOK_RETRY) {
                return book;
            }
            let (ok, fresh) = read().await;
            let fresh = Arc::new(fresh);
            *shelf.kept.lock().unwrap() = Some((Instant::now(), ok, fresh.clone()));
            fresh
        }
    }
}

/// Reads the book: whether all of it could be read, and what could.
async fn read_book(client: Arc<Milestone>) -> (bool, Book) {
    let (states, priorities, defs, closing) = tokio::join!(client.poll("alarmStates"), client.poll("alarmPriorities"), client.poll("alarmDefinitions?size=2000"), client.poll("alarmCloseReasons"));
    let ok = states.is_ok() && priorities.is_ok() && defs.is_ok();
    for (what, e) in [("states", states.as_ref().err()), ("priorities", priorities.as_ref().err()), ("definitions", defs.as_ref().err())] {
        if let Some(e) = e {
            crate::warn!("the {what} of alarms could not be read {}", crate::log::kv("said", &e.message));
        }
    }
    let book = Book {
        states: states.as_ref().map(levels).unwrap_or_default(),
        priorities: priorities.as_ref().map(levels).unwrap_or_default(),
        definitions: defs.as_ref().map(definitions).unwrap_or_default(),
        reasons: closing.as_ref().ok().and_then(reasons),
    };
    (ok, book)
}

// ---------- an alarm as the page gets it

fn text(v: &Value) -> Value {
    match v {
        Value::String(s) => json!(s),
        Value::Object(o) => o.get("displayName").or_else(|| o.get("name")).filter(|n| n.is_string()).cloned().unwrap_or(Value::Null),
        _ => Value::Null,
    }
}

/// The cameras of an alarm: its own camera, the cameras its data refers to and the related cameras
/// of its definition, of these only what the user may see. Measured on 2026 R2: in the list an
/// alarm has its own `cameraId` and no `references`; read alone (`?include=data`) the same alarm
/// has the zero id and `references` ("cameras/<id>", the related cameras of the event's source,
/// some of them no camera at all), so the two readings can name different cameras.
fn cameras_of(a: &Value, book: &Book, seen: &Option<Arc<Visible>>) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    if let Some(own) = a["cameraId"].as_str().map(str::to_lowercase).filter(|id| id != ZERO && Uuid::parse_str(id).is_ok()) {
        out.push(own);
    }
    let referred = a["data"]["references"].as_array().into_iter().flatten().filter_map(|r| r.as_str()?.strip_prefix("cameras/")).map(str::to_lowercase);
    out.extend(referred.filter(|id| id != ZERO && Uuid::parse_str(id).is_ok()));
    if let Some(d) = definition_of(a).and_then(|id| book.definitions.get(&id)) {
        out.extend(d.cameras.iter().cloned());
    }
    let mut once = HashSet::new();
    out.retain(|id| once.insert(id.clone()) && seen.as_ref().is_none_or(|s| s.cameras.contains(id)));
    out
}

/// The definition an alarm was raised by: the first rule of its data (measured on 2026 R2: every
/// alarm of the test system named one, and its name is the alarm's).
pub(super) fn definition_of(a: &Value) -> Option<String> {
    a["data"]["rules"][0]["id"].as_str().map(str::to_lowercase)
}

fn alarm_out(a: &Value, book: &Book, seen: &Option<Arc<Visible>>) -> Value {
    json!({
        "id": a["id"].as_str().unwrap_or("").to_lowercase(), "localId": a["localId"], "name": a["name"], "message": a["message"], "source": a["sourceName"],
        "time": a["time"], "updated": a["lastUpdatedTime"],
        "priority": { "id": a["priority"]["id"].as_str().map(str::to_lowercase), "level": a["priority"]["level"], "name": a["priority"]["name"] }, "state": { "level": a["state"]["level"], "name": a["state"]["name"] },
        "assignedTo": text(&a["assignedTo"]), "cameras": cameras_of(a, book, seen),
    })
}

/// The latest `lastUpdatedTime` of a list, or `since`.
fn cursor(list: &[Value], since: Option<DateTime<Utc>>) -> Option<DateTime<Utc>> {
    list.iter().filter_map(|a| a["lastUpdatedTime"].as_str()).filter_map(|t| DateTime::parse_from_rfc3339(t).ok()).map(|t| t.with_timezone(&Utc)).chain(since).max()
}

fn listed(read: &Value) -> &[Value] {
    read["array"].as_array().map(|a| a.as_slice()).unwrap_or(&[])
}

/// `GET /api/alarms?state=open|new|inprogress|onhold|closed`: the alarms of that state the user
/// may see, newest first, at most 1000; `more` when there are further ones; `cursor` is the moment
/// to read the changes from, and `priorities` what the priority of an alarm can be changed to.
pub async fn list(State(app): State<App>, Extension(me): Extension<Me>, Query(q): Query<HashMap<String, String>>) -> R {
    let filter = state_filter(q.get("state").map(String::as_str).unwrap_or("open"))?;
    not_too_often(&me.user, "alarm lists", LISTS_A_MINUTE)?;
    let path = format!("alarms?{filter}&orderBy=desc:time&size={LIST_AT_MOST}");
    let (read, book, seen) = tokio::join!(me.client.call(Method::GET, &path, None), book(&app, &me), me.sees(&app, false));
    let read = read.map_err(unreadable)?;
    let all = listed(&read);
    // Nothing changed yet: from a minute ago, by the clock of the service.
    let from = cursor(all, None).unwrap_or_else(|| Utc::now() - chrono::Duration::seconds(60));
    let mut priorities = book.priorities.clone();
    priorities.sort();
    Ok(Json(json!({
        "alarms": all.iter().map(|a| alarm_out(a, &book, &seen)).collect::<Vec<_>>(),
        "priorities": priorities.iter().map(|(level, id, name)| json!({ "id": id, "level": level, "name": name })).collect::<Vec<_>>(),
        "more": !read["_links"]["next"].is_null(),
        "cursor": from.to_rfc3339_opts(SecondsFormat::Millis, true),
    })))
}

/// How long the alarm figures of one user are kept: the Overview asks for them while it shows.
const FIGURES_FOR: Duration = Duration::from_secs(60);
/// The most users whose figures are kept; past it the oldest go.
const FIGURES_KEPT_AT_MOST: usize = 500;
/// The figures of the Overview by user, with when they were read.
static FIGURES: std::sync::LazyLock<std::sync::Mutex<HashMap<String, (Instant, Value)>>> = std::sync::LazyLock::new(Default::default);

/// The figures of the alarms for the Overview, out of the newest open and closed ones: the open ones
/// by state and by priority, the New one waiting longest, and how many were raised in the last day and
/// week (open and closed). `more` says that a list had further alarms, so the counts are at least these.
pub(crate) fn figures(open: &[Value], closed: &[Value], more: bool, now: DateTime<Utc>) -> Value {
    let time = |a: &Value| a["time"].as_str().and_then(|t| DateTime::parse_from_rfc3339(t).ok()).map(|t| t.with_timezone(&Utc));
    let level = |a: &Value| a["state"]["level"].as_u64().unwrap_or(0);
    let count = |l: u64| open.iter().filter(|a| level(a) == l).count();
    let mut priorities: Vec<(u64, String, usize)> = Vec::new();
    for a in open {
        let (l, name) = (a["priority"]["level"].as_u64().unwrap_or(u64::MAX), a["priority"]["name"].as_str().unwrap_or("").to_string());
        match priorities.iter_mut().find(|p| p.0 == l && p.1 == name) {
            Some(p) => p.2 += 1,
            None => priorities.push((l, name, 1)),
        }
    }
    priorities.sort();
    let raised = |hours: i64| open.iter().chain(closed).filter_map(time).filter(|t| now.signed_duration_since(*t) <= chrono::Duration::hours(hours)).count();
    let waiting = open.iter().filter(|a| level(a) == 1).filter_map(time).min();
    json!({
        "open": open.len(),
        "new": count(1),
        "inProgress": count(IN_PROGRESS),
        "onHold": count(ON_HOLD),
        "priorities": priorities.iter().map(|(level, name, n)| json!({ "level": level, "name": name, "count": n })).collect::<Vec<_>>(),
        "day": raised(24),
        "week": raised(24 * 7),
        "oldestNew": waiting.map(|t| t.to_rfc3339_opts(SecondsFormat::Millis, true)),
        "more": more,
        "at": now.to_rfc3339_opts(SecondsFormat::Millis, true),
    })
}

/// `GET /api/alarms/figures`: the figures of the Overview (`figures`), read with the user's own login
/// (two lists: the newest 1000 open and the newest 1000 closed alarms) and kept a minute per user.
pub async fn figures_of(Extension(me): Extension<Me>) -> R {
    let now = Instant::now();
    if let Some((_, kept)) = FIGURES.lock().unwrap_or_else(|e| e.into_inner()).get(&me.user).filter(|(at, _)| now.duration_since(*at) < FIGURES_FOR) {
        return Ok(Json(kept.clone()));
    }
    let path = |filter: &str| format!("alarms?{filter}&orderBy=desc:time&size={LIST_AT_MOST}");
    let (open, closed) = (path("state.level=lt:11"), path("state.level=11"));
    let (open, closed) = tokio::join!(me.client.poll(&open), me.client.poll(&closed));
    let (open, closed) = (open.map_err(unreadable)?, closed.map_err(unreadable)?);
    let more = !open["_links"]["next"].is_null() || !closed["_links"]["next"].is_null();
    let answer = figures(listed(&open), listed(&closed), more, Utc::now());
    let mut all = FIGURES.lock().unwrap_or_else(|e| e.into_inner());
    all.retain(|_, (at, _)| now.duration_since(*at) < FIGURES_FOR);
    if all.len() >= FIGURES_KEPT_AT_MOST {
        if let Some(oldest) = all.iter().min_by_key(|(_, (at, _))| *at).map(|(k, _)| k.clone()) {
            all.remove(&oldest);
        }
    }
    all.insert(me.user.clone(), (now, answer.clone()));
    Ok(Json(answer))
}

/// Whether a reading of the changes holds as many as one may: there can be further ones.
fn full(read: &Value) -> bool {
    listed(read).len() >= CHANGES_AT_MOST as usize || !read["_links"]["next"].is_null()
}

/// Whether changes may have been passed over after a second reading: the first was full (so
/// changes inside it may lie beyond what was read), or the second is.
fn more_after(first_full: bool, again: &Value) -> bool {
    first_full || full(again)
}

/// `GET /api/alarms/changes?since=<moment>`: every alarm the user may see that changed since then
/// (closed ones too), oldest change first, and the moment to go on from. One small request to
/// Milestone (`lastUpdatedTime=gt:`), asked every 5 s while somebody has the Viewing mode open.
/// The cursor always goes on when anything changed after `since`: a full reading whose changes
/// all lie inside the overlap before `since` (as many changes in two seconds as one reading
/// takes) would be read again and again, so then the changes are read again from `since` itself.
/// `more` says that a reading was full and changes may have been passed over (many in the same
/// millisecond): the page then reads the whole list again.
pub async fn changes(State(app): State<App>, Extension(me): Extension<Me>, Query(q): Query<HashMap<String, String>>) -> R {
    let since = q.get("since").ok_or_else(|| bad("This is not a moment the changes of alarms can be read from"))?;
    let (filter, given) = (since_filter(since)?, since_moment(since)?);
    not_too_often(&me.user, "alarm changes", CHANGES_A_MINUTE)?;
    let path = |from: &str| format!("alarms?lastUpdatedTime=gt:{from}&orderBy=asc:lastUpdatedTime&size={CHANGES_AT_MOST}");
    // Polled: its line in the log is detail while it goes well.
    let first = path(&filter);
    let (read, book, seen) = tokio::join!(me.client.poll(&first), book(&app, &me), me.sees(&app, false));
    let read = read.map_err(unreadable)?;
    let mut all: Vec<Value> = listed(&read).to_vec();
    let mut more = full(&read);
    if more && cursor(&all, None).is_none_or(|last| last <= given) {
        let again = me.client.poll(&path(&quoted(given))).await.map_err(unreadable)?;
        more = more_after(more, &again);
        // Later than everything of the first reading: the page takes the later one of an alarm read twice.
        all.extend(listed(&again).iter().cloned());
    }
    Ok(Json(json!({
        "alarms": all.iter().map(|a| alarm_out(a, &book, &seen)).collect::<Vec<_>>(),
        "cursor": cursor(&all, Some(given)).map(|t| t.to_rfc3339_opts(SecondsFormat::Millis, true)),
        "more": more,
    })))
}

/// One entry of the history as words: "State: In progress", "Priority: High", "Assigned to: anna".
fn history_out(h: &Value, book: &Book) -> Value {
    let mut said: Vec<String> = vec![];
    for f in h["modifiedFields"].as_array().into_iter().flatten() {
        let field = f["field"].as_str().unwrap_or("");
        let value = &f["value"];
        let level = value.as_u64().or_else(|| value.as_str().and_then(|s| s.parse().ok()));
        let line = match field {
            "state.level" => format!("State: {}", level.and_then(|l| Book::name_of(&book.states, l)).unwrap_or_else(|| value.to_string())),
            "priority.level" => format!("Priority: {}", level.and_then(|l| Book::name_of(&book.priorities, l)).unwrap_or_else(|| value.to_string())),
            f if f.starts_with("assignedTo") => match text(value).as_str().filter(|s| !s.is_empty()) {
                Some(who) => format!("Assigned to: {who}"),
                None => "Assigned to nobody".into(),
            },
            "reasonForClosing" => format!("Reason for closing: {}", value.as_str().unwrap_or("")),
            _ => format!("{field}: {}", value.as_str().map(String::from).unwrap_or_else(|| value.to_string())),
        };
        if !said.contains(&line) {
            said.push(line);
        }
    }
    json!({ "time": h["time"], "by": text(&h["modifiedBy"]), "changes": said, "comment": h["comment"] })
}

/// `GET /api/alarms/{id}`: one alarm with its description, its cameras, its history (newest
/// first) and what closing it asks for: a reason out of `reasons` (when Milestone has them on and
/// the definition asks for one), a comment.
pub async fn one(State(app): State<App>, Extension(me): Extension<Me>, Path(id): Path<String>) -> R {
    let id = alarm_id(&id)?;
    not_too_often(&me.user, "alarm details", DETAILS_A_MINUTE)?;
    let (one, past) = (format!("alarms/{id}?include=data"), format!("alarms/{id}/history"));
    let (alarm, history, book, seen) = tokio::join!(
        me.client.call(Method::GET, &one, None),
        me.client.call(Method::GET, &past, None),
        book(&app, &me),
        me.sees(&app, false)
    );
    let alarm = alarm.map_err(not_this_one)?;
    let a = if alarm["data"].is_object() { &alarm["data"] } else { &alarm };
    let mut out = alarm_out(a, &book, &seen);
    let mut entries: Vec<Value> = history.as_ref().map(|h| listed(h).iter().map(|e| history_out(e, &book)).collect()).unwrap_or_default();
    entries.sort_by(|x, y| y["time"].as_str().unwrap_or("").cmp(x["time"].as_str().unwrap_or("")));
    let def = definition_of(a).and_then(|d| book.definitions.get(&d));
    out["description"] = a["data"]["description"].clone();
    out["history"] = json!(entries);
    out["historyError"] = history.err().map(|e| json!(said(&e))).unwrap_or(Value::Null);
    out["reasonRequired"] = json!(def.is_some_and(|d| d.reason) && book.reasons.as_ref().is_some_and(|r| !r.is_empty()));
    out["commentRequired"] = json!(def.is_some_and(|d| d.comment));
    out["reasons"] = json!(book.reasons.clone().unwrap_or_default());
    Ok(Json(out))
}

// ---------- changing alarms

#[derive(Deserialize)]
pub struct ActAsked {
    ids: Vec<String>,
    action: String,
    comment: Option<String>,
    reason: Option<String>,
    /// Whom to assign to, as `assignees::people` names them; "" is nobody, none the signed-in user.
    to: Option<String>,
    /// The id of the new priority.
    priority: Option<String>,
}

/// What may be done to an alarm, and the name of its entry in Activity.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Act {
    Acknowledge,
    Hold,
    Close,
    Assign,
    Priority,
    Comment,
}

impl Act {
    fn of(asked: &str) -> Option<Act> {
        Some(match asked {
            "acknowledge" => Act::Acknowledge,
            "hold" => Act::Hold,
            "close" => Act::Close,
            "assign" => Act::Assign,
            "priority" => Act::Priority,
            "comment" => Act::Comment,
            _ => return None,
        })
    }

    fn audit(self) -> &'static str {
        match self {
            Act::Acknowledge => "Alarm acknowledged",
            Act::Hold => "Alarm put on hold",
            Act::Close => "Alarm closed",
            Act::Assign => "Alarm assigned",
            Act::Priority => "Alarm priority changed",
            Act::Comment => "Alarm commented",
        }
    }

    /// The state it sets.
    fn level(self) -> Option<u64> {
        match self {
            Act::Acknowledge => Some(IN_PROGRESS),
            Act::Hold => Some(ON_HOLD),
            Act::Close => Some(CLOSED),
            _ => None,
        }
    }
}

/// How the signed-in user is named as the one an alarm is assigned to. Milestone takes any text
/// there ([D]); measured on 2026 R2 it names who changed an alarm in the history (`modifiedBy`)
/// `anna ([basic]\anna)` for a basic user and `anna (DOMAIN\anna)` for a Windows user, so an alarm
/// is assigned in the same words.
pub(crate) fn assignee(user: &str) -> String {
    match user.split_once('\\') {
        Some((_, name)) => format!("{name} ({user})"),
        None => format!("{user} ([basic]\\{user})"),
    }
}

/// A comment or a reason as it is sent: trimmed, without control characters but line breaks, or refused.
fn clean(text: Option<&str>, at_most: usize, what: &str) -> Result<Option<String>, ApiError> {
    let Some(text) = text.map(str::trim).filter(|t| !t.is_empty()) else { return Ok(None) };
    if text.chars().count() > at_most {
        return Err(bad(format!("A {what} can have at most {at_most} characters")));
    }
    if text.chars().any(|c| c.is_control() && c != '\n' && c != '\t' && c != '\r') {
        return Err(bad(format!("A {what} cannot hold control characters")));
    }
    Ok(Some(text.to_string()))
}

/// What is checked before anything is sent: the ids, the action, the comment and the reason.
pub(crate) struct Asked {
    pub ids: Vec<String>,
    pub act: Act,
    pub comment: Option<String>,
    pub reason: Option<String>,
    pub to: Option<String>,
    pub priority: Option<String>,
}

impl Asked {
    /// Whom the alarm is assigned to, as it is written: the signed-in user when nobody was named.
    fn assigned(&self, user: &str) -> String {
        self.to.clone().unwrap_or_else(|| assignee(user))
    }
}

/// The ids of 1 to 100 alarms, each once.
pub(super) fn alarm_ids<'a>(asked: impl Iterator<Item = &'a str>) -> Result<Vec<String>, ApiError> {
    let asked: Vec<&str> = asked.take(ACT_AT_MOST + 1).collect();
    if asked.is_empty() || asked.len() > ACT_AT_MOST {
        return Err(bad(format!("Name 1 to {ACT_AT_MOST} alarms")));
    }
    let mut ids: Vec<String> = vec![];
    for id in asked {
        let id = alarm_id(id)?;
        if !ids.contains(&id) {
            ids.push(id);
        }
    }
    Ok(ids)
}

pub(crate) fn check(asked: &ActAsked) -> Result<Asked, ApiError> {
    let act = Act::of(&asked.action).ok_or_else(|| bad("This is not something that can be done to an alarm"))?;
    let ids = alarm_ids(asked.ids.iter().map(String::as_str))?;
    let comment = clean(asked.comment.as_deref(), COMMENT_AT_MOST, "comment")?;
    let reason = clean(asked.reason.as_deref(), REASON_AT_MOST, "reason")?;
    if act == Act::Comment && comment.is_none() {
        return Err(bad("Write the comment first"));
    }
    if reason.is_some() && act != Act::Close {
        return Err(bad("A reason is given only when an alarm is closed"));
    }
    if asked.to.is_some() && act != Act::Assign {
        return Err(bad("A person is named only when an alarm is assigned"));
    }
    if asked.to.as_ref().is_some_and(|to| to.chars().count() > 600 || to.chars().any(char::is_control)) {
        return Err(bad("This alarm cannot be assigned to this person"));
    }
    if asked.priority.is_some() != (act == Act::Priority) {
        return Err(bad("A priority is named when the priority of an alarm is changed, and only then"));
    }
    Ok(Asked { ids, act, comment, reason, to: asked.to.clone(), priority: asked.priority.as_ref().map(|id| id.to_lowercase()) })
}

/// The body of the PATCH. Measured on 2026 R2: a body with only the changed key is refused
/// (400), every key must be there; so the state and the priority the alarm has are sent back as
/// they are, and what is not changed is null ([D]: null leaves a value as it is).
fn body(asked: &Asked, book: &Book, user: &str, alarm: &Value) -> Result<Value, String> {
    let state = match asked.act.level() {
        Some(level) => book.state(level).ok_or("The states of alarms could not be read from Milestone")?.to_string(),
        None => alarm["state"]["id"].as_str().ok_or("Milestone did not say the state of this alarm")?.to_string(),
    };
    let priority = match &asked.priority {
        Some(id) => id,
        None => alarm["priority"]["id"].as_str().ok_or("Milestone did not say the priority of this alarm")?,
    };
    Ok(json!({
        "state": state,
        "priority": priority,
        "comment": asked.comment,
        "assignedTo.displayName": (asked.act == Act::Assign).then(|| asked.assigned(user)),
        "reasonForClosing": asked.reason,
    }))
}

/// `POST /api/alarms/act` `{ids, action, comment?, reason?, to?, priority?}`: does one thing to 1 to 100 alarms,
/// one after the other, each with one entry in Activity, also when Milestone refused. Each alarm
/// is read first with the user's login (its name for Activity, and whether closing it asks for a
/// reason or a comment). Answers how many were done and what failed (`errors`); one alarm that
/// failed is the failure itself.
pub async fn act(State(app): State<App>, Extension(me): Extension<Me>, Json(asked): Json<ActAsked>) -> R {
    let asked = check(&asked)?;
    not_too_often(&me.user, "alarm changes made", ACTS_A_MINUTE)?;
    let book = book(&app, &me).await;
    if let Some(reason) = &asked.reason {
        if let Some(known) = book.reasons.as_ref().filter(|r| !r.is_empty()) {
            if !known.iter().any(|k| k == reason) {
                return Err(bad("This is not one of the reasons for closing that Milestone has"));
            }
        }
    }
    if asked.priority.as_ref().is_some_and(|id| !book.priorities.iter().any(|(_, known, _)| known == id)) {
        return Err(if book.priorities.is_empty() { fail(StatusCode::BAD_GATEWAY, "The priorities of alarms could not be read from Milestone") } else { bad("This is not one of the priorities Milestone has") });
    }
    if asked.act.level().is_some() && book.state(CLOSED).is_none() {
        return Err(fail(StatusCode::BAD_GATEWAY, "The states of alarms could not be read from Milestone"));
    }
    let mut errors: Vec<Value> = vec![];
    let mut done = 0usize;
    let mut last: Option<ApiError> = None;
    for id in &asked.ids {
        let outcome = one_act(&app, &me, &book, &asked, id).await;
        match outcome {
            Ok(()) => done += 1,
            Err(failed) => {
                let (name, e) = *failed;
                errors.push(json!({ "id": id, "name": name, "error": e.1["error"] }));
                last = Some(e);
            }
        }
    }
    if asked.ids.len() == 1 {
        if let Some(e) = last {
            return Err(e);
        }
    }
    Ok(Json(json!({ "ok": true, "done": done, "errors": errors })))
}

/// One alarm: read, checked, changed, and written into Activity. On failure: its name (when it was read) and why.
async fn one_act(app: &App, me: &Me, book: &Book, asked: &Asked, id: &str) -> Result<(), Box<(Value, ApiError)>> {
    let read = me.client.call(Method::GET, &format!("alarms/{id}?include=data"), None).await;
    let alarm = match read {
        Ok(alarm) => alarm,
        // Nothing was changed, so nothing goes into Activity: there is no name for it either.
        Err(e) => return Err(Box::new((Value::Null, not_this_one(e)))),
    };
    let a = if alarm["data"].is_object() { &alarm["data"] } else { &alarm };
    let name = a["name"].as_str().unwrap_or("").to_string();
    let object = format!("{} {}", a["localId"].as_u64().map(|n| n.to_string()).unwrap_or_default(), name).trim().to_string();
    let def = definition_of(a).and_then(|d| book.definitions.get(&d));
    let mut detail = object.clone();
    if asked.act == Act::Assign {
        detail.push_str(&format!(" to {}", Some(asked.assigned(me.client.milestone_name())).filter(|who| !who.is_empty()).as_deref().map_or("nobody".into(), |who| cut(who, 200))));
    }
    if let Some(id) = &asked.priority {
        let now = a["priority"]["id"].as_str().unwrap_or("");
        // Somebody else was faster: nothing to change, and nothing to write down.
        if now.eq_ignore_ascii_case(id) && asked.comment.is_none() {
            return Ok(());
        }
        let name = |id: &str| book.priorities.iter().find(|(_, known, _)| known.eq_ignore_ascii_case(id)).map_or("?", |(.., name)| name);
        detail.push_str(&format!(": {} -> {}", a["priority"]["name"].as_str().unwrap_or_else(|| name(now)), name(id)));
    }
    if let Some(reason) = &asked.reason {
        detail.push_str(&format!(": reason “{}”", cut(reason, 200)));
    }
    if let Some(comment) = &asked.comment {
        detail.push_str(&format!("{} comment “{}”", if asked.reason.is_some() { ";" } else { ":" }, cut(comment, 200)));
    }
    // What Milestone asks for when this alarm is closed is asked here first, for a sentence of ours.
    if asked.act == Act::Close {
        let missing = if def.is_some_and(|d| d.reason) && book.reasons.as_ref().is_some_and(|r| !r.is_empty()) && asked.reason.is_none() {
            Some("A reason is needed to close this alarm")
        } else if def.is_some_and(|d| d.comment) && asked.comment.is_none() {
            Some("A comment is needed to close this alarm")
        } else {
            None
        };
        if let Some(missing) = missing {
            app.store.audit(&me.user, asked.act.audit(), &format!("{detail} ({})", missing.to_lowercase()), false);
            return Err(Box::new((json!(name), bad(missing))));
        }
    }
    // Somebody else is named: only who Milestone's own client would offer for this alarm, never any text.
    if let Some(to) = asked.to.as_ref().filter(|to| !to.is_empty() && **to != assignee(me.client.milestone_name())) {
        let refused = match super::assignees::whom(app, me, book, id, a).await {
            Ok(people) if people.contains(to) => None,
            Ok(_) => Some(bad("This alarm cannot be assigned to this person")),
            Err(e) => Some(e),
        };
        if let Some(e) = refused {
            super::note_refused(app, &me.user, asked.act.audit(), &detail, &e);
            return Err(Box::new((json!(name), e)));
        }
    }
    let patch = match body(asked, book, me.client.milestone_name(), a) {
        Ok(patch) => patch,
        Err(said) => {
            app.store.audit(&me.user, asked.act.audit(), &format!("{detail} ({said})"), false);
            return Err(Box::new((json!(name), fail(StatusCode::BAD_GATEWAY, said))));
        }
    };
    let result = me.client.change_once(Method::PATCH, &format!("alarms/{id}"), patch).await.map_err(super::devadmin::lost("This alarm"));
    super::note(app, &me.user, asked.act.audit(), &detail, &result);
    result.map(|_| ()).map_err(|e| Box::new((json!(name), e)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_alarm_figures_count_open_alarms_by_state_and_priority_and_what_was_raised_lately() {
        let now = DateTime::parse_from_rfc3339("2026-12-20T12:00:00Z").unwrap().with_timezone(&Utc);
        let a = |state: u64, prio: (u64, &str), time: &str| json!({ "state": { "level": state }, "priority": { "level": prio.0, "name": prio.1 }, "time": time });
        let open = [a(1, (1, "High"), "2026-12-20T11:00:00Z"), a(1, (2, "Medium"), "2026-12-18T11:00:00Z"), a(4, (1, "High"), "2026-12-01T11:00:00Z"), a(9, (3, "Low"), "2026-12-20T10:00:00Z")];
        let closed = [a(11, (1, "High"), "2026-12-19T13:00:00Z"), a(11, (1, "High"), "2026-11-01T13:00:00Z")];
        let f = figures(&open, &closed, false, now);
        assert_eq!((f["open"].as_u64(), f["new"].as_u64(), f["inProgress"].as_u64(), f["onHold"].as_u64()), (Some(4), Some(2), Some(1), Some(1)));
        assert_eq!((f["day"].as_u64(), f["week"].as_u64()), (Some(3), Some(4)));
        assert_eq!(f["priorities"], json!([{ "level": 1, "name": "High", "count": 2 }, { "level": 2, "name": "Medium", "count": 1 }, { "level": 3, "name": "Low", "count": 1 }]));
        assert_eq!(f["oldestNew"], json!("2026-12-18T11:00:00.000Z"));
    }

    const A: &str = "4398082c-ccd1-417e-90c3-43abfe796fb2";
    const DEF: &str = "2f21eab7-8160-4938-b1c0-91a9314881a6";
    const CAM: &str = "cccccccc-0000-4000-8000-000000000001";

    fn asked(ids: &[&str], action: &str, comment: Option<&str>, reason: Option<&str>) -> ActAsked {
        ActAsked { ids: ids.iter().map(|s| s.to_string()).collect(), action: action.into(), comment: comment.map(String::from), reason: reason.map(String::from), to: None, priority: None }
    }

    #[test]
    fn only_what_may_be_done_to_an_alarm_is_taken() {
        let ok = check(&asked(&[A, &A.to_uppercase()], "acknowledge", Some("  seen  "), None)).unwrap();
        assert_eq!((ok.ids.len(), ok.act, ok.comment.as_deref()), (1, Act::Acknowledge, Some("seen")));
        assert_eq!(check(&asked(&[A], "close", None, Some("Door closed"))).unwrap().reason.as_deref(), Some("Door closed"));
        let refused = |a: ActAsked| check(&a).err().map(|e| e.1["error"].as_str().unwrap_or("").to_string()).unwrap_or_default();
        assert_eq!(refused(asked(&[A], "delete", None, None)), "This is not something that can be done to an alarm");
        assert_eq!(refused(asked(&[], "hold", None, None)), "Name 1 to 100 alarms");
        assert_eq!(refused(asked(&vec![A; 101], "hold", None, None)), "Name 1 to 100 alarms");
        assert_eq!(refused(asked(&["../alarms"], "hold", None, None)), "This is not the id of an alarm");
        assert_eq!(refused(asked(&[&format!("{A}?task=x")], "hold", None, None)), "This is not the id of an alarm");
        assert_eq!(refused(asked(&[A], "comment", Some("   "), None)), "Write the comment first");
        assert_eq!(refused(asked(&[A], "comment", Some(&"x".repeat(1001)), None)), "A comment can have at most 1000 characters");
        assert_eq!(refused(asked(&[A], "comment", Some("a\u{0}b"), None)), "A comment cannot hold control characters");
        assert_eq!(refused(asked(&[A], "hold", None, Some("x"))), "A reason is given only when an alarm is closed");
        assert!(check(&asked(&[A], "comment", Some("two\nlines"), None)).is_ok());
        assert_eq!(refused(ActAsked { to: Some("anna".into()), ..asked(&[A], "hold", None, None) }), "A person is named only when an alarm is assigned");
        assert_eq!(refused(ActAsked { to: Some("an\nna".into()), ..asked(&[A], "assign", None, None) }), "This alarm cannot be assigned to this person");
        let priority = "A priority is named when the priority of an alarm is changed, and only then";
        assert_eq!(refused(asked(&[A], "priority", None, None)), priority);
        assert_eq!(refused(ActAsked { priority: Some("p".into()), ..asked(&[A], "comment", Some("x"), None) }), priority);
    }

    #[test]
    fn the_body_holds_every_key_and_changes_only_what_the_action_changes() {
        let book = Book { states: vec![(1, "s-new".into(), "New".into()), (4, "s-ip".into(), "In progress".into()), (9, "s-hold".into(), "On hold".into()), (11, "s-closed".into(), "Closed".into())], ..Default::default() };
        let alarm = json!({ "state": { "id": "s-new", "level": 1 }, "priority": { "id": "p-high", "level": 1 } });
        let of = |a: ActAsked| body(&check(&a).unwrap(), &book, "anna", &alarm).unwrap();
        let none = json!({ "state": "s-new", "priority": "p-high", "comment": null, "assignedTo.displayName": null, "reasonForClosing": null });
        let with = |pairs: Value| { let mut b = none.clone(); for (k, v) in pairs.as_object().unwrap() { b[k] = v.clone(); } b };
        assert_eq!(of(asked(&[A], "acknowledge", None, None)), with(json!({ "state": "s-ip" })));
        assert_eq!(of(asked(&[A], "hold", Some("later"), None)), with(json!({ "state": "s-hold", "comment": "later" })));
        assert_eq!(of(asked(&[A], "close", Some("done"), Some("False alarm"))), with(json!({ "state": "s-closed", "reasonForClosing": "False alarm", "comment": "done" })));
        assert_eq!(assignee("DOMAIN\\anna"), "anna (DOMAIN\\anna)");
        assert_eq!(of(asked(&[A], "assign", None, None)), with(json!({ "assignedTo.displayName": "anna ([basic]\\anna)" })));
        assert_eq!(of(asked(&[A], "comment", Some("x"), None)), with(json!({ "comment": "x" })));
        // Without the states nothing that sets one is sent; without what the alarm has, nothing at all.
        assert!(body(&check(&asked(&[A], "close", None, None)).unwrap(), &Book::default(), "anna", &alarm).is_err());
        assert!(body(&check(&asked(&[A], "comment", Some("x"), None)).unwrap(), &book, "anna", &json!({})).is_err());
    }

    #[test]
    fn filters_and_moments_are_spelled_as_milestone_takes_them() {
        assert_eq!(state_filter("open").ok(), Some("state.level=lt:11"));
        assert_eq!(state_filter("closed").ok(), Some("state.level=11"));
        assert!(state_filter("all&x=1").is_err());
        assert_eq!(since_filter("2026-12-03T22:08:17.063Z").unwrap(), "'2026-12-03T22:08:15.063Z'");
        assert_eq!(since_filter("2026-12-03T23:08:17+01:00").unwrap(), "'2026-12-03T22:08:15.000Z'");
        for wrong in ["", "yesterday", "2026-12-03", "1990-01-01T00:00:00Z", "'2026-12-03T22:08:17Z'&size=1", "9999-01-01T00:00:00Z"] {
            assert!(since_filter(wrong).is_err(), "{wrong}");
        }
    }

    #[test]
    fn an_alarm_shows_the_cameras_of_its_definition_and_its_own_that_the_user_may_see() {
        let defs = definitions(&json!({ "array": [{ "id": DEF.to_uppercase(), "relatedCameraList": [{ "type": "cameras", "id": CAM.to_uppercase() }, { "type": "mipItems", "id": "x" }, { "type": "cameras", "id": "cccccccc-0000-4000-8000-000000000002" }], "requireReasonOnClose": true, "requireCommentOnClose": false }] }));
        assert_eq!(defs[DEF].cameras.len(), 2);
        assert!(defs[DEF].reason && !defs[DEF].comment);
        let book = Book { definitions: defs, ..Default::default() };
        let alarm = json!({ "id": A, "cameraId": "cccccccc-0000-4000-8000-000000000003", "data": { "rules": [{ "id": DEF }], "references": ["cameras/CCCCCCCC-0000-4000-8000-000000000004", "cameras/x", "mipItems/cccccccc-0000-4000-8000-000000000005", format!("cameras/{CAM}")] }, "assignedTo": { "displayName": "anna" } });
        assert_eq!(cameras_of(&alarm, &book, &None), ["cccccccc-0000-4000-8000-000000000003", "cccccccc-0000-4000-8000-000000000004", CAM, "cccccccc-0000-4000-8000-000000000002"]);
        let seen = Some(Arc::new(Visible { cameras: [CAM.to_string()].into_iter().collect(), ..Default::default() }));
        assert_eq!(cameras_of(&alarm, &book, &seen), [CAM]);
        // The zero id is no camera.
        assert!(cameras_of(&json!({ "cameraId": ZERO }), &Book::default(), &None).is_empty());
        assert_eq!(alarm_out(&alarm, &book, &seen)["assignedTo"], "anna");
        assert_eq!(text(&json!("bob")), "bob");
        assert_eq!(reasons(&json!({ "data": { "enabled": false, "reasons": ["x"] } })), None);
        assert_eq!(reasons(&json!({ "data": { "enabled": true, "reasons": ["False alarm"] } })), Some(vec!["False alarm".to_string()]));
    }

    #[test]
    fn what_milestone_does_not_give_is_said_in_one_sentence() {
        let e = |status: u16| MsError { message: format!("GET alarms failed ({status}): "), status: Some(status), bad_login: false };
        let said = |a: ApiError| (a.0, a.1["error"].as_str().unwrap_or("").to_string());
        assert_eq!(said(unreadable(e(403))), (StatusCode::FORBIDDEN, NOT_ALLOWED.into()));
        assert_eq!(said(unreadable(e(404))), (StatusCode::NOT_FOUND, NO_ALARMS.into()));
        assert_eq!(said(not_this_one(e(403))), (StatusCode::FORBIDDEN, NOT_THIS_ONE.into()));
        assert_eq!(said(not_this_one(e(404))), (StatusCode::NOT_FOUND, "This alarm no longer exists".into()));
        assert_eq!(unreadable(e(500)).0, StatusCode::BAD_GATEWAY);
    }

    #[test]
    fn a_book_is_kept_per_login_and_forgotten_for_every_login_of_its_server() {
        let client = |user: &str, at: &str| Milestone::new(&crate::models::ConnectionSettings { server_url: format!("https://{at}.vms.example"), username: user.into(), password: Some("x".into()), ..Default::default() }).unwrap();
        let (anna, ben, other) = (client("anna", "book-one"), client("ben", "book-one"), client("anna", "book-two"));
        for c in [&anna, &other] {
            let shelf = Shelf::default();
            *shelf.kept.lock().unwrap() = Some((Instant::now(), true, Arc::default()));
            BOOKS.lock().unwrap().insert(c.login_key(), Arc::new(shelf));
        }
        assert!(!BOOKS.lock().unwrap().contains_key(&ben.login_key()), "what one login read is not another's");
        assert!(keeps_book(anna.base()) && keeps_book(other.base()));
        let under_way = BOOKS.lock().unwrap().get(&anna.login_key()).cloned().unwrap();
        forget_book(anna.base());
        // A reading that began before the change ends on the shelf it began with, which nobody asks any more.
        *under_way.kept.lock().unwrap() = Some((Instant::now(), true, Arc::default()));
        assert!(!keeps_book(anna.base()) && keeps_book(other.base()));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn an_old_book_is_handed_out_at_once_while_one_reading_renews_it() {
        use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
        let shelf = Arc::new(Shelf::default());
        let reads = Arc::new(AtomicUsize::new(0));
        let named = |name: &'static str, wait: Duration| {
            let reads = reads.clone();
            move || {
                reads.fetch_add(1, SeqCst);
                async move {
                    tokio::time::sleep(wait).await;
                    (true, Book { states: vec![(1, "s".into(), name.into())], ..Default::default() })
                }
            }
        };
        let name = |b: &Arc<Book>| b.states[0].2.clone();
        // Before the first book the requests wait for one reading together.
        let (a, b) = tokio::join!(kept_or_read(&shelf, named("first", Duration::from_millis(200))), kept_or_read(&shelf, named("second", Duration::from_millis(200))));
        assert_eq!((name(&a), name(&b), reads.load(SeqCst)), ("first".to_string(), "first".to_string(), 1));
        // Old: handed out at once while a slow reading renews it, and only one reading runs.
        let old = Instant::now().checked_sub(BOOK_FOR * 2).expect("a moment long enough ago");
        shelf.kept.lock().unwrap().as_mut().unwrap().0 = old;
        let began = Instant::now();
        for _ in 0..5 {
            assert_eq!(name(&kept_or_read(&shelf, named("renewed", Duration::from_secs(1))).await), "first");
        }
        assert!(began.elapsed() < Duration::from_millis(500), "waited {:?}", began.elapsed());
        assert_eq!(reads.load(SeqCst), 2);
        // Once renewed, the new one.
        for _ in 0..300 {
            if name(&kept_or_read(&shelf, named("again", Duration::ZERO)).await) == "renewed" {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert_eq!((name(&kept_or_read(&shelf, named("again", Duration::ZERO)).await), reads.load(SeqCst)), ("renewed".to_string(), 2));
    }

    #[tokio::test]
    async fn a_book_that_could_not_be_read_whole_is_read_again_before_it_is_handed_out() {
        use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
        let shelf = Arc::new(Shelf::default());
        let reads = Arc::new(AtomicUsize::new(0));
        let read = |name: &'static str, ok: bool| {
            let reads = reads.clone();
            move || {
                reads.fetch_add(1, SeqCst);
                async move { (ok, Book { states: vec![(1, "s".into(), name.into())], ..Default::default() }) }
            }
        };
        let name = |b: &Arc<Book>| b.states[0].2.clone();
        assert_eq!(name(&kept_or_read(&shelf, read("failed", false)).await), "failed");
        // Within its time to retry the failed one is the answer: Milestone is not asked by every request.
        assert_eq!((name(&kept_or_read(&shelf, read("whole", true)).await), reads.load(SeqCst)), ("failed".to_string(), 1));
        // After it, the request waits for the reading and gets what Milestone answers now.
        let old = Instant::now().checked_sub(BOOK_RETRY * 2).expect("a moment long enough ago");
        shelf.kept.lock().unwrap().as_mut().unwrap().0 = old;
        assert_eq!((name(&kept_or_read(&shelf, read("whole", true)).await), reads.load(SeqCst)), ("whole".to_string(), 2));
        assert_eq!((name(&kept_or_read(&shelf, read("later", true)).await), reads.load(SeqCst)), ("whole".to_string(), 2));
    }

    #[test]
    fn the_history_is_said_in_words_and_each_change_once() {
        let book = Book { states: vec![(1, "a".into(), "New".into())], priorities: vec![(1, "b".into(), "High".into())], ..Default::default() };
        let h = history_out(&json!({ "time": "2026-12-03T22:08:17.06Z", "modifiedBy": null, "modifiedFields": [{ "field": "state.level", "value": 1 }, { "field": "priority.level", "value": 1 }, { "field": "state.level", "value": 1 }, { "field": "assignedTo.displayName", "value": "" }], "comment": "x" }), &book);
        assert_eq!(h["changes"], json!(["State: New", "Priority: High", "Assigned to nobody"]));
        assert_eq!(h["comment"], "x");
    }
}
