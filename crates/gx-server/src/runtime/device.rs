//! The `device` tool group: the calendar, reminders, location, contacts, Apple Music and
//! health data on the iPhone or iPad of the person an agent works for, reached through
//! the Genesis X app on it (`devices`).
//!
//! Only sessions that person started themselves reach their phone: chats, tasks, API
//! calls and their own schedules, and subagents of those. Sessions that other people
//! or outside services write to (chat rooms, Slack and other channels, webhooks,
//! messages between agents) do not, so nobody else can ask an agent for someone's
//! contacts. On the phone each service is off until the person turns it on.
use super::re;
use crate::{audit, state::AppState};
use gx_llm::ToolSpec;
use gx_proto::vm::VmOutput;
use serde_json::{json, Value};
use std::time::Duration;
use uuid::Uuid;

/// Tool name → the service the app knows it by.
pub const TOOLS: &[(&str, &str)] = &[
    ("calendar", "calendar"),
    ("reminders", "reminders"),
    ("location", "location"),
    ("contacts", "contacts"),
    ("apple_music", "music"),
    ("health", "health"),
];

pub fn service(tool: &str) -> Option<&'static str> {
    TOOLS.iter().find(|(t, _)| *t == tool).map(|(_, s)| *s)
}

/// Session kinds whose person may lend the agent their phone.
const OWN_KINDS: &[&str] = &["chat", "task", "api", "schedule"];

/// Whose phone the session's tools reach: the person who started the session, when it
/// is one of their own (or a subagent's under one).
pub async fn owner(st: &AppState, session: Uuid) -> Result<Option<(Uuid, String)>, super::RunError> {
    let row: Option<(Option<Uuid>, Option<String>)> = sqlx::query_as(
        "WITH RECURSIVE up AS (
             SELECT id, kind, created_by, parent_session_id, 0 AS depth FROM sessions WHERE id = $1
             UNION ALL
             SELECT s.id, s.kind, s.created_by, s.parent_session_id, up.depth + 1
             FROM sessions s JOIN up ON s.id = up.parent_session_id
             WHERE up.kind = 'delegate' AND up.depth < 20
         )
         SELECT up.created_by, u.name FROM up LEFT JOIN users u ON u.id = up.created_by
         WHERE up.kind = ANY($2)
         ORDER BY up.depth DESC LIMIT 1",
    )
    .bind(session)
    .bind(OWN_KINDS)
    .fetch_optional(&st.db)
    .await
    .map_err(re)?;
    Ok(row.and_then(|(id, name)| Some((id?, name.unwrap_or_default()))))
}

fn spec(name: &str, description: &str, actions: &[&str], props: Value) -> ToolSpec {
    let mut p = props;
    p["action"] = json!({ "type": "string", "enum": actions });
    ToolSpec {
        name: name.into(),
        description: description.into(),
        input_schema: json!({ "type": "object", "properties": p, "required": ["action"], "additionalProperties": false }),
    }
}

const WHEN: &str = "ISO 8601 date-time, e.g. 2026-03-01T09:30:00+09:00 (without an offset it is the phone's time zone), or a date YYYY-MM-DD";

pub fn specs() -> Vec<ToolSpec> {
    let s = |d: &str| json!({ "type": "string", "description": d });
    let opt_s = |d: &str| json!({ "type": ["string", "null"], "description": d });
    let int = |d: &str| json!({ "type": "integer", "description": d });
    let labelled = json!({ "type": "array", "items": { "type": "object", "properties": { "label": {"type":"string","description":"home, work, mobile, iPhone, main, other or your own"}, "value": {"type":"string"} }, "required": ["value"] } });
    vec![
        spec(
            "calendar",
            "The person's calendars on their iPhone (iCloud, Google, Exchange and others the phone syncs). list_events defaults to today and the next 7 days. Event ids come from list_events; with a repeating event, span says whether a change or delete is for this one only (default) or for this and later ones. Results give times in the phone's time zone.",
            &["list_calendars", "list_events", "create_event", "update_event", "delete_event"],
            json!({
                "id": s("Event id (update_event, delete_event)"),
                "start": s(&format!("Start: {WHEN}. For list_events, the start of the range")),
                "end": s(&format!("End: {WHEN}. For list_events, the end of the range; for create_event, default one hour after start")),
                "calendar_id": s("Calendar to list or to put the event in (from list_calendars); default all calendars, or the default calendar for a new event"),
                "query": s("list_events: only events whose title, location or notes contain this"),
                "title": s("Event title"),
                "all_day": { "type": "boolean" },
                "location": s("Where, as text"),
                "notes": s("Notes"),
                "url": s("A link for the event"),
                "alerts": { "type": "array", "items": { "type": "integer" }, "description": "Alerts, in minutes before the start (0 = at the start); replaces the event's alerts" },
                "span": { "type": "string", "enum": ["this", "future"], "description": "Repeating events: this occurrence (default) or this and later ones" },
                "limit": int("list_events: at most this many (default 100)"),
            }),
        ),
        spec(
            "reminders",
            "The person's reminders (the Reminders app) on their iPhone. list_reminders shows incomplete ones by default. To tick a reminder off, update_reminder with completed=true. Priority is high, medium, low or none.",
            &["list_lists", "list_reminders", "create_reminder", "update_reminder", "delete_reminder"],
            json!({
                "id": s("Reminder id (update_reminder, delete_reminder)"),
                "list_id": s("List to show or put the reminder in (from list_lists); default all lists, or the default list for a new reminder"),
                "status": { "type": "string", "enum": ["incomplete", "completed", "all"], "description": "list_reminders: which ones (default incomplete)" },
                "due_before": s(&format!("list_reminders: only reminders due before this: {WHEN}")),
                "title": s("Reminder title"),
                "notes": opt_s("Notes; null clears them"),
                "due": opt_s(&format!("When it is due: {WHEN}. A date alone has no time of day. null clears it")),
                "priority": { "type": "string", "enum": ["high", "medium", "low", "none"] },
                "completed": { "type": "boolean" },
                "url": s("A link for the reminder"),
                "limit": int("list_reminders: at most this many (default 100)"),
            }),
        ),
        spec(
            "location",
            "Where the person's iPhone is now (current: coordinates, accuracy and the street address), and turning addresses into coordinates (geocode) or coordinates into an address (reverse_geocode).",
            &["current", "geocode", "reverse_geocode"],
            json!({
                "address": s("geocode: an address or place name"),
                "latitude": { "type": "number" },
                "longitude": { "type": "number" },
            }),
        ),
        spec(
            "contacts",
            "The person's contacts on their iPhone. search matches names (and phone numbers or email addresses when the query is one); get gives one contact in full. In create and update, phones and emails replace the contact's list when given; birthday is YYYY-MM-DD (or --MM-DD without a year).",
            &["search", "get", "create", "update", "delete"],
            json!({
                "query": s("search: a name, phone number or email address"),
                "id": s("Contact id (get, update, delete)"),
                "given_name": s("First name"),
                "family_name": s("Last name"),
                "nickname": s("Nickname"),
                "organization": s("Company"),
                "job_title": s("Job title"),
                "phones": labelled.clone(),
                "emails": labelled,
                "birthday": s("YYYY-MM-DD or --MM-DD"),
                "limit": int("search: at most this many (default 25)"),
            }),
        ),
        spec(
            "apple_music",
            "Apple Music on the person's iPhone: search the catalog, browse their library and recently played, see what is playing and control the Music app (play, pause, next, previous), add to their library and make or add to playlists. play with an id plays that song, album, playlist or station (catalog ids from search, library ids from library); play without one resumes. Playing from the catalog needs an Apple Music subscription.",
            &["search", "library", "recently_played", "now_playing", "play", "pause", "next", "previous", "add_to_library", "create_playlist", "add_to_playlist"],
            json!({
                "query": s("search: what to look for; library: only items whose title contains this"),
                "types": { "type": "array", "items": { "type": "string", "enum": ["songs", "albums", "artists", "playlists", "stations"] }, "description": "search: what kinds (default songs, albums, artists, playlists)" },
                "kind": { "type": "string", "enum": ["song", "album", "playlist", "artist", "station"], "description": "What the id is (play, add_to_library, add_to_playlist); library: songs by default, or album, playlist, artist" },
                "id": s("A catalog or library id"),
                "library": { "type": "boolean", "description": "The id is from the person's library (library results), not the catalog" },
                "shuffle": { "type": "boolean" },
                "name": s("create_playlist: the playlist's name"),
                "description": s("create_playlist: a description"),
                "song_ids": { "type": "array", "items": { "type": "string" }, "description": "create_playlist: catalog song ids to put in it" },
                "playlist_id": s("add_to_playlist: a library playlist id"),
                "limit": int("At most this many per kind (default 10 for search, 25 otherwise)"),
            }),
        ),
        spec(
            "health",
            "The person's Apple Health data on their iPhone (from the phone, an Apple Watch and apps that write to Health). summary gives one day at a glance. query reads one type: with interval (hour, day, week, month) you get totals or averages per period; with interval none, the samples themselves. log writes a value the person tells you (weight, water, a meal's energy …). Types: steps, distance, active_energy, basal_energy, flights, exercise_minutes, stand_minutes, heart_rate, resting_heart_rate, walking_heart_rate, hrv, respiratory_rate, oxygen_saturation, vo2_max, body_mass, body_fat, bmi, height, lean_body_mass, body_temperature, blood_glucose, blood_pressure, water, caffeine, dietary_energy, protein, carbohydrates, fat, mindful_minutes, sleep, workouts. Values use metric units, named in each result. Health never says whether a type is shared: no data can also mean the person did not allow it.",
            &["summary", "query", "log"],
            json!({
                "date": s("summary: the day, YYYY-MM-DD (default today)"),
                "type": s("query, log: a type from the list"),
                "start": s(&format!("query: from ({WHEN}; default 7 days ago); log: when it happened (default now)")),
                "end": s(&format!("query: until ({WHEN}; default now); log: when it ended, for mindful_minutes")),
                "interval": { "type": "string", "enum": ["hour", "day", "week", "month", "none"], "description": "query: per period, or none for the samples (default day; sleep and workouts always list)" },
                "value": { "type": "number", "description": "log: the value, in the unit query shows (kg, %, cm, mL, mg, kcal, g, mg/dL, minutes)" },
                "limit": int("query with interval none: at most this many samples (default 100)"),
            }),
        ),
    ]
}

pub fn prompt(owner: &str) -> String {
    format!(
        "The calendar, reminders, location, contacts, apple_music and health tools act on the iPhone of {owner}, the person you work for here, through the Genesis X app on it. They work while the app is open there or was in the last moments; if the phone is not connected, ask them to open Genesis X. Each kind of data is off until they turn it on in the app (Account › Agent access). This is their private data: use it for what they ask, and do not send it anywhere they did not ask you to.\n"
    )
}

/// How long a call may take on the phone: finding the location can take a while.
const TIMEOUT: Duration = Duration::from_secs(60);
/// The most text one result gives the model.
const MAX_TEXT: usize = 60_000;

pub async fn run(
    st: &AppState,
    agent: &super::tools::AgentRow,
    owner: Option<&(Uuid, String)>,
    tool: &str,
    args: &Value,
) -> Result<VmOutput, String> {
    let service = service(tool).ok_or_else(|| format!("unknown device tool {tool}"))?;
    let Some((user, who)) = owner else {
        return Err("This session was not started by a person in a chat, task or schedule of their own, so it cannot use anyone's iPhone.".into());
    };
    let action = args["action"].as_str().filter(|a| !a.is_empty()).ok_or("action is required")?;
    let mut rest = args.clone();
    if let Some(o) = rest.as_object_mut() {
        o.remove("action");
    }
    let label = service_label(service);
    let (device, result) = match st.devices.call(*user, agent.org_id, service, action, rest, TIMEOUT).await {
        Ok(r) => r,
        Err(crate::devices::CallError::Offline) => {
            return Err(format!("{who}'s iPhone is not connected. Ask them to open the Genesis X app (signed in to this organization), with {label} turned on under Account › Agent access, then try again."))
        }
        Err(crate::devices::CallError::Off(name)) => {
            return Err(format!("{name} is connected, but {who} has not turned on {label} for agents. Ask them to turn it on in the Genesis X app under Account › Agent access."))
        }
        Err(crate::devices::CallError::Timeout) => {
            return Err(format!("{who}'s iPhone did not answer within {} seconds.", TIMEOUT.as_secs()))
        }
        Err(crate::devices::CallError::Remote(e)) => return Err(e),
    };
    audit::record(
        &st.db,
        Some(agent.org_id),
        audit::By::Agent { id: agent.id, name: &agent.name },
        "device.use",
        &format!("{tool} {action} · {device}"),
    )
    .await;
    let mut text = match &result {
        Value::String(s) => s.clone(),
        v => serde_json::to_string_pretty(v).unwrap_or_default(),
    };
    if text.len() > MAX_TEXT {
        let mut cut = MAX_TEXT;
        while !text.is_char_boundary(cut) {
            cut -= 1;
        }
        text.truncate(cut);
        text.push_str("\n… (cut off: ask for less, with a shorter range or a limit)");
    }
    Ok(VmOutput { text, ..Default::default() })
}

fn service_label(s: &str) -> &'static str {
    match s {
        "calendar" => "Calendar",
        "reminders" => "Reminders",
        "location" => "Location",
        "contacts" => "Contacts",
        "music" => "Apple Music",
        _ => "Health",
    }
}
