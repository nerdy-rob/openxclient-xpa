//! Changes the assistant proposes (5.10). A write tool changes nothing: `plan` reads the things again through the
//! guarded router with the asker's session and makes ITEMS, each one request to one route with what a person needs to
//! judge it. The items of a turn are one PROPOSAL, kept here, in memory only, until its card is pressed (`take`, single
//! use), dismissed, signed out of or ten minutes old. `send_one` reads "before" again and sends the kept request.
//! Every word of a card is made here, from what was read and from the table, never from the model's text.

use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

use futures::StreamExt;
use serde_json::{json, Map, Value};

use super::{send, send_or_turned_away, Asker, Inside, Tool};

/// Items of one proposal.
pub const ITEMS_AT_MOST: usize = 200;
/// Open proposals of one user, and of all; the oldest goes first.
const MINE_AT_MOST: usize = 20;
const ALL_AT_MOST: usize = 200;
const KEEP: Duration = Duration::from_secs(600);
/// Cameras read at the same time for one proposal.
const AT_ONCE: usize = 4;
/// Reasons the model is told of, and values a refusal lists.
const TOLD_AT_MOST: usize = 20;
const OFFERED_AT_MOST: usize = 30;

pub const OFF: &str = "Changes are switched off in the AI Assistant settings.";
pub const GONE: &str = "This card has expired or was used already.";
const MEANWHILE: &str = "Changed meanwhile: read it again.";
const NOT_FOUND: &str = "Not found, or you may not see it.";
const SO_ALREADY: &str = "It is so already.";

#[derive(Clone, Debug)]
pub struct Change {
    pub what: String,
    pub before: String,
    pub after: String,
}

/// Where "before" was read, and what stood there.
#[derive(Clone, Debug)]
pub enum Seen {
    /// A property of a row of `GET /api/devices/{kind}`.
    Listed { kind: &'static str, key: &'static str, was: Value },
    /// Values of `GET /api/cameras/{id}?many=1`, by JSON pointer.
    Camera { at: Vec<(String, Value)> },
}

/// The request that is kept.
#[derive(Clone, Debug)]
pub struct Write {
    pub path: String,
    pub body: Value,
    pub seen: Seen,
    /// What the camera must say afterwards, as texts: where Milestone says yes and may mean no.
    back: Vec<(String, String)>,
}

impl Write {
    /// What of the thing this write changes: the property, or the stream and setting pointers.
    fn touched(&self) -> Vec<&str> {
        match &self.seen {
            Seen::Listed { key, .. } => vec![key],
            // The reference only says which stream is meant: it is changed by nothing.
            Seen::Camera { at } => at.iter().map(|(pointer, _)| pointer.as_str()).filter(|p| !p.ends_with("/streamReferenceId")).collect(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Item {
    pub tool: &'static str,
    verb: &'static str,
    noun: &'static str,
    pub id: String,
    pub name: String,
    pub changes: Vec<Change>,
    note: Option<&'static str>,
    /// Why it cannot be done; then there is no `write`.
    cannot: Option<String>,
    pub write: Option<Write>,
}

impl Item {
    fn new(tool: &Tool, verb: &'static str, noun: &'static str, id: &str, name: &str) -> Item {
        Item { tool: tool.name, verb, noun, id: id.to_string(), name: name.to_string(), changes: vec![], note: None, cannot: None, write: None }
    }

    fn cannot(mut self, why: impl Into<String>) -> Item {
        self.changes.clear();
        self.note = None;
        self.write = None;
        self.cannot = Some(why.into());
        self
    }

    fn does(mut self, changes: Vec<Change>, write: Write) -> Item {
        self.changes = changes;
        self.write = Some(write);
        self
    }

    /// "camera" or the kind of device, for the card and Activity.
    pub fn noun(&self) -> &'static str {
        self.noun
    }

    /// Whether this later wish takes the place of an earlier item: the same tool and thing, and something of it that
    /// both change. What cannot be done never takes the place of a change.
    fn replaces(&self, old: &Item) -> bool {
        self.tool == old.tool
            && self.id.eq_ignore_ascii_case(&old.id)
            && match (&self.write, &old.write) {
                (Some(new), Some(old)) => new.touched().iter().any(|t| old.touched().contains(t)),
                (_, None) => true,
                (None, Some(_)) => false,
            }
    }

    fn view(&self) -> Value {
        let changes: Vec<Value> = self.changes.iter().map(|c| json!({ "what": c.what, "before": c.before, "after": c.after })).collect();
        let mut out = json!({ "name": self.name, "kind": self.noun, "id": self.id, "changes": changes });
        if let Some(note) = self.note {
            out["note"] = json!(note);
        }
        if let Some(why) = &self.cannot {
            out["cannot"] = json!(why);
        }
        out
    }
}

fn noun_of(kind: &str) -> &'static str {
    match kind {
        "microphones" => "microphone",
        "speakers" => "speaker",
        "metadata" => "metadata device",
        "inputs" => "input",
        "outputs" => "output",
        _ => "camera",
    }
}

fn path_of(kind: &str, id: &str) -> String {
    if kind == "cameras" { format!("/api/cameras/{id}") } else { format!("/api/devices/{kind}/{id}") }
}

/// A value as a card shows it and as two are compared.
fn plain(value: &Value) -> String {
    match value {
        Value::Null => String::new(),
        Value::String(text) => text.clone(),
        other => other.to_string(),
    }
}

/// The devices of a kind by their id in small letters.
pub async fn listed(inside: &Inside, asker: &Asker, kind: &str) -> Result<HashMap<String, Value>, String> {
    let read = send(inside, asker, "GET", &format!("/api/devices/{kind}"), None).await?;
    Ok(read["devices"].as_array().into_iter().flatten().filter_map(|d| Some((d["id"].as_str()?.to_ascii_lowercase(), d.clone()))).collect())
}

/// One camera with its streams and settings.
async fn camera(inside: &Inside, asker: &Asker, id: &str) -> Result<Value, String> {
    send(inside, asker, "GET", &format!("/api/cameras/{id}?many=1"), None).await
}

/// The items a call of a write tool stands for. `args` were checked against the tool.
pub async fn plan(inside: &Inside, asker: &Asker, tool: &'static Tool, args: &Map<String, Value>) -> Result<Vec<Item>, String> {
    let text = |key: &str| args.get(key).and_then(Value::as_str);
    let list = |key: &str| args.get(key).and_then(Value::as_array).cloned().unwrap_or_default();
    let ids = |key: &str| list(key).iter().filter_map(|v| v.as_str().map(String::from)).collect::<Vec<_>>();
    let pairs = |id: &str, value: &str| list("changes").iter().filter_map(|c| Some((c[id].as_str()?.to_string(), c[value].as_str()?.to_string()))).collect::<Vec<_>>();
    let kind = ["microphones", "speakers", "metadata", "inputs", "outputs"].into_iter().find(|k| text("kind") == Some(*k)).unwrap_or("cameras");
    let on = text("enabled") == Some("yes");
    Ok(match tool.name {
        "cameras_rename" => renamed(tool, "cameras", &pairs("camera", "name"), &listed(inside, asker, "cameras").await?),
        "devices_rename" => renamed(tool, kind, &pairs("device", "name"), &listed(inside, asker, kind).await?),
        "cameras_enable_set" => enabled(tool, "cameras", &ids("cameras"), on, &listed(inside, asker, "cameras").await?),
        "devices_enable_set" => enabled(tool, kind, &ids("devices"), on, &listed(inside, asker, kind).await?),
        "cameras_describe" => {
            // Owned, and made before the stream: the turn that waits for this is a task of its own.
            let reads: Vec<_> = pairs("camera", "description")
                .into_iter()
                .map(|(id, to)| {
                    let (inside, asker) = (inside.clone(), asker.clone());
                    async move { described(tool, &id, &to, camera(&inside, &asker, &id).await) }
                })
                .collect();
            let made: Vec<Item> = futures::stream::iter(reads).buffered(AT_ONCE).collect().await;
            made
        }
        "cameras_stream_set" => {
            let own = |key: &str| text(key).map(String::from);
            let wanted = Wanted { stream: own("stream"), codec: own("codec"), fps: args.get("fps").map(plain), resolution: own("resolution") };
            if wanted.codec.is_none() && wanted.fps.is_none() && wanted.resolution.is_none() {
                return Err("Give codec, fps or resolution.".into());
            }
            let reads: Vec<_> = ids("cameras")
                .into_iter()
                .map(|id| {
                    let (inside, asker, wanted) = (inside.clone(), asker.clone(), wanted.clone());
                    async move { streamed(tool, &id, &wanted, camera(&inside, &asker, &id).await) }
                })
                .collect();
            let made: Vec<Item> = futures::stream::iter(reads).buffered(AT_ONCE).collect().await;
            made
        }
        _ => return Err("This change cannot be proposed.".into()),
    })
}

fn renamed(tool: &Tool, kind: &'static str, all: &[(String, String)], there: &HashMap<String, Value>) -> Vec<Item> {
    all.iter()
        .map(|(id, to)| {
            let item = Item::new(tool, "Rename", noun_of(kind), id, id);
            let Some(row) = there.get(&id.to_ascii_lowercase()) else { return item.cannot(NOT_FOUND) };
            let was = row["name"].clone();
            let item = Item { name: plain(&was), ..item };
            // What the route would refuse is said on the card, by the route's own rules.
            let body = match crate::api::values_taken(kind, &json!({ "name": to })) {
                Ok(taken) => Value::Object(taken),
                Err(why) => return item.cannot(why),
            };
            if body["name"] == was {
                return item.cannot(SO_ALREADY);
            }
            let changes = vec![Change { what: "Name".into(), before: plain(&was), after: plain(&body["name"]) }];
            item.does(changes, Write { path: path_of(kind, id), body, seen: Seen::Listed { kind, key: "name", was }, back: vec![] })
        })
        .collect()
}

fn enabled(tool: &Tool, kind: &'static str, ids: &[String], on: bool, there: &HashMap<String, Value>) -> Vec<Item> {
    ids.iter()
        .map(|id| {
            let item = Item::new(tool, if on { "Enable" } else { "Disable" }, noun_of(kind), id, id);
            let Some(row) = there.get(&id.to_ascii_lowercase()) else { return item.cannot(NOT_FOUND) };
            let item = Item { name: plain(&row["name"]), ..item };
            let was = row["enabled"].clone();
            if was == on {
                return item.cannot(SO_ALREADY);
            }
            let word = |v: bool| if v { "Yes" } else { "No" }.to_string();
            let note = match kind {
                _ if on => None,
                "cameras" => Some("A disabled camera stops recording. It is not deleted."),
                "inputs" | "outputs" => Some("A disabled device is not deleted."),
                _ => Some("A disabled device stops recording. It is not deleted."),
            };
            let changes = vec![Change { what: "Enabled".into(), before: word(!on), after: word(on) }];
            Item { note, ..item }.does(changes, Write { path: path_of(kind, id), body: json!({ "enabled": on }), seen: Seen::Listed { kind, key: "enabled", was }, back: vec![] })
        })
        .collect()
}

fn described(tool: &Tool, id: &str, to: &str, read: Result<Value, String>) -> Item {
    let item = Item::new(tool, "Describe", "camera", id, id);
    let read = match read {
        Ok(read) => read,
        Err(why) => return item.cannot(why),
    };
    let item = Item { name: plain(&read["camera"]["name"]), ..item };
    let body = match crate::api::values_taken("cameras", &json!({ "description": to })) {
        Ok(taken) => Value::Object(taken),
        Err(why) => return item.cannot(why),
    };
    let was = read["camera"]["description"].clone();
    if plain(&body["description"]) == plain(&was) {
        return item.cannot(SO_ALREADY);
    }
    let changes = vec![Change { what: "Description".into(), before: plain(&was), after: plain(&body["description"]) }];
    item.does(changes, Write { path: path_of("cameras", id), body, seen: Seen::Camera { at: vec![("/camera/description".into(), was)] }, back: vec![] })
}

#[derive(Clone)]
struct Wanted {
    stream: Option<String>,
    codec: Option<String>,
    fps: Option<String>,
    resolution: Option<String>,
}

/// The stream that is meant, of those in use: the default for live when nothing is said.
fn chosen<'a>(used: &'a [Value], asked: Option<&str>) -> Option<&'a Value> {
    let recorded = |s: &&Value| s["recordTo"].as_str().is_some_and(|t| !t.is_empty());
    match asked.map(str::trim) {
        None | Some("") => used.iter().find(|s| s["liveDefault"] == true).or(used.first()),
        Some(word) if word.eq_ignore_ascii_case("live") => used.iter().find(|s| s["liveDefault"] == true),
        Some(word) if word.eq_ignore_ascii_case("recorded") => used.iter().filter(recorded).find(|s| s["defaultPlayback"] == true).or_else(|| used.iter().find(recorded)),
        Some(name) => used.iter().find(|s| s["name"].as_str().is_some_and(|n| n.eq_ignore_ascii_case(name))),
    }
}

/// Where the settings of a stream are, as `settingsOf` in `streams.js`: (part, place in it).
fn place_of(settings: &Value, reference: &str, alone: bool) -> Option<(usize, usize)> {
    settings.as_array()?.iter().enumerate().find_map(|(p, part)| {
        let list = part["stream"].as_array()?;
        let at = list.iter().position(|o| o["streamReferenceId"].as_str().is_some_and(|r| r.eq_ignore_ascii_case(reference))).or((alone && list.len() == 1).then_some(0))?;
        Some((p, at))
    })
}

/// The value the driver takes for what was asked, or why it takes none. [U] whether the options of the frame rate or
/// resolution follow a codec that is changed in the same write: they are checked against the codec as it is.
fn taken(def: &Value, now: &Value, asked: &str, word: &str) -> Result<Value, String> {
    let number = |text: &str| text.trim().replace(',', ".").parse::<f64>().ok().filter(|n| n.is_finite());
    let letters = |text: &str| text.chars().filter(char::is_ascii_alphanumeric).collect::<String>().to_ascii_lowercase();
    let same = |offered: &str| match (number(offered), number(asked)) {
        (Some(a), Some(b)) => a == b,
        _ => !letters(asked).is_empty() && letters(offered) == letters(asked),
    };
    let typed = |text: String| match (now.is_number(), number(&text)) {
        (true, Some(n)) if n.fract() == 0.0 => json!(n as i64),
        (true, Some(n)) => json!(n),
        _ => Value::String(text),
    };
    let named = |o: &Value| o["displayName"].as_str().filter(|n| !n.is_empty()).map_or_else(|| plain(&o["value"]), String::from);
    if let Some(options) = def["options"].as_array().filter(|o| !o.is_empty()) {
        return match options.iter().find(|o| same(&plain(&o["value"])) || same(&named(o))) {
            Some(o) => Ok(typed(plain(&o["value"]))),
            None => Err(format!("This camera offers for the {word}: {}.", options.iter().take(OFFERED_AT_MOST).map(named).collect::<Vec<_>>().join(", "))),
        };
    }
    let (low, high) = (number(&plain(&def["MinValue"])), number(&plain(&def["MaxValue"])));
    match (word, number(asked), low, high) {
        ("frame rate", Some(n), Some(low), Some(high)) if n < low || n > high => Err(format!("This camera offers {low} to {high} fps.")),
        ("frame rate", Some(n), _, _) if n > 0.0 => Ok(typed(n.to_string())),
        _ => Err(format!("The service cannot tell which values this camera takes for the {word}.")),
    }
}

/// A value as the page shows it: the name of the option it is, else itself.
fn shown(def: &Value, value: &Value) -> String {
    let text = plain(value);
    let named = def["options"].as_array().and_then(|o| o.iter().find(|o| plain(&o["value"]) == text)).and_then(|o| o["displayName"].as_str()).filter(|n| !n.is_empty());
    named.map(String::from).unwrap_or(text)
}

fn pointer_key(key: &str) -> String {
    key.replace('~', "~0").replace('/', "~1")
}

fn streamed(tool: &Tool, id: &str, wanted: &Wanted, read: Result<Value, String>) -> Item {
    let item = Item::new(tool, "Change the stream settings of", "camera", id, id);
    let read = match read {
        Ok(read) => read,
        Err(why) => return item.cannot(why),
    };
    let item = Item { name: plain(&read["camera"]["name"]), ..item };
    let used = read["streams"][0]["stream"].as_array().map(Vec::as_slice).unwrap_or_default();
    if used.is_empty() {
        return item.cannot("Milestone did not give the streams of this camera.");
    }
    let Some(stream) = chosen(used, wanted.stream.as_deref()) else { return item.cannot("It has no such stream in use.") };
    let stream_name = plain(&stream["name"]);
    let found = place_of(&read["settings"], stream["streamReferenceId"].as_str().unwrap_or(""), used.len() == 1);
    let Some((p, at)) = found else { return item.cannot("Milestone did not give the settings of this stream.") };
    let values = &read["settings"][p]["stream"][at];
    let defs = &read["definitions"]["settings"][p]["stream"];
    let defs = if defs[at].is_object() { &defs[at] } else { &defs[0] };
    let base = format!("/settings/{p}/stream/{at}");
    let (mut patch, mut changes, mut seen, mut back) = (Map::new(), vec![], vec![], vec![]);
    for (meaning, asked, word, title) in [("codec", wanted.codec.as_deref(), "codec", "Codec"), ("fps", wanted.fps.as_deref(), "frame rate", "Frame rate"), ("resolution", wanted.resolution.as_deref(), "resolution", "Resolution")] {
        let Some(asked) = asked else { continue };
        let Some((key, now)) = values.as_object().and_then(|o| o.iter().find(|(k, _)| crate::api::stream_setting(k) == Some(meaning))) else { return item.cannot(format!("It has no {word} setting.")) };
        let def = &defs[key.as_str()];
        if def["canSet"] == false {
            return item.cannot(format!("This camera does not let the {word} be set."));
        }
        let to = match taken(def, now, asked, word) {
            Ok(to) => to,
            Err(why) => return item.cannot(why),
        };
        if plain(&to) == plain(now) {
            continue;
        }
        let pointer = format!("{base}/{}", pointer_key(key));
        changes.push(Change { what: format!("{title} ({stream_name})"), before: shown(def, now), after: shown(def, &to) });
        seen.push((pointer.clone(), now.clone()));
        back.push((pointer, plain(&to)));
        patch.insert(key.clone(), to);
    }
    if changes.is_empty() {
        return item.cannot(SO_ALREADY);
    }
    // The entry must still be this stream's when it is written: the list is positional (6.3).
    if values["streamReferenceId"].is_string() {
        seen.push((format!("{base}/streamReferenceId"), values["streamReferenceId"].clone()));
    }
    let mut entries = vec![json!({}); at];
    entries.push(Value::Object(patch));
    item.does(changes, Write { path: format!("/api/cameras/{id}/settings"), body: json!({ "stream": entries }), seen: Seen::Camera { at: seen }, back })
}

// ---------- what is kept

struct Proposal {
    /// The SID of who asked: nobody else's.
    owner: String,
    user: String,
    /// The id of the assistant's entry that made it: who may no longer use that one may not apply.
    entry: String,
    items: Vec<Item>,
    until: Instant,
    /// `until` as the page is told it.
    until_said: String,
}

impl Proposal {
    fn can(&self) -> usize {
        self.items.iter().filter(|i| i.write.is_some()).count()
    }

    fn tools(&self) -> String {
        let mut all: Vec<&str> = self.items.iter().map(|i| i.tool).collect();
        all.sort_unstable();
        all.dedup();
        all.join(",")
    }
}

static OPEN: LazyLock<Mutex<HashMap<String, Proposal>>> = LazyLock::new(Default::default);

/// The kept proposals, the expired ones gone.
fn open() -> std::sync::MutexGuard<'static, HashMap<String, Proposal>> {
    let mut all = OPEN.lock().unwrap_or_else(|e| e.into_inner());
    let now = Instant::now();
    all.retain(|_, p| {
        let keep = p.until > now;
        if !keep {
            crate::info!("proposal expired {} items={} can={} tools={}", crate::log::kv("user", &p.user), p.items.len(), p.can(), crate::log::kv("tools", &p.tools()));
        }
        keep
    });
    all
}

/// Takes out the oldest of those `of` holds for, while there are `most` of them or more.
fn room(all: &mut HashMap<String, Proposal>, most: usize, of: impl Fn(&Proposal) -> bool) {
    while all.values().filter(|p| of(p)).count() >= most {
        let Some(oldest) = all.iter().filter(|(_, p)| of(p)).min_by_key(|(_, p)| p.until).map(|(id, _)| id.clone()) else { return };
        all.remove(&oldest);
    }
}

/// Title and button of a card, from the table's words.
fn title(items: &[Item]) -> String {
    let can: Vec<&Item> = items.iter().filter(|i| i.write.is_some()).collect();
    let of: Vec<&Item> = if can.is_empty() { items.iter().collect() } else { can };
    match of.first() {
        Some(first) if of.iter().all(|i| i.verb == first.verb && i.noun == first.noun) => format!("{} {}", first.verb, crate::models::counted(of.len(), first.noun)),
        _ => format!("Make {}", crate::models::counted(of.len(), "change")),
    }
}

/// Adds the items of one call to the proposal of the turn (`id`: set by the first). Answers the card as the page
/// shows it, and what the model is told.
pub fn add(owner: &str, user: &str, entry: &str, id: &mut Option<String>, items: Vec<Item>) -> (Value, Value) {
    let mut all = open();
    // Used or forgotten meanwhile: a new one.
    if id.as_ref().is_none_or(|id| !all.contains_key(id)) {
        room(&mut all, MINE_AT_MOST, |p| p.owner == owner);
        room(&mut all, ALL_AT_MOST, |_| true);
        let until_said = (chrono::Utc::now() + chrono::Duration::seconds(KEEP.as_secs() as i64)).to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
        let new = uuid::Uuid::new_v4().to_string();
        all.insert(new.clone(), Proposal { owner: owner.to_string(), user: user.to_string(), entry: entry.to_string(), items: vec![], until: Instant::now() + KEEP, until_said });
        *id = Some(new);
    }
    let key = id.clone().unwrap_or_default();
    let Some(proposal) = all.get_mut(&key) else { return (Value::Null, Value::Null) };
    let mut left_out = 0;
    let (mut replaced, mut kept) = (vec![], vec![]);
    for item in items {
        // Asked again for the same thing and setting: the later wish counts, and the model is told.
        let earlier: Vec<usize> = proposal.items.iter().enumerate().filter(|(_, old)| item.replaces(old)).map(|(at, _)| at).collect();
        for old in earlier.iter().filter_map(|at| proposal.items.get(*at)).filter(|old| old.write.is_some()) {
            let what: Vec<&str> = old.changes.iter().map(|c| c.what.as_str()).collect();
            replaced.push(format!("{}: {}", old.name, what.join(", ")));
        }
        if item.write.is_none() && proposal.items.iter().any(|old| old.write.is_some() && old.tool == item.tool && old.id.eq_ignore_ascii_case(&item.id)) {
            kept.push(item.name.clone());
        }
        match earlier.split_first() {
            Some((&first, others)) => {
                for &at in others.iter().rev() {
                    proposal.items.remove(at);
                }
                if let Some(old) = proposal.items.get_mut(first) {
                    *old = item;
                }
            }
            None if proposal.items.len() < ITEMS_AT_MOST => proposal.items.push(item),
            None => left_out += 1,
        }
    }
    let can = proposal.can();
    let cannot = proposal.items.len() - can;
    let card = json!({ "id": key, "title": title(&proposal.items), "items": proposal.items.iter().map(Item::view).collect::<Vec<_>>(), "can": can, "cannot": cannot, "until": proposal.until_said });
    let why: Vec<String> = proposal.items.iter().filter_map(|i| i.cannot.as_ref().map(|why| format!("{}: {why}", i.name))).take(TOLD_AT_MOST).collect();
    let mut told = json!({
        "card": format!("A card with {} is shown to the person. Nothing is changed until they press its button. Do not say it was done and do not describe the card.", crate::models::counted(can, "change")),
        "cannot": cannot,
    });
    if !why.is_empty() {
        told["why"] = json!(why);
    }
    if !replaced.is_empty() {
        replaced.truncate(TOLD_AT_MOST);
        told["replaced"] = json!({ "say": "These earlier values were replaced by the later ones and are no longer on the card.", "were": replaced });
    }
    if !kept.is_empty() {
        kept.truncate(TOLD_AT_MOST);
        told["stillOnTheCard"] = json!({ "say": "An earlier change of these is still on the card.", "of": kept });
    }
    if left_out > 0 {
        told["leftOut"] = json!(format!("{left_out} more did not fit: a card holds {ITEMS_AT_MOST}."));
    }
    crate::info!("proposal made {} items={} can={can} tools={}", crate::log::kv("user", user), proposal.items.len(), crate::log::kv("tools", &proposal.tools()));
    (card, told)
}

/// The assistant's entry a proposal of `owner` was made by; none where `take` would give none.
pub fn entry_of(id: &str, owner: &str) -> Option<String> {
    open().get(id).filter(|p| p.owner == owner).map(|p| p.entry.clone())
}

/// The items that can be done, once: the proposal is gone with this. None for another user's, a used or an expired one.
pub fn take(id: &str, owner: &str) -> Option<Vec<Item>> {
    let mut all = open();
    if all.get(id).is_none_or(|p| p.owner != owner) {
        return None;
    }
    all.remove(id).map(|p| p.items.into_iter().filter(|i| i.write.is_some()).collect())
}

/// At sign-out: what this user was offered is forgotten.
pub fn forget(owner: &str) {
    open().retain(|_, p| p.owner != owner);
}

/// The line of the log about an apply (part `assistant`): counts and tool names only.
pub fn applied(user: &str, done: usize, failed: usize, tools: &str) {
    crate::info!("proposal applied {} done={done} failed={failed} tools={}", crate::log::kv("user", user), crate::log::kv("tools", tools));
}

#[cfg(test)]
pub fn expire(id: &str) {
    if let Some(p) = OPEN.lock().unwrap_or_else(|e| e.into_inner()).get_mut(id) {
        p.until = Instant::now();
    }
}

// ---------- the apply of one item

pub enum Failed {
    /// The route refused: its Activity entry says so.
    Route(String),
    /// Nothing was sent, or what was sent was not kept: Activity is told by the caller.
    Ours(String),
}

/// One thing as it is now, read alone just before its write: what was read earlier would miss what somebody changed
/// while the items before it were sent.
async fn now(inside: &Inside, asker: &Asker, kind: &str, id: &str) -> Result<Value, String> {
    let cameras = kind == "cameras";
    let read = if cameras { camera(inside, asker, id).await? } else { send(inside, asker, "GET", &path_of(kind, id), None).await? };
    Ok(read.get(if cameras { "camera" } else { "device" }).cloned().unwrap_or_default())
}

/// Reads "before" again and, when it is as the card said, sends the kept request.
pub async fn send_one(inside: &Inside, asker: &Asker, item: &Item) -> Result<(), Failed> {
    let Some(write) = &item.write else { return Err(Failed::Ours(SO_ALREADY.into())) };
    match &write.seen {
        Seen::Listed { kind, key, was } => {
            if now(inside, asker, kind, &item.id).await.map_err(Failed::Ours)?[*key] != *was {
                return Err(Failed::Ours(MEANWHILE.into()));
            }
        }
        Seen::Camera { at } => {
            let read = camera(inside, asker, &item.id).await.map_err(Failed::Ours)?;
            if at.iter().any(|(pointer, was)| read.pointer(pointer).unwrap_or(&Value::Null) != was) {
                return Err(Failed::Ours(MEANWHILE.into()));
            }
        }
    }
    // Once: a write is never tried again blindly.
    // Turned away before the route (signed out, not for this user), no route wrote an entry: the caller does.
    send_or_turned_away(inside, asker, "PUT", &write.path, Some(&write.body)).await.map_err(|no| if no.turned_away { Failed::Ours(no.said) } else { Failed::Route(no.said) })?;
    if !write.back.is_empty() {
        let read = camera(inside, asker, &item.id).await.map_err(|_| Failed::Ours("It was sent, but could not be read back.".into()))?;
        if write.back.iter().any(|(pointer, to)| read.pointer(pointer).map(plain).as_deref() != Some(to.as_str())) {
            return Err(Failed::Ours("Milestone took it but did not keep it.".into()));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_card_that_disables_a_device_says_that_it_is_not_deleted() {
        let there = HashMap::from([("c1".to_string(), json!({ "name": "Gate", "enabled": true }))]);
        for (name, kind) in [("cameras_enable_set", "cameras"), ("devices_enable_set", "microphones"), ("devices_enable_set", "outputs")] {
            let items = enabled(crate::assistant::tool(name).unwrap(), kind, &["c1".to_string()], false, &there);
            assert!(items[0].view()["note"].as_str().is_some_and(|n| n.contains("not deleted")), "{kind}");
        }
    }

    #[test]
    fn a_value_is_taken_only_as_the_driver_offers_it() {
        let range = json!({ "valueType": "int", "MinValue": "1", "MaxValue": "30" });
        assert_eq!(taken(&range, &json!("10"), "24", "frame rate"), Ok(json!("24")));
        assert_eq!(taken(&range, &json!(10), "24", "frame rate"), Ok(json!(24)));
        assert_eq!(taken(&range, &json!("10"), "60", "frame rate"), Err("This camera offers 1 to 30 fps.".into()));
        let codecs = json!({ "options": [{ "value": "1", "displayName": "H.264" }, { "value": "2", "displayName": "H.265" }] });
        assert_eq!(taken(&codecs, &json!("1"), "h265", "codec"), Ok(json!("2")));
        assert!(taken(&codecs, &json!("1"), "MJPEG", "codec").is_err_and(|why| why.contains("H.264, H.265")));
        assert!(taken(&json!({}), &json!("x"), "1920x1080", "resolution").is_err());
        let rates = json!({ "options": [{ "value": "7.5" }, { "value": "75" }] });
        assert_eq!(taken(&rates, &json!("75"), "7,5", "frame rate"), Ok(json!("7.5")));
    }
}
