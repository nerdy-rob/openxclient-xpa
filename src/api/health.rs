//! Health reports: CSV files of what the service account sees, written by a schedule or by
//! "Write now" on the Reports page (`report::CSV_REPORTS`). Everything is read: nothing is
//! written to Milestone. The system status is asked anew first; what it does not hold (devices of
//! other kinds than cameras, alarms) is one list request each. Every cell goes through
//! `log::scrub` and `csv_cell`.

use super::*;
use chrono::Datelike;

type Rows = Vec<Vec<String>>;

/// The kinds of devices besides cameras, as Milestone lists them, with their names.
const OTHER_KINDS: [(&str, &str); 5] = [("microphones", "Microphone"), ("speakers", "Speaker"), ("metadata", "Metadata"), ("inputEvents", "Input"), ("outputs", "Output")];
/// The most open alarms in the report, as the alarm list of the page.
const ALARMS_AT_MOST: u32 = 1000;

/// The CSV report of a word of `report::CSV_REPORTS`, as a schedule or "Write now" writes it.
pub async fn csv_report(app: &AppState, word: &str) -> Result<Vec<u8>, String> {
    app.sysstatus.refresh().await;
    let rows = match word {
        "cameras" => return Ok(logcsv::camera_report(&app.sysstatus.report(None))),
        "storage" => storage_rows(&app.sysstatus.recorders()),
        "recorders" => recorder_rows(&app.sysstatus.recorders()),
        "disabled" => disabled_rows(&app.sysstatus.report(None), &app.sysstatus.hardware_all(), &other_devices(app).await?),
        "counts" => count_rows(&app.sysstatus.recorders(), &app.sysstatus.report(None), &app.sysstatus.hardware_all(), &other_devices(app).await?),
        "alarms" => alarm_rows(&open_alarms(app).await?),
        "retention" => retention_rows(&retention(app).await?, Utc::now().timestamp_millis()),
        "security" => security_rows(&devices(app).await?, Utc::now().timestamp_millis()),
        "models" => model_rows(&devices(app).await?),
        "downtime" => crate::downtime::report_rows(app),
        "clocks" => clock_rows(&app.sysstatus.report(None), &app.live.clocks()),
        "naming" => {
            let pattern = app.reports.settings().naming;
            if pattern.is_empty() {
                return Err("Set the pattern of camera names on the Reports page first.".into());
            }
            naming_rows(&pattern, &app.sysstatus.report(None))
        }
        _ => return Err("This kind of report is not known.".into()),
    };
    Ok(file(rows))
}

/// Rows as the bytes of a CSV file, with the mark for Excel.
pub(super) fn file(rows: Rows) -> Vec<u8> {
    let rows: Rows = rows.into_iter().map(|row| row.iter().map(|cell| crate::log::scrub(cell).into_owned()).collect()).collect();
    format!("\u{feff}{}", support::csv(&rows)).into_bytes()
}

fn yes(on: bool) -> String {
    if on { "Yes" } else { "No" }.into()
}

/// Bytes as gigabytes with one decimal.
fn gb(bytes: u64) -> String {
    format!("{:.1}", bytes as f64 / 1e9)
}

/// Minutes as days, to one decimal where it is not whole.
pub(super) fn days(minutes: u64) -> String {
    let d = minutes as f64 / 1440.0;
    if d.fract() == 0.0 { format!("{d}") } else { format!("{d:.1}") }
}

fn head(cells: &[&str]) -> Vec<String> {
    cells.iter().map(|c| c.to_string()).collect()
}

/// A device of another kind than cameras: (kind, name, enabled, id of its hardware).
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Other {
    kind: &'static str,
    name: String,
    enabled: bool,
    hardware_id: String,
}

/// Every microphone, speaker, metadata device, input and output, switched off ones too: five
/// requests with the service account.
async fn other_devices(app: &AppState) -> Result<Vec<Other>, String> {
    let client = app.conn.need().map_err(|e| e.message)?;
    let reads = join_all(OTHER_KINDS.iter().map(|(kind, _)| {
        let client = client.clone();
        async move { client.call(Method::GET, &format!("{kind}?disabled"), None).await }
    }))
    .await;
    let mut all = vec![];
    for ((_, kind), read) in OTHER_KINDS.iter().zip(reads) {
        let read = read.map_err(|e| e.message)?;
        for d in read["array"].as_array().into_iter().flatten() {
            let parent = &d["relations"]["parent"];
            all.push(Other {
                kind,
                name: d["name"].as_str().or(d["displayName"].as_str()).unwrap_or("").to_string(),
                enabled: d["enabled"].as_bool().unwrap_or(true),
                hardware_id: if parent["type"] == "hardware" { parent["id"].as_str().unwrap_or("").to_lowercase() } else { String::new() },
            });
        }
    }
    Ok(all)
}

/// The open alarms, newest first, with the service account.
async fn open_alarms(app: &AppState) -> Result<Vec<Value>, String> {
    let client = app.conn.need().map_err(|e| e.message)?;
    let read = client.call(Method::GET, &format!("alarms?state.level=lt:11&orderBy=desc:time&size={ALARMS_AT_MOST}"), None).await.map_err(|e| match e.status {
        Some(404) => "Milestone does not offer alarms here.".to_string(),
        _ => e.message,
    })?;
    Ok(read["array"].as_array().cloned().unwrap_or_default())
}

/// Every storage and archive of every recording server: how full, how long it keeps.
pub(super) fn storage_rows(recorders: &[crate::sysstatus::RecorderOut]) -> Rows {
    let mut rows = vec![head(&["Recording server", "Storage", "Kind", "Path", "Available", "Used (GB)", "Free (GB)", "Full (%)", "State", "Size (GB)", "Keeps (days)"])];
    for r in recorders {
        for s in &r.storages {
            let state = match s.level {
                "ok" => "OK",
                _ if !s.available => "Not available",
                "warn" => "Nearly full",
                _ => "Full",
            };
            rows.push(vec![
                r.name.clone(),
                s.name.clone(),
                if s.archive { "Archive" } else { "Recording" }.into(),
                s.path.clone(),
                yes(s.available),
                gb(s.used),
                gb(s.free),
                s.percent.map(|p| format!("{p}")).unwrap_or_default(),
                state.into(),
                s.max_size_mb.map(|mb| format!("{:.1}", mb as f64 / 1000.0)).unwrap_or_default(),
                s.retain_minutes.map(days).unwrap_or_default(),
            ]);
        }
    }
    rows
}

/// Every recording server: connected or why not, its version and its cameras.
pub(super) fn recorder_rows(recorders: &[crate::sysstatus::RecorderOut]) -> Rows {
    let mut rows = vec![head(&["Recording server", "Host", "Version", "Enabled", "Connected", "Why", "Cameras", "Online", "Offline", "Mbit/s", "Storages"])];
    for r in recorders {
        rows.push(vec![
            r.name.clone(),
            r.host.clone(),
            r.version.clone(),
            yes(r.enabled),
            yes(r.ok),
            r.error.clone().unwrap_or_default(),
            r.cameras.to_string(),
            r.cameras_online.to_string(),
            r.cameras_offline.to_string(),
            r.bytes_per_second.map(|b| format!("{:.1}", b as f64 * 8.0 / 1e6)).unwrap_or_default(),
            r.storages.len().to_string(),
        ]);
    }
    rows
}

/// Every camera, hardware and other device that is switched off.
pub(super) fn disabled_rows(cameras: &[(crate::sysstatus::DeviceRow, String)], hardware: &[crate::sysstatus::HardwareRow], others: &[Other]) -> Rows {
    let mut rows = vec![head(&["Kind", "Name", "Hardware", "Address", "Recording server"])];
    let recorder_of = |hardware_id: &str| cameras.iter().find(|(c, _)| c.hardware_id.eq_ignore_ascii_case(hardware_id)).map(|(c, _)| c.recorder_name.clone()).unwrap_or_default();
    for h in hardware.iter().filter(|h| !h.enabled) {
        rows.push(vec!["Hardware".into(), h.name.clone(), String::new(), h.address.clone(), recorder_of(&h.id)]);
    }
    for (c, _) in cameras.iter().filter(|(c, _)| !c.enabled) {
        rows.push(vec!["Camera".into(), c.name.clone(), c.hardware_name.clone(), c.address.clone(), c.recorder_name.clone()]);
    }
    for o in others.iter().filter(|o| !o.enabled) {
        let hw = hardware.iter().find(|h| h.id.eq_ignore_ascii_case(&o.hardware_id));
        rows.push(vec![o.kind.into(), o.name.clone(), hw.map(|h| h.name.clone()).unwrap_or_default(), hw.map(|h| h.address.clone()).unwrap_or_default(), recorder_of(&o.hardware_id)]);
    }
    rows
}

/// How many of each kind every recording server has, and all of them together.
pub(super) fn count_rows(recorders: &[crate::sysstatus::RecorderOut], cameras: &[(crate::sysstatus::DeviceRow, String)], hardware: &[crate::sysstatus::HardwareRow], others: &[Other]) -> Rows {
    use crate::sysstatus::CamState;
    let mut head_row = head(&["Recording server", "Hardware", "Hardware switched off", "Cameras", "Cameras switched off", "Online", "Offline", "Not licensed", "Recording now", "Recording switched off"]);
    head_row.extend(OTHER_KINDS.iter().map(|(_, name)| format!("{name}s")));
    let mut rows = vec![head_row];
    let line = |name: String, hw: Vec<&crate::sysstatus::HardwareRow>, cams: Vec<&crate::sysstatus::DeviceRow>| {
        let ids: std::collections::HashSet<String> = hw.iter().map(|h| h.id.to_lowercase()).collect();
        let state = |s: CamState| cams.iter().filter(|c| c.state == s).count().to_string();
        let mut row = vec![
            name,
            hw.len().to_string(),
            hw.iter().filter(|h| !h.enabled).count().to_string(),
            cams.len().to_string(),
            cams.iter().filter(|c| !c.enabled).count().to_string(),
            state(CamState::Online),
            state(CamState::Offline),
            state(CamState::Unlicensed),
            cams.iter().filter(|c| c.recording).count().to_string(),
            cams.iter().filter(|c| c.recording_off).count().to_string(),
        ];
        row.extend(OTHER_KINDS.iter().map(|(_, kind)| others.iter().filter(|o| o.kind == *kind && ids.contains(&o.hardware_id)).count().to_string()));
        row
    };
    for r in recorders {
        let hw = hardware.iter().filter(|h| h.recorder_id.eq_ignore_ascii_case(&r.id)).collect();
        let cams = cameras.iter().map(|(c, _)| c).filter(|c| c.recorder_id.eq_ignore_ascii_case(&r.id)).collect();
        rows.push(line(r.name.clone(), hw, cams));
    }
    rows.push(line("All".into(), hardware.iter().collect(), cameras.iter().map(|(c, _)| c).collect()));
    rows
}

/// A moment of Milestone (ISO, UTC) by the clock of the service.
fn local(moment: &str) -> String {
    DateTime::parse_from_rfc3339(moment).map(|t| t.with_timezone(&Local).format("%Y-%m-%d %H:%M:%S").to_string()).unwrap_or_else(|_| moment.to_string())
}

/// Every open alarm, newest first.
pub(super) fn alarm_rows(alarms: &[Value]) -> Rows {
    let text = |v: &Value| match v {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    };
    let mut rows = vec![head(&["Number", "Name", "Time", "Priority", "State", "Source", "Assigned to", "Message"])];
    for a in alarms {
        rows.push(vec![text(&a["localId"]), text(&a["name"]), local(a["time"].as_str().unwrap_or("")), text(&a["priority"]["name"]), text(&a["state"]["name"]), text(&a["sourceName"]), text(&a["assignedTo"]["displayName"]), text(&a["message"])]);
    }
    rows
}

// ---------- hardware: security check, models

/// One hardware for the security check and the models: as the list has it, with its firmware.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Device {
    pub name: String,
    pub recorder: String,
    pub address: String,
    pub model: String,
    pub enabled: bool,
    /// When its password was last changed, in ms.
    pub password_ms: Option<i64>,
    pub firmware: String,
    pub cameras: usize,
}

/// A password older than this is named.
const PASSWORD_DAYS: i64 = 365;

/// Every hardware with its firmware (`hardwareDriverSettings`, one small request each, four at a
/// time, without anything named like a secret).
async fn devices(app: &AppState) -> Result<Vec<Device>, String> {
    let client = app.conn.need().map_err(|e| e.message)?;
    let listed = client.hardware_all().await.map_err(|e| e.message)?;
    let recorders = app.conn.recorders().await.map_err(|e| e.message)?;
    let cameras = app.sysstatus.report(None);
    let mut all = vec![];
    for some in listed.chunks(AT_ONCE) {
        let settings = join_all(some.iter().map(|h| client.part("hardware", h["id"].as_str().unwrap_or(""), "hardwareDriverSettings"))).await;
        for (h, settings) in some.iter().zip(settings) {
            let id = h["id"].as_str().unwrap_or("");
            let on = h["relations"]["parent"]["id"].as_str().unwrap_or("");
            all.push(Device {
                name: h["name"].as_str().unwrap_or(id).to_string(),
                recorder: recorders.iter().find(|r| r.id.eq_ignore_ascii_case(on)).map(|r| r.name.clone()).unwrap_or_default(),
                address: h["address"].as_str().unwrap_or("").to_string(),
                model: h["model"].as_str().unwrap_or("").to_string(),
                enabled: h["enabled"].as_bool().unwrap_or(true),
                password_ms: password_changed(&h["passwordLastModified"]),
                firmware: settings.as_ref().and_then(|s| s["hardwareDriverSettings"]["firmwareVersion"].as_str()).unwrap_or("").trim().to_string(),
                cameras: cameras.iter().filter(|(c, _)| c.hardware_id.eq_ignore_ascii_case(id)).count(),
            });
        }
    }
    all.sort_by(|a, b| crate::report::natural(&a.name, &b.name));
    Ok(all)
}

/// When the password of a hardware was changed, as Milestone says it. Measured on 25.3 (2025 R3), 2026-12-22: a
/// password never changed reads "0001-01-01T00:00:00+00:00"; such a date, and any before 2000, says nothing.
fn password_changed(v: &Value) -> Option<i64> {
    let at = DateTime::parse_from_rfc3339(v.as_str()?).ok()?;
    (at.year() >= 2000).then(|| at.timestamp_millis())
}

/// What the security check says of one hardware: plain HTTP, an old password, no password date.
pub(super) fn findings(d: &Device, now_ms: i64) -> Vec<String> {
    let mut said = vec![];
    if d.address.to_ascii_lowercase().starts_with("http://") {
        said.push("Reached over HTTP, not HTTPS".to_string());
    }
    match d.password_ms {
        Some(at) if now_ms - at > PASSWORD_DAYS * DAY_MS => said.push(format!("Password not changed for {} days", (now_ms - at) / DAY_MS)),
        None => said.push("Milestone does not say when the password was changed".to_string()),
        _ => {}
    }
    if d.firmware.is_empty() {
        said.push("Milestone does not say its firmware".to_string());
    }
    said
}

/// Every hardware with what the security check finds, those with findings first.
pub(super) fn security_rows(devices: &[Device], now_ms: i64) -> Rows {
    let mut rows = vec![head(&["Hardware", "Recording server", "Address", "HTTPS", "Model", "Firmware", "Password changed", "Password age (days)", "Enabled", "Findings"])];
    let mut found: Vec<(&Device, Vec<String>)> = devices.iter().map(|d| (d, findings(d, now_ms))).collect();
    found.sort_by_key(|(_, f)| f.is_empty());
    for (d, f) in found {
        rows.push(vec![
            d.name.clone(),
            d.recorder.clone(),
            d.address.clone(),
            yes(d.address.to_ascii_lowercase().starts_with("https://")),
            d.model.clone(),
            d.firmware.clone(),
            d.password_ms.map(crate::models::moment).unwrap_or_default(),
            d.password_ms.map(|t| ((now_ms - t) / DAY_MS).to_string()).unwrap_or_default(),
            yes(d.enabled),
            f.join("; "),
        ]);
    }
    rows
}

/// The maker of a model, as the first word of its name ("AXIS P3245-V" is AXIS): a guess, as
/// Milestone has no field for it.
pub(super) fn maker(model: &str) -> String {
    model.split_whitespace().next().unwrap_or("").to_string()
}

/// The hardware grouped by maker, model and firmware, with how many and which.
pub(super) fn model_rows(devices: &[Device]) -> Rows {
    let mut groups: BTreeMap<(String, String, String), Vec<&Device>> = BTreeMap::new();
    for d in devices {
        groups.entry((maker(&d.model).to_uppercase(), d.model.clone(), d.firmware.clone())).or_default().push(d);
    }
    let mut rows = vec![head(&["Maker", "Model", "Firmware", "Hardware", "Cameras", "Firmware versions of the model", "Hardware names"])];
    for ((_, model, firmware), list) in &groups {
        let versions = groups.keys().filter(|(_, m, _)| m == model).count();
        rows.push(vec![
            maker(model),
            model.clone(),
            firmware.clone(),
            list.len().to_string(),
            list.iter().map(|d| d.cameras).sum::<usize>().to_string(),
            versions.to_string(),
            list.iter().map(|d| d.name.as_str()).collect::<Vec<_>>().join("; "),
        ]);
    }
    rows
}

// ---------- camera clocks

/// A picture time further than this from the clock of the service is named.
const CLOCK_OFF_MS: i64 = 5_000;

/// Every camera with how far the time of its pictures lay from the clock of the service when it
/// was last watched live; those off by more than 5 s first, then those never watched.
pub(super) fn clock_rows(cameras: &[(crate::sysstatus::DeviceRow, String)], clocks: &HashMap<String, (i64, i64)>) -> Rows {
    let mut rows = vec![head(&["Camera", "Recording server", "Seen", "Picture time minus service time (s)", "State"])];
    let mut seen: Vec<(&crate::sysstatus::DeviceRow, Option<&(i64, i64)>)> = cameras.iter().filter(|(c, _)| c.enabled).map(|(c, _)| (c, clocks.get(&c.id.to_lowercase()))).collect();
    let rank = |k: &Option<&(i64, i64)>| match k {
        Some((off, _)) if off.abs() > CLOCK_OFF_MS => 0,
        None => 2,
        _ => 1,
    };
    seen.sort_by_key(|(_, k)| rank(k));
    for (c, k) in seen {
        let state = match k {
            Some((off, _)) if off.abs() > CLOCK_OFF_MS => "Off by more than 5 s",
            Some(_) => "OK",
            None => "Not watched live since the service started",
        };
        rows.push(vec![c.name.clone(), c.recorder_name.clone(), k.map(|(_, at)| crate::models::moment(*at)).unwrap_or_default(), k.map(|(off, _)| format!("{:.1}", *off as f64 / 1000.0)).unwrap_or_default(), state.into()]);
    }
    rows
}

// ---------- naming

/// Every camera against the naming pattern: those that do not fit, or share a name, first.
pub(super) fn naming_rows(pattern: &str, cameras: &[(crate::sysstatus::DeviceRow, String)]) -> Rows {
    let mut rows = vec![head(&["Camera", "Fits the pattern", "Same name as another camera", "Enabled", "Hardware", "Recording server"])];
    let twice = |name: &str| cameras.iter().filter(|(c, _)| c.name.eq_ignore_ascii_case(name)).count() > 1;
    let mut checked: Vec<(&crate::sysstatus::DeviceRow, bool, bool)> = cameras.iter().map(|(c, _)| (c, crate::report::fits(pattern, &c.name), twice(&c.name))).collect();
    checked.sort_by_key(|(_, fit, twice)| *fit && !*twice);
    for (c, fit, twice) in checked {
        rows.push(vec![c.name.clone(), yes(fit), yes(twice), yes(c.enabled), c.hardware_name.clone(), c.recorder_name.clone()]);
    }
    rows
}

// ---------- retention

/// The earliest moment the oldest recording is looked for from: 2000-01-01.
const EPOCH_MS: i64 = 946_684_800_000;
const DAY_MS: i64 = 86_400_000;
/// Cameras asked at once, and how long a recording server has for one camera.
const AT_ONCE: usize = 4;
const ANSWER_WITHIN: Duration = Duration::from_secs(15);

/// What is known of one camera for the retention check.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Kept {
    pub camera: String,
    pub recorder: String,
    pub storage: String,
    /// How long its storage and the archives after it keep recordings together, in minutes.
    pub promised_minutes: Option<u64>,
    /// When the camera was made, in ms.
    pub created_ms: Option<i64>,
    pub recording_off: bool,
    /// The begin of its oldest recording and the end of its newest, in ms; Err why they could not be asked.
    pub span: Result<Option<(i64, i64)>, String>,
}

/// Each enabled camera with the time its storage promises to keep recordings and the oldest and
/// newest recording its recording server has. Two `SequencesGetAround` per camera with the token of
/// the service, four cameras at a time; reads only.
async fn retention(app: &AppState) -> Result<Vec<Kept>, String> {
    let client = app.conn.need().map_err(|e| e.message)?;
    let rows = app.sysstatus.report(None);
    let configured = client.cameras_all().await.map_err(|e| e.message)?;
    let recorders = app.conn.recorders().await.map_err(|e| e.message)?;
    // storage id -> (name, minutes its storage keeps and then its archives keep)
    let mut storages: HashMap<String, (String, Option<u64>)> = HashMap::new();
    for r in recorders.iter().filter(|r| rows.iter().any(|(c, _)| c.recorder_id.eq_ignore_ascii_case(&r.id))) {
        for st in client.recorder_storages(&r.id).await.map_err(|e| e.message)? {
            let id = st["id"].as_str().unwrap_or("").to_lowercase();
            let archives = client.call(Method::GET, &format!("storages/{id}/archiveStorages"), None).await.map(|a| a["array"].as_array().cloned().unwrap_or_default()).unwrap_or_default();
            // The archives are a chain by retention time (6.10): the longest of all is how long a recording stays.
            let longest = std::iter::once(&st).chain(archives.iter()).filter_map(|x| x["retainMinutes"].as_u64()).max();
            storages.insert(id, (st["name"].as_str().unwrap_or("").to_string(), longest));
        }
    }
    let now = Utc::now().timestamp_millis();
    let mut all = vec![];
    for some in rows.iter().filter(|(c, _)| c.enabled).collect::<Vec<_>>().chunks(AT_ONCE) {
        let asked = join_all(some.iter().map(|(c, _)| {
            let recorder = recorders.iter().find(|r| r.id.eq_ignore_ascii_case(&c.recorder_id)).cloned();
            async move {
                let r = recorder.ok_or("Its recording server is not known.")?;
                let r = &r;
                let ask = |center, before, after| async move {
                    tokio::time::timeout(ANSWER_WITHIN, app.recorders.sequences_around(r, &c.id, center, before, after)).await.map_err(|_| "The recording server did not answer in time.".to_string())?
                };
                let (oldest, newest) = tokio::join!(ask(EPOCH_MS, 0, 1), ask(now, 1, 0));
                let (oldest, newest) = (oldest?, newest?);
                Ok::<_, String>(oldest.iter().map(|s| s.0).min().zip(newest.iter().map(|s| s.1).max()))
            }
        }))
        .await;
        for ((c, _), span) in some.iter().zip(asked) {
            let item = configured.iter().find(|x| x["id"].as_str().is_some_and(|id| id.eq_ignore_ascii_case(&c.id)));
            let storage = item.and_then(|x| x["recordingStorage"]["id"].as_str()).unwrap_or("").to_lowercase();
            let (storage, promised) = storages.get(&storage).cloned().unwrap_or_default();
            let created = item.and_then(|x| x["createdDate"].as_str()).and_then(|t| DateTime::parse_from_rfc3339(t).ok()).map(|t| t.timestamp_millis());
            all.push(Kept { camera: c.name.clone(), recorder: c.recorder_name.clone(), storage, promised_minutes: promised, created_ms: created, recording_off: c.recording_off, span });
        }
    }
    Ok(all)
}

/// How one camera keeps its recordings, in words: "OK", "Shorter than set", "Nothing in 24 hours",
/// "No recordings", "Recording switched off" or "Not asked"; and the days it holds now.
pub(super) fn retention_state(k: &Kept, now_ms: i64) -> (&'static str, Option<f64>) {
    let span = match &k.span {
        Err(_) => return ("Not asked", None),
        Ok(None) if k.recording_off => return ("Recording switched off", None),
        Ok(None) => return ("No recordings", None),
        Ok(Some(span)) => *span,
    };
    let held = (span.1 - span.0) as f64 / DAY_MS as f64;
    if now_ms - span.1 > DAY_MS {
        return ("Nothing in 24 hours", Some(held));
    }
    // What can be expected: what the storage promises, but no more than the camera has been there.
    let promised = k.promised_minutes.map(|m| m as f64 / 1440.0);
    let age = k.created_ms.map(|t| (now_ms - t) as f64 / DAY_MS as f64);
    let expected = match (promised, age) {
        (Some(p), Some(a)) => Some(p.min(a)),
        (p, _) => p,
    };
    // A day of slack: recordings are deleted in steps, and a camera may record on motion only.
    if expected.is_some_and(|e| held < e - 1.0) { ("Shorter than set", Some(held)) } else { ("OK", Some(held)) }
}

/// Every enabled camera: how long its storage keeps recordings, and how long it holds now.
pub(super) fn retention_rows(kept: &[Kept], now_ms: i64) -> Rows {
    let mut rows = vec![head(&["Camera", "Recording server", "Storage", "Keeps (days)", "Oldest recording", "Newest recording", "Holds (days)", "State", "Why"])];
    let day = |ms: i64| crate::models::moment(ms);
    for k in kept {
        let (state, held) = retention_state(k, now_ms);
        let span = k.span.as_ref().ok().copied().flatten();
        rows.push(vec![
            k.camera.clone(),
            k.recorder.clone(),
            k.storage.clone(),
            k.promised_minutes.map(days).unwrap_or_default(),
            span.map(|s| day(s.0)).unwrap_or_default(),
            span.map(|s| day(s.1)).unwrap_or_default(),
            held.map(|d| format!("{d:.1}")).unwrap_or_default(),
            state.into(),
            k.span.as_ref().err().cloned().unwrap_or_default(),
        ]);
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_camera_holding_less_than_its_storage_keeps_is_shorter_than_set_but_not_a_new_one() {
        let now = 100 * DAY_MS;
        let kept = |span, created: Option<i64>| Kept { camera: "Gate".into(), recorder: "Rec".into(), storage: "Local".into(), promised_minutes: Some(30 * 1440), created_ms: created, recording_off: false, span };
        // 30 days promised, 10 held, the camera is old: shorter than set
        assert_eq!(retention_state(&kept(Ok(Some((now - 10 * DAY_MS, now))), Some(0)), now), ("Shorter than set", Some(10.0)));
        // the camera was made 10 days ago: as much as can be
        assert_eq!(retention_state(&kept(Ok(Some((now - 10 * DAY_MS, now))), Some(now - 10 * DAY_MS)), now).0, "OK");
        // 29.5 of 30 days: within the day of slack
        assert_eq!(retention_state(&kept(Ok(Some((now - 59 * DAY_MS / 2, now))), None), now).0, "OK");
        // the newest recording is two days old
        assert_eq!(retention_state(&kept(Ok(Some((now - 30 * DAY_MS, now - 2 * DAY_MS))), None), now).0, "Nothing in 24 hours");
        assert_eq!(retention_state(&kept(Ok(None), None), now).0, "No recordings");
        assert_eq!(retention_state(&Kept { recording_off: true, ..kept(Ok(None), None) }, now).0, "Recording switched off");
        let rows = retention_rows(&[kept(Err("The recording server did not answer in time.".into()), None)], now);
        assert_eq!(rows[1][3..], ["30", "", "", "", "Not asked", "The recording server did not answer in time."]);
    }

    #[test]
    fn a_password_never_changed_is_not_an_old_password() {
        assert_eq!(password_changed(&json!("0001-01-01T00:00:00+00:00")), None);
        assert_eq!(password_changed(&json!("")), None);
        assert_eq!(password_changed(&json!("2026-12-01T10:00:00+00:00")), Some(DateTime::parse_from_rfc3339("2026-12-01T10:00:00+00:00").unwrap().timestamp_millis()));
    }

    #[test]
    fn the_security_check_names_plain_http_an_old_password_and_an_unknown_firmware_first() {
        let now = 1000 * DAY_MS;
        let fine = Device { name: "A".into(), recorder: "Rec".into(), address: "https://192.0.2.10/".into(), model: "P3245".into(), enabled: true, password_ms: Some(now - 10 * DAY_MS), firmware: "11.2".into(), cameras: 1 };
        let old = Device { name: "B".into(), address: "http://192.0.2.11/".into(), password_ms: Some(now - 400 * DAY_MS), firmware: String::new(), ..fine.clone() };
        assert!(findings(&fine, now).is_empty());
        assert_eq!(findings(&old, now), ["Reached over HTTP, not HTTPS", "Password not changed for 400 days", "Milestone does not say its firmware"]);
        let rows = security_rows(&[fine, old], now);
        assert_eq!(rows[1][0], "B");
        assert_eq!(rows[1][3], "No");
        assert_eq!(rows[2][..4], ["A", "Rec", "https://192.0.2.10/", "Yes"]);
        assert_eq!(rows[2][9], "");
    }

    #[test]
    fn hardware_is_grouped_by_maker_model_and_firmware() {
        let d = |name: &str, model: &str, firmware: &str| Device { name: name.into(), recorder: String::new(), address: String::new(), model: model.into(), enabled: true, password_ms: None, firmware: firmware.into(), cameras: 2 };
        let rows = model_rows(&[d("A", "AXIS P3245", "11.2"), d("B", "AXIS P3245", "11.2"), d("C", "AXIS P3245", "10.1"), d("D", "Bosch X", "")]);
        assert_eq!(rows.len(), 4);
        assert_eq!(rows[1], ["AXIS", "AXIS P3245", "10.1", "1", "2", "2", "C"]);
        assert_eq!(rows[2], ["AXIS", "AXIS P3245", "11.2", "2", "4", "2", "A; B"]);
        assert_eq!(rows[3][..2], ["Bosch", "Bosch X"]);
    }

    #[test]
    fn a_camera_whose_pictures_are_off_by_more_than_five_seconds_comes_first() {
        let row = |id: &str| crate::sysstatus::DeviceRow {
            id: id.into(), name: id.into(), recorder_id: String::new(), recorder_name: "Rec".into(), hardware_id: String::new(), hardware_name: String::new(), address: String::new(), enabled: true,
            state: crate::sysstatus::CamState::Online, reason: String::new(), recording: true, recording_off: false, motion: false, overflow: false, db_repair: false,
            width: None, height: None, codec: None, fps: None, fps_requested: None, bytes_per_second: None, used_bytes: None, at: None,
        };
        let cams = [(row("A"), String::new()), (row("B"), String::new()), (row("C"), String::new())];
        let clocks = HashMap::from([("a".to_string(), (-300, 0)), ("b".to_string(), (-61_000, 0))]);
        let rows = clock_rows(&cams, &clocks);
        assert_eq!(rows[1][0], "B");
        assert_eq!(rows[1][3..], ["-61.0", "Off by more than 5 s"]);
        assert_eq!(rows[2][3..], ["-0.3", "OK"]);
        assert_eq!(rows[3][4], "Not watched live since the service started");
    }

    #[test]
    fn retention_is_said_in_days_and_sizes_in_gigabytes() {
        assert_eq!(days(43200), "30");
        assert_eq!(days(2160), "1.5");
        assert_eq!(gb(1_500_000_000), "1.5");
    }

    #[test]
    fn an_open_alarm_is_one_row_with_its_number_names_and_time_and_nobody_assigned_is_empty() {
        let rows = alarm_rows(&[json!({ "localId": 12, "name": "=Door", "time": "not a moment", "priority": { "name": "High" }, "state": { "name": "New" }, "sourceName": "Gate", "assignedTo": null, "message": "Forced" })]);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[1], ["12", "=Door", "not a moment", "High", "New", "Gate", "", "Forced"]);
        // a name a spreadsheet would take for a formula is written as text
        assert!(String::from_utf8(file(rows)).unwrap().contains("\r\n12,'=Door,"));
    }

    #[test]
    fn switched_off_hardware_and_devices_are_listed_with_their_hardware() {
        let hw = crate::sysstatus::HardwareRow { id: "H1".into(), name: "Axis".into(), enabled: false, address: "http://192.0.2.10".into(), ..Default::default() };
        let others = [Other { kind: "Microphone", name: "Mic".into(), enabled: false, hardware_id: "h1".into() }, Other { kind: "Output", name: "On".into(), enabled: true, hardware_id: "h1".into() }];
        let rows = disabled_rows(&[], &[hw], &others);
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[1][..2], ["Hardware", "Axis"]);
        assert_eq!(rows[2][..4], ["Microphone", "Mic", "Axis", "http://192.0.2.10"]);
    }
}
