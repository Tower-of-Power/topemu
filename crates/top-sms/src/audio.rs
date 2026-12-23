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

use super::{
    board::{SmsBoard, Z},
    enhanced_psg::EnhancedPsg,
};

impl SmsBoard {
    #[must_use]
    pub const fn psg_config(self) -> PsgConfig {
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

pub struct Audio {
    pub psg: Psg,
    pub enhanced: Option<Box<EnhancedPsg>>,
    pub fm: Option<Fm>,
    pub mixer: PsgMixer,
    tick_rate: u64,
    pub output: Option<Vec<[i16; 2]>>,
    pre_reset: Option<[i16; 2]>,
}

#[derive(Clone, Copy)]
pub struct AudioScalars {
    psg: PsgState,
    mixer: PsgMixer,
    pre_reset: Option<[i16; 2]>,
}

pod_struct!(AudioScalars { 1 => psg: PsgState, 2 => mixer: PsgMixer, 3 => pre_reset: Option<[i16; 2]> });

impl AudioScalars {
    /// # Errors
    /// Rejects a chip state or mixer history inconsistent with the board and reset tick.
    pub fn validate(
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
            // The held level must end by the next PCM edge, so a pending
            // reset cannot lie beyond it.
            || self.pre_reset.is_some()
                && reset_at > self.mixer.next_tick(board.ticks_per_second())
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

    #[must_use]
    pub fn valid_evaluation(&self, due: bool, board: SmsBoard, reset_at: u64) -> bool {
        let index = self.mixer.index();
        if index == 0 {
            due
        } else {
            !due || self.mixer.at() == top_audio::grid_tick(index - 1, board.ticks_per_second())
                || self.mixer.at() < reset_at
                    && reset_at == self.mixer.next_tick(board.ticks_per_second())
        }
    }

    #[must_use]
    pub const fn at(&self) -> u64 {
        self.mixer.at()
    }

    /// The next PCM frame to emit.
    #[must_use]
    pub const fn index(&self) -> u64 {
        self.mixer.index()
    }
}

impl Audio {
    #[must_use]
    pub fn power_on(board: SmsBoard, enhanced: bool) -> Self {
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

    #[must_use]
    pub const fn scalars(&self) -> AudioScalars {
        AudioScalars {
            psg: *self.psg.state(),
            mixer: self.mixer,
            pre_reset: self.pre_reset,
        }
    }

    pub fn load_scalars(&mut self, scalars: &AudioScalars) {
        self.psg.load_scalars(&scalars.psg);
        self.mixer = scalars.mixer;
        self.pre_reset = scalars.pre_reset;
        if let Some(output) = &mut self.output {
            output.clear();
        }
    }

    /// Keep the last tick of the old signal until the reset edge, which
    /// may itself be a PCM edge. The divider restarts at the reset tick.
    pub fn reset(&mut self, board: SmsBoard, routes: [u8; 2], fm_on: bool, at: u64) {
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

    #[must_use]
    pub fn mono_level(&self) -> i32 {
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
    pub fn advance_through(&mut self, to: u64, routes: [u8; 2], fm_on: bool, reset_at: u64) {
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
