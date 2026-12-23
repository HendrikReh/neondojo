//! Anki numbers sound references independently on the question and answer.
//! FrontSide carries the already-numbered question markers onto the answer.
use super::{flashcards::Side, template};
use anyhow::{Result, ensure};
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::sync::LazyLock;

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct CardAudio {
    pub question: Vec<String>,
    pub answer: Vec<String>,
}

impl CardAudio {
    pub(super) fn is_empty(&self) -> bool {
        self.question.is_empty() && self.answer.is_empty()
    }
}

#[derive(Debug, Serialize)]
pub struct FaceAudio {
    #[serde(flatten)]
    pub clips: CardAudio,
    pub side: Side,
}

impl FaceAudio {
    pub(super) fn for_side(mut clips: CardAudio, side: Side) -> Option<Self> {
        if side == Side::Front {
            clips.answer.clear();
        }
        (!clips.is_empty()).then_some(Self { clips, side })
    }

    pub fn autoplay(&self) -> &[String] {
        match self.side {
            Side::Front => &self.clips.question,
            Side::Back => &self.clips.answer,
        }
    }
}

static SOUND: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\[sound:([^\]]+)\]").expect("valid pattern"));

pub(super) fn extract(html: String, prefix: char, clips: &mut Vec<String>) -> Result<String> {
    if !html.contains("[sound:") {
        return Ok(html);
    }
    let mut rendered = String::new();
    let mut end = 0;
    for c in SOUND.captures_iter(&html) {
        let marker = c.get_match();
        let name = template::decode_entities(&c[1]);
        ensure!(
            super::valid_media_name(&name),
            "Invalid Anki sound filename"
        );
        template::append(&mut rendered, &html[end..marker.start()])?;
        template::append(
            &mut rendered,
            &format!("[anki:play:{prefix}:{}]", clips.len()),
        )?;
        clips.push(name);
        end = marker.end();
    }
    template::append(&mut rendered, &html[end..])?;
    Ok(rendered)
}

/// Recognize audio containers from their bytes, using the same media limits as images.
pub(super) fn mime(bytes: &[u8]) -> Option<&'static str> {
    match bytes {
        [
            b'R',
            b'I',
            b'F',
            b'F',
            _,
            _,
            _,
            _,
            b'W',
            b'A',
            b'V',
            b'E',
            ..,
        ] => Some("audio/wav"),
        [
            b'F',
            b'O',
            b'R',
            b'M',
            _,
            _,
            _,
            _,
            b'A',
            b'I',
            b'F',
            b'F' | b'C',
            ..,
        ] => Some("audio/aiff"),
        [b'f', b'L', b'a', b'C', ..] => Some("audio/flac"),
        [b'I', b'D', b'3', 2..=4, _, _, _, _, _, _, ..] => Some("audio/mpeg"),
        [0xff, b, c, _, ..]
            if b & 0xe0 == 0xe0
                && b & 0x18 != 0x08
                && b & 0x06 != 0
                && c & 0xf0 != 0xf0
                && c & 0x0c != 0x0c =>
        {
            Some("audio/mpeg")
        }
        [0xff, b, _, _, _, _, _, ..] if b & 0xf6 == 0xf0 => Some("audio/aac"),
        [
            _,
            _,
            _,
            _,
            b'f',
            b't',
            b'y',
            b'p',
            b'M',
            b'4',
            b'A' | b'B',
            b' ',
            ..,
        ] => Some("audio/mp4"),
        _ if bytes.starts_with(b"OggS\0") => {
            let packet = bytes.get(27 + usize::from(*bytes.get(26)?)..)?;
            (packet.starts_with(b"OpusHead") || packet.starts_with(b"\x01vorbis"))
                .then_some("audio/ogg")
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn inline_sounds_are_ordered_and_stay_inside_the_package() -> Result<()> {
        let mut clips = Vec::new();
        assert_eq!(
            extract(
                "q[sound:a&amp;b.wav][sound:a&amp;b.wav]".into(),
                'q',
                &mut clips
            )?,
            "q[anki:play:q:0][anki:play:q:1]"
        );
        assert_eq!(clips, ["a&b.wav", "a&b.wav"]);
        for name in [
            "../outside.wav",
            "https://example.test/clip.mp3",
            "..",
            "a\\b.wav",
        ] {
            assert!(extract(format!("[sound:{name}]"), 'q', &mut Vec::new()).is_err());
        }
        Ok(())
    }

    #[test]
    fn audio_media_is_identified_from_its_contents() {
        for (prefix, mime) in [
            (b"RIFF....WAVE".as_slice(), "audio/wav"),
            (b"fLaC", "audio/flac"),
            (b"FORM....AIFF", "audio/aiff"),
            (b"....ftypM4A ", "audio/mp4"),
            (b"ID3\x04\x00\x00\x00\x00\x00\x00", "audio/mpeg"),
            (b"\xff\xfb\x90\xc0", "audio/mpeg"),
            (b"\xff\xf1\x50\x80\x00\x1f\xfc", "audio/aac"),
        ] {
            assert_eq!(super::mime(prefix), Some(mime));
        }
        let mut ogg = b"OggS\0".to_vec();
        ogg.resize(26, 0);
        ogg.extend_from_slice(b"\x01\x08OpusHead");
        assert_eq!(mime(&ogg), Some("audio/ogg"));
        for invalid in [b"RIFF....WEBP".as_slice(), b"OggS", b"ID3", b"not an mp3"] {
            assert_eq!(mime(invalid), None);
        }
    }
}
