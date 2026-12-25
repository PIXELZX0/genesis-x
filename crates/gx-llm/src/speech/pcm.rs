//! 16-bit mono PCM on its way to a live transcription: changing its sample rate, and
//! hearing when the speaker pauses.

/// Changes the sample rate of PCM that arrives in pieces. Going up interpolates
/// between samples; going down averages the ones each new sample stands for.
pub(super) struct Resampler {
    from: u64,
    to: u64,
    /// The first byte of a sample cut in half between two pieces.
    half: Option<u8>,
    /// Samples not used up yet, and how far into them the next output sample starts,
    /// in `to`ths of a sample.
    held: Vec<i16>,
    at: u64,
}

impl Resampler {
    pub(super) fn new(from: u32, to: u32) -> Self {
        Self { from: from.into(), to: to.into(), half: None, held: Vec::new(), at: 0 }
    }

    /// The samples of the next piece of little-endian bytes, at the original rate.
    pub(super) fn samples(&mut self, pcm: &[u8]) -> Vec<i16> {
        let mut out = Vec::with_capacity(pcm.len() / 2 + 1);
        for b in pcm {
            match self.half.take() {
                Some(a) => out.push(i16::from_le_bytes([a, *b])),
                None => self.half = Some(*b),
            }
        }
        out
    }

    /// `samples` at the new rate, as little-endian bytes. The last one or two may wait
    /// for the next piece.
    pub(super) fn resample(&mut self, samples: &[i16]) -> Vec<u8> {
        let (from, to) = (self.from, self.to);
        if from == to {
            return samples.iter().flat_map(|s| s.to_le_bytes()).collect();
        }
        self.held.extend_from_slice(samples);
        let mut out = Vec::with_capacity(samples.len() * 2 * to as usize / from as usize + 4);
        loop {
            let first = (self.at / to) as usize;
            // The samples this one is made of: two neighbours, or all it covers.
            let last = if to > from { first + 1 } else { ((self.at + from - 1) / to) as usize };
            if last >= self.held.len() {
                self.held.drain(..first.min(self.held.len()));
                self.at -= first as u64 * to;
                return out;
            }
            let value = if to > from {
                let part = (self.at % to) as i64;
                (self.held[first] as i64 * (to as i64 - part) + self.held[last] as i64 * part) / to as i64
            } else {
                let end = self.at + from;
                let covered = |i: usize| ((i as u64 + 1) * to).min(end) - (i as u64 * to).max(self.at);
                (first..=last).map(|i| self.held[i] as i64 * covered(i) as i64).sum::<i64>() / from as i64
            };
            out.extend_from_slice(&(value as i16).to_le_bytes());
            self.at += from;
        }
    }
}

/// Loudness is measured over this long at a time.
const FRAME_MS: u32 = 20;
/// Quieter than this (RMS, of 32,767) is never speech.
const SILENCE: f32 = 200.0;
/// Speech is at least this loud next to the loudest the speaker has been of late.
const SPEECH_TO_PEAK: f32 = 0.12;
/// How fast that loudest moment fades, per frame: by half in about 3 seconds, so one
/// knock on the desk does not make the words after it count as silence.
const PEAK_FADE: f32 = 0.9954;
/// A pause ends a segment once this much was said, and lasts this long.
const SPEECH_MS: u32 = 300;
const PAUSE_MS: u32 = 1000;

/// Hears when a speaker pauses, for providers that end a segment only when told to.
pub(super) struct Pauses {
    frame: usize,
    sum: f32,
    n: usize,
    peak: f32,
    speech_ms: u32,
    quiet_ms: u32,
}

impl Pauses {
    pub(super) fn new(sample_rate: u32) -> Self {
        Self { frame: (sample_rate * FRAME_MS / 1000) as usize, sum: 0.0, n: 0, peak: 0.0, speech_ms: 0, quiet_ms: 0 }
    }

    /// Listen to the next samples; true once the speaker paused after speaking.
    pub(super) fn hear(&mut self, samples: &[i16]) -> bool {
        let mut paused = false;
        for s in samples {
            self.sum += (*s as f32) * (*s as f32);
            self.n += 1;
            if self.n < self.frame {
                continue;
            }
            let rms = (self.sum / self.n as f32).sqrt();
            (self.sum, self.n) = (0.0, 0);
            self.peak = (self.peak * PEAK_FADE).max(rms);
            if rms > SILENCE.max(self.peak * SPEECH_TO_PEAK) {
                self.speech_ms += FRAME_MS;
                self.quiet_ms = 0;
            } else {
                self.quiet_ms += FRAME_MS;
            }
            paused |= self.speech_ms >= SPEECH_MS && self.quiet_ms >= PAUSE_MS;
        }
        paused
    }

    /// Whether anything was said since the last segment ended.
    pub(super) fn heard_speech(&self) -> bool {
        self.speech_ms > 0
    }

    /// A segment ended here; the next one starts.
    pub(super) fn next_segment(&mut self) {
        (self.speech_ms, self.quiet_ms) = (0, 0);
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    /// A tone of `hz` for `ms` at `rate`, as loud as `amp`.
    pub(crate) fn tone(rate: u32, hz: f32, ms: u32, amp: f32) -> Vec<i16> {
        (0..rate * ms / 1000)
            .map(|i| (amp * (i as f32 * hz * std::f32::consts::TAU / rate as f32).sin()) as i16)
            .collect()
    }

    fn bytes(s: &[i16]) -> Vec<u8> {
        s.iter().flat_map(|s| s.to_le_bytes()).collect()
    }

    /// Resample in pieces of `piece` bytes.
    fn convert(from: u32, to: u32, pcm: &[u8], piece: usize) -> Vec<i16> {
        let mut r = Resampler::new(from, to);
        let mut out = Vec::new();
        for p in pcm.chunks(piece) {
            let s = r.samples(p);
            out.extend(r.resample(&s));
        }
        out.chunks(2).map(|b| i16::from_le_bytes([b[0], b[1]])).collect()
    }

    #[test]
    fn resamples_every_rate_whatever_the_pieces() {
        for (from, to) in [
            (8000, 24000),
            (16000, 24000),
            (22050, 24000),
            (24000, 24000),
            (44100, 24000),
            (48000, 24000),
            (44100, 16000),
            (24000, 16000),
        ] {
            let pcm = bytes(&tone(from, 220.0, 500, 8000.0));
            let whole = convert(from, to, &pcm, pcm.len());
            // An odd size cuts samples in half.
            assert_eq!(convert(from, to, &pcm, 333), whole, "{from}→{to}");
            assert!((whole.len() as i64 - to as i64 / 2).abs() <= 3, "{from}→{to}: {}", whole.len());
            // Still the same tone: compare with one made at the new rate.
            let want = tone(to, 220.0, 500, 8000.0);
            let off = whole.iter().zip(&want).map(|(a, b)| (*a as i32 - *b as i32).abs()).max().unwrap();
            assert!(off < 450, "{from}→{to}: off by {off}");
        }
    }

    #[test]
    fn loud_audio_does_not_wrap() {
        let pcm = bytes(&[i16::MAX, i16::MIN, i16::MAX, i16::MAX, i16::MIN, i16::MIN, 0, 0]);
        assert_eq!(convert(16000, 24000, &pcm, 16)[0], i16::MAX);
        assert_eq!(convert(48000, 16000, &bytes(&[i16::MIN; 6]), 12), [i16::MIN; 2]);
    }

    #[test]
    fn a_pause_after_speech_ends_a_segment() {
        let rate = 16000;
        let mut p = Pauses::new(rate);
        // A quiet room alone never does.
        assert!(!p.hear(&tone(rate, 100.0, 5000, 60.0)));
        assert!(!p.heard_speech());
        // Speech with short gaps between words goes on.
        for _ in 0..4 {
            assert!(!p.hear(&tone(rate, 200.0, 400, 4000.0)));
            assert!(!p.hear(&tone(rate, 100.0, 500, 60.0)));
        }
        assert!(p.heard_speech());
        assert!(p.hear(&tone(rate, 100.0, 600, 60.0)));
        p.next_segment();
        // Once is enough: more silence ends nothing.
        assert!(!p.heard_speech() && !p.hear(&tone(rate, 100.0, 3000, 60.0)));
    }

    #[test]
    fn a_knock_does_not_hush_the_words_after_it() {
        let rate = 16000;
        let mut p = Pauses::new(rate);
        assert!(!p.hear(&tone(rate, 80.0, 60, 30000.0)));
        assert!(!p.hear(&tone(rate, 200.0, 3000, 4500.0)));
        assert!(p.heard_speech());
        // A click alone is no speech to transcribe.
        let mut p = Pauses::new(rate);
        assert!(!p.hear(&tone(rate, 80.0, 60, 30000.0)) && !p.hear(&tone(rate, 100.0, 2000, 60.0)));
    }
}
