//! Reports: every role with its users, and for every user whether it is activated or disabled in
//! Milestone (a PDF and an Excel file); the camera permissions, which role can do what on which
//! camera (a PDF and a CSV file); and the camera report, every camera as the system status knows
//! it (a CSV file). Written by schedules (every day, week or month at a set time) or at once from
//! the page, where a run can also be cancelled; kept for at most a year.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::future::Future;
use std::pin::Pin;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime};

use chrono::{Datelike, Local, NaiveDate, NaiveDateTime, NaiveTime};
use rust_xlsxwriter::{Format, Workbook, XlsxError};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::store::Store;
use crate::sync::Conn;

pub const MAX_KEEP_DAYS: u32 = 365;
const PREFIX: &str = "roles-and-users-";
/// The camera permissions of all roles (PDF and CSV; earlier versions wrote PDF and Excel).
const OLD_PREFIX: &str = "camera-permissions-";
/// The same, with the name saying which cameras are in it: only the enabled ones, or all of them.
/// A file with the plain prefix above is from before the name said so.
const ENABLED_PREFIX: &str = "camera-permissions-enabled-";
const ALL_PREFIX: &str = "camera-permissions-all-";
/// What a kept report of roles and users or camera permissions is about, by the prefix of its file,
/// in the order they are tried.
const PREFIXES: [(&str, &str); 4] = [(PREFIX, "users"), (ENABLED_PREFIX, "enabled"), (ALL_PREFIX, "all"), (OLD_PREFIX, "cameras")];
/// The reports of one CSV file each, written by `api::csv_report` (the camera report as
/// `GET /api/status/cameras/csv` hands it out): (word of a schedule and of `reports/run?kind=`,
/// prefix of the file, what it is about in the list of reports, name).
pub const CSV_REPORTS: [(&str, &str, &str, &str); 12] = [
    ("cameras", "camera-report-", "status", "Camera report"),
    ("storage", "storage-report-", "storage", "Storage report"),
    ("recorders", "recording-servers-", "recorders", "Recording servers"),
    ("disabled", "disabled-devices-", "disabled", "Disabled devices"),
    ("counts", "device-counts-", "counts", "Device counts"),
    ("alarms", "open-alarms-", "alarms", "Open alarms"),
    ("retention", "retention-check-", "retention", "Retention check"),
    ("security", "security-check-", "security", "Security check"),
    ("models", "camera-models-", "models", "Models and firmware"),
    ("naming", "naming-check-", "naming", "Naming check"),
    ("clocks", "camera-clocks-", "clocks", "Camera clocks"),
    ("downtime", "camera-downtime-", "downtime", "Camera downtime"),
];
/// The reports a schedule writes, by the word of its `report`, with their names.
pub fn scheduled() -> impl Iterator<Item = (&'static str, &'static str)> {
    [("users", "Roles and users"), ("cameraPermissions", "Camera permissions"), ("cameraPermissionsAll", "Camera permissions with disabled cameras")].into_iter().chain(CSV_REPORTS.iter().map(|(word, _, _, name)| (*word, *name)))
}

/// The prefixes of the files of every report with what each is about, in the order they are tried.
fn prefixes() -> impl Iterator<Item = (&'static str, &'static str)> {
    PREFIXES.into_iter().chain(CSV_REPORTS.iter().map(|(_, prefix, about, _)| (*prefix, *about)))
}

/// The CSV report of a word, by its place in `CSV_REPORTS`.
pub fn csv_report(word: &str) -> Option<&'static (&'static str, &'static str, &'static str, &'static str)> {
    CSV_REPORTS.iter().find(|r| r.0 == word)
}
pub const SCHEDULES_AT_MOST: usize = 20;
const NAMING_AT_MOST: usize = 200;

/// Whether a name fits a naming pattern: `*` any text, `#` one digit, `?` one character, the rest
/// itself without regard to case. The whole name must fit.
pub fn fits(pattern: &str, name: &str) -> bool {
    let p: Vec<char> = pattern.to_lowercase().chars().collect();
    let n: Vec<char> = name.to_lowercase().chars().collect();
    // Greedy with one step back to the last star, as a shell does: no recursion, at most |p|·|n| steps.
    let (mut i, mut j, mut star, mut from) = (0, 0, None, 0);
    while j < n.len() {
        match p.get(i) {
            Some('*') => {
                star = Some(i);
                from = j;
                i += 1;
            }
            Some(c) if *c == n[j] || *c == '?' || (*c == '#' && n[j].is_ascii_digit()) => {
                i += 1;
                j += 1;
            }
            _ => match star {
                Some(at) => {
                    i = at + 1;
                    from += 1;
                    j = from;
                }
                None => return false,
            },
        }
    }
    p[i..].iter().all(|c| *c == '*')
}
const WEEKDAYS: [&str; 7] = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];
/// How a CSV report of `CSV_REPORTS` is read, by its word: the system status lives beside the
/// reports, not in them. Else the sentence why it could not be.
pub type CsvSource = Box<dyn Fn(&'static str) -> Pin<Box<dyn Future<Output = Result<Vec<u8>, String>> + Send>> + Send + Sync>;
const CANCELLED: &str = "The report was cancelled";

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ReportSettings {
    /// The one daily report of roles and users of a version before schedules, and its time
    /// "HH:MM": read once into `schedules`, never written again.
    #[serde(skip_serializing)]
    pub enabled: bool,
    #[serde(skip_serializing)]
    pub time: String,
    pub keep_days: u32,
    /// Where the files go, for every report. Empty: the service's own folder.
    pub folder: String,
    /// None only in settings of a version before schedules.
    pub schedules: Option<Vec<Schedule>>,
    /// The pattern camera names are checked against by the naming check (`fits`); empty: none set.
    pub naming: String,
}

impl Default for ReportSettings {
    fn default() -> Self {
        ReportSettings { enabled: true, time: "06:00".into(), keep_days: MAX_KEEP_DAYS, folder: String::new(), schedules: None, naming: String::new() }
    }
}

impl ReportSettings {
    /// Settings of a version before schedules as the one schedule they meant (id "daily").
    fn with_schedules(mut self) -> Self {
        if self.schedules.is_none() {
            let time = if clock(&self.time).is_some() { self.time.clone() } else { "06:00".into() };
            self.schedules = Some(vec![Schedule { id: "daily".into(), report: "users".into(), every: "day".into(), day: 0, time, enabled: self.enabled }]);
        }
        self
    }

    pub fn schedules(&self) -> &[Schedule] {
        self.schedules.as_deref().unwrap_or(&[])
    }
}

fn clock(time: &str) -> Option<NaiveTime> {
    NaiveTime::parse_from_str(time.trim(), "%H:%M").ok()
}

/// One report written every day, week or month at a time of day.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Schedule {
    /// Made by the service when empty.
    #[serde(default)]
    pub id: String,
    /// A word of `scheduled()`.
    pub report: String,
    /// "day", "week" or "month".
    pub every: String,
    /// The day of a week (1 Monday to 7 Sunday) or of a month (1 to 28: every month has it); 0 for every day.
    #[serde(default)]
    pub day: u32,
    /// "HH:MM".
    pub time: String,
    #[serde(default = "on")]
    pub enabled: bool,
}

fn on() -> bool {
    true
}

impl Schedule {
    /// What it writes; None for a word that is not known.
    pub fn what(&self) -> Option<What> {
        Some(match self.report.as_str() {
            "users" => What::Users,
            "cameraPermissions" => What::Cameras { disabled: false },
            "cameraPermissionsAll" => What::Cameras { disabled: true },
            word => What::Csv(csv_report(word)?.0),
        })
    }

    pub fn name(&self) -> &'static str {
        scheduled().find(|(word, _)| *word == self.report).map_or("Report", |(_, name)| name)
    }

    /// The schedule in words, for Activity and the log: "Camera report every Monday at 06:00".
    pub fn words(&self) -> String {
        let when = match self.every.as_str() {
            "week" => format!("every {}", WEEKDAYS.get((self.day as usize).wrapping_sub(1)).unwrap_or(&"week")),
            "month" => format!("every month on day {}", self.day),
            _ => "every day".into(),
        };
        format!("{} {when} at {}{}", self.name(), self.time, if self.enabled { "" } else { " (off)" })
    }

    /// Whether it can be kept, else the sentence.
    fn check(&self) -> Result<(), String> {
        self.what().ok_or("This kind of report cannot be scheduled.")?;
        clock(&self.time).ok_or("The time must be like 06:00")?;
        match self.every.as_str() {
            "day" => Ok(()),
            "week" if (1..=7).contains(&self.day) => Ok(()),
            "week" => Err("Choose the day of the week.".into()),
            "month" if (1..=28).contains(&self.day) => Ok(()),
            "month" => Err("A monthly report is written on a day from 1 to 28, which every month has.".into()),
            _ => Err("A report is written every day, every week or every month.".into()),
        }
    }

    fn falls_on(&self, day: NaiveDate) -> bool {
        match self.every.as_str() {
            "week" => day.weekday().number_from_monday() == self.day,
            "month" => day.day() == self.day,
            _ => true,
        }
    }

    /// The last moment it was to be written at, `now` included, within a month.
    fn last_due(&self, now: NaiveDateTime) -> Option<NaiveDateTime> {
        let time = clock(&self.time)?;
        (0..=31).filter_map(|back| now.date().checked_sub_days(chrono::Days::new(back))).find(|d| self.falls_on(*d) && d.and_time(time) <= now).map(|d| d.and_time(time))
    }

    /// The next moment it is to be written at, after `now`.
    fn next_after(&self, now: NaiveDateTime) -> Option<NaiveDateTime> {
        let time = clock(&self.time)?;
        (0..=31).filter_map(|ahead| now.date().checked_add_days(chrono::Days::new(ahead))).find(|d| self.falls_on(*d) && d.and_time(time) > now).map(|d| d.and_time(time))
    }
}

/// Which report a run writes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum What {
    /// Roles and their users: the daily report.
    Users,
    /// What every role can do on every camera; `disabled`: the cameras that are switched off too.
    Cameras { disabled: bool },
    /// A CSV report of `CSV_REPORTS`, by its word.
    Csv(&'static str),
}

#[derive(Clone, Default)]
struct Progress {
    running: bool,
    /// Started from the page: only such a run can be cancelled.
    manual: bool,
    cancel: bool,
    done: usize,
    total: usize,
    last_error: Option<String>,
}

/// What the scheduled runs remember besides the setting `report.lastRuns`.
#[derive(Default)]
struct Daily {
    /// The day each schedule last wrote for, by its id, should the database not take the setting.
    written: HashMap<String, String>,
    /// The day, the report and the reason of the failures that Activity has: said once, not with every try.
    failed: HashSet<(String, String, String)>,
    /// When a schedule that failed is tried again, by its id.
    retry: HashMap<String, Instant>,
}

pub struct Reports {
    dir: PathBuf,
    store: Arc<Store>,
    conn: Arc<Conn>,
    progress: Mutex<Progress>,
    daily: Mutex<Daily>,
    /// Why the folder of the reports cannot be written to, as it was last tried, and when.
    folder: Mutex<Option<(Instant, Option<String>)>>,
    csv: OnceLock<CsvSource>,
}

/// Whether the service can write into `dir`, by doing it: else the sentence. It runs as an
/// account of its own, not as who chose the folder, and after an upgrade as another one than before.
fn writable(dir: &std::path::Path) -> Result<(), String> {
    let needs = |e: std::io::Error| format!("{e}. The account the service runs as ({}) needs the right to write there", crate::win::process_account());
    std::fs::create_dir_all(dir).map_err(|e| format!("The service cannot create {}: {}", dir.display(), needs(e)))?;
    let probe = dir.join(".openxclient-write-test");
    std::fs::write(&probe, b"").map_err(|e| format!("The service cannot write to {}: {}", dir.display(), needs(e)))?;
    let _ = std::fs::remove_file(probe);
    Ok(())
}

const NOT_LOCAL: &str = r"Reports are written to a folder on a drive of this computer, like D:\Reports. A network share is not used";

/// A folder as the whole path on a drive letter, and that letter. `\\?\C:\x` is the long way to
/// write `C:\x`; everything else that starts with two slashes is a share, a device or a volume.
fn drive_path(path: &str) -> Result<(PathBuf, char), String> {
    let path = path.trim();
    let slash = |c: char| c == '\\' || c == '/';
    let rest: Vec<char> = path.strip_prefix(r"\\?\").unwrap_or(path).chars().collect();
    match rest[..] {
        // A second colon would name a stream of a file, not a folder.
        [drive, ':', after, ..] if drive.is_ascii_alphabetic() && slash(after) && !rest[2..].contains(&':') => Ok((PathBuf::from(path), drive.to_ascii_uppercase())),
        _ if path.chars().take(2).filter(|c| slash(*c)).count() == 2 => Err(NOT_LOCAL.into()),
        _ => Err(r"Give the whole path of the folder, like D:\Reports".into()),
    }
}

/// The folder a path names, when it is one on a drive of this computer. The service would sign
/// in to a share with the account of the computer, at whatever host the path names: refused.
pub fn local_folder(path: &str) -> Result<PathBuf, String> {
    let (dir, drive) = drive_path(path)?;
    if crate::win::drive_is_remote(drive) {
        return Err(format!("{drive}: is a network drive. {NOT_LOCAL}"));
    }
    Ok(dir)
}

/// Whether a schedule is to write now: its last moment has come and its day has no report yet.
/// A day that was missed (the service was stopped) is not made up for, unless it is the day of a
/// weekly or monthly report within the last week.
fn due(now: NaiveDateTime, s: &Schedule, written: Option<&str>) -> bool {
    let Some(at) = s.last_due(now) else { return false };
    let fresh = if s.every == "day" { at.date() == now.date() } else { now - at < chrono::Duration::days(7) };
    fresh && written.is_none_or(|w| w < at.date().to_string().as_str())
}

#[derive(Clone)]
struct User {
    name: String,
    account: String,
    /// "Basic" or "Windows".
    kind: &'static str,
    /// Whether a basic user can log in. Milestone does not say this of Windows accounts.
    enabled: Option<bool>,
    /// Disabled by a work schedule of this service, until the next shift.
    off_shift: bool,
    /// The roles the user is in, for the list of all users.
    roles: Vec<String>,
}

impl User {
    fn status(&self) -> &'static str {
        match self.enabled {
            Some(true) => "Activated",
            Some(false) => "Disabled",
            None => "-",
        }
    }
    fn note(&self) -> &'static str {
        if self.enabled == Some(false) && self.off_shift { "Off shift (work schedule)" } else { "" }
    }
    fn disabled(&self) -> bool {
        self.enabled == Some(false)
    }
}

struct RoleData {
    name: String,
    description: String,
    users: Vec<User>,
}

impl RoleData {
    fn disabled(&self) -> usize {
        self.users.iter().filter(|u| u.disabled()).count()
    }
}

struct Data {
    site: String,
    version: String,
    created: NaiveDateTime,
    roles: Vec<RoleData>,
    /// Every basic user, and every Windows account that is in a role.
    users: Vec<User>,
}

/// The id and the kind of a report file, and whether it is about camera permissions.
/// (id, kind of file, what it is about: "users", or for camera permissions "enabled", "all" or "cameras").
fn parse(file_name: &str) -> Option<(&str, &str, &'static str)> {
    let (rest, about) = prefixes().find_map(|(prefix, about)| file_name.strip_prefix(prefix).map(|rest| (rest, about)))?;
    let (id, kind) = rest.rsplit_once('.')?;
    (matches!(kind, "pdf" | "xlsx" | "csv") && id.starts_with(|c: char| c.is_ascii_digit())).then_some((id, kind, about))
}

impl Reports {
    pub fn new(dir: PathBuf, store: Arc<Store>, conn: Arc<Conn>) -> Reports {
        let _ = std::fs::create_dir_all(&dir);
        Reports { dir, store, conn, progress: Mutex::new(Progress::default()), daily: Mutex::new(Daily::default()), folder: Mutex::new(None), csv: OnceLock::new() }
    }

    /// How the CSV reports are read; set once at the start.
    pub fn csv_reports_from(&self, source: CsvSource) {
        let _ = self.csv.set(source);
    }

    /// Tries the folder of the reports, at the start and once an hour: a folder the service
    /// cannot write to is one WARN line while it lasts and an entry in Activity once a day, and
    /// the Reports page says it (`folderError`). Without this the daily report would only fail
    /// at its time, which nobody watches.
    pub fn check_folder(&self) -> Option<String> {
        let dir = self.dir();
        let said = writable(&dir).err().map(|e| format!("{e}. Until then no report is written."));
        match &said {
            Some(e) => {
                crate::log::trouble("report", "folder writable", &format!("the folder of the reports cannot be written to {} {}", crate::log::kv("folder", &dir.to_string_lossy()), crate::log::kv("said", e)));
                let today = Local::now().date_naive().to_string();
                if self.store.setting("report.folderSaid").as_deref() != Some(today.as_str()) {
                    self.store.set_setting("report.folderSaid", &today);
                    self.store.audit("", "Report folder", &crate::log::without_os_error(e), false);
                }
            }
            None => crate::log::recovered("report", "folder writable", "the folder of the reports can be written to"),
        }
        *self.folder.lock().unwrap_or_else(|e| e.into_inner()) = Some((Instant::now(), said.clone()));
        said
    }

    /// What `check_folder` last said, tried anew when that is a minute old.
    fn folder_error(&self) -> Option<String> {
        let kept = self.folder.lock().unwrap_or_else(|e| e.into_inner()).clone();
        match kept {
            Some((at, said)) if at.elapsed() < Duration::from_secs(60) => said,
            _ => self.check_folder(),
        }
    }

    /// The folder the reports are written to and listed from. A folder an earlier version took
    /// that is not on this computer is not used any more: the service's own is.
    pub fn dir(&self) -> PathBuf {
        let folder = self.settings().folder;
        if folder.trim().is_empty() {
            return self.dir.clone();
        }
        match local_folder(&folder) {
            Ok(dir) => {
                crate::log::recovered("report", "folder", "the folder of the reports");
                dir
            }
            Err(e) => {
                crate::log::trouble("report", "folder", &format!("the chosen folder of the reports is not used, the reports go to the service's own {} {}", crate::log::kv("folder", folder.trim()), crate::log::kv("said", &e)));
                self.dir.clone()
            }
        }
    }

    fn daily(&self) -> std::sync::MutexGuard<'_, Daily> {
        self.daily.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The day each schedule last wrote for (`report.lastRuns`); the one of a version before
    /// schedules is in `report.lastDaily`.
    fn runs(&self) -> BTreeMap<String, String> {
        let mut runs: BTreeMap<String, String> = self.store.setting("report.lastRuns").and_then(|json| serde_json::from_str(&json).ok()).unwrap_or_default();
        if let (false, Some(day)) = (runs.contains_key("daily"), self.store.setting("report.lastDaily")) {
            runs.insert("daily".into(), day);
        }
        runs
    }

    fn keep_runs(&self, runs: &BTreeMap<String, String>) {
        self.store.set_setting("report.lastRuns", &serde_json::to_string(runs).unwrap_or_default());
    }

    /// The day a schedule last wrote for, as the setting or this run knows it.
    fn written(&self, id: &str) -> Option<String> {
        let kept = self.runs().remove(id);
        self.daily().written.get(id).cloned().max(kept)
    }

    fn wrote(&self, id: &str, day: &str) {
        self.daily().written.insert(id.into(), day.into());
        let mut runs = self.runs();
        runs.insert(id.into(), day.into());
        self.keep_runs(&runs);
    }

    /// A schedule seen for the first time does not make up for a moment that has passed: its
    /// first report comes at its next one. Schedules that are gone are forgotten.
    fn mark_new(&self, schedules: &[Schedule], now: NaiveDateTime) {
        let mut runs = self.runs();
        let before = runs.clone();
        runs.retain(|id, _| schedules.iter().any(|s| &s.id == id));
        for s in schedules {
            runs.entry(s.id.clone()).or_insert_with(|| s.last_due(now).map(|at| at.date().to_string()).unwrap_or_default());
        }
        if runs != before {
            self.keep_runs(&runs);
        }
    }

    /// Whether Activity does not have this failure of a scheduled report yet: one entry a day,
    /// report and reason, however often it is tried. Numbers do not make another reason ("again in 37 s").
    fn new_daily_failure(&self, day: &str, report: &str, reason: &str) -> bool {
        let mut daily = self.daily();
        daily.failed.retain(|(d, ..)| d == day);
        daily.failed.insert((day.to_string(), report.to_string(), crate::log::without_numbers(reason)))
    }

    fn progress(&self) -> std::sync::MutexGuard<'_, Progress> {
        self.progress.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn settings(&self) -> ReportSettings {
        let mut s: ReportSettings = self.store.setting("report").and_then(|json| serde_json::from_str::<ReportSettings>(&json).ok()).unwrap_or_default().with_schedules();
        s.keep_days = s.keep_days.clamp(1, MAX_KEEP_DAYS);
        if let Some(list) = s.schedules.as_mut() {
            list.retain(|one| one.check().is_ok());
        }
        s
    }

    pub fn save_settings(&self, s: &ReportSettings) -> Result<(), String> {
        if s.keep_days < 1 || s.keep_days > MAX_KEEP_DAYS {
            return Err(format!("Reports are kept for 1 to {MAX_KEEP_DAYS} days"));
        }
        let mut s = s.clone().with_schedules();
        let list = s.schedules.take().unwrap_or_default();
        if list.len() > SCHEDULES_AT_MOST {
            return Err(format!("At most {SCHEDULES_AT_MOST} reports can be scheduled"));
        }
        let mut schedules: Vec<Schedule> = vec![];
        for mut one in list {
            one.check()?;
            one.time = clock(&one.time).map(|t| t.format("%H:%M").to_string()).unwrap_or_default();
            if one.every == "day" {
                one.day = 0;
            }
            if schedules.iter().any(|s| (&s.report, &s.every, s.day, &s.time) == (&one.report, &one.every, one.day, &one.time)) {
                return Err(format!("{} is scheduled at that time already.", one.words()));
            }
            let fit = one.id.len() <= 40 && one.id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
            if one.id.is_empty() || !fit || schedules.iter().any(|s| s.id == one.id) {
                one.id = uuid::Uuid::new_v4().simple().to_string()[..12].to_string();
            }
            schedules.push(one);
        }
        s.schedules = Some(schedules);
        s.folder = s.folder.trim().to_string();
        s.naming = s.naming.trim().to_string();
        if s.naming.chars().count() > NAMING_AT_MOST || s.naming.chars().any(char::is_control) {
            return Err(format!("A naming pattern is one line of at most {NAMING_AT_MOST} characters."));
        }
        if !s.folder.is_empty() {
            // The folder must be on this computer, exist or be creatable, and the service must be
            // able to write there: it runs as an account of its own, not as who chose the folder.
            writable(&local_folder(&s.folder)?)?;
        }
        let s = &s;
        // `report.lastRuns` is the day each schedule wrote for and nothing else: a save leaves it
        // alone, so no day is skipped and none is written twice whatever the new time is.
        self.store.try_set_setting("report", &serde_json::to_string(s).map_err(|e| e.to_string())?)?;
        self.mark_new(s.schedules(), Local::now().naive_local());
        self.clean(s.keep_days);
        self.check_folder();
        Ok(())
    }

    /// The settings, how far a run is, and the reports that are kept, newest first.
    pub fn overview(&self) -> Value {
        let settings = self.settings();
        let p = self.progress().clone();
        // (id, about camera permissions) -> the sizes of the PDF, the Excel file and the CSV file
        let mut ids = BTreeMap::<(String, &'static str), (u64, u64, u64)>::new();
        for entry in std::fs::read_dir(self.dir()).into_iter().flatten().flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            let Some((id, kind, old)) = parse(&name) else { continue };
            let size = entry.metadata().map(|m| m.len()).unwrap_or(0);
            let known = ids.entry((id.to_string(), old)).or_default();
            match kind {
                "pdf" => known.0 = size,
                "xlsx" => known.1 = size,
                _ => known.2 = size,
            }
        }
        let reports: Vec<Value> = ids
            .iter()
            .rev()
            .map(|((id, old), (pdf, xlsx, csv))| {
                let created = NaiveDateTime::parse_from_str(id, "%Y-%m-%d_%H%M%S").ok().map(|t| t.format("%Y-%m-%dT%H:%M:%S").to_string());
                // `kind`: "users", what a CSV report is about ("status" the camera report), else camera permissions;
                // `name` of a CSV report; `disabledCameras`: whether the disabled cameras are in it, null for a report that does not say.
                let csv_name = CSV_REPORTS.iter().find(|r| r.2 == *old).map(|r| r.3);
                json!({ "id": id, "created": created, "pdf": pdf, "xlsx": xlsx, "csv": csv, "kind": old, "name": csv_name, "cameraPermissions": *old != "users" && csv_name.is_none(), "disabledCameras": match *old { "all" => Some(true), "enabled" => Some(false), _ => None } })
            })
            .collect();
        let now = Local::now().naive_local();
        let stamp = |t: NaiveDateTime| t.format("%Y-%m-%dT%H:%M:%S").to_string();
        // When each schedule writes next: now while it is due and waits for its turn.
        let next_of: BTreeMap<String, String> = settings
            .schedules()
            .iter()
            .filter(|s| s.enabled)
            .filter_map(|s| if due(now, s, self.written(&s.id).as_deref()) { Some(now) } else { s.next_after(now) }.map(|t| (s.id.clone(), stamp(t))))
            .collect();
        let next = next_of.values().min().cloned();
        json!({
            "settings": settings, "kinds": scheduled().map(|(word, name)| json!({ "report": word, "name": name })).collect::<Vec<_>>(), "nextOf": next_of, "schedulesAtMost": SCHEDULES_AT_MOST, "folder": self.dir().to_string_lossy(), "defaultFolder": self.dir.to_string_lossy(), "maxKeepDays": MAX_KEEP_DAYS,
            // Why nothing can be written there now (the rights of the folder), or null.
            "folderError": self.folder_error(),
            "running": p.running, "canCancel": p.running && p.manual && !p.cancel, "cancelling": p.running && p.cancel, "done": p.done, "total": p.total, "lastError": p.last_error,
            "next": next, "reports": reports,
        })
    }

    /// The path of a kept file. The name is checked, so nothing outside the folder can be asked for.
    pub fn file(&self, id: &str, kind: &str) -> Option<PathBuf> {
        if !matches!(kind, "pdf" | "xlsx" | "csv") || id.is_empty() || !id.chars().all(|c| c.is_ascii_digit() || c == '-' || c == '_') {
            return None;
        }
        let dir = self.dir();
        prefixes().map(|(prefix, _)| dir.join(format!("{prefix}{id}.{kind}"))).find(|path| path.is_file())
    }

    pub fn delete(&self, id: &str) -> bool {
        let mut any = false;
        for kind in ["pdf", "xlsx", "csv"] {
            while let Some(path) = self.file(id, kind) {
                if std::fs::remove_file(path).is_err() {
                    break;
                }
                any = true;
            }
        }
        any
    }

    /// Removes reports older than `keep_days`.
    fn clean(&self, keep_days: u32) {
        let limit = SystemTime::now() - Duration::from_secs(u64::from(keep_days.clamp(1, MAX_KEEP_DAYS)) * 86400);
        for entry in std::fs::read_dir(self.dir()).into_iter().flatten().flatten() {
            if parse(&entry.file_name().to_string_lossy()).is_none() {
                continue;
            }
            if entry.metadata().and_then(|m| m.modified()).map(|t| t < limit).unwrap_or(false) {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }

    /// Marks a run as started, so that no second one starts and the page sees it at once.
    /// `manual`: started from the page, so it can be cancelled there. Follow it with `generate`.
    pub fn begin(&self, manual: bool) -> Result<(), String> {
        let mut p = self.progress();
        if p.running {
            return Err("A report is being written already".into());
        }
        *p = Progress { running: true, manual, ..Progress::default() };
        Ok(())
    }

    /// Stops the run that was started from the page. Answers whether there was one to stop.
    pub fn cancel(&self) -> bool {
        let mut p = self.progress();
        if !(p.running && p.manual) {
            return false;
        }
        p.cancel = true;
        true
    }

    fn go_on(&self) -> Result<(), String> {
        if self.progress().cancel { Err(CANCELLED.into()) } else { Ok(()) }
    }

    /// The last look, once the files are there. From here on the run cannot be cancelled any more,
    /// so a "Cancel" that comes too late is refused instead of answered while the report stays.
    fn last_look(&self) -> Result<(), String> {
        let mut p = self.progress();
        if p.cancel {
            return Err(CANCELLED.into());
        }
        p.manual = false;
        Ok(())
    }

    /// Writes the report of a run that `begin` started. `who` is the user that asked; empty for the daily run.
    pub async fn generate(&self, who: &str, what: What) -> Result<String, String> {
        let (title, files) = match what {
            What::Users => ("Roles and users", "PDF, Excel"),
            What::Cameras { disabled: true } => ("Camera permissions with disabled cameras", "PDF, CSV"),
            What::Cameras { disabled: false } => ("Camera permissions without disabled cameras", "PDF, CSV"),
            What::Csv(word) => (csv_report(word).map_or("Report", |r| r.3), "CSV"),
        };
        let timer = crate::log::timer("report", format!("{} {}", title.to_lowercase(), crate::log::kv("by", if who.is_empty() { "a schedule" } else { who })), 60_000);
        let result = match what {
            What::Users => self.write().await,
            What::Cameras { disabled } => self.write_cameras(disabled).await,
            What::Csv(word) => self.write_csv(word).await,
        };
        let cancelled = result.as_ref().is_err_and(|e| e == CANCELLED);
        // A schedule tries again every ten minutes while it fails: the first failure of a day,
        // report and reason is an error and an entry of Activity, the same one again is neither.
        let again = who.is_empty() && result.as_ref().is_err_and(|e| !cancelled && !self.new_daily_failure(&Local::now().date_naive().to_string(), title, e));
        match &result {
            Ok(id) => timer.done(&format!("written as {id}")),
            Err(_) if cancelled => timer.done("cancelled"),
            Err(e) if again => crate::log::trouble("report", "daily", &format!("the daily report failed again {}", crate::log::kv("said", e))),
            Err(e) => timer.failed(e),
        }
        {
            let mut p = self.progress();
            p.running = false;
            p.cancel = false;
            p.last_error = result.as_ref().err().filter(|_| !cancelled).cloned();
        }
        match &result {
            Ok(id) => self.store.audit(who, "Report written", &format!("{title} {id} ({files})"), true),
            Err(_) if cancelled => self.store.audit(who, "Report cancelled", "", true),
            Err(_) if again => {}
            Err(e) => self.store.audit(who, "Report written", e, false),
        }
        self.clean(self.settings().keep_days);
        result
    }

    async fn write(&self) -> Result<String, String> {
        let data = self.collect().await?;
        self.go_on()?;
        let id = data.created.format("%Y-%m-%d_%H%M%S").to_string();
        self.both([format!("{PREFIX}{id}.pdf"), format!("{PREFIX}{id}.xlsx")], move |pdf, xlsx| {
            std::fs::write(pdf, pdf_report(&data)).map_err(|e| format!("Cannot write {}: {e}", pdf.display()))?;
            excel_report(&data, xlsx).map_err(|e| format!("Cannot write the Excel file: {e}"))
        })
        .await?;
        Ok(id)
    }

    /// Writes the two files of a report. When one cannot be written, or the run was cancelled
    /// meanwhile, neither stays: the daily run tries again every ten minutes, and each try would
    /// leave half a report in the list.
    async fn both(&self, names: [String; 2], write: impl FnOnce(&Path, &Path) -> Result<(), String> + Send + 'static) -> Result<(), String> {
        let dir = self.dir();
        let files = names.map(|name| dir.join(name));
        let [one, other] = files.clone();
        let written = tokio::task::spawn_blocking(move || {
            std::fs::create_dir_all(&dir).map_err(|e| format!("Cannot create {}: {e}", dir.display()))?;
            write(&one, &other)
        })
        .await
        .map_err(|e| e.to_string())
        .and_then(|done| done)
        .and_then(|()| self.last_look());
        if written.is_err() {
            for file in files {
                let _ = std::fs::remove_file(file);
            }
        }
        written
    }

    /// A CSV report of `CSV_REPORTS`, of everything the service account sees (the status is asked
    /// anew first). One file, so nothing half stays.
    async fn write_csv(&self, word: &'static str) -> Result<String, String> {
        let (_, prefix, _, _) = csv_report(word).ok_or("This kind of report is not known.")?;
        let source = self.csv.get().ok_or("This report cannot be written here.")?;
        let bytes = source(word).await?;
        self.go_on()?;
        let mut created = Local::now().naive_local();
        while self.file(&created.format("%Y-%m-%d_%H%M%S").to_string(), "csv").is_some() {
            created += chrono::Duration::seconds(1);
        }
        let id = created.format("%Y-%m-%d_%H%M%S").to_string();
        let dir = self.dir();
        let path = dir.join(format!("{prefix}{id}.csv"));
        let file = path.clone();
        let written = tokio::task::spawn_blocking(move || {
            std::fs::create_dir_all(&dir).map_err(|e| format!("Cannot create {}: {e}", dir.display()))?;
            std::fs::write(&file, bytes).map_err(|e| format!("Cannot write {}: {e}", file.display()))
        })
        .await
        .map_err(|e| e.to_string())
        .and_then(|done| done)
        .and_then(|()| self.last_look());
        if written.is_err() {
            let _ = std::fs::remove_file(path);
        }
        written.map(|()| id)
    }

    /// The camera permissions, as `write` does the roles and users.
    async fn write_cameras(&self, with_disabled: bool) -> Result<String, String> {
        let mut data = self.collect_cameras(with_disabled).await?;
        self.go_on()?;
        // The id is the second it was written at: never that of a report that is there already.
        while self.file(&data.created.format("%Y-%m-%d_%H%M%S").to_string(), "pdf").is_some() {
            data.created += chrono::Duration::seconds(1);
        }
        let id = data.created.format("%Y-%m-%d_%H%M%S").to_string();
        let prefix = if with_disabled { ALL_PREFIX } else { ENABLED_PREFIX };
        self.both([format!("{prefix}{id}.pdf"), format!("{prefix}{id}.csv")], move |pdf, csv| {
            std::fs::write(pdf, camera_pdf(&data)).map_err(|e| format!("Cannot write {}: {e}", pdf.display()))?;
            std::fs::write(csv, camera_csv(&data)).map_err(|e| format!("Cannot write {}: {e}", csv.display()))
        })
        .await?;
        Ok(id)
    }

    /// What every role can do on every camera: its effective permissions, one quick request per
    /// role (about 10 ms on 2026 R2), six at a time, with the login of the service. Three more
    /// requests for the site, the roles and the cameras, whatever their number.
    async fn collect_cameras(&self, with_disabled: bool) -> Result<CameraData, String> {
        let client = self.conn.need().map_err(|e| e.message)?;
        let msg = |e: crate::milestone::MsError| e.message;
        let (site, roles, cameras, namespaces) = tokio::join!(client.site(), client.roles(), client.cameras_all(), client.security_namespaces());
        let ((site, version), mut roles, cameras) = (site.map_err(msg)?, roles.map_err(msg)?, cameras.map_err(msg)?);
        let ns = namespaces.map_err(msg)?.iter().find(|n| n.resource_type == "cameras").ok_or("Milestone names no permissions for cameras.")?;
        roles.sort_by(|a, b| (a.role_type == "UserDefined").cmp(&(b.role_type == "UserDefined")).then_with(|| natural(&a.name, &b.name)));
        let mut cameras: Vec<(String, String, bool)> = cameras.iter().map(|c| (c["id"].as_str().unwrap_or("").to_lowercase(), c["name"].as_str().unwrap_or("").to_string(), c["enabled"].as_bool().unwrap_or(false))).filter(|c| with_disabled || c.2).collect();
        cameras.sort_by(|a, b| natural(&a.1, &b.1));
        self.progress().total = roles.len();
        let mut found: Vec<RolePermissions> = vec![];
        for some in roles.chunks(6) {
            self.go_on()?;
            // The built-in administrators get an empty list from Milestone though they may do everything: not asked.
            let reads = futures::future::join_all(some.iter().map(|role| async {
                if role.role_type == "UserDefined" { client.effective_permissions(&ns.id, &role.id).await.map(Some) } else { Ok(None) }
            }))
            .await;
            for (role, read) in some.iter().zip(reads) {
                match read {
                    Ok(masks) => found.push(role_permissions(&role.name, masks.as_ref(), &cameras, &ns.actions)),
                    Err(e) if e.status == Some(404) => {} // the role was deleted meanwhile
                    // Milestone answers this to administrators only; the service account is one.
                    Err(e) => return Err(e.message),
                }
            }
            self.progress().done += some.len();
        }
        Ok(CameraData { site, version, created: Local::now().naive_local(), with_disabled, actions: ns.actions.clone(), cameras: cameras.into_iter().map(|c| (c.1, c.2)).collect(), roles: found })
    }

    async fn collect(&self) -> Result<Data, String> {
        let client = self.conn.need().map_err(|e| e.message)?;
        let msg = |e: crate::milestone::MsError| e.message;
        let (site, version) = client.site().await.map_err(msg)?;
        let mut roles = client.roles().await.map_err(msg)?;
        // Administrator roles first, then by name.
        roles.sort_by_key(|r| (r.role_type == "UserDefined", r.name.to_lowercase()));
        let states = client.basic_user_states().await.map_err(msg)?;
        let off_shift = crate::shifts::locked_by_us(&self.store);
        self.progress().total = roles.len();

        // Every basic user is listed, in a role or not.
        let mut users: BTreeMap<String, User> = states
            .iter()
            .map(|(sid, (name, enabled))| (sid.clone(), User { name: name.clone(), account: name.clone(), kind: "Basic", enabled: Some(*enabled), off_shift: off_shift.contains(sid), roles: vec![] }))
            .collect();
        let mut out = Vec::new();
        for role in &roles {
            self.go_on()?;
            let mut members = Vec::new();
            for m in client.role_members(&role.id).await.map_err(msg)? {
                // A member without a SID is listed by itself: it is not the same user as another one without.
                let sid = if m.sid.is_empty() { format!("?{}/{}", role.id, members.len()) } else { m.sid.to_uppercase() };
                let basic = m.identity_type.to_lowercase().contains("basic");
                let shown = if m.display_name.is_empty() { m.account.clone() } else { m.display_name.clone() };
                let user = users.entry(sid.clone()).or_insert_with(|| User {
                    name: shown.clone(),
                    account: m.account.clone(),
                    kind: if basic { "Basic" } else { "Windows" },
                    enabled: None,
                    off_shift: false,
                    roles: vec![],
                });
                user.name = shown;
                user.roles.push(role.name.clone());
                members.push(sid);
            }
            out.push((role, members));
            self.progress().done += 1;
        }
        let roles = out
            .into_iter()
            .map(|(role, members)| {
                let mut list: Vec<User> = members.iter().filter_map(|sid| users.get(sid).cloned()).collect();
                list.sort_by_key(|u| u.name.to_lowercase());
                RoleData { name: role.name.clone(), description: role.description.clone(), users: list }
            })
            .collect();
        let mut users: Vec<User> = users.into_values().collect();
        users.sort_by_key(|u| u.name.to_lowercase());
        Ok(Data { site, version, created: Local::now().naive_local(), roles, users })
    }

    /// Watches the clock: writes each scheduled report once its moment has come.
    pub async fn run(self: Arc<Self>) {
        self.check_folder();
        self.clean(self.settings().keep_days);
        self.mark_new(self.settings().schedules(), Local::now().naive_local());
        loop {
            tokio::time::sleep(Duration::from_secs(20)).await;
            let settings = self.settings();
            for s in settings.schedules().iter().filter(|s| s.enabled) {
                let now = Local::now().naive_local();
                let (Some(what), Some(at)) = (s.what(), s.last_due(now)) else { continue };
                let waits = self.daily().retry.get(&s.id).is_some_and(|t| *t > Instant::now());
                if waits || !due(now, s, self.written(&s.id).as_deref()) {
                    continue;
                }
                // Without a connection it waits; the worker connects as soon as a login is there.
                // While a report from the page is being written, the scheduled one waits for it.
                if self.conn.client().is_none() || self.begin(false).is_err() {
                    break;
                }
                match self.generate("", what).await {
                    Ok(id) => {
                        // Kept here too: a database that does not take the setting must not make
                        // the report be written again every twenty seconds.
                        self.wrote(&s.id, &at.date().to_string());
                        self.daily().retry.remove(&s.id);
                        crate::log::recovered("report", "daily", "the scheduled reports");
                        crate::info!("scheduled report written id={id} {}", crate::log::kv("schedule", &s.words()));
                    }
                    // Milestone may be down for a moment: tried again in ten minutes, the same day.
                    // `generate` has said it, once for the day, report and reason.
                    Err(_) => {
                        self.daily().retry.insert(s.id.clone(), Instant::now() + Duration::from_secs(600));
                    }
                }
            }
        }
    }
}

// ---------- camera permissions

/// What one role can do on the cameras: a mask for each camera, in the order of the cameras.
struct RolePermissions {
    name: String,
    /// A built-in administrative role: everything on every camera.
    admin: bool,
    masks: Vec<u64>,
}

struct CameraData {
    site: String,
    version: String,
    created: NaiveDateTime,
    with_disabled: bool,
    /// Every action of the camera namespace with its bits, in Milestone's order.
    actions: Vec<(String, u64)>,
    /// Name and whether it is switched on, by name.
    cameras: Vec<(String, bool)>,
    roles: Vec<RolePermissions>,
}

/// The permissions the PDF has a column for, with a head that fits one; the CSV file has all.
const SHOWN: [(&str, &str); 10] = [
    ("GENERIC_READ", "Read"), ("VIEW_LIVE", "Live"), ("PLAYBACK", "Playback"), ("EXPORT", "Export"), ("PTZ_CONTROL", "PTZ"),
    ("ACTIVATE_PTZ_PRESET", "PTZ presets"), ("READ_BOOKMARKS", "Bookmarks"), ("SMARTSEARCH", "Smart search"), ("START_MANUAL_RECORDING", "Record"), ("GENERIC_WRITE", "Edit"),
];

/// Names as people read them: "Camera 2" before "Camera 10", capitals and small letters alike.
pub(crate) fn natural(a: &str, b: &str) -> std::cmp::Ordering {
    let (mut x, mut y) = (a.chars().peekable(), b.chars().peekable());
    loop {
        match (x.peek().copied(), y.peek().copied()) {
            (None, None) => return a.cmp(b),
            (None, _) => return std::cmp::Ordering::Less,
            (_, None) => return std::cmp::Ordering::Greater,
            (Some(p), Some(q)) if p.is_ascii_digit() && q.is_ascii_digit() => {
                let number = |it: &mut std::iter::Peekable<std::str::Chars>| {
                    let mut digits = String::new();
                    while let Some(d) = it.peek().copied().filter(char::is_ascii_digit) {
                        digits.push(d);
                        it.next();
                    }
                    digits.trim_start_matches('0').to_string()
                };
                let (m, n) = (number(&mut x), number(&mut y));
                let order = m.len().cmp(&n.len()).then_with(|| m.cmp(&n));
                if order.is_ne() {
                    return order;
                }
            }
            (Some(p), Some(q)) => {
                let order = p.to_lowercase().cmp(q.to_lowercase());
                if order.is_ne() {
                    return order;
                }
                x.next();
                y.next();
            }
        }
    }
}

/// A mask as it counts: nothing works on a camera without Read (measured on 2026 R2, also for
/// what a device group gives), so a mask without it is none.
fn gated(mask: u64, actions: &[(String, u64)]) -> u64 {
    match actions.iter().find(|a| a.0 == "GENERIC_READ") {
        Some((_, read)) if mask & read != *read => 0,
        _ => mask,
    }
}

/// The masks of one role for `cameras` (id in small letters, name, enabled). Without an answer of
/// Milestone (`None`) the role is a built-in administrative one: every bit on every camera.
fn role_permissions(name: &str, masks: Option<&std::collections::HashMap<String, u64>>, cameras: &[(String, String, bool)], actions: &[(String, u64)]) -> RolePermissions {
    let all = actions.iter().fold(0, |bits, a| bits | a.1);
    RolePermissions { name: name.to_string(), admin: masks.is_none(), masks: cameras.iter().map(|c| masks.map_or(all, |m| gated(m.get(&c.0).copied().unwrap_or(0), actions))).collect() }
}

fn can(mask: u64, bits: u64) -> bool {
    bits != 0 && mask & bits == bits
}

/// A text as a cell of a CSV file, here and in the server report, on one line. A text that starts
/// like a formula would be worked out by Excel when the file is opened (names of roles and cameras
/// are anybody's to choose): the apostrophe before it makes it plain text.
pub(crate) fn csv_cell(text: &str) -> String {
    let formula = text.starts_with(['=', '+', '-', '@', '\t', '\r', '\n']);
    let text = format!("{}{}", if formula { "'" } else { "" }, text.replace(['\r', '\n'], " "));
    if text.contains([',', '"', ';']) { format!("\"{}\"", text.replace('"', "\"\"")) } else { text }
}

/// One row for every role and camera, every permission of the namespace as a column ("Yes" or
/// nothing). With the mark Excel wants to read it as UTF-8.
fn camera_csv(d: &CameraData) -> Vec<u8> {
    let cell = csv_cell;
    let mut out = String::from("\u{feff}Role,Camera,Camera enabled");
    for (name, _) in &d.actions {
        out.push(',');
        out.push_str(&cell(&crate::catalog::label(name)));
    }
    out.push_str("\r\n");
    for role in &d.roles {
        for ((camera, enabled), mask) in d.cameras.iter().zip(&role.masks) {
            out.push_str(&format!("{},{},{}", cell(&role.name), cell(camera), if *enabled { "Yes" } else { "No" }));
            for (_, bits) in &d.actions {
                out.push_str(if can(*mask, *bits) { ",Yes" } else { "," });
            }
            out.push_str("\r\n");
        }
    }
    out.into_bytes()
}

/// Texts joined with ", " into lines that fit `width`.
fn wrap(items: &[&str], size: f32, width: f32) -> Vec<String> {
    let mut lines: Vec<String> = vec![];
    for (i, item) in items.iter().enumerate() {
        let piece = format!("{}{}", fit(item, size, false, width - 10.0), if i + 1 < items.len() { ", " } else { "" });
        match lines.last_mut() {
            Some(line) if text_width(&format!("{line}{piece}"), size, false) <= width => line.push_str(&piece),
            _ => lines.push(piece),
        }
    }
    lines
}

/// The cameras of a role that share what it can do on them (of the columns shown): the bits, and
/// the places of the cameras. The largest group first.
fn groups_of(role: &RolePermissions, shown: u64) -> Vec<(u64, Vec<usize>)> {
    let mut groups: Vec<(u64, Vec<usize>)> = vec![];
    for (i, mask) in role.masks.iter().enumerate().filter(|(_, mask)| **mask != 0) {
        match groups.iter_mut().find(|g| g.0 == mask & shown) {
            Some(group) => group.1.push(i),
            None => groups.push((mask & shown, vec![i])),
        }
    }
    groups.sort_by_key(|g| std::cmp::Reverse(g.1.len()));
    groups
}

/// First every role with the number of cameras per permission; then, for every role that can
/// reach a camera, the cameras grouped by what it can do on them. So 100 roles on 250 cameras
/// that are mostly treated alike stay a few lines per role.
fn camera_pdf(d: &CameraData) -> Vec<u8> {
    let when = d.created.format("%d.%m.%Y %H:%M").to_string();
    let columns: Vec<(&str, u64)> = SHOWN.iter().filter_map(|(name, head)| d.actions.iter().find(|a| a.0 == *name).map(|a| (*head, a.1))).collect();
    let shown = columns.iter().fold(0, |bits, c| bits | c.1);
    let (left, step) = (M + 210.0, (W - 2.0 * M - 210.0) / columns.len().max(1) as f32);
    let total = d.cameras.len();
    let mut pdf = Pdf::new();
    pdf.y -= 22.0;
    pdf.text(M, pdf.y, 22.0, true, 0.1, "Camera permissions");
    pdf.y -= 18.0;
    let which = if d.with_disabled { format!("{total} cameras, the disabled ones included") } else { format!("{total} enabled cameras") };
    pdf.text(M, pdf.y, 10.0, false, 0.4, &format!("{} · XProtect {} · {when} · {} roles · {which}", d.site, d.version, d.roles.len()));
    pdf.y -= 13.0;
    pdf.text(M, pdf.y, 8.5, false, 0.4, "What each role can do, whether set on the camera, given by a device group or by the role's overall security. Every permission is in the CSV file.");
    pdf.y -= 24.0;
    let head = |pdf: &mut Pdf, first: &str| {
        let y = pdf.y;
        pdf.text(M, y, 7.5, true, 0.35, first);
        for (i, (text, _)) in columns.iter().enumerate() {
            pdf.text(left + i as f32 * step, y, 7.5, true, 0.35, text);
        }
        pdf.line(M, y - 4.0, W - M, y - 4.0, 0.6);
        pdf.y -= 6.0;
    };
    head(&mut pdf, "Role: number of cameras");
    for role in &d.roles {
        if pdf.room(14.0) {
            pdf.y -= 10.0;
            head(&mut pdf, "Role: number of cameras");
        }
        pdf.y -= 13.0;
        let y = pdf.y;
        pdf.text(M, y, 9.0, true, 0.1, &fit(&role.name, 9.0, true, 200.0));
        for (i, (_, bits)) in columns.iter().enumerate() {
            let n = role.masks.iter().filter(|mask| can(**mask, *bits)).count();
            let text = if role.admin { "all".to_string() } else if n == 0 { "-".to_string() } else { n.to_string() };
            pdf.text(left + i as f32 * step, y, 9.0, false, if n == 0 { 0.6 } else { 0.1 }, &text);
        }
        pdf.line(M, y - 4.0, W - M, y - 4.0, 0.88);
    }

    let row_h = 12.0;
    for role in d.roles.iter().filter(|r| !r.admin) {
        let groups = groups_of(role, shown);
        if groups.is_empty() {
            continue;
        }
        let reached: usize = groups.iter().map(|g| g.1.len()).sum();
        let caption = |pdf: &mut Pdf, again: bool| {
            pdf.y -= 16.0;
            let y = pdf.y;
            let text = if again { format!("{} (continued)", role.name) } else { format!("{} ({reached} of {total} cameras)", role.name) };
            pdf.text(M, y, 12.0, true, 0.1, &fit(&text, 12.0, true, W - 2.0 * M));
            pdf.y -= 15.0;
            head(pdf, "Cameras");
        };
        pdf.y -= 10.0;
        pdf.room(16.0 + 15.0 + 6.0 + 3.0 * row_h);
        caption(&mut pdf, false);
        for (bits, places) in &groups {
            if pdf.room(2.0 * row_h) {
                caption(&mut pdf, true);
            }
            pdf.y -= row_h;
            let y = pdf.y;
            pdf.rect(M, y, W - 2.0 * M, row_h, (0.955, 0.955, 0.965));
            let count = match places.len() {
                n if n == total && total > 1 => format!("All {n} cameras"),
                1 => "1 camera".to_string(),
                n => format!("{n} cameras"),
            };
            pdf.text(M + 2.0, y + 3.5, 8.0, true, 0.1, &count);
            for (i, (_, column)) in columns.iter().enumerate() {
                if can(*bits, *column) {
                    pdf.text(left + i as f32 * step, y + 3.5, 8.0, false, 0.1, "Yes");
                }
            }
            // All cameras need no names; every other group says which they are.
            if places.len() == total && total > 1 {
                continue;
            }
            let names: Vec<&str> = places.iter().map(|i| d.cameras[*i].0.as_str()).collect();
            for line in wrap(&names, 7.5, W - 2.0 * M - 12.0) {
                if pdf.room(10.0) {
                    caption(&mut pdf, true);
                }
                pdf.y -= 10.0;
                let y = pdf.y;
                pdf.text(M + 8.0, y + 3.0, 7.5, false, 0.3, &line);
            }
        }
    }
    let none: Vec<&str> = d.roles.iter().filter(|r| r.masks.iter().all(|mask| *mask == 0) && !r.admin).map(|r| r.name.as_str()).collect();
    if !none.is_empty() {
        pdf.y -= 10.0;
        pdf.room(16.0 + 3.0 * 10.0);
        pdf.y -= 16.0;
        pdf.text(M, pdf.y, 12.0, true, 0.1, &format!("Roles without any of these cameras ({})", none.len()));
        pdf.y -= 4.0;
        for line in wrap(&none, 8.0, W - 2.0 * M - 4.0) {
            pdf.room(11.0);
            pdf.y -= 11.0;
            pdf.text(M + 2.0, pdf.y, 8.0, false, 0.3, &line);
        }
    }
    pdf.finish(&format!("OpenXClient · Camera permissions · {} · {when}", d.site))
}

// ---------- Excel. Every text is written with `write_string`, which makes a text cell whatever
// the text starts with: a name like "=1+1" is never a formula there.

fn excel_report(d: &Data, path: &Path) -> Result<(), XlsxError> {
    let mut book = Workbook::new();
    let bold = Format::new().set_bold();
    let title = Format::new().set_bold().set_font_size(14);
    let head = Format::new().set_bold().set_background_color(0xE7E7EC);
    let off = Format::new().set_bold().set_font_color(0xB3261E);
    let when = d.created.format("%d.%m.%Y %H:%M").to_string();

    let sheet = book.add_worksheet();
    sheet.set_name("Roles")?;
    sheet.write_string_with_format(0, 0, "Roles and users", &title)?;
    sheet.write_string(1, 0, format!("{} · XProtect {} · {when}", d.site, d.version))?;
    for (c, text) in ["Role", "Description", "Users", "Activated", "Disabled"].iter().enumerate() {
        sheet.write_string_with_format(3, c as u16, *text, &head)?;
    }
    for (i, r) in d.roles.iter().enumerate() {
        let row = 4 + i as u32;
        let basic = r.users.iter().filter(|u| u.enabled.is_some()).count();
        sheet.write_string_with_format(row, 0, &r.name, &bold)?;
        sheet.write_string(row, 1, &r.description)?;
        sheet.write_number(row, 2, r.users.len() as f64)?;
        sheet.write_number(row, 3, (basic - r.disabled()) as f64)?;
        sheet.write_number(row, 4, r.disabled() as f64)?;
    }
    sheet.set_column_width(0, 34)?;
    sheet.set_column_width(1, 50)?;
    for c in 2..=4 {
        sheet.set_column_width(c, 12)?;
    }

    let status = |sheet: &mut rust_xlsxwriter::Worksheet, row: u32, col: u16, u: &User| -> Result<(), XlsxError> {
        if u.disabled() {
            sheet.write_string_with_format(row, col, u.status(), &off)?;
        } else {
            sheet.write_string(row, col, u.status())?;
        }
        sheet.write_string(row, col + 1, u.note())?;
        Ok(())
    };

    let sheet = book.add_worksheet();
    sheet.set_name("Role users")?;
    for (c, text) in ["Role", "User", "Account", "Type", "Status", "Note"].iter().enumerate() {
        sheet.write_string_with_format(0, c as u16, *text, &head)?;
    }
    let mut row = 1;
    for r in &d.roles {
        for u in &r.users {
            sheet.write_string(row, 0, &r.name)?;
            sheet.write_string(row, 1, &u.name)?;
            sheet.write_string(row, 2, &u.account)?;
            sheet.write_string(row, 3, u.kind)?;
            status(sheet, row, 4, u)?;
            row += 1;
        }
    }
    sheet.set_freeze_panes(1, 0)?;
    if row > 1 {
        sheet.autofilter(0, 0, row - 1, 5)?;
    }
    for (c, w) in [34, 34, 34, 12, 12, 26].iter().enumerate() {
        sheet.set_column_width(c as u16, *w)?;
    }

    let sheet = book.add_worksheet();
    sheet.set_name("Users")?;
    for (c, text) in ["User", "Account", "Type", "Status", "Note", "Roles"].iter().enumerate() {
        sheet.write_string_with_format(0, c as u16, *text, &head)?;
    }
    for (i, u) in d.users.iter().enumerate() {
        let row = 1 + i as u32;
        sheet.write_string(row, 0, &u.name)?;
        sheet.write_string(row, 1, &u.account)?;
        sheet.write_string(row, 2, u.kind)?;
        status(sheet, row, 3, u)?;
        sheet.write_string(row, 5, u.roles.join(", "))?;
    }
    sheet.set_freeze_panes(1, 0)?;
    if !d.users.is_empty() {
        sheet.autofilter(0, 0, d.users.len() as u32, 5)?;
    }
    for (c, w) in [34, 34, 12, 12, 26, 60].iter().enumerate() {
        sheet.set_column_width(c as u16, *w)?;
    }
    book.save(path)
}

// ---------- PDF, written by hand: A4 across, the two standard Helvetica fonts, no other files.

const W: f32 = 842.0;
const H: f32 = 595.0;
const M: f32 = 30.0;

/// Widths of Helvetica for the characters 32 to 126, in thousandths of the font size.
const WIDTHS: [u16; 95] = [
    278, 278, 355, 556, 556, 889, 667, 191, 333, 333, 389, 584, 278, 333, 278, 278, 556, 556, 556, 556, 556, 556, 556, 556, 556, 556, 278, 278, 584, 584, 584, 556, 1015, 667, 667, 722, 722, 667, 611, 778,
    722, 278, 500, 667, 556, 833, 722, 778, 667, 778, 722, 667, 611, 722, 667, 944, 667, 667, 611, 278, 278, 278, 469, 556, 333, 556, 556, 500, 556, 556, 278, 556, 556, 222, 222, 500, 222, 833, 556, 556,
    556, 556, 333, 500, 278, 556, 500, 722, 500, 500, 500, 334, 260, 334, 584,
];

fn char_width(c: char) -> f32 {
    let n = c as u32;
    if (32..=126).contains(&n) { f32::from(WIDTHS[(n - 32) as usize]) } else { 580.0 }
}

fn text_width(text: &str, size: f32, bold: bool) -> f32 {
    text.chars().map(char_width).sum::<f32>() * size / 1000.0 * if bold { 1.07 } else { 1.0 }
}

/// Shortens a text with "…" so that it fits.
fn fit(text: &str, size: f32, bold: bool, width: f32) -> String {
    if text_width(text, size, bold) <= width {
        return text.to_string();
    }
    let mut out = String::new();
    for c in text.chars() {
        if text_width(&format!("{out}{c}…"), size, bold) > width {
            break;
        }
        out.push(c);
    }
    out.push('…');
    out
}

/// A text as a PDF string in the Windows code page the fonts are set to.
fn pdf_text(text: &str) -> Vec<u8> {
    let mut out = vec![b'('];
    for c in text.chars() {
        let byte = match c {
            '(' | ')' | '\\' => {
                out.push(b'\\');
                c as u8
            }
            ' '..='~' => c as u8,
            '\u{a0}'..='\u{ff}' => c as u32 as u8,
            '€' => 0x80,
            '…' => 0x85,
            '‘' | '’' => 0x92,
            '“' => 0x93,
            '”' => 0x94,
            '•' => 0x95,
            '–' => 0x96,
            '—' => 0x97,
            '←' | '→' => b'-',
            _ => b'?',
        };
        out.push(byte);
    }
    out.push(b')');
    out
}

struct Pdf {
    pages: Vec<Vec<u8>>,
    y: f32,
}

impl Pdf {
    fn new() -> Pdf {
        Pdf { pages: vec![Vec::new()], y: H - M }
    }
    fn page(&mut self) -> &mut Vec<u8> {
        self.pages.last_mut().expect("a page")
    }
    fn new_page(&mut self) {
        self.pages.push(Vec::new());
        self.y = H - M;
    }
    /// Starts a new page when less than `need` is left above the footer.
    fn room(&mut self, need: f32) -> bool {
        if self.y - need < M + 16.0 {
            self.new_page();
            return true;
        }
        false
    }
    fn raw(&mut self, ops: &str) {
        self.page().extend_from_slice(ops.as_bytes());
    }
    fn text(&mut self, x: f32, y: f32, size: f32, bold: bool, gray: f32, text: &str) {
        let font = if bold { "F2" } else { "F1" };
        self.raw(&format!("BT /{font} {size} Tf {gray} g {x:.1} {y:.1} Td "));
        let bytes = pdf_text(text);
        self.page().extend_from_slice(&bytes);
        self.raw(" Tj ET\n");
    }
    fn rect(&mut self, x: f32, y: f32, w: f32, h: f32, rgb: (f32, f32, f32)) {
        self.raw(&format!("{} {} {} rg {x:.1} {y:.1} {w:.1} {h:.1} re f\n", rgb.0, rgb.1, rgb.2));
    }
    fn line(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, gray: f32) {
        self.raw(&format!("{gray} G 0.4 w {x1:.1} {y1:.1} m {x2:.1} {y2:.1} l S\n"));
    }
    fn finish(mut self, footer: &str) -> Vec<u8> {
        let count = self.pages.len();
        for (i, page) in self.pages.iter_mut().enumerate() {
            let right = format!("Page {} of {count}", i + 1);
            let mut tail = Pdf { pages: vec![Vec::new()], y: 0.0 };
            tail.line(M, M + 8.0, W - M, M + 8.0, 0.8);
            tail.text(M, M - 2.0, 7.5, false, 0.45, footer);
            tail.text(W - M - text_width(&right, 7.5, false), M - 2.0, 7.5, false, 0.45, &right);
            page.extend_from_slice(&tail.pages[0]);
        }
        // Objects: 1 catalog, 2 pages, 3 and 4 the fonts, then a page and its content for each page.
        let mut out: Vec<u8> = b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n".to_vec();
        let mut offsets = Vec::new();
        let mut object = |out: &mut Vec<u8>, body: &[u8]| {
            offsets.push(out.len());
            out.extend_from_slice(format!("{} 0 obj\n", offsets.len()).as_bytes());
            out.extend_from_slice(body);
            out.extend_from_slice(b"\nendobj\n");
        };
        let kids: String = (0..count).map(|i| format!("{} 0 R ", 5 + i * 2)).collect();
        object(&mut out, b"<< /Type /Catalog /Pages 2 0 R >>");
        object(&mut out, format!("<< /Type /Pages /Kids [{kids}] /Count {count} >>").as_bytes());
        object(&mut out, b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>");
        object(&mut out, b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Bold /Encoding /WinAnsiEncoding >>");
        for (i, page) in self.pages.iter().enumerate() {
            object(&mut out, format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {W} {H}] /Resources << /Font << /F1 3 0 R /F2 4 0 R >> >> /Contents {} 0 R >>", 6 + i * 2).as_bytes());
            let mut packer = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
            let _ = packer.write_all(page);
            let packed = packer.finish().unwrap_or_default();
            let mut body = format!("<< /Length {} /Filter /FlateDecode >>\nstream\n", packed.len()).into_bytes();
            body.extend_from_slice(&packed);
            body.extend_from_slice(b"\nendstream");
            object(&mut out, &body);
        }
        let start = out.len();
        out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", offsets.len() + 1).as_bytes());
        for offset in &offsets {
            out.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
        }
        out.extend_from_slice(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{start}\n%%EOF\n", offsets.len() + 1).as_bytes());
        out
    }
}

/// A table of users: name, account, type and whether the user is activated. The caption and the
/// column heads are repeated on every page the table runs onto.
fn user_table(pdf: &mut Pdf, caption: &str, about: &str, users: &[User], with_roles: bool) {
    let cols = [M + 2.0, M + 230.0, M + 430.0, M + 500.0, M + 640.0];
    let widths = [222.0, 194.0, 64.0, 134.0, W - M - cols[4]];
    let row_h = 12.0;
    let head = |pdf: &mut Pdf, again: bool| {
        pdf.y -= 16.0;
        let y = pdf.y;
        let text = if again { format!("{caption} (continued)") } else { format!("{caption} ({})", users.len()) };
        pdf.text(M, y, 12.0, true, 0.1, &fit(&text, 12.0, true, W - 2.0 * M));
        if !again && !about.is_empty() {
            pdf.y -= 12.0;
            let y = pdf.y;
            pdf.text(M, y, 8.5, false, 0.4, &fit(about, 8.5, false, W - 2.0 * M));
        }
        if users.is_empty() {
            pdf.y -= 13.0;
            let y = pdf.y;
            pdf.text(M, y, 8.5, false, 0.4, "No users");
            return;
        }
        pdf.y -= 15.0;
        let y = pdf.y;
        for (x, label) in cols.iter().zip(["User", "Account", "Type", "Status", if with_roles { "Roles" } else { "" }]) {
            pdf.text(*x, y, 7.5, true, 0.35, label);
        }
        pdf.line(M, y - 4.0, W - M, y - 4.0, 0.6);
        pdf.y -= 5.0;
    };
    // A caption is never left alone at the foot of a page.
    pdf.y -= 10.0;
    pdf.room(16.0 + 12.0 + 15.0 + 5.0 + 2.0 * row_h);
    head(pdf, false);
    for (i, u) in users.iter().enumerate() {
        if pdf.room(row_h) {
            head(pdf, true);
        }
        pdf.y -= row_h;
        let y = pdf.y;
        if i % 2 == 1 {
            pdf.rect(M, y, W - 2.0 * M, row_h, (0.955, 0.955, 0.965));
        }
        let status = if u.note().is_empty() { u.status().to_string() } else { format!("{} · off shift", u.status()) };
        pdf.text(cols[0], y + 3.5, 8.0, false, 0.1, &fit(&u.name, 8.0, false, widths[0]));
        pdf.text(cols[1], y + 3.5, 8.0, false, 0.3, &fit(&u.account, 8.0, false, widths[1]));
        pdf.text(cols[2], y + 3.5, 8.0, false, 0.3, u.kind);
        pdf.text(cols[3], y + 3.5, 8.0, u.disabled(), if u.disabled() { 0.0 } else { 0.3 }, &fit(&status, 8.0, u.disabled(), widths[3]));
        if with_roles {
            pdf.text(cols[4], y + 3.5, 8.0, false, 0.3, &fit(&u.roles.join(", "), 8.0, false, widths[4]));
        }
    }
}

fn pdf_report(d: &Data) -> Vec<u8> {
    let when = d.created.format("%d.%m.%Y %H:%M").to_string();
    let mut pdf = Pdf::new();
    let disabled = d.users.iter().filter(|u| u.disabled()).count();

    // First: what this is, and every role at a glance.
    pdf.y -= 22.0;
    pdf.text(M, pdf.y, 22.0, true, 0.1, "Roles and users");
    pdf.y -= 18.0;
    pdf.text(M, pdf.y, 10.0, false, 0.4, &format!("{} · XProtect {} · {when} · {} roles · {} users, {disabled} of them disabled", d.site, d.version, d.roles.len(), d.users.len()));
    pdf.y -= 26.0;
    let cols = [M, M + 280.0, M + 340.0, M + 410.0, M + 480.0];
    let head = |pdf: &mut Pdf| {
        let y = pdf.y;
        for (x, text) in cols.iter().zip(["Role", "Users", "Activated", "Disabled", "Description"]) {
            pdf.text(*x, y, 8.0, true, 0.35, text);
        }
        pdf.line(M, y - 4.0, W - M, y - 4.0, 0.6);
        pdf.y -= 6.0;
    };
    head(&mut pdf);
    for r in &d.roles {
        if pdf.room(14.0) {
            pdf.y -= 10.0;
            head(&mut pdf);
        }
        pdf.y -= 13.0;
        let y = pdf.y;
        let basic = r.users.iter().filter(|u| u.enabled.is_some()).count();
        pdf.text(cols[0], y, 9.0, true, 0.1, &fit(&r.name, 9.0, true, 270.0));
        pdf.text(cols[1], y, 9.0, false, 0.1, &r.users.len().to_string());
        pdf.text(cols[2], y, 9.0, false, 0.1, &(basic - r.disabled()).to_string());
        pdf.text(cols[3], y, 9.0, r.disabled() > 0, 0.1, &r.disabled().to_string());
        pdf.text(cols[4], y, 8.0, false, 0.4, &fit(&r.description, 8.0, false, W - M - cols[4]));
        pdf.line(M, y - 4.0, W - M, y - 4.0, 0.88);
    }

    // Then every role with its users, and at the end every user with its roles.
    for r in &d.roles {
        user_table(&mut pdf, &r.name, &r.description, &r.users, false);
    }
    pdf.new_page();
    pdf.y += 10.0;
    user_table(&mut pdf, "All users", "Every basic user of Milestone, and the Windows accounts that are in a role.", &d.users, true);
    pdf.finish(&format!("OpenXClient · {} · {when}", d.site))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_fits_a_pattern_of_stars_digits_and_single_characters_without_regard_to_case() {
        assert!(fits("CAM-###-*", "cam-012-Gate east"));
        assert!(fits("CAM-###-*", "CAM-012-"));
        assert!(!fits("CAM-###-*", "CAM-12-Gate"));
        assert!(!fits("CAM-###-*", "Gate CAM-012-x"));
        assert!(fits("*-??", "Yard-NE"));
        assert!(!fits("*-??", "Yard-N"));
        assert!(fits("a*b*c", "aXXbYYbc"));
        assert!(fits("", ""));
        assert!(!fits("", "x"));
        assert!(fits("*", "anything"));
        // a long name against many stars ends at once
        assert!(!fits(&"*a".repeat(50), &"b".repeat(5000)));
    }

    #[test]
    fn a_naming_pattern_is_one_short_line() {
        let (reports, _) = reports("naming");
        assert!(reports.save_settings(&ReportSettings { naming: "CAM-\n###".into(), ..Default::default() }).is_err());
        assert!(reports.save_settings(&ReportSettings { naming: "x".repeat(201), ..Default::default() }).is_err());
        reports.save_settings(&ReportSettings { naming: "  CAM-### ".into(), ..Default::default() }).unwrap();
        assert_eq!(reports.settings().naming, "CAM-###");
    }

    fn sample() -> Data {
        let user = |n: &str, enabled: Option<bool>, roles: &[&str]| User { name: n.into(), account: n.to_lowercase(), kind: if enabled.is_some() { "Basic" } else { "Windows" }, enabled, off_shift: enabled == Some(false), roles: roles.iter().map(|r| r.to_string()).collect() };
        let guards: Vec<User> = (0..90).map(|i| user(&format!("Wächter {i} (Tür)"), Some(i % 4 != 0), &["Wächter (Nacht)"])).collect();
        let mut users = guards.clone();
        users.push(user("admin", Some(true), &["Administrators"]));
        users.push(user(r"EXAMPLE\anna", None, &["Administrators"]));
        users.push(user("nobody", Some(false), &[]));
        Data {
            site: "example".into(),
            version: "25.3".into(),
            created: Local::now().naive_local(),
            roles: vec![
                RoleData { name: "Administrators".into(), description: String::new(), users: vec![user("admin", Some(true), &["Administrators"]), user(r"EXAMPLE\anna", None, &["Administrators"])] },
                RoleData { name: "Wächter (Nacht)".into(), description: "Night shift".into(), users: guards },
                RoleData { name: "Empty".into(), description: String::new(), users: vec![] },
            ],
            users,
        }
    }

    #[test]
    fn pdf_has_pages_and_a_valid_frame() {
        let pdf = pdf_report(&sample());
        assert!(pdf.starts_with(b"%PDF-1.4"));
        assert!(pdf.ends_with(b"%%EOF\n"));
        let text = String::from_utf8_lossy(&pdf);
        // The roles with 90 users, then all users again: several pages.
        let pages = text.matches("/Type /Page /Parent").count();
        assert!(pages >= 5, "{pages} pages");
        assert!(text.contains(&format!("/Count {pages}")));
    }

    #[test]
    fn users_say_whether_they_are_activated() {
        let d = sample();
        assert_eq!(d.roles[1].disabled(), 23);
        assert_eq!(d.users.last().map(|u| (u.status(), u.note())), Some(("Disabled", "Off shift (work schedule)")));
        assert_eq!(d.roles[0].users[1].status(), "-"); // a Windows account
    }

    fn camera_sample(roles: usize, cameras: usize) -> CameraData {
        let actions: Vec<(String, u64)> = [("GENERIC_READ", 1), ("GENERIC_WRITE", 2), ("VIEW_LIVE", 4), ("PLAYBACK", 16), ("EXPORT", 512), ("PTZ_CONTROL", 8388608), ("ADMIN_SECURITY", 2147483648u64)].iter().map(|a| (a.0.to_string(), a.1)).collect();
        let list: Vec<(String, String, bool)> = (0..cameras).map(|i| (format!("cam-{i}"), format!("Tür {i}, \"Hof\""), i % 5 != 0)).collect();
        let mut all = vec![role_permissions("Administrators", None, &list, &actions)];
        for r in 0..roles {
            // Read and live everywhere, playback on every third; a role in four has live without Read.
            let masks: std::collections::HashMap<String, u64> = list.iter().enumerate().map(|(i, c)| (c.0.clone(), if r % 4 == 3 { 4 } else if i % 3 == 0 { 21 } else { 5 })).collect();
            all.push(role_permissions(&format!("Role {r}"), Some(&masks), &list, &actions));
        }
        CameraData { site: "example".into(), version: "26.2".into(), created: Local::now().naive_local(), with_disabled: true, actions, cameras: list.into_iter().map(|c| (c.1, c.2)).collect(), roles: all }
    }

    #[test]
    fn a_camera_permission_counts_only_with_read_and_administrators_have_all() {
        let d = camera_sample(4, 6);
        let all = 1 | 2 | 4 | 16 | 512 | 8388608 | 2147483648u64;
        assert!(d.roles[0].admin && d.roles[0].masks == vec![all; 6]);
        assert_eq!(d.roles[1].masks, [21, 5, 5, 21, 5, 5]);
        // Live without Read is nothing; a camera Milestone does not name has nothing.
        assert_eq!(d.roles[4].masks, [0; 6]);
        let actions = d.actions.clone();
        assert_eq!((gated(4, &actions), gated(5, &actions), gated(0, &actions), gated(6, &[("VIEW_LIVE".to_string(), 4)])), (0, 5, 0, 6));
        let cams = [("a".to_string(), "A".to_string(), true), ("b".to_string(), "B".to_string(), true)];
        assert_eq!(role_permissions("r", Some(&[("a".to_string(), 517u64)].into_iter().collect()), &cams, &actions).masks, [517, 0]);
        // Grouped by what the PDF shows, the largest group first.
        assert_eq!(groups_of(&d.roles[1], 1 | 4 | 16), [(5, vec![1, 2, 4, 5]), (21, vec![0, 3])]);
        assert!(groups_of(&d.roles[4], u64::MAX).is_empty());
    }

    #[test]
    fn the_csv_has_every_permission_and_a_row_for_every_role_and_camera() {
        let d = camera_sample(2, 3);
        let csv = String::from_utf8(camera_csv(&d)).unwrap();
        let lines: Vec<&str> = csv.trim_start_matches('\u{feff}').split("\r\n").collect();
        assert_eq!(lines[0], "Role,Camera,Camera enabled,Read,Edit,Live,Playback,Export,PTZ control,Manage security");
        assert_eq!(lines.len(), 1 + 3 * 3 + 1);
        assert_eq!(lines[1], "Administrators,\"Tür 0, \"\"Hof\"\"\",No,Yes,Yes,Yes,Yes,Yes,Yes,Yes");
        assert_eq!(lines[4], "Role 0,\"Tür 0, \"\"Hof\"\"\",No,Yes,,Yes,Yes,,,");
        assert_eq!(lines[5], "Role 0,\"Tür 1, \"\"Hof\"\"\",Yes,Yes,,Yes,,,,");
    }

    #[test]
    fn a_csv_cell_that_starts_like_a_formula_is_made_plain_text() {
        assert_eq!(["=1+1", "+1", "-1", "@SUM(A1)", "\tx", "\rx"].map(csv_cell), ["'=1+1", "'+1", "'-1", "'@SUM(A1)", "'\tx", "' x"]);
        assert_eq!(csv_cell("=HYPERLINK(\"http://x\",\"a,b\")"), "\"'=HYPERLINK(\"\"http://x\"\",\"\"a,b\"\")\"");
        assert_eq!(["Camera 1", "a=b", "Tür - Hof", ""].map(csv_cell), ["Camera 1", "a=b", "Tür - Hof", ""]);
        let mut d = camera_sample(1, 1);
        d.roles[1].name = "=cmd|' /C calc'!A0".into();
        d.cameras[0].0 = "+Hof".into();
        let csv = String::from_utf8(camera_csv(&d)).unwrap();
        assert!(csv.contains("\r\n'=cmd|' /C calc'!A0,'+Hof,") && !csv.contains("\n="), "{csv}");
    }

    #[test]
    fn reports_go_to_a_folder_on_a_drive_of_this_computer_only() {
        let whole = |p: &str| drive_path(p).map(|(dir, drive)| (dir.to_string_lossy().to_string(), drive));
        assert_eq!(whole(r" d:\Reports "), Ok((r"d:\Reports".to_string(), 'D')));
        assert_eq!(whole("C:/Reports/2026"), Ok(("C:/Reports/2026".to_string(), 'C')));
        assert_eq!(whole(r"\\?\C:\Reports"), Ok((r"\\?\C:\Reports".to_string(), 'C')));
        for share in [r"\\server\share\reports", r"\\?\UNC\server\share", "//server/share", r"\/server\share", r"\\.\C:\Reports", r"\\.\pipe\x", r"\\?\Volume{c11c11cc-111c-cccc-1111-11c111111111}\x", r"\\?\GLOBALROOT\Device\x", r"\\192.0.2.5\c$", "//?/C:/x"] {
            assert_eq!(drive_path(share), Err(NOT_LOCAL.to_string()), "{share}");
            assert_eq!(local_folder(share), Err(NOT_LOCAL.to_string()), "{share}");
        }
        for part in ["Reports", r"..\Reports", r"\Reports", "C:", "C:Reports", r"C:\Reports:stream", r"1:\x", ""] {
            assert_eq!(drive_path(part), Err(r"Give the whole path of the folder, like D:\Reports".to_string()), "{part}");
        }
        // The folder of the tests is on a drive of this computer.
        let temp = std::env::temp_dir();
        assert_eq!(local_folder(&temp.to_string_lossy()), Ok(temp));
    }

    fn reports(name: &str) -> (Reports, Arc<Store>) {
        let store = crate::recorders::tests::temp_store(name);
        let dir = std::env::temp_dir().join(format!("oxc-report-{name}-{}", std::process::id()));
        (Reports::new(dir, store.clone(), Arc::new(Conn::new(store.clone()))), store)
    }

    #[test]
    fn saving_the_settings_takes_no_share_and_leaves_the_day_of_the_last_report_alone() {
        let (reports, store) = reports("settings");
        let said = reports.save_settings(&ReportSettings { folder: r"\\evil.example\share".into(), ..Default::default() }).unwrap_err();
        assert_eq!(said, NOT_LOCAL);
        assert!(store.setting("report").is_none());
        // A share an earlier version took is not written to any more.
        store.set_setting("report", r#"{"folder":"\\\\evil.example\\share"}"#);
        assert_eq!((reports.settings().folder.as_str(), reports.dir()), (r"\\evil.example\share", reports.dir.clone()));
        let own = std::env::temp_dir().join(format!("oxc-report-chosen-{}", std::process::id()));
        for (kept, time) in [("2026-12-09", "00:00"), ("2026-12-09", "23:59"), ("", "00:00")] {
            store.set_setting("report.lastDaily", kept);
            reports.save_settings(&ReportSettings { time: time.into(), folder: own.to_string_lossy().to_string(), ..Default::default() }).unwrap();
            assert_eq!(store.setting("report.lastDaily").as_deref(), Some(kept));
        }
        assert_eq!(reports.dir(), own);
        let _ = std::fs::remove_dir_all(own);
    }

    #[test]
    fn the_daily_report_is_due_once_a_day_whatever_time_is_set_afterwards() {
        let at = |h: u32| chrono::NaiveDate::from_ymd_opt(2026, 12, 10).unwrap().and_hms_opt(h, 0, 0).unwrap();
        let daily = |h: u32| Schedule { id: "daily".into(), report: "users".into(), every: "day".into(), day: 0, time: format!("{h:02}:00"), enabled: true };
        // Not before its time; then until the day is written; not again that day.
        assert!(!due(at(5), &daily(6), Some("2026-12-09")) && due(at(6), &daily(6), Some("2026-12-09")) && due(at(23), &daily(6), Some("")) && due(at(7), &daily(6), None));
        assert!(!due(at(7), &daily(6), Some("2026-12-10")));
        // Written at 06:00, the time moved to 09:00: no second report at 09:00.
        assert!(!due(at(9), &daily(9), Some("2026-12-10")));
        // Due at 18:00, the time moved to 08:00 at 10:00: this day is not skipped.
        assert!(due(at(10), &daily(8), Some("2026-12-09")));
        // A day the service was stopped is not made up for the next morning.
        assert!(!due(at(5), &daily(6), Some("2026-12-08")));
        // The day this run wrote counts when the database did not take the setting.
        let (reports, store) = reports("due");
        store.set_setting("report.lastDaily", "2026-12-09");
        assert_eq!(reports.written("daily").as_deref(), Some("2026-12-09"));
        reports.daily().written.insert("daily".into(), "2026-12-10".into());
        assert_eq!(reports.written("daily").as_deref(), Some("2026-12-10"));
    }

    #[test]
    fn a_weekly_or_monthly_report_is_due_on_its_day_and_made_up_for_within_a_week() {
        // 2026-12-10 is a Thursday.
        let at = |d: u32, h: u32| chrono::NaiveDate::from_ymd_opt(2026, 12, d).unwrap().and_hms_opt(h, 0, 0).unwrap();
        let weekly = Schedule { id: "w".into(), report: "cameras".into(), every: "week".into(), day: 4, time: "06:00".into(), enabled: true };
        assert!(due(at(10, 6), &weekly, Some("2026-12-03")) && !due(at(10, 5), &weekly, Some("2026-12-03")) && !due(at(10, 7), &weekly, Some("2026-12-10")));
        // Missed on Thursday: owed until it is written, up to the next Thursday; once written, not again.
        assert!(due(at(14, 9), &weekly, Some("2026-12-03")) && due(at(17, 5), &weekly, Some("2026-12-03")) && !due(at(16, 9), &weekly, Some("2026-12-10")));
        assert_eq!(weekly.next_after(at(10, 6)), Some(at(17, 6)));
        let monthly = Schedule { every: "month".into(), day: 1, report: "users".into(), ..weekly.clone() };
        assert_eq!(monthly.last_due(at(10, 6)), Some(at(1, 6)));
        assert!(!due(at(10, 6), &monthly, Some("2026-11-01")));
        assert_eq!(monthly.next_after(at(10, 6)), chrono::NaiveDate::from_ymd_opt(2027, 1, 1).unwrap().and_hms_opt(6, 0, 0));
        assert_eq!((weekly.words(), monthly.words()), ("Camera report every Thursday at 06:00".to_string(), "Roles and users every month on day 1 at 06:00".to_string()));
    }

    #[test]
    fn schedules_are_checked_given_ids_and_a_new_one_waits_for_its_next_moment() {
        let (reports, store) = reports("schedules");
        let one = |report: &str, every: &str, day: u32, time: &str| Schedule { id: String::new(), report: report.into(), every: every.into(), day, time: time.into(), enabled: true };
        let save = |list: Vec<Schedule>| reports.save_settings(&ReportSettings { schedules: Some(list), ..Default::default() });
        assert_eq!(save(vec![one("users", "week", 0, "06:00")]).unwrap_err(), "Choose the day of the week.");
        assert_eq!(save(vec![one("users", "month", 31, "06:00")]).unwrap_err(), "A monthly report is written on a day from 1 to 28, which every month has.");
        assert_eq!(save(vec![one("audit", "day", 0, "06:00")]).unwrap_err(), "This kind of report cannot be scheduled.");
        assert_eq!(save(vec![one("users", "day", 0, "6pm")]).unwrap_err(), "The time must be like 06:00");
        assert_eq!(save(vec![one("users", "day", 3, "6:00"), one("users", "day", 0, "06:00")]).unwrap_err(), "Roles and users every day at 06:00 is scheduled at that time already.");
        assert!(save(vec![one("x", "day", 0, "06:00"); SCHEDULES_AT_MOST + 1]).is_err());
        assert!(store.setting("report").is_none());
        save(vec![one("cameras", "week", 1, "07:30"), Schedule { id: "../x".into(), ..one("users", "month", 1, "06:00") }]).unwrap();
        let kept = reports.settings();
        let ids: Vec<&str> = kept.schedules().iter().map(|s| s.id.as_str()).collect();
        assert!(ids.iter().all(|id| id.len() == 12 && id.chars().all(|c| c.is_ascii_alphanumeric())) && ids[0] != ids[1], "{ids:?}");
        // Each has a day it last wrote for, so none makes up for a moment before it was made.
        let runs = reports.runs();
        assert!(ids.iter().all(|id| runs.contains_key(*id)) && !runs.contains_key("daily"));
        // Settings of a version before schedules are its one daily report.
        store.set_setting("report", r#"{"enabled":false,"time":"07:15","keepDays":30,"folder":""}"#);
        assert_eq!(reports.settings().schedules(), [Schedule { id: "daily".into(), report: "users".into(), every: "day".into(), day: 0, time: "07:15".into(), enabled: false }]);
        let _ = std::fs::remove_dir_all(&reports.dir);
    }

    #[tokio::test]
    async fn a_daily_report_that_keeps_failing_is_one_entry_of_activity_a_day_and_reason() {
        let (reports, store) = reports("failing");
        let entries = || store.audit_page("Report", 0, 50).1;
        for _ in 0..3 {
            reports.begin(false).unwrap();
            assert_eq!(reports.generate("", What::Users).await.unwrap_err(), "Not connected to Milestone.");
        }
        assert_eq!(entries(), 1);
        assert_eq!(reports.overview()["lastError"], "Not connected to Milestone.");
        // Asked for from the page, every failure is said to who asked.
        for _ in 0..2 {
            reports.begin(true).unwrap();
            assert!(reports.generate("anna", What::Users).await.is_err());
        }
        assert_eq!(entries(), 3);
        // Another reason, or another day, is said again; a number in it makes no other reason.
        assert!(!reports.new_daily_failure(&Local::now().date_naive().to_string(), "Roles and users", "Not connected to Milestone."));
        assert!(reports.new_daily_failure("2026-12-10", "Roles and users", "Milestone is not answering, trying again in 12 s"));
        assert!(!reports.new_daily_failure("2026-12-10", "Roles and users", "Milestone is not answering, trying again in 5 s"));
        // Another report failing the same way is said too.
        assert!(reports.new_daily_failure("2026-12-10", "Camera report", "Milestone is not answering, trying again in 5 s"));
        assert!(reports.new_daily_failure("2026-12-11", "Roles and users", "Milestone is not answering, trying again in 5 s"));
        assert!(reports.new_daily_failure("2026-12-11", "Roles and users", "The service cannot write to D:\\Reports"));
    }

    #[tokio::test]
    async fn a_report_whose_second_file_cannot_be_written_leaves_no_half_behind() {
        let (reports, _) = reports("half");
        let names = || ["roles-and-users-2026-12-10_060000.pdf", "roles-and-users-2026-12-10_060000.xlsx"].map(String::from);
        let kept = || reports.overview()["reports"].as_array().unwrap().len();
        let failed = reports.both(names(), |pdf, _| { std::fs::write(pdf, "x").unwrap(); Err("the disk is full".into()) }).await;
        assert_eq!((failed, kept()), (Err("the disk is full".to_string()), 0));
        assert_eq!((reports.both(names(), |pdf, _| std::fs::write(pdf, "x").map_err(|e| e.to_string())).await, kept()), (Ok(()), 1));
        let _ = std::fs::remove_dir_all(&reports.dir);
    }

    #[test]
    fn the_camera_pdf_stays_short_for_many_roles_and_cameras() {
        let pdf = camera_pdf(&camera_sample(120, 250));
        assert!(pdf.starts_with(b"%PDF-1.4") && pdf.ends_with(b"%%EOF\n"));
        let pages = String::from_utf8_lossy(&pdf).matches("/Type /Page /Parent").count();
        assert!((10..400).contains(&pages), "{pages} pages");
        assert_eq!(wrap(&["a", "b", "c"], 8.0, 500.0), ["a, b, c"]);
        assert!(wrap(&["a long name"; 40], 8.0, 200.0).iter().all(|line| text_width(line.trim_end(), 8.0, false) <= 200.0));
    }

    #[test]
    fn names_are_sorted_as_people_read_them() {
        let mut names = vec!["Camera 10", "camera 2", "Camera 1", "Door", "Camera 02b", "Camera"];
        names.sort_by(|a, b| natural(a, b));
        assert_eq!(names, ["Camera", "Camera 1", "camera 2", "Camera 02b", "Camera 10", "Door"]);
    }

    #[test]
    fn report_files_are_told_from_other_files() {
        assert_eq!(parse("camera-permissions-2026-12-10_101500.csv"), Some(("2026-12-10_101500", "csv", "cameras")));
        assert_eq!(parse("camera-permissions-all-2026-12-10_101500.csv"), Some(("2026-12-10_101500", "csv", "all")));
        assert_eq!(parse("camera-permissions-enabled-2026-12-10_101500.pdf"), Some(("2026-12-10_101500", "pdf", "enabled")));
        assert_eq!(parse("camera-permissions-other-2026-12-10_101500.pdf"), None);
        assert_eq!(parse("roles-and-users-2026-12-09_060000.pdf"), Some(("2026-12-09_060000", "pdf", "users")));
        assert_eq!(parse("camera-permissions-2026-12-07_060000.xlsx"), Some(("2026-12-07_060000", "xlsx", "cameras")));
        assert_eq!(parse("roles-and-users-2026-12-09_060000.tmp"), None);
        assert_eq!(parse("camera-report-2026-12-10_101500.csv"), Some(("2026-12-10_101500", "csv", "status")));
        assert_eq!(parse("notes.pdf"), None);
    }

    #[test]
    fn text_is_fitted_and_encoded() {
        assert_eq!(pdf_text("Tür (1)"), b"(T\xFCr \\(1\\))".to_vec());
        let short = fit("A very long camera name that does not fit", 8.0, false, 60.0);
        assert!(short.ends_with('…') && text_width(&short, 8.0, false) <= 60.0);
    }

    #[test]
    fn excel_is_written() {
        let path = std::env::temp_dir().join(format!("oxc-report-test-{}.xlsx", std::process::id()));
        excel_report(&sample(), &path).unwrap();
        assert!(std::fs::metadata(&path).unwrap().len() > 2000);
        let _ = std::fs::remove_file(path);
    }
}
