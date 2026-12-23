//! The assistant: a question in words becomes a plan of OpenXClient actions, which the page shows
//! and runs, after the user approved it, through the routes it has always used.
//!
//! The words are turned into a plan by a helper on the computer of the service (a llama.cpp
//! server, or anything else that speaks the OpenAI chat API), whose address an administrator sets.
//! The service only passes the question on and checks the answer against `ACTIONS`: a plan names
//! things by the words the user used, never by id, and changes nothing. The page finds the names
//! among what it shows this user already, and every step it runs is a route of its own, with the
//! user's own login, its checks and its Activity entry. So the assistant adds no right.
//!
//! A helper on a processor takes minutes for an answer, so a question is a job: asked, then read
//! until it is answered, or cancelled. The helper takes one at a time; the others wait their turn.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::{Extension, Json};
use serde::Deserialize;
use serde_json::{json, Map, Value};

use super::{bad, conflict, fail, kept, not_too_often, shown, App, Me, Who, R};

/// The setting that holds the helper's address: `{"address": "http://127.0.0.1:8080"}`.
pub const SETTING: &str = "assistant";
/// A question holds at most this many characters.
const TEXT_AT_MOST: usize = 2000;
/// Questions not yet answered, of all users together.
const OPEN_AT_MOST: usize = 8;
/// How long the helper has for one answer, once it is its turn.
const ANSWER_WITHIN: Duration = Duration::from_secs(300);
const CONNECT_WITHIN: Duration = Duration::from_secs(5);
/// How long an answer, or why there is none, is kept for its page to read.
const KEPT_FOR: Duration = Duration::from_secs(600);
/// The most of an answer that is read.
const ANSWER_BYTES_AT_MOST: usize = 1 << 20;
const ASKS_A_MINUTE: u32 = 10;
const STEPS_AT_MOST: usize = 20;
/// Things one step may name, and the characters of one name.
const NAMES_AT_MOST: usize = 64;
const NAME_AT_MOST: usize = 256;
/// The characters of what the helper says beside the steps.
const SAY_AT_MOST: usize = 500;

const NOT_SET_UP: &str = "No assistant is set up. An administrator sets its address under Settings.";
const STILL_OPEN: &str = "Your last question is still being answered. Cancel it first.";
const TOO_MANY: &str = "The assistant has too many questions to answer. Ask again in a few minutes.";
const NO_PLAN: &str = "The assistant answered with nothing OpenXClient can do.";

/// What a step names: one thing, a list of things, or a value in words (a number, a pattern, a choice)
/// that the page checks against what Milestone allows.
#[derive(Clone, Copy, PartialEq)]
enum Arg {
    One,
    Many,
    Text,
}
use Arg::{Many, One, Text};

/// An action: its name, what it names, and what it does in words.
type Action = (&'static str, &'static [(&'static str, Arg)], &'static str);

/// Every action a plan may hold. Those that only show something run without a question; the
/// others are approved by the user first (the page).
const ACTIONS: &[Action] = &[
    ("showCameras", &[("cameras", Many)], "show cameras in the Viewing mode"),
    ("showGroup", &[("group", One)], "show the cameras of a camera group"),
    ("showView", &[("view", One)], "show a view"),
    ("showAlarms", &[], "show the alarms"),
    ("openPage", &[("page", One)], "open a page of the Configuration, such as a camera, role, user or recording server"),
    ("enableCameras", &[("cameras", Many)], "switch cameras on"),
    ("disableCameras", &[("cameras", Many)], "switch cameras off"),
    ("renameCamera", &[("camera", One), ("to", One)], "give a camera a new name"),
    ("addToGroup", &[("cameras", Many), ("group", One)], "add cameras to a camera group"),
    ("removeFromGroup", &[("cameras", Many), ("group", One)], "take cameras out of a camera group"),
    ("addToRole", &[("users", Many), ("role", One)], "make users members of a role"),
    ("removeFromRole", &[("users", Many), ("role", One)], "take users out of a role"),
    ("enableUsers", &[("users", Many)], "let basic users sign in again"),
    ("disableUsers", &[("users", Many)], "stop basic users from signing in"),
    ("cameraReport", &[], "download the camera report: every camera with its state, recording server, hardware, address and stream"),
    ("setFrameRate", &[("cameras", Many), ("fps", Text)], "set the frame rate of the cameras' video streams, in frames a second"),
    ("renameCameras", &[("cameras", Many), ("pattern", Text)], "rename several cameras by a pattern, in which {name} is the old name and {n} counts from 1"),
    ("createRole", &[("role", One), ("rights", Text)], "make a new role with the rights live, archive, export or none"),
    ("checkHealth", &[("which", Text)], "answer how the system is: which is offline (cameras offline), problems (cameras with any problem), notRecording (online cameras not recording now), recordingOff (cameras whose recording is switched off), storage (storages nearly full or not available), servers (recording servers not connected), storageUse (the cameras whose recordings use the most space) or downtime (cameras that were down in the last week, with how long)"),
    ("scheduleReport", &[("report", Text), ("every", Text), ("time", Text), ("folder", Text)], "write a report on a schedule: report is users, cameraPermissions, cameraPermissionsAll, cameras, storage, recorders, disabled, counts, alarms, retention, security, models, naming, clocks or downtime; every is day, week on Monday (or another weekday) or month on day 1 (1 to 28); time is HH:MM; folder is a folder on a drive of this computer, or current"),
];

enum Stage {
    Waiting,
    Thinking,
    Answered(Value),
    Failed(String),
}

struct Job {
    user: String,
    asked: Instant,
    /// When it was answered or failed: it is forgotten `KEPT_FOR` after.
    ended: Option<Instant>,
    stage: Stage,
    task: Option<tokio::task::AbortHandle>,
}

/// The questions on their way and the answers waiting to be read, by id.
pub struct Asks {
    jobs: Mutex<HashMap<String, Job>>,
    /// The helper answers one question at a time.
    turn: tokio::sync::Semaphore,
    client: OnceLock<reqwest::Client>,
}

impl Default for Asks {
    fn default() -> Self {
        Asks { jobs: Mutex::new(HashMap::new()), turn: tokio::sync::Semaphore::new(1), client: OnceLock::new() }
    }
}

impl Asks {
    /// One client for every question: the helper is on this computer, so no proxy; no redirect.
    fn client(&self) -> &reqwest::Client {
        self.client.get_or_init(|| {
            reqwest::Client::builder()
                .no_proxy()
                .redirect(reqwest::redirect::Policy::none())
                .connect_timeout(CONNECT_WITHIN)
                .timeout(ANSWER_WITHIN)
                .build()
                .unwrap_or_default()
        })
    }

    /// Forgets the answers nobody read in time.
    fn tidy(jobs: &mut HashMap<String, Job>, now: Instant) {
        jobs.retain(|_, j| j.ended.is_none_or(|at| now.duration_since(at) < KEPT_FOR));
    }

    fn end(&self, id: &str, stage: Stage) {
        if let Some(job) = self.jobs.lock().unwrap().get_mut(id) {
            job.stage = stage;
            job.ended = Some(Instant::now());
            job.task = None;
        }
    }
}

/// The helper's address as it is kept: `http(s)://` this computer and a port, nothing after it.
/// Empty is none. Only this computer: the question goes in plain words to whatever answers there.
pub fn helper_address(text: &str) -> Result<Option<String>, &'static str> {
    const WRONG: &str = "The address of the assistant is http:// or https:// with localhost, 127.0.0.1 or [::1] and a port, such as http://127.0.0.1:8080.";
    let text = text.trim().trim_end_matches('/');
    if text.is_empty() {
        return Ok(None);
    }
    let url = reqwest::Url::parse(text).map_err(|_| WRONG)?;
    let here = matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"));
    let plain = url.username().is_empty() && url.password().is_none() && url.query().is_none() && url.fragment().is_none() && matches!(url.path(), "" | "/");
    if !matches!(url.scheme(), "http" | "https") || !here || !plain || url.port().is_none() {
        return Err(WRONG);
    }
    Ok(Some(format!("{}://{}:{}", url.scheme(), url.host_str().unwrap_or_default(), url.port().unwrap_or_default())))
}

/// The address an administrator set, or none.
pub fn address(app: &super::AppState) -> Option<String> {
    let kept = app.store.setting(SETTING)?;
    let value: Value = serde_json::from_str(&kept).ok()?;
    helper_address(value["address"].as_str()?).ok().flatten()
}

/// `GET /api/settings/assistant` (administrators).
pub async fn settings(State(app): State<App>) -> R {
    Ok(Json(json!({ "address": address(&app).unwrap_or_default() })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    address: String,
}

/// `PUT /api/settings/assistant` (administrators): the helper's address, empty for none.
pub async fn put_settings(State(app): State<App>, Extension(Who(who)): Extension<Who>, Json(asked): Json<Settings>) -> R {
    let new = helper_address(&asked.address).map_err(bad)?.unwrap_or_default();
    let old = address(&app).unwrap_or_default();
    if new != old {
        kept(app.store.try_set_setting(SETTING, &json!({ "address": new }).to_string()))?;
        app.store.audit(&who, "Assistant settings changed", &format!("address: {} -> {}", shown(&json!(old)), shown(&json!(new))), true);
    }
    Ok(Json(json!({ "address": new })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Question {
    text: String,
}

/// `POST /api/assistant`: a question, answered later (`answer`). One open question per user.
pub async fn ask(State(app): State<App>, Extension(me): Extension<Me>, Json(asked): Json<Question>) -> R {
    let base = address(&app).ok_or_else(|| conflict(NOT_SET_UP))?;
    let text = asked.text.trim().to_string();
    if text.is_empty() || text.chars().count() > TEXT_AT_MOST {
        return Err(bad(format!("A question has 1 to {TEXT_AT_MOST} characters.")));
    }
    not_too_often(&me.user, "assistant", ASKS_A_MINUTE)?;
    let id = crate::log::new_id();
    let waiting = {
        let mut jobs = app.assistant.jobs.lock().unwrap();
        Asks::tidy(&mut jobs, Instant::now());
        if jobs.values().any(|j| j.ended.is_none() && j.user == me.user) {
            return Err(conflict(STILL_OPEN));
        }
        let open = jobs.values().filter(|j| j.ended.is_none()).count();
        if open >= OPEN_AT_MOST {
            return Err(fail(StatusCode::TOO_MANY_REQUESTS, TOO_MANY));
        }
        jobs.insert(id.clone(), Job { user: me.user.clone(), asked: Instant::now(), ended: None, stage: Stage::Waiting, task: None });
        open
    };
    crate::info!("assistant asked id={id} chars={} waiting={waiting}", text.chars().count());
    let (job, task_app) = (id.clone(), app.clone());
    let task = crate::log::spawn(async move { answer_in_turn(task_app, job, base, text).await });
    if let Some(j) = app.assistant.jobs.lock().unwrap().get_mut(&id) {
        j.task = Some(task.abort_handle());
    }
    Ok(Json(json!({ "id": id })))
}

/// Waits for the helper, asks it and keeps what comes of it.
async fn answer_in_turn(app: App, id: String, base: String, text: String) {
    let Ok(_turn) = app.assistant.turn.acquire().await else { return };
    match app.assistant.jobs.lock().unwrap().get_mut(&id) {
        Some(job) => job.stage = Stage::Thinking,
        None => return,
    }
    let began = Instant::now();
    let stage = match ask_helper(app.assistant.client(), &base, &text).await {
        Ok(plan) => {
            crate::info!("assistant answered id={id} steps={} ms={}", plan["steps"].as_array().map_or(0, Vec::len), began.elapsed().as_millis());
            Stage::Answered(plan)
        }
        Err((said, why)) => {
            crate::warn!("assistant did not answer id={id} ms={} {}", began.elapsed().as_millis(), crate::log::kv("said", &why));
            Stage::Failed(said)
        }
    };
    app.assistant.end(&id, stage);
}

/// The plan of the helper at `base` for `text`, checked; or the sentence for the user and the one for the log.
async fn ask_helper(client: &reqwest::Client, base: &str, text: &str) -> Result<Value, (String, String)> {
    let body = json!({
        "model": "openxclient",
        "temperature": 0,
        "max_tokens": 1024,
        "messages": [{ "role": "system", "content": instructions() }, { "role": "user", "content": text }],
        "response_format": { "type": "json_schema", "json_schema": { "name": "plan", "strict": true, "schema": schema() } },
    });
    let sent = client.post(format!("{base}/v1/chat/completions")).json(&body).send().await.map_err(|e| {
        let said = if e.is_timeout() { "The assistant did not answer within five minutes.".to_string() } else { format!("The assistant at {base} could not be reached. Is it running?") };
        (said, crate::log::without_os_error(&e.to_string()).to_string())
    })?;
    let status = sent.status();
    let answer = read_at_most(sent).await.map_err(|why| ("The assistant's answer did not arrive whole.".to_string(), why))?;
    if !status.is_success() {
        return Err((format!("The assistant answered with an error (HTTP {}).", status.as_u16()), format!("status {}", status.as_u16())));
    }
    let content = serde_json::from_slice::<Value>(&answer).ok().and_then(|v| v["choices"][0]["message"]["content"].as_str().map(str::to_string)).unwrap_or_default();
    let plan = serde_json::from_str::<Value>(without_thoughts(&content)).map_err(|_| (NO_PLAN.to_string(), "the answer is no JSON".to_string()))?;
    checked(&plan).map_err(|why| (NO_PLAN.to_string(), why))
}

/// The body of an answer, up to `ANSWER_BYTES_AT_MOST`.
async fn read_at_most(mut answer: reqwest::Response) -> Result<Vec<u8>, String> {
    let mut all = vec![];
    while let Some(piece) = answer.chunk().await.map_err(|e| e.to_string())? {
        if all.len() + piece.len() > ANSWER_BYTES_AT_MOST {
            return Err(format!("the answer is longer than {ANSWER_BYTES_AT_MOST} bytes"));
        }
        all.extend_from_slice(&piece);
    }
    Ok(all)
}

/// The JSON of an answer, without what a model thinks first (`<think>…</think>`) or a code fence around it.
fn without_thoughts(content: &str) -> &str {
    let content = content.rsplit_once("</think>").map_or(content, |(_, after)| after).trim();
    let content = content.strip_prefix("```json").or_else(|| content.strip_prefix("```")).unwrap_or(content);
    content.strip_suffix("```").unwrap_or(content).trim()
}

/// A plan as the page gets it: `{say, steps: [{action, <what it names>}]}`, every key known, every
/// name a short line of text. Anything else is no plan.
fn checked(plan: &Value) -> Result<Value, String> {
    let plan = plan.as_object().ok_or("the plan is no object")?;
    if let Some(key) = plan.keys().find(|k| !matches!(k.as_str(), "say" | "steps")) {
        return Err(format!("the plan has the key {key}"));
    }
    let say = match plan.get("say") {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(s)) => s.trim().chars().filter(|c| !c.is_control()).take(SAY_AT_MOST).collect(),
        Some(_) => return Err("say is no text".into()),
    };
    let steps = match plan.get("steps") {
        None | Some(Value::Null) => &vec![],
        Some(Value::Array(a)) => a,
        Some(_) => return Err("steps is no list".into()),
    };
    if steps.len() > STEPS_AT_MOST {
        return Err(format!("the plan has more than {STEPS_AT_MOST} steps"));
    }
    if steps.is_empty() && say.is_empty() {
        return Err("the plan is empty".into());
    }
    let steps = steps.iter().map(checked_step).collect::<Result<Vec<_>, _>>()?;
    Ok(json!({ "say": say, "steps": steps }))
}

fn checked_step(step: &Value) -> Result<Value, String> {
    let step = step.as_object().ok_or("a step is no object")?;
    let action = step.get("action").and_then(Value::as_str).unwrap_or_default();
    let (_, args, _) = ACTIONS.iter().find(|(name, ..)| *name == action).ok_or_else(|| format!("unknown action {action:?}"))?;
    if let Some(key) = step.keys().find(|k| *k != "action" && !args.iter().any(|(a, _)| a == k)) {
        return Err(format!("{action} does not take {key}"));
    }
    let mut out = Map::new();
    out.insert("action".into(), json!(action));
    for (key, kind) in *args {
        let value = step.get(*key).ok_or_else(|| format!("{action} lacks {key}"))?;
        let value = match (kind, value) {
            (One | Text, Value::String(s)) => json!(a_name(s).ok_or_else(|| format!("{action}: {key} is no name"))?),
            (Many, Value::Array(list)) if !list.is_empty() && list.len() <= NAMES_AT_MOST => {
                json!(list.iter().map(|v| v.as_str().and_then(a_name).ok_or_else(|| format!("{action}: {key} holds no name"))).collect::<Result<Vec<_>, _>>()?)
            }
            _ => return Err(format!("{action}: {key} has the wrong form")),
        };
        out.insert((*key).into(), value);
    }
    Ok(Value::Object(out))
}

/// A name of a step: one line, not empty, at most `NAME_AT_MOST` characters.
fn a_name(text: &str) -> Option<String> {
    let text = text.trim();
    (!text.is_empty() && text.chars().count() <= NAME_AT_MOST && !text.chars().any(char::is_control)).then(|| text.to_string())
}

/// What the helper is told before the question.
fn instructions() -> String {
    let actions: Vec<String> = ACTIONS.iter().map(|(name, args, words)| {
        let args: Vec<String> = args.iter().map(|(a, kind)| match kind { Many => format!("{a}: [names]"), One => format!("{a}: name"), Text => format!("{a}: value") }).collect();
        format!("- {name} {{{}}}: {words}", args.join(", "))
    }).collect();
    format!(
        "You turn a request about a Milestone XProtect video system into a plan of OpenXClient actions.\n\
         Answer with JSON only: {{\"say\": \"one short sentence\", \"steps\": [{{\"action\": \"…\", …}}]}}.\n\
         Use only these actions:\n{}\n\
         Name cameras, groups, views, pages, users and roles exactly as the request names them; never invent ids.\n\
         \"All cameras\" names every camera and \"All non-administrators\" every user who is in no administrator role.\n\
         When the request asks for something these actions cannot do, answer with no steps and say in one sentence what cannot be done here.",
        actions.join("\n")
    )
}

/// The form of a plan as JSON Schema, which a llama.cpp server turns into a grammar the model keeps to.
fn schema() -> Value {
    let name = json!({ "type": "string", "minLength": 1, "maxLength": NAME_AT_MOST });
    let steps: Vec<Value> = ACTIONS.iter().map(|(action, args, _)| {
        let mut properties = Map::new();
        properties.insert("action".into(), json!({ "const": action }));
        for (key, kind) in *args {
            properties.insert((*key).into(), if *kind == Many { json!({ "type": "array", "items": name, "minItems": 1, "maxItems": NAMES_AT_MOST }) } else { name.clone() });
        }
        let required: Vec<&str> = std::iter::once("action").chain(args.iter().map(|(k, _)| *k)).collect();
        json!({ "type": "object", "additionalProperties": false, "required": required, "properties": properties })
    }).collect();
    json!({
        "type": "object",
        "additionalProperties": false,
        "required": ["say", "steps"],
        "properties": {
            "say": { "type": "string", "maxLength": SAY_AT_MOST },
            "steps": { "type": "array", "maxItems": STEPS_AT_MOST, "items": { "anyOf": steps } },
        },
    })
}

/// `GET /api/assistant/{id}`: where the question is: `waiting` (with `ahead`, the questions
/// before it), `thinking`, `answered` with the plan, or `failed` with why.
pub async fn answer(State(app): State<App>, Extension(me): Extension<Me>, Path(id): Path<String>) -> R {
    let mut jobs = app.assistant.jobs.lock().unwrap();
    Asks::tidy(&mut jobs, Instant::now());
    let job = jobs.get(&id).filter(|j| j.user == me.user).ok_or_else(|| fail(StatusCode::NOT_FOUND, "This question is no longer kept. Ask again."))?;
    Ok(Json(match &job.stage {
        Stage::Waiting => json!({ "state": "waiting", "ahead": jobs.values().filter(|j| j.ended.is_none() && j.asked < job.asked).count() }),
        Stage::Thinking => json!({ "state": "thinking", "seconds": job.asked.elapsed().as_secs() }),
        Stage::Answered(plan) => json!({ "state": "answered", "plan": plan }),
        Stage::Failed(said) => json!({ "state": "failed", "error": said }),
    }))
}

/// `DELETE /api/assistant/{id}`: the question is cancelled, or its answer forgotten.
pub async fn cancel(State(app): State<App>, Extension(me): Extension<Me>, Path(id): Path<String>) -> R {
    let job = {
        let mut jobs = app.assistant.jobs.lock().unwrap();
        match jobs.get(&id) {
            Some(j) if j.user == me.user => jobs.remove(&id),
            _ => None,
        }
    };
    if let Some(task) = job.and_then(|j| j.task) {
        task.abort();
        crate::info!("assistant cancelled id={id}");
    }
    super::done()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_address_of_this_computer_with_a_port_is_taken_for_the_helper() {
        assert_eq!(helper_address(""), Ok(None));
        assert_eq!(helper_address(" http://127.0.0.1:8080/ "), Ok(Some("http://127.0.0.1:8080".into())));
        assert_eq!(helper_address("https://localhost:8443"), Ok(Some("https://localhost:8443".into())));
        assert_eq!(helper_address("http://[::1]:8080"), Ok(Some("http://[::1]:8080".into())));
        for wrong in ["http://192.0.2.1:8080", "http://vms.example:8080", "http://127.0.0.1", "ftp://127.0.0.1:21", "http://a:b@127.0.0.1:8080", "http://127.0.0.1:8080/v1", "http://127.0.0.1:8080/?x=1", "http://localhost.vms.example:80", "127.0.0.1:8080"] {
            assert!(helper_address(wrong).is_err(), "{wrong}");
        }
    }

    #[test]
    fn a_plan_keeps_only_known_actions_with_what_they_name() {
        let plan = json!({ "say": "Two steps.", "steps": [
            { "action": "disableCameras", "cameras": [" Gate ", "Yard"] },
            { "action": "addToRole", "users": ["anna"], "role": "Operators" },
            { "action": "showAlarms" },
        ] });
        assert_eq!(checked(&plan).unwrap(), json!({ "say": "Two steps.", "steps": [
            { "action": "disableCameras", "cameras": ["Gate", "Yard"] },
            { "action": "addToRole", "users": ["anna"], "role": "Operators" },
            { "action": "showAlarms" },
        ] }));
        assert_eq!(checked(&json!({ "say": "That cannot be done here.", "steps": [] })).unwrap()["steps"], json!([]));
        for wrong in [
            json!({ "steps": [{ "action": "deleteHardware", "hardware": "Gate" }] }),
            json!({ "steps": [{ "action": "renameCamera", "camera": "Gate" }] }),
            json!({ "steps": [{ "action": "renameCamera", "camera": "Gate", "to": "Yard", "id": "x" }] }),
            json!({ "steps": [{ "action": "enableCameras", "cameras": [] }] }),
            json!({ "steps": [{ "action": "enableCameras", "cameras": "Gate" }] }),
            json!({ "steps": [{ "action": "showGroup", "group": "a\nb" }] }),
            json!({ "steps": [], "say": "" }),
            json!({ "steps": [], "run": "x" }),
            json!([]),
        ] {
            assert!(checked(&wrong).is_err(), "{wrong}");
        }
        let many = json!({ "steps": vec![json!({ "action": "showAlarms" }); STEPS_AT_MOST + 1] });
        assert!(checked(&many).is_err());
    }

    #[test]
    fn what_a_model_thinks_first_and_a_code_fence_are_left_out() {
        assert_eq!(without_thoughts("<think>\nhm\n</think>\n{\"steps\":[]}"), "{\"steps\":[]}");
        assert_eq!(without_thoughts("```json\n{\"a\":1}\n```"), "{\"a\":1}");
        assert_eq!(without_thoughts(" {\"a\":1} "), "{\"a\":1}");
    }

    #[test]
    fn the_schema_names_every_action_and_the_instructions_list_them() {
        let schema = schema();
        let named: Vec<&str> = schema["properties"]["steps"]["items"]["anyOf"].as_array().unwrap().iter().map(|s| s["properties"]["action"]["const"].as_str().unwrap()).collect();
        assert_eq!(named, ACTIONS.iter().map(|(a, ..)| *a).collect::<Vec<_>>());
        let told = instructions();
        assert!(ACTIONS.iter().all(|(a, ..)| told.contains(a)));
    }

    #[tokio::test]
    async fn the_helper_is_asked_once_and_its_plan_is_checked() {
        use crate::recorders::tests::stand_in;
        let asked = std::sync::Arc::new(Mutex::new(vec![]));
        let seen = asked.clone();
        let base = stand_in(move |head, body| {
            seen.lock().unwrap().push((head.lines().next().unwrap_or("").to_string(), body.to_string()));
            let content = json!({ "say": "Switching Gate off.", "steps": [{ "action": "disableCameras", "cameras": ["Gate"] }] }).to_string();
            (200, json!({ "choices": [{ "message": { "role": "assistant", "content": content } }] }).to_string())
        });
        let plan = ask_helper(&reqwest::Client::new(), &base, "switch Gate off").await.unwrap();
        assert_eq!(plan["steps"][0], json!({ "action": "disableCameras", "cameras": ["Gate"] }));
        let asked = asked.lock().unwrap();
        assert_eq!(asked.len(), 1);
        assert!(asked[0].0.starts_with("POST /v1/chat/completions"));
        let body: Value = serde_json::from_str(&asked[0].1).unwrap();
        assert_eq!(body["messages"][1]["content"], "switch Gate off");
        assert_eq!(body["temperature"], 0);
    }

    #[tokio::test]
    async fn an_answer_that_is_no_plan_is_said_as_such() {
        use crate::recorders::tests::stand_in;
        let base = stand_in(|_, _| (200, json!({ "choices": [{ "message": { "content": "{\"steps\":[{\"action\":\"deleteRole\",\"role\":\"x\"}]}" } }] }).to_string()));
        let (said, why) = ask_helper(&reqwest::Client::new(), &base, "delete role x").await.unwrap_err();
        assert_eq!(said, NO_PLAN);
        assert!(why.contains("deleteRole"));
        let base = stand_in(|_, _| (500, "busy".to_string()));
        let (said, _) = ask_helper(&reqwest::Client::new(), &base, "x").await.unwrap_err();
        assert!(said.contains("HTTP 500"));
    }
}
