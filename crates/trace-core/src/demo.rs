//! Makes a realistic trace, so that the viewer can be tried without another program.
//!
//! The made-up program renders at about 60 frames per second and has three threads: render,
//! physics and audio. Now and then something takes far too long, on purpose.

use std::io::Write;

use trace_format::{
    Color, Compression, Event, EventKind, Program, StringDef, StringId, ThreadDef, ThreadId,
    Timestamp, TraceWriter, WriteError,
};

/// The most frames a demo can have (ten minutes).
pub const MAX_FRAMES: u32 = 36_000;

const MICROSECOND: u64 = 1_000;
/// 256 samples at 48 kHz.
const AUDIO_BLOCK: u64 = 5_333_333;

/// What to generate. The same settings always give the same trace.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DemoConfig {
    /// Changes the small random differences between frames.
    pub seed: u64,
    /// Number of rendered frames, at most [`MAX_FRAMES`].
    pub frames: u32,
}

impl Default for DemoConfig {
    /// 600 frames, about ten seconds.
    fn default() -> Self {
        Self {
            seed: 1,
            frames: 600,
        }
    }
}

/// A deliberate problem in a rendered frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Spike {
    /// The render thread loads a texture from disk.
    TextureLoad,
    /// Too many collisions; the render thread waits for physics.
    PhysicsOverload,
}

/// Which problem the frame with this number has, if any. Independent of the seed.
pub fn spike_in_frame(frame: u32) -> Option<Spike> {
    if frame % 97 == 60 {
        Some(Spike::TextureLoad)
    } else if frame % 151 == 110 {
        Some(Spike::PhysicsOverload)
    } else {
        None
    }
}

/// Whether this audio block takes longer than it may, so that the sound would crackle.
pub fn audio_block_is_late(block: u32) -> bool {
    block % 431 == 300
}

macro_rules! names {
    ($($name:ident = $text:literal $(, $r:literal $g:literal $b:literal)?;)*) => {
        #[derive(Clone, Copy)]
        #[repr(u32)]
        enum N { $($name),* }

        fn name_table() -> Vec<StringDef> {
            vec![$(StringDef {
                id: N::$name.id(),
                text: $text.to_owned(),
                color: None$(.or(Some(Color { r: $r, g: $g, b: $b })))?,
            }),*]
        }
    };
}

names! {
    Frame = "Frame";
    RenderFrame = "Render Frame";
    Culling = "Culling";
    Shadows = "Shadows";
    DrawScene = "Draw Scene";
    DrawMesh = "Draw Mesh";
    PostEffects = "Post Effects";
    LoadTexture = "Load Texture", 220 60 50;
    WaitForPhysics = "Wait for Physics", 130 130 130;
    Present = "Present", 90 100 110;
    PhysicsStep = "Physics Step";
    BroadPhase = "Broad Phase";
    NarrowPhase = "Narrow Phase";
    Solver = "Solver";
    AudioBlock = "Audio Block";
    Synth = "Synth";
    Reverb = "Reverb";
    Mixer = "Mixer";
    LoadPreset = "Load Preset", 220 60 50;
    DrawCalls = "Draw Calls";
    Memory = "Memory MB";
    AudioLoad = "Audio Load %";
}

impl N {
    const fn id(self) -> StringId {
        StringId(self as u32)
    }
}

/// Small random number generator (SplitMix64). Gives the same numbers on every system.
struct Random(u64);

impl Random {
    /// A number from `low` to `high`, both included.
    fn between(&mut self, low: u64, high: u64) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^= z >> 31;
        low + z % (high - low + 1)
    }

    fn microseconds(&mut self, low: u64, high: u64) -> u64 {
        self.between(low * MICROSECOND, high * MICROSECOND)
    }
}

/// The events of one thread and its current time.
struct Track {
    now: u64,
    random: Random,
    events: Vec<Event>,
}

impl Track {
    fn new(seed: u64) -> Self {
        Self {
            now: 0,
            random: Random(seed),
            events: Vec::new(),
        }
    }

    fn record(&mut self, kind: EventKind) {
        self.events.push(Event {
            time: Timestamp(self.now),
            kind,
        });
    }

    fn zone(&mut self, name: N, work: impl FnOnce(&mut Self)) {
        self.record(EventKind::ZoneBegin { name: name.id() });
        work(self);
        self.record(EventKind::ZoneEnd);
    }

    /// A zone without inner zones that takes a random time between the limits.
    fn work(&mut self, name: N, low_us: u64, high_us: u64) {
        self.zone(name, |t| t.now += t.random.microseconds(low_us, high_us));
    }

    fn pause(&mut self, low_us: u64, high_us: u64) {
        self.now += self.random.microseconds(low_us, high_us);
    }

    fn mark(&mut self, name: N) {
        self.record(EventKind::FrameMark { name: name.id() });
    }

    fn count(&mut self, name: N, value: f64) {
        self.record(EventKind::Counter {
            name: name.id(),
            value,
        });
    }
}

/// Writes a demo trace and returns the output.
pub fn write_demo<W: Write>(output: W, config: DemoConfig) -> Result<W, WriteError> {
    // Distinct, unrelated random numbers for each thread.
    let mut seeds = Random(config.seed);
    let mut new_track = || Track::new(seeds.between(0, u64::MAX - 1));
    let (mut render, mut physics, mut audio) = (new_track(), new_track(), new_track());

    render.mark(N::Frame);
    for frame in 0..config.frames.min(MAX_FRAMES) {
        let spike = spike_in_frame(frame);
        physics_step(&mut physics, render.now, spike);
        render_frame(&mut render, frame, physics.now, spike);
    }
    audio.mark(N::AudioBlock);
    let mut block = 0;
    while audio.now < render.now {
        audio_block(&mut audio, block);
        block += 1;
    }

    let tracks = [
        ("Render Thread", render),
        ("Physics Thread", physics),
        ("Audio Thread", audio),
    ];
    let mut writer = TraceWriter::new(output, Compression::Lz4)?;
    writer.write_program(&Program {
        name: "Demo".to_owned(),
        build: String::new(),
    })?;
    writer.write_strings(&name_table())?;
    let mut end = 0;
    for (id, (name, track)) in (0..).map(ThreadId).zip(tracks) {
        let name = name.to_owned();
        writer.write_threads(&[ThreadDef { id, name }])?;
        writer.write_events(id, 0, &track.events)?;
        end = end.max(track.now);
    }
    writer.finish(Timestamp(end))
}

fn render_frame(t: &mut Track, frame: u32, physics_done: u64, spike: Option<Spike>) {
    // At most 15.5 ms of normal work, so a frame is only late if it has a spike.
    let deadline = t.now + t.random.microseconds(16_400, 16_900);
    let meshes = t.random.between(12, 24);
    t.zone(N::RenderFrame, |t| {
        t.pause(20, 60);
        t.work(N::Culling, 400, 900);
        t.work(N::Shadows, 1_500, 2_500);
        if spike == Some(Spike::TextureLoad) {
            t.work(N::LoadTexture, 22_000, 38_000);
        }
        t.zone(N::DrawScene, |t| {
            for _ in 0..meshes {
                t.work(N::DrawMesh, 80, 300);
                t.pause(2, 10);
            }
        });
        t.work(N::PostEffects, 900, 1_600);
        if physics_done > t.now {
            t.zone(N::WaitForPhysics, |t| t.now = physics_done);
        }
    });
    t.count(N::DrawCalls, (meshes * 85) as f64);
    t.count(N::Memory, 850.0 + f64::from(frame % 300) * 0.25);
    t.zone(N::Present, |t| {
        t.now = deadline.max(t.now + 200 * MICROSECOND);
    });
    t.mark(N::Frame);
}

fn physics_step(t: &mut Track, frame_start: u64, spike: Option<Spike>) {
    t.now = t.now.max(frame_start);
    t.pause(50, 200);
    t.zone(N::PhysicsStep, |t| {
        t.work(N::BroadPhase, 300, 600);
        if spike == Some(Spike::PhysicsOverload) {
            t.work(N::NarrowPhase, 25_000, 34_000);
        } else {
            t.work(N::NarrowPhase, 800, 1_800);
        }
        for _ in 0..4 {
            t.work(N::Solver, 200, 500);
        }
    });
}

fn audio_block(t: &mut Track, block: u32) {
    let start = t.now;
    t.zone(N::AudioBlock, |t| {
        for _ in 0..3 {
            t.work(N::Synth, 250, 450);
        }
        if audio_block_is_late(block) {
            t.work(N::LoadPreset, 6_000, 9_000);
        }
        t.work(N::Reverb, 500, 800);
        t.work(N::Mixer, 100, 200);
    });
    let used = t.now - start;
    t.count(N::AudioLoad, (used * 1_000 / AUDIO_BLOCK) as f64 / 10.0);
    t.now = t.now.max(start + AUDIO_BLOCK);
    t.mark(N::AudioBlock);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stats::{frame_stats, top_consumers};
    use crate::{Trace, load};
    use trace_format::Ending;

    fn demo(seed: u64, frames: u32) -> (Vec<u8>, Trace) {
        let bytes = write_demo(Vec::new(), DemoConfig { seed, frames }).unwrap();
        let trace = load(&bytes[..]).unwrap();
        (bytes, trace)
    }

    #[test]
    fn the_same_seed_gives_the_same_trace() {
        assert_eq!(demo(1, 50).0, demo(1, 50).0);
        assert_ne!(demo(1, 50).0, demo(2, 50).0);
    }

    #[test]
    fn it_has_three_healthy_threads() {
        let (_, trace) = demo(1, 200);
        assert_eq!(trace.ending, Ending::Clean);
        let names: Vec<_> = trace.threads.iter().map(|t| &*t.name).collect();
        assert_eq!(names, ["Render Thread", "Physics Thread", "Audio Thread"]);
        for thread in &trace.threads {
            assert!(thread.zones.len() > 200);
            assert_eq!((thread.stray_ends, thread.dropped), (0, 0));
            assert!(thread.zones.iter().all(|zone| !zone.unfinished));
        }
        assert_eq!(trace.counters.len(), 3);
    }

    #[test]
    fn exactly_the_planned_frames_are_late() {
        for seed in 0..5 {
            let (_, trace) = demo(seed, 600);
            let series = &trace.frame_series[0];
            assert_eq!(series.frames().len(), 600);
            for frame in series.frames() {
                let late = frame.range.duration() > 20_000 * MICROSECOND;
                assert_eq!(late, spike_in_frame(frame.id.0).is_some(), "{frame:?}");
            }
            let blocks = &trace.frame_series[1];
            for block in blocks.frames() {
                let late = block.range.duration() > AUDIO_BLOCK;
                assert_eq!(late, audio_block_is_late(block.id.0), "{block:?}");
            }
            assert!(blocks.frames().any(|block| audio_block_is_late(block.id.0)));
        }
    }

    #[test]
    fn a_spike_can_be_explained_by_its_zones() {
        let (_, trace) = demo(1, 200);
        let render = &trace.frame_series[0];
        let biggest = |frame: usize| {
            let frame = render.frames().nth(frame).unwrap();
            let top = top_consumers(&trace, frame.range, Some(render.thread));
            trace.name(top[0].name).text.clone()
        };
        assert_eq!(spike_in_frame(60), Some(Spike::TextureLoad));
        assert_eq!(biggest(60), "Load Texture");
        assert_eq!(spike_in_frame(110), Some(Spike::PhysicsOverload));
        assert_eq!(biggest(110), "Wait for Physics");
    }

    #[test]
    fn zero_frames_are_a_valid_trace() {
        let (_, trace) = demo(1, 0);
        assert_eq!(frame_stats(&trace.frame_series[0]), None);
    }
}
