//! ElevenLabs' realtime Scribe. It hears the pauses itself.
use super::live::{Pieces, Protocol};
use super::*;
use std::time::Duration;

pub(super) struct Scribe {
    sample_rate: u32,
    pieces: Pieces,
    partial: String,
    finishing: bool,
    done: bool,
}

impl Scribe {
    pub(super) fn new(sample_rate: u32) -> Self {
        Self { sample_rate, pieces: Pieces::new(sample_rate), partial: String::new(), finishing: false, done: false }
    }

    fn chunk(&self, audio: String, commit: bool) -> Vec<Value> {
        vec![json!({
            "message_type": "input_audio_chunk",
            "audio_base_64": audio,
            "commit": commit,
            "sample_rate": self.sample_rate,
        })]
    }
}

impl Protocol for Scribe {
    const NAME: &'static str = "ElevenLabs";

    fn audio(&mut self, pcm: &[u8]) -> Vec<Value> {
        self.pieces.add(pcm).map(|a| self.chunk(a, false)).unwrap_or_default()
    }
    fn commit(&mut self) -> Vec<Value> {
        let rest = self.pieces.rest().unwrap_or_default();
        self.chunk(rest, true)
    }
    fn finish(&mut self) -> Vec<Value> {
        self.finishing = true;
        self.commit()
    }
    fn message(&mut self, v: &Value) -> Vec<LiveEvent> {
        match event(v) {
            Some(LiveEvent::Partial { text }) => {
                self.partial = text.clone();
                vec![LiveEvent::Partial { text }]
            }
            Some(LiveEvent::Final { text }) => {
                self.partial.clear();
                // After the caller is done, the last segment is all that was awaited.
                self.done = self.finishing;
                vec![LiveEvent::Final { text }]
            }
            // An error about closing up is nobody's business anymore.
            Some(LiveEvent::Error { .. }) if self.finishing => {
                self.done = true;
                vec![]
            }
            Some(ev) => vec![ev],
            None => vec![],
        }
    }
    fn patience(&self) -> Duration {
        Duration::from_secs(if self.done { 0 } else { 5 })
    }
    fn unfinished(&mut self) -> Option<String> {
        Some(std::mem::take(&mut self.partial))
    }
}

/// One message of the realtime socket, as a [`LiveEvent`] (`None` for the ones the
/// caller does not need).
fn event(v: &Value) -> Option<LiveEvent> {
    let text = || v["text"].as_str().unwrap_or_default().trim().to_string();
    match v["message_type"].as_str()? {
        "partial_transcript" => Some(LiveEvent::Partial { text: text() }),
        "committed_transcript" => Some(LiveEvent::Final { text: text() }),
        "session_started" | "committed_transcript_with_timestamps" | "warning" | "keyterms_updated" => None,
        // Committing a moment with nothing new in it is not a failure.
        "commit_throttled" | "insufficient_audio_activity" => None,
        t => v["error"].as_str().map(|e| LiveEvent::Error { error: format!("{t}: {e}") }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages() {
        let ev = |v: Value| event(&v);
        assert_eq!(
            ev(json!({"message_type":"partial_transcript","text":"hel"})),
            Some(LiveEvent::Partial { text: "hel".into() })
        );
        assert_eq!(
            ev(json!({"message_type":"committed_transcript","text":" hello "})),
            Some(LiveEvent::Final { text: "hello".into() })
        );
        assert_eq!(ev(json!({"message_type":"session_started","session_id":"x"})), None);
        assert_eq!(ev(json!({"message_type":"commit_throttled","error":"slow down"})), None);
        assert_eq!(
            ev(json!({"message_type":"auth_error","error":"invalid key"})),
            Some(LiveEvent::Error { error: "auth_error: invalid key".into() })
        );
    }
}
