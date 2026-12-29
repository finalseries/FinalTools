//! The sound of a film. What each source gives is laid on one line of time, by
//! when it was heard, and the parts that belong in the film are taken from it.
//! A place on the line or in the film is a count of samples.
use super::SECOND;
use ft_common::tr;
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;

/// Samples in a second, for each of the two sides.
pub const HEARD: u32 = 48_000;
/// Left and right, from -1 to 1.
pub type Frame = [f32; 2];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// What the default playback device plays (SC-REQ-1115).
    System,
    Microphone,
}

/// How loud a source gets into the film, in percent (SC-REQ-1139).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "u16", into = "u16")]
pub struct Volume(u16);

impl Volume {
    /// As the source gives it.
    pub const PLAIN: Self = Self(100);
    pub const MOST: Self = Self(200);

    /// `part` is from 0 to 1, as on a slider. Between two marks it takes the nearer one.
    pub fn at(part: f32) -> Self {
        const STEP: f32 = 5.;
        let most = f32::from(Self::MOST.0);
        Self(((part.clamp(0., 1.) * most / STEP).round() * STEP) as u16)
    }

    pub fn part(self) -> f32 {
        f32::from(self.0) / f32::from(Self::MOST.0)
    }

    pub fn percent(self) -> u16 {
        self.0
    }

    pub fn gain(self) -> f32 {
        f32::from(self.0) / 100.
    }
}

impl Default for Volume {
    fn default() -> Self {
        Self::PLAIN
    }
}

impl TryFrom<u16> for Volume {
    type Error = &'static str;

    fn try_from(percent: u16) -> Result<Self, Self::Error> {
        (percent <= Self::MOST.0).then_some(Self(percent)).ok_or("invalid volume")
    }
}

impl From<Volume> for u16 {
    fn from(volume: Volume) -> Self {
        volume.0
    }
}

/// A microphone, as Windows tells it from the others and as it calls it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Microphone {
    pub id: String,
    pub name: String,
}

/// What the sound panel keeps. It belongs to this computer, so it is not one of
/// the settings and in no backup.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Sounds {
    /// None follows the default of Windows (SC-REQ-1138).
    pub microphone: Option<Microphone>,
    pub system_volume: Volume,
    pub microphone_volume: Volume,
}

impl Sounds {
    pub fn volume(&self, source: Source) -> Volume {
        match source {
            Source::System => self.system_volume,
            Source::Microphone => self.microphone_volume,
        }
    }

    pub fn set_volume(&mut self, source: Source, to: Volume) {
        match source {
            Source::System => self.system_volume = to,
            Source::Microphone => self.microphone_volume = to,
        }
    }
}

/// Why nothing is heard.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Deaf {
    NoDevice,
    /// The privacy settings of Windows.
    Denied,
    /// Another program has it for itself, or it does not work.
    Other,
}

impl Source {
    /// Before the recording: it would have no sound of this source.
    pub fn why(self, deaf: Deaf) -> &'static str {
        match (self, deaf) {
            (Self::Microphone, Deaf::NoDevice) => tr!("没有找到麦克风", "No microphone was found"),
            (Self::Microphone, Deaf::Denied) => tr!("Windows 的隐私设置不允许使用麦克风", "Microphone access is turned off in Windows privacy settings"),
            (Self::Microphone, Deaf::Other) => tr!("无法使用麦克风", "The microphone can’t be used"),
            (Self::System, Deaf::NoDevice) => tr!("没有播放设备，录不到电脑声音", "Without a playback device, there’s no computer audio"),
            (Self::System, _) => tr!("录不到电脑声音", "Computer audio can’t be recorded"),
        }
    }
}

/// What is said while it records and these can not be heard (SC-EDGE-1103).
pub fn silent(sources: &[Source]) -> Option<&'static str> {
    match sources {
        [] => None,
        [Source::System] => Some(tr!("电脑声音不可用，这段时间是静音", "No computer audio for now")),
        [Source::Microphone] => Some(tr!("麦克风不可用，这段时间是静音", "No microphone sound for now")),
        _ => Some(tr!("声音设备不可用，这段时间是静音", "No sound for now")),
    }
}

/// The place that belongs to a time.
pub fn sample(time: u64) -> u64 {
    // 48 000 in 10 000 000.
    time * 3 / 625
}

/// When the sample at a place begins.
pub fn sample_time(place: u64) -> u64 {
    place * 625 / 3
}

/// Kept until somebody takes it.
const MOST: usize = 10 * HEARD as usize;
/// Further off than this and it is another piece of sound: 30 ms.
const JUMP: i64 = HEARD as i64 * 30 / 1000;
/// The same after a break that the device tells of: 3 ms.
const BREAK: i64 = HEARD as i64 * 3 / 1000;
/// The clock of a device runs a little faster or slower than that of the
/// system. From 10 ms on it is brought back, by a 500th, which nobody hears.
const DRIFT: f64 = HEARD as f64 / 100.;
const BEND: f64 = 1. / 500.;

/// What one source gave.
#[derive(Clone, Debug, Default)]
pub struct Line {
    kept: VecDeque<Frame>,
    /// The place after the last one that is kept.
    end: u64,
    /// The last four that came in. New ones are made between the middle two.
    last: [Frame; 4],
    phase: f64,
    /// How much more than one step the next one is.
    bend: f64,
    /// How far the line is behind the device, without the jitter.
    behind: f64,
}

impl Line {
    /// `at` is the time of the first one. `broken`: the device lost some
    /// before them.
    pub fn hear(&mut self, at: u64, frames: &[Frame], broken: bool) {
        let mut frames = frames;
        let place = sample(at);
        let off = place as i64 - self.end as i64;
        if off.abs() > if broken { BREAK } else { JUMP } {
            if off > MOST as i64 {
                self.kept.clear();
                self.end = place;
            }
            // Silence where there was nothing, and nothing twice.
            while self.end < place {
                self.add([0.; 2]);
            }
            let twice = (self.end - place) as usize;
            frames = frames.get(twice..).unwrap_or_default();
            (self.last, self.phase, self.bend, self.behind) = ([[0.; 2]; 4], 0., 0., 0.);
        } else {
            self.behind += (off as f64 - self.behind) / 16.;
            if self.bend == 0. && self.behind.abs() > DRIFT {
                self.bend = -BEND.copysign(self.behind);
            }
        }
        // Smaller steps make more of them.
        let there = |line: &Self| line.behind * line.bend >= 0.;
        for &frame in frames {
            self.last = [self.last[1], self.last[2], self.last[3], frame];
            while self.phase < 1. {
                if self.phase < 2. * BEND && there(self) {
                    (self.phase, self.bend) = (0., 0.);
                }
                let next = between(&self.last, self.phase as f32);
                self.add(next);
                self.phase += 1. + self.bend;
            }
            self.phase -= 1.;
        }
    }

    fn add(&mut self, frame: Frame) {
        if self.kept.len() == MOST {
            self.kept.pop_front();
        }
        self.kept.push_back(frame);
        self.end += 1;
    }

    /// Up to where it is known.
    pub fn end(&self) -> u64 {
        self.end
    }

    /// Adds what was heard from this place on, and forgets all before the end
    /// of it. Where nothing is known is silence.
    pub fn take(&mut self, from: u64, out: &mut [Frame]) {
        let to = from + out.len() as u64;
        let first = self.end - self.kept.len() as u64;
        self.kept.drain(..(from.clamp(first, self.end) - first) as usize);
        let first = self.end - self.kept.len() as u64;
        let known = (to.clamp(first, self.end) - first) as usize;
        let skip = (first.saturating_sub(from) as usize).min(out.len());
        for (out, heard) in out[skip..].iter_mut().zip(self.kept.drain(..known)) {
            out[0] += heard[0];
            out[1] += heard[1];
        }
    }
}

/// On the smooth curve through the four, between the middle two.
// The cubic of Catmull and Rom. At 0 it is the second of them.
fn between(p: &[Frame; 4], t: f32) -> Frame {
    if t == 0. {
        return p[1];
    }
    std::array::from_fn(|side| {
        let [a, b, c, d] = p.map(|frame| frame[side]);
        b + 0.5 * t * (c - a + t * (2. * a - 5. * b + 4. * c - d + t * (3. * (b - c) + d - a)))
    })
}

/// A piece of the film that is ready for its sound.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Piece {
    /// Where it is on the lines, and in the film.
    pub heard: u64,
    pub film: u64,
    pub count: usize,
}

#[derive(Clone, Copy, Debug)]
struct Part {
    heard: u64,
    film: u64,
    /// In the film. None while it goes on.
    end: Option<u64>,
}

/// Which parts of the lines are in the film: all but the pauses (SC-REQ-1105).
#[derive(Clone, Debug, Default)]
pub struct Track {
    parts: VecDeque<Part>,
    done: u64,
}

impl Track {
    /// `now` is that of the clock, `film` that of the film.
    pub fn run(&mut self, now: u64, film: u64) {
        self.parts.push_back(Part { heard: sample(now), film: sample(film), end: None });
    }

    pub fn pause(&mut self, film: u64) {
        if let Some(part) = self.parts.back_mut() {
            part.end.get_or_insert(sample(film));
        }
    }

    /// The next one of at most `most`, of what was heard before `until`.
    pub fn next(&mut self, until: u64, most: usize) -> Option<Piece> {
        while let Some(part) = self.parts.front() {
            let known = part.film + sample(until).saturating_sub(part.heard);
            let to = part.end.map_or(known, |end| known.min(end));
            if to > self.done {
                let count = ((to - self.done) as usize).min(most);
                let piece = Piece { heard: part.heard + (self.done - part.film), film: self.done, count };
                self.done += count as u64;
                return Some(piece);
            }
            if part.end.is_none_or(|end| self.done < end) {
                return None;
            }
            self.parts.pop_front();
        }
        None
    }

    /// Nothing more comes, for all of it is there or in a part that goes on.
    pub fn over(&self) -> bool {
        self.parts.iter().all(|part| part.end.is_some_and(|end| end <= self.done))
    }

    /// Silence up to the end of the film, when it is over.
    pub fn rest(&mut self, film: u64, most: usize) -> Option<Piece> {
        let count = (sample(film).saturating_sub(self.done) as usize).min(most);
        let piece = Piece { heard: 0, film: self.done, count };
        self.done += count as u64;
        (count > 0).then_some(piece)
    }
}

/// Two sources together, or one that was made louder, can be more than there is
/// room for. From here on they are made softer, instead of being cut off.
const KNEE: f32 = 0.8;

/// As 16 bits, left and right in turn. `loud` is whether they can be too loud.
pub fn pcm(frames: &[Frame], loud: bool, out: &mut Vec<u8>) {
    out.clear();
    for &x in frames.as_flattened() {
        let over = x.abs() - KNEE;
        let x = if loud && over > 0. {
            let room = 1. - KNEE;
            (KNEE + room * over / (over + room)).copysign(x)
        } else {
            x.clamp(-1., 1.)
        };
        out.extend(((x * f32::from(i16::MAX)).round() as i16).to_le_bytes());
    }
}

/// The steps of the level on the bar, each of them one decibel.
pub const LEVELS: u8 = 60;
/// Below this nobody hears anything: -60 dBFS (SC-REQ-1141).
const SILENT: f32 = 0.001;

/// How many of them are lit. None is for what is silent.
pub fn level(peak: f32) -> u8 {
    let steps = f32::from(LEVELS) + 20. * peak.max(1e-6).log10();
    steps.ceil().clamp(0., f32::from(LEVELS)) as u8
}

/// How long a microphone may give nothing before that is said (SC-REQ-1141).
const PATIENCE: u64 = 5 * SECOND;

/// Whether a microphone that was turned on, or changed, has given anything yet.
#[derive(Clone, Copy, Debug, Default)]
pub struct Quiet {
    since: Option<u64>,
    heard: bool,
}

impl Quiet {
    /// `peak` is the loudest since the last look, before the volume. None while
    /// the microphone is not open. True if there was nothing for too long.
    pub fn look(&mut self, now: u64, peak: Option<f32>) -> bool {
        let Some(peak) = peak else {
            self.since = None;
            return false;
        };
        self.heard |= peak >= SILENT;
        !self.heard && now - *self.since.get_or_insert(now) >= PATIENCE
    }
}

/// The longest a source is waited for. After that it was silent.
pub const LATE: u64 = SECOND * 3 / 10;
