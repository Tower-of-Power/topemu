// SPDX-License-Identifier: MPL-2.0
//! Synthetic board probes. Hardware expectations follow S-SG-SYS, with
//! single-source expectations where no board run is available. The
//! reproducible cold seed and Q-13 bus values are project policy.

use alloc::{vec, vec::Vec};
use core::num::NonZeroU64;

use top_bus::av::{AudioSink, FrameSink, PcmBatch, PixelCode, Span};
use top_bus::{CycleKind, Event};
use top_cart::sms::{Board, SgWiring};
use top_psg::Psg;
use top_state::PageImportError;
use top_time::PalScClock;

use super::tests::{Entry, Trace};
use super::*;
use crate::{Inspect, Play, RunOutcome};

const SG: SmsBoard = SmsBoard::Sg1000Ntsc;
const II: SmsBoard = SmsBoard::Sg1000IiNtsc;
const SC: SmsBoard = SmsBoard::Sc3000Ntsc;
const PAL_SC: SmsBoard = SmsBoard::Sc3000Pal;
const PAL_T: u64 = PalScClock::CPU_PSG_PERIOD.get() as u64;

fn boot(board: SmsBoard, rom: &[u8], wiring: Option<SgWiring>) -> System<Sms> {
    System::sms_boot_cartridge(
        board,
        rom.into(),
        wiring.map(Board::sg),
        None,
        NonZeroU64::MIN,
    )
    .unwrap()
}

fn run(machine: &mut System<Sms>, at: u64) {
    let mut slot = machine.slot();
    assert!(matches!(
        machine.run_until(&mut Play, Time::md(at), &mut slot),
        RunOutcome::Reached(cut) if cut == Time::md(at)
    ));
}

fn out(program: &mut Vec<u8>, port: u8, value: u8) {
    program.extend([0x3e, value, 0xd3, port]); // LD A,n; OUT (n),A
}

fn input_to(program: &mut Vec<u8>, port: u8, address: u16) {
    let [lo, hi] = address.to_le_bytes();
    program.extend([0xdb, port, 0x32, lo, hi]); // IN A,(n); LD (nn),A
}

fn store(program: &mut Vec<u8>, address: u16, value: u8) {
    let [lo, hi] = address.to_le_bytes();
    program.extend([0x3e, value, 0x32, lo, hi]);
}

// Single-source pressure and busy bits, consensus for axis polarity.
// The aliases, conversion time and edge calibration follow tablet.rs.
fn tablet_probe() -> Vec<u8> {
    use super::tests::read_mem;

    let mut rom = vec![];
    for (select, value, offset) in [(0x7fff, 0xfe, 0), (0x6000, 0xff, 4)] {
        store(&mut rom, select, value);
        read_mem(&mut rom, 0x9fff, offset);
        read_mem(&mut rom, 0xbfff, offset + 1);
        // LD A,($8000) / AND $80 / JR NZ back to the status read.
        rom.extend([0x3a, 0, 0x80, 0xe6, 0x80, 0x20, 0xf9]);
        read_mem(&mut rom, 0x8000, offset + 2);
        read_mem(&mut rom, 0xa000, offset + 3);
    }
    rom.push(0x76);
    rom.resize(0x2000, 0);
    rom
}

#[test]
fn sg_tablet_guest_polls_both_axes_and_pressure_with_pads_attached() {
    use cart::tablet::Pen;

    for board in [SG, II, SC, PAL_SC] {
        for (pen, up, x, y) in [
            (Pen::AWAY, 1, 0, 0),
            (Pen::at_pixel(60, 130, true), 0, 60, 162),
            (Pen::at_pixel(255, 0, false), 1, 251, 32),
        ] {
            let mut machine = boot(board, &tablet_probe(), Some(SgWiring::Tablet));
            machine.sample_sg_pen(pen).unwrap();
            run(&mut machine, board.field_ticks());
            assert_eq!(
                &machine.sms_wram()[0x100..0x108],
                &[0x80 | up, x, up, y, 0x80 | up, y, up, x]
            );
            assert_eq!(machine.sms_debug_byte(0x6000), 0xff);
            assert!(machine.sms_cart_ram().is_empty());
        }
    }
}

#[test]
fn sg_tablet_state_resumes_a_conversion_in_all_three_formats() {
    use cart::tablet::Pen;

    let rom = tablet_probe();
    let make = || boot(SG, &rom, Some(SgWiring::Tablet));
    let mut source = make();
    source.sample_sg_pen(Pen::at_pixel(11, 99, true)).unwrap();
    run(&mut source, 80 * Z);
    assert_eq!(source.sms_debug_byte(0x8000), 0x80);
    assert_eq!(source.sms_debug_byte(0xa000), 11);
    let mut slot = source.slot();
    source.save(&mut slot).unwrap();
    let mut tools = source.sms_file_tools().unwrap();
    let mut file = vec![0; tools.size_bound()];
    let len = source.sms_save_file(&mut file, &mut tools).unwrap();
    let mut positional = vec![0; source.sms_positional_len()];
    source
        .sms_encode(&mut positional, &mut source.state_scratch())
        .unwrap();

    let mut linear = boot(SG, &rom, None);
    assert!(linear.sample_sg_pen(Pen::AWAY).is_err());
    let before = super::tests::hash(&mut linear);
    assert!(
        linear
            .sms_load_file(&file[..len], &mut linear.sms_file_tools().unwrap())
            .is_err()
    );
    assert_eq!(super::tests::hash(&mut linear), before);

    let mut from_file = make();
    from_file.sms_load_file(&file[..len], &mut tools).unwrap();
    let mut from_positional = make();
    from_positional
        .sms_decode(&positional, &mut from_positional.state_scratch())
        .unwrap();
    let mut straight = make();
    straight.sample_sg_pen(Pen::at_pixel(11, 99, true)).unwrap();
    run(&mut straight, 1200 * Z);
    source.sample_sg_pen(Pen::AWAY).unwrap();
    run(&mut source, 700 * Z);
    source.load(&mut slot).unwrap();
    for mut restored in [source, from_file, from_positional] {
        assert_eq!(restored.sms_debug_byte(0x8000), 0x80);
        assert_eq!(restored.sms_debug_byte(0xa000), 11);
        run(&mut restored, 1200 * Z);
        assert_eq!(
            &restored.sms_wram()[0x100..0x108],
            &[128, 11, 0, 131, 128, 131, 0, 11]
        );
        assert_eq!(
            super::tests::hash(&mut restored),
            super::tests::hash(&mut straight)
        );
    }
}

#[test]
fn sg_wram_mirrors_and_default_rom_holes() {
    let mut rom = vec![];
    store(&mut rom, 0xc000, 0x15);
    store(&mut rom, 0xc400, 0x27);
    store(&mut rom, 0xc800, 0x39);
    store(&mut rom, 0x8000, 0x10);
    rom.push(0x76);

    for (board, physical, probes) in [
        (SG, 1024, [0x39, 0x39, 0x39]),
        (II, 1024, [0x39, 0x39, 0x39]),
        (SC, 2048, [0x39, 0x27, 0x39]),
    ] {
        let mut machine = boot(board, &rom, None);
        run(&mut machine, 100 * Z);
        assert_eq!(machine.sms_wram().len(), physical);
        assert_eq!(
            [0xc000, 0xc400, 0xc800].map(|a| machine.sms_debug_byte(a)),
            probes
        );
        assert_eq!(
            [0x4000, 0x8000, 0xbfff].map(|a| machine.sms_debug_byte(a)),
            [0xff; 3]
        );
        assert!(machine.sms_save_bytes().is_empty());
    }
}

#[test]
fn basic_overrides_probe_each_aperture_and_wram_takeover() {
    let mut rom = vec![];
    let addresses = [0x8000, 0x87ff, 0x8800, 0xbfff, 0xc000, 0xc800, 0xffff];
    for (value, address) in (1..).zip(addresses) {
        store(&mut rom, address, value);
    }
    rom.push(0x76);
    rom.resize(0x8000, 0);

    for (wiring, cart_bytes, expected) in [
        (SgWiring::BasicIIA, 0, [0xff, 0xff, 0xff, 0xff, 6, 6, 7]),
        (SgWiring::BasicIIB, 0x800, [1, 2, 0xff, 0xff, 6, 6, 7]),
        (SgWiring::BasicIIIA, 0x4000, [1, 2, 3, 4, 6, 6, 7]),
        (SgWiring::BasicIIIB, 0x8000, [1, 2, 3, 4, 5, 6, 7]),
    ] {
        let mut machine = boot(SC, &rom, Some(wiring));
        run(&mut machine, 180 * Z);
        assert_eq!(
            addresses.map(|a| machine.sms_debug_byte(a)),
            expected,
            "{wiring:?}"
        );
        assert_eq!(machine.sms_cart_ram().len(), cart_bytes);
        assert_eq!(machine.sms_wram().is_empty(), wiring == SgWiring::BasicIIIB);
        assert!(machine.sms_battery_save().is_none());
        assert_eq!(
            machine.sms_import_sram(0, &[0; 256]),
            Err(PageImportError::MissingBlock)
        );
    }
}

#[test]
fn sc_independent_strobes_and_unplugged_matrix() {
    let mut rom = vec![];
    out(&mut rom, 0x03, 0x92); // PSG tone 0 attenuation, VDP control byte one, PPI mode.
    out(&mut rom, 0x23, 0x81); // PSG tone 0, VDP control byte two (R1).
    out(&mut rom, 0xde, 6);
    input_to(&mut rom, 0xdd, 0xc000);
    out(&mut rom, 0xdf, 9); // BSR C4, row still 6.
    input_to(&mut rom, 0xdd, 0xc001);
    input_to(&mut rom, 0xde, 0xc002);
    out(&mut rom, 0x5e, 7); // PSG+PPI, VDP is not selected.
    input_to(&mut rom, 0xdd, 0xc003);
    out(&mut rom, 0x9f, 8); // VDP+PPI, BSR C4 off.
    input_to(&mut rom, 0xde, 0xc004);
    input_to(&mut rom, 0xe0, 0xc005); // No driver.
    input_to(&mut rom, 0x9d, 0xc006); // VDP status + PPI B.
    input_to(&mut rom, 0xbf, 0xc007); // Status after read clear.
    rom.push(0x76);
    // Delay the I/O probe until the TI frame flag is latched.
    let mut delayed = vec![0x01, 0x00, 0x08, 0x0b, 0x78, 0xb1, 0x20, 0xfb];
    delayed.extend_from_slice(&rom);
    let mut machine = boot(SC, &delayed, None);
    machine
        .submit_input(
            Time::md(0),
            SmsInput::ScContact {
                contact: ScContact::SHIFT,
                pressed: true,
            },
        )
        .unwrap();
    machine
        .submit_input(Time::md(0), SmsInput::PadB(1 << 2))
        .unwrap();
    let mut slot = machine.slot();
    let mut inspect = Inspect::trace(Trace::default(), TableKind::Fast);
    assert!(matches!(
        machine.run_until(&mut inspect, Time::md(FIELD_TICKS), &mut slot),
        RunOutcome::Reached(_)
    ));
    assert_eq!(
        &machine.sms_wram()[..8],
        &[0x97, 0x97, 0x16, 0x9e, 7, 0xff, 0x80, 31]
    );
    assert_eq!(machine.machine().audio.psg.view().periods[0], 0x71);
    assert_eq!(machine.machine().audio.psg.view().atten[0], 2);
    assert_eq!(
        inspect
            .obs
            .0
            .iter()
            .filter(|item| matches!(
                item,
                Entry::Event(Event::HardwareHypothesis {
                    id: HackId::ScBusRead,
                    ..
                })
            ))
            .count(),
        1
    );
    assert!(machine.sms_fired_hacks().used(HackId::ScBusRead));
}

#[test]
fn sc_contended_read_still_refills_the_ti_data_buffer() {
    let mut rom = vec![];
    out(&mut rom, 0xdf, 0x92);
    out(&mut rom, 0xde, 7);
    out(&mut rom, 0xbf, 0x80);
    out(&mut rom, 0xbf, 0x81); // 16 KiB DRAM organization
    out(&mut rom, 0xbf, 0);
    out(&mut rom, 0xbf, 0x40); // Write address zero
    out(&mut rom, 0xbe, 0xa5);
    out(&mut rom, 0xbe, 0xcd);
    out(&mut rom, 0xbf, 0);
    out(&mut rom, 0xbf, 0); // Prefetch byte zero
    input_to(&mut rom, 0x9c, 0xc000); // VDP data + PPI A, refills byte one
    input_to(&mut rom, 0xbe, 0xc001); // VDP alone
    rom.push(0x76);

    let mut machine = boot(SC, &rom, None);
    machine
        .submit_input(Time::md(0), SmsInput::PadA(1))
        .unwrap();
    run(&mut machine, 250 * Z);
    assert_eq!(&machine.sms_wram()[..2], &[0xa4, 0xcd]);
    assert!(machine.sms_fired_hacks().used(HackId::ScBusRead));
}

#[test]
fn sg_vram_and_frame_flag_run_without_any_hypothesis() {
    let mut rom = vec![];
    out(&mut rom, 0xbf, 0x80);
    out(&mut rom, 0xbf, 0x81); // 16 KiB DRAM organization
    out(&mut rom, 0xbf, 0);
    out(&mut rom, 0xbf, 0x40); // Write address zero
    out(&mut rom, 0xbe, 0xa5);
    out(&mut rom, 0xbe, 0xcd);
    rom.push(0x76);
    for board in [SG, II, SC, PAL_SC] {
        let mut machine = System::sg_boot_configured(
            board,
            rom.clone().into(),
            None,
            None,
            VideoHacks::STRICT,
            NonZeroU64::MIN,
        )
        .unwrap();
        run(&mut machine, board.field_ticks());
        assert_eq!(machine.sms_fired_hacks(), VideoHacks::STRICT);
        let BoardVideo::Ti(vdp) = &machine.machine().vdp else {
            panic!("TI board")
        };
        assert_eq!(vdp.vram()[..2], [0xa5, 0xcd]);
        assert_eq!(vdp.peek_status() & 0x80, 0x80);
    }
}

#[test]
fn sc_bus_read_hack_stops_before_float_or_contention() {
    for port in [0xe0, 0x9d] {
        let mut machine = System::sg_boot_configured(
            SC,
            [0xdb, port, 0x76].into(),
            None,
            None,
            VideoHacks::STRICT,
            NonZeroU64::MIN,
        )
        .unwrap();
        let mut slot = machine.slot();
        assert!(matches!(
            machine.run_until(&mut Play, Time::md(30 * Z), &mut slot),
            RunOutcome::UnknownHardware { cut, evidence }
                if cut.edge == 11 * Z && evidence.contains("HACK-0017")
        ));
        assert!(!machine.sms_fired_hacks().used(HackId::ScBusRead));
        assert_eq!(machine.sms_cpu().regs.a, 0xff);
    }
}

#[test]
fn sc_ppi_retains_group_modes_with_mode_zero_pins() {
    // The mode-0 projection is the documented implementation limit.
    let mut io = ScIo::COLD;
    let pads = [0xaa, 0x05];
    io.set_contact(0x80 | ScContact::SHIFT.id());
    io.write(3, 0x92);

    for groups in [0x00, 0x04, 0x20, 0x40, 0x64] {
        let control = 0x92 | groups;
        io.write(2, 0x16);
        assert_eq!(io.read(1, pads, false), 0x97);
        io.write(3, control); // Mode set clears output latches.
        assert!(io.valid(true));
        assert_eq!(io.read(2, pads, false), 0);
        io.write(2, 6);
        io.write(3, 9); // BSR C4, without selecting another row.
        assert_eq!(io.read(2, pads, false), 0x16);
        assert_eq!(io.read(1, pads, false), 0x97);
        io.write(2, 7);
        assert_eq!(io.read(0, pads, false), 0xaa);
        assert_eq!(io.read(1, pads, false), 0x95);
    }
}

#[test]
fn sg_pause_and_sc_reset_generate_one_nmi_per_press_without_resetting_devices() {
    let mut rom = vec![];
    rom.extend([0x31, 0xf0, 0xc3]); // LD SP,$C3F0
    store(&mut rom, 0xc000, 0x45);
    out(&mut rom, 0xbf, 0x07); // Leave a TI control byte pending.
    rom.extend([0x76, 0x18, 0xfd]); // HALT; JR back to HALT
    rom.resize(0x66, 0);
    rom.extend([0x21, 0x01, 0xc0, 0x34, 0xed, 0x45]); // INC ($C001); RETN
    for board in [SG, II, SC] {
        let mut machine = boot(board, &rom, None);
        let button = if board == SC {
            SmsInput::Reset
        } else {
            SmsInput::Pause
        };
        for (tick, level) in [(100, true), (200, true), (400, false), (500, true)] {
            machine
                .submit_input(Time::md(tick * Z), button(level))
                .unwrap();
        }
        run(&mut machine, 350 * Z);
        assert_eq!(&machine.sms_wram()[..2], &[0x45, 1]);
        run(&mut machine, 800 * Z);
        assert_eq!(&machine.sms_wram()[..2], &[0x45, 2]);
        assert_eq!(machine.sms_field_origin(), 0);
    }
}

#[test]
fn sg_state_refuses_sega_memory_control_bits() {
    let machine = boot(SG, &[0x76], None);
    let chip = machine.machine();
    let mut image = Sms::scalar_seed(chip);
    assert_eq!(SmsMachine::validate(&image, chip.config()), Ok(()));
    image.base.bus.io.memory_control = 0x40;
    assert_eq!(
        SmsMachine::validate(&image, chip.config()),
        Err(StateError::InvalidScalar)
    );
}

#[test]
fn sg_nominal_field_contains_228_cpu_t_states_per_line() {
    // All NOPs: one M1 transaction every four T-states. One field fits
    // in the addressable ROM and both line and field contain whole M1s.
    let rom = vec![0; 0x8000];
    for board in [SG, II, SC] {
        let mut machine = boot(board, &rom, None);
        let identity = machine.sms_session_identity().discrete.unwrap();
        assert_eq!(identity.tick_rate, 161_079_525);
        assert_eq!(identity.vdp_input_ticks.get(), 15);
        assert_eq!(identity.cpu_psg_input_ticks.get(), 45);
        assert_eq!(board.lines_per_field(), 262);
        let mut slot = machine.slot();
        for line in 1..=262 {
            let at = line * 228 * Z;
            assert!(matches!(
                machine.run_until(&mut Play, Time::md(at), &mut slot),
                RunOutcome::Reached(_)
            ));
            assert_eq!(machine.machine().cpu.now(), at);
            let BoardVideo::Ti(vdp) = &machine.machine().vdp else {
                panic!("TI board")
            };
            assert_eq!(vdp.next_dot(), (at, u16::try_from(line % 262).unwrap(), 0));
        }
    }
}

#[test]
fn sn76489a_write_on_clock_tie_noise_sequence_and_zero_reload() {
    let mut rom = vec![];
    out(&mut rom, 0x7f, 0xe4); // 15-bit white noise, fastest fixed rate.
    out(&mut rom, 0x7f, 0xf0);
    rom.push(0x76);
    let mut machine = boot(SG, &rom, None);
    let mut slot = machine.slot();
    let mut pcm = Pcm::default();
    let mut reference = Psg::power_on(SG.psg_config());
    let tie = 18 * Z; // LD A,n = 7 T, OUT (n),A = 11 T.
    reference.advance_master_ticks(tie);
    reference.write(0xe4);
    assert!(matches!(
        machine.run_with_audio(&mut Play, Time::md(tie + 1), &mut slot, &mut pcm),
        RunOutcome::Reached(_)
    ));
    assert_eq!(machine.machine().audio.psg.state(), reference.state());
    let mut sequence = Vec::new();
    let mut last = 0;
    let mut tone_changes = Vec::new();
    let mut tone = reference.view().polarity[0];
    for input in 19..=35_000 {
        let at = input * Z + 1;
        assert!(matches!(
            machine.run_with_audio(&mut Play, Time::md(at), &mut slot, &mut pcm),
            RunOutcome::Reached(_)
        ));
        let psg = machine.machine().audio.psg.view();
        if input >= 64 && last != psg.lfsr {
            sequence.push(psg.lfsr);
            last = psg.lfsr;
        }
        if tone != psg.polarity[0] {
            tone_changes.push(input);
            tone = psg.polarity[0];
        }
    }
    let white_next = |bits: u16| (bits >> 1) | (((bits ^ (bits >> 1)) & 1) << 14);
    let expected: Vec<_> = core::iter::successors(Some(0x4000), |&bits| Some(white_next(bits)))
        .take(20)
        .collect();
    assert_eq!(sequence[..20], expected);
    assert!(tone_changes.len() >= 2);
    assert!(
        tone_changes
            .windows(2)
            .all(|pair| pair[1] - pair[0] == 16 * 1024),
        "{tone_changes:?}"
    );
    assert_eq!(machine.sms_session_identity().behaviour_epoch, 21);
    assert_eq!(pcm.0.iter().map(|frame| frame[0]).max(), Some(8191));
    assert!(pcm.0.iter().all(|frame| frame[0] == frame[1]));
}

#[derive(Default)]
struct Pcm(Vec<[i16; 2]>);
impl AudioSink for Pcm {
    fn push(&mut self, batch: PcmBatch<'_>) {
        self.0.extend_from_slice(batch.frames);
    }
}

#[derive(Default)]
struct Dots(Vec<(u64, u16, PixelCode)>);
impl FrameSink for Dots {
    fn span(&mut self, span: Span, codes: &[PixelCode]) {
        self.0.extend(
            (0..)
                .zip(codes)
                .map(|(i, &code)| (span.start + i * span.period, span.raster, code)),
        );
    }
}

fn capture(machine: &mut System<Sms>, to: u64, dots: &mut Dots, pcm: &mut Pcm) {
    let mut slot = machine.slot();
    let mut output = SmsOutput::for_board(machine.sms_board());
    assert!(matches!(
        machine.run_with_sms_output(&mut Play, Time::md(to), &mut slot, &mut output, dots, pcm,),
        RunOutcome::Reached(_)
    ));
}

#[derive(Default)]
struct JrCompletions(u64);

impl top_bus::Observer for JrCompletions {
    type Reason = core::convert::Infallible;
    const ENABLED: bool = true;

    fn event(&mut self, _: u8, _: &Event) {}
    fn apply(&mut self, _: u16, _: &top_bus::Apply) {}

    fn probe(&mut self, probe: &top_bus::ProbeEvent, _: bool) -> top_bus::Flow<Self::Reason> {
        if let top_bus::ProbeEvent::InsnEnd { at, .. } = probe {
            self.0 += 1;
            assert_eq!(*at, self.0 * 12 * PAL_T);
        }
        top_bus::Flow::Continue
    }
}

impl crate::Rewind for JrCompletions {
    type Mark = u64;
    fn mark(&mut self) -> u64 {
        self.0
    }
    fn rewind(&mut self, mark: &u64) {
        self.0 = *mark;
    }
}

#[test]
fn pal_sc_inputs_count_from_the_common_origin_without_drift() {
    let mut machine = boot(PAL_SC, &[0x18, 0xfe], None); // JR to self, 12 T-states.
    let mut recovery = machine.slot();
    assert!(matches!(
        machine.run_until(&mut Play, Time::md(u64::MAX), &mut recovery),
        RunOutcome::InvalidTarget
    ));
    assert_eq!(machine.cut(), Time::md(0));
    let mut exec = Inspect::trace(JrCompletions::default(), TableKind::Fast);
    let hz = u128::from(PAL_SC.ticks_per_second());
    let inputs = |tick, frequency| u64::try_from(u128::from(tick) * frequency / hz).unwrap();
    for (n, d) in [(1, 2000), (7, 51), (1, 1), (12, 5)] {
        let approximate = u64::try_from(hz * n / d).unwrap();
        // Stop between instructions with no partially completed T-state
        // to infer from the next CPU observation.
        let t = approximate / (12 * PAL_T) * (12 * PAL_T) + PAL_T / 2;
        super::tests::run(&mut machine, &mut exec, t + 1, &mut recovery);
        let m = machine.machine();
        let expected = inputs(t, 3_580_000);
        assert_eq!(12 * exec.obs.0, expected);
        assert_eq!(m.audio.psg.state().reached() / Z, expected);
        let BoardVideo::Ti(vdp) = &m.vdp else {
            panic!("TI board");
        };
        // The dot at the origin is a raster event. Only later input edges
        // count in (0,t]. The odd input between dots has no raster effect.
        let last_dot = vdp.next_dot().0 - u64::from(PAL_SC.dot_period());
        let video_period = u64::from(vdp.config().input_ticks.get());
        let video_inputs = last_dot / video_period + u64::from(t - last_dot >= video_period);
        assert_eq!(video_inputs, inputs(t, 10_738_635));
    }
}

#[derive(Default)]
struct PalCapture {
    dots: Dots,
    pcm: Pcm,
    trace: Trace,
}

impl PalCapture {
    fn run(&mut self, system: &mut System<Sms>, to: u64) {
        let mut recovery = system.slot();
        let mut output = SmsOutput::for_board(PAL_SC);
        let mut exec = Inspect::trace(core::mem::take(&mut self.trace), TableKind::Exact);
        assert!(matches!(
            system.run_with_sms_output(&mut exec, Time::md(to), &mut recovery, &mut output,
                &mut self.dots, &mut self.pcm),
            RunOutcome::Reached(cut) if cut == Time::md(to)
        ));
        self.trace = exec.obs;
    }
}

#[test]
#[allow(clippy::too_many_lines)] // Observe the same pending tie in each state form.
fn pal_sc_exclusive_tie_replays_bus_indices_pcm_and_phase() {
    const TIE: u64 = 2_864_000 * PAL_T;
    let field = PAL_SC.field_ticks();
    let start = (TIE / field - 1) * field;
    let end = start + 4 * field;
    let mut rom = vec![];
    out(&mut rom, 0xbf, 0x06); // First TI control byte, backdrop index 6.
    for data in [0x82, 0x00, 0x90] {
        out(&mut rom, 0x7f, data);
    }
    // Two loops of (26 × 55075 + 5)T. Together with the five
    // 18T LD/OUT pairs this puts the final OUT on a visible dot.
    for _ in 0..2 {
        let [lo, hi] = 55_075u16.to_le_bytes();
        rom.extend([0x01, lo, hi, 0x0b, 0x78, 0xb1, 0x20, 0xfb]);
    }
    out(&mut rom, 0x3f, 0x87); // TI R7 and PSG tone latch share this strobe.
    rom.push(0x76);

    let mut split = boot(PAL_SC, &rom, None);
    run(&mut split, start);
    let mut initial = split.slot();
    split.save(&mut initial).unwrap();
    let mut expected = PalCapture::default();
    expected.run(&mut split, end);
    let expected_hash = super::tests::hash(&mut split);
    split.load(&mut initial).unwrap();

    let mut actual = PalCapture::default();
    actual.run(&mut split, TIE);
    let video_prefix = actual.dots.0.len();
    let pcm_prefix = actual.pcm.0.len();
    let trace_prefix = actual.trace.0.len();
    let m = split.machine();
    assert_eq!(m.bus.transaction.pending_effect(), Some(TIE));
    assert_eq!(m.audio.psg.state().reached() / Z, TIE / PAL_T - 1);
    let mut psg = Psg::power_on(PAL_SC.psg_config());
    psg.load_scalars(m.audio.psg.state());
    psg.advance_master_ticks(Z);
    psg.write(0x87);
    let mut tools = split.sms_file_tools().unwrap();
    let mut file = vec![0; tools.size_bound()];
    let len = split.sms_save_file(&mut file, &mut tools).unwrap();
    let mut positional = vec![0; split.sms_positional_len()];
    split
        .sms_encode(&mut positional, &mut split.state_scratch())
        .unwrap();

    actual.run(&mut split, TIE + 1);
    assert_eq!(split.machine().audio.psg.state(), psg.state());
    assert_eq!(actual.pcm.0.len(), pcm_prefix + 1);
    assert_eq!(actual.dots.0.len(), video_prefix + 1);
    assert_eq!(actual.dots.0[video_prefix].0, TIE);
    assert_eq!(actual.dots.0[video_prefix].2.0 & 15, 1);
    actual.run(&mut split, end);
    assert_eq!(actual.dots.0[video_prefix + 1].2.0 & 15, 6);
    assert_eq!(
        actual
            .trace
            .0
            .iter()
            .filter(|entry| matches!(
                entry,
                Entry::Event(Event::Cycle {
                    kind: CycleKind::IoWrite,
                    effect: TIE,
                    ..
                })
            ))
            .count(),
        1
    );
    assert_eq!(actual.trace.0, expected.trace.0);
    assert_eq!(actual.dots.0, expected.dots.0);
    assert_eq!(actual.pcm.0, expected.pcm.0);
    assert_eq!(super::tests::hash(&mut split), expected_hash);

    for file_form in [true, false] {
        if file_form {
            split.sms_load_file(&file[..len], &mut tools).unwrap();
        } else {
            split
                .sms_decode(&positional, &mut split.state_scratch())
                .unwrap();
        }
        let mut suffix = PalCapture::default();
        suffix.run(&mut split, end);
        assert_eq!(suffix.trace.0, expected.trace.0[trace_prefix..]);
        assert_eq!(suffix.dots.0, expected.dots.0[video_prefix..]);
        assert_eq!(suffix.pcm.0, expected.pcm.0[pcm_prefix..]);
        assert_eq!(super::tests::hash(&mut split), expected_hash);
    }

    let mut ntsc = boot(SC, &rom, None);
    let before = super::tests::hash(&mut ntsc);
    assert!(matches!(
        ntsc.sms_load_file(&file[..len], &mut ntsc.sms_file_tools().unwrap()),
        Err(top_state::file::Error::Identity(_))
    ));
    assert_eq!(super::tests::hash(&mut ntsc), before);
}

#[test]
fn sc_split_file_positional_and_slot_restore_match_native_outputs() {
    let mut rom = vec![];
    out(&mut rom, 0xbf, 0x06);
    out(&mut rom, 0xbf, 0x87); // Coloured backdrop
    out(&mut rom, 0xdf, 0x92);
    out(&mut rom, 0xde, 6);
    input_to(&mut rom, 0xdd, 0x8000); // Store in volatile cart RAM.
    out(&mut rom, 0xbe, 0x51); // This TI write waits for its slot at the cut.
    rom.push(0x76);
    rom.resize(0x8000, 0);
    let make = || {
        let mut machine = boot(SC, &rom, Some(SgWiring::BasicIIB));
        for (at, pressed) in [(0, true), (200 * Z, false)] {
            machine
                .submit_input(
                    Time::md(at),
                    SmsInput::ScContact {
                        contact: ScContact::SHIFT,
                        pressed,
                    },
                )
                .unwrap();
        }
        machine
    };
    // The final OUT ends at 114 T-states, dot 171. The slot is at dot 177.
    let cut = 115 * Z + 1;
    let mut split = make();
    let mut prefix = Dots::default();
    let mut pcm_prefix = Pcm::default();
    capture(&mut split, cut, &mut prefix, &mut pcm_prefix);
    let mut file_tools = split.sms_file_tools().unwrap();
    let mut file_state = vec![0; file_tools.size_bound()];
    let len = split
        .sms_save_file(&mut file_state, &mut file_tools)
        .unwrap();
    let mut positional = vec![0; split.sms_positional_len()];
    split
        .sms_encode(&mut positional, &mut split.state_scratch())
        .unwrap();
    let mut slot = split.slot();
    split.save(&mut slot).unwrap();

    let mut straight = make();
    let mut dots = Dots::default();
    let mut pcm = Pcm::default();
    capture(&mut straight, FIELD_TICKS, &mut dots, &mut pcm);
    assert_eq!(
        dots.0.len(),
        usize::from(ti::ACTIVE_LINES * ti::PICTURE_DOTS)
    );
    assert_eq!(straight.sms_cart_ram()[0], 0x97);
    assert!(
        dots.0
            .iter()
            .any(|&(_, _, code)| code == PixelCode(PixelCode::TI_COMPOSITE | (1 << 19) | 6))
    );

    let mut from_file = make();
    from_file
        .sms_load_file(&file_state[..len], &mut file_tools)
        .unwrap();
    let mut from_positional = make();
    from_positional
        .sms_decode(&positional, &mut from_positional.state_scratch())
        .unwrap();
    run(&mut split, cut + Z);
    split.load(&mut slot).unwrap();
    for mut restored in [from_file, from_positional, split] {
        let mut replay = Dots(prefix.0.clone());
        let mut replay_pcm = Pcm(pcm_prefix.0.clone());
        capture(&mut restored, FIELD_TICKS, &mut replay, &mut replay_pcm);
        assert_eq!(replay.0, dots.0);
        assert_eq!(replay_pcm.0, pcm.0);
        assert_eq!(restored.sms_cart_ram(), straight.sms_cart_ram());
        assert_eq!(
            super::tests::hash(&mut restored),
            super::tests::hash(&mut straight)
        );
    }

    let mut wrong = boot(SC, &rom, Some(SgWiring::BasicIIIA));
    let before = super::tests::hash(&mut wrong);
    assert!(
        wrong
            .sms_load_file(&file_state[..len], &mut wrong.sms_file_tools().unwrap())
            .is_err()
    );
    assert_eq!(super::tests::hash(&mut wrong), before);
}

#[test]
fn sg_odd_pad_pins_and_im0_acknowledge() {
    let mut rom = vec![];
    out(&mut rom, 0xbf, 0xa0); // R1: IRQ on, display off.
    out(&mut rom, 0xbf, 0x81);
    input_to(&mut rom, 0x7f, 0xc000); // No Sega H counter.
    input_to(&mut rom, 0xff, 0xc001); // Mirrored odd pad port.
    rom.extend([0xfb, 0x76]); // EI; HALT (IM0 from cold preset).
    rom.resize(0x38, 0);
    store(&mut rom, 0xc002, 0x38);
    rom.push(0x76);
    let mut machine = boot(II, &rom, None);
    machine
        .submit_input(Time::md(0), SmsInput::PadB(1 << 2))
        .unwrap();
    let mut slot = machine.slot();
    let mut trace = Inspect::trace(Trace::default(), TableKind::Fast);
    assert!(matches!(
        machine.run_until(&mut trace, Time::md(FIELD_TICKS), &mut slot),
        RunOutcome::Reached(_)
    ));
    assert_eq!(&machine.sms_wram()[..3], &[0xff, 0xfe, 0x38]);
    assert!(trace.obs.0.iter().any(|entry| matches!(
        entry,
        Entry::Event(Event::Cycle {
            kind: CycleKind::Iack,
            data: 0xff,
            ..
        })
    )));
    let BoardVideo::Ti(vdp) = &machine.machine().vdp else {
        panic!("TI board")
    };
    assert!(vdp.irq_asserted());
}

#[test]
fn pal_sc_odd_tick_warm_reset_replays_across_the_first_input_edge() {
    let rom = [0x3e, 0x90, 0xd3, 0x7f, 0x18, 0xfa];
    let mut machine = boot(PAL_SC, &rom, None);
    let reset = PAL_SC.field_ticks() + 1;
    let end = reset + 2 * PAL_SC.field_ticks();
    run(&mut machine, reset);
    machine
        .submit_input(Time::md(reset), SmsInput::WarmReset)
        .unwrap();

    let mut initial = machine.slot();
    machine.save(&mut initial).unwrap();
    let mut straight = PalCapture::default();
    straight.run(&mut machine, end);
    assert_eq!(machine.machine().bus.reset_at, reset);
    let hash = super::tests::hash(&mut machine);

    machine.load(&mut initial).unwrap();
    let mut split = PalCapture::default();
    split.run(&mut machine, reset + PAL_T);
    assert_eq!(machine.machine().audio.psg.state().reached(), 0);
    let mut file_tools = machine.sms_file_tools().unwrap();
    let mut file = vec![0; file_tools.size_bound()];
    let len = machine.sms_save_file(&mut file, &mut file_tools).unwrap();
    machine
        .sms_load_file(&file[..len], &mut file_tools)
        .unwrap();
    split.run(&mut machine, reset + PAL_T + 1);
    assert_eq!(machine.machine().audio.psg.state().reached(), Z);
    split.run(&mut machine, end);

    assert_eq!(split.trace.0, straight.trace.0);
    assert_eq!(split.dots.0, straight.dots.0);
    assert_eq!(split.pcm.0, straight.pcm.0);
    assert_eq!(super::tests::hash(&mut machine), hash);
}
