// SPDX-License-Identifier: MPL-2.0
//! Synthetic fixtures and gate checks for FXPAK MSU-1 revision 2 (`#932`,
//! `cart.rs` §§4–8, Fixture list).

extern crate std;

use crate::snes::WithMachine;
use alloc::{boxed::Box, sync::Arc, vec, vec::Vec};
use std::{
    collections::BTreeSet,
    sync::{
        Mutex,
        atomic::{AtomicUsize, Ordering},
    },
};

use top_cart::snes::{
    GsuRevision, MSU1_SIGNATURE, Mapper, Msu1Manifest, Msu1ManifestError, Msu1ReadError,
    Msu1Source, NecBoardSpec, NecBusMap, NecChip, NecDataEncoding, NecFirmwareInput,
    NecProgramEncoding, ResidentMsu1Source,
};
use top_state::file::Directory;
use top_time::Time;

use super::{
    Board, BootError, BootMode, BusBeat, DebugObserver, DebugRequest, IplRequest, Memory,
    Msu1Resume, Msu1Scalars, Snes, SnesAvStage, SnesDebugExt, SnesExt, SnesRunExt, SnesSample,
    SnesStateExt, StopOutcome,
    board::PowerOnPolicy,
    chips::{msu1::mix_stereo, nec_dsp},
    tests::{INSTANCE, LOROM},
};
use crate::{Play, RunOutcome, System};

fn make_pcm(loop_frame: u32, frames: &[[i16; 2]]) -> Box<[u8]> {
    let mut out = Vec::with_capacity(8 + frames.len() * 4);
    out.extend_from_slice(b"MSU1");
    out.extend_from_slice(&loop_frame.to_le_bytes());
    for &[left, right] in frames {
        out.extend_from_slice(&left.to_le_bytes());
        out.extend_from_slice(&right.to_le_bytes());
    }
    out.into_boxed_slice()
}

fn make_lorom(program: &[u8]) -> Box<[u8]> {
    let mut rom = vec![0xEAu8; 0x8000];
    rom[..program.len()].copy_from_slice(program);
    rom[0x7FFC..0x7FFE].copy_from_slice(&0x8000u16.to_le_bytes());
    rom.into_boxed_slice()
}

fn store(program: &mut Vec<u8>, address: u16, value: u8) {
    let [lo, hi] = address.to_le_bytes();
    program.extend_from_slice(&[0xA9, value, 0x8D, lo, hi]);
}

fn load_store(program: &mut Vec<u8>, src: u16, dst: u16) {
    let [slo, shi] = src.to_le_bytes();
    let [dlo, dhi] = dst.to_le_bytes();
    program.extend_from_slice(&[0xAD, slo, shi, 0x8D, dlo, dhi]);
}

fn boot_msu1(
    mapper: Mapper,
    rom: Box<[u8]>,
    sram: usize,
    source: Arc<dyn Msu1Source>,
) -> System<Snes> {
    System::snes_boot_with_msu1(
        Board::Ntsc3Chip213,
        mapper,
        rom,
        sram,
        source,
        PowerOnPolicy::Zeroed,
        INSTANCE,
        IplRequest::OpenIpl,
        BootMode::Play,
    )
    .expect("MSU-1 boot must succeed")
}

/// Counting wrapper verifying debugger peeks never perform media transfers.
struct CountingSource {
    inner: ResidentMsu1Source,
    data_reads: AtomicUsize,
    audio_reads: AtomicUsize,
}

impl CountingSource {
    fn new(inner: ResidentMsu1Source) -> Self {
        Self {
            inner,
            data_reads: AtomicUsize::new(0),
            audio_reads: AtomicUsize::new(0),
        }
    }
}

impl Msu1Source for CountingSource {
    fn manifest(&self) -> &Msu1Manifest {
        self.inner.manifest()
    }

    fn read_data_byte(&self, offset: u64) -> Result<u8, Msu1ReadError> {
        self.data_reads.fetch_add(1, Ordering::SeqCst);
        self.inner.read_data_byte(offset)
    }

    fn read_pcm_frame(&self, track: u16, frame: u64) -> Result<[i16; 2], Msu1ReadError> {
        self.audio_reads.fetch_add(1, Ordering::SeqCst);
        self.inner.read_pcm_frame(track, frame)
    }
}

/// Artificially cold host cache: every first access to a data offset or PCM
/// frame returns `DataCacheMiss` / `AudioCacheMiss` until explicitly warmed.
struct ColdCacheSource {
    inner: ResidentMsu1Source,
    warm_data: Mutex<BTreeSet<u64>>,
    warm_audio: Mutex<BTreeSet<(u16, u64)>>,
}

impl ColdCacheSource {
    fn new(inner: ResidentMsu1Source) -> Self {
        Self {
            inner,
            warm_data: Mutex::new(BTreeSet::new()),
            warm_audio: Mutex::new(BTreeSet::new()),
        }
    }

    fn warm_data(&self, offset: u64) {
        self.warm_data.lock().unwrap().insert(offset);
    }

    fn warm_audio(&self, track: u16, frame: u64) {
        self.warm_audio.lock().unwrap().insert((track, frame));
    }
}

impl Msu1Source for ColdCacheSource {
    fn manifest(&self) -> &Msu1Manifest {
        self.inner.manifest()
    }

    fn read_data_byte(&self, offset: u64) -> Result<u8, Msu1ReadError> {
        if !self.warm_data.lock().unwrap().contains(&offset) {
            return Err(Msu1ReadError::DataCacheMiss { offset });
        }
        self.inner.read_data_byte(offset)
    }

    fn read_pcm_frame(&self, track: u16, frame: u64) -> Result<[i16; 2], Msu1ReadError> {
        if !self.warm_audio.lock().unwrap().contains(&(track, frame)) {
            return Err(Msu1ReadError::AudioCacheMiss { track, frame });
        }
        self.inner.read_pcm_frame(track, frame)
    }
}

/// Faulting host provider verifying deterministic host I/O error handling.
struct FaultingSource {
    inner: ResidentMsu1Source,
}

impl Msu1Source for FaultingSource {
    fn manifest(&self) -> &Msu1Manifest {
        self.inner.manifest()
    }

    fn read_data_byte(&self, offset: u64) -> Result<u8, Msu1ReadError> {
        Err(Msu1ReadError::DataIoError { offset })
    }

    fn read_pcm_frame(&self, track: u16, frame: u64) -> Result<[i16; 2], Msu1ReadError> {
        Err(Msu1ReadError::AudioIoError { track, frame })
    }
}

#[derive(Default, Debug, PartialEq, Eq)]
struct Capture {
    bus: Vec<BusBeat>,
    pcm: Vec<SnesSample>,
}

impl DebugObserver for Capture {
    fn bus(&mut self, beat: BusBeat) {
        self.bus.push(beat);
    }

    fn pcm(&mut self, sample: SnesSample) {
        self.pcm.push(sample);
    }
}

fn run_with_cold_retries(
    sys: &mut System<Snes>,
    cold: &ColdCacheSource,
    target: Time,
    obs: &mut dyn DebugObserver,
) -> usize {
    let mut misses = 0usize;
    loop {
        match sys.run_snes(target, DebugRequest::default(), obs) {
            StopOutcome::Reached(cut) => {
                assert_eq!(cut, target);
                return misses;
            }
            StopOutcome::MediaFault { error, .. } => {
                assert!(
                    error.is_cache_miss(),
                    "unexpected non-miss fault: {error:?}"
                );
                // Disk/cache latency MUST NEVER set guest busy bits ($2000 bits 7:6).
                let status = sys.snes_peek(0x00_2000).unwrap();
                assert_eq!(status & 0xC0, 0);
                misses += 1;
                match error {
                    Msu1ReadError::DataCacheMiss { offset } => cold.warm_data(offset),
                    Msu1ReadError::AudioCacheMiss { track, frame } => cold.warm_audio(track, frame),
                    Msu1ReadError::DataIoError { .. } | Msu1ReadError::AudioIoError { .. } => {
                        unreachable!()
                    }
                }
            }
            other => panic!("unexpected stop outcome: {other:?}"),
        }
    }
}

#[test]
fn signature_post_power_status_bank_mirrors_and_peek_purity() {
    let data: Box<[u8]> = Box::from([0x10u8, 0x20, 0x30, 0x40]);
    let track0 = make_pcm(0, &[[1000, -1000]]);
    let with_t0 = Arc::new(CountingSource::new(
        ResidentMsu1Source::from_raw(data.clone(), vec![(0, track0)]).unwrap(),
    ));
    let mut sys = boot_msu1(LOROM, make_lorom(&[0xDB]), 0, with_t0.clone());
    assert!(sys.snes_has_msu1());

    for bank in [0x00u32, 0x3F, 0x80, 0xBF] {
        let base = bank << 16;
        assert_eq!(sys.snes_peek(base | 0x2000), Some(0x02));
        for (i, &expected) in MSU1_SIGNATURE.iter().enumerate() {
            let offset = u32::try_from(i).unwrap();
            assert_eq!(sys.snes_peek(base | (0x2002 + offset)), Some(expected));
        }
        assert_eq!(sys.snes_peek(base | 0x2001), Some(0));
    }
    assert_eq!(with_t0.data_reads.load(Ordering::SeqCst), 0);
    assert_eq!(sys.snes_msu1_state().unwrap().data_cursor, 0);

    // Non-system banks do NOT decode MSU-1.
    assert_ne!(sys.snes_peek(0x40_2002), Some(b'S'));
    assert_ne!(sys.snes_peek(0xC0_2002), Some(b'S'));

    // Absent track 0 sets track error bit 3 ($0A) at power-on.
    let without_t0 =
        Arc::new(ResidentMsu1Source::from_raw(data, vec![(1, make_pcm(0, &[[1, 2]]))]).unwrap());
    let sys_no_t0 = boot_msu1(LOROM, make_lorom(&[0xDB]), 0, without_t0);
    assert_eq!(sys_no_t0.snes_peek(0x00_2000), Some(0x0A));
    assert_eq!(sys_no_t0.snes_peek(0x80_2002), Some(b'S'));

    assert_eq!(sys.with_machine(|m| m.read(0x00_2001)), 0x10);
    assert_eq!(sys.snes_peek(0x00_2001), Some(0));
    assert_eq!(sys.with_machine(|m| m.read(0x80_2001)), 0x20);
    assert_eq!(with_t0.data_reads.load(Ordering::SeqCst), 2);
}

#[test]
fn seek_latches_eof_reseek_empty_data_and_fixed_dma() {
    let payload: Vec<u8> = (0u8..16).map(|i| 0xA0u8.wrapping_add(i)).collect();
    let src =
        Arc::new(ResidentMsu1Source::from_raw(payload.clone().into_boxed_slice(), vec![]).unwrap());
    let mut sys = boot_msu1(LOROM, make_lorom(&[0xDB]), 0, src);

    // $2000-$2002 modify seek latch ONLY without disturbing live cursor 0.
    sys.with_machine(|m| m.write(0x00_2000, 0x05, 0, false));
    sys.with_machine(|m| m.write(0x00_2001, 0x00, 0, false));
    sys.with_machine(|m| m.write(0x00_2002, 0x00, 0, false));
    assert_eq!(sys.with_machine(|m| m.read(0x00_2001)), payload[0]);
    assert_eq!(sys.snes_msu1_state().unwrap().data_cursor, 1);

    // $2003 commits full 32-bit seek to offset 5; busy clears immediately.
    sys.with_machine(|m| m.write(0x00_2003, 0x00, 0, false));
    assert_eq!(sys.with_machine(|m| m.read(0x00_2000)) & 0x80, 0);
    assert_eq!(sys.with_machine(|m| m.read(0x00_2001)), payload[5]);
    assert_eq!(sys.with_machine(|m| m.read(0x00_2001)), payload[6]);

    // Seek to offset 15: one byte left, then EOF reads 0 without advancing cursor.
    for (reg, byte) in [(0x2000, 15u8), (0x2001, 0), (0x2002, 0), (0x2003, 0)] {
        sys.with_machine(|m| m.write(reg, byte, 0, false));
    }
    assert_eq!(sys.with_machine(|m| m.read(0x00_2001)), payload[15]);
    assert_eq!(sys.snes_msu1_state().unwrap().data_cursor, 16);
    assert_eq!(sys.with_machine(|m| m.read(0x00_2001)), 0);
    assert_eq!(sys.snes_msu1_state().unwrap().data_cursor, 16);

    // Seeking back into range restores normal reads.
    for (reg, byte) in [(0x2000, 2u8), (0x2001, 0), (0x2002, 0), (0x2003, 0)] {
        sys.with_machine(|m| m.write(reg, byte, 0, false));
    }
    assert_eq!(sys.with_machine(|m| m.read(0x00_2001)), payload[2]);

    // Empty data object reads 0 and consumes nothing.
    let empty_src = Arc::new(ResidentMsu1Source::from_raw(Box::new([]), vec![]).unwrap());
    let mut empty_sys = boot_msu1(LOROM, make_lorom(&[0xDB]), 0, empty_src);
    assert_eq!(empty_sys.with_machine(|m| m.read(0x00_2001)), 0);
    assert_eq!(empty_sys.snes_msu1_state().unwrap().data_cursor, 0);

    // Fixed-address A-bus MDMA from $00:$2001 into WRAM via $2180.
    let mut prog = Vec::new();
    store(&mut prog, 0x2000, 0x04);
    store(&mut prog, 0x2001, 0x00);
    store(&mut prog, 0x2002, 0x00);
    store(&mut prog, 0x2003, 0x00);
    store(&mut prog, 0x2181, 0x00);
    store(&mut prog, 0x2182, 0x01);
    store(&mut prog, 0x2183, 0x00);
    store(&mut prog, 0x4300, 0x08);
    store(&mut prog, 0x4301, 0x80);
    store(&mut prog, 0x4302, 0x01);
    store(&mut prog, 0x4303, 0x20);
    store(&mut prog, 0x4304, 0x00);
    store(&mut prog, 0x4305, 0x08);
    store(&mut prog, 0x4306, 0x00);
    store(&mut prog, 0x420B, 0x01);
    prog.push(0xDB);

    let dma_src =
        Arc::new(ResidentMsu1Source::from_raw(payload.clone().into_boxed_slice(), vec![]).unwrap());
    let mut dma_sys = boot_msu1(LOROM, make_lorom(&prog), 0, dma_src);
    let end = Time::snes_master(4000);
    assert_eq!(
        dma_sys.run_snes(end, DebugRequest::default(), &mut ()),
        StopOutcome::Reached(end)
    );
    assert_eq!(
        &dma_sys.snes_memory(Memory::Wram)[0x100..0x108],
        &payload[4..12]
    );
    assert_eq!(dma_sys.snes_msu1_state().unwrap().data_cursor, 12);
}

#[test]
fn missing_track_play_repeat_and_one_shot_eof() {
    let t0 = make_pcm(0, &[[1000, -1000], [2000, -2000], [3000, -3000]]);
    let t1 = make_pcm(0, &[[4000, -4000], [5000, -5000]]);
    let src = Arc::new(ResidentMsu1Source::from_raw(Box::new([]), vec![(0, t0), (1, t1)]).unwrap());
    let mut sys = boot_msu1(LOROM, make_lorom(&[0xDB]), 0, src);

    // Select missing track $1234 with high byte last: low byte alone does not commit.
    sys.with_machine(|m| m.write(0x00_2004, 0x34, 0, false));
    assert_eq!(sys.snes_peek(0x00_2000), Some(0x02));
    sys.with_machine(|m| m.write(0x00_2005, 0x12, 0, false));
    assert_eq!(sys.snes_peek(0x00_2000), Some(0x0A));
    sys.with_machine(|m| m.write(0x00_2007, 0x03, 0, false));
    assert_eq!(sys.snes_peek(0x00_2000), Some(0x0A));

    // Select valid track 0 -> clears track error ($02); play+repeat -> $32.
    sys.with_machine(|m| m.write(0x00_2004, 0x00, 0, false));
    sys.with_machine(|m| m.write(0x00_2005, 0x00, 0, false));
    assert_eq!(sys.snes_peek(0x00_2000), Some(0x02));
    sys.with_machine(|m| m.write(0x00_2007, 0x03, 0, false));
    assert_eq!(sys.snes_peek(0x00_2000), Some(0x32));

    // Selecting track 1 clears both playing and repeat ($02).
    sys.with_machine(|m| m.write(0x00_2004, 0x01, 0, false));
    sys.with_machine(|m| m.write(0x00_2005, 0x00, 0, false));
    assert_eq!(sys.snes_peek(0x00_2000), Some(0x02));

    // Re-select track 0 and start one-shot playback ($12).
    sys.with_machine(|m| m.write(0x00_2004, 0x00, 0, false));
    sys.with_machine(|m| m.write(0x00_2005, 0x00, 0, false));
    sys.with_machine(|m| m.write(0x00_2006, 0xFF, 0, false));
    sys.with_machine(|m| m.write(0x00_2007, 0x01, 0, false));
    assert_eq!(sys.snes_peek(0x00_2000), Some(0x12));

    // Advance past 3 frames at 44,100 Hz: playing clears ($02) and cursor rewinds to 0.
    let after_eof = Time::snes_master(2500);
    assert_eq!(
        sys.run_snes(after_eof, DebugRequest::default(), &mut ()),
        StopOutcome::Reached(after_eof)
    );
    assert_eq!(sys.snes_peek(0x00_2000), Some(0x02));
    assert_eq!(sys.snes_msu1_state().unwrap().track_frame, 0);
}

#[test]
fn loop_sequence_and_resume_precedence() {
    let frames = [[1000i16, -1000], [2000, -2000], [3000, -3000]];
    let t0 = make_pcm(1, &frames);
    let t1 = make_pcm(0, &[[9000, -9000]]);
    let src = ResidentMsu1Source::from_raw(Box::new([]), vec![(0, t0), (1, t1)]).unwrap();

    // Direct 44.1 kHz edge check: 3-frame track with loop index 1 yields 0, 1, 2, 1, 2.
    let mut state = Msu1Scalars::power_on(src.manifest());
    state.write_register(0x2006, 0xFF, src.manifest());
    state.write_register(0x2007, 0x03, src.manifest());
    let mut observed = Vec::new();
    for _ in 0..5 {
        state.step_sample_edge(0, false, &src).unwrap();
        observed.push(state.held);
    }
    assert_eq!(
        observed,
        vec![
            [1000, -1000],
            [2000, -2000],
            [3000, -3000],
            [2000, -2000],
            [3000, -3000],
        ]
    );

    // Resume point: consume frame 0, stop with resume, select track 1, reselect track 0.
    let mut state = Msu1Scalars::power_on(src.manifest());
    state.write_register(0x2006, 0xFF, src.manifest());
    state.write_register(0x2007, 0x01, src.manifest());
    state.step_sample_edge(0, false, &src).unwrap();
    assert_eq!(state.held, [1000, -1000]);
    assert_eq!(state.track_frame, 1);

    // Play + save-resume ($05): play takes precedence, resume NOT saved.
    state.write_register(0x2007, 0x05, src.manifest());
    assert!(state.playing);
    assert_eq!(state.resume, None);

    // Stop + repeat + save-resume ($06): saves resume with repeat set and play clear.
    state.write_register(0x2007, 0x06, src.manifest());
    assert!(!state.playing);
    assert!(state.repeat);
    assert_eq!(state.resume, Some(Msu1Resume { track: 0, frame: 1 }));

    // Unmatched track 1 leaves saved entry intact.
    state.write_register(0x2004, 1, src.manifest());
    state.write_register(0x2005, 0, src.manifest());
    assert_eq!(state.resume, Some(Msu1Resume { track: 0, frame: 1 }));
    assert_eq!(state.track_frame, 0);

    // Matching track 0 consumes saved entry once and resumes at frame 1.
    state.write_register(0x2004, 0, src.manifest());
    state.write_register(0x2005, 0, src.manifest());
    assert_eq!(state.resume, None);
    assert_eq!(state.track_frame, 1);
    state.write_register(0x2007, 0x01, src.manifest());
    state.step_sample_edge(0, false, &src).unwrap();
    assert_eq!(state.held, [2000, -2000]);

    // Second reselection starts at frame 0.
    state.write_register(0x2004, 0, src.manifest());
    state.write_register(0x2005, 0, src.manifest());
    assert_eq!(state.track_frame, 0);
}

#[test]
fn volume_saturation_and_sdsp_mute_gate() {
    let t0 = make_pcm(0, &[[1000, -1000], [2000, -2000], [3000, -3000]]);
    let src = ResidentMsu1Source::from_raw(Box::new([]), vec![(0, t0)]).unwrap();
    let mut state = Msu1Scalars::power_on(src.manifest());

    // Volume 0 silences output while still advancing playback.
    state.write_register(0x2006, 0x00, src.manifest());
    state.write_register(0x2007, 0x03, src.manifest());
    state.step_sample_edge(0, false, &src).unwrap();
    assert_eq!(state.held, [0, 0]);
    assert_eq!(state.track_frame, 1);

    // S-DSP FLG.6 mute gate silences MSU-1 output while playback advances.
    state.write_register(0x2006, 0xFF, src.manifest());
    state.step_sample_edge(0, true, &src).unwrap();
    assert_eq!(state.held, [0, 0]);
    assert_eq!(state.track_frame, 2);

    // Unmuted at volume 128 scales stereo symmetrically.
    state.write_register(0x2006, 128, src.manifest());
    state.step_sample_edge(0, false, &src).unwrap();
    let expected = i16::try_from((3000i32 * 128) / 255).unwrap();
    assert_eq!(state.held, [expected, -expected]);

    // Wide saturating sum with S-DSP (rails and opposite-sign cancellation).
    assert_eq!(
        mix_stereo([20_000, -20_000], [20_000, -20_000]),
        [i16::MAX, i16::MIN]
    );
    assert_eq!(
        mix_stereo([20_000, -20_000], [-15_000, 15_000]),
        [5_000, -5_000]
    );
}

fn seek_and_play_fixture(data: &[u8], track0: &[u8]) -> System<Snes> {
    let mut prog = Vec::new();
    // Write low 3 bytes of seek latch ($00_00_12), read before commit, then write $2003.
    store(&mut prog, 0x2000, 0x12);
    store(&mut prog, 0x2001, 0x00);
    store(&mut prog, 0x2002, 0x00);
    load_store(&mut prog, 0x2001, 0x0100);
    store(&mut prog, 0x2003, 0x00);
    for dst in 0x0101u16..0x0105 {
        load_store(&mut prog, 0x2001, dst);
    }
    store(&mut prog, 0x2004, 0x00);
    store(&mut prog, 0x2005, 0x00);
    store(&mut prog, 0x2006, 0xFF);
    store(&mut prog, 0x2007, 0x03);
    prog.push(0xDB);
    let src = Arc::new(
        ResidentMsu1Source::from_raw(
            data.to_vec().into_boxed_slice(),
            vec![(0, track0.to_vec().into_boxed_slice())],
        )
        .unwrap(),
    );
    let mut sys = boot_msu1(LOROM, make_lorom(&prog), 0, src);
    // Unmute S-DSP DAC so MSU-1 audio appears on the canonical 48 kHz stream.
    sys.with_machine(|m| m.apu.dsp.write_register(0x6C, 0x20));
    sys
}

fn assert_cut_restores_match(
    cut: Time,
    end: Time,
    data: &[u8],
    track0: &[u8],
    baseline: &System<Snes>,
    base_pcm: &[SnesSample],
) {
    let mut sys = seek_and_play_fixture(data, track0);
    let mut prefix = Capture::default();
    assert_eq!(
        sys.run_snes(cut, DebugRequest::default(), &mut prefix),
        StopOutcome::Reached(cut)
    );
    let mut slot = sys.slot();
    sys.save(&mut slot).unwrap();
    let mut scratch = sys.state_scratch();
    let mut positional = vec![0u8; sys.snes_positional_len()];
    sys.save_snes_positional(&mut positional, &mut scratch)
        .unwrap();
    let (file_cap, dir_entries) = sys.snes_file_requirements(&mut scratch).unwrap();
    let mut file_buf = vec![0u8; file_cap];
    let file_len = sys.save_snes_file(&mut file_buf, &mut scratch).unwrap();

    for mode in 0..3 {
        let mut restored = seek_and_play_fixture(data, track0);
        let active = match mode {
            0 => {
                sys.load(&mut slot).unwrap();
                &mut sys
            }
            1 => {
                restored
                    .load_snes_positional(&positional, &mut scratch)
                    .unwrap();
                &mut restored
            }
            _ => {
                let mut dir = Directory::try_new(dir_entries + 2).unwrap();
                restored
                    .load_snes_file(&file_buf[..file_len], &mut scratch, &mut dir)
                    .unwrap();
                &mut restored
            }
        };
        let mut suffix = Capture::default();
        assert_eq!(
            active.run_snes(end, DebugRequest::default(), &mut suffix),
            StopOutcome::Reached(end)
        );
        let mut combined_pcm = prefix.pcm.clone();
        combined_pcm.extend_from_slice(&suffix.pcm);
        assert_eq!(combined_pcm.as_slice(), base_pcm);
        assert_eq!(active.snes_msu1_state(), baseline.snes_msu1_state());
        assert_eq!(
            &active.snes_memory(Memory::Wram)[0x100..0x105],
            &baseline.snes_memory(Memory::Wram)[0x100..0x105]
        );
    }

    // Wrong MSU-1 pack identity (same ROM, different MSU-1 data) is rejected on File load.
    let mut wrong = seek_and_play_fixture(&[0xFFu8; 4], track0);
    let mut dir = Directory::try_new(dir_entries + 2).unwrap();
    assert!(
        wrong
            .load_snes_file(&file_buf[..file_len], &mut scratch, &mut dir)
            .is_err()
    );
}

#[test]
fn restore_during_seek_and_irregular_cuts_match_uninterrupted_run() {
    let data: Vec<u8> = (0u8..64)
        .map(|i| i.wrapping_mul(3).wrapping_add(7))
        .collect();
    let track0 = make_pcm(
        1,
        &[[6000, -3000], [12000, -6000], [-9000, 4500], [3000, -1500]],
    );
    let end = Time::snes_master(8000);
    let mut baseline = seek_and_play_fixture(&data, &track0);
    let mut base_cap = Capture::default();
    assert_eq!(
        baseline.run_snes(end, DebugRequest::default(), &mut base_cap),
        StopOutcome::Reached(end)
    );
    assert_eq!(baseline.snes_memory(Memory::Wram)[0x100], data[0]);
    assert_eq!(
        &baseline.snes_memory(Memory::Wram)[0x101..0x105],
        &data[0x12..0x16]
    );
    assert!(base_cap.pcm.iter().any(|s| s.stereo != [0, 0]));

    for cut in [
        Time::snes_master(310),
        Time::snes_master(600),
        Time::snes_apu(2777),
        Time::snes_master(4123),
    ] {
        assert_cut_restores_match(cut, end, &data, &track0, &baseline, &base_cap.pcm);
    }
}

fn cache_gate_rom() -> Box<[u8]> {
    let mut prog = Vec::new();
    store(&mut prog, 0x2000, 0x03);
    store(&mut prog, 0x2001, 0x00);
    store(&mut prog, 0x2002, 0x00);
    store(&mut prog, 0x2003, 0x00);
    load_store(&mut prog, 0x2001, 0x0100);
    load_store(&mut prog, 0x2001, 0x0101);
    store(&mut prog, 0x2181, 0x02);
    store(&mut prog, 0x2182, 0x01);
    store(&mut prog, 0x2183, 0x00);
    store(&mut prog, 0x4300, 0x08);
    store(&mut prog, 0x4301, 0x80);
    store(&mut prog, 0x4302, 0x01);
    store(&mut prog, 0x4303, 0x20);
    store(&mut prog, 0x4304, 0x00);
    store(&mut prog, 0x4305, 0x04);
    store(&mut prog, 0x4306, 0x00);
    store(&mut prog, 0x420B, 0x01);
    store(&mut prog, 0x2004, 0x00);
    store(&mut prog, 0x2005, 0x00);
    store(&mut prog, 0x2006, 0xFF);
    store(&mut prog, 0x2007, 0x03);
    prog.push(0xDB);
    make_lorom(&prog)
}

#[test]
fn warm_vs_cold_cache_gate_and_midrun_rebind() {
    let data: Vec<u8> = (0u8..32).map(|i| 0x40u8.wrapping_add(i)).collect();
    let track0 = make_pcm(0, &[[5000, -5000], [10000, -10000], [-7500, 7500]]);
    let rom = cache_gate_rom();
    let end = Time::snes_master(9000);

    let warm_src = Arc::new(
        ResidentMsu1Source::from_raw(data.clone().into_boxed_slice(), vec![(0, track0.clone())])
            .unwrap(),
    );
    let mut warm_sys = boot_msu1(LOROM, rom.clone(), 0, warm_src.clone());
    warm_sys.with_machine(|m| m.apu.dsp.write_register(0x6C, 0x20));
    let mut warm_cap = Capture::default();
    assert_eq!(
        warm_sys.run_snes(end, DebugRequest::default(), &mut warm_cap),
        StopOutcome::Reached(end)
    );

    let cold_src = Arc::new(ColdCacheSource::new(
        ResidentMsu1Source::from_raw(data.clone().into_boxed_slice(), vec![(0, track0.clone())])
            .unwrap(),
    ));
    let mut cold_sys = boot_msu1(LOROM, rom.clone(), 0, cold_src.clone());
    cold_sys.with_machine(|m| m.apu.dsp.write_register(0x6C, 0x20));
    let mut cold_cap = Capture::default();
    let misses = run_with_cold_retries(&mut cold_sys, &cold_src, end, &mut cold_cap);
    assert!(misses >= 9, "expected both data and audio cache misses");
    assert_eq!(cold_cap.bus, warm_cap.bus);
    assert_eq!(cold_cap.pcm, warm_cap.pcm);
    assert_eq!(cold_sys.snes_msu1_state(), warm_sys.snes_msu1_state());
    assert_eq!(
        &cold_sys.snes_memory(Memory::Wram)[0x100..0x106],
        &data[3..9]
    );

    // Rebind from warm to cold provider at an identical mid-run cut.
    let mid = Time::snes_master(2000);
    let mut rebind_sys = boot_msu1(LOROM, rom, 0, warm_src);
    rebind_sys.with_machine(|m| m.apu.dsp.write_register(0x6C, 0x20));
    let mut rebind_cap = Capture::default();
    assert_eq!(
        rebind_sys.run_snes(mid, DebugRequest::default(), &mut rebind_cap),
        StopOutcome::Reached(mid)
    );
    let mid_cold = Arc::new(ColdCacheSource::new(
        ResidentMsu1Source::from_raw(data.into_boxed_slice(), vec![(0, track0)]).unwrap(),
    ));
    rebind_sys.snes_rebind_msu1(mid_cold.clone()).unwrap();
    assert!(run_with_cold_retries(&mut rebind_sys, &mid_cold, end, &mut rebind_cap) >= 1);
    assert_eq!(rebind_cap.bus, warm_cap.bus);
    assert_eq!(rebind_cap.pcm, warm_cap.pcm);

    let bad_src = Arc::new(ResidentMsu1Source::from_raw(Box::new([]), vec![]).unwrap());
    assert_eq!(
        rebind_sys.snes_rebind_msu1(bad_src),
        Err(Msu1ManifestError::ManifestMismatch)
    );
}

#[test]
#[allow(clippy::similar_names)]
fn warm_vs_cold_empty_data_and_deterministic_io_fault() {
    let data: Vec<u8> = (0u8..32).map(|i| 0x40u8.wrapping_add(i)).collect();
    let track0 = make_pcm(0, &[[5000, -5000], [10000, -10000], [-7500, 7500]]);
    let rom = cache_gate_rom();
    let end = Time::snes_master(9000);

    let ao_warm_src =
        Arc::new(ResidentMsu1Source::from_raw(Box::new([]), vec![(0, track0.clone())]).unwrap());
    let ao_cold_src = Arc::new(ColdCacheSource::new(
        ResidentMsu1Source::from_raw(Box::new([]), vec![(0, track0)]).unwrap(),
    ));
    let mut ao_warm = boot_msu1(LOROM, rom.clone(), 0, ao_warm_src);
    let mut ao_cold = boot_msu1(LOROM, rom.clone(), 0, ao_cold_src.clone());
    ao_warm.with_machine(|m| m.apu.dsp.write_register(0x6C, 0x20));
    ao_cold.with_machine(|m| m.apu.dsp.write_register(0x6C, 0x20));
    let mut ao_wcap = Capture::default();
    let mut ao_ccap = Capture::default();
    assert_eq!(
        ao_warm.run_snes(end, DebugRequest::default(), &mut ao_wcap),
        StopOutcome::Reached(end)
    );
    assert!(run_with_cold_retries(&mut ao_cold, &ao_cold_src, end, &mut ao_ccap) >= 3);
    assert_eq!(ao_ccap.bus, ao_wcap.bus);
    assert_eq!(ao_ccap.pcm, ao_wcap.pcm);

    // Deterministic host I/O error never sets guest busy bits or advances cursor.
    let fault_src = Arc::new(FaultingSource {
        inner: ResidentMsu1Source::from_raw(data.into_boxed_slice(), vec![]).unwrap(),
    });
    let mut generic = boot_msu1(LOROM, rom.clone(), 0, fault_src.clone());
    let mut fault_sys = boot_msu1(LOROM, rom, 0, fault_src);
    match fault_sys.run_snes(end, DebugRequest::default(), &mut ()) {
        StopOutcome::MediaFault {
            error: Msu1ReadError::DataIoError { offset: 3 },
            ..
        } => {
            assert_eq!(fault_sys.snes_peek(0x00_2000).unwrap() & 0xC0, 0);
            assert_eq!(fault_sys.snes_msu1_state().unwrap().data_cursor, 3);
        }
        other => panic!("expected DataIoError at offset 3, got {other:?}"),
    }

    // The kernel's own loop stops at the same cut with the same state.
    let mut recovery = generic.slot();
    let start = generic.cut();
    match generic.run_until(&mut Play, end, &mut recovery) {
        RunOutcome::MediaFault { cut, fault } => {
            assert_eq!((fault.code, fault.frame), (3, 3));
            assert_ne!(cut, start);
            assert_eq!(cut, fault_sys.cut());
            assert_eq!(generic.cut(), cut);
        }
        other => panic!("expected a media fault, got {other:?}"),
    }
    assert!(
        positional(&generic) == positional(&fault_sys),
        "the two loops left different states"
    );
}

#[test]
fn sa1_and_superfx_coexist_with_msu1() {
    let data = Box::from([0x5Au8, 0xA5, 0x3C, 0xC3]);
    let track0 = make_pcm(0, &[[1234, -1234]]);
    let src = Arc::new(ResidentMsu1Source::from_raw(data, vec![(0, track0)]).unwrap());

    let mut sa1_sys = boot_msu1(
        Mapper::Sa1 { battery: false },
        make_lorom(&[0xDB]),
        0x2000,
        src.clone(),
    );
    assert_eq!(sa1_sys.snes_peek(0x00_2000), Some(0x02));
    assert_eq!(sa1_sys.snes_peek(0x00_2002), Some(b'S'));
    assert_eq!(sa1_sys.with_machine(|m| m.read(0x00_2001)), 0x5A);

    let mut gsu_sys = boot_msu1(
        Mapper::SuperFx {
            revision: GsuRevision::Gsu2,
            battery: false,
        },
        make_lorom(&[0xDB]),
        0x8000,
        src,
    );
    assert_eq!(gsu_sys.snes_peek(0x00_2000), Some(0x02));
    assert_eq!(gsu_sys.snes_peek(0x00_303B), Some(4));
    assert_eq!(gsu_sys.with_machine(|m| m.read(0x00_2001)), 0x5A);
}

#[test]
fn nec_dsp1_admitted_and_st010_rejected_with_msu1() {
    let src = Arc::new(
        ResidentMsu1Source::from_raw(Box::from([0x5Au8; 4]), vec![(0, make_pcm(0, &[[1, -1]]))])
            .unwrap(),
    );

    let dsp1_prog = vec![0u8; NecChip::Dsp1.prog_bytes()];
    let dsp1_data = vec![0u8; NecChip::Dsp1.data_bytes()];
    let dsp1_pair = nec_dsp::digest_firmware_pair(
        "mock-dsp1",
        "mock-dsp1-prog",
        "mock-dsp1-data",
        &dsp1_prog,
        &dsp1_data,
    );
    let dsp1_spec = NecBoardSpec {
        chip: NecChip::Dsp1,
        mapper: LOROM,
        bus_map: NecBusMap::LoRomUpper,
        sram_bytes: 0,
        pcb: Some("SHVC-1B0N-01"),
    };
    let dsp1_sys = System::snes_boot_with_nec_pair_and_msu1(
        Board::Ntsc3Chip213,
        dsp1_spec,
        make_lorom(&[0xDB]),
        &dsp1_pair,
        NecFirmwareInput::Split {
            program: Some(&dsp1_prog),
            program_encoding: NecProgramEncoding::PackedLe,
            data: Some(&dsp1_data),
            data_encoding: NecDataEncoding::PackedLe,
        },
        src.clone(),
        PowerOnPolicy::Zeroed,
        INSTANCE,
        IplRequest::OpenIpl,
        BootMode::Play,
    )
    .expect("DSP-1 + MSU-1 must boot");
    assert!(dsp1_sys.snes_has_nec_dsp());
    assert!(dsp1_sys.snes_has_msu1());
    assert_eq!(dsp1_sys.snes_peek(0x00_2000), Some(0x02));

    let st010_prog = vec![0u8; NecChip::St010.prog_bytes()];
    let st010_data = vec![0u8; NecChip::St010.data_bytes()];
    let st010_pair = nec_dsp::digest_firmware_pair(
        "mock-st010",
        "mock-st010-prog",
        "mock-st010-data",
        &st010_prog,
        &st010_data,
    );
    let st010_spec = NecBoardSpec {
        chip: NecChip::St010,
        mapper: LOROM,
        bus_map: NecBusMap::Seta,
        sram_bytes: 0x1000,
        pcb: Some("SHVC-1DS0B-01"),
    };
    let rejected = System::snes_boot_with_nec_pair_and_msu1(
        Board::Ntsc3Chip213,
        st010_spec,
        make_lorom(&[0xDB]),
        &st010_pair,
        NecFirmwareInput::Split {
            program: Some(&st010_prog),
            program_encoding: NecProgramEncoding::PackedLe,
            data: Some(&st010_data),
            data_encoding: NecDataEncoding::PackedLe,
        },
        src,
        PowerOnPolicy::Zeroed,
        INSTANCE,
        IplRequest::OpenIpl,
        BootMode::Play,
    );
    assert!(matches!(
        rejected,
        Err(BootError::Msu1(
            Msu1ManifestError::UnsupportedBoardCombination
        ))
    ));
}

/// A guest that streams data, polls the status and changes the volume while a
/// short track repeats.
fn streaming_guest(sys_source: Arc<dyn Msu1Source>) -> System<Snes> {
    let mut prog = Vec::new();
    for (reg, value) in [
        (0x2003, 0),
        (0x2004, 0),
        (0x2005, 0),
        (0x2006, 0xC0),
        (0x2007, 3),
    ] {
        store(&mut prog, reg, value);
    }
    let start = prog.len();
    load_store(&mut prog, 0x2001, 0x0100);
    load_store(&mut prog, 0x2000, 0x0101);
    prog.extend([0xEE, 0x02, 0x01]); // INC $0102
    load_store(&mut prog, 0x0102, 0x2006);
    let back = u8::try_from(256 - (prog.len() + 2 - start)).unwrap();
    prog.extend([0x80, back]); // BRA start
    let mut sys = boot_msu1(LOROM, make_lorom(&prog), 0, sys_source);
    sys.with_machine(|m| m.apu.dsp.write_register(0x6C, 0x20));
    sys
}

fn streaming_media() -> ResidentMsu1Source {
    let data: Vec<u8> = (0u8..=255).cycle().take(0x1000).collect();
    let track = make_pcm(1, &[[5000, -5000], [10000, -10000], [-7500, 7500]]);
    ResidentMsu1Source::from_raw(data.into_boxed_slice(), vec![(0, track)]).unwrap()
}

fn positional(sys: &System<Snes>) -> Vec<u8> {
    let mut bytes = vec![0; sys.snes_positional_len()];
    sys.save_snes_positional(&mut bytes, &mut sys.state_scratch())
        .unwrap();
    bytes
}

/// Keeps a run in the reference loop.
struct Hooked;

impl DebugObserver for Hooked {}

#[test]
fn play_fast_mixes_msu1_like_the_reference() {
    let boot = || streaming_guest(Arc::new(streaming_media()));
    for reset_at in [None, Some(25_001), Some(39_375)] {
        super::assert_play_matches_reference(boot, reset_at);
    }

    let (mut play, mut reference) = (boot(), boot());
    let (mut play_stage, mut reference_stage) = (SnesAvStage::new(), SnesAvStage::new());
    for field in 0..2 {
        let request = DebugRequest::default();
        assert!(matches!(
            play_stage.run_field(&mut play, request, &mut ()),
            StopOutcome::Reached(_)
        ));
        assert!(matches!(
            reference_stage.run_field(&mut reference, request, &mut Hooked),
            StopOutcome::Reached(_)
        ));
        let play_field = play_stage.finish(&play).unwrap();
        let reference_field = reference_stage.finish(&reference).unwrap();
        assert_eq!(play_field.audio, reference_field.audio, "field {field}");
        assert!(
            play_field
                .audio
                .iter()
                .any(|sample| sample.stereo != [0; 2])
        );
        assert_eq!(play_field.video_digest, reference_field.video_digest);
        assert!(positional(&play) == positional(&reference), "field {field}");
    }
}

/// Every byte and frame is a cache miss first. Both loops must stop at the same
/// cuts with the same errors and state, and go on from there.
#[test]
fn play_fast_stops_on_msu1_misses_like_the_reference() {
    let cold: [Arc<ColdCacheSource>; 2] =
        core::array::from_fn(|_| Arc::new(ColdCacheSource::new(streaming_media())));
    let [mut play, mut reference] = cold.each_ref().map(|cold| streaming_guest(cold.clone()));
    let (mut play_stage, mut reference_stage) = (SnesAvStage::new(), SnesAvStage::new());
    let target = Time::snes_apu(20_003);
    let (mut data, mut audio) = (0, 0);
    loop {
        let request = DebugRequest::default();
        let outcome = play_stage.run_to(&mut play, target, request, &mut ());
        assert_eq!(
            outcome,
            reference_stage.run_to(&mut reference, target, request, &mut Hooked)
        );
        assert!(
            positional(&play) == positional(&reference),
            "after {outcome:?}"
        );
        match outcome {
            StopOutcome::MediaFault {
                error: Msu1ReadError::DataCacheMiss { offset },
                ..
            } => {
                data += 1;
                for cold in &cold {
                    cold.warm_data(offset);
                }
            }
            StopOutcome::MediaFault {
                error: Msu1ReadError::AudioCacheMiss { track, frame },
                ..
            } => {
                audio += 1;
                for cold in &cold {
                    cold.warm_audio(track, frame);
                }
            }
            other => {
                assert_eq!(other, StopOutcome::Reached(target));
                break;
            }
        }
    }
    assert!(data > 10 && audio == 3, "{data} {audio}");
}
