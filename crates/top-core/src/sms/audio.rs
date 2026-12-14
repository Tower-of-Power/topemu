// SPDX-License-Identifier: MPL-2.0
//! SMS/GG sound integration: PSG writes and the Sega reference variant, FM control/detection ports and board routing. Citations refer to the numbered references in `crates/top-core/src/sms/mod.rs`.
//!
//! ### 6. Sound integration
//!
//! #### 6.1 PSG
//!
//! Writes throughout $40–$7F feed PSG data on both demos. Use the `shared PSG spec` (`crates/top-psg/src/lib.rs`) for the tone, volume and noise registers. The Sega reference oscillator visits each channel every 16 input clocks. At period zero it toggles each visit. Filtering leaves the half-amplitude baseband component, and rate-3 noise still receives tone 2 rising edges. `crates/top-psg/src/lib.rs` “Tone channels” and “Noise channel” (consensus for the modeled Sega reference).
//!
//! The Genesis noise measurement supports a 16-stage right shift with white feedback from bits 0 and 3 and periodic feedback from bit 0. **Demo policy** uses that Sega variant on SMS2/GG. Discrete TI models include 15-stage variants and the SN76489 versus SN76489A output-stage difference remains unresolved. `crates/top-psg/src/lib.rs` “Variants and clocks”, [U-0290] (hw-measured for the cited captures). MAME initializes discrete TI attenuation to zero and limits its startup evidence to the tested parts. The shared PSG spec records a conflicting report of variable discrete-chip startup. `ref: mame@14a711c:src/devices/sound/sn76496.cpp:238-253` (single-source). GG power-on silence is official (\[3] PSG manual). The MD 315-5313A latch-3 report is specific to that chip. §3.2 and [U-0458] specify how to obtain repeatable SMS/GG startup phase and silence. `ref: Genesis-Plus-GX@2499cd3:core/sound/psg.c:119-140` (single-source).
//!
//! #### 6.2 FM control and detection
//!
//! | Configuration | Port effects |
//! |---|---|
//! | Japanese SMS with built-in YM2413 | $F0/$F1 write address/data. $F2 low bits (binary) select PSG only (00), FM only (01), mute both (10), mix both (11). Reads return the latch in bits 1–0, zero in 4–2 and C-Sync counter bits 11, 7, 3 in bits 7, 6, 5. \[16], `ref: mame@14a711c:src/mame/sega/sms_m.cpp:360-409` (consensus for routing, single-source for counter wiring). Physical sync edge/reset in [U-0445]. |
//! | Mark III with external FM unit | $F0/$F1 write address/data. $F2 bit 0 switches between PSG and FM, bit 1 has no routing effect. Add-on readback and analogue mixing are [U-0449]. \[16] (single-source) |
//! | Export SMS2, FM absent | **Demo policy:** writes to $F0–$F2 do nothing. $F2 reads the even pad port ($DC) with controller I/O enabled, $FF with $3E bit 2 set. Derived from \[1] §§3–4 and 7, lines 160–175, 281–283, 492–494 (single-source). \[16] instead reports low bits binary 10 on non-Japanese SMS without FM. No board-specific reconciliation: [U-0449]. |
//! | Export SMS1, FM absent | Same pad mirror with I/O on. With I/O off use last fetch for the immediate port read per \[1] §4 lines 281–283. GPGX starts the export FM-absent result at $FF and leaves it there with I/O off, including on SMS1. `ref: Genesis-Plus-GX@2499cd3:core/memz80.c:610-626` (single-source each), [U-0440], [U-0449]. |
//! | GG and the MD/PBC tested by `MacDonald`, FM absent | $F2 is outside their four exact pad ports. It reads $FF regardless of the controller gate, and writes have no effect. \[1] §3 lines 189–192, 206–209, 240–243 (single-source) |
//! | Bare Mark III | The unclaimed even peripheral offset reads the pad. An installed expansion can claim it (§1.4). \[16], `ref: mame@14a711c:src/mame/sega/sms_m.cpp:735-760` (consensus) |
//!
//! On consoles with $3E, FM probing software saves the slot shadow at $C000, writes the control value with bit 2 set to hide pad aliases, writes alternating 0 and 1 to $F2 and compares the low three bits on each read. It restores the saved $3E value after probing. \[17], \[1] §7 (single-source for procedure).
//!
//!
//! [U-0290]: archived source
//! [U-0440]: archived source
//! [U-0445]: archived source
//! [U-0449]: archived source
//! [U-0458]: archived source
//!
//! SG/SC discrete sound and cold state. Citations refer to the numbered references in the SG/SC section of `crates/top-core/src/sms/mod.rs`.
//!
//! Three ten-bit tone periods and one noise source have independent four-bit attenuators (0 loudest, 15 mute, nominal 2 dB steps). D7=1 selects channel/register and supplies its low nibble. A subsequent data byte supplies six high period bits for a tone. Half-period is 16 input clocks times N, with zero counting as 1024. White noise on the discrete profile is a 15-stage right shift with XOR of bits 0 and 1 fed into bit 14. Periodic noise recirculates bit 0. Writing noise control reseeds the sequence (one high bit at the feedback end). Select fixed rates clock/512, /1024, /2048 or tone 2. SN76489AN READY takes about 32 input clocks per write. PSG pin polarity and output-stage phase depend on part. See the `discrete PSG evidence` (`crates/top-psg/src/lib.rs`) and \[15], operation §§1–7 (`official` for interface and nominal attenuation, `single-source` for zero reload, `consensus` for shared discrete model, [U-0524] for board startup/phase). \[1] §1-3 identifies SN76489AN (`official`).
//!
//! Cold WRAM/VRAM bytes and PSG latch, tone phase and volume lack a board-wide measured preset. On one SC-3000H a cold start produced a tone and a short power cycle retained audible programming. Initialize undefined state reproducibly as project policy, record the preset, and leave all device state intact on Pause/NMI except the CPU's normal NMI response. VDP reset is specified in `S-SG-VDP` (`crates/top-vdp/src/ti.rs`). \[2] §4 (`hw-measured` for audible observation), [U-0524] (`unknown` for register contents).
//!
//!
//! [U-0524]: archived source
use alloc::{boxed::Box, vec::Vec};

use top_audio::{
    PsgMixer,
    sms::{Fm, MAX_LEVEL, PsgEffects, SmsAudioFrontEnd, levels},
};
use top_psg::{Psg, PsgConfig, PsgState};
use top_state::{StateError, Stateful, pod_struct};
use top_time::PalScClock;

use super::{SmsBoard, Z, enhanced_psg::EnhancedPsg};

impl SmsBoard {
    pub(super) const fn psg_config(self) -> PsgConfig {
        self.audio_board().psg_config()
    }
}

impl PsgEffects for EnhancedPsg {
    fn before_span(&mut self, psg: &Psg, tick_rate: u64) {
        if self.due {
            let (periods, atten) = psg.tone_registers();
            self.evaluate((tick_rate, Z), periods, atten);
        }
    }

    fn project(&self, levels: &mut [i16; 4]) {
        self.apply(levels);
    }

    fn clock(&mut self, psg: &mut Psg, elapsed: u64) {
        psg.advance_master_ticks_observing_attenuation(elapsed, |old, new| {
            self.observe_attenuation(old, new);
        });
    }

    fn sampled(&mut self) {
        self.due = true;
    }
}

pub(super) struct Audio {
    pub(super) psg: Psg,
    pub(super) enhanced: Option<Box<EnhancedPsg>>,
    pub(super) fm: Option<Fm>,
    pub(super) mixer: PsgMixer,
    tick_rate: u64,
    pub(super) output: Option<Vec<[i16; 2]>>,
    pre_reset: Option<[i16; 2]>,
}

#[derive(Clone, Copy)]
pub(super) struct AudioScalars {
    psg: PsgState,
    mixer: PsgMixer,
    pre_reset: Option<[i16; 2]>,
}

pod_struct!(AudioScalars { 1 => psg: PsgState, 2 => mixer: PsgMixer, 3 => pre_reset: Option<[i16; 2]> });

impl AudioScalars {
    pub(super) fn validate(
        &self,
        board: SmsBoard,
        reset_at: u64,
        enhanced: bool,
    ) -> Result<(), StateError> {
        Psg::validate(&self.psg, &board.psg_config())?;
        let fm_limit = if board.has_fm() { MAX_LEVEL } else { 0 };
        let psg_min = if enhanced { -2400 } else { 0 };
        let psg_max = if enhanced { 4900 } else { 4000 };
        let elapsed = self.mixer.at().saturating_sub(reset_at);
        let psg_ticks = if matches!(board, SmsBoard::Sc3000Pal) {
            if !self.psg.input_aligned() {
                return Err(StateError::InvalidScalar);
            }
            elapsed / u64::from(PalScClock::CPU_PSG_PERIOD.get()) * Z
        } else {
            elapsed
        };
        if self.psg.reached() != psg_ticks
            || (self.mixer.at() < reset_at) != self.pre_reset.is_some()
            || self.pre_reset.is_some_and(|levels| {
                levels
                    .iter()
                    .any(|v| !(psg_min - fm_limit..=psg_max + fm_limit).contains(v))
            })
            || !self.mixer.valid_with_level_limit(
                board.ticks_per_second(),
                (psg_max + fm_limit).unsigned_abs(),
            )
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    pub(super) fn valid_evaluation(&self, due: bool, board: SmsBoard, reset_at: u64) -> bool {
        let index = self.mixer.index();
        if index == 0 {
            due
        } else {
            !due || self.mixer.at() == top_audio::grid_tick(index - 1, board.ticks_per_second())
                || self.mixer.at() < reset_at
                    && reset_at == self.mixer.next_tick(board.ticks_per_second())
        }
    }

    pub(super) const fn at(&self) -> u64 {
        self.mixer.at()
    }
}

impl Audio {
    pub(super) fn power_on(board: SmsBoard, enhanced: bool) -> Self {
        Self {
            enhanced: enhanced.then(|| Box::new(EnhancedPsg::RESET)),
            psg: board.audio_board().boot_psg(),
            fm: board.has_fm().then(Fm::default),
            mixer: PsgMixer::SILENT,
            tick_rate: board.ticks_per_second(),
            output: None,
            pre_reset: None,
        }
    }

    pub(super) const fn scalars(&self) -> AudioScalars {
        AudioScalars {
            psg: *self.psg.state(),
            mixer: self.mixer,
            pre_reset: self.pre_reset,
        }
    }

    pub(super) fn load_scalars(&mut self, scalars: &AudioScalars) {
        self.psg.load_scalars(&scalars.psg);
        self.mixer = scalars.mixer;
        self.pre_reset = scalars.pre_reset;
        if let Some(output) = &mut self.output {
            output.clear();
        }
    }

    /// Keep the last tick of the old signal until the reset edge, which
    /// may itself be a PCM edge. The divider restarts at the reset tick.
    pub(super) fn reset(&mut self, board: SmsBoard, routes: [u8; 2], fm_on: bool, at: u64) {
        if self.mixer.at() < at && self.pre_reset.is_none() {
            self.pre_reset = Some(levels(
                &self.psg,
                self.enhanced.as_deref(),
                self.fm.as_ref(),
                routes,
                fm_on,
            ));
        }
        if let Some(effects) = &mut self.enhanced {
            **effects = EnhancedPsg::RESET;
            effects.due = at
                == top_audio::grid_tick(self.mixer.index().saturating_sub(1), self.tick_rate)
                || at == self.mixer.next_tick(self.tick_rate);
        }
        self.psg = board.audio_board().boot_psg();
        self.fm = board.has_fm().then(|| Fm::power_on(at));
    }

    pub(super) fn mono_level(&self) -> i32 {
        if let Some(effects) = &self.enhanced {
            let mut psg = self.psg.channel_levels_milli();
            effects.apply(&mut psg);
            psg.into_iter().map(i32::from).sum()
        } else {
            self.psg.output_milli()
        }
    }

    /// Advance through `to` with the supplied headphone routing. Each
    /// span contributes the level held before the ending input clock.
    /// The caller applies coincident port writes after this returns (Q3).
    pub(super) fn advance_through(&mut self, to: u64, routes: [u8; 2], fm_on: bool, reset_at: u64) {
        if to >= reset_at
            && let Some(levels) = self.pre_reset.take()
        {
            self.mixer.hold_until(reset_at, levels);
        }
        let mut feed = SmsAudioFrontEnd {
            psg: &mut self.psg,
            fm: self.fm.as_mut(),
            fm_solo: None,
            mixer: &mut self.mixer,
            effects: self.enhanced.as_deref_mut(),
            hz: self.tick_rate,
        };
        feed.advance_through(to, routes, fm_on, reset_at, |_, frame| {
            if let Some(output) = &mut self.output {
                output.push(frame);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use alloc::{vec, vec::Vec};

    use top_bus::av::{AudioSink, PcmBatch};
    use top_time::Time;

    use super::SmsBoard;
    use crate::sms::{Sms, SmsMachine, System, TICK_RATE, Z, tests::hash};
    use crate::{Play, RunOutcome};
    use top_psg::Variant;

    const SMS: SmsBoard = SmsBoard::Sms2ExportNtsc;
    const GG: SmsBoard = SmsBoard::GameGear3155378Ntsc;

    #[derive(Default)]
    struct Pcm(Vec<(u64, [i16; 2])>);

    impl AudioSink for Pcm {
        fn push(&mut self, batch: PcmBatch<'_>) {
            assert_eq!(batch.rate, 48_000);
            self.0
                .extend((batch.first..).zip(batch.frames.iter().copied()));
        }
    }

    fn boot(board: SmsBoard, program: &[u8]) -> System<Sms> {
        System::sms_direct_boot(board, program.into(), 1.try_into().unwrap()).unwrap()
    }

    fn out(program: &mut Vec<u8>, port: u8, value: u8) {
        program.extend([0x3e, value, 0xd3, port]); // LD A,n; OUT (n),A
    }

    fn run(
        system: &mut System<Sms>,
        recovery: &mut top_state::Slot<SmsMachine>,
        pcm: &mut Pcm,
        cut: u64,
    ) {
        assert!(matches!(
            system.run_with_audio(&mut Play, Time::md(cut), recovery, pcm),
            RunOutcome::Reached(at) if at == Time::md(cut)
        ));
    }

    #[test]
    fn sms_family_live_seed_and_periodic_noise() {
        for board in [SMS, GG] {
            let mut system = boot(board, &[0x76]); // HALT
            let mut recovery = system.slot();
            let mut pcm = Pcm::default();
            let sound = &system.machine.sys.audio;
            let view = sound.psg.view();
            assert_eq!(board.psg_config().variant, Variant::SegaVdp);
            assert_eq!(view.periods, [0; 3]);
            assert_eq!(view.counters, [1; 4]);
            assert_eq!(view.atten, [15; 4]);
            assert_eq!((view.latched, view.noise_ctrl, view.flags), (0, 0, 0));
            assert_eq!((view.gate, sound.psg.ticks_until_input()), (0, Z));
            assert_eq!(view.lfsr.reverse_bits(), 0x8000);
            assert_eq!(system.machine.sys.bus.io.psg_routes(board), [0x0f; 2]);

            run(&mut system, &mut recovery, &mut pcm, 23 * Z);
            assert_eq!(system.machine.sys.audio.psg.view().polarity, [false; 3]);
            run(&mut system, &mut recovery, &mut pcm, 23 * Z + 1);
            assert_eq!(system.machine.sys.audio.psg.view().polarity, [true; 3]);

            // First fixed-rate rising shift at input clock 251, then one
            // every 512 inputs. The bit-14 left-shift output takes two more
            // input clocks to reach the output latch.
            for shift in 0..16 {
                let edge = (251 + 512 * u64::from(shift)) * Z;
                let before = 0x8000u16.rotate_right(shift);
                let after = before.rotate_right(1);
                run(&mut system, &mut recovery, &mut pcm, edge);
                assert_eq!(
                    system.machine.sys.audio.psg.view().lfsr.reverse_bits(),
                    before
                );
                run(&mut system, &mut recovery, &mut pcm, edge + 1);
                assert_eq!(
                    system.machine.sys.audio.psg.view().lfsr.reverse_bits(),
                    after
                );
                run(&mut system, &mut recovery, &mut pcm, edge + 2 * Z);
                assert_eq!(system.machine.sys.audio.psg.noise_output(), before & 2 != 0);
                run(&mut system, &mut recovery, &mut pcm, edge + 2 * Z + 1);
                assert_eq!(system.machine.sys.audio.psg.noise_output(), after & 2 != 0);
            }
            assert!(pcm.0.iter().all(|(_, frame)| *frame == [0; 2]));
        }
    }

    #[test]
    fn sms_white_noise_seed_and_feedback_sequence() {
        let mut program = vec![];
        out(&mut program, 0x7f, 0xe4);
        program.push(0x76);
        let mut system = boot(SMS, &program);
        let mut recovery = system.slot();
        let mut pcm = Pcm::default();
        let mut sequence = vec![];
        let mut last = 0;
        for input in (64..=13_000).step_by(16) {
            run(&mut system, &mut recovery, &mut pcm, input * Z);
            let psg = &system.machine.sys.audio.psg;
            assert_eq!(psg.view().noise_ctrl, 4);
            let register = psg.view().lfsr.reverse_bits();
            if register != last {
                sequence.push(register);
                last = register;
            }
        }
        let expected = [
            0x8000, 0x4000, 0x2000, 0x1000, 0x0800, 0x0400, 0x0200, 0x0100, 0x0080, 0x0040, 0x0020,
            0x0010, 0x0008, 0x8004, 0x4002, 0x2001, 0x9000, 0x4800, 0x2400, 0x1200, 0x0900, 0x0480,
            0x0240, 0x0120,
        ];
        assert_eq!(&sequence[..expected.len()], expected);
    }

    #[test]
    fn gg_routes_each_channel_and_preserves_speaker_mix() {
        const END: u64 = 7224 * Z + 1; // All four solo fixtures are high here.
        for channel in 0..4 {
            let render = |mask| {
                let mut program = vec![];
                out(&mut program, 0x06, mask);
                out(&mut program, 0x7f, 0x90 | (channel << 5));
                program.extend([0xdb, 0x06, 0x32, 0x00, 0xc1, 0x76]); // Read $06 to WRAM.
                let mut system = boot(GG, &program);
                let mut recovery = system.slot();
                let mut pcm = Pcm::default();
                run(&mut system, &mut recovery, &mut pcm, END);
                assert_eq!(system.sms_wram()[0x100], 0xff);
                let speaker = system.sms_psg_mono_level();
                (pcm.0, speaker)
            };
            let (both, speaker) = render(0xff);
            let (left, left_speaker) = render(0x10 << channel);
            let (right, right_speaker) = render(1 << channel);
            let (muted, muted_speaker) = render(0);
            assert_eq!(speaker, 1000);
            assert_eq!([left_speaker, right_speaker, muted_speaker], [speaker; 3]);
            assert!(both.iter().any(|(_, frame)| frame[0] != 0));
            assert_eq!(both.len(), left.len());
            assert_eq!(both.len(), right.len());
            assert_eq!(both.len(), muted.len());
            for (i, (index, [level, other])) in both.into_iter().enumerate() {
                assert_eq!(level, other);
                assert_eq!(left[i], (index, [level, 0]));
                assert_eq!(right[i], (index, [0, level]));
                assert_eq!(muted[i], (index, [0; 2]));
            }
        }
    }

    fn stereo_program(first: u8, second: u8) -> Vec<u8> {
        let mut program = vec![];
        out(&mut program, 0x06, first);
        out(&mut program, 0x7e, 0x90);
        program.extend([0x06, 0, 0x03]); // LD B,0 (7T); INC BC (6T).
        program.extend([0; 9]); // 9 NOPs (36T).
        out(&mut program, 0x06, second); // Effect at (3*18+13+36)T.
        program.push(0x76);
        program
    }

    #[test]
    fn gg_stereo_write_keeps_old_mask_through_coincident_clock() {
        const EDGE: u64 = 103 * Z; // The period-zero tone falls here.
        for (first, second, before, area) in [
            (0x10, 0x01, [164, 0], [720_000, 0]),
            (0x01, 0x10, [0, 164], [0, 720_000]),
        ] {
            let mut system = boot(GG, &stereo_program(first, second));
            let mut recovery = system.slot();
            let mut pcm = Pcm::default();
            run(&mut system, &mut recovery, &mut pcm, EDGE);
            assert_eq!(system.machine.sys.bus.io.gg.stereo, first);
            assert!(system.machine.sys.audio.psg.view().polarity[0]);
            run(&mut system, &mut recovery, &mut pcm, EDGE + 1);
            assert_eq!(system.machine.sys.bus.io.gg.stereo, second);
            assert!(!system.machine.sys.audio.psg.view().polarity[0]);
            let remainder = system.machine.sys.audio.mixer.partial_area();
            run(&mut system, &mut recovery, &mut pcm, 6712);
            // Frame 1 sees 810 high ticks. Frame 2 sees 720 per side.
            assert_eq!(
                (remainder, pcm.0.as_slice()),
                (area, &[(0, [0; 2]), (1, before), (2, [146; 2])][..])
            );
        }
    }

    #[test]
    fn psg_register_write_follows_coincident_input_clock() {
        const EDGE: u64 = 97 * Z; // Register step while tone 0 is high.
        let mut program = vec![];
        out(&mut program, 0x7e, 0x90);
        program.extend([0x06, 0, 0x03]);
        program.extend([0; 12]);
        out(&mut program, 0x7f, 0x9f); // Effect at (2*18+13+48)T.
        program.push(0x76);
        let mut system = boot(GG, &program);
        let mut recovery = system.slot();
        let mut pcm = Pcm::default();
        run(&mut system, &mut recovery, &mut pcm, EDGE + 1);
        let attenuation_at_write = system.machine.sys.audio.psg.view().atten[0];
        let remainder = system.machine.sys.audio.mixer.partial_area();
        run(&mut system, &mut recovery, &mut pcm, 6712);
        assert_eq!(system.machine.sys.audio.psg.view().atten[0], 15);
        // Applying the write before clock 97 would lose two high inputs
        // from frame 2. Clock 98 stages the byte, and clock 99 applies it.
        assert_eq!(
            (attenuation_at_write, remainder, pcm.0.as_slice()),
            (
                0,
                [450_000; 2],
                &[(0, [0; 2]), (1, [292; 2]), (2, [109; 2])][..]
            )
        );
    }

    #[test]
    fn indexed_pcm_replays_across_slot_restore() {
        const EDGE: u64 = 103 * Z;
        const END: u64 = 20_000;
        let program = stereo_program(0x10, 0x01);
        let mut whole = boot(GG, &program);
        let mut recovery = whole.slot();
        let mut expected = Pcm::default();
        run(&mut whole, &mut recovery, &mut expected, END);
        assert_eq!(expected.0.len(), 6);
        assert_eq!(whole.sms_audio_position(), 6);
        let expected_hash = hash(&mut whole);

        for cut in [
            36 * Z + 1, // The volume byte is staged.
            3355,
            3356,
            EDGE - 1,
            EDGE,
            EDGE + 1,
            EDGE + 2,
        ] {
            let mut system = boot(GG, &program);
            let mut recovery = system.slot();
            let mut saved = system.slot();
            let mut actual = Pcm::default();
            run(&mut system, &mut recovery, &mut actual, cut);
            system.save(&mut saved).unwrap();
            let first = actual.0.len();
            assert_eq!(system.sms_audio_position(), u64::try_from(first).unwrap());
            run(&mut system, &mut recovery, &mut actual, END);
            assert_eq!(actual.0, expected.0);
            assert_eq!(hash(&mut system), expected_hash);

            system.load(&mut saved).unwrap();
            actual.0.clear();
            run(&mut system, &mut recovery, &mut actual, END);
            assert_eq!(actual.0, expected.0[first..]);
            assert_eq!(hash(&mut system), expected_hash);
        }
    }

    #[test]
    fn stopped_pcm_keeps_only_the_retained_prefix() {
        const STOP: u64 = 10_000;
        const END: u64 = 20_000;
        let mut reference = boot(GG, &stereo_program(0x10, 0x01));
        let mut recovery = reference.slot();
        let mut expected = Pcm::default();
        run(&mut reference, &mut recovery, &mut expected, END);

        let mut system = boot(GG, &stereo_program(0x10, 0x01));
        let mut recovery = system.slot();
        let mut pcm = Pcm::default();
        system.save(&mut recovery).unwrap();
        let outcome = system.capture_pcm(&mut Vec::new(), &mut pcm, |system| {
            assert!(matches!(
                system.run_until(&mut Play, Time::md(END), &mut recovery),
                RunOutcome::Reached(_)
            ));
            // Exercise the executor's restore-and-replay sequence. SMS does
            // not arm debugger stops in SESSION1.
            top_state::load(&mut system.machine, &mut recovery).unwrap();
            assert!(matches!(
                system.run_until(&mut Play, Time::md(STOP), &mut recovery),
                RunOutcome::Reached(_)
            ));
            RunOutcome::<()>::DeviceStopped {
                cut: Time::md(STOP),
                errors: vec![],
                stops: vec![],
            }
        });
        assert!(matches!(outcome, RunOutcome::DeviceStopped { cut, .. } if cut == Time::md(STOP)));
        let retained = usize::try_from(system.sms_audio_position()).unwrap();
        assert_eq!(pcm.0, expected.0[..retained]);
        run(&mut system, &mut recovery, &mut pcm, END);
        assert_eq!(pcm.0, expected.0);
    }

    const JAPAN: SmsBoard = SmsBoard::SmsJapanNtsc;

    fn fm_program(route: u8) -> Vec<u8> {
        let mut program = Vec::new();
        out(&mut program, 0x3e, 0xaf); // Hide the controller ports.
        out(&mut program, 0xf2, 0xfc | route);
        program.extend([0xdb, 0xf2, 0x32, 0x00, 0xc1]); // Read the FM latch.
        out(&mut program, 0x7f, 0x90);
        for (addr, value) in [(0x30, 0x10), (0x10, 0xcd), (0x20, 0x1b)] {
            out(&mut program, 0xf0, addr);
            out(&mut program, 0xf1, value);
            program.extend([0; 17]); // Respect the 84-clock YM2413 data wait.
        }
        program.extend([0x06, 112, 0x10, 0xfe]); // Wait until C-Sync line 8.
        program.extend([0xdb, 0xf2, 0x32, 0x01, 0xc1]);
        program.push(0x76);
        program
    }

    #[test]
    fn japanese_fm_control_selects_both_sources_and_reads_through_io_disable() {
        let pcm: [_; 4] = core::array::from_fn(|mode| {
            let mode = u8::try_from(mode).unwrap();
            let mut system = boot(JAPAN, &fm_program(mode));
            let mut recovery = system.slot();
            let mut pcm = Pcm::default();
            run(&mut system, &mut recovery, &mut pcm, 500_000);
            assert_eq!(&system.sms_wram()[0x100..0x102], &[mode, 0x20 | mode]);
            pcm.0
        });
        let [psg, fm, mute, both] = pcm;
        assert!(psg.iter().any(|(_, frame)| frame[0] != 0));
        assert!(fm.iter().any(|(_, frame)| frame[0] != 0));
        assert!(mute.iter().all(|(_, frame)| *frame == [0; 2]));
        for ((psg, fm), both) in psg.into_iter().zip(fm).zip(both) {
            assert_eq!((psg.0, fm.0), (both.0, both.0));
            assert_eq!(both.1[0], both.1[1]);
            assert!((psg.1[0] + fm.1[0]).abs_diff(both.1[0]) <= 1);
        }
    }

    #[test]
    fn japanese_fm_pcm_and_state_resume_mid_sample_and_across_reset() {
        const CUT: u64 = 287_645;
        const END: u64 = 500_000;
        let program = fm_program(3);
        let mut system = boot(JAPAN, &program);
        let mut recovery = system.slot();
        let mut pcm = Pcm::default();
        run(&mut system, &mut recovery, &mut pcm, CUT);
        let mut saved = system.slot();
        system.save(&mut saved).unwrap();
        let mut positional = vec![0; system.sms_positional_len()];
        system
            .sms_encode(&mut positional, &mut system.state_scratch())
            .unwrap();
        let mut tools = system.sms_file_tools().unwrap();
        let mut file = vec![0; tools.size_bound()];
        let length = system.sms_save_file(&mut file, &mut tools).unwrap();

        let mut expected = Pcm::default();
        run(&mut system, &mut recovery, &mut expected, END);
        let expected_hash = hash(&mut system);
        for form in 0..3 {
            match form {
                0 => system.load(&mut saved).unwrap(),
                1 => system
                    .sms_decode(&positional, &mut system.state_scratch())
                    .unwrap(),
                _ => {
                    system.sms_load_file(&file[..length], &mut tools).unwrap();
                }
            }
            pcm.0.clear();
            run(&mut system, &mut recovery, &mut pcm, END);
            assert_eq!(pcm.0, expected.0);
            assert_eq!(hash(&mut system), expected_hash);
        }

        // Two accepted resets at a single cut still preserve the old
        // signal up to that edge and restart the divider exactly once.
        system.load(&mut saved).unwrap();
        for _ in 0..2 {
            system
                .submit_input(Time::md(CUT), crate::sms::SmsInput::WarmReset)
                .unwrap();
        }
        run(&mut system, &mut recovery, &mut Pcm::default(), CUT + 1);
        assert!(
            system
                .machine
                .sys
                .audio
                .fm
                .as_ref()
                .unwrap()
                .valid(CUT, CUT)
        );
        assert_eq!(system.machine.sys.bus.io.fm_control, 0);
        let first = CUT + u64::from(top_ym2413::STEPS) * u64::from(top_ym2413::CLOCKS_PER_STEP) * Z;
        assert_eq!(
            system.machine.sys.audio.fm.as_ref().unwrap().next_sample(),
            first
        );
        run(&mut system, &mut recovery, &mut Pcm::default(), first);
        assert_eq!(
            system.machine.sys.audio.fm.as_ref().unwrap().next_sample(),
            first
        );
        run(&mut system, &mut recovery, &mut Pcm::default(), first + 1);
        assert_eq!(
            system.machine.sys.audio.fm.as_ref().unwrap().next_sample(),
            first + (first - CUT)
        );
    }

    #[test]
    fn pal_tone_period_uses_the_master_divided_by_15_and_16() {
        let board = SmsBoard::Sms2ExportPal;
        let mut program = vec![];
        out(&mut program, 0x7f, 0x80);
        out(&mut program, 0x7f, 0x01); // Tone 0 period = 16.
        out(&mut program, 0x7f, 0x90);
        program.push(0x76);

        let mut system = boot(board, &program);
        let mut recovery = system.slot();
        let mut pcm = Pcm::default();
        let mut rises = vec![];
        let mut was_high = None;
        for input in 100..1500 {
            let at = input * Z;
            run(&mut system, &mut recovery, &mut pcm, at + 1);
            let psg = &system.machine.sys.audio.psg;
            assert_eq!(psg.view().periods[0], 16);
            let high = psg.view().polarity[0];
            if high && was_high == Some(false) {
                rises.push(at);
            }
            was_high = Some(high);
        }
        assert!(rises.len() >= 2);
        for pair in rises.windows(2) {
            let period = pair[1] - pair[0];
            assert_eq!(period, 23_040);
            // Frequency = 53,203,424 / (15 × 16 × 16 × 2) Hz.
            assert_eq!(period * 53_203_424, board.ticks_per_second() * 7680);
        }
    }

    #[test]
    fn pal_restore_keeps_bus_irq_pixels_pcm_and_hash_across_the_field_wrap() {
        use top_bus::av::{FrameSink, PixelCode, Span};

        #[derive(Default)]
        struct Pixels(Vec<(u16, u64, PixelCode)>);

        impl FrameSink for Pixels {
            fn span(&mut self, span: Span, codes: &[PixelCode]) {
                self.0.extend(codes.iter().enumerate().map(|(i, &code)| {
                    (
                        span.raster,
                        span.start + i as u64 * u64::from(span.period),
                        code,
                    )
                }));
            }
        }

        // At input 97 write attenuation during a high tone. At input 98
        // the PSG stages the byte on a VDP dot edge.
        let mut program = vec![];
        out(&mut program, 0x7f, 0x90);
        program.extend([0x06, 0, 0x03]);
        program.extend([0; 12]);
        out(&mut program, 0x7f, 0x9f);
        program.extend([0x06, 0]); // LD B,0 (7T).
        out(&mut program, 0x7f, 0x90); // T122: CPU write, VDP dot and PSG input coincide.
        program.push(0x76);

        let board = SmsBoard::Sms2ExportPal;
        let cut = 97 * Z + 1;
        let end = 3_211_380 + u64::from(super::super::LINE_TICKS);
        let compare = |split| {
            let mut system = boot(board, &program);
            let mut recovery = system.slot();
            let mut saved = system.slot();
            let mut output = super::super::SmsOutput::for_board(board);
            let mut exec = crate::Inspect::trace(
                super::super::tests::Trace::default(),
                crate::TableKind::Exact,
            );
            let mut video = Pixels::default();
            let mut pcm = Pcm::default();
            let mut advance = |system: &mut System<Sms>, to, exec: &mut _| {
                assert!(matches!(
                    system.run_with_sms_output(
                        exec, Time::md(to), &mut recovery, &mut output, &mut video, &mut pcm,
                    ),
                    RunOutcome::Reached(at) if at == Time::md(to)
                ));
            };
            let mut trace_mark = 0;
            if split {
                advance(&mut system, cut, &mut exec);
                trace_mark = exec.obs.0.len();
                let audio = &system.machine.sys.audio;
                assert_eq!(audio.psg.view().atten[0], 0);
                assert_ne!(audio.mixer.partial_area(), [0; 2]);
                system.save(&mut saved).unwrap();
            }
            advance(&mut system, end, &mut exec);
            let result = (exec.obs.0, video.0, pcm.0, hash(&mut system));
            (system, saved, result, trace_mark)
        };

        let (_, _, expected, _) = compare(false);
        let (mut restored, mut saved, split, trace_mark) = compare(true);
        assert_eq!(split, expected);
        assert!(expected.0.iter().any(|entry| matches!(entry,
            super::super::tests::Entry::Apply(crate::sms::bus::VDP_IRQ_RESOURCE, apply)
            if apply.written == 1
        )));
        assert!(expected.0.iter().any(|entry| matches!(entry,
            super::super::tests::Entry::Event(top_bus::Event::Cycle {
                kind: top_bus::CycleKind::IoWrite, effect, ..
            }) if *effect == 122 * Z
        )));
        assert_eq!(expected.1.last().unwrap().0, 0);
        restored.load(&mut saved).unwrap();
        let mut exec = crate::Inspect::trace(
            super::super::tests::Trace::default(),
            crate::TableKind::Exact,
        );
        let mut video = Pixels::default();
        let mut pcm = Pcm::default();
        let first = usize::try_from(restored.sms_audio_position()).unwrap();
        let mut recovery = restored.slot();
        assert!(matches!(
            restored.run_with_sms_output(
                &mut exec, Time::md(end), &mut recovery, &mut super::super::SmsOutput::for_board(board),
                &mut video, &mut pcm,
            ),
            RunOutcome::Reached(at) if at == Time::md(end)
        ));
        assert_eq!(exec.obs.0, expected.0[trace_mark..]);
        assert_eq!(
            video.0,
            expected.1[expected.1.partition_point(|pixel| pixel.1 < cut)..]
        );
        assert_eq!(pcm.0, expected.2[first..]);
        assert_eq!(hash(&mut restored), expected.3);
    }

    fn configured(board: SmsBoard, program: &[u8], enabled: bool) -> System<Sms> {
        System::sms_boot_configured(
            board,
            program.into(),
            None,
            None,
            None,
            enabled,
            core::num::NonZeroU64::MIN,
        )
        .unwrap()
    }

    #[test]
    fn disabled_enhancement_keeps_sms_and_gg_pcm_and_state() {
        for (board, expected) in [
            (SMS, [[164, 164], [292, 292]]),
            (GG, [[164, 0], [146, 146]]),
        ] {
            let program = stereo_program(0x10, 0x01);
            let mut default = boot(board, &program);
            let mut explicit = configured(board, &program, false);
            let mut pcm = Pcm::default();
            let mut actual = Pcm::default();
            let mut recovery = default.slot();
            let mut explicit_recovery = explicit.slot();
            run(&mut default, &mut recovery, &mut pcm, 6712);
            run(&mut explicit, &mut explicit_recovery, &mut actual, 6712);
            assert!(explicit.machine.sys.audio.enhanced.is_none());
            assert_eq!(default.sms_positional_len(), explicit.sms_positional_len());
            assert_eq!(actual.0, [(0, [0; 2]), (1, expected[0]), (2, expected[1])]);
            assert_eq!(actual.0, pcm.0);
            assert_eq!(hash(&mut explicit), hash(&mut default));
        }
    }

    #[test]
    fn enhanced_state_resumes_at_opening_and_mid_attack_and_echo() {
        let mut program = vec![];
        out(&mut program, 0x06, 0x12);
        out(&mut program, 0x7f, 0xa0);
        out(&mut program, 0x7f, 0x10); // Tone 1 period 256.
        out(&mut program, 0x7f, 0xb6);
        out(&mut program, 0x7f, 0x00); // Continuation loudens tone 1.
        // LD BC,1200; DEC BC; LD A,B; OR C; JR NZ,loop
        program.extend([0x01, 0xb0, 0x04, 0x0b, 0x78, 0xb1, 0x20, 0xfb]);
        out(&mut program, 0x7f, 0xbf);
        program.push(0x76);

        let grid = |index| top_audio::grid_tick(index, TICK_RATE);
        let mut system = configured(GG, &program, true);
        let mut recovery = system.slot();
        let mut file_tools = system.sms_file_tools().unwrap();
        let mut scratch = system.state_scratch();
        let mut baseline = configured(GG, &program, false);
        assert_eq!(
            system.sms_positional_len(),
            baseline.sms_positional_len() + 8935
        );
        let mut baseline_tools = baseline.sms_file_tools().unwrap();

        for (cut, end, frame, side) in [
            (grid(100) + 1, grid(104) + 1, 101, 1),
            (grid(200) + 1500, grid(204) + 1, 201, 1),
            (grid(4700) + 1500, grid(4704) + 1, 4701, 0),
        ] {
            run(&mut system, &mut recovery, &mut Pcm::default(), cut);
            let mut slot = system.slot();
            let mut file = vec![0; file_tools.size_bound()];
            let mut bytes = vec![0; system.sms_positional_len()];
            system.save(&mut slot).unwrap();
            let len = system.sms_save_file(&mut file, &mut file_tools).unwrap();
            system.sms_encode(&mut bytes, &mut scratch).unwrap();

            let original_off = hash(&mut baseline);
            assert!(matches!(
                baseline.sms_load_file(&file[..len], &mut baseline_tools),
                Err(top_state::file::Error::Identity("Enhanced PSG"))
            ));
            assert_eq!(
                baseline.sms_decode(&bytes, &mut baseline.state_scratch()),
                Err(top_state::StateError::IncompatibleOption("Enhanced PSG"))
            );
            assert_eq!(hash(&mut baseline), original_off);
            let mut expected = Pcm::default();
            run(&mut system, &mut recovery, &mut expected, end);
            assert!(
                expected
                    .0
                    .iter()
                    .any(|(i, pcm)| *i >= frame && pcm[side] != 0)
            );
            assert!(expected.0.iter().all(|(_, pcm)| pcm[1 - side] == 0));
            let expected_hash = hash(&mut system);

            for form in 0..3 {
                match form {
                    0 => system.load(&mut slot).unwrap(),
                    1 => system.sms_decode(&bytes, &mut scratch).unwrap(),
                    _ => {
                        system.sms_load_file(&file[..len], &mut file_tools).unwrap();
                    }
                }
                let mut actual = Pcm::default();
                run(&mut system, &mut recovery, &mut actual, cut + 11);
                run(&mut system, &mut recovery, &mut actual, end - 124);
                run(&mut system, &mut recovery, &mut actual, end);
                assert_eq!(actual.0, expected.0);
                assert_eq!(hash(&mut system), expected_hash);
            }
        }
    }

    #[test]
    fn enhancement_preserves_fm_only_and_tone2_clocked_noise() {
        let render = |board, program: &[u8], enabled| {
            let mut system = configured(board, program, enabled);
            let mut recovery = system.slot();
            let mut pcm = Pcm::default();
            run(&mut system, &mut recovery, &mut pcm, 500_000);
            pcm.0
        };
        let mut noise = vec![];
        for value in [0xc5, 0x00, 0xe7, 0xf0] {
            out(&mut noise, 0x7f, value);
        }
        noise.push(0x76);
        for (board, program) in [(JAPAN, fm_program(1)), (SMS, noise)] {
            let baseline = render(board, &program, false);
            assert!(baseline.iter().any(|(_, frame)| *frame != [0; 2]));
            assert_eq!(render(board, &program, true), baseline);
        }
    }

    #[test]
    fn sms2_delivers_mono_to_both_pcm_sides() {
        let mut system = boot(SMS, &stereo_program(0x10, 0x01));
        let mut recovery = system.slot();
        let mut pcm = Pcm::default();
        run(&mut system, &mut recovery, &mut pcm, 6712);
        assert_eq!(top_audio::grid_tick(2, TICK_RATE), 6711);
        assert_eq!(pcm.0, [(0, [0; 2]), (1, [164; 2]), (2, [292; 2])]);
    }
}
