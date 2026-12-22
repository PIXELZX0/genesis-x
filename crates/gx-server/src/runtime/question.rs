//! `ask_user`: questions the agent puts to the person it talks with, each with options
//! to pick from. The person picks one (or several, when the question allows it) or
//! answers in their own words, and the run goes on with what they said.
//!
//! A question waits like an approval (see [`super::approvals`]). Unlike one it is for
//! whoever may write in the session, not for the people who manage the agent, and a
//! message written instead of picking answers it. Only sessions where a person is
//! talking with the agent have the tool; elsewhere the agent decides, or says in its
//! reply what is open.
use super::approvals::Decision;
use gx_llm::ToolSpec;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

pub const TOOL: &str = "ask_user";

const MAX_QUESTIONS: usize = 4;
const MIN_OPTIONS: usize = 2;
const MAX_OPTIONS: usize = 6;
const MAX_QUESTION: usize = 500;
const MAX_LABEL: usize = 100;
const MAX_DESCRIPTION: usize = 300;
const MAX_TEXT: usize = 2000;

/// Whether someone who can answer talks with the agent in a session of this kind.
pub fn offered(session_kind: &str) -> bool {
    matches!(session_kind, "chat" | "channel")
}

pub fn spec() -> ToolSpec {
    ToolSpec {
        name: TOOL.into(),
        description: format!("Ask the person you talk with to choose. Each question shows as buttons they pick from; they can also answer in their own words, so do not add an \"Other\" option. Use it when you cannot go on well without a decision that is theirs to make (a preference, a scope, a trade-off, which of several things they mean), not for what you can find out or decide yourself. Put the option you recommend first and say so in its description. Ask everything you need at once, up to {MAX_QUESTIONS} questions. Your run pauses until they answer; other calls you make in the same turn wait too and then run whatever the answer is, so make none that depend on it. When they skip it or nobody answers, take the most sensible option and say what you assumed."),
        input_schema: json!({
            "type": "object",
            "properties": {
                "questions": {
                    "type": "array", "minItems": 1, "maxItems": MAX_QUESTIONS,
                    "items": {
                        "type": "object",
                        "properties": {
                            "question": { "type": "string", "description": "The whole question, in the person's language, clear without the text around it." },
                            "options": {
                                "type": "array", "minItems": MIN_OPTIONS, "maxItems": MAX_OPTIONS,
                                "items": {
                                    "type": "object",
                                    "properties": {
                                        "label": { "type": "string", "description": "The choice, in a few words." },
                                        "description": { "type": "string", "description": "What picking it means: the effect or trade-off, in a sentence." }
                                    },
                                    "required": ["label"],
                                    "additionalProperties": false
                                }
                            },
                            "multiple": { "type": "boolean", "description": "Whether they may pick several. Default false." }
                        },
                        "required": ["question", "options"],
                        "additionalProperties": false
                    }
                }
            },
            "required": ["questions"],
            "additionalProperties": false
        }),
    }
}

#[derive(Debug, Deserialize)]
struct Choice {
    label: String,
    #[serde(default)]
    description: Option<String>,
}

#[derive(Debug, Deserialize)]
struct Question {
    question: String,
    options: Vec<Choice>,
    #[serde(default)]
    multiple: Option<bool>,
}

/// What a person answered to one question, in the order the questions were asked.
#[derive(Debug, Clone, Deserialize, Serialize, PartialEq)]
pub struct Answer {
    /// Labels of the options they picked.
    #[serde(default)]
    pub selected: Vec<String>,
    /// Their own words, instead of an option or (when several may be picked) besides them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
}

fn questions(input: &Value) -> Result<Vec<Question>, String> {
    serde_json::from_value(input["questions"].clone()).map_err(|e| {
        format!("questions must be a list of {{question, options: [{{label, description}}], multiple}}: {e}")
    })
}

/// Text between 1 and `max` characters once trimmed, or what is wrong with it.
fn sized(what: &str, s: &str, max: usize) -> Result<(), String> {
    match s.trim().chars().count() {
        0 => Err(format!("{what} is empty")),
        n if n > max => Err(format!("{what} is too long; keep it under {max} characters")),
        _ => Ok(()),
    }
}

/// Why these questions cannot be put to a person, if they cannot.
pub fn check(session_kind: &str, input: &Value) -> Result<(), String> {
    if !offered(session_kind) {
        return Err("Nobody can answer questions in this session. Take the most sensible option and say what you assumed, or say in your reply what needs a decision.".into());
    }
    let qs = questions(input)?;
    if qs.is_empty() || qs.len() > MAX_QUESTIONS {
        return Err(format!("ask 1 to {MAX_QUESTIONS} questions at once"));
    }
    for (i, q) in qs.iter().enumerate() {
        let n = i + 1;
        sized(&format!("question {n}"), &q.question, MAX_QUESTION)?;
        if !(MIN_OPTIONS..=MAX_OPTIONS).contains(&q.options.len()) {
            return Err(format!("question {n} needs {MIN_OPTIONS} to {MAX_OPTIONS} options"));
        }
        for (k, o) in q.options.iter().enumerate() {
            sized(&format!("an option of question {n}"), &o.label, MAX_LABEL)?;
            if o.description.as_deref().is_some_and(|d| d.trim().chars().count() > MAX_DESCRIPTION) {
                return Err(format!(
                    "the description of {:?} is too long; keep it under {MAX_DESCRIPTION} characters",
                    o.label
                ));
            }
            if q.options[..k].iter().any(|p| p.label.trim() == o.label.trim()) {
                return Err(format!("question {n} has the option {:?} twice", o.label));
            }
        }
    }
    Ok(())
}

/// The answers as they are kept with the request (its `result`), or why they do not
/// answer what was asked.
pub fn result(input: &Value, answers: &[Answer]) -> Result<Value, String> {
    let qs = questions(input)?;
    if answers.len() != qs.len() {
        return Err(format!("answer every question: {} asked, {} answered", qs.len(), answers.len()));
    }
    let mut out = Vec::with_capacity(qs.len());
    for (q, a) in qs.iter().zip(answers) {
        let known = |s: &str| q.options.iter().any(|o| o.label.trim() == s.trim());
        if let Some(s) = a.selected.iter().find(|s| !known(s)) {
            return Err(format!("{s:?} is not an option of {:?}", q.question));
        }
        // In the order they were offered, each once.
        let selected: Vec<String> = q
            .options
            .iter()
            .map(|o| o.label.trim())
            .filter(|l| a.selected.iter().any(|s| s.trim() == *l))
            .map(str::to_string)
            .collect();
        let text = a.text.as_deref().map(str::trim).filter(|t| !t.is_empty()).map(str::to_string);
        if text.as_deref().is_some_and(|t| t.chars().count() > MAX_TEXT) {
            return Err(format!("keep an answer under {MAX_TEXT} characters"));
        }
        match selected.len() + text.iter().count() {
            0 => return Err(format!("pick an option or write an answer: {:?}", q.question)),
            n if n > 1 && q.multiple != Some(true) => return Err(format!("{:?} takes one answer", q.question)),
            _ => {}
        }
        out.push(Answer { selected, text });
    }
    Ok(json!({ "answers": out }))
}

/// The `result` of questions the person answered by writing a message instead.
pub fn answered_by_message() -> Value {
    json!({ "message": true })
}

/// What the agent is told of the person's answers.
pub fn answer_text(input: &Value, d: &Decision) -> String {
    let by = d.by.as_deref().unwrap_or("The person");
    let r = d.result.clone().unwrap_or_default();
    if r["message"] == true {
        return format!("{by} wrote a message instead of picking an option. It follows: take the answer from it.");
    }
    let qs = questions(input).unwrap_or_default();
    let answers: Vec<Answer> = serde_json::from_value(r["answers"].clone()).unwrap_or_default();
    let mut s = format!("{by} answered:");
    for (q, a) in qs.iter().zip(&answers) {
        s.push_str(&format!("\n\n{}\n", q.question.trim()));
        let mut said: Vec<String> = a.selected.iter().map(|l| format!("- {l}")).collect();
        said.extend(a.text.as_ref().map(|t| format!("- In their own words: {t}")));
        s.push_str(&said.join("\n"));
    }
    s
}

/// The questions as a chat message, for the apps that have no buttons for them.
pub fn chat_text(input: &Value) -> String {
    let qs = questions(input).unwrap_or_default();
    let many = qs.len() > 1;
    let mut parts: Vec<String> = Vec::new();
    for (i, q) in qs.iter().enumerate() {
        let nth = if many { format!("{}. ", i + 1) } else { String::new() };
        let several = if q.multiple == Some(true) { " (pick any)" } else { "" };
        let mut s = format!("**{nth}{}**{several}", q.question.trim());
        for (k, o) in q.options.iter().enumerate() {
            // Letters under numbered questions, so an answer like "1b" is clear.
            let mark = if many { ((b'a' + k as u8) as char).to_string() } else { (k + 1).to_string() };
            s.push_str(&format!("\n{mark}) {}", o.label.trim()));
            if let Some(d) = o.description.as_deref().map(str::trim).filter(|d| !d.is_empty()) {
                s.push_str(&format!(" — {d}"));
            }
        }
        parts.push(s);
    }
    let how = if many { "Reply with your choices (such as 1a, 2b)" } else { "Reply with your choice" };
    parts.push(format!("{how}, or in your own words."));
    parts.join("\n\n")
}

/// The first question, for a line in a list.
pub fn line(input: &Value) -> Option<&str> {
    input["questions"][0]["question"].as_str()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ask() -> Value {
        json!({ "questions": [
            { "question": "Which database?", "options": [
                { "label": "Postgres", "description": "Recommended: you run one already" }, { "label": "SQLite" } ] },
            { "question": "Which regions?", "multiple": true, "options": [
                { "label": "Seoul" }, { "label": "Tokyo" }, { "label": "Oregon" } ] },
        ]})
    }

    fn picked(selected: &[&str], text: Option<&str>) -> Answer {
        Answer { selected: selected.iter().map(|s| s.to_string()).collect(), text: text.map(Into::into) }
    }

    fn decision(result: Value) -> Decision {
        Decision {
            status: "approved".into(),
            note: None,
            by: Some("Mina".into()),
            kind: "question".into(),
            result: Some(result),
        }
    }

    #[test]
    fn questions_are_checked() {
        assert!(check("chat", &ask()).is_ok() && check("channel", &ask()).is_ok());
        for kind in ["schedule", "webhook", "api", "task", "delegate", "agent", "eval", "room"] {
            assert!(check(kind, &ask()).unwrap_err().contains("Nobody can answer"), "{kind}");
        }
        let one = |q: Value| check("chat", &json!({ "questions": [q] })).unwrap_err();
        assert!(check("chat", &json!({})).unwrap_err().contains("questions must be"));
        assert!(check("chat", &json!({ "questions": [] })).unwrap_err().contains("1 to 4"));
        assert!(one(json!({ "question": "a?", "options": [{ "label": "x" }] })).contains("2 to 6 options"));
        assert!(one(json!({ "question": " ", "options": [{ "label": "x" }, { "label": "y" }] })).contains("empty"));
        assert!(one(json!({ "question": "a?", "options": [{ "label": "x" }, { "label": "x " }] })).contains("twice"));
        let long = "x".repeat(MAX_LABEL + 1);
        assert!(one(json!({ "question": "a?", "options": [{ "label": long }, { "label": "y" }] })).contains("too long"));
    }

    #[test]
    fn answers_must_fit_the_questions() {
        let q = ask();
        let r =
            result(&q, &[picked(&["SQLite"], Some("  ")), picked(&["Oregon", "Seoul", "Seoul"], Some(" and Paris "))])
                .unwrap();
        assert_eq!(
            r,
            json!({ "answers": [{ "selected": ["SQLite"] }, { "selected": ["Seoul", "Oregon"], "text": "and Paris" }] })
        );
        let err = |a: &[Answer]| result(&q, a).unwrap_err();
        let ok = picked(&["Seoul"], None);
        assert!(err(&[picked(&["SQLite"], None)]).contains("answer every question"));
        assert!(err(&[picked(&["MySQL"], None), ok.clone()]).contains("not an option"));
        assert!(err(&[picked(&["SQLite", "Postgres"], None), ok.clone()]).contains("one answer"));
        assert!(err(&[picked(&["SQLite"], Some("or MySQL")), ok.clone()]).contains("one answer"));
        assert!(err(&[picked(&[], None), ok.clone()]).contains("pick an option"));
        assert!(result(&q, &[picked(&[], Some("MySQL")), ok]).is_ok());
    }

    #[test]
    fn the_agent_reads_each_answer_under_its_question() {
        let r = result(&ask(), &[picked(&[], Some("MySQL")), picked(&["Seoul", "Tokyo"], None)]).unwrap();
        assert_eq!(
            answer_text(&ask(), &decision(r)),
            "Mina answered:\n\nWhich database?\n- In their own words: MySQL\n\nWhich regions?\n- Seoul\n- Tokyo"
        );
        assert!(answer_text(&ask(), &decision(answered_by_message())).contains("wrote a message instead"));
    }

    #[test]
    fn chat_apps_get_the_options_as_text() {
        let t = chat_text(&ask());
        assert!(
            t.starts_with("**1. Which database?**\na) Postgres — Recommended: you run one already\nb) SQLite"),
            "{t}"
        );
        assert!(t.contains("**2. Which regions?** (pick any)\na) Seoul") && t.contains("such as 1a, 2b"), "{t}");
        let one = json!({ "questions": [ask()["questions"][0]] });
        let t = chat_text(&one);
        assert!(
            t.starts_with("**Which database?**\n1) Postgres")
                && t.ends_with("Reply with your choice, or in your own words.")
        );
        assert_eq!(line(&one), Some("Which database?"));
    }
}
