//! Health reports: CSV files of what the service account sees, written by a schedule or by
//! "Write now" on the Reports page (`report::CSV_REPORTS`). Everything is read: nothing is
//! written to Milestone. The system status is asked anew first; what it does not hold (devices of
//! other kinds than cameras, alarms) is one list request each. Every cell goes through
//! `log::scrub` and `csv_cell`.

use super::*;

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

#[cfg(test)]
mod tests {
    use super::*;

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
