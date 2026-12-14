// SPDX-License-Identifier: MPL-2.0
//! Mega LD disc sound: source phase, routing, levels and saturation.
//!
//! # Used in
//!
//! Mega LD (`LaserActive` with the Sega PAC). Registers follow
//! [`super::bridge`]; display-mode eligibility is in [`super::video`] §1;
//! the transport cursor is in [`super::transport`]. Keep the two signed
//! areas (digital and analog) separate until both have closed the same
//! power-on grid interval. Inclusive ranges assign single-source (ares)
//! \[1] unless marked otherwise.
//!
//! # Overview
//!
//! Both sources are signed 16-bit stereo at 44,100 pairs/s. Digital is zero
//! off an audio track or outside play. `RawAudio` (the MMI analog stream) may
//! sound on data tracks. Apply display-mode eligibility first: I01 mode 0
//! (game only) takes digital and bypasses gain; mode 1 takes digital when
//! I0D.4 is clear, analog when set; modes 2/3 take both. See [`super::video`]
//! for the I01 table \[1] (`megald.cpp:1246–1305,2730–2737,3160–3171`;
//! `cdd.cpp:203–207`).
//!
//! # Register / port map
//!
//! ```text
//! I01 7-6   display mode / source eligibility (see super::video)
//! I0D 7-6   digital route: mode 2 suppresses, 3 bypasses gain, 0/1 normal
//! I0D .4    digital source select in mode 1 (clear digital, set analog)
//! I0D 1-0   digital channel route: 00 stereo, 01 L->both, 10 R->both,
//!           11 halve each toward zero (mixing modes); game-only 11 = L->both
//! I0E       analog route: .7 or low pair 11 mute; 00 stereo, 01 L->both,
//!           10 R->both (before attenuation)
//! I0F       digital level, divided by 255, truncated toward zero
//! I1E .0-.3 analog attenuation control: .1 enable, .2 target select
//!           (clear = both, set = left if .0 clear else right), .3 latch mute
//! I1F       analog attenuation byte a: gain (256-a)/256 after multiplication
//! ```
//!
//! Evidence: \[1] `megald.cpp:1996–2040,2182–2256`; \[2]
//! `cdd.cpp:203–284`.
//!
//! # Behaviour and quirks
//!
//! 1. **Source phase.** The pin reads digital at the old pair then analog at
//!    the **updated** address, including jumps at sector boundaries. It
//!    still looks up a stationary analog pair outside play, potentially
//!    repeating a nonzero level; missing/out-of-range analog contributes
//!    zero in the pin. Mode 2 step/still silences both. A held picture does
//!    not freeze either source \[1][2]
//!    (`cdd.cpp:176–190,233–240,275–289`, `megald.cpp:57–71`).
//! 2. **Routing and rounding in the ares pin.** I0D bits 7–6: in mixing modes
//!    2 suppresses digital, 3 bypasses digital gain, 0/1 normal; mode 0 of
//!    I01 always bypasses gain and ignores suppression. I0F divides the
//!    digital level by 255, truncated toward zero before routing. I0D 1–0:
//!    00 stereo, 01 left to both, 10 right to both, 11 halve each toward
//!    zero in mixing modes; in game-only mode 11 duplicates left. I0E: .7
//!    or low pair 11 mutes analog; otherwise 00 stereo, 01 left to both, 10
//!    right to both, before attenuation. I1E: .1 enables changes; .2 clear
//!    targets both outputs, set selects left (.0 clear) or right (.0 set);
//!    .3 set latches mute immediately on control write. I1F: with enable
//!    and .3 clear, write attenuation `a` to target outputs and clear their
//!    mute; gain `(256 − a)/256` rounded down after multiplication — FF
//!    leaves 1/256 \[1][2] (`cdd.cpp:203–284`, `megald.cpp:1996–2040,
//!    2182–2256`).
//! 3. **Control-byte attenuation quirk.** The pin also applies the **control
//!    byte itself** as attenuation when writing enabled I1E with .3 clear,
//!    until I1F is written. On staged commit both are applied in index
//!    order. Disabling further changes leaves the per-output settings intact
//!    \[1] (`megald.cpp:296–321,2210–2255`). No corresponding MD or PCM gain
//!    is established here.
//! 4. **Routed level contract** (project choice, ADR-0017 \[3]). For each
//!    stem and output channel form one exact rational product and truncate
//!    **once toward zero**; a muted or disabled stem gives zero:
//!
//!    ```text
//!    out = trunc(x x (I0F/255) x route x (256 - a)/256)
//!    ```
//!
//!    Here `x` is the selected input sample. Duplication selects the same
//!    left or right `x` for both outputs. The route factor is 1 for stereo
//!    or duplicate and ½ for halve. Replace `I0F/255` with 1 for analog or
//!    digital bypass. Use `a = 0` for digital and the latched output
//!    attenuation for analog. Thus analog −257 at `a = FF` gives −1 here,
//!    while the pin floors it to −2. Test: I1E=06 then I1F=80 halves left
//!    only; for analog −257 at FF expect −2 in the pin and −1 under the
//!    contract; test mode-0 duplicate and a step mute.
//! 5. **Timed levels** (ADR-0017, project choice). Preserve the earlier part
//!    of a line or pair: integrate the preceding level up to each effective
//!    control edge, then recompute from the retained raw pair. At a tie,
//!    samples see old levels and new intervals start with the changed
//!    controls. Preserve gain edges in emulated time, even while delivery
//!    is disabled.
//! 6. **Saturation.** The pin clamps digital plus analog per channel to
//!    [−32768, 32767] before its disc DAC \[1][2] (`cdd.cpp:267–289`). The
//!    project contract instead keeps headroom through resampling and
//!    summation with the other sources and saturates once at final signed
//!    output on the power-on 48 kHz grid (plan D4/C4). Neither clipping rule
//!    is a measured board curve. Test: restore between two gain writes and
//!    during overload with an opposite-sign third source (plan T2b).
//! 7. **Divergences.** Nemesis (single-source) predates the classification
//!    tests — prefer the pin. \[1] `megald.cpp:1255–1265,2187–2200` describes
//!    possible sticky digital mute on return to game-only and a roughly
//!    half-second first analog fade with a possibly immediate second mute;
//!    neither is in the executable mix. \[1] `megald.cpp:2679–2716` reports
//!    paused seek latching beyond what the advancing cursor alone
//!    demonstrates (see [`super::transport`] divergences).
//!
//! # Known unknowns
//!
//! - [U-0869] — Phase, mute and transfer curves.
//! - [U-0867] — Clock lock and parity (see [`super::video`]).
//! - [U-0868] — Near-black classification and attenuation (see
//!   [`super::video`]).
//!
//! # References
//!
//! 1. ares contributors, [ares at 99a40a486770](https://github.com/ares-emulator/ares/tree/99a40a48677075c4b6b120ef69c656fe48fbed98),
//!    `ares/md/mcd/megald.cpp` (R) and `ares/md/mcd/cdd.cpp` (D). Inclusive
//!    ranges; single-source (ares).
//! 2. ares contributors, [ares at 99a40a486770](https://github.com/ares-emulator/ares/tree/99a40a48677075c4b6b120ef69c656fe48fbed98),
//!    `ares/md/mcd/cdd.cpp`, same pin; routing table is the pin's
//!    intermediate rounding.
//! 3. Tower of Power, [ADR-0017][adr17] (level and saturation contract).
//!
//! [adr17]: archived source
//! [U-0867]: archived source
//! [U-0868]: archived source
//! [U-0869]: archived source
use super::Bridge;
use top_audio::PcmInput;
use top_state::pod_struct;

pub(crate) type Levels = [[i16; 2]; 2];

#[derive(Clone, Copy)]
pub(crate) struct Sound {
    attenuation: [u8; 2],
    mute: [bool; 2],
    pub inputs: [PcmInput; 2],
}
pod_struct!(Sound {1=>attenuation:[u8;2],2=>mute:[bool;2],3=>inputs:[PcmInput;2]});

impl Sound {
    pub(super) const COLD: Self = Self {
        attenuation: [0; 2],
        mute: [false; 2],
        inputs: [PcmInput::SILENT; 2],
    };

    pub(super) fn write(&mut self, control: u8, index: usize, byte: u8) {
        if control & 2 == 0 {
            return;
        }
        for i in 0..2 {
            if control & 4 == 0 || i == usize::from(control & 1) {
                if control & 8 == 0 {
                    self.attenuation[i] = byte;
                    self.mute[i] = false;
                } else if index == 0x1e {
                    self.mute[i] = true;
                }
            }
        }
    }
}

fn select(raw: [i16; 2], route: u8, i: usize) -> i32 {
    i32::from(
        raw[match route {
            1 => 0,
            2 => 1,
            _ => i,
        }],
    )
}

impl Bridge {
    pub(crate) fn levels(&self) -> Levels {
        let p = &self.transport;
        let mut out = [[0; 2]; 2];
        if !self.loaded() || p.mode >> 4 == 2 {
            return out;
        }
        let mode = self.input[1] >> 6;
        let d = self.input[0xd];
        let a = self.input[0xe];
        let gain = if mode == 0 || d >> 6 == 3 {
            255
        } else {
            i32::from(self.input[0xf])
        };
        if p.next_pair.is_some() && (mode != 1 || d & 16 == 0) && (mode == 0 || d >> 6 != 2) {
            let route = if mode == 0 && d & 3 == 3 { 1 } else { d & 3 };
            let divisor = if route == 3 { 510 } else { 255 };
            out[0] = core::array::from_fn(|i| {
                i16::try_from(select(p.digital_pair, route, i) * gain / divisor).unwrap()
            });
        }
        if (mode >= 2 || mode == 1 && d & 16 != 0) && a & 128 == 0 && a & 3 != 3 {
            out[1] = core::array::from_fn(|i| {
                if self.sound.mute[i] {
                    return 0;
                }
                let scale = 256 - i32::from(self.sound.attenuation[i]);
                i16::try_from(select(p.analog_pair, a & 3, i) * scale / 256).unwrap()
            });
        }
        out
    }
}
