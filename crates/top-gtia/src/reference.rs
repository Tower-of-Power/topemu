// SPDX-License-Identifier: MPL-2.0
//! Original scalar implementation used for differential testing.

use super::*;

impl Gtia {
    fn reference_apply(&mut self, effect: Effect) {
        let Effect {
            register,
            value,
            mask,
            ..
        } = effect;
        let r = &mut self.state.registers;
        let index = |base: u8| usize::from(register - base);
        match register {
            HPOSP0..HPOSM0 => r.player_x[index(HPOSP0)] = value,
            HPOSM0..SIZEP0 => r.missile_x[index(HPOSM0)] = value,
            SIZEP0..SIZEM => r.player_size[index(SIZEP0)] = value & 3,
            SIZEM => r.missile_sizes = value,
            GRAFP0..GRAFM => r.player_graphics[index(GRAFP0)] = value,
            GRAFM => r.missile_graphics = (r.missile_graphics & !mask) | (value & mask),
            COLPM0..COLPF0 => r.player_colours[index(COLPM0)] = value,
            COLPF0..COLBK => r.playfield_colours[index(COLPF0)] = value,
            COLBK => r.background = value,
            PRIOR => {
                let old = r.mode();
                r.prior = (r.prior & !mask) | (value & mask);
                if r.mode() != old {
                    self.state.previous_mode = old;
                    self.state.mode_age = 0;
                }
            }
            HITCLR => self.state.hits = Hits::CLEAR,
            // VDELAY, GRACTL and CONSOL act at once and are never queued.
            _ => {}
        }
    }

    fn reference_clock_tap(
        &mut self,
        x: u8,
        code: u8,
        tap: Option<impl FnOnce(Signals)>,
    ) -> Resolved {
        let x = x % LINE_CLOCKS;
        let code = code & 7;
        self.reference_apply_due();
        let (players, missiles) = self.reference_step_objects(x);
        self.reference_latch_resolution(x, code);

        let held = (self.state.held.kind != HeldKind::None).then(|| {
            let clock = self.state.held.resolve(data(code));
            self.state.held = Held::EMPTY;
            clock
        });
        let active = (WINDOW_FIRST..WINDOW_END).contains(&x) && (code == 0 || code >= 4);
        if let Some(tap) = tap {
            tap(self.signals(x, code, players, missiles, !active));
        }
        let current = if active {
            self.reference_collide(x, code, players, missiles);
            self.reference_colour(x, code, players, missiles)
        } else {
            Some(ColourClock {
                x,
                hue: 0,
                luma: [0; 2],
                blank: true,
                vsync: code == 1,
            })
        };

        self.state.codes = [code, self.state.codes[0]];
        self.state.mode_age = (self.state.mode_age + 1).min(SETTLED);
        self.state.next_x = (x + 1) % LINE_CLOCKS;
        Resolved { held, current }
    }

    fn reference_apply_due(&mut self) {
        let queued = self.state.queued;
        let mut kept = 0_u8;
        for i in 0..usize::from(queued) {
            let mut effect = self.state.queue[i];
            if effect.delay == 0 {
                self.reference_apply(effect);
            } else {
                effect.delay -= 1;
                self.state.queue[usize::from(kept)] = effect;
                kept += 1;
            }
        }
        self.state.queue[usize::from(kept)..usize::from(queued)].fill(Effect::NONE);
        self.state.queued = kept;
    }

    fn reference_step_objects(&mut self, x: u8) -> (u8, u8) {
        let r = &self.state.registers;
        let (players, missiles) = self.state.objects.split_at_mut(4);
        let mut player_mask = 0;
        let mut missile_mask = 0;
        for (n, object) in players.iter_mut().enumerate() {
            if object.step(x == r.player_x[n], r.player_graphics[n], r.player_size[n]) {
                player_mask |= 1 << n;
            }
        }
        for (n, object) in missiles.iter_mut().enumerate() {
            // The pair of missile `n`, moved to the top two bits.
            let image = (r.missile_graphics >> (2 * n)) << 6;
            let size = (r.missile_sizes >> (2 * n)) & 3;
            if object.step(x == r.missile_x[n], image, size) {
                missile_mask |= 1 << n;
            }
        }
        (player_mask, missile_mask)
    }

    fn reference_latch_resolution(&mut self, x: u8, code: u8) {
        if code == 2 || code == 3 {
            self.state.blank_hires = code == 3;
        }
        if x == WINDOW_FIRST {
            self.state.line_hires = self.state.blank_hires;
            self.state.hires = self.state.blank_hires;
        }
        if self.data_mode() != OFF {
            self.state.hires = false;
        }
    }

    fn reference_collide(&mut self, x: u8, code: u8, players: u8, missiles: u8) {
        let field = self.collision_field(x, code);
        let hits = &mut self.state.hits;
        for n in 0..4 {
            let bit = 1 << n;
            if missiles & bit != 0 {
                hits.missile_playfield[n] |= field;
                hits.missile_player[n] |= players;
            }
            if players & bit != 0 {
                hits.player_playfield[n] |= field;
                hits.player_player[n] |= players & !bit;
            }
        }
    }

    fn reference_colour(
        &mut self,
        x: u8,
        code: u8,
        players: u8,
        missiles: u8,
    ) -> Option<ColourClock> {
        let r = self.state.registers;
        let palette = Palette {
            players: r.player_colours,
            playfields: r.playfield_colours,
            background: r.background,
        };
        let fifth = r.prior & FIFTH_PLAYER != 0;
        let objects = players | if fifth { 0 } else { missiles };
        let fifth_pf3 = if fifth && missiles != 0 { PF3 } else { 0 };
        let mix = |players, field| priority::mix(players, field, r.prior, palette);
        let pf1_luma = r.playfield_colours[1] & 0x0F;
        let plain = |colour: u8| Some(lit(x, colour >> 4, [colour & 0x0F; 2]));
        let held = |kind, colour, data| Held {
            kind,
            x,
            colour,
            object: objects != 0,
            data,
            pf1_luma,
        };

        match self.look() {
            Look::Off => {
                let hires = self.state.hires;
                let field = match code {
                    0..4 => 0,
                    _ if hires => PF2,
                    _ => 1 << (code - 4),
                };
                let colour = mix(objects, field | fifth_pf3);
                let mut luma = [colour & 0x0F; 2];
                if hires {
                    if data(code) & 2 != 0 {
                        luma[0] = pf1_luma;
                    }
                    if data(code) & 1 != 0 {
                        luma[1] = pf1_luma;
                    }
                }
                Some(lit(x, colour >> 4, luma))
            }
            Look::ObjectsOnly => plain(mix(objects, 0)),
            Look::NineEntry => {
                let field = if code == 7 && !self.state.hires {
                    PF3
                } else {
                    0
                };
                let colour = mix(objects, field | fifth_pf3);
                self.state.held = held(HeldKind::NineEntry, colour, data(code));
                None
            }
            Look::NineDouble => {
                let colour = mix(objects, fifth_pf3);
                Some(held(HeldKind::Nine, colour, data(code)).resolve(data(code)))
            }
            look @ (Look::Nine | Look::Eleven) => {
                let kind = if matches!(look, Look::Nine) {
                    HeldKind::Nine
                } else {
                    HeldKind::Eleven
                };
                let colour = mix(objects, fifth_pf3);
                if x & 1 == 0 {
                    self.state.held = held(kind, colour, data(code));
                    None
                } else {
                    let high = data(self.state.codes[0]);
                    Some(held(kind, colour, high).resolve(data(code)))
                }
            }
            Look::Ten => {
                let (player, field) = self.ten_signals(x, code);
                plain(mix(objects | player, field | fifth_pf3))
            }
        }
    }
}

fn next_byte(seed: &mut u32) -> u8 {
    *seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
    seed.to_le_bytes()[3]
}

#[test]
fn clocks_match_scalar_reference() {
    let mut seed = 0x0449_d8f3;
    for variant in [Variant::Gtia, Variant::Ctia] {
        let config = Config {
            variant,
            standard: Standard::Ntsc,
        };
        let mut fast = Gtia::power_on(config);
        let mut slow = fast.clone();
        for line in 0_u16..360 {
            let mode = line.to_le_bytes()[0] & 3;
            assert_eq!(
                fast.write(0, u16::from(PRIOR), mode << 6),
                slow.write(0, u16::from(PRIOR), mode << 6)
            );
            for x in 0..LINE_CLOCKS {
                let control = next_byte(&mut seed);
                let value = next_byte(&mut seed);
                let cycle = x / 2;
                if control.trailing_zeros() >= 3 {
                    let address = u16::from(value & 31);
                    let value = next_byte(&mut seed);
                    assert_eq!(
                        fast.write(cycle, address, value),
                        slow.write(cycle, address, value)
                    );
                }
                if control & 15 == 1 {
                    let fetch = if control & 0x80 == 0 {
                        DmaSlot::Player(control >> 4)
                    } else {
                        DmaSlot::Missiles
                    };
                    fast.dma(cycle, fetch, value, line & 1 != 0);
                    slow.dma(cycle, fetch, value, line & 1 != 0);
                }
                if control == 2 {
                    let mut state = fast.snapshot();
                    // A loaded counter can be nonzero even with SIZE currently zero.
                    state.objects[usize::from(value & 7)] = Object {
                        shift: next_byte(&mut seed),
                        count: value >> 6,
                    };
                    fast.load_scalars(&state);
                    slow.load_scalars(&state);
                }
                let code = if (WINDOW_FIRST..WINDOW_END).contains(&x) {
                    value & 7
                } else {
                    2 | (mode & 1)
                };
                let x = if x < 28 && control == 3 {
                    x + LINE_CLOCKS
                } else {
                    x
                };
                let mut fast_signals = Signals::default();
                let mut slow_signals = Signals::default();
                let fast_clock = fast.clock_tap(x, code, Some(|signals| fast_signals = signals));
                let slow_clock =
                    slow.reference_clock_tap(x, code, Some(|signals| slow_signals = signals));
                assert_eq!(fast_clock, slow_clock, "line {line}, x {x}");
                assert_eq!(fast_signals, slow_signals, "line {line}, x {x}");
                assert_eq!(fast.snapshot(), slow.snapshot(), "line {line}, x {x}");
            }
        }
    }
}

#[test]
fn plain_colour_matches_priority_for_every_input() {
    let mut fast = Gtia::power_on(Config {
        variant: Variant::Gtia,
        standard: Standard::Ntsc,
    });
    let mut seed = 0x56ca_4f79;
    for prior in 0..0x40 {
        let mut state = fast.snapshot();
        // Scalar validation allows bit 0 set even though a CPU write clears it.
        state.registers.playfield_colours = [(); 4].map(|()| next_byte(&mut seed));
        state.registers.background = next_byte(&mut seed);
        state.registers.prior = prior;
        fast.load_scalars(&state);
        for hires in [false, true] {
            fast.state.hires = hires;
            for code in 0..8 {
                assert_eq!(
                    fast.colour(50, code, 0, 0),
                    fast.reference_colour(50, code, 0, 0)
                );
                assert_eq!(fast.state.held, Held::EMPTY);
            }
        }
    }
}
