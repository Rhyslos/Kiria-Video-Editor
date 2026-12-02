//! Mixing the timeline's sound: every audible clip at a moment, summed.
//!
//! Tracks that are muted, or not soloed while another track is, are silent.
//! Each clip's own sound (volume, pan, fades) applies, then its track's
//! volume, then the master's. Decoders stay open per file and stream and
//! only seek on a real jump: when the next stretch isn't the same clip
//! carrying on from where the last one stopped, nor a clip starting where
//! the decoder is (to the sample). Rounding never makes it seek: the
//! decoder counts samples exactly (`media::audio`), and a clip that carries
//! on is known by itself, not by comparing times.
//!
//! A clip playing a nested timeline hears that timeline as it sounds opened:
//! its tracks' effects, volume and pan, lines and its master, mixed by a
//! real-time mixer of its own run offline here (on the feeder's thread,
//! never in the sound card's callback; [`OfflineMix::nested`]), then the
//! clip's own sound as for a file.
//!
//! **A sample that is not a number** (NaN or infinity, from a damaged
//! recording) leaves [`Mixer::mix_track`] as 0 and is counted
//! ([`Mixer::take_replaced`]). Every sound that reaches an effect comes
//! from there: the feeder's rings for playback and export, a nested
//! timeline's own feeder, the clarity check's strips and the noise a track
//! learns. Once inside a filter, compressor or limiter it would stay in its
//! state and silence or poison the track, or the whole mix, until the
//! sound started again. A finite sample is never changed.

use crate::offline::OfflineMix;
use media::AudioDecoder;
use media::audio::CHANNELS;
use project::{Clip, ClipId, MediaId, MediaRef, Project, Sequence, SequenceId, Sound, Speed, Time, Track};
use std::f64::consts::FRAC_PI_2;

/// How far ahead of a ramped clip's decoder its next sample may be and
/// still be read on to rather than jumped to (seconds).
const SEEK_SLACK: f64 = 0.005;
/// How many files and streams keep an open decoder.
const OPEN_DECODERS: usize = 16;
/// How many nested timelines (by timeline and rate) keep their mixer.
const OPEN_NESTED: usize = 4;

pub struct Mixer {
    rate: u32,
    /// Open decoders by file, stream and the rate they read at (a clip at
    /// another speed reads its file at another rate).
    decoders: Vec<Open>,
    scratch: Vec<f32>,
    /// Files that failed to open, so the log isn't flooded.
    failed: Vec<Key>,
    /// What ramped clips read last, to carry on from (see `Mixer::ramped`),
    /// most recent first.
    carries: Vec<Carry>,
    /// The file's samples a ramped clip reads, kept between calls.
    ramp_read: Vec<f32>,
    /// Nested timelines being mixed, most recent first.
    nested: Vec<Nested>,
    /// How many nested timelines' mixers were made (each a real jump).
    made: u64,
    /// How many timelines deep this mixer is: 0 for the timeline played.
    depth: usize,
    /// Samples `mix_track` gave out as 0 because they were NaN or infinite,
    /// not yet taken.
    replaced: u64,
    /// The lane of the clip being read (see [`Key`]): it changes at every
    /// crossfade along a track, so the clips either side of one never
    /// share a decoder.
    lane: u8,
    /// Clips' own EQ and clean-up as they run (`crate::clip_fx`).
    chains: crate::clip_fx::Chains,
    /// Reverse reverb swells worked out, most recent first.
    swells: Vec<(SwellKey, std::sync::Arc<[f32]>)>,
}

/// A clip's swell is worked out again only when what it is made from
/// changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct SwellKey {
    clip: ClipId,
    media: MediaId,
    stream: u32,
    source_in: Time,
    speed: Speed,
    swell: project::clip_fx::Swell,
}

/// How many clips keep their swell.
const KEPT_SWELLS: usize = 8;

/// The decoder lane a swell's opening is read on, apart from the clip's own
/// (lanes 0 and 1) so reading it never makes the clip jump.
const SWELL_LANE: u8 = 2;

/// A decoder's file, stream, the rate it reads at (a clip at another speed
/// reads its file at another rate) and its lane: the two clips either side
/// of a crossfade sound at once, so they read on decoders of their own
/// even when they play one file.
type Key = (MediaId, u32, u32, u8);

/// A nested timeline's own mixer and where it is.
struct Nested {
    sequence: SequenceId,
    /// The rate it is mixed at: a clip at another speed mixes its timeline
    /// faster or slower, tape-style (a ramped one at this mixer's own rate,
    /// read as a ramped file is).
    rate: u32,
    mix: OfflineMix,
    /// The timeline's sample (at `rate`) the next frame taken is.
    next: i64,
    /// What it last mixed for, when that was a clip without a ramp.
    follows: Option<Follows>,
    /// The two frames before `next` (the last `kept` of them taken), for a
    /// ramp's steps between two calls: read up to a sample past where it is
    /// for the step after, a ramp goes on from one or two samples back.
    last: [f32; 2 * CHANNELS],
    kept: usize,
}

/// A decoder kept open, most recently used first.
struct Open {
    key: Key,
    decoder: AudioDecoder,
    /// The clip it last read for, if it read for one without a ramp.
    follows: Option<Follows>,
}

/// What a decoder last read for: a clip as it was then, and the sample on
/// the timeline (at the mixer's rate) its next stretch starts at. The same
/// clip, unchanged, asking for that sample carries on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Follows {
    clip: ClipId,
    start: Time,
    source_in: Time,
    speed: Speed,
    next: i64,
}

/// Where a ramped clip's reading stopped: its decoder's next sample (in
/// samples from the file's start) and the sample before it.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Carry {
    clip: ClipId,
    key: Key,
    next: i64,
    last: [f32; CHANNELS],
}

impl std::fmt::Debug for Mixer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "Mixer({} Hz, {} open, {} nested mixers made)",
            self.rate,
            self.decoders.len(),
            self.made
        )
    }
}

impl Mixer {
    /// A mixer producing interleaved stereo at `rate` samples per second.
    pub fn new(rate: u32) -> Mixer {
        Mixer::at_depth(rate, 0)
    }

    /// A mixer for a timeline `depth` timelines deep.
    pub(crate) fn at_depth(rate: u32, depth: usize) -> Mixer {
        Mixer {
            rate,
            decoders: Vec::new(),
            scratch: Vec::new(),
            failed: Vec::new(),
            carries: Vec::new(),
            ramp_read: Vec::new(),
            nested: Vec::new(),
            made: 0,
            depth,
            replaced: 0,
            lane: 0,
            chains: Default::default(),
            swells: Vec::new(),
        }
    }

    pub fn rate(&self) -> u32 {
        self.rate
    }

    /// Fills `out` (interleaved stereo) with the timeline's sound from
    /// `start` seconds on. Gaps and silent tracks give zeros.
    pub fn mix(&mut self, project: &Project, sequence: &Sequence, start: f64, out: &mut [f32]) {
        out.fill(0.0);
        let soloing = sequence.audio_tracks.iter().any(|t| t.solo);
        for track in &sequence.audio_tracks {
            if track.muted || (soloing && !track.solo) {
                continue;
            }
            let gain = 10f32.powf(track.gain_db / 20.0);
            self.add_track(project, track, start, gain, out);
        }
        if sequence.master_gain_db != 0.0 {
            let master = 10f32.powf(sequence.master_gain_db / 20.0);
            for s in out.iter_mut() {
                *s *= master;
            }
        }
    }

    /// Fills `out` (interleaved stereo) with one track's clips from `start`
    /// seconds on, before anything the track itself does (its volume, mute,
    /// solo and effects are the real-time mixer's, `crates/audio`). The
    /// feeder calls this for each track; summed with the track's and the
    /// master's volume it is exactly what [`Mixer::mix`] makes. A sample
    /// that would be NaN or infinite (a damaged recording) is 0 instead and
    /// counted for [`Mixer::take_replaced`]; finite ones are untouched.
    pub fn mix_track(&mut self, project: &Project, track: &Track, start: f64, out: &mut [f32]) {
        out.fill(0.0);
        self.add_track(project, track, start, 1.0, out);
        self.replaced += only_numbers(out);
    }

    /// Samples [`Mixer::mix_track`] gave out as 0 since last asked because
    /// they were NaN or infinite (a damaged recording): for the log.
    pub fn take_replaced(&mut self) -> u64 {
        std::mem::take(&mut self.replaced)
    }

    /// Adds a track's clips, times `gain`, to `out` from `start` seconds on.
    /// A clip either side of a crossfade sounds past its edge while the
    /// crossfade lasts (its file read on, or silent before its start), by
    /// the crossfade's levels.
    fn add_track(&mut self, project: &Project, track: &Track, start: f64, gain: f32, out: &mut [f32]) {
        let frames = out.len() / CHANNELS;
        let rate = f64::from(self.rate);
        let end = start + frames as f64 / rate;
        let mut lane = 0u8;
        for (i, clip) in track.clips.iter().enumerate() {
            let head = crossfade_into(track, clip);
            if head.is_some() {
                lane ^= 1;
            }
            if clip.sound.is_silent() {
                continue;
            }
            if head.is_none() {
                self.add_swell(project, clip, start, gain, out);
            }
            let tail = track
                .clips
                .get(i + 1)
                .and_then(|next| crossfade_into(track, next));
            let (cs, ce) = (clip.start.as_secs_f64(), clip.end().as_secs_f64());
            // Read past its edges only where its file can be: not before
            // the file's start, and not for a ramped clip (it holds).
            let plain = clip.ramp.is_empty() && clip.nested().is_none();
            let earliest = if plain {
                cs - clip.source_in.as_secs_f64() / clip.speed.as_f64().max(1e-6)
            } else {
                cs
            };
            let from_edge = head
                .filter(|_| plain)
                .map_or(cs, |h| h.start.max(earliest).min(cs));
            let to_edge = tail.filter(|_| plain).map_or(ce, |t| t.end.max(ce));
            let (a, b) = (from_edge.max(start), to_edge.min(end));
            if a >= b {
                continue;
            }
            let first = ((a - start) * rate).round() as usize;
            let count = (((b - start) * rate).round() as usize)
                .min(frames)
                .saturating_sub(first);
            if count == 0 {
                continue;
            }
            let mut scratch = std::mem::take(&mut self.scratch);
            scratch.resize(count * CHANNELS, 0.0);
            let from = start + first as f64 / rate;
            self.lane = lane;
            let got = if let Some(inner) = clip.nested() {
                self.nested_sound(project, clip, inner, (a, from), &mut scratch)
            } else if let Some(media) = project.media.get(&clip.media) {
                let moments = moments(clip, head, tail, rate);
                if crate::clip_fx::runs(clip) || moments.any() {
                    self.file_sound_through_fx(clip, media, from, &moments, &mut scratch)
                } else {
                    self.file_sound(clip, media, a, from, &mut scratch)
                }
            } else {
                0
            };
            if let Some(shape) = Shape::of(clip) {
                // Seconds into the clip of the first sample read.
                shape.apply(&mut scratch[..got * CHANNELS], from - cs, rate);
            }
            if !clip.lines.is_empty() {
                apply_lines(clip, &mut scratch[..got * CHANNELS], from, rate);
            }
            if head.is_some() || tail.is_some() {
                crossfaded(&mut scratch[..got * CHANNELS], from, rate, head, tail);
            }
            for (o, s) in out[first * CHANNELS..(first + got) * CHANNELS]
                .iter_mut()
                .zip(&scratch)
            {
                *o += s * gain;
            }
            self.scratch = scratch;
        }
    }

    /// Adds `clip`'s reverse reverb swell, times `gain` and its own volume
    /// and pan, to `out` (from `start` seconds on) where it falls: in the
    /// stretch before the clip, its last sample just before the clip's
    /// first. Placed by whole samples, so it is the same however the
    /// timeline is cut into stretches. Only for a file played at one speed.
    fn add_swell(&mut self, project: &Project, clip: &Clip, start: f64, gain: f32, out: &mut [f32]) {
        let length = clip.fx.swell.length().as_secs_f64();
        if length <= 0.0 || !clip.ramp.is_empty() || clip.nested().is_some() {
            return;
        }
        let rate = f64::from(self.rate);
        let frames = out.len() / CHANNELS;
        let first = (start * rate).round() as i64;
        let begins = (clip.start.as_secs_f64() * rate).round() as i64;
        let before = (length * rate).round() as i64;
        // The stretch's samples the swell is heard in.
        let (from, to) = ((begins - before).max(first), begins.min(first + frames as i64));
        if from >= to {
            return;
        }
        let Some(media) = project.media.get(&clip.media) else {
            return;
        };
        let swell = self.swell_of(clip, media, before as usize);
        let (left, right) = Shape::of(clip).map_or((1.0, 1.0), |s| (s.left, s.right));
        for t in from..to {
            let k = (before - (begins - t)) as usize;
            let i = (t - first) as usize;
            if let (Some(l), Some(r)) = (swell.get(k * CHANNELS), swell.get(k * CHANNELS + 1)) {
                out[i * CHANNELS] += l * left * gain;
                out[i * CHANNELS + 1] += r * right * gain;
            }
        }
    }

    /// `clip`'s swell, `before` sample frames long: kept, or worked out
    /// from its opening read on a lane of its own.
    fn swell_of(&mut self, clip: &Clip, media: &MediaRef, before: usize) -> std::sync::Arc<[f32]> {
        let key = SwellKey {
            clip: clip.id,
            media: clip.media,
            stream: clip.stream,
            source_in: clip.source_in,
            speed: clip.speed,
            swell: clip.fx.swell,
        };
        if let Some(at) = self.swells.iter().position(|(k, _)| *k == key) {
            let kept = self.swells.remove(at);
            let swell = kept.1.clone();
            self.swells.insert(0, kept);
            return swell;
        }
        let opening_frames = (crate::swell::OPENING_SECONDS * f64::from(self.rate)).round() as usize;
        let mut opening = vec![0.0f32; opening_frames * CHANNELS];
        let lane = std::mem::replace(&mut self.lane, SWELL_LANE);
        let cs = clip.start.as_secs_f64();
        let got = self.file_sound(clip, media, cs, cs, &mut opening);
        self.lane = lane;
        opening[got * CHANNELS..].fill(0.0);
        only_numbers(&mut opening);
        let swell: std::sync::Arc<[f32]> = crate::swell::reversed_tail(self.rate, &opening, before).into();
        self.swells.insert(0, (key, swell.clone()));
        self.swells.truncate(KEPT_SWELLS);
        swell
    }

    /// Fills `out` with a file clip's sound from `from` seconds on, through
    /// its own EQ and clean-up (`crate::clip_fx`): read as far ahead as
    /// they delay it, the delay filled first after a jump. Past its file's
    /// end silence goes through, so the clean-up's last samples come out.
    /// Returns the sample frames written (all of `out`).
    fn file_sound_through_fx(
        &mut self,
        clip: &Clip,
        media: &MediaRef,
        from: f64,
        moments: &crate::clip_fx::tape::Moments,
        out: &mut [f32],
    ) -> usize {
        let rate = f64::from(self.rate);
        let at = (from * rate).round() as i64;
        let (mut chain, fresh) = self.chains.take(self.rate, clip, at);
        let ahead = chain.latency() as f64 / rate;
        if fresh && chain.latency() > 0 {
            let mut fill = vec![0f32; chain.latency() * CHANNELS];
            let got = self.file_sound(clip, media, from, from, &mut fill);
            fill[got * CHANNELS..].fill(0.0);
            chain.process(&mut fill);
        }
        let got = self.file_sound(clip, media, from + ahead, from + ahead, out);
        out[got * CHANNELS..].fill(0.0);
        chain.process(out);
        chain.finish(out, at, moments);
        let frames = out.len() / CHANNELS;
        self.chains.put(chain, at + frames as i64);
        frames
    }

    /// Fills `out` with a file clip's sound from `a` seconds on the
    /// timeline (`from` is the same moment brought to a whole sample).
    /// Returns the sample frames written.
    fn file_sound(&mut self, clip: &Clip, media: &MediaRef, a: f64, from: f64, out: &mut [f32]) -> usize {
        let rate = f64::from(self.rate);
        let cs = clip.start.as_secs_f64();
        if clip.ramp.is_empty() {
            // At half speed the file is read at twice the rate, so
            // each second of the timeline plays half a second of it
            // (lower, like tape).
            let speed = clip.speed.as_f64();
            let source = clip.source_in.as_secs_f64() + (a - cs) * speed;
            let read_rate = read_rate(rate, speed);
            let key = (media.id, clip.stream, read_rate, self.lane);
            let wanted = (source.max(0.0) * f64::from(read_rate)).round() as i64;
            let follows = Follows {
                clip: clip.id,
                start: clip.start,
                source_in: clip.source_in,
                speed: clip.speed,
                next: (a * rate).round() as i64,
            };
            let Some(open) = self.open(key, &media.path) else {
                return 0;
            };
            // The same clip carrying on, or one that starts where the
            // decoder is (a clip cut in two): read on. Anything else is a
            // jump. (At another speed the file's place, worked out from the
            // timeline's time, and the samples read part by a fraction of
            // a sample a stretch: carrying on is known by the clip.)
            let carries_on =
                open.follows == Some(follows) || (open.decoder.next_sample() - wanted).abs() <= 1;
            if !carries_on {
                open.decoder.seek_to_sample(wanted);
            }
            let got = open.decoder.read(out);
            // Past the file's end the clip carries on, silent.
            open.follows = Some(Follows {
                next: follows.next + (out.len() / CHANNELS) as i64,
                ..follows
            });
            got
        } else {
            self.ramped(clip, &media.path, from, out)
        }
    }

    /// Fills `out` with a nested timeline's sound for its clip from `a`
    /// seconds on this timeline (`from` is the same moment brought to a
    /// whole sample): that timeline as it sounds opened, mixed by a mixer of
    /// its own from where the clip is in it. Without a ramp it is mixed at
    /// the rate that makes it play at the clip's speed and taken sample for
    /// sample (tape-style, as a file's sound is); with one, at this mixer's
    /// rate and each sample taken from where the ramp says the clip is then,
    /// as a ramped file is. Its mixer carries on from call to call and is
    /// made again only on a real jump (so a jump starts it afresh, its
    /// effects and delay too). Returns the sample frames written.
    fn nested_sound(
        &mut self,
        project: &Project,
        clip: &Clip,
        id: SequenceId,
        (a, from): (f64, f64),
        out: &mut [f32],
    ) -> usize {
        if project.sequence(id).is_none() || self.depth >= crate::timeline::DEEPEST {
            return 0;
        }
        if !clip.ramp.is_empty() {
            return self.nested_ramped(project, clip, id, from, out);
        }
        let rate = f64::from(self.rate);
        let speed = clip.speed.as_f64();
        let read_rate = read_rate(rate, speed);
        let source = clip.source_at_f64(a);
        let wanted = (source.max(0.0) * f64::from(read_rate)).round() as i64;
        let follows = Follows {
            clip: clip.id,
            start: clip.start,
            source_in: clip.source_in,
            speed: clip.speed,
            next: (a * rate).round() as i64,
        };
        // The same clip carrying on, or one that starts where the mixer is
        // (a clip cut in two): mix on. Anything else is a jump.
        let Some(mut nested) = self.nested_mix(project, id, read_rate, wanted, |n| {
            n.follows == Some(follows) || (n.next - wanted).abs() <= 1
        }) else {
            return 0;
        };
        nested.mix.follow(project);
        nested.mix.fill(Some(project), out);
        let frames = out.len() / CHANNELS;
        nested.next += frames as i64;
        nested.follows = Some(Follows {
            next: follows.next + frames as i64,
            ..follows
        });
        nested.kept = 0;
        self.keep_nested(nested);
        frames
    }

    /// [`Mixer::nested_sound`] for a clip with a speed ramp: the timeline
    /// mixed at this mixer's rate, read as [`Mixer::ramped`] reads a file.
    fn nested_ramped(
        &mut self,
        project: &Project,
        clip: &Clip,
        id: SequenceId,
        from: f64,
        out: &mut [f32],
    ) -> usize {
        let count = out.len() / CHANNELS;
        let rate = f64::from(self.rate);
        let place = |i: usize| clip.source_at_f64(from + i as f64 / rate).max(0.0) * rate;
        let (first, last) = (place(0), place(count.saturating_sub(1)));
        let low = first.floor() as i64;
        let high = last.floor() as i64 + 1;
        let slack = (SEEK_SLACK * rate) as i64;
        let Some(mut nested) = self.nested_mix(project, id, self.rate, low, |n| {
            n.follows.is_none() && low >= n.next - n.kept as i64 && low <= n.next + slack
        }) else {
            return 0;
        };
        nested.follows = None;
        nested.mix.follow(project);
        let mut read = std::mem::take(&mut self.ramp_read);
        read.clear();
        // Carrying on from up to two frames back: those are kept.
        let back = (nested.next - low).clamp(0, nested.kept as i64) as usize;
        read.extend_from_slice(&nested.last[(2 - back) * CHANNELS..]);
        let base = nested.next - back as i64;
        let wanted = (high + 1 - nested.next).max(0) as usize;
        read.resize((back + wanted) * CHANNELS, 0.0);
        nested.mix.fill(Some(project), &mut read[back * CHANNELS..]);
        let have = read.len() / CHANNELS;
        if have == 0 {
            self.ramp_read = read;
            self.keep_nested(nested);
            return 0;
        }
        for (i, frame) in out.chunks_exact_mut(CHANNELS).enumerate() {
            let x = (place(i) - base as f64).max(0.0);
            let k = (x.floor() as usize).min(have - 1);
            let share = (x - k as f64).clamp(0.0, 1.0) as f32;
            let k2 = (k + 1).min(have - 1);
            for (channel, sample) in frame.iter_mut().enumerate() {
                let (a, b) = (read[k * CHANNELS + channel], read[k2 * CHANNELS + channel]);
                *sample = a + (b - a) * share;
            }
        }
        nested.next = base + have as i64;
        // The two frames before the next: the old ones carried on by the new.
        if wanted >= 2 {
            nested
                .last
                .copy_from_slice(&read[(have - 2) * CHANNELS..have * CHANNELS]);
            nested.kept = 2;
        } else if wanted == 1 {
            nested.last.copy_within(CHANNELS.., 0);
            nested.last[CHANNELS..].copy_from_slice(&read[(have - 1) * CHANNELS..]);
            nested.kept = (nested.kept + 1).min(2);
        }
        self.ramp_read = read;
        self.keep_nested(nested);
        count
    }

    /// The mixer of timeline `id` at `rate`, taken out of those kept: the
    /// one kept when `carries_on` says it goes on from where it is, else
    /// one made afresh from the timeline's sample `at` (logged and `None`
    /// when it can't be).
    fn nested_mix(
        &mut self,
        project: &Project,
        id: SequenceId,
        rate: u32,
        at: i64,
        carries_on: impl Fn(&Nested) -> bool,
    ) -> Option<Nested> {
        if let Some(i) = self
            .nested
            .iter()
            .position(|n| n.sequence == id && n.rate == rate)
        {
            let kept = self.nested.remove(i);
            if carries_on(&kept) {
                return Some(kept);
            }
        }
        let at = at.max(0);
        self.made += 1;
        match OfflineMix::nested(project, id, rate, at as u64, self.depth + 1) {
            Ok(mix) => Some(Nested {
                sequence: id,
                rate,
                mix,
                next: at,
                follows: None,
                last: [0.0; 2 * CHANNELS],
                kept: 0,
            }),
            Err(err) => {
                tracing::warn!("{}", err.report());
                None
            }
        }
    }

    /// Keeps a nested timeline's mixer, most recent first.
    fn keep_nested(&mut self, nested: Nested) {
        self.nested.insert(0, nested);
        self.nested.truncate(OPEN_NESTED);
    }

    /// Fills `out` with a ramped clip's sound from `from` seconds on the
    /// timeline: tape-style, the pitch following the speed as it changes.
    /// The file is read at the mixer's own rate and each sample taken from
    /// where the ramp says the clip is in its file then, between two read
    /// samples by their distance. Reading carries on from one call to the
    /// next (the last sample read is kept for the step between them), so
    /// the decoder only seeks when the clip doesn't continue. Returns the
    /// sample frames written.
    fn ramped(&mut self, clip: &Clip, path: &std::path::Path, from: f64, out: &mut [f32]) -> usize {
        let count = out.len() / CHANNELS;
        let rate = f64::from(self.rate);
        let key = (clip.media, clip.stream, self.rate, self.lane);
        // Where in the file (in samples) each sample written comes from.
        let place = |i: usize| clip.source_at_f64(from + i as f64 / rate).max(0.0) * rate;
        let (first, last) = (place(0), place(count.saturating_sub(1)));
        let low = first.floor() as i64;
        let high = last.floor() as i64 + 1;
        let carried = self
            .carries
            .iter()
            .position(|c| c.clip == clip.id && c.key == key)
            .map(|i| self.carries.remove(i));
        let mut read = std::mem::take(&mut self.ramp_read);
        read.clear();
        let Some(open) = self.open(key, path) else {
            self.ramp_read = read;
            return 0;
        };
        open.follows = None;
        let decoder = &mut open.decoder;
        let next = decoder.next_sample();
        // Carry on where the decoder is when that is this clip's last
        // sample read and close enough; seek otherwise.
        let base = match carried {
            Some(c) if c.next == next && low >= next - 1 && low <= next + (SEEK_SLACK * rate) as i64 => {
                read.extend_from_slice(&c.last);
                next - 1
            }
            _ => {
                decoder.seek_to_sample(low);
                low
            }
        };
        let already = (read.len() / CHANNELS) as i64;
        let wanted = (high + 1 - (base + already)).max(0) as usize;
        let start = read.len();
        read.resize(start + wanted * CHANNELS, 0.0);
        let got = decoder.read(&mut read[start..]);
        read.truncate(start + got * CHANNELS);
        let have = read.len() / CHANNELS;
        if have == 0 {
            self.ramp_read = read;
            return 0;
        }
        for (i, frame) in out.chunks_exact_mut(CHANNELS).enumerate() {
            let x = (place(i) - base as f64).max(0.0);
            let k = (x.floor() as usize).min(have - 1);
            let share = (x - k as f64).clamp(0.0, 1.0) as f32;
            let k2 = (k + 1).min(have - 1);
            for (channel, sample) in frame.iter_mut().enumerate() {
                let (a, b) = (read[k * CHANNELS + channel], read[k2 * CHANNELS + channel]);
                *sample = a + (b - a) * share;
            }
        }
        let mut last = [0.0; CHANNELS];
        last.copy_from_slice(&read[(have - 1) * CHANNELS..have * CHANNELS]);
        self.carries.insert(
            0,
            Carry {
                clip: clip.id,
                key,
                next: base + have as i64,
                last,
            },
        );
        self.carries.truncate(OPEN_DECODERS);
        self.ramp_read = read;
        count
    }

    fn open(&mut self, key: Key, path: &std::path::Path) -> Option<&mut Open> {
        if let Some(i) = self.decoders.iter().position(|o| o.key == key) {
            let entry = self.decoders.remove(i);
            self.decoders.insert(0, entry);
        } else {
            if self.failed.contains(&key) {
                return None;
            }
            match AudioDecoder::open(path, key.1, key.2) {
                Ok(decoder) => {
                    self.decoders.insert(
                        0,
                        Open {
                            key,
                            decoder,
                            follows: None,
                        },
                    );
                    self.decoders.truncate(OPEN_DECODERS);
                }
                Err(err) => {
                    tracing::warn!("{}", err.report());
                    self.failed.push(key);
                    return None;
                }
            }
        }
        self.decoders.first_mut()
    }
}

/// The rate a clip's sound is read at so that it plays at `speed` on a
/// mix at `rate` (twice the rate at half speed, tape-style). A speed of
/// zero or below, or one that is not a number, which no checked project
/// holds, still gives a rate a decoder can be opened at: from 1 Hz to
/// 1 MHz.
fn read_rate(rate: f64, speed: f64) -> u32 {
    let speed = if speed.is_nan() { 1.0 } else { speed.max(0.0001) };
    ((rate / speed).round() as u32).clamp(1, 1_000_000)
}

/// Sets every NaN or infinite sample of `samples` to 0 and says how many
/// there were; finite samples are left exactly as they are.
fn only_numbers(samples: &mut [f32]) -> u64 {
    let mut replaced = 0;
    for s in samples.iter_mut().filter(|s| !s.is_finite()) {
        *s = 0.0;
        replaced += 1;
    }
    replaced
}

/// A decibel value in thousandths as a factor on samples. The bottom of the
/// range is silence.
pub fn volume(gain_mdb: i32) -> f32 {
    if gain_mdb <= Sound::SILENT {
        0.0
    } else {
        10f32.powf(gain_mdb as f32 / 20_000.0)
    }
}

/// The factors on the left and right channel for a pan in millionths
/// (-1 000 000 all left, 1 000 000 all right). Equal power: the two
/// factors' squares always add up to the same, so a sound moved across
/// keeps its loudness; scaled so that the centre leaves both channels as
/// they are (all the way to one side is that side 3 dB louder).
pub fn pan_gains(pan: i32) -> (f32, f32) {
    let share = f64::from(pan.clamp(-Sound::SIDE, Sound::SIDE)) / f64::from(Sound::SIDE);
    let angle = (share + 1.0) * std::f64::consts::FRAC_PI_4;
    let wide = std::f64::consts::SQRT_2;
    ((angle.cos() * wide) as f32, (angle.sin() * wide) as f32)
}

/// How far up a fade is at `share` of its length (0 silent, 1 full): a
/// quarter of a sine, which sounds even (at the middle it is 3 dB down, half
/// the power) where a straight line seems to rush at the end.
pub fn fade(share: f64) -> f32 {
    (share.clamp(0.0, 1.0) * FRAC_PI_2).sin() as f32
}

/// Frames between two places a clip's lines are worked out at; the gain
/// goes straight from one to the next in between.
const LINE_STEP: usize = 64;

/// A line's value at `source` seconds into the clip's file: straight
/// between points, flat outside them.
fn line_at<'a>(
    line: impl IntoIterator<Item = &'a project::track_sound::LinePoint>,
    source: f64,
) -> Option<f64> {
    let mut before: Option<(f64, f64)> = None;
    for p in line {
        let (t, v) = (p.at.as_secs_f64(), f64::from(p.value));
        match before {
            None if source <= t => return Some(v),
            Some((ta, va)) if source < t => {
                let share = if t > ta { (source - ta) / (t - ta) } else { 1.0 };
                return Some(va + (v - va) * share);
            }
            _ => before = Some((t, v)),
        }
    }
    before.map(|(_, v)| v)
}

/// The factors a clip's lines put on its left and right channel at `t`
/// seconds on the timeline: its volume line (added to its volume, which
/// [`Shape`] already applied) and its pan line (which takes the place of
/// its pan). Lines are kept at moments of the file, so `t` is taken there.
fn line_gains(clip: &Clip, t: f64) -> (f32, f32) {
    let source = clip.source_at_f64(t);
    let lines = &clip.lines;
    let gain = line_at(&lines.volume, source).map_or(1.0, |mdb| {
        let total = clip.sound.gain_mdb.saturating_add(mdb.round() as i32);
        // The clip's own volume is already applied: only what the line adds.
        if total <= Sound::SILENT {
            0.0
        } else {
            10f32.powf(mdb as f32 / 20_000.0)
        }
    });
    let (left, right) = line_at(&lines.pan, source).map_or((1.0, 1.0), |pan| pan_gains(pan.round() as i32));
    (left * gain, right * gain)
}

/// Applies a clip's lines to interleaved stereo `samples` whose first
/// frame is at `from` seconds on the timeline: worked out every
/// [`LINE_STEP`] frames and straight between, so it never clicks.
fn apply_lines(clip: &Clip, samples: &mut [f32], from: f64, rate: f64) {
    let frames = samples.len() / CHANNELS;
    let mut at = 0;
    let mut now = line_gains(clip, from);
    while at < frames {
        let end = (at + LINE_STEP).min(frames);
        let next = line_gains(clip, from + end as f64 / rate);
        let span = (end - at) as f32;
        for (i, frame) in samples[at * CHANNELS..end * CHANNELS]
            .chunks_exact_mut(CHANNELS)
            .enumerate()
        {
            let share = i as f32 / span;
            frame[0] *= now.0 + (next.0 - now.0) * share;
            frame[1] *= now.1 + (next.1 - now.1) * share;
        }
        now = next;
        at = end;
    }
}

/// A crossfade on a track: where it plays on the timeline, in seconds, and
/// its shape.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Crossfade {
    start: f64,
    end: f64,
    kind: project::TransitionKind,
}

/// The crossfade into `clip` from the clip before it, when it has one that
/// plays.
fn crossfade_into(track: &Track, clip: &Clip) -> Option<Crossfade> {
    let kind = clip.transition?.kind;
    if !kind.is_sound() {
        return None;
    }
    let (_, start, end) = project::transitions::played(track, clip)?;
    Some(Crossfade {
        start: start.as_secs_f64(),
        end: end.as_secs_f64(),
        kind,
    })
}

/// Where on the timeline, in samples at `rate`, `clip`'s own tape start,
/// tape stop and stutter happen, and a tape stop or muffle across the
/// crossfade into it (`head`) or out of it (`tail`).
fn moments(
    clip: &Clip,
    head: Option<Crossfade>,
    tail: Option<Crossfade>,
    rate: f64,
) -> crate::clip_fx::tape::Moments {
    use crate::clip_fx::tape::{Moments, SLICE_SECONDS, SLICES, TAPE_SECONDS};
    use project::TransitionKind;
    let sample = |t: f64| (t * rate).round() as i64;
    let (start, end) = (sample(clip.start.as_secs_f64()), sample(clip.end().as_secs_f64()));
    let tape = sample(TAPE_SECONDS).min((end - start) / 2);
    let fx = &clip.fx;
    let span = |c: &Crossfade| (sample(c.start), sample(c.end));
    let tail_of = |kind| tail.filter(|c| c.kind == kind).map(|c| span(&c));
    Moments {
        start: fx
            .tape_start
            .then_some((start, start + tape))
            .filter(|_| tape > 0),
        stop: tail_of(TransitionKind::TapeStop)
            .or_else(|| fx.tape_stop.then_some((end - tape, end)).filter(|_| tape > 0)),
        stutter: fx
            .stutter
            .then_some((start, (start + sample(SLICE_SECONDS) * SLICES).min(end))),
        muffle_out: tail_of(TransitionKind::Muffle),
        muffle_in: head
            .filter(|c| c.kind == TransitionKind::Muffle)
            .map(|c| span(&c)),
    }
}

/// Takes interleaved stereo `samples` (the first `from` seconds on the
/// timeline) down by the crossfade into their clip (`head`, the level
/// coming in) and the one out of it (`tail`, the level going out).
fn crossfaded(samples: &mut [f32], from: f64, rate: f64, head: Option<Crossfade>, tail: Option<Crossfade>) {
    let share = |c: &Crossfade, t: f64| ((t - c.start) / (c.end - c.start).max(1e-9)).clamp(0.0, 1.0);
    for (i, frame) in samples.chunks_exact_mut(CHANNELS).enumerate() {
        let t = from + i as f64 / rate;
        let mut level = 1.0;
        if let Some(c) = head.filter(|c| t < c.end) {
            level *= c.kind.levels(share(&c, t)).1;
        }
        if let Some(c) = tail.filter(|c| t > c.start) {
            level *= c.kind.levels(share(&c, t)).0;
        }
        if level != 1.0 {
            for s in frame.iter_mut() {
                *s *= level as f32;
            }
        }
    }
}

/// What a clip's own sound does to its samples.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Shape {
    left: f32,
    right: f32,
    /// Seconds on the timeline: fades last as long whatever the clip's speed.
    fade_in: f64,
    fade_out: f64,
    /// Each fade's curve, millionths ([`project::fades::level`]).
    fade_in_curve: i32,
    fade_out_curve: i32,
    length: f64,
}

impl Shape {
    /// `None` when the clip sounds as recorded: nothing to do.
    fn of(clip: &Clip) -> Option<Shape> {
        let mut sound = clip.sound;
        // A pan line takes the clip's pan's place ([`apply_lines`]).
        if !clip.lines.pan.is_empty() {
            sound.pan = 0;
        }
        if sound == Sound::PLAIN {
            return None;
        }
        let gain = volume(sound.gain_mdb);
        let (left, right) = pan_gains(sound.pan);
        Some(Shape {
            left: left * gain,
            right: right * gain,
            fade_in: sound.fade_in.as_secs_f64(),
            fade_out: sound.fade_out.as_secs_f64(),
            fade_in_curve: sound.fade_in_curve,
            fade_out_curve: sound.fade_out_curve,
            length: clip.duration.as_secs_f64(),
        })
    }

    /// The fades' factor `at` seconds into the clip.
    fn faded(&self, at: f64) -> f32 {
        project::fades::both(
            at,
            self.length,
            (self.fade_in, self.fade_in_curve),
            (self.fade_out, self.fade_out_curve),
            project::fades::Base::Sine,
        ) as f32
    }

    /// Shapes interleaved stereo `samples` whose first frame is `from`
    /// seconds into the clip, at `rate` frames a second.
    fn apply(&self, samples: &mut [f32], from: f64, rate: f64) {
        let fading_from = self.length - self.fade_out;
        for (i, frame) in samples.chunks_exact_mut(CHANNELS).enumerate() {
            // Past its edges (in a crossfade) its fades stay as at the edge.
            let at = (from + i as f64 / rate).clamp(0.0, self.length);
            let level = if at >= self.fade_in && at <= fading_from {
                1.0
            } else {
                self.faded(at)
            };
            frame[0] *= self.left * level;
            frame[1] *= self.right * level;
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use project::{Command, Project, Time};
    use std::path::Path;

    /// Where [`damaged`]'s file has samples that are not numbers
    /// (interleaved stereo indices) and what they are.
    pub(crate) const BAD: [(usize, f32); 4] = [
        (4_000, f32::NAN),
        (4_001, f32::INFINITY),
        (30_000, f32::NEG_INFINITY),
        (60_001, f32::NAN),
    ];

    /// A second of a stereo 440 Hz tone at 48 kHz in 32-bit floats, as a
    /// damaged recording might hold it: a few samples are NaN or infinite
    /// ([`BAD`]). Returns the samples written and a project with the file
    /// on its timeline.
    pub(crate) fn damaged(dir: &Path) -> (Vec<f32>, Project) {
        let rate = 48_000u32;
        let mut samples: Vec<f32> = (0..rate as usize)
            .flat_map(|i| {
                let v = 0.25 * (std::f32::consts::TAU * 440.0 * i as f32 / rate as f32).sin();
                [v, -v]
            })
            .collect();
        for (at, bad) in BAD {
            samples[at] = bad;
        }
        let p = wav_project(dir, "damaged.wav", rate, &samples);
        (samples, p)
    }

    /// A project with a stereo WAV of `samples` (32-bit floats at `rate`)
    /// imported onto its timeline.
    pub(crate) fn wav_project(dir: &Path, name: &str, rate: u32, samples: &[f32]) -> Project {
        let data = (samples.len() * 4) as u32;
        let mut bytes = Vec::with_capacity(44 + data as usize);
        bytes.extend_from_slice(b"RIFF");
        bytes.extend_from_slice(&(36 + data).to_le_bytes());
        bytes.extend_from_slice(b"WAVEfmt ");
        bytes.extend_from_slice(&16u32.to_le_bytes());
        bytes.extend_from_slice(&3u16.to_le_bytes()); // IEEE floats
        bytes.extend_from_slice(&2u16.to_le_bytes());
        bytes.extend_from_slice(&rate.to_le_bytes());
        bytes.extend_from_slice(&(rate * 8).to_le_bytes());
        bytes.extend_from_slice(&8u16.to_le_bytes());
        bytes.extend_from_slice(&32u16.to_le_bytes());
        bytes.extend_from_slice(b"data");
        bytes.extend_from_slice(&data.to_le_bytes());
        for v in samples {
            bytes.extend_from_slice(&v.to_le_bytes());
        }
        let path = dir.join(name);
        std::fs::write(&path, bytes).unwrap();
        let p = Project::new_automatic("T");
        let seq = p.active_sequence;
        let media = media::describe(&path).unwrap();
        Command::Import { sequence: seq, media }.apply(&p).unwrap()
    }

    /// Two seconds of a slow rising ramp, left and right the same, split
    /// at one second into two clips on one track, the second with a
    /// crossfade of `kind` and `length` seconds into it.
    fn crossfading(dir: &Path, kind: project::TransitionKind, length: f64) -> (Vec<f32>, Project) {
        let rate = 48_000u32;
        let samples: Vec<f32> = (0..2 * rate as usize)
            .flat_map(|i| {
                let v = 0.1 + 0.4 * i as f32 / (2.0 * rate as f32);
                [v, v]
            })
            .collect();
        let p = wav_project(dir, "ramp.wav", rate, &samples);
        let seq = p.active_sequence;
        let p = Command::Split {
            sequence: seq,
            at: Time::seconds(1),
            clip: None,
        }
        .apply(&p)
        .unwrap();
        let second = p.active().unwrap().audio_tracks[0].clips[1].id;
        let p = Command::SetTransition {
            sequence: seq,
            clip: second,
            transition: Some(project::Transition {
                kind,
                length: Time::from_ratio((length * 1000.0).round() as i64, 1000).unwrap(),
            }),
        }
        .apply(&p)
        .unwrap();
        (samples, p)
    }

    /// A second of a 300 Hz tone and 5 kHz hiss-like tone together, on a
    /// project whose one sound clip has `fx`.
    fn with_fx(dir: &Path, fx: project::clip_fx::ClipFx) -> (Vec<f32>, Project) {
        let rate = 48_000u32;
        let samples: Vec<f32> = (0..rate as usize)
            .flat_map(|i| {
                let t = i as f32 / rate as f32;
                let v = 0.3 * (std::f32::consts::TAU * 300.0 * t).sin()
                    + 0.05 * (std::f32::consts::TAU * 5_000.0 * t).sin();
                [v, v]
            })
            .collect();
        let p = wav_project(dir, "fx.wav", rate, &samples);
        let seq = p.active_sequence;
        let clip = p.active().unwrap().audio_tracks[0].clips[0].id;
        let p = Command::SetClipFx {
            sequence: seq,
            clip,
            fx: Box::new(fx),
        }
        .apply(&p)
        .unwrap();
        (samples, p)
    }

    fn mixed_in_pieces(p: &Project, seconds: f64) -> Vec<f32> {
        let mut mixer = Mixer::new(48_000);
        let mut buf = vec![0f32; (seconds * 48_000.0) as usize * CHANNELS];
        for (i, piece) in buf.chunks_mut(1_024 * CHANNELS).enumerate() {
            mixer.mix(p, p.active().unwrap(), i as f64 * 1_024.0 / 48_000.0, piece);
        }
        buf
    }

    #[test]
    fn a_clips_clean_up_comes_out_in_place() {
        let dir = tempfile::tempdir().unwrap();
        let mut fx = project::clip_fx::ClipFx::default();
        // On, with nothing learned: everything passes, a window late
        // inside the gate and read that far ahead, so in place.
        fx.cleanup.on = true;
        let (file, p) = with_fx(dir.path(), fx);
        let out = mixed_in_pieces(&p, 0.9);
        for i in (4_800..40_000).step_by(37) {
            assert!(
                (out[i * 2] - file[i * 2]).abs() < 2e-3,
                "{i}: {} against {}",
                out[i * 2],
                file[i * 2]
            );
        }
    }

    /// How strong `hz` is in interleaved stereo `samples` at 48 kHz.
    fn strength(samples: &[f32], hz: f32) -> f64 {
        let w = std::f32::consts::TAU * hz / 48_000.0;
        let (mut re, mut im) = (0f64, 0f64);
        for (i, s) in samples.iter().step_by(CHANNELS).enumerate() {
            let (sin, cos) = (w * i as f32).sin_cos();
            re += f64::from(s * cos);
            im += f64::from(s * sin);
        }
        (re * re + im * im).sqrt()
    }

    #[test]
    fn a_faster_clip_keeps_its_pitch_when_asked() {
        let dir = tempfile::tempdir().unwrap();
        let at_double = |keep: bool| {
            let fx = project::clip_fx::ClipFx {
                keep_pitch: keep,
                ..Default::default()
            };
            let (_, p) = with_fx(dir.path(), fx);
            let (seq, clip) = (p.active_sequence, p.active().unwrap().audio_tracks[0].clips[0].id);
            let p = Command::SetSpeed {
                sequence: seq,
                clip,
                speed: project::Speed::new(2, 1).unwrap(),
            }
            .apply(&p)
            .unwrap();
            mixed_in_pieces(&p, 0.45)
        };
        // Like tape: an octave up, 600 Hz.
        let tape = at_double(false);
        let piece = &tape[4_800 * CHANNELS..19_200 * CHANNELS];
        assert!(strength(piece, 600.0) > 4.0 * strength(piece, 300.0));
        // Kept: 300 Hz still.
        let kept = at_double(true);
        let piece = &kept[4_800 * CHANNELS..19_200 * CHANNELS];
        assert!(
            strength(piece, 300.0) > 4.0 * strength(piece, 600.0),
            "300 Hz {} against 600 Hz {}",
            strength(piece, 300.0),
            strength(piece, 600.0)
        );
        // In time: as loud as the tape version over the same stretch,
        // nothing missing at its start.
        let level = |s: &[f32]| (s.iter().map(|v| v * v).sum::<f32>() / s.len() as f32).sqrt();
        let (a, b) = (
            level(&tape[2_000 * CHANNELS..19_200 * CHANNELS]),
            level(&kept[2_000 * CHANNELS..19_200 * CHANNELS]),
        );
        assert!((b / a - 1.0).abs() < 0.2, "{a} against {b}");
    }

    #[test]
    fn a_clips_eq_changes_only_that_clip() {
        let dir = tempfile::tempdir().unwrap();
        let mut fx = project::clip_fx::ClipFx::default();
        fx.eq.on = true;
        // The 300 Hz band down 24 dB.
        fx.eq.bands[1].freq_hz = 300;
        fx.eq.bands[1].gain_mdb = -24_000;
        let (file, p) = with_fx(dir.path(), fx);
        let out = mixed_in_pieces(&p, 0.5);
        let level = |s: &[f32]| (s.iter().map(|v| v * v).sum::<f32>() / s.len() as f32).sqrt();
        let (was, now) = (level(&file[9_600..48_000]), level(&out[9_600..48_000]));
        assert!(now < was * 0.4, "{now} against {was}");
        // The track itself is as it was: its own EQ off.
        assert!(!p.active().unwrap().audio_tracks[0].sound.eq.on);
    }

    #[test]
    fn a_clips_voice_crusher_and_wave_change_its_sound_the_same_in_pieces() {
        let dir = tempfile::tempdir().unwrap();
        use project::clip_fx::{Crush, Modulation, VoiceStyle};
        for (voice, crush, modulation) in [
            (VoiceStyle::Telephone, Crush::Off, Modulation::Off),
            (VoiceStyle::Robot, Crush::Off, Modulation::Off),
            (VoiceStyle::Off, Crush::Crushed, Modulation::Off),
            (VoiceStyle::Off, Crush::Off, Modulation::Chorus),
            (VoiceStyle::Off, Crush::Off, Modulation::Phaser),
        ] {
            let fx = project::clip_fx::ClipFx {
                voice,
                crush,
                modulation,
                ..Default::default()
            };
            let (file, p) = with_fx(dir.path(), fx);
            let small = mixed_in_pieces(&p, 0.5);
            let differs = small[9_600..48_000]
                .iter()
                .zip(&file[9_600..48_000])
                .any(|(a, b)| (a - b).abs() > 0.01);
            assert!(differs, "{voice:?} {crush:?} {modulation:?} changes the sound");
            // Mixed again in one go: the same samples.
            let mut whole = vec![0f32; small.len()];
            Mixer::new(48_000).mix(&p, p.active().unwrap(), 0.0, &mut whole);
            let most = small
                .iter()
                .zip(&whole)
                .fold(0f32, |m, (a, b)| m.max((a - b).abs()));
            assert!(most < 1e-5, "{voice:?} {crush:?} {modulation:?}: {most}");
        }
    }

    #[test]
    fn a_tape_stop_and_a_stutter_are_mixed_the_same_in_any_pieces() {
        let dir = tempfile::tempdir().unwrap();
        let fx = project::clip_fx::ClipFx {
            tape_stop: true,
            ..Default::default()
        };
        let (file, p) = with_fx(dir.path(), fx);
        let small = mixed_in_pieces(&p, 1.0);
        // As it was until the last half second (half the clip), then slowed.
        let near = |a: &[f32], b: &[f32]| a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-5);
        assert!(near(&small[..2 * 24_000], &file[..2 * 24_000]));
        assert!(!near(
            &small[2 * 30_000..2 * 48_000],
            &file[2 * 30_000..2 * 48_000]
        ));
        let mut whole = vec![0f32; small.len()];
        Mixer::new(48_000).mix(&p, p.active().unwrap(), 0.0, &mut whole);
        assert!(near(&small, &whole), "the same in one go");
        // A stutter: its first eighth of a second four times.
        let fx = project::clip_fx::ClipFx {
            stutter: true,
            ..Default::default()
        };
        let (file, p) = with_fx(dir.path(), fx);
        let out = mixed_in_pieces(&p, 1.0);
        for i in [100usize, 3_000, 5_900] {
            for k in 0..4 {
                let at = k * 6_000 + i;
                assert!((out[2 * at] - file[2 * i]).abs() < 1e-5, "slice {k} at {i}");
            }
        }
        assert!(
            (out[2 * 30_000] - file[2 * 30_000]).abs() < 1e-5,
            "then on as it was"
        );
    }

    #[test]
    fn a_swell_rises_before_its_clip_the_same_in_any_pieces() {
        let dir = tempfile::tempdir().unwrap();
        let fx = project::clip_fx::ClipFx {
            swell: project::clip_fx::Swell::Short,
            ..Default::default()
        };
        let (file, mut p) = with_fx(dir.path(), fx);
        let seq = p.active_sequence;
        let sequence = p.sequences.iter_mut().find(|s| s.id == seq).unwrap();
        sequence.audio_tracks[0].clips[0].start = Time::seconds(2);
        let small = mixed_in_pieces(&p, 3.0);
        let mut whole = vec![0f32; small.len()];
        Mixer::new(48_000).mix(&p, p.active().unwrap(), 0.0, &mut whole);
        let near = |a: &[f32], b: &[f32]| a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-6);
        assert!(near(&small, &whole), "the same in one go");
        // Silent until three quarters of a second before the clip.
        let before = 2 * (2 * 48_000 - 36_000);
        assert!(small[..before].iter().all(|s| *s == 0.0));
        // Rising to it.
        let early = loudness(&small[before..before + 2 * 12_000]);
        let late = loudness(&small[2 * (2 * 48_000 - 12_000)..2 * 2 * 48_000]);
        assert!(late > early * 4.0 && late > 0.01, "{early} then {late}");
        assert!(late < 0.3, "never louder than the clip: {late}");
        // The clip itself as it was.
        assert!(near(&small[2 * 2 * 48_000..], &file[..2 * 48_000]));
        // Off: nothing before the clip.
        let seq_clip = p.active().unwrap().audio_tracks[0].clips[0].id;
        let off = Command::SetClipFx {
            sequence: seq,
            clip: seq_clip,
            fx: Box::default(),
        }
        .apply(&p)
        .unwrap();
        assert!(mixed_in_pieces(&off, 2.0).iter().all(|s| *s == 0.0));
    }

    #[test]
    fn tape_stop_and_muffle_crossfades_are_mixed_the_same_in_any_pieces() {
        let dir = tempfile::tempdir().unwrap();
        for kind in [project::TransitionKind::TapeStop, project::TransitionKind::Muffle] {
            let (file, p) = crossfading(dir.path(), kind, 0.4);
            let pieces = mixed_in_pieces(&p, 2.0);
            let mut whole = vec![0f32; pieces.len()];
            Mixer::new(48_000).mix(&p, p.active().unwrap(), 0.0, &mut whole);
            let most = pieces
                .iter()
                .zip(&whole)
                .fold(0f32, |m, (a, b)| m.max((a - b).abs()));
            assert!(most < 1e-5, "{kind:?}: {most}");
            // Across the cut it is not the file as it was.
            let cut = 2 * 48_000;
            let changed = pieces[cut - 4_000..cut + 4_000]
                .iter()
                .zip(&file[cut - 4_000..cut + 4_000])
                .any(|(a, b)| (a - b).abs() > 0.01);
            assert!(changed, "{kind:?}");
        }
    }

    #[test]
    fn a_straight_crossfade_between_two_parts_of_one_file_is_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let (file, p) = crossfading(dir.path(), project::TransitionKind::CrossfadeStraight, 0.4);
        let mut mixer = Mixer::new(48_000);
        let mut buf = vec![0f32; 2 * 48_000 * CHANNELS];
        // In pieces, as playback mixes, across the cut.
        for (i, piece) in buf.chunks_mut(1_024 * CHANNELS).enumerate() {
            mixer.mix(&p, p.active().unwrap(), i as f64 * 1_024.0 / 48_000.0, piece);
        }
        // Each clip reads past the cut where the other fades: the same
        // samples, out and in on straight lines, add up to the file.
        for i in (0..2 * 48_000).step_by(97) {
            assert!(
                (buf[i * 2] - file[i * 2]).abs() < 1e-4,
                "{i}: {} against {}",
                buf[i * 2],
                file[i * 2]
            );
        }
    }

    #[test]
    fn crossfades_shape_the_sound_across_the_cut() {
        let dir = tempfile::tempdir().unwrap();
        let level_at = |kind, t: f64| {
            let (file, p) = crossfading(dir.path(), kind, 0.4);
            let mut mixer = Mixer::new(48_000);
            let mut buf = vec![0f32; 4 * CHANNELS];
            mixer.mix(&p, p.active().unwrap(), t, &mut buf);
            let i = (t * 48_000.0).round() as usize * 2;
            buf[0] / file[i]
        };
        use project::TransitionKind as K;
        // Silent at the cut through a dip.
        assert!(level_at(K::DipToSilence, 1.0).abs() < 0.01);
        // Equal power: louder than the file in the middle (two parts of
        // the same sound add up to more than either).
        let middle = level_at(K::Crossfade, 1.0);
        assert!(
            (middle - std::f64::consts::SQRT_2 as f32).abs() < 0.02,
            "{middle}"
        );
        // Before and after the crossfade, the file as it is.
        assert!((level_at(K::Crossfade, 0.5) - 1.0).abs() < 1e-3);
        assert!((level_at(K::Crossfade, 1.5) - 1.0).abs() < 1e-3);
    }

    #[test]
    fn a_crossfade_at_the_files_start_does_not_reach_before_it() {
        let dir = tempfile::tempdir().unwrap();
        let rate = 48_000u32;
        let samples: Vec<f32> = vec![0.5; 2 * rate as usize * 2];
        let p = wav_project(dir.path(), "flat.wav", rate, &samples);
        let seq = p.active_sequence;
        // The file twice, end to end: the second starts at the file's start.
        let first = p.active().unwrap().audio_tracks[0].clips[0].clone();
        let second = project::Clip {
            id: project::ClipId(9_999),
            start: first.end(),
            link: None,
            ..first.clone()
        };
        let track = p.active().unwrap().audio_tracks[0].id;
        let p = Command::PlaceClip {
            sequence: seq,
            track,
            clip: second,
        }
        .apply(&p)
        .unwrap();
        let placed = p.active().unwrap().audio_tracks[0].clips[1].id;
        let p = Command::SetTransition {
            sequence: seq,
            clip: placed,
            transition: Some(project::Transition::new(
                project::TransitionKind::CrossfadeStraight,
            )),
        }
        .apply(&p)
        .unwrap();
        let mut mixer = Mixer::new(48_000);
        let mut buf = vec![0f32; 4 * CHANNELS];
        // A tenth of a second before the cut: the first clip fading out,
        // the second with nothing before its file's start.
        mixer.mix(&p, p.active().unwrap(), 1.9, &mut buf);
        let fading = buf[0];
        assert!(
            fading > 0.3 && fading < 0.5,
            "only the first, going down: {fading}"
        );
    }

    #[test]
    fn a_sample_that_is_not_a_number_comes_out_as_0_and_the_rest_as_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let (file, p) = damaged(dir.path());
        let track = &p.active().unwrap().audio_tracks[0];
        let mut mixer = Mixer::new(48_000);
        let mut out = vec![0f32; file.len()];
        mixer.mix_track(&p, track, 0.0, &mut out);
        assert_eq!(mixer.take_replaced(), BAD.len() as u64);
        assert_eq!(mixer.take_replaced(), 0, "taken");
        for (i, (got, wanted)) in out.iter().zip(&file).enumerate() {
            if BAD.iter().any(|(at, _)| *at == i) {
                assert_eq!(*got, 0.0, "sample {i}");
            } else {
                // By value: the file's -0.0 is summed into a buffer of zeros.
                assert_eq!(got, wanted, "sample {i}: the file's own");
            }
        }
    }

    fn project() -> Project {
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../media/tests/fixtures/game-3-audio.mkv");
        let p = Project::new_automatic("T");
        let seq = p.active_sequence;
        let media = media::describe(&fixture).unwrap();
        Command::Import { sequence: seq, media }.apply(&p).unwrap()
    }

    #[test]
    fn the_read_rate_follows_the_speed_and_stays_usable() {
        assert_eq!(read_rate(48_000.0, 1.0), 48_000);
        assert_eq!(read_rate(48_000.0, 0.5), 96_000);
        assert_eq!(read_rate(48_000.0, 2.0), 24_000);
        // Speeds no checked project holds still open a decoder at a sane rate.
        assert_eq!(read_rate(48_000.0, 0.0), 1_000_000);
        assert_eq!(read_rate(48_000.0, -1.0), 1_000_000);
        assert_eq!(read_rate(48_000.0, f64::NAN), 48_000);
        assert_eq!(read_rate(48_000.0, f64::INFINITY), 1);
    }

    fn loudness(samples: &[f32]) -> f32 {
        (samples.iter().map(|s| s * s).sum::<f32>() / samples.len().max(1) as f32).sqrt()
    }

    #[test]
    fn clips_sound_and_gaps_are_silent() {
        let p = project();
        let seq = p.active().unwrap();
        let mut mixer = Mixer::new(48_000);
        let mut buf = vec![0f32; 4_800 * CHANNELS];
        mixer.mix(&p, seq, 0.5, &mut buf);
        let all_three = loudness(&buf);
        assert!(all_three > 0.05, "{all_three}");
        mixer.mix(&p, seq, 5.0, &mut buf);
        assert_eq!(loudness(&buf), 0.0, "after the clip");
        // Half in, half out: only the first half sounds.
        mixer.mix(&p, seq, 1.95, &mut buf);
        assert!(loudness(&buf[..2_000 * CHANNELS]) > 0.01);
        assert_eq!(loudness(&buf[2_600 * CHANNELS..]), 0.0);
    }

    #[test]
    fn mute_solo_and_volume() {
        let p = project();
        let mut mixer = Mixer::new(48_000);
        let mut buf = vec![0f32; 4_800 * CHANNELS];
        let level = |p: &Project, mixer: &mut Mixer, buf: &mut Vec<f32>| {
            mixer.mix(p, p.active().unwrap(), 0.5, buf);
            loudness(buf)
        };
        let full = level(&p, &mut mixer, &mut buf);

        let mut muted = p.clone();
        for t in muted.sequences[0].audio_tracks.iter_mut() {
            t.muted = true;
        }
        assert_eq!(level(&muted, &mut mixer, &mut buf), 0.0);

        let mut solo = p.clone();
        solo.sequences[0].audio_tracks[1].solo = true;
        let one = level(&solo, &mut mixer, &mut buf);
        assert!(one > 0.0 && one < full, "{one} < {full}");

        let mut quiet = solo.clone();
        quiet.sequences[0].audio_tracks[1].gain_db = -20.0;
        let q = level(&quiet, &mut mixer, &mut buf);
        assert!((q / one - 0.1).abs() < 0.01, "-20 dB is a tenth: {}", q / one);

        let mut master = solo.clone();
        master.sequences[0].master_gain_db = -6.0;
        let m = level(&master, &mut mixer, &mut buf);
        assert!(
            (m / one - 0.501).abs() < 0.01,
            "-6 dB on the whole mix: {}",
            m / one
        );
        let _ = Time::ZERO;
    }

    #[test]
    fn decibels_pan_and_fade_curve() {
        assert_eq!(volume(0), 1.0);
        assert!((volume(-6_000) - 0.501).abs() < 0.001);
        assert!((volume(12_000) - 3.981).abs() < 0.001);
        assert_eq!(volume(Sound::SILENT), 0.0, "the bottom is silence");
        assert_eq!(pan_gains(0), (1.0, 1.0), "the centre changes nothing");
        let (l, r) = pan_gains(-Sound::SIDE);
        assert!((l - std::f32::consts::SQRT_2).abs() < 1e-6 && r.abs() < 1e-6);
        for pan in [-700_000, -200_000, 300_000, 1_000_000] {
            let (l, r) = pan_gains(pan);
            assert!((l * l + r * r - 2.0).abs() < 1e-5, "equal power at {pan}");
        }
        let (l, r) = pan_gains(500_000);
        assert!(r > l, "to the right");
        assert_eq!(fade(0.0), 0.0);
        assert!(
            (fade(0.5) - std::f32::consts::FRAC_1_SQRT_2).abs() < 1e-6,
            "3 dB down halfway"
        );
        assert_eq!(fade(1.0), 1.0);
    }

    #[test]
    fn fades_follow_the_clips_start_and_end_to_the_sample() {
        let shape = Shape {
            left: 1.0,
            right: 1.0,
            fade_in: 1.0,
            fade_out: 0.5,
            fade_in_curve: 0,
            fade_out_curve: 0,
            length: 2.0,
        };
        let rate = 48_000.0;
        let mut ones = vec![1f32; 96_000 * CHANNELS];
        shape.apply(&mut ones, 0.0, rate);
        let at = |frame: usize| ones[frame * CHANNELS];
        assert_eq!(at(0), 0.0, "silent at the very start");
        assert!((at(24_000) - std::f32::consts::FRAC_1_SQRT_2).abs() < 1e-6);
        assert_eq!(at(60_000), 1.0, "full between the fades");
        assert!(
            (at(84_000) - std::f32::consts::FRAC_1_SQRT_2).abs() < 1e-6,
            "fade out halfway"
        );
        assert!(at(95_999) < 0.001, "almost silent at the end");
        // Read from the middle of the fade in, the curve goes on from there.
        let mut later = vec![1f32; 100 * CHANNELS];
        shape.apply(&mut later, 0.5, rate);
        assert!((later[0] - std::f32::consts::FRAC_1_SQRT_2).abs() < 1e-6);
        // A curve up comes in sooner, one down later, the ends unmoved.
        for (curve, sooner) in [(600_000, true), (-600_000, false)] {
            let bent = Shape {
                fade_in_curve: curve,
                ..shape
            };
            let mut ones = vec![1f32; 96_000 * CHANNELS];
            bent.apply(&mut ones, 0.0, rate);
            let half = ones[24_000 * CHANNELS];
            assert_eq!(half > std::f32::consts::FRAC_1_SQRT_2, sooner, "{curve}: {half}");
            assert_eq!(ones[0], 0.0);
            assert_eq!(ones[60_000 * CHANNELS], 1.0);
        }
    }

    /// The fixture with only its first sound track heard, and that clip's sound set.
    fn first_track_with(sound: Sound, speed: Option<project::Speed>) -> Project {
        let mut p = project();
        let seq = p.active_sequence;
        if let Some(speed) = speed {
            let clip = p.active().unwrap().video_tracks[0].clips[0].id;
            p = Command::SetSpeed {
                sequence: seq,
                clip,
                speed,
            }
            .apply(&p)
            .unwrap();
        }
        let clip = p.active().unwrap().audio_tracks[0].clips[0].id;
        p = Command::SetSound {
            sequence: seq,
            sounds: vec![(clip, sound)],
        }
        .apply(&p)
        .unwrap();
        p.sequences[0].audio_tracks[0].solo = true;
        p
    }

    fn channel(buf: &[f32], which: usize) -> Vec<f32> {
        buf.iter().skip(which).step_by(CHANNELS).copied().collect()
    }

    #[test]
    fn a_clips_volume_and_pan_are_heard() {
        let plain = first_track_with(Sound::PLAIN, None);
        let mut mixer = Mixer::new(48_000);
        let mut buf = vec![0f32; 4_800 * CHANNELS];
        mixer.mix(&plain, plain.active().unwrap(), 0.5, &mut buf);
        let (l, r) = (loudness(&channel(&buf, 0)), loudness(&channel(&buf, 1)));
        assert!(l > 0.01 && r > 0.01, "{l} {r}");

        let quiet = first_track_with(
            Sound {
                gain_mdb: -6_000,
                ..Sound::PLAIN
            },
            None,
        );
        mixer.mix(&quiet, quiet.active().unwrap(), 0.5, &mut buf);
        let q = loudness(&channel(&buf, 0));
        assert!((q / l - 0.501).abs() < 0.005, "-6 dB: {}", q / l);

        let left = first_track_with(
            Sound {
                pan: -Sound::SIDE,
                ..Sound::PLAIN
            },
            None,
        );
        mixer.mix(&left, left.active().unwrap(), 0.5, &mut buf);
        let (pl, pr) = (loudness(&channel(&buf, 0)), loudness(&channel(&buf, 1)));
        assert!(pr < 1e-6, "nothing on the right: {pr}");
        assert!(
            (pl / l - std::f32::consts::SQRT_2).abs() < 0.01,
            "+3 dB on the left: {}",
            pl / l
        );

        let silent = first_track_with(
            Sound {
                gain_mdb: Sound::SILENT,
                ..Sound::PLAIN
            },
            None,
        );
        mixer.mix(&silent, silent.active().unwrap(), 0.5, &mut buf);
        assert_eq!(loudness(&buf), 0.0);
    }

    #[test]
    fn a_clips_own_lines_are_heard_at_moments_of_its_file() {
        let plain = first_track_with(Sound::PLAIN, None);
        let mut mixer = Mixer::new(48_000);
        let mut buf = vec![0f32; 4_800 * CHANNELS];
        let level_at = |p: &Project, mixer: &mut Mixer, buf: &mut Vec<f32>, at: f64| {
            mixer.mix(p, p.active().unwrap(), at, buf);
            (loudness(&channel(buf, 0)), loudness(&channel(buf, 1)))
        };
        let (l, _) = level_at(&plain, &mut mixer, &mut buf, 0.5);
        let clip = &plain.active().unwrap().audio_tracks[0].clips[0];
        let source = |s: f64| clip.source_in + project::Time::from_ratio((s * 1000.0) as i64, 1000).unwrap();
        let point = |s: f64, value| project::track_sound::LinePoint { at: source(s), value };
        // -6 dB from the start of its file to 0.6 s in, then down to -12 dB
        // at 0.7 s; the pan line all left from the start.
        let lines = project::ClipLines {
            volume: [point(0.0, -6_000), point(0.6, -6_000), point(0.7, -12_000)]
                .into_iter()
                .collect(),
            pan: [point(0.0, -Sound::SIDE)].into_iter().collect(),
        };
        let lined = Command::SetClipLines {
            sequence: plain.active_sequence,
            clip: clip.id,
            lines: Box::new(lines),
        }
        .apply(&plain)
        .unwrap();
        let (a, ar) = level_at(&lined, &mut mixer, &mut buf, 0.5);
        assert!(
            ((a / l) / std::f32::consts::SQRT_2 - 0.501).abs() < 0.01,
            "-6 dB, all left: {}",
            a / l
        );
        assert!(ar < 1e-6, "the pan line takes the clip's pan's place: {ar}");
        let (b, _) = level_at(&lined, &mut mixer, &mut buf, 0.8);
        let (b0, _) = level_at(&plain, &mut mixer, &mut buf, 0.8);
        assert!(
            ((b / b0) / std::f32::consts::SQRT_2 - 0.251).abs() < 0.01,
            "-12 dB: {}",
            b / b0
        );
    }

    /// Sample by sample, the faded mix over the plain one: the fade's own curve.
    fn fade_heard(speed: Option<project::Speed>) -> Vec<(usize, f32)> {
        let half_second = project::Time::from_ratio(1, 2).unwrap();
        let faded = first_track_with(
            Sound {
                fade_in: half_second,
                ..Sound::PLAIN
            },
            speed,
        );
        let plain = first_track_with(Sound::PLAIN, speed);
        let mut mixer = Mixer::new(48_000);
        let (mut a, mut b) = (vec![0f32; 48_000 * CHANNELS], vec![0f32; 48_000 * CHANNELS]);
        mixer.mix(&faded, faded.active().unwrap(), 0.0, &mut a);
        let mut mixer = Mixer::new(48_000);
        mixer.mix(&plain, plain.active().unwrap(), 0.0, &mut b);
        let (a, b) = (channel(&a, 0), channel(&b, 0));
        [0usize, 6_000, 12_000, 18_000, 24_000, 30_000]
            .iter()
            .map(|&i| {
                // The nearest sample loud enough to divide by.
                let j = (i..i + 200).find(|&j| b[j].abs() > 0.01).unwrap();
                (j, a[j] / b[j])
            })
            .collect()
    }

    #[test]
    fn a_fade_in_rises_on_a_sine_from_the_clips_start_whatever_its_speed() {
        for speed in [None, Some(project::Speed::new(1, 2).unwrap())] {
            for (frame, ratio) in fade_heard(speed) {
                let expected = fade(frame as f64 / 24_000.0);
                assert!(
                    (ratio - expected).abs() < 1e-4,
                    "at sample {frame} ({speed:?}): {ratio}, expected {expected}"
                );
            }
        }
    }

    #[test]
    fn a_slowed_clip_sounds_for_longer() {
        let p = project();
        let seq = p.active_sequence;
        let clip = p.active().unwrap().video_tracks[0].clips[0].id;
        let mut mixer = Mixer::new(48_000);
        let mut buf = vec![0f32; 4_800 * CHANNELS];
        mixer.mix(&p, p.active().unwrap(), 3.0, &mut buf);
        assert_eq!(loudness(&buf), 0.0, "past the clip at normal speed");
        let slow = Command::SetSpeed {
            sequence: seq,
            clip,
            speed: project::Speed::new(1, 2).unwrap(),
        }
        .apply(&p)
        .unwrap();
        mixer.mix(&slow, slow.active().unwrap(), 3.0, &mut buf);
        assert!(loudness(&buf) > 0.01, "half speed: still sounding");
    }

    /// The fixture's first sound track alone, its clips given `ramp`.
    fn first_track_ramped(ramp: project::Ramp) -> Project {
        let p = first_track_with(Sound::PLAIN, None);
        let clip = p.active().unwrap().video_tracks[0].clips[0].id;
        Command::SetRamp {
            sequence: p.active_sequence,
            clip,
            ramp,
        }
        .apply(&p)
        .unwrap()
    }

    /// How many times a channel crosses zero going up: its pitch, roughly.
    fn rises(samples: &[f32]) -> usize {
        samples
            .windows(2)
            .filter(|pair| pair[0] < 0.0 && pair[1] >= 0.0)
            .count()
    }

    fn key(at: project::Time, speed: project::Speed) -> project::SpeedKey {
        project::SpeedKey {
            at,
            speed,
            ease: project::Ease::Linear,
        }
    }

    #[test]
    fn a_ramp_at_one_speed_sounds_like_that_speed_and_carries_on_between_calls() {
        let half = project::Speed::new(1, 2).unwrap();
        let ramped = first_track_ramped(project::Ramp::new([key(project::Time::ZERO, half)]));
        let slowed = first_track_with(Sound::PLAIN, Some(half));
        let mut whole = vec![0f32; 24_000 * CHANNELS];
        Mixer::new(48_000).mix(&ramped, ramped.active().unwrap(), 0.25, &mut whole);
        let mut plain = vec![0f32; 24_000 * CHANNELS];
        Mixer::new(48_000).mix(&slowed, slowed.active().unwrap(), 0.25, &mut plain);
        let (a, b) = (channel(&whole, 0), channel(&plain, 0));
        assert!(loudness(&a) > 0.01, "it sounds");
        assert!((loudness(&a) / loudness(&b) - 1.0).abs() < 0.05);
        let (ra, rb) = (rises(&a) as f64, rises(&b) as f64);
        assert!((ra / rb - 1.0).abs() < 0.03, "the same pitch: {ra} and {rb}");
        // Mixed a little at a time, as playback does: the same sound.
        let mut mixer = Mixer::new(48_000);
        let mut pieces = Vec::new();
        for i in 0..50 {
            let mut block = vec![0f32; 480 * CHANNELS];
            mixer.mix(
                &ramped,
                ramped.active().unwrap(),
                0.25 + i as f64 * 0.01,
                &mut block,
            );
            pieces.extend(block);
        }
        let largest = pieces
            .iter()
            .zip(&whole)
            .map(|(x, y)| (x - y).abs())
            .fold(0f32, f32::max);
        assert!(largest < 1e-3, "pieces differ by up to {largest}");
    }

    #[test]
    fn a_ramp_down_to_half_speed_drops_the_pitch_an_octave() {
        let ramp = project::Ramp::new([
            key(project::Time::from_ratio(1, 2).unwrap(), project::Speed::NORMAL),
            key(project::Time::seconds(1), project::Speed::new(1, 2).unwrap()),
        ]);
        let ramped = first_track_ramped(ramp);
        let mut buf = vec![0f32; 96_000 * CHANNELS];
        Mixer::new(48_000).mix(&ramped, ramped.active().unwrap(), 0.0, &mut buf);
        let left = channel(&buf, 0);
        let (before, after) = (
            rises(&left[0..19_200]) as f64,
            rises(&left[57_600..76_800]) as f64,
        );
        assert!(before > 20.0, "a tone: {before}");
        assert!((before / after - 2.0).abs() < 0.1, "{before} then {after}");
    }

    #[test]
    fn a_nested_timeline_sounds_as_its_clips_did() {
        let p = project();
        let seq = p.active_sequence;
        let picture = p.active().unwrap().video_tracks[0].clips[0].id;
        let mut direct = vec![0.0f32; 4_800 * CHANNELS];
        Mixer::new(48_000).mix(&p, p.active().unwrap(), 0.5, &mut direct);
        let nested = Command::NestClips {
            sequence: seq,
            clips: vec![picture],
            name: "Inner".into(),
        }
        .apply(&p)
        .unwrap();
        let outer = nested.active().unwrap();
        assert!(
            outer
                .audio_tracks
                .iter()
                .all(|t| t.clips.iter().all(|c| c.nested().is_some()))
        );
        let mut heard = vec![0.0f32; 4_800 * CHANNELS];
        Mixer::new(48_000).mix(&nested, outer, 0.5, &mut heard);
        assert!(loudness(&direct) > 0.001);
        let most = direct
            .iter()
            .zip(&heard)
            .map(|(a, b)| (a - b).abs())
            .fold(0.0f32, f32::max);
        assert!(most < 1e-4, "the same samples, differing by up to {most}");
        // At half speed the nested timeline plays half as far in the same time.
        let slow = Command::SetSpeed {
            sequence: seq,
            clip: outer.video_tracks[0].clips[0].id,
            speed: project::Speed::new(1, 2).unwrap(),
        }
        .apply(&nested)
        .unwrap();
        let mut slowed = vec![0.0f32; 4_800 * CHANNELS];
        Mixer::new(48_000).mix(&slow, slow.active().unwrap(), 1.0, &mut slowed);
        assert!(loudness(&slowed) > 0.001, "still heard");
    }

    /// The fixture nested whole, its outer clip given `speed` or `ramp`.
    fn nested_at(speed: Option<project::Speed>, ramp: Option<project::Ramp>) -> Project {
        let p = project();
        let seq = p.active_sequence;
        let picture = p.active().unwrap().video_tracks[0].clips[0].id;
        let mut p = Command::NestClips {
            sequence: seq,
            clips: vec![picture],
            name: "Inner".into(),
        }
        .apply(&p)
        .unwrap();
        let clip = p.active().unwrap().video_tracks[0].clips[0].id;
        if let Some(speed) = speed {
            p = Command::SetSpeed {
                sequence: seq,
                clip,
                speed,
            }
            .apply(&p)
            .unwrap();
        }
        if let Some(ramp) = ramp {
            p = Command::SetRamp {
                sequence: seq,
                clip,
                ramp,
            }
            .apply(&p)
            .unwrap();
        }
        p
    }

    /// The outer timeline's sound track mixed a piece of `block` at a time
    /// from `from`, as the feeder mixes it; and how many nested mixers it made.
    fn track_in_pieces(p: &Project, from: f64, frames: usize, block: usize) -> (Vec<f32>, u64) {
        let track = &p.active().unwrap().audio_tracks[0];
        let mut mixer = Mixer::new(48_000);
        let mut out = vec![0f32; frames * CHANNELS];
        for (n, chunk) in out.chunks_mut(block * CHANNELS).enumerate() {
            mixer.mix_track(p, track, from + (n * block) as f64 / 48_000.0, chunk);
        }
        (out, mixer.made)
    }

    /// A nested timeline mixed a piece at a time carries on: its mixer is
    /// made once, at a speed whose rate is rounded too, and in pieces it
    /// sounds as mixed in one go.
    #[test]
    fn a_nested_timeline_carries_on_without_jumping() {
        for speed in [None, Some(project::Speed::new(7, 10).unwrap())] {
            let p = nested_at(speed, None);
            let (pieces, made) = track_in_pieces(&p, 0.25, 48_000, 800);
            assert_eq!(made, 1, "{speed:?}: made once");
            let (whole, _) = track_in_pieces(&p, 0.25, 48_000, 48_000);
            assert!(loudness(&whole) > 0.01);
            assert!(pieces == whole, "{speed:?}: the same samples");
        }
    }

    /// A ramp on a nested clip at one speed sounds like that speed (the
    /// same loudness and pitch), and its mixer carries on between calls.
    #[test]
    fn a_ramped_nested_timeline_follows_its_ramp_and_carries_on() {
        let half = project::Speed::new(1, 2).unwrap();
        let ramped = nested_at(None, Some(project::Ramp::new([key(project::Time::ZERO, half)])));
        let slowed = nested_at(Some(half), None);
        let (a, made) = track_in_pieces(&ramped, 0.25, 24_000, 480);
        assert_eq!(made, 1, "made once");
        let (b, _) = track_in_pieces(&slowed, 0.25, 24_000, 480);
        let (a, b) = (channel(&a, 0), channel(&b, 0));
        assert!(loudness(&a) > 0.01, "it sounds");
        assert!((loudness(&a) / loudness(&b) - 1.0).abs() < 0.05);
        let (ra, rb) = (rises(&a) as f64, rises(&b) as f64);
        assert!((ra / rb - 1.0).abs() < 0.03, "the same pitch: {ra} and {rb}");
        // A jump back makes it again.
        let track = &ramped.active().unwrap().audio_tracks[0];
        let mut mixer = Mixer::new(48_000);
        let mut buf = vec![0f32; 480 * CHANNELS];
        mixer.mix_track(&ramped, track, 1.0, &mut buf);
        mixer.mix_track(&ramped, track, 0.25, &mut buf);
        assert_eq!(mixer.made, 2);
    }

    fn imported(name: &str) -> Project {
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../media/tests/fixtures")
            .join(name);
        let p = Project::new_automatic("T");
        let seq = p.active_sequence;
        let media = media::describe(&fixture).unwrap();
        Command::Import { sequence: seq, media }.apply(&p).unwrap()
    }

    /// Each sound clip mixed a block at a time, as export (800 samples, a
    /// frame at 60 per second) and playback (1 024) mix, is exactly its file
    /// read straight through from where the clip starts in it: the mixer
    /// never jumps while a clip carries on, whatever the file's timestamps
    /// say. On the recording whose Opus sound is timed in rounded
    /// milliseconds; on one whose sound starts before its picture and one
    /// whose sound starts after it; from the file's start and from the
    /// middle; with the clip at the timeline's start and later.
    #[test]
    fn mixed_a_block_at_a_time_a_clip_is_its_file_read_straight() {
        let third = Time::from_ratio(1, 3).unwrap();
        let quarter = Time::from_ratio(1, 4).unwrap();
        for file in ["game-3-audio.mkv", "sound-offset.mkv"] {
            let p = imported(file);
            let tracks = p.active().unwrap().audio_tracks.len();
            assert!(tracks >= 2, "{file}");
            for track in 0..tracks {
                for (source_in, start) in [(Time::ZERO, Time::ZERO), (third, Time::ZERO), (third, quarter)] {
                    for block in [800usize, 1_024] {
                        let mut q = p.clone();
                        let seq = &mut q.sequences[0];
                        seq.audio_tracks[track].solo = true;
                        let clip = &mut seq.audio_tracks[track].clips[0];
                        clip.source_in = source_in;
                        clip.start = start;
                        clip.duration = Time::from_ratio(1, 2).unwrap();
                        let (media, stream) = (q.media[&clip.media].path.clone(), clip.stream);

                        let mut mixer = Mixer::new(48_000);
                        let mut mixed = vec![0f32; 48_000 * CHANNELS];
                        for (n, chunk) in mixed.chunks_mut(block * CHANNELS).enumerate() {
                            mixer.mix(&q, q.active().unwrap(), (n * block) as f64 / 48_000.0, chunk);
                        }
                        let jumps: u64 = mixer.decoders.iter().map(|o| o.decoder.seeks()).sum();
                        let expected = u64::from(source_in != Time::ZERO);
                        assert_eq!(
                            jumps, expected,
                            "{file} stream {stream}: jumps only to the clip's start"
                        );
                        let mut straight = AudioDecoder::open(&media, stream, 48_000).unwrap();
                        if source_in != Time::ZERO {
                            straight.seek(source_in.as_secs_f64());
                        }
                        let mut read = vec![0f32; 24_000 * CHANNELS];
                        straight.read(&mut read);
                        let first = (start.as_secs_f64() * 48_000.0).round() as usize * CHANNELS;
                        let heard = &mixed[first..first + read.len()];
                        let what = format!(
                            "{file} stream {stream} from {source_in:?} at {start:?} in blocks of {block}"
                        );
                        assert!(loudness(heard) > 0.01, "{what}: it sounds");
                        let off = heard
                            .iter()
                            .zip(&read)
                            .map(|(a, b)| (a - b).abs())
                            .fold(0f32, f32::max);
                        assert!(off < 1e-6, "{what}: off by {off}");
                        assert!(
                            mixed[..first].iter().all(|s| *s == 0.0),
                            "{what}: silent before the clip"
                        );
                        assert!(
                            mixed[first + read.len()..].iter().all(|s| *s == 0.0),
                            "{what}: silent after the clip"
                        );
                    }
                }
            }
        }
    }

    /// At a speed whose reading rate is rounded (seven tenths: 68 571 a
    /// second for 68 571.4), the file's place worked out from the timeline
    /// and the samples read part by a fraction of a sample a block; a clip
    /// carrying on still never jumps, and sounds as mixed in one go.
    #[test]
    fn at_another_speed_a_clip_carries_on_without_jumping() {
        let p = first_track_with(Sound::PLAIN, Some(project::Speed::new(7, 10).unwrap()));
        let seq = p.active().unwrap();
        let mut whole = vec![0f32; 96_000 * CHANNELS];
        Mixer::new(48_000).mix(&p, seq, 0.0, &mut whole);
        let mut mixer = Mixer::new(48_000);
        let mut pieces = vec![0f32; 96_000 * CHANNELS];
        for (n, chunk) in pieces.chunks_mut(800 * CHANNELS).enumerate() {
            mixer.mix(&p, seq, (n * 800) as f64 / 48_000.0, chunk);
        }
        assert!(loudness(&whole) > 0.01);
        assert!(pieces == whole, "the same samples");
        let jumps: u64 = mixer.decoders.iter().map(|o| o.decoder.seeks()).sum();
        assert_eq!(jumps, 0);
    }
}
