//! Asks the System One models of a model rule's routers which way a run goes. They read
//! what the run is asked with a little of the conversation before it, and say how likely
//! each route is; [`super::models`] turns that into models. A router that gets no answer
//! in time does not hold up the run: it leaves along its `else` wire.
use super::{
    compact::clip,
    provider_for,
    rule_graph::{Graph, Kind},
    throttle,
};
use crate::state::AppState;
use gx_llm::{ContentBlock, Message, Question, Role};
use serde_json::{json, Value};
use std::{collections::HashMap, time::Duration};
use uuid::Uuid;

/// Longest a decision may take, waiting for room and repeats after errors included. They
/// take a fraction of a second, except when a local server has to load the model first.
pub const LONGEST: Duration = Duration::from_secs(15);
/// Of it, the longest a decision waits for room under its provider's limits.
const ROOM: Duration = Duration::from_secs(5);

/// What a router reads, in bytes: the message, and each of the messages before it. With the
/// longest routes it stays under the 64 KiB an Ollama server takes.
const REQUEST: usize = 24_000;
const EARLIER: usize = 1_500;
const EARLIER_MESSAGES: usize = 4;

/// How likely each route is, by the id of the router. One that did not decide is missing.
pub type Decisions = HashMap<String, Vec<f64>>;

/// What a router reads of a conversation: the message the run answers, what is attached to
/// it, and the last messages before it. Tool calls and results are left out, so a run that
/// goes on after a pause reads the same as before it. `summary` stands in for a message
/// that was compacted away.
pub fn conversation(history: &[(i64, Message)], summary: Option<&str>) -> Value {
    let said = |m: &Message| {
        let texts: Vec<&str> = m
            .content
            .iter()
            .filter_map(|b| match b {
                ContentBlock::Text { text } if !text.trim().is_empty() => Some(text.as_str()),
                _ => None,
            })
            .collect();
        texts.join("\n")
    };
    let attached = |m: &Message| {
        let name = |b: &ContentBlock| match b {
            ContentBlock::File { name, media_type, .. } => Some(format!("{name} ({media_type})")),
            ContentBlock::Image { media_type, .. } => Some(media_type.clone()),
            _ => None,
        };
        m.content.iter().filter_map(name).collect::<Vec<_>>()
    };
    let asked = |m: &Message| m.role == Role::User && !(said(m).is_empty() && attached(m).is_empty());
    let Some(at) = history.iter().rposition(|(_, m)| asked(m)) else {
        return request(summary.unwrap_or_default());
    };
    let m = &history[at].1;
    let mut state = request(&said(m));
    let files = attached(m);
    if !files.is_empty() {
        state["attachments"] = json!(files);
    }
    let mut earlier: Vec<Value> = history[..at]
        .iter()
        .rev()
        .map(|(_, m)| (m.role, said(m)))
        .filter(|(_, text)| !text.is_empty())
        .take(EARLIER_MESSAGES)
        .map(|(role, text)| json!({ "from": role, "text": clip(&text, EARLIER) }))
        .collect();
    if !earlier.is_empty() {
        earlier.reverse();
        state["earlier_messages"] = json!(earlier);
    }
    state
}

/// What a router reads of a request on its own.
pub fn request(text: &str) -> Value {
    json!({ "request": clip(text, REQUEST) })
}

/// What a router asks; None for other nodes.
pub fn question(n: &Kind) -> Option<Question> {
    let Kind::Router { instructions, routes, .. } = n else { return None };
    let instructions = match instructions.as_str() {
        "" => "Which route fits this request best?",
        own => own,
    };
    Some(Question {
        instructions: instructions.into(),
        options: routes.iter().map(|r| (r.name.clone(), r.description.clone())).collect(),
    })
}

/// Let the routers requests can reach decide, all at once: those with the same model in one
/// request. The tokens count toward the day of the `agent` they decide for, if any.
pub async fn decide(st: &AppState, agent: Option<Uuid>, rule: &Graph, state: &Value) -> Decisions {
    let mut asks: Vec<((Uuid, &str), Vec<(&str, Question)>)> = Vec::new();
    for n in rule.reached() {
        let Kind::Router { credential_id, model, .. } = &n.kind else { continue };
        let ask = (n.id.as_str(), question(&n.kind).expect("a router asks"));
        let by = (*credential_id, model.as_str());
        match asks.iter_mut().find(|a| a.0 == by) {
            Some(a) => a.1.push(ask),
            None => asks.push((by, vec![ask])),
        }
    }
    let answers = asks.into_iter().map(|((credential, model), asks)| async move {
        let (nodes, questions): (Vec<&str>, Vec<Question>) = asks.into_iter().unzip();
        let answer = tokio::time::timeout(LONGEST, ask(st, agent, credential, model, state, &questions)).await;
        match answer.unwrap_or_else(|_| Err(format!("no answer within {} seconds", LONGEST.as_secs()))) {
            Ok(list) => nodes.into_iter().map(String::from).zip(list).collect(),
            Err(e) => {
                tracing::warn!(?agent, "router model {model} did not decide: {e}");
                Vec::new()
            }
        }
    });
    futures::future::join_all(answers).await.into_iter().flatten().collect()
}

async fn ask(
    st: &AppState,
    agent: Option<Uuid>,
    credential: Uuid,
    model: &str,
    state: &Value,
    questions: &[Question],
) -> Result<Vec<Vec<f64>>, String> {
    let tokens = json!([state, questions]).to_string().len() as u64 / 4;
    let permit = throttle::enter(st, credential, tokens, Some(ROOM)).await.map_err(|b| b.to_string())?;
    let provider = provider_for(st, Some(credential)).await.map_err(|e| e.0)?;
    let (answers, usage) = provider.decide(model, state, questions).await.map_err(|e| e.to_string())?;
    permit.settle(&usage);
    match agent {
        Some(a) => super::add_usage(st, None, a, (Some(credential), model), &usage, None).await,
        None => super::add_api_usage(st, Some(credential), model, &usage).await,
    }
    Ok(answers)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn user(content: Vec<ContentBlock>) -> (i64, Message) {
        (0, Message { role: Role::User, content })
    }

    fn assistant(content: Vec<ContentBlock>) -> (i64, Message) {
        (0, Message { role: Role::Assistant, content })
    }

    fn text(t: &str) -> ContentBlock {
        ContentBlock::Text { text: t.into() }
    }

    #[test]
    fn reads_the_last_message_and_a_little_before_it() {
        let call = ContentBlock::ToolUse { id: "c".into(), name: "bash".into(), input: json!({}) };
        let result = ContentBlock::ToolResult { tool_use_id: "c".into(), content: vec![], is_error: false };
        let file = ContentBlock::File {
            id: "f".into(),
            name: "q3.pdf".into(),
            media_type: "application/pdf".into(),
            size: 1,
            path: None,
            computer: None,
            error: None,
        };
        let mut history =
            vec![user(vec![text("hi")]), assistant(vec![text("hello")]), user(vec![text("sum up"), file])];
        let state = conversation(&history, None);
        assert_eq!(
            state,
            json!({
                "request": "sum up", "attachments": ["q3.pdf (application/pdf)"],
                "earlier_messages": [{ "from": "user", "text": "hi" }, { "from": "assistant", "text": "hello" }],
            })
        );
        // The same once the run has worked on it.
        history.push(assistant(vec![text("Looking."), call]));
        history.push(user(vec![result]));
        assert_eq!(conversation(&history, Some("old")), state);
        // The message was compacted away.
        assert_eq!(conversation(&history[3..], Some("They want a summary.")), request("They want a summary."));
    }

    #[test]
    fn long_messages_are_cut() {
        let long = "가".repeat(100_000);
        let history: Vec<_> = (0..20).map(|_| user(vec![text(&long)])).collect();
        let state = conversation(&history, None);
        assert_eq!(state["earlier_messages"].as_array().unwrap().len(), EARLIER_MESSAGES);
        assert!(state.to_string().len() < 32_000, "{}", state.to_string().len());
    }

    #[test]
    fn asks_its_own_question_or_the_usual_one() {
        use super::super::rule_graph::{tests::router, OnLimit};
        let mut r = router(&["a", "b"], 0.0, OnLimit::Next);
        assert_eq!(question(&r).unwrap().instructions, "Which route fits this request best?");
        let Kind::Router { instructions, .. } = &mut r else { unreachable!() };
        *instructions = "Is it hard?".into();
        let q = question(&r).unwrap();
        assert_eq!(q.instructions, "Is it hard?");
        assert_eq!(q.options, [("a".into(), String::new()), ("b".into(), String::new())]);
        assert!(question(&Kind::Start).is_none());
    }
}
