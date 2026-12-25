//! OpenAI's realtime transcription sessions. Words arrive as they are spoken, but a
//! segment ends only when told to, so the pauses are heard here.
use super::live::{Pieces, Protocol};
use super::pcm::{Pauses, Resampler};
use super::*;
use std::time::Duration;

/// The one sample rate OpenAI takes PCM at.
const RATE: u32 = 24000;
/// It refuses to commit less audio than this (100 ms), in samples.
const LEAST: usize = RATE as usize / 10;

/// The message that turns a fresh session into a transcription with `model`.
pub(super) fn setup(model: &str, language: Option<&str>) -> Value {
    let mut transcription = json!({ "model": model });
    if let Some(l) = language.map(base_language) {
        // The current models take several languages; the ones before them, one.
        if hints_languages(model) {
            transcription["languages"] = json!([l]);
        } else {
            transcription["language"] = json!(l);
        }
    }
    json!({ "type": "session.update", "session": { "type": "transcription", "audio": { "input": {
        "format": { "type": "audio/pcm", "rate": RATE },
        "transcription": transcription,
        "turn_detection": null,
    } } } })
}

pub(super) fn ready(v: &Value) -> bool {
    v["type"] == "session.updated"
}

/// Whether the model takes its language hint as a list.
pub(super) fn hints_languages(model: &str) -> bool {
    model.starts_with("gpt-transcribe") || model.starts_with("gpt-live-transcribe")
}

/// A stretch of audio between two commits, and what was heard in it so far.
#[derive(Default)]
struct Turn {
    id: String,
    text: String,
    committed: bool,
    done: bool,
}

pub(super) struct Session {
    resampler: Resampler,
    pauses: Pauses,
    pieces: Pieces,
    /// Samples sent since the last commit.
    uncommitted: usize,
    commits: usize,
    /// Commits whose text has not arrived yet.
    awaited: usize,
    turns: Vec<Turn>,
}

impl Session {
    pub(super) fn new(sample_rate: u32) -> Self {
        Self {
            resampler: Resampler::new(sample_rate, RATE),
            pauses: Pauses::new(sample_rate),
            pieces: Pieces::new(RATE),
            uncommitted: 0,
            commits: 0,
            awaited: 0,
            turns: Vec::new(),
        }
    }

    /// What is being said: the text of every turn that is not final yet.
    fn spoken(&self) -> String {
        let texts: Vec<&str> = self.turns.iter().map(|t| t.text.trim()).filter(|t| !t.is_empty()).collect();
        texts.join(" ")
    }

    fn turn(&mut self, id: &str) -> &mut Turn {
        let i = self.turns.iter().position(|t| t.id == id).unwrap_or_else(|| {
            self.turns.push(Turn { id: id.into(), ..Default::default() });
            self.turns.len() - 1
        });
        &mut self.turns[i]
    }

    /// A turn's text is in. Turns can finish out of order; people read them in order.
    fn finished(&mut self) -> Vec<LiveEvent> {
        self.awaited = self.awaited.saturating_sub(1);
        let ready = self.turns.iter().take_while(|t| t.done).count();
        let mut out: Vec<LiveEvent> =
            self.turns.drain(..ready).map(|t| LiveEvent::Final { text: t.text.trim().to_string() }).collect();
        // A final clears the partial; the turn after it may have been under way.
        let text = self.spoken();
        if !text.is_empty() {
            out.push(LiveEvent::Partial { text });
        }
        out
    }
}

impl Protocol for Session {
    const NAME: &'static str = "OpenAI";

    fn audio(&mut self, pcm: &[u8]) -> Vec<Value> {
        let samples = self.resampler.samples(pcm);
        let paused = self.pauses.hear(&samples);
        let pcm = self.resampler.resample(&samples);
        self.uncommitted += pcm.len() / 2;
        let mut out: Vec<Value> = self.pieces.add(&pcm).map(append).into_iter().collect();
        if paused {
            out.extend(self.commit());
        }
        out
    }

    fn commit(&mut self) -> Vec<Value> {
        // Silence after the last segment is not worth asking about: models tend to make
        // up words for it. The first segment always is, however quiet the microphone.
        let said = self.commits == 0 || self.pauses.heard_speech() || self.turns.iter().any(|t| !t.committed);
        if self.uncommitted < LEAST || !said {
            return vec![];
        }
        self.uncommitted = 0;
        self.commits += 1;
        self.awaited += 1;
        self.pauses.next_segment();
        let mut out: Vec<Value> = self.pieces.rest().map(append).into_iter().collect();
        out.push(json!({ "type": "input_audio_buffer.commit" }));
        out
    }

    fn finish(&mut self) -> Vec<Value> {
        self.commit()
    }

    fn message(&mut self, v: &Value) -> Vec<LiveEvent> {
        let id = v["item_id"].as_str().unwrap_or_default();
        match v["type"].as_str().unwrap_or_default() {
            "input_audio_buffer.committed" => {
                // Words heard before the commit belong to it, under whatever id they came.
                let early: String =
                    self.turns.iter().filter(|t| !t.committed && t.id != id).map(|t| t.text.as_str()).collect();
                self.turns.retain(|t| t.committed || t.id == id);
                let turn = self.turn(id);
                turn.committed = true;
                if turn.text.is_empty() {
                    turn.text = early;
                }
                vec![]
            }
            "conversation.item.input_audio_transcription.delta" => {
                let turn = self.turn(id);
                turn.text.push_str(v["delta"].as_str().unwrap_or_default());
                vec![LiveEvent::Partial { text: self.spoken() }]
            }
            "conversation.item.input_audio_transcription.completed" => {
                let turn = self.turn(id);
                turn.done = true;
                if let Some(t) = v["transcript"].as_str() {
                    turn.text = t.into();
                }
                self.finished()
            }
            "conversation.item.input_audio_transcription.failed" => {
                let turn = self.turn(id);
                turn.done = true;
                // The words that arrived are better than none.
                if !turn.text.trim().is_empty() {
                    return self.finished();
                }
                self.awaited = self.awaited.saturating_sub(1);
                vec![LiveEvent::Error {
                    error: format!("OpenAI could not transcribe: {}", api_error_message(&v.to_string())),
                }]
            }
            "error" if v["error"]["code"] == "input_audio_buffer_commit_empty" => {
                self.awaited = self.awaited.saturating_sub(1);
                vec![]
            }
            "error" => vec![LiveEvent::Error { error: format!("OpenAI: {}", api_error_message(&v.to_string())) }],
            _ => vec![],
        }
    }

    fn patience(&self) -> Duration {
        Duration::from_secs(if self.awaited == 0 { 0 } else { 12 })
    }

    fn unfinished(&mut self) -> Option<String> {
        let text = self.spoken();
        self.turns.clear();
        Some(text)
    }
}

fn append(audio: String) -> Value {
    json!({ "type": "input_audio_buffer.append", "audio": audio })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(ms: u32, amp: f32) -> Vec<u8> {
        super::super::pcm::tests::tone(16000, 200.0, ms, amp).iter().flat_map(|s| s.to_le_bytes()).collect()
    }
    fn kinds(out: &[Value]) -> Vec<&str> {
        out.iter().map(|v| v["type"].as_str().unwrap().trim_start_matches("input_audio_buffer.")).collect()
    }
    fn delta(id: &str, text: &str) -> Value {
        json!({ "type": "conversation.item.input_audio_transcription.delta", "item_id": id, "delta": text })
    }
    fn completed(id: &str, text: &str) -> Value {
        json!({ "type": "conversation.item.input_audio_transcription.completed", "item_id": id, "transcript": text })
    }
    fn committed(id: &str) -> Value {
        json!({ "type": "input_audio_buffer.committed", "item_id": id })
    }
    fn partial(t: &str) -> LiveEvent {
        LiveEvent::Partial { text: t.into() }
    }
    fn last(t: &str) -> LiveEvent {
        LiveEvent::Final { text: t.into() }
    }

    #[test]
    fn setup_hints_the_language_the_way_the_model_takes_it() {
        let input = |m, l| setup(m, l)["session"]["audio"]["input"].clone();
        let v = input("gpt-live-transcribe", Some("ko-KR"));
        assert_eq!(v["transcription"], json!({ "model": "gpt-live-transcribe", "languages": ["ko"] }));
        assert_eq!(v["format"], json!({ "type": "audio/pcm", "rate": 24000 }));
        assert_eq!(input("gpt-realtime-whisper", Some("ko"))["transcription"]["language"], "ko");
        assert_eq!(input("gpt-transcribe", None)["transcription"], json!({ "model": "gpt-transcribe" }));
    }

    #[test]
    fn a_pause_commits_and_silence_does_not() {
        let mut s = Session::new(16000);
        assert_eq!(kinds(&s.audio(&said(1000, 5000.0))), ["append"]);
        assert_eq!(kinds(&s.audio(&said(1200, 20.0))), ["append", "commit"]);
        assert_eq!(s.awaited, 1);
        s.message(&committed("a"));
        s.message(&completed("a", "hello"));
        // Nothing was said since, so there is nothing to wait for.
        assert_eq!(kinds(&s.audio(&said(3000, 20.0))), ["append"]);
        assert_eq!(s.finish(), Vec::<Value>::new());
        assert_eq!(s.patience(), Duration::ZERO);

        // A microphone too quiet to tell speech from silence is still transcribed.
        let mut s = Session::new(16000);
        s.audio(&said(2000, 50.0));
        assert_eq!(kinds(&s.finish()), ["commit"]);
        assert!(s.patience() > Duration::ZERO);

        // Less than OpenAI takes.
        let mut s = Session::new(16000);
        s.audio(&said(50, 5000.0));
        assert_eq!(s.finish(), Vec::<Value>::new());
    }

    #[test]
    fn turns_are_read_in_order() {
        let mut s = Session::new(24000);
        assert_eq!(s.message(&delta("a", "Hel")), [partial("Hel")]);
        assert_eq!(s.message(&delta("a", "lo")), [partial("Hello")]);
        s.message(&committed("a"));
        s.message(&delta("b", "wor"));
        s.message(&committed("b"));
        assert_eq!(s.message(&delta("c", "again")), [partial("Hello wor again")]);
        // b is ready first and waits for a.
        assert_eq!(s.message(&completed("b", "world.")), [partial("Hello world. again")]);
        assert_eq!(s.message(&completed("a", "Hello,")), [last("Hello,"), last("world."), partial("again")]);
        assert_eq!(s.unfinished().as_deref(), Some("again"));
    }

    #[test]
    fn failures() {
        let mut s = Session::new(24000);
        s.awaited = 2;
        assert_eq!(s.message(&json!({ "type": "error", "error": { "code": "input_audio_buffer_commit_empty", "message": "buffer too small" } })), []);
        assert_eq!(s.awaited, 1);
        s.message(&delta("a", "half a sen"));
        let failed = |id| json!({ "type": "conversation.item.input_audio_transcription.failed", "item_id": id, "error": { "message": "no quota" } });
        assert_eq!(s.message(&failed("a")), [last("half a sen")]);
        assert_eq!(
            s.message(&failed("b")),
            [LiveEvent::Error { error: "OpenAI could not transcribe: no quota".into() }]
        );
        // Words that came under another id than the commit's are not lost, nor doubled.
        let mut s = Session::new(24000);
        s.message(&delta("x", "early"));
        s.message(&committed("y"));
        assert_eq!(s.spoken(), "early");
        assert_eq!(s.message(&completed("y", "early words")), [last("early words")]);
    }
}
