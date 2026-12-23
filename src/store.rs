//! SQLite: user groups, work schedules, the audit log, settings and the connection. The table of
//! the groups is the one of the earlier C# service, so its groups can be copied in.

use std::path::Path;
use std::sync::Mutex;

use base64::Engine;
use chrono::Utc;
use rusqlite::{params, Connection, OptionalExtension};
use serde::de::DeserializeOwned;
use serde::Serialize;
use uuid::Uuid;

use crate::models::*;
use crate::win;

pub struct Store {
    db: Mutex<Connection>,
    /// Held by `editing`.
    edit: Mutex<()>,
    /// Counts the writes of user groups and work schedules, for the pages that show them.
    changes: std::sync::atomic::AtomicU64,
    /// That the stored service account cannot be read was said: it is asked for again and again.
    unreadable_said: std::sync::atomic::AtomicBool,
}

/// A task of Milestone whose record is still to be cleaned up.
pub struct OpenTask {
    pub id: String,
    /// "Adding the hardware".
    pub what: String,
    pub since: chrono::DateTime<Utc>,
    /// The address of the management server that has the record.
    pub server: String,
    pub user: String,
    pub about: String,
    /// Whether Activity already has how it ended.
    pub told: bool,
}

const B64: base64::engine::GeneralPurpose = base64::engine::general_purpose::STANDARD;

/// Stands before a password sealed for the account the service runs as. One without it was
/// sealed by an earlier version for the whole computer, and is sealed anew when it is read.
const FOR_ACCOUNT: &str = "u1:";

/// What an entry of the activity is read from, in this order.
const AUDIT_COLUMNS: &str = "id, time, action, detail, success, user, rid";

fn audit_entry(r: &rusqlite::Row) -> rusqlite::Result<AuditEntry> {
    Ok(AuditEntry { id: r.get(0)?, time: r.get(1)?, action: r.get(2)?, detail: r.get(3)?, success: r.get::<_, i32>(4)? == 1, user: r.get(5)?, rid: r.get(6)? })
}

/// The condition for a search in the activity, with its parameters: every word in the entry.
fn audit_filter(search: &str) -> (String, Vec<String>) {
    let words: Vec<String> = search.split_whitespace().map(|w| format!("%{}%", w.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_"))).collect();
    let filter = if words.is_empty() { String::new() } else { format!("WHERE {}", words.iter().enumerate().map(|(i, _)| format!("(action || ' ' || detail || ' ' || user || ' ' || rid) LIKE ?{} ESCAPE '\\'", i + 1)).collect::<Vec<_>>().join(" AND ")) };
    (filter, words)
}

/// A write the database did not take: an ERROR line, and a sentence for whoever asked for it.
fn wrote(what: &str, result: rusqlite::Result<usize>) -> Result<(), String> {
    result.map(|_| ()).map_err(|e| {
        crate::error!("the database did not take a write {} {}", crate::log::kv("what", what), crate::log::kv("said", &e.to_string()));
        format!("The database of the service did not take {what}: {e}")
    })
}

impl Store {
    pub fn open(path: &Path) -> Result<Store, String> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("Cannot create {}: {e}", dir.display()))?;
        }
        let db = Connection::open(path).map_err(|e| format!("Cannot open {}: {e}", path.display()))?;
        db.execute_batch(
            "PRAGMA journal_mode=WAL;
             CREATE TABLE IF NOT EXISTS groups(id TEXT PRIMARY KEY, json TEXT NOT NULL);
             CREATE TABLE IF NOT EXISTS audit(id INTEGER PRIMARY KEY AUTOINCREMENT, time TEXT NOT NULL, action TEXT NOT NULL, detail TEXT NOT NULL, success INTEGER NOT NULL, user TEXT NOT NULL DEFAULT '');
             CREATE TABLE IF NOT EXISTS settings(key TEXT PRIMARY KEY, value TEXT NOT NULL);
             CREATE TABLE IF NOT EXISTS work_schedules(id TEXT PRIMARY KEY, json TEXT NOT NULL);
             CREATE TABLE IF NOT EXISTS views(id TEXT PRIMARY KEY, json TEXT NOT NULL);
             CREATE TABLE IF NOT EXISTS open_tasks(id TEXT PRIMARY KEY, what TEXT NOT NULL, time TEXT NOT NULL);
             CREATE TABLE IF NOT EXISTS walls(id TEXT PRIMARY KEY, json TEXT NOT NULL);
             CREATE TABLE IF NOT EXISTS downtime(id INTEGER PRIMARY KEY AUTOINCREMENT, camera TEXT NOT NULL, name TEXT NOT NULL, recorder TEXT NOT NULL, reason TEXT NOT NULL, began INTEGER NOT NULL, ended INTEGER, cut INTEGER NOT NULL DEFAULT 0);
             CREATE INDEX IF NOT EXISTS downtime_began ON downtime(began);",
        )
        .map_err(|e| format!("Cannot set up the database: {e}"))?;
        // What later versions added to a table that is there already.
        for (table, column, kind) in [("open_tasks", "server", "TEXT NOT NULL DEFAULT ''"), ("open_tasks", "user", "TEXT NOT NULL DEFAULT ''"), ("open_tasks", "about", "TEXT NOT NULL DEFAULT ''"), ("open_tasks", "told", "INTEGER NOT NULL DEFAULT 0"), ("audit", "rid", "TEXT NOT NULL DEFAULT ''")] {
            let there: bool = db.query_row(&format!("SELECT count(*) FROM pragma_table_info('{table}') WHERE name = ?1"), params![column], |r| r.get::<_, i64>(0)).map(|n| n > 0).unwrap_or(false);
            if !there {
                db.execute(&format!("ALTER TABLE {table} ADD COLUMN {column} {kind}"), []).map_err(|e| format!("Cannot set up the database: {e}"))?;
            }
        }
        Ok(Store { db: Mutex::new(db), edit: Mutex::new(()), changes: Default::default(), unreadable_said: std::sync::atomic::AtomicBool::new(false) })
    }

    fn db(&self) -> std::sync::MutexGuard<'_, Connection> {
        self.db.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Held from the reading of something of our own to the write of what was made of it: requests
    /// run on several threads, and a write in between would be lost. Nothing is awaited while it is
    /// held (the compiler refuses that in a route).
    pub fn editing(&self) -> std::sync::MutexGuard<'_, ()> {
        self.edit.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn count(&self, table: &str) {
        if matches!(table, "groups" | "work_schedules") {
            self.changes.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
    }

    /// Goes up with every write of a user group or a work schedule.
    pub fn changes(&self) -> u64 {
        self.changes.load(std::sync::atomic::Ordering::Relaxed)
    }

    fn read<T: DeserializeOwned>(&self, table: &str) -> Vec<T> {
        let db = self.db();
        let Ok(mut q) = db.prepare(&format!("SELECT json FROM {table}")) else { return vec![] };
        let rows = q.query_map([], |r| r.get::<_, String>(0)).map(|rows| rows.flatten().collect::<Vec<_>>()).unwrap_or_default();
        // A row that cannot be read is left out, not a reason to lose the others.
        rows.iter().filter_map(|json| serde_json::from_str(json).map_err(|e| crate::log::trouble("store", &format!("row of {table}"), &format!("a row of the table {table} cannot be read and is left out {}", crate::log::kv("said", &e.to_string())))).ok()).collect()
    }

    fn upsert<T: Serialize>(&self, table: &str, what: &str, id: Uuid, value: &T) -> Result<(), String> {
        let json = serde_json::to_string(value).map_err(|e| format!("The service could not write down {what}: {e}"))?;
        let done = self.db().execute(&format!("INSERT INTO {table}(id, json) VALUES(?1, ?2) ON CONFLICT(id) DO UPDATE SET json = excluded.json"), params![id.to_string(), json]);
        self.count(table);
        wrote(what, done)
    }

    fn delete(&self, table: &str, what: &str, id: Uuid) -> Result<(), String> {
        // Ids written by the C# service may differ in case.
        let done = self.db().execute(&format!("DELETE FROM {table} WHERE lower(id) = ?1"), params![id.to_string()]);
        self.count(table);
        wrote(what, done)
    }

    // ---------- downtime of cameras (downtime.rs)

    /// The outages that have not ended, as (row id, camera id in small letters).
    pub fn open_outages(&self) -> Vec<(i64, String)> {
        let db = self.db();
        let Ok(mut q) = db.prepare("SELECT id, camera FROM downtime WHERE ended IS NULL") else { return vec![] };
        q.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).map(|rows| rows.flatten().collect()).unwrap_or_default()
    }

    pub fn try_begin_outage(&self, o: &crate::downtime::Outage) -> Result<(), String> {
        let done = self.db().execute("INSERT INTO downtime(camera, name, recorder, reason, began) VALUES(?1, ?2, ?3, ?4, ?5)", params![o.camera, o.name, o.recorder, o.reason, o.began]);
        wrote("an outage of a camera", done)
    }

    /// Ends an outage. `cut`: the service did not see its end (it was stopped meanwhile).
    pub fn try_end_outage(&self, id: i64, ended: i64, cut: bool) -> Result<(), String> {
        let done = self.db().execute("UPDATE downtime SET ended = ?1, cut = ?2 WHERE id = ?3 AND ended IS NULL", params![ended, cut, id]);
        wrote("the end of an outage of a camera", done)
    }

    /// Every outage that overlaps the time from `from` on (milliseconds), oldest first, at most `most`.
    pub fn outages_since(&self, from: i64, most: usize) -> Vec<crate::downtime::Outage> {
        let db = self.db();
        let Ok(mut q) = db.prepare("SELECT camera, name, recorder, reason, began, ended, cut FROM downtime WHERE ended IS NULL OR ended >= ?1 ORDER BY began LIMIT ?2") else { return vec![] };
        q.query_map(params![from, most as i64], |r| Ok(crate::downtime::Outage { camera: r.get(0)?, name: r.get(1)?, recorder: r.get(2)?, reason: r.get(3)?, began: r.get(4)?, ended: r.get(5)?, cut: r.get::<_, i64>(6)? != 0 }))
            .map(|rows| rows.flatten().collect())
            .unwrap_or_default()
    }

    /// Forgets outages that ended before `before` (milliseconds).
    pub fn forget_outages_before(&self, before: i64) {
        let _ = wrote("the tidy-up of old outages", self.db().execute("DELETE FROM downtime WHERE ended IS NOT NULL AND ended < ?1", params![before]));
    }

    // ---------- views of the Viewing mode

    pub fn views(&self) -> Vec<crate::models::SavedView> {
        self.read("views")
    }
    // The writers without `try_` only write the failure into the log; the `try_` ones also say it,
    // so a route does not answer that something was saved when it was not.
    #[cfg(test)]
    pub fn save_view(&self, v: &mut crate::models::SavedView) {
        let _ = self.try_save_view(v);
    }
    pub fn try_save_view(&self, v: &mut crate::models::SavedView) -> Result<(), String> {
        v.modified = Utc::now();
        self.upsert("views", "the view", v.id, v)
    }
    #[cfg(test)]
    pub fn delete_view(&self, id: Uuid) {
        let _ = self.try_delete_view(id);
    }
    pub fn try_delete_view(&self, id: Uuid) -> Result<(), String> {
        self.delete("views", "the removal of the view", id)
    }

    // ---------- groups

    pub fn groups(&self) -> Vec<UserGroup> {
        let mut all: Vec<UserGroup> = self.read("groups");
        all.sort_by_key(|g| g.name.to_lowercase());
        all
    }
    pub fn group(&self, id: Uuid) -> Option<UserGroup> {
        self.groups().into_iter().find(|g| g.id == id)
    }
    pub fn save_group(&self, g: &mut UserGroup) {
        let _ = self.try_save_group(g);
    }
    pub fn try_save_group(&self, g: &mut UserGroup) -> Result<(), String> {
        g.modified = Utc::now();
        self.upsert("groups", "the user group", g.id, g)
    }
    #[cfg(test)]
    pub fn delete_group(&self, id: Uuid) {
        let _ = self.try_delete_group(id);
    }
    pub fn try_delete_group(&self, id: Uuid) -> Result<(), String> {
        self.delete("groups", "the removal of the user group", id)
    }

    // ---------- left over from earlier versions

    /// Earlier versions put users into roles for a time and took them out again. That is gone, so
    /// members they had added and not yet removed now stay in their roles. Said once, in the
    /// activity, with the roles and users concerned, so someone can look at them in Milestone.
    pub fn note_left_role_members(&self) {
        if self.setting("leftRoleMembersNoted").is_some() {
            return;
        }
        let rows: Vec<(String, String)> = {
            let db = self.db();
            // The table only exists in a database an earlier version made.
            let Ok(mut q) = db.prepare("SELECT role_id, sid FROM managed_members ORDER BY role_id, sid") else { return };
            q.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).map(|rows| rows.flatten().collect()).unwrap_or_default()
        };
        if !rows.is_empty() {
            let list: Vec<String> = rows.iter().map(|(role, sid)| format!("role {role}: {sid}")).collect();
            let text = format!("{} that a schedule of an earlier version added are no longer removed by this service. They stay in their roles until someone takes them out: {}", crate::models::counted(rows.len(), "role member"), list.join("; "));
            crate::warn!("{text}");
            self.audit("", "Schedules removed", &text, true);
        }
        self.set_setting("leftRoleMembersNoted", "1");
    }

    // ---------- audit

    /// `user` is who did it; empty for what the service did by itself. Every entry is a line in
    /// the log too, and both carry the id of the request that caused it.
    pub fn audit(&self, user: &str, action: &str, detail: &str, success: bool) {
        let rid = crate::log::rid();
        // An entry the database does not take is an ERROR line, and the line of the entry follows as ever.
        // The page shows the entry: without the numbers of the operating system, which the log line below keeps.
        let _ = wrote("an entry of the activity", self.db().execute("INSERT INTO audit(time, action, detail, success, user, rid) VALUES(?1, ?2, ?3, ?4, ?5, ?6)", params![Utc::now().to_rfc3339(), action, crate::log::without_os_error(detail).as_ref(), success as i32, user, rid]));
        crate::log::emit(if success { crate::log::Level::Info } else { crate::log::Level::Warn }, "audit", &format!("{} {} ok={success} {}", crate::log::kv("action", action), crate::log::kv("user", if user.is_empty() { "service" } else { user }), crate::log::kv("detail", detail)));
    }

    /// The activity since `since` (RFC 3339), oldest first, for the server report.
    pub fn audit_since(&self, since: &str) -> Vec<AuditEntry> {
        let db = self.db();
        let Ok(mut q) = db.prepare(&format!("SELECT {AUDIT_COLUMNS} FROM audit WHERE time >= ?1 ORDER BY id")) else { return vec![] };
        q.query_map(params![since], audit_entry).map(|rows| rows.flatten().collect()).unwrap_or_default()
    }

    /// The database as it is, for the server report: its tables with their columns and how many
    /// rows each has, the size of its pages, and what SQLite says about its integrity.
    pub fn describe(&self) -> String {
        let db = self.db();
        let one = |sql: &str| db.query_row(sql, [], |r| r.get::<_, rusqlite::types::Value>(0)).map(|v| match v { rusqlite::types::Value::Integer(n) => n.to_string(), rusqlite::types::Value::Text(t) => t, other => format!("{other:?}") }).unwrap_or_else(|e| format!("({e})"));
        let mut out = format!("SQLite {}\npage_count {}  page_size {}  freelist_count {}  journal_mode {}\nintegrity_check: {}\n\n", rusqlite::version(), one("PRAGMA page_count"), one("PRAGMA page_size"), one("PRAGMA freelist_count"), one("PRAGMA journal_mode"), one("PRAGMA integrity_check"));
        let tables: Vec<(String, String)> = db.prepare("SELECT name, coalesce(sql, '') FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%' ORDER BY name").and_then(|mut q| q.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).map(|rows| rows.flatten().collect())).unwrap_or_default();
        for (name, sql) in tables {
            // The names come from the database itself and are those this service made.
            let rows = if name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_') { one(&format!("SELECT count(*) FROM {name}")) } else { "?".to_string() };
            out.push_str(&format!("{name}: {rows} row(s)\n  {}\n", sql.replace('\n', " ")));
        }
        out
    }

    /// One page of the activity, newest first, and how many entries match in all. Every word of
    /// `search` must be in the action, the detail or the user.
    pub fn audit_page(&self, search: &str, offset: u32, take: u32) -> (Vec<AuditEntry>, u64) {
        let (filter, words) = audit_filter(search);
        let db = self.db();
        let total: u64 = db.query_row(&format!("SELECT count(*) FROM audit {filter}"), rusqlite::params_from_iter(words.iter()), |r| r.get::<_, i64>(0)).map_or(0, |n| n.max(0) as u64);
        let Ok(mut q) = db.prepare(&format!("SELECT {AUDIT_COLUMNS} FROM audit {filter} ORDER BY id DESC LIMIT {take} OFFSET {offset}")) else { return (vec![], total) };
        let rows = q
            .query_map(rusqlite::params_from_iter(words.iter()), audit_entry)
            .map(|rows| rows.flatten().collect())
            .unwrap_or_default();
        (rows, total)
    }

    /// The next `take` entries of the same search before the entry `below`, newest first: for a
    /// file written piece by piece, which new entries must not shift.
    pub fn audit_below(&self, search: &str, below: i64, take: u32) -> rusqlite::Result<Vec<AuditEntry>> {
        let (filter, words) = audit_filter(search);
        let db = self.db();
        let mut q = db.prepare(&format!("SELECT {AUDIT_COLUMNS} FROM audit {filter} {} id < {below} ORDER BY id DESC LIMIT {take}", if filter.is_empty() { "WHERE" } else { "AND" }))?;
        let rows = q.query_map(rusqlite::params_from_iter(words.iter()), audit_entry)?.collect();
        rows
    }

    /// Keeps the activity under 100 MB: when it has grown past that, the oldest tenth goes.
    pub fn trim_audit(&self) {
        const MAX_BYTES: i64 = 100 * 1024 * 1024;
        // Measuring reads the whole table: once an hour is enough.
        static LAST: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(0);
        let now = Utc::now().timestamp();
        if now - LAST.load(std::sync::atomic::Ordering::Relaxed) < 3600 {
            return;
        }
        LAST.store(now, std::sync::atomic::Ordering::Relaxed);
        let db = self.db();
        let bytes: i64 = db.query_row("SELECT coalesce(sum(length(time) + length(action) + length(detail) + length(user) + 16), 0) FROM audit", [], |r| r.get(0)).unwrap_or(0);
        if bytes > MAX_BYTES {
            let _ = wrote("the trimming of the activity", db.execute("DELETE FROM audit WHERE id IN (SELECT id FROM audit ORDER BY id LIMIT (SELECT count(*) / 10 FROM audit))", []));
        }
    }

    // ---------- tasks of Milestone whose record still has to be cleaned up

    /// Remembers a task before it is followed: its record at Milestone may hold the password of a
    /// device, and whatever happens to the service meanwhile, it is cleaned up later. `server` is
    /// the management server that has the record; `user` and `about` are who asked for it and
    /// what it is about, for Activity should it end when nobody follows it any more.
    pub fn task_opened(&self, id: &str, what: &str, server: &str, user: &str, about: &str) {
        let _ = wrote("a task to clean up", self.db().execute("INSERT OR IGNORE INTO open_tasks(id, what, time, server, user, about) VALUES(?1, ?2, ?3, ?4, ?5, ?6)", params![id, what, Utc::now().to_rfc3339(), server, user, about]));
    }

    pub fn task_closed(&self, id: &str) {
        let _ = wrote("a cleaned-up task", self.db().execute("DELETE FROM open_tasks WHERE id = ?1", params![id]));
    }

    /// Activity has how the task ended: not said again while its record waits to be cleaned up.
    pub fn task_told(&self, id: &str) {
        let _ = wrote("the end of a task", self.db().execute("UPDATE open_tasks SET told = 1 WHERE id = ?1", params![id]));
    }

    /// A task an earlier version wrote down without its server belongs to the server of that time.
    pub fn task_server(&self, id: &str, server: &str) {
        let _ = wrote("the server of a task", self.db().execute("UPDATE open_tasks SET server = ?2 WHERE id = ?1 AND server = ''", params![id, server]));
    }

    /// The tasks still to clean up, oldest first.
    pub fn open_tasks(&self) -> Vec<OpenTask> {
        let db = self.db();
        let Ok(mut q) = db.prepare("SELECT id, what, time, server, user, about, told FROM open_tasks ORDER BY time") else { return vec![] };
        let since = |time: String| chrono::DateTime::parse_from_rfc3339(&time).map(|t| t.with_timezone(&Utc)).unwrap_or_else(|_| Utc::now());
        q.query_map([], |r| Ok(OpenTask { id: r.get(0)?, what: r.get(1)?, since: since(r.get(2)?), server: r.get(3)?, user: r.get(4)?, about: r.get(5)?, told: r.get::<_, i64>(6)? != 0 })).map(|rows| rows.flatten().collect()).unwrap_or_default()
    }

    // ---------- work schedules

    pub fn work_schedules(&self) -> Vec<crate::shifts::WorkSchedule> {
        let mut all: Vec<crate::shifts::WorkSchedule> = self.read("work_schedules");
        all.sort_by_key(|w| w.name.to_lowercase());
        all
    }

    #[cfg(test)]
    pub fn save_work_schedule(&self, w: &mut crate::shifts::WorkSchedule) {
        let _ = self.try_save_work_schedule(w);
    }
    pub fn try_save_work_schedule(&self, w: &mut crate::shifts::WorkSchedule) -> Result<(), String> {
        w.modified = Utc::now();
        self.upsert("work_schedules", "the work schedule", w.id, w)
    }

    pub fn try_delete_work_schedule(&self, id: Uuid) -> Result<(), String> {
        self.delete("work_schedules", "the removal of the work schedule", id)
    }

    // ---------- entries of XVideo-Wall

    pub fn walls(&self) -> Vec<crate::wall::Entry> {
        let mut all: Vec<crate::wall::Entry> = self.read("walls");
        all.sort_by_key(|w| w.name.to_lowercase());
        all
    }

    pub fn try_save_wall(&self, w: &mut crate::wall::Entry) -> Result<(), String> {
        w.modified = Utc::now();
        self.upsert("walls", "the XVideo-Wall entry", w.id, w)
    }

    pub fn try_delete_wall(&self, id: Uuid) -> Result<(), String> {
        self.delete("walls", "the removal of the XVideo-Wall entry", id)
    }

    // ---------- plain settings

    pub fn setting(&self, key: &str) -> Option<String> {
        self.db().query_row("SELECT value FROM settings WHERE key = ?1", params![key], |r| r.get(0)).optional().ok().flatten()
    }

    pub fn set_setting(&self, key: &str, value: &str) {
        let _ = self.try_set_setting(key, value);
    }
    pub fn try_set_setting(&self, key: &str, value: &str) -> Result<(), String> {
        wrote(&format!("the setting {key}"), self.db().execute("INSERT INTO settings(key, value) VALUES(?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value", params![key, value]))
    }

    /// Writes a setting only when it is not there yet, in one statement: true for the one caller
    /// that wrote it, false for every later one (the first-start tour, shown once per installation).
    pub fn try_claim_setting(&self, key: &str, value: &str) -> Result<bool, String> {
        let result = self.db().execute("INSERT OR IGNORE INTO settings(key, value) VALUES(?1, ?2)", params![key, value]);
        let first = matches!(result, Ok(1));
        wrote(&format!("the setting {key}"), result)?;
        Ok(first)
    }

    // ---------- connection. The password is kept encrypted for the account the service runs as (DPAPI).

    /// None also when the stored password cannot be read: the data folder was used under another
    /// account, and the service account has to be given again (first setup).
    pub fn connection(&self) -> Option<ConnectionSettings> {
        use std::sync::atomic::Ordering;
        let json: String = self.db().query_row("SELECT value FROM settings WHERE key = 'connection'", [], |r| r.get(0)).optional().ok().flatten()?;
        let mut cs: ConnectionSettings = serde_json::from_str(&json).ok()?;
        let Some(stored) = cs.password.take().filter(|p| !p.is_empty()) else { return Some(cs) };
        let (ours, sealed) = stored.strip_prefix(FOR_ACCOUNT).map_or((false, stored.as_str()), |rest| (true, rest));
        let Some(plain) = B64.decode(sealed).ok().and_then(|bytes| win::unprotect(&bytes)).and_then(|plain| String::from_utf8(plain).ok()) else {
            if !self.unreadable_said.swap(true, Ordering::Relaxed) {
                crate::error!("The stored service account cannot be read by the account this service runs as now {}: the data folder was used under another account. Set the connection up again on the computer of the service.", crate::log::kv("account", &win::process_account()));
            }
            return None;
        };
        self.unreadable_said.store(false, Ordering::Relaxed);
        cs.password = Some(plain);
        if !ours {
            // Sealed for the whole computer by an earlier version: any account here could read it.
            match self.save_connection(&cs) {
                Ok(()) => crate::info!("the stored service account is now sealed for the account the service runs as {}", crate::log::kv("account", &win::process_account())),
                Err(e) => crate::log::trouble("store", "reseal", &format!("the stored service account could not be sealed anew for the account the service runs as {}", crate::log::kv("said", &e))),
            }
        }
        Some(cs)
    }

    /// Without a password in `cs`, the one that is kept stays.
    pub fn save_connection(&self, cs: &ConnectionSettings) -> Result<(), String> {
        let mut copy = cs.clone();
        if copy.password.as_deref().unwrap_or("").is_empty() {
            copy.password = self.connection().and_then(|c| c.password);
        }
        copy.password = match copy.password.filter(|p| !p.is_empty()) {
            Some(plain) => Some(format!("{FOR_ACCOUNT}{}", B64.encode(win::protect(plain.as_bytes()).ok_or("Windows could not encrypt the password for the account the service runs as")?))),
            None => None,
        };
        let json = serde_json::to_string(&copy).map_err(|e| e.to_string())?;
        self.db().execute("INSERT INTO settings(key, value) VALUES('connection', ?1) ON CONFLICT(key) DO UPDATE SET value = excluded.value", params![json]).map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn forget_connection(&self) {
        let _ = wrote("the removal of the connection", self.db().execute("DELETE FROM settings WHERE key = 'connection'", []));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tasks_of_an_earlier_version_get_their_new_columns_and_are_kept() {
        let path = std::env::temp_dir().join(format!("oxc-store-tasks-{}.db", Uuid::new_v4().simple()));
        {
            let old = Connection::open(&path).unwrap();
            old.execute_batch("CREATE TABLE open_tasks(id TEXT PRIMARY KEY, what TEXT NOT NULL, time TEXT NOT NULL); INSERT INTO open_tasks VALUES('t-1', 'Adding the hardware', '2026-12-01T10:00:00+00:00');").unwrap();
        }
        for _ in 0..2 {
            // Opened twice: the columns are added once.
            let store = Store::open(&path).unwrap();
            let all = store.open_tasks();
            assert_eq!(all.iter().map(|t| (t.id.as_str(), t.what.as_str(), t.server.as_str(), t.user.as_str(), t.told)).collect::<Vec<_>>(), [("t-1", "Adding the hardware", "", "", false)]);
            assert_eq!(all[0].since.to_rfc3339(), "2026-12-01T10:00:00+00:00");
        }
        let store = Store::open(&path).unwrap();
        store.task_server("t-1", "https://vms");
        store.task_server("t-1", "https://other"); // only where none is written
        store.task_told("t-1");
        store.task_opened("t-2", "The scan", "https://vms", "admin", "http://192.0.2.5");
        let all = store.open_tasks();
        assert_eq!((all[0].server.as_str(), all[0].told, all[1].user.as_str(), all[1].about.as_str(), all[1].told), ("https://vms", true, "admin", "http://192.0.2.5", false));
        store.task_closed("t-1");
        assert_eq!(store.open_tasks().len(), 1);
    }

    fn temp(name: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!("oxc-store-{name}-{}.db", Uuid::new_v4().simple()))
    }

    #[test]
    fn a_write_the_database_does_not_take_is_said_and_logged_and_never_a_panic() {
        let store = Store::open(&temp("writes")).unwrap();
        let mut group = UserGroup { name: "Night".into(), ..Default::default() };
        store.try_save_group(&mut group).unwrap();
        store.try_set_setting("some", "value").unwrap();
        assert_eq!((store.groups().len(), store.setting("some").as_deref()), (1, Some("value")));
        // The tables are gone, as with a database that broke: every writer says so or goes on.
        store.db().execute_batch("DROP TABLE groups; DROP TABLE settings; DROP TABLE work_schedules; DROP TABLE views; DROP TABLE audit;").unwrap();
        let said = store.try_save_group(&mut group).unwrap_err();
        assert!(said.starts_with("The database of the service did not take the user group: "), "{said}");
        assert!(store.try_delete_group(group.id).is_err() && store.try_set_setting("some", "other").is_err());
        assert!(store.try_save_work_schedule(&mut crate::shifts::WorkSchedule::default()).is_err() && store.try_delete_work_schedule(Uuid::new_v4()).is_err());
        assert!(store.try_save_view(&mut SavedView::default()).is_err() && store.try_delete_view(Uuid::new_v4()).is_err());
        store.save_group(&mut group);
        store.set_setting("some", "other");
        store.audit("anna", "Unique write test 7f3a", "x", true);
        let log = crate::log::seen();
        assert!(log.iter().any(|l| l.contains("ERROR") && l.contains("the database did not take a write") && l.contains("an entry of the activity")), "the failed entry is an ERROR line");
        assert!(log.iter().any(|l| l.contains("Unique write test 7f3a") && l.contains(" audit ")), "the line of the entry is written all the same");
    }

    fn stored_password(store: &Store) -> String {
        serde_json::from_str::<serde_json::Value>(&store.setting("connection").unwrap()).unwrap()["password"].as_str().unwrap_or("").to_string()
    }

    #[test]
    fn a_password_sealed_for_the_computer_is_read_and_sealed_anew_for_the_account() {
        let store = Store::open(&temp("reseal")).unwrap();
        let old = B64.encode(win::protect_for_machine(b"pw-of-an-earlier-version").unwrap());
        store.set_setting("connection", &serde_json::json!({ "serverUrl": "https://vms.example", "username": "svc", "password": old }).to_string());
        let read = store.connection().unwrap();
        assert_eq!((read.username.as_str(), read.password.as_deref()), ("svc", Some("pw-of-an-earlier-version")));
        // Written back once, with the mark of the new sealing, and read again as it is.
        let now = stored_password(&store);
        assert!(now.starts_with(FOR_ACCOUNT) && now != old);
        assert_eq!(store.connection().unwrap().password.as_deref(), Some("pw-of-an-earlier-version"));
        assert_eq!(stored_password(&store), now);
        // Saved without a password, the kept one stays.
        store.save_connection(&ConnectionSettings { username: "other".into(), password: None, ..read.clone() }).unwrap();
        let read = store.connection().unwrap();
        assert_eq!((read.username.as_str(), read.password.as_deref()), ("other", Some("pw-of-an-earlier-version")));
    }

    #[test]
    fn a_password_that_cannot_be_unsealed_leaves_no_connection_and_one_error_line() {
        let store = Store::open(&temp("unreadable")).unwrap();
        for password in [format!("{FOR_ACCOUNT}{}", B64.encode(b"sealed under another account 5c1e")), B64.encode(b"neither"), "not even base64".to_string()] {
            store.set_setting("connection", &serde_json::json!({ "serverUrl": "https://vms.example", "username": "svc-unreadable-5c1e", "password": password }).to_string());
            assert!(store.connection().is_none() && store.connection().is_none());
        }
        // Without a password stored there is a connection, as before.
        store.set_setting("connection", &serde_json::json!({ "serverUrl": "https://vms.example", "username": "svc" }).to_string());
        assert_eq!(store.connection().map(|c| c.password), Some(None));
        assert!(crate::log::seen().iter().any(|l| l.contains("ERROR") && l.contains("The stored service account cannot be read")));
        assert!(store.unreadable_said.load(std::sync::atomic::Ordering::Relaxed), "said once for this store, not with every look");
    }
}
