// SPDX-License-Identifier: MPL-2.0
//! YM2610 ADPCM requests from resolved writes. Confidence: single-source
//! (the local OPNB model). No playback simulation. The session adds the
//! observed sample reads.
//!
//! 1. Bank 1 selects A voices with bits 0–5 of $00, bit 7 dumps them.
//!    $01 is master level, $08+n is pan/level. The pairs $10/$18+n and
//!    $20/$28+n hold start and end in 256-byte blocks. End is live, so
//!    the key-on request describes only the programming at that strobe.
//! 2. A compares the low 20 bits with the byte after the end before
//!    fetching. Equality at start is empty. Cartridge increments keep
//!    the start bank. CD increments linearly but only the first 1 MiB is RAM.
//! 3. Bank 0 $10 controls cartridge B. Reset wins over start, bit 4
//!    selects repeat. $11 sets pan, $12–15 supply the blocks latched on
//!    start, $19–1A update the phase increment and $1B sets level. The
//!    last byte is requested even though its low nibble is discarded.
//!    $1C masks end flags only. CD ignores B.
//! 4. A advances once per 432 input clocks. B adds Delta-N every 144
//!    clocks and advances on overflow of the 16-bit phase accumulator.
//!
//! References in `crates/top-opnb/src/`:
//! - `lib.rs:1516-1532,1844-1878` (periods and dispatch), `cart.rs:36-40`.
//! - `adpcm.rs:69-119,123-140,155-200,233-256` (A addressing and levels).
//! - `adpcm_b.rs:85-105,137-180,189-225,246-262` (B controls and phase).

use alloc::vec::Vec;
use top_core::neogeo::OpnbSnapshot;
use top_host_api::{
    Ym2610AdpcmAction as Action, Ym2610AdpcmEvent as Event, Ym2610AdpcmRate as Rate,
    Ym2610SampleRequest as Request, Ym2610SampleSpan as Span,
};

type Byte = Option<u8>;

/// Only the programmed registers survive between writes. No chip clocks.
pub struct AdpcmDecoder {
    chip_hz: u32,
    a: [Byte; 0x2e],
    b: Option<[Byte; 12]>,
}

fn pan(bits: u8) -> [bool; 2] {
    [bits & 0x80 != 0, bits & 0x40 != 0]
}

fn enables([left, right]: [bool; 2]) -> u8 {
    u8::from(left) << 7 | u8::from(right) << 6
}

fn block(low: Byte, high: Byte) -> Option<u32> {
    Some(u32::from(u16::from_le_bytes([low?, high?])) << 8)
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum Bus {
    CartridgeA,
    CartridgeB,
    CdRam,
}

fn request(start: u32, end_block: u32, bus: Bus) -> Request {
    let end = end_block | 0xff;
    let mask = match bus {
        Bus::CartridgeA | Bus::CdRam => 0x0f_ffff,
        Bus::CartridgeB => 0xff_ffff,
    };
    let bank = start & !mask;
    let last = bank | (end & mask);
    let mut spans = [None; 2];
    let immediate = bus != Bus::CartridgeB && (start & mask) == ((last + 1) & mask);
    if !immediate && (bus != Bus::CdRam || bank == 0) {
        spans[0] = Some(Span {
            start,
            end: if last < start { bank | mask } else { last },
        });
        if last < start && bus != Bus::CdRam {
            spans[1] = Some(Span {
                start: bank,
                end: last,
            });
        }
    }
    Request {
        start_addr: start,
        end_addr: end,
        spans,
        pcm_start: None,
    }
}

impl AdpcmDecoder {
    /// Reset programming for a board with or without the cartridge B bus.
    #[must_use]
    pub fn new(chip_hz: u32, cartridge: bool) -> Self {
        let mut a = [Some(0); 0x2e];
        a[8..14].fill(Some(0xdf));
        Self {
            chip_hz,
            a,
            b: cartridge.then_some([Some(0); 12]),
        }
    }

    /// A capture may begin between setup and the start strobe.
    #[must_use]
    pub fn from_snapshot(chip_hz: u32, snap: &OpnbSnapshot) -> Self {
        let mut decoder = Self::new(chip_hz, snap.adpcm_b.is_some());
        decoder.a[1] = Some(snap.adpcm_a.master_level);
        for (i, voice) in snap.adpcm_a.voices.iter().enumerate() {
            decoder.a[8 + i] = Some(enables(voice.pan) | voice.level);
            for (base, addr) in [(0x10, voice.start_addr), (0x20, voice.end_addr)] {
                let [_, low, high, _] = addr.to_le_bytes();
                decoder.a[base + i] = Some(low);
                decoder.a[base + 8 + i] = Some(high);
            }
        }
        if let (Some(b), Some(voice)) = (&mut decoder.b, snap.adpcm_b) {
            b[0] = Some(u8::from(voice.repeat) << 4);
            b[1] = Some(enables(voice.pan));
            for (base, addr) in [(2_usize, voice.start_addr), (4, voice.end_addr)] {
                let [_, low, high, _] = addr.to_le_bytes();
                b[base] = Some(low);
                b[base + 1] = Some(high);
            }
            let [low, high] = voice.delta_n.to_le_bytes();
            b[9] = Some(low);
            b[10] = Some(high);
            b[11] = Some(voice.level);
        }
        decoder
    }

    /// Discard pre-gap information, including individual halves of words.
    pub fn gap(&mut self) {
        self.a.fill(None);
        if let Some(b) = &mut self.b {
            b.fill(None);
        }
    }

    pub fn reset(&mut self) {
        *self = Self::new(self.chip_hz, self.b.is_some());
    }

    /// Apply one selected data strobe. Setup writes return no events.
    #[must_use]
    pub fn write(&mut self, bank: u8, reg: u8, value: u8) -> Vec<Event> {
        match (bank, reg) {
            (1, 0) => (0..6)
                .filter(|&channel| value & (1 << channel) != 0)
                .map(|channel| self.voice(channel, value & 0x80 != 0))
                .collect(),
            (1, 1..=0x2d) => {
                self.a[usize::from(reg)] = Some(value);
                Vec::new()
            }
            (0, 0x10..=0x1b) => self.write_b(reg, value).into_iter().collect(),
            _ => Vec::new(),
        }
    }

    fn voice(&self, channel: u8, dump: bool) -> Event {
        let i = usize::from(channel);
        let control = self.a[8 + i];
        let address = |base: usize| block(self.a[base + i], self.a[base + 8 + i]);
        let requested = match (dump, address(0x10), address(0x20)) {
            (false, Some(start), Some(end)) => {
                let bus = if self.b.is_some() {
                    Bus::CartridgeA
                } else {
                    Bus::CdRam
                };
                Some(request(start, end, bus))
            }
            _ => None,
        };
        Event {
            channel,
            action: if dump { Action::Dump } else { Action::KeyOn },
            level: control.map(|v| v & 31),
            pan: control.map(pan),
            master_level: self.a[1].map(|v| v & 63),
            repeat: None,
            delta_n: None,
            rate: Some(Rate {
                numerator: u64::from(self.chip_hz),
                denominator: 432,
            }),
            requested,
            observed: None,
        }
    }

    fn write_b(&mut self, reg: u8, value: u8) -> Option<Event> {
        let b = self.b.as_mut()?;
        b[usize::from(reg - 0x10)] = Some(value);
        let action = match reg {
            0x10 if value & 1 != 0 => Action::Reset,
            0x10 if value & 0x80 != 0 => Action::KeyOn,
            0x10 => Action::Stop,
            0x19 | 0x1a => Action::DeltaN,
            _ => return None,
        };
        let delta_n = b[9].zip(b[10]).map(|(lo, hi)| u16::from_le_bytes([lo, hi]));
        let requested = match (action, block(b[2], b[3]), block(b[4], b[5])) {
            (Action::KeyOn, Some(start), Some(end)) => Some(request(start, end, Bus::CartridgeB)),
            _ => None,
        };
        Some(Event {
            channel: 0,
            action,
            level: b[11],
            pan: b[1].map(pan),
            master_level: None,
            repeat: b[0].map(|v| v & 0x10 != 0),
            delta_n,
            rate: delta_n.map(|delta| Rate {
                numerator: u64::from(self.chip_hz) * u64::from(delta),
                denominator: 144 * 65_536,
            }),
            requested,
            observed: None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Single-source fixtures for the OPNB model cited above.
    #[test]
    fn a_selects_six_voices_and_keeps_the_start_bank() {
        let mut chip = AdpcmDecoder::new(8_000_000, true);
        for (reg, value) in [
            (1, 0xfd),
            (0x0d, 0xa5),
            (0x15, 0xfe),
            (0x1d, 0xaf),
            (0x25, 1),
            (0x2d, 0x70),
            (0x0e, 0),
            (0, 0x40),
        ] {
            assert!(chip.write(1, reg, value).is_empty());
        }
        assert!(chip.write(0, 0x1c, 0xff).is_empty());
        let keys = chip.write(1, 0, 0x7f);
        assert_eq!(keys.len(), 6);
        for (i, event) in keys.iter().enumerate() {
            assert_eq!(usize::from(event.channel), i);
            assert_eq!(event.action, Action::KeyOn);
            assert_eq!(event.master_level, Some(61));
        }
        assert_eq!(
            keys[0].requested.unwrap().spans,
            [Some(Span { start: 0, end: 255 }), None]
        );
        assert_eq!(keys[5].level, Some(5));
        assert_eq!(keys[5].pan, Some([true, false]));
        let sample = keys[5].requested.unwrap();
        assert_eq!(sample.end_addr, 0x70_01ff);
        assert_eq!(
            sample.spans,
            [
                Some(Span {
                    start: 0xaf_fe00,
                    end: 0xaf_ffff
                }),
                Some(Span {
                    start: 0xa0_0000,
                    end: 0xa0_01ff
                }),
            ]
        );
        let dump = chip.write(1, 0, 0xd2);
        assert_eq!((dump.len(), dump[0].channel, dump[1].channel), (2, 1, 4));
        assert!(
            dump.iter()
                .all(|v| v.action == Action::Dump && v.requested.is_none())
        );
    }

    #[test]
    fn a_checks_the_stop_before_fetch_and_cd_cannot_wrap_into_ram() {
        for cartridge in [false, true] {
            let mut chip = AdpcmDecoder::new(8_000_000, cartridge);
            for (reg, value) in [
                (0x10, 1),
                (0x11, 0xff),
                (0x19, 15),
                (0x1a, 16),
                (0x23, 0xff),
                (0x2b, 15),
            ] {
                assert!(chip.write(1, reg, value).is_empty());
            }
            let keys = chip.write(1, 0, 15);
            assert_eq!(keys[0].requested.unwrap().spans, [None; 2]);
            assert_eq!(
                keys[1].requested.unwrap().spans,
                [
                    Some(Span {
                        start: 0x0f_ff00,
                        end: 0x0f_ffff
                    }),
                    cartridge.then_some(Span { start: 0, end: 255 }),
                ]
            );
            assert_eq!(
                keys[2].requested.unwrap().spans[0],
                cartridge.then_some(Span {
                    start: 0x10_0000,
                    end: 0x10_00ff
                })
            );
            assert_eq!(keys[3].requested.unwrap().spans, [None; 2]);
        }
        let mut cd = AdpcmDecoder::new(8_056_000, false);
        for reg in 0x10..=0x1c {
            assert!(cd.write(0, reg, 0x90).is_empty());
        }
    }

    #[test]
    fn b_latches_blocks_on_start_but_applies_each_delta_byte_immediately() {
        let mut chip = AdpcmDecoder::new(8_000_000, true);
        for (reg, value) in [
            (0x11, 0x7f),
            (0x12, 0xff),
            (0x13, 0xff),
            (0x14, 2),
            (0x15, 1),
            (0x1b, 0xde),
        ] {
            assert!(chip.write(0, reg, value).is_empty());
        }
        let key = chip.write(0, 0x10, 0x90)[0];
        assert_eq!(key.action, Action::KeyOn);
        assert_eq!(key.repeat, Some(true));
        assert_eq!(key.pan, Some([false, true]));
        assert_eq!(key.level, Some(0xde));
        assert_eq!(key.rate.unwrap().numerator, 0);
        assert!(chip.write(0, 0x13, 0).is_empty());
        assert_eq!(
            key.requested.unwrap().spans,
            [
                Some(Span {
                    start: 0xff_ff00,
                    end: 0xff_ffff
                }),
                Some(Span {
                    start: 0,
                    end: 0x01_02ff
                }),
            ]
        );
        assert_eq!(chip.write(0, 0x1a, 0x80)[0].delta_n, Some(0x8000));
        let change = chip.write(0, 0x19, 1)[0];
        assert_eq!(change.action, Action::DeltaN);
        assert_eq!(
            change.rate,
            Some(Rate {
                numerator: 8_000_000 * 32_769,
                denominator: 9_437_184
            })
        );
        assert_eq!(change.repeat, Some(true));
        assert_eq!(change.requested, None);
        assert_eq!(chip.write(0, 0x10, 0x10)[0].action, Action::Stop);
        assert_eq!(chip.write(0, 0x10, 0x81)[0].action, Action::Reset);
        let restart = chip.write(0, 0x10, 0x80)[0];
        assert_eq!(restart.repeat, Some(false));
        assert_eq!(restart.delta_n, Some(0x8001));
        assert_eq!(restart.requested.unwrap().start_addr, 0xff00);
    }

    #[test]
    fn gaps_invalidate_each_byte_and_sound_reset_restores_defaults() {
        let mut chip = AdpcmDecoder::new(8_000_000, true);
        chip.gap();
        assert_eq!(chip.write(0, 0x19, 7)[0].rate, None);
        assert_eq!(chip.write(0, 0x1a, 1)[0].delta_n, Some(263));
        assert!(chip.write(1, 0x10, 2).is_empty());
        assert_eq!(chip.write(1, 0, 1)[0].requested, None);
        chip.reset();
        let key = chip.write(1, 0, 1)[0];
        assert_eq!(key.requested.unwrap().start_addr, 0);
        assert_eq!(key.pan, Some([true; 2]));
        assert_eq!(key.level, Some(31));
        assert_eq!(chip.write(0, 0x10, 0x80)[0].delta_n, Some(0));
    }
}
