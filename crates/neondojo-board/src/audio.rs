//! Native game sound effects backed by `rodio` 0.21 with pre-decoded embedded
//! PCM WAV recordings from `assets/play-sounds/`.
//!
//! Playback runs on a dedicated audio worker thread using a single sequential
//! `rodio::Sink` at fixed `0.8` gain so multi-step cues (e.g. bot roll → hit →
//! move) play end-to-end without overlap, clear immediately on mute or window
//! deactivation, and degrade to a silent no-op when no audio output device is
//! available (such as headless CI).

use anyhow::{Context, Result};
use rodio::{Decoder, OutputStreamBuilder, Sink, Source};
use std::io::Cursor;
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicU64, Ordering},
    mpsc::{self, Sender},
};
use std::time::Duration;

/// Default playback volume for board sound effects.
pub const DEFAULT_PLAY_SOUND_VOLUME: f32 = 0.8;

const CHECKER_MOVE_WAV: &[u8] = include_bytes!("../assets/play-sounds/checker-move.wav");
const ROLLING_DICE_WAV: &[u8] = include_bytes!("../assets/play-sounds/rolling-dice.wav");
const CHECKER_HIT_WAV: &[u8] = include_bytes!("../assets/play-sounds/checker-hit.wav");
const CUBE_DOUBLE_WAV: &[u8] = include_bytes!("../assets/play-sounds/cube-double.wav");

/// One matched roll and checker recording. The ID is also the local preference key.
pub struct SoundPair {
    pub id: &'static str,
    roll: &'static [u8],
    movement: &'static [u8],
}

macro_rules! pair {
    ($id:literal) => {
        SoundPair {
            id: $id,
            roll: include_bytes!(concat!("../assets/play-sounds/pairs/", $id, "/roll.wav")),
            movement: include_bytes!(concat!("../assets/play-sounds/pairs/", $id, "/move.wav")),
        }
    };
}

impl SoundPair {
    pub const ORIGINAL: Self = Self {
        id: "original",
        roll: ROLLING_DICE_WAV,
        movement: CHECKER_MOVE_WAV,
    };

    pub const ALL: &'static [Self] = &[
        Self::ORIGINAL,
        pair!("esche"),
        pair!("walnuss"),
        pair!("filz"),
        pair!("turnier"),
        pair!("wuerfelbecher"),
        pair!("blitz"),
        pair!("acryl"),
        pair!("leder"),
        pair!("bakelit"),
        pair!("spielsaal"),
    ];

    pub fn by_id(id: &str) -> &'static Self {
        Self::ALL
            .iter()
            .find(|pair| pair.id == id)
            .unwrap_or(&Self::ORIGINAL)
    }

    const fn wav_bytes(&self, kind: PlaySoundKind) -> &'static [u8] {
        match kind {
            PlaySoundKind::Move | PlaySoundKind::BearOff => self.movement,
            PlaySoundKind::Roll => self.roll,
            PlaySoundKind::Hit => CHECKER_HIT_WAV,
            PlaySoundKind::Cube => CUBE_DOUBLE_WAV,
        }
    }
}

/// Logical play sound cues.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PlaySoundKind {
    Move,
    Roll,
    Hit,
    BearOff,
    Cube,
}

impl PlaySoundKind {
    /// Returns the embedded canonical PCM WAV bytes for this cue.
    ///
    /// Normal checker moves and bear-offs share `checker-move.wav`.
    pub const fn wav_bytes(self) -> &'static [u8] {
        SoundPair::ORIGINAL.wav_bytes(self)
    }
}

/// Zero-copy `rodio::Source` backed by a shared `Arc<[f32]>` PCM buffer.
///
/// Cloning or creating a source for a sound cue only bumps the `Arc` reference
/// count instead of copying the decoded PCM samples.
#[derive(Clone, Debug)]
pub struct ArcSamplesSource {
    samples: Arc<[f32]>,
    index: usize,
    channels: u16,
    sample_rate: u32,
}

impl ArcSamplesSource {
    /// Returns a reference to the shared PCM buffer backing this source.
    pub fn samples(&self) -> &Arc<[f32]> {
        &self.samples
    }
}

impl Iterator for ArcSamplesSource {
    type Item = f32;

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        let sample = *self.samples.get(self.index)?;
        self.index += 1;
        Some(sample)
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        let remaining = self.samples.len().saturating_sub(self.index);
        (remaining, Some(remaining))
    }
}

impl ExactSizeIterator for ArcSamplesSource {}

impl Source for ArcSamplesSource {
    fn current_span_len(&self) -> Option<usize> {
        None
    }

    fn channels(&self) -> u16 {
        self.channels
    }

    fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    fn total_duration(&self) -> Option<Duration> {
        if self.channels == 0 || self.sample_rate == 0 {
            return None;
        }
        let frames = self.samples.len() as u64 / u64::from(self.channels);
        let nanos = frames
            .saturating_mul(1_000_000_000)
            .checked_div(u64::from(self.sample_rate))?;
        Some(Duration::from_nanos(nanos))
    }
}

/// Pre-decoded mono/multi-channel floating-point PCM buffer ready for zero-copy
/// playback through [`ArcSamplesSource`].
#[derive(Clone, Debug)]
pub struct DecodedClip {
    pub samples: Arc<[f32]>,
    pub sample_rate: u32,
    pub channels: u16,
}

impl DecodedClip {
    /// Number of interleaved sample frames in this clip.
    pub fn frame_count(&self) -> usize {
        if self.channels == 0 {
            0
        } else {
            self.samples.len() / usize::from(self.channels)
        }
    }

    /// Root-mean-square amplitude across all decoded samples.
    pub fn rms(&self) -> f64 {
        if self.samples.is_empty() {
            return 0.0;
        }
        let energy: f64 = self
            .samples
            .iter()
            .map(|&s| f64::from(s) * f64::from(s))
            .sum();
        (energy / self.samples.len() as f64).sqrt()
    }

    /// Creates a zero-copy `rodio::Source` sharing this clip's `Arc<[f32]>`.
    pub fn to_source(&self) -> ArcSamplesSource {
        ArcSamplesSource {
            samples: Arc::clone(&self.samples),
            index: 0,
            channels: self.channels,
            sample_rate: self.sample_rate,
        }
    }
}

/// Decodes a default game sound.
pub fn decode_embedded_wav(kind: PlaySoundKind) -> Result<DecodedClip> {
    decode_sound(&SoundPair::ORIGINAL, kind)
}

fn decode_sound(pair: &SoundPair, kind: PlaySoundKind) -> Result<DecodedClip> {
    let decoder = Decoder::new_wav(Cursor::new(pair.wav_bytes(kind)))
        .with_context(|| format!("decode embedded WAV for {} {kind:?}", pair.id))?;
    let channels = decoder.channels();
    let sample_rate = decoder.sample_rate();
    let samples: Vec<f32> = decoder.collect();
    Ok(DecodedClip {
        samples: Arc::from(samples),
        sample_rate,
        channels,
    })
}

/// Classifies the sound cue for a single checker step on `board`.
pub fn checker_sound(board: &[i32; 26], to: i32, player: u8) -> PlaySoundKind {
    if to == -1 || to == 26 {
        return PlaySoundKind::BearOff;
    }
    if (1..=24).contains(&to) {
        let opponent = if player == 0 { -1 } else { 1 };
        if board[to as usize] == opponent {
            return PlaySoundKind::Hit;
        }
    }
    PlaySoundKind::Move
}

#[derive(Clone, Debug)]
struct DecodedBank {
    move_clip: DecodedClip,
    roll_clip: DecodedClip,
    hit_clip: DecodedClip,
    cube_clip: DecodedClip,
}

impl DecodedBank {
    fn load(pair: &SoundPair) -> Result<Self> {
        Ok(Self {
            move_clip: decode_sound(pair, PlaySoundKind::Move)?,
            roll_clip: decode_sound(pair, PlaySoundKind::Roll)?,
            hit_clip: decode_embedded_wav(PlaySoundKind::Hit)?,
            cube_clip: decode_embedded_wav(PlaySoundKind::Cube)?,
        })
    }

    fn clip(&self, kind: PlaySoundKind) -> &DecodedClip {
        match kind {
            PlaySoundKind::Move | PlaySoundKind::BearOff => &self.move_clip,
            PlaySoundKind::Roll => &self.roll_clip,
            PlaySoundKind::Hit => &self.hit_clip,
            PlaySoundKind::Cube => &self.cube_clip,
        }
    }

    /// Match the audition sequence, with the two checker attacks 200 ms apart.
    fn preview(&self) -> rodio::buffer::SamplesBuffer {
        let roll = &self.roll_clip;
        let step = &self.move_clip;
        let frames = |ms: usize| roll.sample_rate as usize * ms / 1000;
        let first = roll.frame_count() + frames(145);
        let second = first + frames(200);
        let channels = usize::from(roll.channels);
        let mut samples = Vec::with_capacity(second * channels + step.samples.len());
        samples.extend_from_slice(&roll.samples);
        for start in [first, second] {
            samples.resize(start * channels, 0.0);
            samples.extend_from_slice(&step.samples);
        }
        rodio::buffer::SamplesBuffer::new(roll.channels, roll.sample_rate, samples)
    }
}

enum Playback {
    Game(Vec<PlaySoundKind>),
    Preview,
}

enum AudioCommand {
    Play {
        generation: u64,
        pair: &'static SoundPair,
        playback: Playback,
    },
    Clear,
    SetVolume(f32),
    Shutdown,
}

struct AudioFlags {
    enabled: AtomicBool,
    window_active: AtomicBool,
    generation: AtomicU64,
    worker_alive: AtomicBool,
}

struct AudioController {
    flags: Arc<AudioFlags>,
    tx: Option<Sender<AudioCommand>>,
}

impl Drop for AudioController {
    fn drop(&mut self) {
        if let Some(tx) = self.tx.take() {
            let _ = tx.send(AudioCommand::Shutdown);
        }
    }
}

/// Thread-safe handle to NeonDojo's native play-sound engine.
///
/// Cloning is cheap (`Arc`). Dropping the last handle closes the command channel
/// and shuts down the background audio worker cleanly.
#[derive(Clone)]
pub struct PlayAudioEngine {
    controller: Arc<AudioController>,
}

impl PlayAudioEngine {
    /// Starts the audio worker thread. Embedded WAV clips are decoded lazily
    /// on the worker thread so calling `new` never blocks the main thread.
    ///
    /// Never fails if audio hardware is unavailable; playback silently no-ops.
    pub fn new(enabled: bool) -> Self {
        let (tx, rx) = mpsc::channel::<AudioCommand>();
        let flags = Arc::new(AudioFlags {
            enabled: AtomicBool::new(enabled),
            window_active: AtomicBool::new(true),
            generation: AtomicU64::new(0),
            worker_alive: AtomicBool::new(true),
        });
        let worker_flags = Arc::clone(&flags);

        let spawn_result = std::thread::Builder::new()
            .name("neondojo-audio".to_string())
            .spawn(move || {
                audio_worker_loop(rx, &worker_flags);
                worker_flags.worker_alive.store(false, Ordering::Release);
            });

        if let Err(err) = spawn_result {
            tracing::warn!("failed to spawn audio worker thread: {err}");
            return Self::silent(enabled);
        }

        Self {
            controller: Arc::new(AudioController {
                flags,
                tx: Some(tx),
            }),
        }
    }

    /// Creates a silent no-op engine useful for headless tests and environments
    /// where opening CoreAudio output is unwanted.
    pub fn silent(enabled: bool) -> Self {
        Self {
            controller: Arc::new(AudioController {
                flags: Arc::new(AudioFlags {
                    enabled: AtomicBool::new(enabled),
                    window_active: AtomicBool::new(true),
                    generation: AtomicU64::new(0),
                    worker_alive: AtomicBool::new(false),
                }),
                tx: None,
            }),
        }
    }

    /// Returns whether game sounds are currently enabled.
    pub fn is_enabled(&self) -> bool {
        self.controller.flags.enabled.load(Ordering::Acquire)
    }

    /// Enables or disables game sounds immediately. Disabling increments the
    /// generation counter and clears any queued audio immediately.
    pub fn set_enabled(&self, enabled: bool) {
        self.controller
            .flags
            .enabled
            .store(enabled, Ordering::Release);
        if !enabled {
            self.stop();
        }
    }

    /// Tracks whether the Play workspace / window is currently visible/active.
    /// Deactivation immediately stops and clears queued cues.
    pub fn set_window_active(&self, active: bool) {
        self.controller
            .flags
            .window_active
            .store(active, Ordering::Release);
        if !active {
            self.stop();
        }
    }

    /// Returns the current cancellation generation counter.
    pub fn generation(&self) -> u64 {
        self.controller.flags.generation.load(Ordering::Acquire)
    }

    /// Queues one or more sounds sequentially at `DEFAULT_PLAY_SOUND_VOLUME`.
    pub fn play(&self, sounds: &[PlaySoundKind]) {
        self.play_with_pair(&SoundPair::ORIGINAL, sounds);
    }

    pub fn play_with_pair(&self, pair: &'static SoundPair, sounds: &[PlaySoundKind]) {
        if !sounds.is_empty() {
            self.enqueue(pair, Playback::Game(sounds.to_vec()));
        }
    }

    /// Replace the previous audition instead of queueing previews behind each other.
    pub fn preview(&self, pair: &'static SoundPair) {
        self.stop();
        self.enqueue(pair, Playback::Preview);
    }

    fn enqueue(&self, pair: &'static SoundPair, playback: Playback) {
        if !self.controller.flags.enabled.load(Ordering::Acquire)
            || !self.controller.flags.window_active.load(Ordering::Acquire)
        {
            return;
        }
        if let Some(tx) = &self.controller.tx {
            let generation = self.controller.flags.generation.load(Ordering::Acquire);
            let _ = tx.send(AudioCommand::Play {
                generation,
                pair,
                playback,
            });
        }
    }

    /// Convenience helper for playing a single sound cue.
    pub fn play_one(&self, sound: PlaySoundKind) {
        self.play(&[sound]);
    }

    /// Immediately stops playback and discards any queued sounds.
    pub fn stop(&self) {
        self.controller
            .flags
            .generation
            .fetch_add(1, Ordering::AcqRel);
        if let Some(tx) = &self.controller.tx {
            let _ = tx.send(AudioCommand::Clear);
        }
    }

    /// Updates playback volume (clamped to `0.0..=1.0`).
    pub fn set_volume(&self, volume: f32) {
        if let Some(tx) = &self.controller.tx {
            let _ = tx.send(AudioCommand::SetVolume(volume.clamp(0.0, 1.0)));
        }
    }
}

fn audio_worker_loop(rx: mpsc::Receiver<AudioCommand>, flags: &AudioFlags) {
    // Decode embedded WAV clips and open the default output lazily on first
    // Play so idle launches and muted sessions never touch CoreAudio or decode
    // WAVs on the main thread.
    let mut bank = None;
    let mut loaded_pair = None;
    let mut output: Option<(rodio::OutputStream, Sink)> = None;
    let mut output_failed = false;
    let mut volume = DEFAULT_PLAY_SOUND_VOLUME;

    while let Ok(cmd) = rx.recv() {
        match cmd {
            AudioCommand::Shutdown => {
                if let Some((_, sink)) = output.take() {
                    sink.stop();
                }
                break;
            }
            AudioCommand::Clear => {
                if let Some((_, sink)) = &output {
                    sink.clear();
                }
            }
            AudioCommand::SetVolume(v) => {
                volume = v;
                if let Some((_, sink)) = &output {
                    sink.set_volume(volume);
                }
            }
            AudioCommand::Play {
                generation,
                pair,
                playback,
            } => {
                if generation != flags.generation.load(Ordering::Acquire)
                    || !flags.enabled.load(Ordering::Acquire)
                    || !flags.window_active.load(Ordering::Acquire)
                {
                    continue;
                }
                if loaded_pair != Some(pair.id) {
                    loaded_pair = Some(pair.id);
                    bank = DecodedBank::load(pair)
                        .inspect_err(|err| {
                            tracing::warn!("embedded play sounds failed to decode: {err:#}")
                        })
                        .ok();
                }
                let Some(decoded_bank) = bank.as_ref() else {
                    continue;
                };
                if output.is_none() && !output_failed {
                    match OutputStreamBuilder::open_default_stream() {
                        Ok(mut stream) => {
                            stream.log_on_drop(false);
                            let sink = Sink::connect_new(stream.mixer());
                            sink.set_volume(volume);
                            output = Some((stream, sink));
                        }
                        Err(err) => {
                            tracing::debug!("play audio unavailable (silent fallback): {err}");
                            output_failed = true;
                        }
                    }
                }
                if let Some((_, sink)) = &output {
                    if generation != flags.generation.load(Ordering::Acquire) {
                        continue;
                    }
                    match playback {
                        Playback::Preview => sink.append(decoded_bank.preview()),
                        Playback::Game(sounds) => {
                            for kind in sounds {
                                sink.append(decoded_bank.clip(kind).to_source());
                            }
                        }
                    }
                    sink.play();
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_wav_clips_match_canonical_rates_frames_and_energy() {
        let expected = [
            (PlaySoundKind::Move, 2, 44_100, 4_410),
            (PlaySoundKind::Roll, 2, 44_100, 73_077),
            (PlaySoundKind::Hit, 1, 22_000, 1_123),
            (PlaySoundKind::Cube, 1, 8_012, 1_238),
            (PlaySoundKind::BearOff, 2, 44_100, 4_410),
        ];

        for (kind, channels, rate, frames) in expected {
            let clip = decode_embedded_wav(kind).expect("embedded wav decodes");
            assert_eq!(clip.channels, channels, "{kind:?} channel count mismatch");
            assert_eq!(clip.sample_rate, rate, "{kind:?} sample rate mismatch");
            assert_eq!(clip.frame_count(), frames, "{kind:?} frame count mismatch");
            assert!(
                clip.rms() > 0.005,
                "{kind:?} RMS energy too low: {}",
                clip.rms()
            );
        }
    }

    #[test]
    fn preview_uses_the_same_roll_and_moves_as_play_for_every_pair() {
        let mut ids = std::collections::HashSet::new();
        let mut moves = std::collections::HashSet::new();
        let mut rolls = std::collections::HashSet::new();
        assert_eq!(SoundPair::ALL.len(), 11);
        for pair in SoundPair::ALL {
            assert!(ids.insert(pair.id));
            assert!(moves.insert(pair.movement));
            assert!(rolls.insert(pair.roll));
            let bank = DecodedBank::load(SoundPair::by_id(pair.id)).unwrap();
            let roll = bank.clip(PlaySoundKind::Roll);
            let step = bank.clip(PlaySoundKind::Move);
            for clip in [roll, step] {
                assert_eq!((clip.channels, clip.sample_rate), (2, 44_100));
                assert!(clip.rms() > 0.005);
            }
            assert!(std::ptr::eq(step, bank.clip(PlaySoundKind::BearOff)));
            assert_eq!(pair.wav_bytes(PlaySoundKind::Hit), CHECKER_HIT_WAV);
            assert_eq!(pair.wav_bytes(PlaySoundKind::Cube), CUBE_DOUBLE_WAV);
            let preview: Vec<_> = bank.preview().collect();
            let first = roll.samples.len() + 6_394 * 2;
            let second = first + 8_820 * 2;
            assert_eq!(&preview[..roll.samples.len()], &*roll.samples);
            assert_eq!(&preview[first..first + step.samples.len()], &*step.samples);
            assert_eq!(&preview[second..], &*step.samples);
        }
    }

    #[test]
    fn bear_off_reuses_checker_move_bytes() {
        assert_eq!(
            PlaySoundKind::BearOff.wav_bytes(),
            PlaySoundKind::Move.wav_bytes()
        );
    }

    #[test]
    fn checker_sound_distinguishes_move_hit_and_bear_off() {
        let mut board = [0i32; 26];
        board[4] = -1;
        board[21] = 1;
        assert_eq!(checker_sound(&board, 5, 0), PlaySoundKind::Move);
        assert_eq!(checker_sound(&board, 4, 0), PlaySoundKind::Hit);
        assert_eq!(checker_sound(&board, -1, 0), PlaySoundKind::BearOff);
        assert_eq!(checker_sound(&board, 21, 1), PlaySoundKind::Hit);
        assert_eq!(checker_sound(&board, 26, 1), PlaySoundKind::BearOff);
        assert_eq!(checker_sound(&board, 21, 0), PlaySoundKind::Move);
    }

    #[test]
    fn silent_engine_tracks_enable_and_generation_without_panicking() {
        let engine = PlayAudioEngine::silent(true);
        assert!(engine.is_enabled());
        let gen0 = engine.generation();
        engine.play(&[PlaySoundKind::Roll, PlaySoundKind::Move]);
        assert_eq!(engine.generation(), gen0);
        engine.set_enabled(false);
        assert!(!engine.is_enabled());
        assert_eq!(engine.generation(), gen0 + 1);
        engine.set_window_active(false);
        assert_eq!(engine.generation(), gen0 + 2);
    }

    #[test]
    fn to_source_is_zero_copy_over_shared_arc_samples() {
        let clip = decode_embedded_wav(PlaySoundKind::Move).expect("move wav decodes");
        let s1 = clip.to_source();
        let s2 = clip.to_source();

        assert!(
            Arc::ptr_eq(s1.samples(), &clip.samples),
            "source must share the clip's Arc<[f32]> without copying"
        );
        assert!(
            Arc::ptr_eq(s1.samples(), s2.samples()),
            "repeated cues must share the exact same Arc<[f32]> backing allocation"
        );
        assert_eq!(s1.channels(), clip.channels);
        assert_eq!(s1.sample_rate(), clip.sample_rate);
        assert_eq!(s1.len(), clip.samples.len());
        assert!(s1.total_duration().is_some());

        let collected: Vec<f32> = s1.collect();
        assert_eq!(collected.as_slice(), clip.samples.as_ref());
    }

    #[test]
    fn dropping_last_engine_handle_exits_audio_worker_within_100ms() {
        let engine = PlayAudioEngine::new(false);
        let flags = Arc::clone(&engine.controller.flags);
        assert!(flags.worker_alive.load(Ordering::Acquire));

        let clone = engine.clone();
        drop(engine);
        assert!(
            flags.worker_alive.load(Ordering::Acquire),
            "worker must stay alive while another handle exists"
        );

        drop(clone);
        let deadline = std::time::Instant::now() + std::time::Duration::from_millis(100);
        while flags.worker_alive.load(Ordering::Acquire) && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        assert!(
            !flags.worker_alive.load(Ordering::Acquire),
            "audio worker thread must exit within 100 ms after dropping the last PlayAudioEngine"
        );
    }
}
