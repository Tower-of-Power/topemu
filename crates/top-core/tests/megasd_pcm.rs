// SPDX-License-Identifier: MPL-2.0
//! Authored PCM script and tones. Vendor units plus the `single-source (GPGX)`
//! latency, volume, fade and resume contract of `crates/top-cart/src/megasd.rs`
//! (behaviour notes 3 and 4); no claim of hardware measurement. The independent
//! oracle uses a rational absolute source coordinate, not the device's cursor
//! helpers.
use sha2::{Digest, Sha256};
use std::{fs, num::NonZeroU64, path::PathBuf, process::Command};
use top_cart::megasd::{Config, Track};
use top_core::av::{AudioSink, PcmBatch};
use top_core::{
    Board, CdSector, CdToc, CdTrack, Event, Flow, Inspect, MasterSlot, Md, MdOptions, Observer,
    Play, ProbeEvent, Rewind, RunOutcome, System, TableKind, Time,
};
struct Scratch(PathBuf);
impl Drop for Scratch {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}
fn rom() -> (Vec<u8>, Scratch) {
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let scratch = Scratch(std::env::temp_dir().join(format!(
        "top-mdplus-pcm-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    )));
    fs::create_dir(&scratch.0).unwrap();
    let script = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../testroms/megasd/build.sh");
    let output = Command::new("bash")
        .arg(script)
        .arg(&scratch.0)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    (
        fs::read(scratch.0.join("megasd-playback.md")).unwrap(),
        scratch,
    )
}
fn tone(position: u64) -> [i16; 2] {
    if position < 150 * 588 {
        return [0; 2];
    }
    let amplitude = 4000 + i16::try_from((position / 588 - 150) / 3).unwrap() * 1000;
    [
        if position % 23 < 11 {
            amplitude
        } else {
            -amplitude
        },
        if position % 13 < 6 {
            -amplitude / 2
        } else {
            amplitude / 2
        },
    ]
}
fn media() -> (CdToc, [Track; 4], Config) {
    let metadata = core::array::from_fn(|i| Track {
        start_sector: 150 + u32::try_from(i).unwrap() * 3,
        length_sectors: 3,
        cue_loop: if i == 2 {
            1
        } else if i == 3 {
            2
        } else {
            0
        },
        cue_offset_sectors: u32::from(i == 2),
    });
    let tracks: Vec<CdTrack> = (0..4)
        .map(|i| CdTrack {
            start: if i == 0 { 0 } else { 150 + i * 3 },
            index_one: 150 + i * 3,
            data: false,
        })
        .collect();
    let sectors: Vec<CdSector> = (0..162_u64)
        .map(|sector| {
            let mut raw = [0; 2352];
            for (i, dst) in raw.chunks_exact_mut(4).enumerate() {
                let frame = tone(sector * 588 + i as u64);
                dst[..2].copy_from_slice(&frame[0].to_le_bytes());
                dst[2..].copy_from_slice(&frame[1].to_le_bytes());
            }
            CdSector {
                raw,
                subcode: [0; 96],
            }
        })
        .collect();
    let toc = CdToc::new(tracks.into_boxed_slice(), 162)
        .unwrap()
        .with_sectors(sectors.into_boxed_slice())
        .unwrap()
        .with_fingerprint([9; 32]);
    let mut hash = Sha256::new();
    hash.update(b"mdplus-pack-v1\0");
    hash.update([9; 32]);
    for (i, t) in metadata.iter().enumerate() {
        hash.update([u8::try_from(i + 1).unwrap(), t.cue_loop]);
        hash.update(t.cue_offset_sectors.to_le_bytes());
    }
    let config = Config {
        pack_fingerprint: hash.finalize().into(),
        ..Config::default()
    }
    .with_tracks(&metadata);
    (toc, metadata, config)
}
fn machine(rom: &[u8], pal: bool, toc: &CdToc, tracks: &[Track], config: Config) -> System<Md> {
    let options = MdOptions {
        cartridge_board: Some(top_cart::Board {
            megasd: Some(config),
            ..top_cart::Board::linear(top_core::cartridge_ticks_per_ms(pal))
        }),
        ..MdOptions::default()
    };
    let mut md = System::<Md>::load_image(
        Board {
            pal,
            ..Board::EARLY_NTSC
        },
        rom,
        top_cart::Format::Raw,
        Box::new([]),
        &[],
        options,
        NonZeroU64::MIN,
    )
    .unwrap();
    md.install_megasd_audio(toc.clone(), tracks).unwrap();
    // Isolate the soundtrack for the independent PCM oracle. FM/PSG retain
    // their full clock/history; the mixer addition/clipping has its own test.
    md.set_audio_mix(top_core::MdAudioMix {
        fm_percent: 0,
        psg_percent: 0,
        ..top_core::MdAudioMix::VA3
    });
    md
}
#[derive(Default)]
struct Audio(Vec<[i16; 2]>, Option<u64>);
impl AudioSink for Audio {
    fn push(&mut self, batch: PcmBatch<'_>) {
        assert_eq!(batch.rate, 48_000);
        if let Some(next) = self.1 {
            assert_eq!(batch.first, next, "contiguous canonical PCM indices");
        }
        self.1 = Some(batch.first + batch.frames.len() as u64);
        self.0.extend_from_slice(batch.frames);
    }
}
#[derive(Clone, Default)]
struct Trace(Vec<(u64, u16)>);
impl Rewind for Trace {
    type Mark = Self;
    fn mark(&mut self) -> Self {
        self.clone()
    }
    fn rewind(&mut self, to: &Self) {
        self.clone_from(to);
    }
}
impl Observer for Trace {
    type Reason = ();
    const ENABLED: bool = true;
    fn event(&mut self, master: u8, event: &Event) {
        if master == 0
            && let Event::Cycle {
                addr: 0x03_f7fe,
                data,
                kind,
                effect,
                ..
            } = *event
            && kind.is_write()
        {
            // A command takes effect one reference tick after its write.
            self.0.push((effect + 1, u16::try_from(data).unwrap()));
        }
    }
    fn apply(&mut self, _: u16, _: &top_core::Apply) {}
    fn probe(&mut self, _: &ProbeEvent, _: bool) -> Flow<()> {
        Flow::Continue
    }
}
fn word(md: &System<Md>, address: u32) -> u16 {
    u16::from_be_bytes([
        md.debug_byte(MasterSlot::M68000, address).unwrap(),
        md.debug_byte(MasterSlot::M68000, address + 1).unwrap(),
    ])
}
fn hash(frames: &[[i16; 2]]) -> [u8; 32] {
    let mut hash = Sha256::new();
    for frame in frames {
        for v in frame {
            hash.update(v.to_le_bytes());
        }
    }
    hash.finalize().into()
}
struct Oracle {
    at: u64,
    coordinate: u128,
    hz: u64,
    start: u64,
    end: u64,
    restart: Option<u64>,
    playing: bool,
    paused: bool,
    volume: i128,
    fade: Option<(u64, u64, i128)>,
}
impl Oracle {
    fn new(hz: u64) -> Self {
        Self {
            at: 0,
            coordinate: 0,
            hz,
            start: 0,
            end: 0,
            restart: None,
            playing: false,
            paused: false,
            volume: 255,
            fade: None,
        }
    }
    fn advance(&mut self, to: u64) {
        let fade_end = self
            .fade
            .map(|(at, sectors, _)| at + (sectors * self.hz).div_ceil(75));
        let until = fade_end.map_or(to, |edge| edge.min(to));
        if self.playing {
            self.coordinate += u128::from(until - self.at) * 44_100;
            let end = u128::from(self.end * self.hz);
            if self.coordinate >= end {
                if let Some(restart) = self.restart {
                    let first = u128::from(restart * self.hz);
                    self.coordinate = first + (self.coordinate - end) % (end - first);
                } else {
                    self.coordinate = end;
                    self.playing = false;
                    self.fade = None;
                }
            }
        }
        if fade_end.is_some_and(|edge| edge <= to) && self.playing {
            self.playing = false;
            self.paused = true;
            self.fade = None;
        }
        self.at = to;
    }
    fn command(&mut self, word: u16, tick: u64, tracks: &[Track]) {
        self.advance(tick);
        let [op, param] = word.to_be_bytes();
        match op {
            0x11 | 0x12 | 0x1a | 0x1b => {
                if op == 0x1b {
                    self.start = 150;
                    self.end = 153;
                    self.restart = Some(151);
                } else {
                    let t = tracks[usize::from(param - 1)];
                    self.start = u64::from(t.start_sector);
                    self.end = self.start + u64::from(t.length_sectors);
                    let looping = if t.cue_loop == 0 {
                        op != 0x11
                    } else {
                        t.cue_loop == 1
                    };
                    let offset = if t.cue_loop != 0 {
                        u64::from(t.cue_offset_sectors)
                    } else {
                        u64::from(op == 0x1a)
                    };
                    self.restart = looping.then_some(self.start + offset);
                }
                self.start *= 588;
                self.end *= 588;
                self.restart = self.restart.map(|v| v * 588);
                self.coordinate = u128::from(self.start * self.hz);
                self.playing = true;
                self.paused = false;
                self.fade = None;
            }
            0x13 if self.playing => {
                if param == 0 {
                    self.playing = false;
                    self.paused = true;
                    self.fade = None;
                } else {
                    self.fade = Some((tick, u64::from(param), self.volume));
                }
            }
            0x14 if self.paused => {
                self.playing = true;
                self.paused = false;
            }
            0x15 => {
                self.volume = i128::from(param);
                if let Some((_, _, volume)) = &mut self.fade {
                    *volume = self.volume;
                }
            }
            _ => {}
        }
    }
    fn sample(&self) -> [i16; 2] {
        if !self.playing {
            return [0; 2];
        }
        let raw = tone(u64::try_from(self.coordinate / u128::from(self.hz)).unwrap());
        let (volume, numerator, denominator) =
            self.fade
                .map_or((self.volume, 1, 1), |(start, sectors, volume)| {
                    let duration = sectors * self.hz;
                    (
                        volume,
                        duration.saturating_sub((self.at - start) * 75),
                        duration,
                    )
                });
        raw.map(|v| {
            i16::try_from(
                i128::from(v) * volume * i128::from(numerator) / (255 * i128::from(denominator)),
            )
            .unwrap()
        })
    }
}
#[test]
fn pcm_cursor_reaches_the_last_tick_before_each_exclusive_cut() {
    let (rom, _scratch) = rom();
    let (toc, tracks, config) = media();
    for pal in [false, true] {
        let hz = if pal { 159_610_272 } else { 161_079_525 };
        let sample = hz / 48_000;
        let mut md = machine(&rom, pal, &toc, &tracks, config);
        let mut slot = md.slot();
        let mut audio = Audio::default();
        for at in [1, 2, sample, sample + 1, sample + 2, 200_001] {
            let cut = Time::md(at);
            assert_eq!(
                md.run_with_sinks(&mut Play, cut, &mut slot, &mut (), &mut audio),
                RunOutcome::Reached(cut)
            );
            assert_eq!(
                md.megasd_state().unwrap().cursor.at,
                at - 1,
                "PCM cursor at exclusive cut {at}, PAL={pal}"
            );
        }
    }
}

#[test]
#[allow(clippy::too_many_lines)] // One authored script: oracle, buffering, discard, and three File checkpoints.
fn authored_pcm_script_matches_oracle_buffers_fast_forward_and_restores() {
    let (rom, _scratch) = rom();
    let (toc, tracks, config) = media();
    for pal in [false, true] {
        let hz = if pal { 159_610_272 } else { 161_079_525 };
        let frame_ticks = 3420 * if pal { 313 } else { 262 } * 3;
        let end = 64 * frame_ticks;
        let mut md = machine(&rom, pal, &toc, &tracks, config);
        let mut exec = Inspect::trace(Trace::default(), TableKind::Fast);
        let mut audio = Audio::default();
        let mut checkpoints = Vec::new();
        let mut saved = [false; 3];
        let mut at = 0;
        while at < end {
            at = (at + 200_000).min(end);
            let cut = Time::md(at);
            assert_eq!(
                md.run_with_sinks(&mut exec, cut, &mut md.slot(), &mut (), &mut audio),
                RunOutcome::Reached(cut)
            );
            let state = md.megasd_state().unwrap();
            // A pending command lasts one tick, so these coarse cuts cannot
            // meet one; the cartridge tests save it.
            let condition = [
                state.fade_sectors != 0,
                state.play == 2,
                state.play == 1 && u64::from(state.end_sector) * 588 - state.cursor.position < 64,
            ];
            for i in 0..3 {
                if condition[i] && !saved[i] {
                    let mut tools = md.file_tools(0).unwrap();
                    let mut file = vec![0; tools.size_bound()];
                    let length = md.save_file(&mut file, &mut tools).unwrap();
                    file.truncate(length);
                    checkpoints.push((at, md.audio_position(), file));
                    saved[i] = true;
                }
            }
        }
        assert_eq!(word(&md, 0xff_0000), 0x4d44, "PC {:x}", md.main_debug_pc());
        assert_eq!(
            word(&md, 0xff_0002),
            0x5033,
            "stage {}",
            word(&md, 0xff_0006)
        );
        assert_eq!(word(&md, 0xff_0004), 0, "guest status mismatch count");
        assert_eq!(
            saved, [true; 3],
            "fading, paused, and near-loop checkpoints"
        );
        for row in 3..15 {
            for (i, ch) in b"PASS".iter().enumerate() {
                assert_eq!(
                    word(
                        &md,
                        0xff_1000 + (row * 64 + 29 + u32::try_from(i).unwrap()) * 2
                    ),
                    u16::from(ch - 31)
                );
            }
        }
        assert_eq!(audio.1, Some(md.audio_position()));
        assert_eq!(audio.0.len() as u64, md.audio_position());
        let final_state = *md.megasd_state().unwrap();
        let mut oracle = Oracle::new(hz);
        let mut filter = top_audio::CdResampler::SILENT;
        let mut previous = None;
        let mut next = 0;
        let mut expected = Vec::new();
        for index in 0..audio.0.len() {
            let tick = index as u64 * hz / 48_000;
            while next < exec.obs.0.len() && exec.obs.0[next].0 <= tick {
                let (time, word) = exec.obs.0[next];
                oracle.command(word, time, &tracks);
                next += 1;
            }
            oracle.advance(tick);
            let frame = oracle.playing.then_some(oracle.coordinate / u128::from(hz));
            if previous != frame {
                filter.push(oracle.sample());
                previous = frame;
            }
            expected.push(filter.pull().map(|v| i16::try_from(v * 80 / 100).unwrap()));
        }
        let mismatch = audio.0.iter().zip(&expected).position(|(a, b)| a != b);
        assert_eq!(
            mismatch,
            None,
            "PCM oracle mismatch PAL={pal}: {:?}",
            mismatch.map(|i| (i, audio.0[i], expected[i]))
        );
        assert_eq!(
            hash(&audio.0),
            hash(&expected),
            "independent PCM oracle, PAL={pal}"
        );
        for quantum in [hz * 512 / 48_000, end] {
            let mut other = machine(&rom, pal, &toc, &tracks, config);
            let mut output = Audio::default();
            let mut at = 0;
            while at < end {
                at = (at + quantum).min(end);
                let cut = Time::md(at);
                assert_eq!(
                    other.run_with_sinks(&mut Play, cut, &mut other.slot(), &mut (), &mut output),
                    RunOutcome::Reached(cut)
                );
            }
            assert_eq!(other.megasd_state(), Some(&final_state));
            assert_eq!(hash(&output.0), hash(&audio.0));
        }
        for (cut, first, file) in checkpoints {
            let mut restored = machine(&rom, pal, &toc, &tracks, config);
            let mut tools = restored.file_tools(0).unwrap();
            restored.load_file(&file, &mut tools).unwrap();
            let mut output = Audio::default();
            assert_eq!(
                restored.run_with_sinks(
                    &mut Play,
                    Time::md(end),
                    &mut restored.slot(),
                    &mut (),
                    &mut output
                ),
                RunOutcome::Reached(Time::md(end))
            );
            assert_eq!(
                restored.megasd_state(),
                Some(&final_state),
                "restored cut {cut}"
            );
            assert_eq!(
                hash(&output.0),
                hash(&audio.0[usize::try_from(first).unwrap()..]),
                "restored PCM cut {cut}"
            );
        }
        let mut discard = machine(&rom, pal, &toc, &tracks, config);
        assert_eq!(
            discard.run_until(&mut Play, Time::md(end), &mut discard.slot()),
            RunOutcome::Reached(Time::md(end))
        );
        assert_eq!(discard.megasd_state(), Some(&final_state));
        let tail = Time::md(end + 2 * frame_ticks);
        let mut audible_tail = Audio::default();
        let mut discard_tail = Audio::default();
        md.run_with_sinks(&mut Play, tail, &mut md.slot(), &mut (), &mut audible_tail);
        discard.run_with_sinks(
            &mut Play,
            tail,
            &mut discard.slot(),
            &mut (),
            &mut discard_tail,
        );
        assert_eq!(hash(&audible_tail.0), hash(&discard_tail.0));
        assert_eq!(md.megasd_state(), discard.megasd_state());
    }
}

#[test]
fn pcm_savestate_requires_the_matching_resident_attachment() {
    let (toc, tracks, config) = media();
    let source = machine(&[0; 1024], false, &toc, &tracks, config);
    let mut tools = source.file_tools(0).unwrap();
    let mut file = vec![0; tools.size_bound()];
    let length = source.save_file(&mut file, &mut tools).unwrap();
    file.truncate(length);
    let options = MdOptions {
        cartridge_board: Some(top_cart::Board {
            megasd: Some(config),
            ..top_cart::Board::linear(top_core::cartridge_ticks_per_ms(false))
        }),
        ..MdOptions::default()
    };
    let mut dest = System::<Md>::load_image(
        Board::EARLY_NTSC,
        &[0; 1024],
        top_cart::Format::Raw,
        Box::new([]),
        &[],
        options,
        NonZeroU64::MIN,
    )
    .unwrap();
    dest.install_megasd_tracks(&tracks).unwrap();
    let mut tools = dest.file_tools(0).unwrap();
    assert!(dest.load_file(&file, &mut tools).is_err());
    assert_eq!(
        dest.megasd_state().unwrap().cursor.hz,
        0,
        "refusal must not mutate state"
    );
    dest.install_megasd_audio(toc, &tracks).unwrap();
    dest.load_file(&file, &mut tools).unwrap();
    assert_eq!(dest.megasd_state(), source.megasd_state());
}

// Independently remove the v4-only cursor from the frozen v3 TLV shape, then
// rebuild the CART frame per STATE-FILE-FORMAT §2. No elapsed position existed
// in v3, so all other live intent must survive without inventing that position.
fn v3_file(current: &[u8]) -> Vec<u8> {
    fn fields(bytes: &[u8], nested: bool) -> Vec<u8> {
        let mut output = Vec::new();
        let mut offset = 0;
        while offset < bytes.len() {
            let id = u16::from_be_bytes(bytes[offset..offset + 2].try_into().unwrap());
            let length =
                u32::from_be_bytes(bytes[offset + 3..offset + 7].try_into().unwrap()) as usize;
            let end = offset + 7 + length;
            if nested && id == 27 {
                // Cursor was appended in CART v4.
            } else if !nested && id == 7 {
                let state = fields(&bytes[offset + 7..end], true);
                output.extend_from_slice(&bytes[offset..offset + 3]);
                output.extend_from_slice(&u32::try_from(state.len()).unwrap().to_be_bytes());
                output.extend_from_slice(&state);
            } else {
                output.extend_from_slice(&bytes[offset..end]);
            }
            offset = end;
        }
        output
    }
    let mut old = current[..22].to_vec();
    let mut offset = 22;
    while offset < current.len() {
        let length =
            u32::from_be_bytes(current[offset + 19..offset + 23].try_into().unwrap()) as usize;
        let end = offset + 23 + length + 8;
        if &current[offset..offset + 4] == b"MACH" {
            // Recover the old clock from field 1, dropping the FIR history.
            let payload = offset + 23;
            let size = u32::from_be_bytes(current[payload + 3..payload + 7].try_into().unwrap());
            let start = old.len();
            old.extend_from_slice(&current[offset..offset + 9]);
            old.extend_from_slice(&9_u16.to_be_bytes());
            old.extend_from_slice(&0x1889_41e2_8fcb_7f55_u64.to_be_bytes());
            old.extend_from_slice(&size.to_be_bytes());
            old.extend_from_slice(&current[payload + 7..payload + 7 + size as usize]);
            let checksum = top_state::xxh64(0, &old[start..]);
            old.extend_from_slice(&checksum.to_be_bytes());
        } else if &current[offset..offset + 4] == b"CART" {
            let payload = fields(&current[offset + 23..end - 8], false);
            assert!(payload.len() < length, "fixture must remove the v4 cursor");
            let start = old.len();
            old.extend_from_slice(&current[offset..offset + 9]);
            old.extend_from_slice(&3_u16.to_be_bytes());
            old.extend_from_slice(&0x9cee_fc5d_ac95_15d1_u64.to_be_bytes());
            old.extend_from_slice(&u32::try_from(payload.len()).unwrap().to_be_bytes());
            old.extend_from_slice(&payload);
            let checksum = top_state::xxh64(0, &old[start..]);
            old.extend_from_slice(&checksum.to_be_bytes());
        } else {
            old.extend_from_slice(&current[offset..end]);
        }
        offset = end;
    }
    old
}

#[test]
fn v3_mid_play_and_mid_fade_load_with_resident_audio() {
    let (rom, _scratch) = rom();
    let (toc, tracks, config) = media();
    for pal in [false, true] {
        let hz = if pal { 159_610_272 } else { 161_079_525 };
        let mut source = machine(&rom, pal, &toc, &tracks, config);
        let mut saved = [false; 2];
        for cut in (200_000..180_000_000).step_by(200_000) {
            source.run_until(&mut Play, Time::md(cut), &mut source.slot());
            let before = *source.megasd_state().unwrap();
            if before.pending || before.play != 1 || !before.looping {
                continue;
            }
            let fading = before.fade_sectors != 0;
            let index = usize::from(fading);
            if saved[index]
                || before.cursor.position <= u64::from(before.start_sector) * 588
                || (fading && before.fade_start_tick >= cut)
            {
                continue;
            }
            let mut tools = source.file_tools(0).unwrap();
            let mut file = vec![0; tools.size_bound()];
            let length = source.save_file(&mut file, &mut tools).unwrap();
            file.truncate(length);
            let mut dest = machine(&rom, pal, &toc, &tracks, config);
            let mut tools = dest.file_tools(0).unwrap();
            let report = dest.load_file(&v3_file(&file), &mut tools).unwrap();
            assert_eq!(report.compatibility, top_core::Compatibility::Migrated);
            let after = dest.megasd_state().unwrap();
            assert_eq!(
                (after.play, after.track, after.volume),
                (before.play, before.track, before.volume)
            );
            assert_eq!(
                (after.looping, after.loop_sector),
                (before.looping, before.loop_sector)
            );
            assert_eq!(
                (after.cursor.at, after.cursor.hz, after.cursor.phase),
                (cut, hz, 0)
            );
            assert_eq!(after.cursor.position, u64::from(before.start_sector) * 588);
            assert_eq!(after.fade_sectors, before.fade_sectors);
            let mut audio = Audio::default();
            if fading {
                assert_eq!(after.fade_start_tick, cut);
                let end = cut + (u64::from(after.fade_sectors) * hz).div_ceil(75);
                dest.run_with_sinks(
                    &mut Play,
                    Time::md(end + 1),
                    &mut dest.slot(),
                    &mut (),
                    &mut audio,
                );
                assert_eq!(dest.megasd_state().unwrap().play, 2);
                assert_eq!(dest.megasd_state().unwrap().fade_sectors, 0);
                assert_eq!(dest.megasd_state().unwrap().cursor.transition_tick, end);
            } else {
                dest.run_with_sinks(
                    &mut Play,
                    Time::md(cut + 200_000),
                    &mut dest.slot(),
                    &mut (),
                    &mut audio,
                );
                assert_eq!(dest.megasd_state().unwrap().play, 1);
            }
            assert!(audio.0.iter().any(|frame| *frame != [0; 2]));
            saved[index] = true;
            if saved == [true; 2] {
                break;
            }
        }
        assert_eq!(saved, [true; 2], "mid-play and mid-fade v3 fixtures");
    }
}
