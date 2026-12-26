//! Recordings in a form a provider takes. Cohere reads flac, mp3, ogg and wav; browsers
//! record WebM (Opus) and MP4, and phones record MP4 (AAC). Opus is moved from WebM into
//! Ogg as it is; MP4 audio is decoded to WAV.
use super::pcm::Resampler;
use crate::{Audio, LlmError};
use symphonia::core::{
    audio::SampleBuffer, codecs::DecoderOptions, errors::Error, formats::FormatOptions, io::MediaSourceStream,
    meta::MetadataOptions, probe::Hint,
};

/// Speech models listen at this rate, so more would only make the upload bigger.
const RATE: u32 = 16000;

fn bad(what: &str) -> LlmError {
    LlmError::Config(format!("could not read the recording: {what}"))
}

/// `audio` as one of flac, mp3, ogg or wav.
pub(super) fn for_cohere(audio: &Audio) -> Result<Audio, LlmError> {
    let b = &audio.bytes;
    if b.starts_with(&[0x1a, 0x45, 0xdf, 0xa3]) {
        return Ok(Audio { bytes: webm_to_ogg(b)?, media_type: "audio/ogg".into() });
    }
    if b.get(4..8) == Some(b"ftyp") {
        return Ok(Audio { bytes: mp4_to_wav(b)?, media_type: "audio/wav".into() });
    }
    Ok(audio.clone())
}

/// A WAV file of 16-bit mono PCM.
pub(super) fn wav(rate: u32, pcm: &[u8]) -> Vec<u8> {
    let data = pcm.len() as u32;
    let mut b = Vec::with_capacity(44 + pcm.len());
    b.extend_from_slice(b"RIFF");
    b.extend_from_slice(&(36 + data).to_le_bytes());
    b.extend_from_slice(b"WAVEfmt ");
    b.extend_from_slice(&16u32.to_le_bytes());
    b.extend_from_slice(&1u16.to_le_bytes()); // PCM
    b.extend_from_slice(&1u16.to_le_bytes()); // mono
    b.extend_from_slice(&rate.to_le_bytes());
    b.extend_from_slice(&(rate * 2).to_le_bytes()); // bytes per second
    b.extend_from_slice(&2u16.to_le_bytes()); // block align
    b.extend_from_slice(&16u16.to_le_bytes()); // bits per sample
    b.extend_from_slice(b"data");
    b.extend_from_slice(&data.to_le_bytes());
    b.extend_from_slice(pcm);
    b
}

fn mp4_to_wav(bytes: &[u8]) -> Result<Vec<u8>, LlmError> {
    let source = MediaSourceStream::new(Box::new(std::io::Cursor::new(bytes.to_vec())), Default::default());
    let mut format = symphonia::default::get_probe()
        .format(&Hint::new(), source, &FormatOptions::default(), &MetadataOptions::default())
        .map_err(|e| bad(&e.to_string()))?
        .format;
    let track = format.default_track().ok_or_else(|| bad("it has no audio"))?;
    let id = track.id;
    let mut decoder = symphonia::default::get_codecs()
        .make(&track.codec_params, &DecoderOptions::default())
        .map_err(|_| bad("its codec is not supported; record AAC"))?;
    let mut mono: Vec<i16> = Vec::new();
    let mut rate = 0;
    loop {
        let packet = match format.next_packet() {
            Ok(p) => p,
            Err(Error::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(e) => return Err(bad(&e.to_string())),
        };
        if packet.track_id() != id {
            continue;
        }
        let decoded = match decoder.decode(&packet) {
            Ok(d) => d,
            // One broken packet does not spoil the rest.
            Err(Error::DecodeError(_)) => continue,
            Err(e) => return Err(bad(&e.to_string())),
        };
        let spec = *decoded.spec();
        let channels = spec.channels.count().max(1);
        rate = spec.rate;
        let mut samples = SampleBuffer::<i16>::new(decoded.capacity() as u64, spec);
        samples.copy_interleaved_ref(decoded);
        mono.extend(
            samples
                .samples()
                .chunks(channels)
                .map(|c| (c.iter().map(|s| *s as i32).sum::<i32>() / channels as i32) as i16),
        );
    }
    if mono.is_empty() {
        return Err(bad("it has no audio"));
    }
    Ok(wav(RATE, &Resampler::new(rate, RATE).resample(&mono)))
}

/// An EBML variable-length integer at `at`: its value and length. With `keep`, the
/// length marker stays in the value, as element ids are written.
fn vint(b: &[u8], at: usize, keep: bool) -> Option<(u64, usize)> {
    let first = *b.get(at)?;
    let len = first.leading_zeros() as usize + 1;
    if len > 8 {
        return None;
    }
    let mut v = if keep { first as u64 } else { first as u64 & (0xff >> len) };
    for i in 1..len {
        v = v << 8 | *b.get(at + i)? as u64;
    }
    Some((v, len))
}

/// The Opus header and packets of a WebM recording's first audio track.
fn webm_opus(b: &[u8]) -> Option<(Vec<u8>, Vec<&[u8]>)> {
    const SEGMENT: u64 = 0x1853_8067;
    const CLUSTER: u64 = 0x1f43_b675;
    const BLOCK_GROUP: u64 = 0xa0;
    const TRACKS: u64 = 0x1654_ae6b;
    const TRACK_ENTRY: u64 = 0xae;
    const TRACK_NUMBER: u64 = 0xd7;
    const CODEC_PRIVATE: u64 = 0x63a2;
    const BLOCK: u64 = 0xa1;
    const SIMPLE_BLOCK: u64 = 0xa3;
    let (mut at, mut track, mut head, mut packets) = (0, 0, None, Vec::new());
    while at < b.len() {
        let Some((id, id_len)) = vint(b, at, true) else { break };
        let Some((size, size_len)) = vint(b, at + id_len, false) else { break };
        let start = at + id_len + size_len;
        // These are read child by child, which also covers the unknown sizes a
        // browser writes while it is still recording.
        if matches!(id, SEGMENT | CLUSTER | BLOCK_GROUP | TRACKS | TRACK_ENTRY) {
            at = start;
            continue;
        }
        let end = start.saturating_add(usize::try_from(size).unwrap_or(usize::MAX)).min(b.len());
        let data = b.get(start..end)?;
        match id {
            TRACK_NUMBER if head.is_none() => track = data.iter().fold(0, |v, b| v << 8 | *b as u64),
            CODEC_PRIVATE if data.starts_with(b"OpusHead") => head = Some(data.to_vec()),
            BLOCK | SIMPLE_BLOCK => {
                let (number, n) = vint(data, 0, false)?;
                // Then two bytes of time and one of flags. Recorders do not lace.
                if number == track && data.len() > n + 3 && data[n + 2] & 0x06 == 0 {
                    packets.push(&data[n + 3..]);
                }
            }
            _ => {}
        }
        at = end;
    }
    Some((head?, packets))
}

/// How many 48 kHz samples an Opus packet holds, from its first bytes (RFC 6716).
fn opus_samples(p: &[u8]) -> u64 {
    let Some(&toc) = p.first() else { return 0 };
    let config = toc >> 3;
    let frame = match config {
        0..=11 => [480, 960, 1920, 2880][(config % 4) as usize],
        12..=15 => [480, 960][(config % 2) as usize],
        _ => [120, 240, 480, 960][(config % 4) as usize],
    };
    let frames = match toc & 3 {
        0 => 1,
        1 | 2 => 2,
        _ => p.get(1).map_or(0, |c| (c & 0x3f) as u64),
    };
    frame * frames
}

/// Ogg's checksum: CRC-32, polynomial 0x04c11db7, not reflected.
fn crc(data: &[u8]) -> u32 {
    data.iter().fold(0u32, |mut c, b| {
        c ^= (*b as u32) << 24;
        for _ in 0..8 {
            c = if c & 0x8000_0000 != 0 { (c << 1) ^ 0x04c1_1db7 } else { c << 1 };
        }
        c
    })
}

/// Appends one Ogg page holding one packet.
fn page(out: &mut Vec<u8>, flags: u8, granule: u64, sequence: u32, packet: &[u8]) -> Result<(), LlmError> {
    // A page takes 255 segments of 255 bytes; Opus packets are far smaller.
    if packet.len() >= 255 * 255 {
        return Err(bad("an Opus packet is too large"));
    }
    let start = out.len();
    out.extend_from_slice(b"OggS\0");
    out.push(flags);
    out.extend_from_slice(&granule.to_le_bytes());
    out.extend_from_slice(&0x6778_7478u32.to_le_bytes()); // the stream's serial number
    out.extend_from_slice(&sequence.to_le_bytes());
    out.extend_from_slice(&[0; 4]); // the checksum, filled in below
    out.push((packet.len() / 255 + 1) as u8);
    out.extend(std::iter::repeat_n(255, packet.len() / 255));
    out.push((packet.len() % 255) as u8);
    out.extend_from_slice(packet);
    let sum = crc(&out[start..]);
    out[start + 22..start + 26].copy_from_slice(&sum.to_le_bytes());
    Ok(())
}

fn webm_to_ogg(bytes: &[u8]) -> Result<Vec<u8>, LlmError> {
    let (head, packets) = webm_opus(bytes).ok_or_else(|| bad("this WebM file has no Opus audio"))?;
    if packets.is_empty() {
        return Err(bad("it has no audio"));
    }
    let mut out = Vec::with_capacity(bytes.len() + packets.len() * 28 + 128);
    page(&mut out, 2, 0, 0, &head)?;
    page(&mut out, 0, 0, 1, b"OpusTags\x02\0\0\0gx\0\0\0\0")?;
    let mut granule = 0;
    for (i, p) in packets.iter().enumerate() {
        granule += opus_samples(p);
        let last = if i + 1 == packets.len() { 4 } else { 0 };
        page(&mut out, last, granule, i as u32 + 2, p)?;
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn element(id: u64, data: &[u8]) -> Vec<u8> {
        let mut out: Vec<u8> = id.to_be_bytes().iter().copied().skip_while(|b| *b == 0).collect();
        out.push(0x01);
        out.extend_from_slice(&(data.len() as u64).to_be_bytes()[1..]);
        out.extend_from_slice(data);
        out
    }

    #[test]
    fn webm_opus_moves_into_ogg() {
        let head = b"OpusHead\x01\x01\x38\x01\x80\xbb\0\0\0\0\0";
        let entry = [element(0xd7, &[1]), element(0x63a2, head)].concat();
        // 20 ms of CELT, twice; the segment and cluster sizes are unknown.
        let block = |t: u8| element(0xa3, &[0x81, 0, t, 0x80, 0xf8, 1, 2, 3]);
        let mut webm = element(0x1a45_dfa3, &element(0x4282, b"webm"));
        webm.extend_from_slice(&[0x18, 0x53, 0x80, 0x67, 0x01, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff]);
        webm.extend(element(0x1654_ae6b, &element(0xae, &entry)));
        webm.extend_from_slice(&[0x1f, 0x43, 0xb6, 0x75, 0xff]);
        webm.extend(block(0));
        webm.extend(block(20));
        let out = for_cohere(&Audio { bytes: webm, media_type: "audio/webm;codecs=opus".into() }).unwrap();
        assert_eq!(out.media_type, "audio/ogg");
        let pages: Vec<usize> = (0..out.bytes.len()).filter(|i| out.bytes[*i..].starts_with(b"OggS")).collect();
        assert_eq!(pages.len(), 4);
        let last = &out.bytes[pages[3]..];
        assert_eq!(last[5], 4);
        assert_eq!(u64::from_le_bytes(last[6..14].try_into().unwrap()), 1920);
        assert!(out.bytes.ends_with(&[0xf8, 1, 2, 3]));
    }

    #[test]
    fn what_cohere_reads_is_left_alone() {
        let a = Audio { bytes: wav(16000, &[0, 0]), media_type: "audio/wav".into() };
        assert_eq!(for_cohere(&a).unwrap().bytes, a.bytes);
        assert!(for_cohere(&Audio { bytes: b"\0\0\0\x18ftypmp42".to_vec(), media_type: "audio/mp4".into() }).is_err());
    }
}

#[cfg(test)]
mod files {
    /// `GX_AUDIO=a.m4a:b.webm cargo test -p gx-llm converts_files -- --ignored` writes
    /// each as `<file>.converted`, to check with a player.
    #[test]
    #[ignore]
    fn converts_files() {
        for f in std::env::var("GX_AUDIO").expect("GX_AUDIO").split(':') {
            let audio = crate::Audio { bytes: std::fs::read(f).unwrap(), media_type: String::new() };
            let out = super::for_cohere(&audio).unwrap();
            std::fs::write(format!("{f}.converted"), out.bytes).unwrap();
        }
    }
}
