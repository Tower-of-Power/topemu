// SPDX-License-Identifier: MPL-2.0
//! Mega Drive light guns — Menacer and Justifier (Konami) optical TH-pulse controllers.
//!
//! # Used in
//!
//! Mega Drive / Genesis, normally sensing on port 2 with its TH contribution to /HL enabled.
//!
//! # Overview
//!
//! In sensing mode the gun supplies a normally high TH line with an active-low detection pulse; the VDP
//! consumes the falling /HL edge (see the VDP header). Button data is independent of the beam path.
//!
//! # Register / port map
//!
//!
//!```text
//! Device | Console outputs in normal mode | Gun outputs / readback | Idle, reset and selection
//! Menacer | TR low asserts reset command, TL selects long (1) or short (0) | D3 Start, D2 C, D1 A/trigger, D0 B, active high. TH low for position detection, high otherwise | Short command resets detection count, long command requests button sensing. The IR receiver counts detected raster pulses and signals the selected position on the eighth. Reported reset pulse classes are 2–3 µs and 10 µs
//! Justifier | TR 0 selects primary blue gun, TR 1 selects secondary pink gun. TL 0 enables acquisition, TL 1 resets/disables acquisition. Both are levels | D3/D2 zero, D1 Start, D0 trigger (both active low), TH high idle, low for position. TR/TL read high when inputs in GX | Secondary gun plugs into the primary. The result is the driven TL and TR levels after the write, including a TR change on the arming write. See Justifier select and acquisition
//! Justifier identification | TH driven high then low, TL/TR inputs | D5/D4 high, D3/D2 zero. D1/D0 both zero at TH high and ordinary button readback at TH low in GX | Settled ID `1` with released buttons
//!```
//!
//!```text
//! Driven TL (bit 4) | Driven TR (bit 5) | Acquisition | Optical source
//! 0 | 0 | armed | blue (primary)
//! 0 | 1 | armed | pink (secondary)
//! 1 | 0 | disabled (reset) | none
//! 1 | 1 | disabled (reset) | none
//!```
//!
//!```text
//! # | Claim | Citation | Confidence
//! J1 | While TR and TL are outputs, TR low selects blue and TR high selects pink; TL low enables acquisition and TL high disables it. The result is those levels. Eke has no Konami schematic and did not test the notes on hardware. | \[1\] Justifier DATA register, Button Acquisition and Gun Position, pp. 8–10; \[1\] introduction | `single-source`
//! J2 | A memoryless TL gate plus a TR multiplexer accepts both Lethal Enforcers titles on a stock Mega Drive. That circuit is an adaptor, not a trace of a Konami PCB. Ben Ryves built it from \[1\], so J2 is the same lineage as J1, not a second independent implementation. | \[6\] 18 April 2020 and 29 April 2020 | `single-source`
//! J3 | The retail sequences V1–V4 below end armed on the gun named by the final TR. Constrained by shipped-software behaviour. LE1 `7ac1a9deb0d95cc2cffb0f7a47ddd831d4c3cc8f7013969a27665271bd2e9e0d` writes `$10 → $00` and `$30 → $20`. LE2 `aab816a2f433713eb4fc5377ae265341bd2c72bef9bc7fc41026425944a70ad3` writes `$10 → $30 → $00` (blue) and `$10 → $30 → $20` (pink). | LE1: light-gun-trackpad-investigation.md and \[1\] pp. 9–10. LE2: retail image writes | `single-source`
//! J4 | The Konami consumer manual specifies the jacks, the pink-gun chain, trigger and Start. Those pages do not define TL or TR. The Sega sections this spec already cites for the I/O chip (\[5\], \[9\], \[10\]) have no Justifier command section. | \[7\] pp. 3–9 (`official` for those pages); \[5\], \[9\], \[10\] | `official` for the Konami pages read; the Sega note is the scope of this spec's citations
//!```
//!
//!```text
//! Id | Writes, in order | End state | Pulse
//! V1 | `$10`, `$00` | armed, blue | blue
//! V2 | `$30`, `$20` | armed, pink | pink
//! V3 | `$10`, `$30`, `$00` | armed, blue | blue
//! V4 | `$10`, `$30`, `$20` | armed, pink | pink
//! V5 | `$10`, `$30` | disabled, pink | none
//! V6 | V5, then `$00` | armed, blue | blue
//! V7 | V1, then `$20` | armed, pink | pink
//! V8 | V1, then `$10` | disabled, blue | none
//! V9 | V2, then Control `$80` (bit 7 remains set; TR and TL released) | disabled | none
//! V10 | Control `$40`, then Data with TH high, then TH low | disabled; settled ID stays `1` with buttons released | none
//! V11 | Control `$B0` and Data `$00` only, with no earlier TL-high on this attachment | armed, blue | blue
//! V12 | Data latch `$00` while TR and TL are inputs, then Control `$B0` with no new Data write | armed, blue | blue
//!```
//!
//! # Behaviour and quirks
//!
//! 1. **Menacer and Justifier devices.**
//!
//! The gun is a controller peripheral. In sensing mode it supplies a normally high TH line with an active-low detection pulse. Software normally uses Port 2 and enables its TH contribution to `/HL`, then selects VDP IE2 and, when desired, M3. The button data path is independent of the trigger-to-beam path. Determine the VDP's observed edge in the VDP spec, and let that device produce the ordinary HV and interrupt effects. \[1\] pp. 1–3, 8–10 (`single-source`), \[3\] 167–185, 442–450 (`single-source`, die-derived). The timing of optical detection, TH drive, I/O propagation, and the VDP sample are distinct quantities.
//!
//!
//!```text
//! Device | Console outputs in normal mode | Gun outputs / readback | Idle, reset and selection
//! Menacer | TR low asserts reset command, TL selects long (1) or short (0) | D3 Start, D2 C, D1 A/trigger, D0 B, active high. TH low for position detection, high otherwise | Short command resets detection count, long command requests button sensing. The IR receiver counts detected raster pulses and signals the selected position on the eighth. Reported reset pulse classes are 2–3 µs and 10 µs
//! Justifier | TR 0 selects primary blue gun, TR 1 selects secondary pink gun. TL 0 enables acquisition, TL 1 resets/disables acquisition. Both are levels | D3/D2 zero, D1 Start, D0 trigger (both active low), TH high idle, low for position. TR/TL read high when inputs in GX | Secondary gun plugs into the primary. The result is the driven TL and TR levels after the write, including a TR change on the arming write. See Justifier select and acquisition
//! Justifier identification | TH driven high then low, TL/TR inputs | D5/D4 high, D3/D2 zero. D1/D0 both zero at TH high and ordinary button readback at TH low in GX | Settled ID `1` with released buttons
//!```
//!
//! Menacer command/button interpretation and timing are \[1\] pp. 3–5 (`single-source`, inferred from patent and game transactions), \[2\] Figs. 1–5 and corresponding description (`official` for the described design, exact retail implementation open). GX returns buttons directly and reports unused TL/TR as zero when inputs (\[4\] 93–99, 227–234, `single-source`). Justifier pin meanings and the level contract are Justifier select and acquisition. \[1\] pp. 8–10 (`single-source`); \[4\] 241–264 is model readback only (`single-source`). GX initializes the selected primary gun and uses TH as an output for the identification reply. Its selection handling ignores the acquisition control in its raster path; this spec does not. The physical width of both types of gun pulses, Menacer reset analog tolerances and Justifier simultaneous trigger/ID behavior remain [U-0014].
//!
//!
//! 2. **Justifier select and acquisition (level contract, claims, test vectors).**
//!
//! Normal sensing leaves TH an input. The console commands the gun by driving TR (Data bit 5) and TL (Data bit 4). Control bit 7 only joins this port's TH pin to `/HL`. It does not arm or disarm. A TH write, including the identification probe, does not reset, select, arm or disarm.
//!
//! Acquisition is not a remembered phase. After every Data or Control write effect, replace it from the levels that write actually drives. There is no edge detector and no ordering inside one write. A TR change must not clear a reset or an enable before TL is applied.
//!
//!
//!```text
//!```
//!
//!```text
//! Driven TL (bit 4) | Driven TR (bit 5) | Acquisition | Optical source
//! 0 | 0 | armed | blue (primary)
//! 0 | 1 | armed | pink (secondary)
//! 1 | 0 | disabled (reset) | none
//! 1 | 1 | disabled (reset) | none
//!```
//!
//! - **TL high** disables acquisition at once. That is reset. Schedule no optical pulse while disabled. The selected gun still follows TR, so the next TL-low write arms whatever TR is after that later write.
//! - **TL low** arms the gun TR selects after the same write. A TR change on that write does not cancel the arm.
//! - **TR change while TL stays high** leaves acquisition disabled and updates the selection. Lethal Enforcers II does this on the middle write of its blue sequence.
//! - **TR change while TL stays low** leaves acquisition armed and moves the optical source to the newly selected gun. No new TL edge is required.
//! - **TL high again**, with or without a TR change on that write, disables acquisition.
//! - **TR or TL not driven** (its Control bit clear) means the console is not presenting a command. Acquisition disables. Do not sample the released pin as a select or an enable. Driving the pins again does not restore the previous result; re-evaluate the levels then driven. A Control write that starts driving a Data latch of `$00` therefore arms blue, and one that releases TR or TL disarms.
//! - **TH** stays the optical output in this mode: idle high, active low for the position pulse. Width, transport delay, Menacer lead and the VDP latch are unchanged. This section sets none of them. An off-screen pointer still has no raster target. Button readback stays on the path already stated for this device and is not gated here. The observed retail polls read buttons while TL is low.
//!
//! The pink gun attaches through the blue gun (\[7\] pp. 3, 5, `official` for that wiring). Selecting pink with no second pointer yields no optical target. Two guns of the same colour are outside this model.
//!
//! ```text
//! if TR is not driven or TL is not driven:
//!     armed = false
//! else:
//!     pink = (TR is high)
//!     armed = (TL is low)
//! ```
//!
//! The optical pulse uses the existing beam rule only when `armed` is true, and only for the gun `pink` names. Console reset does not add a second acquisition phase: if the port drivers survive, the levels still apply; if they drop, acquisition is disabled. Which latches a reset keeps is [U-0170].
//!
//! A claim constrained only by what shipped software writes, with no Konami PCB capture, is `single-source` and is marked that way in the claim text. What those writes do not measure stays `unknown` in [U-0014].
//!
//!
//!```text
//!```
//!
//!```text
//! # | Claim | Citation | Confidence
//! J1 | While TR and TL are outputs, TR low selects blue and TR high selects pink; TL low enables acquisition and TL high disables it. The result is those levels. Eke has no Konami schematic and did not test the notes on hardware. | \[1\] Justifier DATA register, Button Acquisition and Gun Position, pp. 8–10; \[1\] introduction | `single-source`
//! J2 | A memoryless TL gate plus a TR multiplexer accepts both Lethal Enforcers titles on a stock Mega Drive. That circuit is an adaptor, not a trace of a Konami PCB. Ben Ryves built it from \[1\], so J2 is the same lineage as J1, not a second independent implementation. | \[6\] 18 April 2020 and 29 April 2020 | `single-source`
//! J3 | The retail sequences V1–V4 below end armed on the gun named by the final TR. Constrained by shipped-software behaviour. LE1 `7ac1a9deb0d95cc2cffb0f7a47ddd831d4c3cc8f7013969a27665271bd2e9e0d` writes `$10 → $00` and `$30 → $20`. LE2 `aab816a2f433713eb4fc5377ae265341bd2c72bef9bc7fc41026425944a70ad3` writes `$10 → $30 → $00` (blue) and `$10 → $30 → $20` (pink). | LE1: light-gun-trackpad-investigation.md and \[1\] pp. 9–10. LE2: retail image writes | `single-source`
//! J4 | The Konami consumer manual specifies the jacks, the pink-gun chain, trigger and Start. Those pages do not define TL or TR. The Sega sections this spec already cites for the I/O chip (\[5\], \[9\], \[10\]) have no Justifier command section. | \[7\] pp. 3–9 (`official` for those pages); \[5\], \[9\], \[10\] | `official` for the Konami pages read; the Sega note is the scope of this spec's citations
//!```
//!
//! This is not a hack. HACKS.md is for behaviour the spec cannot justify, gated by a `HackId`, visible at runtime, and paired with a `tech-debt:hack` issue. The level table is the peripheral contract. It is not keyed by a content hash. Do not register a `HACK-` entry for it. If a later PCB trace contradicts the table, replace the table. Do not hide the difference in a title patch.
//!
//! An implementation that remembers a reset phase, keeps that phase across a TR change, and disarms when TR changes while already armed, also ends V1–V4 armed. That machine is not this contract. It was a sufficient experiment for the LE2 blue symptom; sufficiency is not the spec. V7 stays armed on the newly selected gun. V11 arms on a TL-low write with no preceding TL-high.
//!
//! **Test vectors**
//!
//! Assume a Justifier is attached, Control is `$B0` (bit 7 set, TR and TL outputs, TH and D3–D0 inputs), and both guns have on-screen targets, unless the row says otherwise. Start disabled. "Pulse" is which gun may emit one optical TH pulse on the next eligible raster. The other gun must not. These vectors do not change pulse width or transport.
//!
//!
//!```text
//!```
//!
//!```text
//! Id | Writes, in order | End state | Pulse
//! V1 | `$10`, `$00` | armed, blue | blue
//! V2 | `$30`, `$20` | armed, pink | pink
//! V3 | `$10`, `$30`, `$00` | armed, blue | blue
//! V4 | `$10`, `$30`, `$20` | armed, pink | pink
//! V5 | `$10`, `$30` | disabled, pink | none
//! V6 | V5, then `$00` | armed, blue | blue
//! V7 | V1, then `$20` | armed, pink | pink
//! V8 | V1, then `$10` | disabled, blue | none
//! V9 | V2, then Control `$80` (bit 7 remains set; TR and TL released) | disabled | none
//! V10 | Control `$40`, then Data with TH high, then TH low | disabled; settled ID stays `1` with buttons released | none
//! V11 | Control `$B0` and Data `$00` only, with no earlier TL-high on this attachment | armed, blue | blue
//! V12 | Data latch `$00` while TR and TL are inputs, then Control `$B0` with no new Data write | armed, blue | blue
//!```
//!
//! V1 and V2 are the two-write form in \[1\] and the LE1 image. V3 and V4 are the LE2 image. V7 and V11 are not in those acquisition routines. They follow J1. Tag tests that exist only to pin V7 or V11 as `single-source`.
//!
//!
//! # Known unknowns
//!
//! - [U-0014] — Konami PCB capture of V7/V11, whether TL high also suppresses buttons, and every optical timing quantity (pulse widths, transport delay, Menacer lead, VDP latch point).
//! - [U-0173] — whether an HL falling edge with IE2 clear leaves a pending level-2 interrupt.
//! - [U-0170] — which port latches a console reset keeps, hence whether Justifier acquisition survives reset.
//!
//! # References
//!
//! 1. Eke-Eke, [Sega Genesis Lightguns](https://gendev.spritesmind.net/mirrors/eke/gen_lightgun.pdf), July 2008, printed by PDF page order starting at 1. Sega, [US5351969A](https://patents.google.com/patent/US5351969A/en), patent and drawings.
//!
//! 2. Eke-Eke, [Sega Genesis Lightguns](https://gendev.spritesmind.net/mirrors/eke/gen_lightgun.pdf), July 2008, printed by PDF page order starting at 1. Sega, [US5351969A](https://patents.google.com/patent/US5351969A/en), patent and drawings.
//!
//! 3. `Nuked-MD@594ca2a494104df559a907db7c8f5602a93b2078:iochip.c` and `vdp.c`, respectively, [FC1004 I/O die-derived model](https://github.com/nukeykt/Nuked-MD/blob/594ca2a494104df559a907db7c8f5602a93b2078/iochip.c) and [YM7101 VDP model](https://github.com/nukeykt/Nuked-MD/blob/594ca2a494104df559a907db7c8f5602a93b2078/vdp.c). Also examined [YM6046 deroute](https://github.com/emu-russia/SEGAChips/blob/1b378b45c8f0a88501ba593cc480dc5159149a8d/IOChip/IO.v), lines 1436–1450, 1513–1534, 1590–1591, 1627–1629 for the /HL combiner. Several nets remain incomplete there.
//!
//! 4. `Genesis-Plus-GX@2499cd3e3d1d8b7d0130d8b2825adb4cc608b2c0:core/io_ctrl.c`, and `core/input_hw/{gamepad,mouse,teamplayer,lightgun,activator}.c`, respectively.
//!
//! 5. Sega, [Genesis Technical Overview 1.00](https://www.backoldgaming.com/data/medias/files/documents/Genesis_Technical_Overview.pdf), printed pp. 17 (external-interrupt timing diagram), 35, 72–75. Also archived project notes reference text `segaretro-mega-drive-official/genesistechnicaloverview.txt`.
//!
//! 6. Ben Ryves, [Light Phaser to Justifier adaptor](https://www.benryves.com/journal/3763159) (18 April 2020: TR selects, TL globally enables) and [completed adaptor](https://www.benryves.com/journal/3763162) (29 April 2020: both Lethal Enforcers titles on a stock Mega Drive). Adaptor evidence, not a Konami PCB trace.
//!
//! 7. Konami, *Lethal Enforcers II: Gun Fighters* Sega CD instruction manual (US). Printed pp. 3 and 5: pad in control jack 1, blue Justifier in jack 2, pink gun chained from the blue gun. Pp. 6–9 are play and gun-adjust instructions. No TL/TR encoding.
//!
//! 8. `Nuked-MD@594ca2a494104df559a907db7c8f5602a93b2078:iochip.c` and `vdp.c`, respectively, [FC1004 I/O die-derived model](https://github.com/nukeykt/Nuked-MD/blob/594ca2a494104df559a907db7c8f5602a93b2078/iochip.c) and [YM7101 VDP model](https://github.com/nukeykt/Nuked-MD/blob/594ca2a494104df559a907db7c8f5602a93b2078/vdp.c). Also examined [YM6046 deroute](https://github.com/emu-russia/SEGAChips/blob/1b378b45c8f0a88501ba593cc480dc5159149a8d/IOChip/IO.v), lines 1436–1450, 1513–1534, 1590–1591, 1627–1629 for the /HL combiner. Several nets remain incomplete there.
//!
//! 9. Sega, [Genesis Software Manual](https://nemesis.hacking-cult.org/MegaDrive/Documentation/GenesisSoftwareManual.pdf), Technical Bulletin #27 (January 24, 1994), §§1–3 and appended MD manual corrections.
//!
//! 10. Sega, [SMPC User's Manual ST-169-R1-072694](https://antime.kapsi.fi/sega/files/ST-169-R1-072694.pdf), chapter 3, especially pp. 78–79, 83–84, 89–100. Direct SH-2 mode observes peripheral wire levels.
//!
//! [U-0014]: archived source
//! [U-0170]: archived source
//! [U-0173]: archived source
use top_state::{pod_enum, pod_struct};

use crate::{GunInput, GunTiming, NEVER, TH, TL, TR, deadline, nibble::Pins};

#[derive(Clone, Copy)]
struct Pointer {
    x: u16,
    y: u16,
    offscreen: bool,
    buttons: u8,
}

pod_struct!(Pointer { 1 => x: u16, 2 => y: u16, 3 => offscreen: bool, 4 => buttons: u8 });

#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
enum Acquisition {
    Disabled = 0,
    Reset = 1,
    Armed = 2,
}

pod_enum!(Acquisition: u8 { Disabled = 0, Reset = 1, Armed = 2 });

#[derive(Clone, Copy)]
struct MenacerCommand {
    tr: bool,
    long: bool,
    reset_at: u64,
    button_mode: bool,
    count: u8,
}

pod_struct!(MenacerCommand {
    1 => tr: bool, 2 => long: bool, 3 => reset_at: u64, 4 => button_mode: bool,
    5 => count: u8 => 0..9,
});

#[derive(Clone, Copy)]
pub(crate) struct Guns {
    pointers: [Pointer; 2],
    selected: bool,
    acquisition: Acquisition,
    menacer: MenacerCommand,
    pulse_start: u64,
    pulse_end: u64,
    low: bool,
}

pod_struct!(Guns {
    1 => pointers: [Pointer; 2], 2 => selected: bool, 3 => acquisition: Acquisition,
    4 => menacer: MenacerCommand, 5 => pulse_start: u64,
    6 => pulse_end: u64, 7 => low: bool,
});

impl Guns {
    pub(crate) const fn power() -> Self {
        Self {
            pointers: [Pointer {
                x: 0,
                y: 0,
                offscreen: true,
                buttons: 0,
            }; 2],
            selected: false,
            acquisition: Acquisition::Disabled,
            menacer: MenacerCommand {
                tr: true,
                long: false,
                reset_at: 0,
                button_mode: false,
                count: 0,
            },
            pulse_start: NEVER,
            pulse_end: NEVER,
            low: false,
        }
    }

    pub(crate) fn input(&mut self, secondary: bool, input: GunInput) {
        self.pointers[usize::from(secondary)] = Pointer {
            x: input.x,
            y: input.y,
            offscreen: input.offscreen,
            buttons: input.buttons,
        };
    }

    pub(crate) fn menacer_command(&mut self, console: Pins, at: u64, timing: GunTiming) {
        let tr = console.level(TR);
        if self.menacer.tr && !tr {
            self.menacer.reset_at = at;
            self.menacer.long = console.level(TL);
        }
        if !self.menacer.tr && tr {
            let elapsed = at.saturating_sub(self.menacer.reset_at);
            if self.menacer.long && elapsed >= u64::from(timing.long_reset) {
                self.menacer.button_mode = true;
            } else if !self.menacer.long && elapsed >= u64::from(timing.short_reset) {
                self.menacer.button_mode = false;
                self.menacer.count = 0;
            }
        }
        self.menacer.tr = tr;
    }

    pub(crate) fn justifier_command(&mut self, console: Pins) {
        if console.mask & (TR | TL) != TR | TL {
            self.acquisition = Acquisition::Disabled;
            return;
        }
        // crates/top-io/src/lib.rs J1 (single-source): selection and enable are post-write
        // levels, including when TR changes on the write that drops TL.
        self.selected = console.level(TR);
        self.acquisition = if console.level(TL) {
            Acquisition::Reset
        } else {
            Acquisition::Armed
        };
    }

    pub(crate) fn target(&self, menacer: bool, y: u16, timing: GunTiming) -> Option<u16> {
        let pointer = self.pointers[usize::from(!menacer && self.selected)];
        let lo = if menacer {
            pointer.y.saturating_sub(timing.menacer_lead)
        } else {
            pointer.y
        };
        let receptive = if menacer {
            !self.menacer.button_mode && self.menacer.tr && self.menacer.count < 8
        } else {
            self.acquisition == Acquisition::Armed
        };
        (receptive && !pointer.offscreen && (lo..=pointer.y).contains(&y)).then_some(pointer.x)
    }

    pub(crate) fn detect(&mut self, menacer: bool, at: u64, timing: GunTiming) {
        if menacer {
            self.menacer.count += 1;
            if self.menacer.count != 8 {
                return;
            }
        }
        if timing.width != 0 && self.pulse_end == NEVER {
            let start = deadline(at, timing.transport);
            let end = deadline(start, timing.width);
            if end != NEVER {
                self.pulse_start = start;
                self.pulse_end = end;
            }
        }
    }

    pub(crate) fn next(self) -> u64 {
        self.pulse_start.min(self.pulse_end)
    }

    pub(crate) fn tick(&mut self, at: u64) {
        if self.pulse_start == at {
            self.low = true;
            self.pulse_start = NEVER;
        }
        if self.pulse_end == at {
            self.low = false;
            self.pulse_end = NEVER;
        }
    }

    pub(crate) fn menacer_pins(self) -> Pins {
        let th = if self.low { 0 } else { TH };
        Pins::new(0x7f, th | self.pointers[0].buttons & 15)
    }

    pub(crate) fn justifier_pins(self, console: Pins) -> Pins {
        let th = if self.low { 0 } else { TH };
        let keys = if console.mask & (TH | TL | TR) == TH && console.level(TH) {
            0
        } else {
            !self.pointers[usize::from(self.selected)].buttons & 3
        };
        Pins::new(0x7f, th | TR | TL | keys)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // crates/top-io/src/lib.rs V1–V12, J1/J2: single-source level-gate evidence, not a
    // measurement of a Konami PCB. Different aims expose wrong selection.
    fn vector(commands: &[(u8, u8)], selected: bool, armed: bool) {
        let mut guns = Guns::power();
        let timing = GunTiming {
            transport: 0,
            width: 37,
            short_reset: 0,
            long_reset: 0,
            menacer_lead: 7,
        };
        for (secondary, x) in [(false, 10), (true, 20)] {
            guns.input(
                secondary,
                GunInput {
                    x,
                    y: 30,
                    offscreen: false,
                    buttons: 0,
                },
            );
        }
        for &(mask, data) in commands {
            guns.justifier_command(Pins::new(mask, data));
        }
        assert_eq!(guns.selected, selected);
        assert_eq!(guns.acquisition == Acquisition::Armed, armed);
        assert_eq!(
            guns.target(false, 30, timing),
            armed.then_some(if selected { 20 } else { 10 })
        );
        assert_eq!(guns.target(false, 31, timing), None);
    }

    macro_rules! vectors {
        ($($name:ident: $writes:expr, $selected:expr, $armed:expr;)*) => { $(
            #[test]
            fn $name() { vector($writes, $selected, $armed); }
        )* };
    }
    vectors! {
        v1_le1_blue_single_source: &[(0x30, 0x10), (0x30, 0x00)], false, true;
        v2_le1_pink_single_source: &[(0x30, 0x30), (0x30, 0x20)], true, true;
        v3_le2_blue_single_source: &[(0x30, 0x10), (0x30, 0x30), (0x30, 0x00)], false, true;
        v4_le2_pink_single_source: &[(0x30, 0x10), (0x30, 0x30), (0x30, 0x20)], true, true;
        v5_select_during_reset_single_source: &[(0x30, 0x10), (0x30, 0x30)], true, false;
        v6_select_and_enable_together_single_source: &[(0x30, 0x10), (0x30, 0x30), (0x30, 0x00)], false, true;
        v7_select_while_enabled_single_source: &[(0x30, 0x10), (0x30, 0x00), (0x30, 0x20)], true, true;
        v8_disable_single_source: &[(0x30, 0x10), (0x30, 0x00), (0x30, 0x10)], false, false;
        v9_release_drivers_single_source: &[(0x30, 0x30), (0x30, 0x20), (0x00, 0x20)], true, false;
        v11_enable_without_reset_single_source: &[(0x30, 0x00)], false, true;
        v12_drive_existing_latch_single_source: &[(0x00, 0x00), (0x30, 0x00)], false, true;
    }

    #[test]
    fn v10_identification_single_source() {
        vector(&[(TH, TH), (TH, 0)], false, false);
        let mut guns = Guns::power();
        for (data, keys) in [(TH, 0), (0, 3)] {
            let console = Pins::new(TH, data);
            guns.justifier_command(console);
            assert_eq!(guns.justifier_pins(console).high & 0x3f, TR | TL | keys);
        }
    }
}
