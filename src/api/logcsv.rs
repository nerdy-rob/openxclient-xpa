//! Activity, the log of the service and the two logs of Milestone as a CSV file, with the search,
//! the filters, the level and the range that are set on the page: the same filtering as the page
//! (`Store::audit_page`, `log_filter`, `mslogs::read`), not only the rows in sight. Who may: as for
//! the page (`admin_only`; Milestone's logs with the user's own login).
//!
//! What leaves the service in one file is written into Activity, as a server report is. Every cell
//! goes through `log::scrub` and `csv_cell`. A file has an upper end; when something was left out,
//! its last line says so, and the header `X-Left-Out` says it to the page.

use super::*;

/// The most rows of Activity and of the log, and of a log of Milestone. That one is read with one
/// request and held until it is whole: page after page, records of the same moment are lost and
/// doubled where two pages meet (measured on 2026 R2), and every request is an entry of its audit log.
const ROWS_AT_MOST: u64 = 50_000;
const MILESTONE_ROWS_AT_MOST: u32 = 20_000;
const A_MINUTE: u32 = 6;
/// How many rows are written at a time.
const PIECE: usize = 500;

type Rows = Vec<Vec<String>>;

/// 1234567 as "1,234,567".
fn thousands(n: u64) -> String {
    let digits = n.to_string();
    digits.char_indices().flat_map(|(i, c)| (i > 0 && (digits.len() - i).is_multiple_of(3)).then_some(',').into_iter().chain([c])).collect()
}

/// What is said when a file holds only `rows` of `total`; "newest" or "oldest" ones.
fn left_out(rows: u64, total: u64, which: &str, narrow: &str) -> Option<String> {
    (rows < total).then(|| format!("Only the {which} {} of {} entries are in this file. {narrow} to get the others.", thousands(rows), thousands(total)))
}

/// The file, sent piece by piece, with the mark Excel wants to read it as UTF-8. A piece that
/// cannot be read breaks the download off: a file that looks whole and is not would be worse.
fn file(name: &str, head: &[&str], pieces: impl Iterator<Item = Result<Rows, String>> + Send + 'static, said: Option<String>) -> Response {
    let line = |rows: Rows| support::csv(&rows.into_iter().map(|row| row.iter().map(|cell| crate::log::scrub(cell).into_owned()).collect()).collect::<Rows>());
    let first = format!("\u{feff}{}", line(vec![head.iter().map(|h| h.to_string()).collect()]));
    let last = said.clone().map(|text| Ok(vec![vec![text]]));
    let body = std::iter::once(Ok(first)).chain(pieces.chain(last).map(move |piece| piece.map(line).map_err(std::io::Error::other)));
    let headers = [(header::CONTENT_TYPE, "text/csv; charset=utf-8".to_string()), (header::CONTENT_DISPOSITION, format!("attachment; filename=\"OpenXClient-{name}-{}.csv\"", Local::now().format("%Y%m%d-%H%M%S")))];
    let mut answer = (headers, axum::body::Body::from_stream(futures::stream::iter(body))).into_response();
    if let Some(value) = said.and_then(|text| text.parse().ok()) {
        answer.headers_mut().insert("x-left-out", value);
    }
    answer
}

/// Rows that are in memory already, a piece at a time.
fn in_pieces<T: Send + 'static>(rows: Vec<T>, row: impl Fn(T) -> Vec<String> + Send + 'static) -> impl Iterator<Item = Result<Rows, String>> + Send + 'static {
    let mut rows = rows.into_iter();
    std::iter::from_fn(move || {
        let piece: Rows = rows.by_ref().take(PIECE).map(&row).collect();
        (!piece.is_empty()).then_some(Ok(piece))
    })
}

/// A moment of Activity or of Milestone (UTC) with the offset of the service's clock, as in the log.
fn local(time: &str) -> String {
    chrono::DateTime::parse_from_rfc3339(time).map(|t| t.with_timezone(&Local).format("%Y-%m-%dT%H:%M:%S%.3f%:z").to_string()).unwrap_or_else(|_| time.to_string())
}

fn activity_row(a: crate::models::AuditEntry) -> Vec<String> {
    vec![local(&a.time), if a.user.is_empty() { "service".into() } else { a.user }, a.action, if a.rid == "-" { String::new() } else { a.rid }, if a.success { "Done" } else { "Failed" }.into(), a.detail]
}

/// `GET /api/audit/csv`: the entries that match `q`, newest first.
pub(super) async fn activity(State(app): State<App>, Extension(Who(who)): Extension<Who>, Query(q): Query<HashMap<String, String>>) -> Result<Response, ApiError> {
    not_too_often(&who, "logs as CSV", A_MINUTE)?;
    let search = q.get("q").map(|t| t.trim().to_string()).unwrap_or_default();
    let (newest, total) = app.store.audit_page(&search, 0, 1);
    let rows = total.min(ROWS_AT_MOST);
    let mut detail = format!("{} entries as CSV", thousands(rows));
    if !search.is_empty() {
        detail.push_str(&format!(", search '{search}'"));
    }
    app.store.audit(&who, "Activity downloaded", &detail, true);
    // From the newest entry there was on: what is written meanwhile shifts nothing.
    let (mut below, mut left) = (newest.first().map_or(0, |a| a.id + 1), rows);
    let pieces = std::iter::from_fn(move || {
        if left == 0 {
            return None;
        }
        let read = app.store.audit_below(&search, below, left.min(PIECE as u64) as u32).map_err(|e| {
            crate::error!("the activity could not be read for a CSV file {}", crate::log::kv("said", &e.to_string()));
            left = 0;
            e.to_string()
        });
        if let Ok(read) = &read {
            below = read.last()?.id;
            left -= read.len() as u64;
        }
        Some(read.map(|read| read.into_iter().map(activity_row).collect()))
    });
    Ok(file("activity", &["Time", "By", "What", "Reference", "Result", "Detail"], pieces, left_out(rows, total, "newest", "Narrow the search")))
}

/// `GET /api/log/csv`: the lines that match the level, the part, the user, the request id and the words, newest first.
pub(super) async fn log(State(app): State<App>, Extension(Who(who)): Extension<Who>, Query(q): Query<HashMap<String, String>>) -> Result<Response, ApiError> {
    not_too_often(&who, "logs as CSV", A_MINUTE)?;
    let keep = log_filter(&q);
    let (total, lines) = tokio::task::spawn_blocking(move || {
        let mut lines: Vec<String> = crate::log::tail(usize::MAX).into_iter().filter(keep).collect();
        let total = lines.len() as u64;
        lines.reverse();
        lines.truncate(ROWS_AT_MOST as usize);
        (total, lines)
    })
    .await
    .map_err(|e| fail(StatusCode::INTERNAL_SERVER_ERROR, format!("Cannot read the log: {e}")))?;
    let rows = lines.len() as u64;
    let older = (crate::log::files().1 > crate::log::TAIL_AT_MOST).then(|| format!("Only the newest {} MB of the log are looked through: older lines are not in this file.", crate::log::TAIL_AT_MOST / 1048576));
    let said: Vec<String> = left_out(rows, total, "newest", "Narrow the search or the filters").into_iter().chain(older).collect();
    let set: String = ["level", "part", "user", "rid", "q"].iter().filter_map(|key| q.get(*key).map(|v| v.trim()).filter(|v| !v.is_empty()).map(|v| format!(", {} '{v}'", match *key { "q" => "search", "rid" => "reference", key => key }))).collect();
    app.store.audit(&who, "Log downloaded", &format!("{} lines as CSV{set}", thousands(rows)), true);
    let row = |line: String| match crate::log::fields(&line) {
        Some((time, level, part, rid, text)) => [time, level, part, rid, text].map(String::from).to_vec(),
        None => vec![String::new(), String::new(), String::new(), String::new(), line],
    };
    Ok(file("log", &["Time", "Level", "Part", "Reference", "What"], in_pieces(lines, row), (!said.is_empty()).then(|| said.join(" "))))
}

/// `GET /api/status/cameras/csv`: the camera report, every camera the user may see as the system status
/// knows it (asked anew first, unless that was done within seconds), by name. Open to every signed-in user,
/// filtered by `Me::sees` as the status is.
pub(super) async fn cameras(State(app): State<App>, Extension(Who(who)): Extension<Who>, Extension(me): Extension<Me>) -> Result<Response, ApiError> {
    not_too_often(&who, "logs as CSV", A_MINUTE)?;
    app.sysstatus.refresh().await;
    let seen = me.sees(&app, false).await;
    let rows = app.sysstatus.report(seen.as_deref());
    app.store.audit(&who, "Camera report downloaded", &format!("{} cameras as CSV", thousands(rows.len() as u64)), true);
    Ok(file("cameras", &CAMERA_HEAD, in_pieces(rows, camera_row), None))
}

/// The camera report as one file, as a schedule writes it: what `cameras` sends, at once.
pub(super) fn camera_report(rows: &[(crate::sysstatus::DeviceRow, String)]) -> Vec<u8> {
    let mut all: Rows = vec![CAMERA_HEAD.iter().map(|h| h.to_string()).collect()];
    all.extend(rows.iter().cloned().map(camera_row));
    let all: Rows = all.into_iter().map(|row| row.iter().map(|cell| crate::log::scrub(cell).into_owned()).collect()).collect();
    format!("\u{feff}{}", support::csv(&all)).into_bytes()
}

const CAMERA_HEAD: [&str; 16] = ["Camera", "Enabled", "State", "Why", "Recording", "Recording switched on", "Recording server", "Hardware", "Model", "Address", "Resolution", "Frames a second", "Frames a second asked", "Codec", "Kbit/s", "Recordings (MB)"];

fn camera_row((r, model): (crate::sysstatus::DeviceRow, String)) -> Vec<String> {
    let number = |v: Option<f64>| v.map(|f| format!("{}", (f * 10.0).round() / 10.0)).unwrap_or_default();
    let mut state = r.state.name().to_string();
    if let Some(first) = state.get_mut(0..1) {
        first.make_ascii_uppercase();
    }
    vec![
        r.name,
        if r.enabled { "Yes" } else { "No" }.into(),
        state,
        r.reason,
        if r.recording { "Yes" } else { "No" }.into(),
        if r.recording_off { "No" } else { "Yes" }.into(),
        r.recorder_name,
        r.hardware_name,
        model,
        r.address,
        match (r.width, r.height) { (Some(w), Some(h)) => format!("{w}x{h}"), _ => String::new() },
        number(r.fps),
        number(r.fps_requested),
        r.codec.unwrap_or_default(),
        r.bytes_per_second.map(|b| (b * 8 / 1000).to_string()).unwrap_or_default(),
        r.used_bytes.map(|b| (b / 1_048_576).to_string()).unwrap_or_default(),
    ]
}

/// `GET /api/milestone/logs/{kind}/csv`: the records of the range with the search and the filters, in the order of the page.
pub(super) async fn milestone(State(app): State<App>, Extension(Who(who)): Extension<Who>, Extension(me): Extension<Me>, Path(kind): Path<String>, Query(q): Query<HashMap<String, String>>) -> Result<Response, ApiError> {
    use crate::mslogs::{Ask, Kind, Page, Row, TIME};
    let kind = log_kind(&kind)?;
    let ask = Ask::parse(&q, chrono::Utc::now()).map_err(bad)?;
    not_too_often(&who, "logs as CSV", A_MINUTE)?;
    let looked = log_look(kind, &ask);
    let Page { rows, total, columns } = match crate::mslogs::read(&me.client, kind, &Ask { page: 0, take: MILESTONE_ROWS_AT_MOST, ..ask.clone() }, true).await {
        Ok(page) => page,
        Err(e) => {
            note_refused(&app, &who, "Milestone log downloaded", &looked, &e.message);
            return Err(log_failed(e));
        }
    };
    app.store.audit(&who, "Milestone log downloaded", &format!("{looked}; {} entries as CSV", thousands(rows.len() as u64)), true);
    let said = left_out(rows.len() as u64, total.unwrap_or(0), if ask.oldest_first { "oldest" } else { "newest" }, "Narrow the time range, the search or the filters");
    // The words the page has for them (`LOG_LABELS` in pages.js).
    let head: Vec<&str> = columns.iter().map(|c| match c.as_str() { TIME => "Time", "severity" => "Level", "service.name" | "Service name" => "Component", c => c }).collect();
    let name = if kind == Kind::Audit { "milestone-audit-log" } else { "milestone-system-log" };
    let cells = columns.clone();
    let row = move |mut row: Row| cells.iter().map(|c| row.remove(c).map(|v| if c == TIME { local(&v) } else { v }).unwrap_or_default()).collect();
    Ok(file(name, &head, in_pieces(rows, row), said))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_csv_file_says_in_its_last_line_and_to_the_page_what_was_left_out() {
        assert_eq!((thousands(7), thousands(1_000), thousands(1_234_567)), ("7".into(), "1,000".into(), "1,234,567".into()));
        assert_eq!(left_out(10, 10, "newest", "x"), None);
        let said = left_out(50_000, 71_234, "newest", "Narrow the search").unwrap();
        assert_eq!(said, "Only the newest 50,000 of 71,234 entries are in this file. Narrow the search to get the others.");
        let answer = file("activity", &["Time", "What"], in_pieces(vec![1, 2], |n| vec![n.to_string(), "=1+1".into()]), Some(said.clone()));
        assert_eq!(answer.headers()["x-left-out"], said.as_str());
        let body = axum::body::to_bytes(answer.into_body(), usize::MAX).await.unwrap();
        assert_eq!(std::str::from_utf8(&body).unwrap(), format!("\u{feff}Time,What\r\n1,'=1+1\r\n2,'=1+1\r\n\"{said}\"\r\n"));
        // What cannot be read to its end is no file that looks whole.
        let broken = file("activity", &["Time"], [Ok(vec![vec!["1".to_string()]]), Err("gone".to_string())].into_iter(), None);
        assert!(!broken.headers().contains_key("x-left-out") && axum::body::to_bytes(broken.into_body(), usize::MAX).await.is_err());
    }

    #[test]
    fn the_camera_report_has_a_cell_for_every_heading_and_says_what_is_not_known_with_nothing() {
        use crate::sysstatus::{CamState, DeviceRow};
        let r = DeviceRow { id: "1".into(), name: "=Gate".into(), recorder_id: String::new(), recorder_name: "Rec".into(), hardware_id: String::new(), hardware_name: "Axis".into(), address: "http://192.0.2.10".into(),
            enabled: true, state: CamState::Online, reason: String::new(), recording: false, recording_off: true, motion: false, overflow: false, db_repair: false, width: Some(1920), height: Some(1080), codec: Some("H.264".into()),
            fps: Some(14.96), fps_requested: None, bytes_per_second: Some(500_000), used_bytes: Some(3 * 1_048_576), at: None };
        let row = camera_row((r, "P3245".into()));
        assert_eq!(row.len(), CAMERA_HEAD.len());
        assert_eq!(row, ["=Gate", "Yes", "Online", "", "No", "No", "Rec", "Axis", "P3245", "http://192.0.2.10", "1920x1080", "15", "", "H.264", "4000", "3"]);
        // a name that a spreadsheet would take for a formula is written as text (`file` writes every cell)
        assert!(support::csv(&[row]).starts_with("'=Gate,"));
    }
}
