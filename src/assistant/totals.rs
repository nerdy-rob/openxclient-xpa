//! What a model gets counted and worked out instead of doing it itself: how many cameras use a codec, which alarm came
//! most often, a retention time in days. Small models miscount long lists and miscalculate minutes.

use serde_json::{json, Map, Value};

/// The names a total lists, the most frequent first.
const NAMED_AT_MOST: usize = 20;
/// The alarms given as rows beside their totals, the newest: few of a period, which is asked for its counts. A long list
/// costs a local model many seconds.
fn listed(tool: &str) -> usize {
    if tool == "alarm_stats_get" { 20 } else { 50 }
}

/// Whether the answer of this tool is counted here, and so may be larger than a model could read.
pub fn counts(tool: &str) -> bool {
    matches!(tool, "alarms_list" | "alarm_stats_get")
}

/// The answer of a tool with what is worked out of it. Totals stand first: the end of a long answer is cut.
pub fn add(tool: &str, answer: &mut Value) {
    retention(answer);
    match tool {
        "cameras_config_list" => first(answer, codecs),
        "alarms_list" | "alarm_stats_get" => {
            first(answer, |a| alarms(a, listed(tool)));
            if let Some(rows) = answer.get_mut("alarms").and_then(Value::as_array_mut) {
                rows.truncate(listed(tool));
            }
        }
        _ => {}
    }
}

fn first(answer: &mut Value, totals: impl Fn(&Map<String, Value>) -> Option<Value>) {
    let Some(old) = answer.as_object_mut() else { return };
    if let Some(totals) = totals(old) {
        let mut new = Map::from_iter([("totals".to_string(), totals)]);
        new.append(old);
        *old = new;
    }
}

/// `retainMinutes` becomes `retention` in words, however deep.
fn retention(value: &mut Value) {
    match value {
        Value::Object(o) => {
            let minutes = o.get("retainMinutes").and_then(|m| m.as_f64().or_else(|| m.as_str()?.parse().ok()));
            if let Some(minutes) = minutes.filter(|m| m.is_finite() && *m >= 0.0) {
                // In the place of the minutes, not at the end.
                *o = std::mem::take(o).into_iter().map(|(k, v)| if k == "retainMinutes" { ("retention".to_string(), json!(time(minutes))) } else { (k, v) }).collect();
            }
            o.values_mut().for_each(retention);
        }
        Value::Array(a) => a.iter_mut().for_each(retention),
        _ => {}
    }
}

fn time(minutes: f64) -> String {
    let (n, unit) = if minutes >= 1440.0 { (minutes / 1440.0, "day") } else if minutes >= 60.0 { (minutes / 60.0, "hour") } else { (minutes, "minute") };
    let n = (n * 10.0).round() / 10.0;
    format!("{n} {unit}{}", if n == 1.0 { "" } else { "s" })
}

/// A codec without its profile: Milestone's drivers write "H.264 High Profile", "H.264 Main Profile", "h264".
fn family(codec: &str) -> &str {
    let plain: String = codec.chars().filter(|c| c.is_ascii_alphanumeric()).collect::<String>().to_ascii_uppercase();
    match plain.as_str() {
        p if p.starts_with("H264") => "H.264",
        p if p.starts_with("H265") || p.starts_with("HEVC") => "H.265",
        p if p.starts_with("MJPEG") || p.starts_with("JPEG") => "MJPEG",
        _ => codec.trim(),
    }
}

/// How often each name comes, the most frequent first, names that come alike in their first order.
fn counted<'a>(names: impl Iterator<Item = &'a str>) -> Vec<(&'a str, usize)> {
    let mut out: Vec<(&str, usize)> = vec![];
    let mut at = std::collections::HashMap::new();
    for name in names {
        let i = *at.entry(name).or_insert_with(|| {
            out.push((name, 0));
            out.len() - 1
        });
        out[i].1 += 1;
    }
    out.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
    out
}

fn codecs(answer: &Map<String, Value>) -> Option<Value> {
    let cameras = answer.get("cameras")?.as_array()?;
    let mut used: Vec<Vec<&str>> = vec![];
    for camera in cameras {
        let mut of: Vec<&str> = camera["streams"].as_array().into_iter().flatten().filter_map(|s| s["codec"].as_str()).filter(|c| !c.trim().is_empty()).map(family).collect();
        of.sort_unstable();
        of.dedup();
        used.push(of);
    }
    let by: Vec<Value> = counted(used.iter().flatten().copied())
        .into_iter()
        .take(NAMED_AT_MOST)
        .map(|(codec, n)| json!({ "codec": codec, "cameras": n, "camerasWithNoOther": used.iter().filter(|of| of[..] == [codec]).count() }))
        .collect();
    let mut out = json!({ "cameras": cameras.len(), "byCodec": by, "camerasWithoutKnownCodec": used.iter().filter(|of| of.is_empty()).count() });
    if answer.get("more") == Some(&json!(true)) {
        out["note"] = json!("Only of the cameras in this part.");
    }
    Some(out)
}

fn alarms(answer: &Map<String, Value>, listed: usize) -> Option<Value> {
    let alarms = answer.get("alarms")?.as_array()?;
    let by = |at: &str| -> Vec<Value> {
        counted(alarms.iter().filter_map(|a| a.pointer(at)?.as_str())).into_iter().take(NAMED_AT_MOST).map(|(name, n)| json!({ "name": name, "alarms": n })).collect()
    };
    let mut out = json!({ "alarms": alarms.len(), "byName": by("/name"), "bySource": by("/source"), "byPriority": by("/priority/name"), "byState": by("/state/name") });
    let mut notes = vec![];
    if answer.get("more") == Some(&json!(true)) {
        notes.push(format!("There are more: only the newest {} are counted.", alarms.len()));
    }
    if alarms.len() > listed {
        notes.push(format!("All {} are counted here; only the newest {listed} are listed below.", alarms.len()));
    }
    if !notes.is_empty() {
        out["note"] = json!(notes.join(" "));
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_retention_time_is_given_in_days_and_not_in_minutes() {
        let mut value = json!({ "recorders": [{ "storages": [{ "name": "A", "retainMinutes": 40320, "level": "ok" }, { "name": "B", "retainMinutes": "1440" }, { "name": "C", "retainMinutes": null }] }] });
        add("system_status_get", &mut value);
        assert_eq!(value.to_string(), json!({ "recorders": [{ "storages": [{ "name": "A", "retention": "28 days", "level": "ok" }, { "name": "B", "retention": "1 day" }, { "name": "C", "retainMinutes": null }] }] }).to_string());
        assert_eq!([30.0, 60.0, 90.0, 2160.0, 129_600.0].map(time), ["30 minutes", "1 hour", "1.5 hours", "1.5 days", "90 days"]);
    }

    #[test]
    fn cameras_are_counted_by_codec_whatever_the_profile_is_called() {
        let camera = |codecs: &[&str]| json!({ "streams": codecs.iter().map(|c| json!({ "codec": c })).collect::<Vec<_>>() });
        let mut value = json!({ "cameras": [camera(&["H.264 High Profile", "h264"]), camera(&["H.264 Main Profile"]), camera(&["H.265", "MJPEG"]), camera(&["H.264"]), camera(&[])], "more": true });
        add("cameras_config_list", &mut value);
        assert_eq!(value.as_object().unwrap().keys().next().unwrap(), "totals");
        assert_eq!(value["totals"], json!({ "cameras": 5, "byCodec": [
            { "codec": "H.264", "cameras": 3, "camerasWithNoOther": 3 }, { "codec": "H.265", "cameras": 1, "camerasWithNoOther": 0 }, { "codec": "MJPEG", "cameras": 1, "camerasWithNoOther": 0 },
        ], "camerasWithoutKnownCodec": 1, "note": "Only of the cameras in this part." }));
        assert_eq!(value["cameras"].as_array().unwrap().len(), 5);
    }

    #[test]
    fn all_alarms_are_counted_and_only_the_newest_are_listed() {
        let alarm = |n: usize| json!({ "id": n, "name": if n % 3 == 0 { "Door forced" } else { "Motion" }, "source": "Gate", "priority": { "name": "High" }, "state": { "name": "New" } });
        let mut value = json!({ "leftOut": null, "alarms": (0..150).map(alarm).collect::<Vec<_>>() });
        add("alarm_stats_get", &mut value);
        assert_eq!(value["totals"]["alarms"], 150);
        assert_eq!(value["totals"]["byName"], json!([{ "name": "Motion", "alarms": 100 }, { "name": "Door forced", "alarms": 50 }]));
        assert_eq!(value["totals"]["bySource"], json!([{ "name": "Gate", "alarms": 150 }]));
        assert!(value["totals"]["note"].as_str().unwrap().contains("only the newest 20"));
        assert_eq!(value["alarms"].as_array().unwrap().len(), 20);
        assert_eq!(value["alarms"][0]["id"], 0);
        let mut none = json!({ "alarms": [] });
        add("alarms_list", &mut none);
        assert_eq!(none["totals"]["alarms"], 0);
        assert!(none["totals"].get("note").is_none());
    }
}
