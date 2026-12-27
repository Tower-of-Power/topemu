// SPDX-License-Identifier: MPL-2.0
//! Original scalar implementation used for differential testing.

use super::*;

impl Antic {
    pub(super) fn reference_begin_slot(&mut self, previous_bus: u8) -> SlotStart {
        assert_eq!(self.s.active.phase, Phase::Closed);
        self.reference_enter_slot();
        self.reference_prepare_suffix();
        let c = self.s.cycle;
        let s = &mut self.s;
        let special = s.reference_special();
        let playfield = self.slots[usize::from(c)];
        let refresh = playfield & REFRESH != 0;
        if refresh {
            s.refresh_pending = false;
            s.refresh_row = s.refresh_row.wrapping_add(1);
        }
        let special_address = s
            .special_address(special, self.timing.lines)
            .map(|address| {
                if c == 0 {
                    address
                } else {
                    address & s.playfield_mask(playfield, false)
                }
            });
        let rdy = s.wsync_line.is_none() || s.wsync_grace;
        s.wsync_grace = false;
        s.active = Active {
            phase: Phase::Special,
            previous_bus,
            special,
            playfield,
            nmi: s.active.nmi,
            ..Active::CLOSED
        };
        SlotStart {
            halt: refresh || special != Special::None || dma::is_real(playfield),
            rdy,
            nmi: s.active.nmi,
            refresh,
            special_address,
        }
    }

    pub(super) fn reference_complete_pre_cpu(&mut self, special_byte: u8) -> PreCpu {
        assert_eq!(self.s.active.phase, Phase::Special);
        let s = &mut self.s;
        let special = s.active.special;
        let pm = s.pm_delivery(special, special_byte);
        s.active.special_byte = special_byte;
        s.complete_special(special, special_byte);
        if s.cycle == 1 && self.beam().visible() {
            self.configure_line();
        }
        if self.s.cycle == 7 {
            self.s.write_cursor = 0;
            self.s.glyph_cursor = 0;
            self.s.bitmap_cursor = 0;
        }
        self.s.active.phase = Phase::Transfer;
        PreCpu {
            even_an: self.reference_an(false),
            pm,
        }
    }

    pub(super) fn reference_playfield_address(&self) -> Option<u16> {
        let s = &self.s;
        let plan = s.active.playfield;
        let outstanding = s.active.special == Special::None || s.cycle == 7;
        (matches!(s.active.phase, Phase::Transfer | Phase::Odd)
            && outstanding
            && dma::is_real(plan))
        .then(|| s.playfield_mask(plan, s.cycle < 7))
    }

    pub(super) fn reference_finish_slot(&mut self, bus_sample: u8) {
        assert_eq!(self.s.active.phase, Phase::Odd);
        self.reference_prepare_suffix();
        let s = &mut self.s;
        let plan = s.active.playfield;
        let special_drives =
            s.active.special != Special::None && (s.cycle != 7 || !dma::is_real(plan));
        let byte = if special_drives {
            s.active.special_byte
        } else {
            bus_sample
        };
        let next = self
            .slots
            .get(usize::from(s.cycle) + 1)
            .copied()
            .unwrap_or(0);
        s.reference_consume_playfield(plan, next, byte);
        if s.cycle == 113 {
            s.clock.finish_line(s.mode());
            s.cycle = 0;
            s.line = (s.line + 1) % self.timing.lines;
        } else {
            s.cycle += 1;
        }
        s.active = Active::CLOSED;
    }
}

impl Antic {
    pub(super) fn reference_odd_an(&mut self) -> u8 {
        assert_eq!(self.s.active.phase, Phase::Transfer);
        self.s.active.phase = Phase::Odd;
        self.reference_an(true)
    }
}

fn next_byte(seed: &mut u32) -> u8 {
    *seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
    seed.to_le_bytes()[3]
}

#[test]
fn slots_match_scalar_reference() {
    let mut seed = 0x1337_5200;
    for timing in [Timing::ntsc(250..253), Timing::pal(7..12)] {
        let mut fast = Antic::new(timing.clone());
        let mut slow = Antic::new(timing.clone());
        let mut cache = SuffixCache::default();
        for mode in 0..16 {
            // Exercise the new opcode and its operand prelude, then let the
            // schedule run through all kinds of line transitions and wraps.
            let mut initial = AnticState::cold();
            initial.line = 7;
            initial.cycle = 108;
            initial.dmactl = DL | PM | PLAYERS | 3;
            initial.dlist = 0x4000;
            initial.scan = 0x5ff0;
            initial.buffer = [(); 48].map(|()| next_byte(&mut seed));
            fast.load_scalars(&initial);
            slow.load_scalars(&initial);
            for slot in 0..usize::from(SLOTS_PER_LINE) * 55 {
                let bus = next_byte(&mut seed);
                let value = next_byte(&mut seed);
                let beam = fast.beam();
                let start = fast.begin_slot_with_cache(bus, Some(&mut cache));
                assert_eq!(
                    start,
                    slow.reference_begin_slot(bus),
                    "{mode:x}, {slot}, opening"
                );
                assert_eq!(fast.s, slow.s, "{mode:x}, {slot}, opening");
                assert_eq!(fast.slots, slow.slots);

                let byte = match fast.opening_dma() {
                    Some(DmaKind::DisplayList) if beam.line == 8 && beam.cycle == 1 => mode | 0x50,
                    _ => bus ^ value,
                };
                let pre = fast.complete_pre_cpu(byte);
                assert_eq!(
                    pre,
                    slow.reference_complete_pre_cpu(byte),
                    "{mode:x}, {slot}, pre-CPU"
                );
                assert_eq!(fast.s, slow.s, "{mode:x}, {slot}, pre-CPU");

                if slot % 47 == 0 {
                    let address = u16::from(bus >> 4);
                    fast.write(address, value);
                    slow.write(address, value);
                }
                if slot % 103 == 0 {
                    let state = fast.s;
                    fast.load_scalars(&state);
                    slow.load_scalars(&state);
                }
                assert_eq!(fast.playfield_address(), slow.reference_playfield_address());
                assert_eq!(
                    fast.odd_an(),
                    slow.reference_odd_an(),
                    "{mode:x}, {slot}, odd"
                );
                assert_eq!(fast.s, slow.s, "{mode:x}, {slot}, odd");
                assert_eq!(fast.playfield_address(), slow.reference_playfield_address());

                fast.finish_slot_with_cache(value, Some(&mut cache));
                slow.reference_finish_slot(value);
                assert_eq!(fast.s, slow.s, "{mode:x}, {slot}, close");
                assert_eq!(fast.slots, slow.slots);
            }
        }
    }
}
