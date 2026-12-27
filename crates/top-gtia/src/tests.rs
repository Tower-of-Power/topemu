// SPDX-License-Identifier: MPL-2.0
//! Behaviour tests. The notes cited are in the crate docs.

extern crate alloc;

use alloc::{vec, vec::Vec};
use top_state::Put;

use super::*;

const NTSC: Config = Config {
    variant: Variant::Gtia,
    standard: Standard::Ntsc,
};

const W_HPOSP0: u16 = 0x00;
const W_HPOSP1: u16 = 0x01;
const W_HPOSM0: u16 = 0x04;
const W_HPOSM1: u16 = 0x05;
const W_SIZEP0: u16 = 0x08;
const W_SIZEM: u16 = 0x0C;
const W_GRAFP0: u16 = 0x0D;
const W_GRAFP1: u16 = 0x0E;
const W_GRAFM: u16 = 0x11;
const W_COLPM0: u16 = 0x12;
const W_COLPM1: u16 = 0x13;
const W_COLPF0: u16 = 0x16;
const W_COLPF1: u16 = 0x17;
const W_COLPF2: u16 = 0x18;
const W_COLPF3: u16 = 0x19;
const W_COLBK: u16 = 0x1A;
const W_PRIOR: u16 = 0x1B;
const W_VDELAY: u16 = 0x1C;
const W_GRACTL: u16 = 0x1D;
const W_HITCLR: u16 = 0x1E;
const W_CONSOL: u16 = 0x1F;

fn inside(x: u8) -> bool {
    (34..222).contains(&x)
}

/// A low-resolution line with an empty playfield.
fn low(x: u8) -> u8 {
    if inside(x) { 0 } else { 2 }
}

/// A low-resolution line filled with `code`.
fn filled(code: u8) -> impl Fn(u8) -> u8 {
    move |x| if inside(x) { code } else { 2 }
}

/// A line filled with `code`, except at the listed clocks.
fn patched(code: u8, patches: &'static [(u8, u8)]) -> impl Fn(u8) -> u8 {
    move |x| {
        patches
            .iter()
            .find(|patch| patch.0 == x)
            .map_or_else(|| filled(code)(x), |patch| patch.1)
    }
}

/// Runs one line. `before` is called ahead of each clock.
fn run(
    gtia: &mut Gtia,
    code: impl Fn(u8) -> u8,
    mut before: impl FnMut(&mut Gtia, u8),
) -> Vec<ColourClock> {
    let mut line = vec![ColourClock::default(); usize::from(LINE_CLOCKS)];
    for x in 0..LINE_CLOCKS {
        before(gtia, x);
        for clock in gtia.clock(x, code(x)) {
            line[usize::from(clock.x)] = clock;
        }
    }
    line
}

/// A chip with `writes` in effect and the collision latches clear.
fn chip(writes: &[(u16, u8)]) -> Gtia {
    let mut gtia = Gtia::power_on(NTSC);
    gtia.write(0, W_HITCLR, 0);
    for &(address, value) in writes {
        gtia.write(0, address, value);
    }
    run(&mut gtia, |_| 2, |_, _| {});
    gtia
}

fn codes(line: &[ColourClock], x: u8) -> [u8; 2] {
    line[usize::from(x)].codes()
}

/// The clocks whose left half shows `colour`.
fn showing(line: &[ColourClock], colour: u8) -> Vec<u8> {
    line.iter()
        .filter(|clock| !clock.blank && clock.codes()[0] == colour)
        .map(|clock| clock.x)
        .collect()
}

#[test]
fn power_on_readback() {
    let gtia = Gtia::power_on(NTSC);
    for address in 0x00..0x08 {
        assert_eq!(gtia.read(address), 0);
    }
    for address in 0x08..0x0C {
        assert_eq!(gtia.read(address), 0x0F);
    }
    assert_eq!(
        [0x0C, 0x0D, 0x0E, 0x0F].map(|a| gtia.read(a)),
        [14, 13, 11, 7]
    );
    for address in 0x10..0x14 {
        assert_eq!(gtia.read(address), 1);
    }
    assert_eq!(gtia.read(0x14), 0x0F);
    for address in 0x15..0x1F {
        assert_eq!(gtia.read(address), 0x0F);
    }
    assert_eq!(gtia.read(0xC01F), 0);
    assert_eq!(gtia.console_output(), 0x0F);
    let pal = Gtia::power_on(Config {
        standard: Standard::Pal,
        ..NTSC
    });
    assert_eq!(pal.read(0x14), 0x01);
}

#[test]
fn blanking_and_vertical_sync() {
    let mut gtia = chip(&[(W_COLBK, 0x27)]);
    let line = run(&mut gtia, |x| if x == 100 { 1 } else { low(x) }, |_, _| {});
    assert!(line[33].blank && !line[33].vsync);
    assert_eq!(codes(&line, 34), [0x26, 0x26]);
    assert_eq!(codes(&line, 221), [0x26, 0x26]);
    assert!(line[222].blank);
    assert!(line[100].blank && line[100].vsync);
    assert_eq!(codes(&line, 100), [0, 0]);
}

#[test]
fn priority_table_of_note_10() {
    let palette = Palette {
        players: [0x12, 0, 0x24, 0],
        playfields: [0x48, 0, 0x80, 0],
        background: 0x0E,
    };
    // P0+PF0, P0+PF2, P2+PF0, P2+PF2
    let inputs = [(1, 1), (1, 4), (4, 1), (4, 4)];
    let rows = [
        (0b0000, [0x5A, 0x12, 0x48, 0xA4]),
        (0b0011, [0x12, 0x12, 0x24, 0x00]),
        (0b0101, [0x00, 0x80, 0x24, 0x00]),
        (0b1010, [0x00, 0x12, 0x48, 0x00]),
        (0b1111, [0x00, 0x80, 0x24, 0x00]),
    ];
    for (prior, expected) in rows {
        let actual = inputs.map(|(p, f)| priority::mix(p, f, prior, palette));
        assert_eq!(actual, expected, "PRIOR {prior:04b}");
    }
    assert_eq!(priority::mix(0, 0, 0, palette), 0x0E);
}

#[test]
fn multicolour_mixes_only_within_a_pair() {
    let palette = Palette {
        players: [0x12, 0x24, 0x48, 0x80],
        playfields: [0; 4],
        background: 0,
    };
    assert_eq!(priority::mix(0b0011, 0, 0x01, palette), 0x12);
    assert_eq!(priority::mix(0b0011, 0, 0x21, palette), 0x36);
    assert_eq!(priority::mix(0b1100, 0, 0x01, palette), 0x48);
    assert_eq!(priority::mix(0b1100, 0, 0x21, palette), 0xC8);
    assert_eq!(priority::mix(0b0110, 0, 0x21, palette), 0x24);
}

#[test]
fn player_and_missile_widths() {
    for (size, player, missile) in [(0, 8, 2), (1, 16, 4), (2, 8, 2), (3, 32, 8)] {
        let mut gtia = chip(&[
            (W_SIZEP0, size),
            (W_GRAFP0, 0xFF),
            (W_HPOSP0, 60),
            (W_COLPM0, 0x44),
            (W_SIZEM, size << 2),
            (W_GRAFM, 0x0C),
            (W_HPOSM1, 120),
            (W_COLPM1, 0x66),
        ]);
        let line = run(&mut gtia, low, |_, _| {});
        assert_eq!(showing(&line, 0x44).len(), player, "size {size}");
        assert_eq!(showing(&line, 0x66).len(), missile, "size {size}");
    }
}

#[test]
fn size_two_selected_mid_image_sticks() {
    let mut gtia = chip(&[
        (W_SIZEP0, 1),
        (W_GRAFP0, 0x80),
        (W_HPOSP0, 100),
        (W_COLPM0, 0x44),
    ]);
    let line = run(&mut gtia, low, |g, x| {
        if x == 99 {
            g.write(49, W_SIZEP0, 2);
        }
    });
    assert_eq!(showing(&line, 0x44), (100..222).collect::<Vec<u8>>());
}

#[test]
fn a_moved_player_is_drawn_again() {
    let mut gtia = chip(&[(W_GRAFP0, 0x80), (W_HPOSP0, 60), (W_COLPM0, 0x44)]);
    let line = run(&mut gtia, low, |g, x| {
        if x == 61 {
            g.write(30, W_HPOSP0, 100);
        }
    });
    assert_eq!(showing(&line, 0x44), [60, 100]);
}

#[test]
fn a_retrigger_merges_with_the_bits_still_shifting() {
    let mut gtia = chip(&[(W_GRAFP0, 0x01), (W_HPOSP0, 100), (W_COLPM0, 0x44)]);
    let line = run(&mut gtia, low, |g, x| {
        if x == 99 {
            g.write(49, W_HPOSP0, 104);
        }
    });
    assert_eq!(showing(&line, 0x44), [107, 111]);
}

#[test]
fn dma_loads_three_clocks_after_the_even_clock() {
    for (position, gractl, expected) in [(83, 2, vec![83]), (82, 2, vec![]), (83, 1, vec![])] {
        let mut gtia = chip(&[(W_GRACTL, gractl), (W_HPOSP0, position), (W_COLPM0, 0x44)]);
        let line = run(&mut gtia, low, |g, x| {
            if x == 80 {
                g.dma(40, DmaSlot::Player(0), 0x80, false);
            }
        });
        assert_eq!(showing(&line, 0x44), expected);
    }
}

#[test]
fn vdelay_drops_even_line_bytes_per_object() {
    let mut gtia = chip(&[
        (W_GRACTL, 3),
        (W_VDELAY, 0x11),
        (W_HPOSP0, 100),
        (W_HPOSM0, 120),
        (W_HPOSM1, 130),
        (W_COLPM0, 0x44),
        (W_COLPM1, 0x66),
    ]);
    let deliver = |odd: bool| {
        move |g: &mut Gtia, x: u8| {
            if x == 20 {
                g.dma(10, DmaSlot::Missiles, 0x0F, odd);
            }
            if x == 22 {
                g.dma(11, DmaSlot::Player(0), 0x80, odd);
            }
        }
    };
    let even = run(&mut gtia, low, deliver(false));
    assert_eq!(showing(&even, 0x44), []);
    assert_eq!(showing(&even, 0x66), [130, 131]);
    let odd = run(&mut gtia, low, deliver(true));
    assert_eq!(showing(&odd, 0x44), [100, 120, 121]);
    assert_eq!(showing(&odd, 0x66), [130, 131]);
}

#[test]
fn colour_writes_take_effect_one_clock_after_the_even_clock() {
    for issued in [100, 101] {
        let mut gtia = chip(&[(W_COLBK, 0x26)]);
        let line = run(&mut gtia, low, |g, x| {
            if x == issued {
                g.write(50, W_COLBK, 0x48);
            }
        });
        assert_eq!(codes(&line, 100), [0x26, 0x26]);
        assert_eq!(codes(&line, 101), [0x48, 0x48]);
    }
}

#[test]
fn fifth_player_switches_two_clocks_after_the_even_clock() {
    let mut gtia = chip(&[
        (W_SIZEM, 3),
        (W_GRAFM, 0x03),
        (W_HPOSM0, 98),
        (W_COLPM0, 0x44),
        (W_COLPF3, 0x7C),
    ]);
    let line = run(&mut gtia, low, |g, x| {
        if x == 101 {
            g.write(50, W_PRIOR, 0x10);
        }
    });
    assert_eq!(codes(&line, 101), [0x44, 0x44]);
    assert_eq!(codes(&line, 102), [0x7C, 0x7C]);
}

#[test]
fn all_four_collision_groups_latch() {
    let mut gtia = chip(&[
        (W_GRAFP0, 0x80),
        (W_GRAFP1, 0x80),
        (W_GRAFM, 0x02),
        (W_HPOSP0, 100),
        (W_HPOSP1, 100),
        (W_HPOSM0, 100),
    ]);
    run(&mut gtia, filled(6), |_, _| {});
    assert_eq!(gtia.read(0x00), 0x04);
    assert_eq!(gtia.read(0x04), 0x04);
    assert_eq!(gtia.read(0x05), 0x04);
    assert_eq!(gtia.read(0x08), 0x03);
    assert_eq!(gtia.read(0x0C), 0x02);
    assert_eq!(gtia.read(0x0D), 0x01);
    assert_eq!(gtia.read(0x0E), 0x00);
}

#[test]
fn nothing_collides_outside_the_window() {
    let mut gtia = chip(&[
        (W_GRAFP0, 0x80),
        (W_GRAFP1, 0x80),
        (W_HPOSP0, 20),
        (W_HPOSP1, 20),
    ]);
    run(&mut gtia, |_| 6, |_, _| {});
    assert_eq!(gtia.read(0x04), 0);
    assert_eq!(gtia.read(0x0C), 0);
}

#[test]
fn fifth_player_collides_as_a_missile_and_yields_to_players() {
    let mut gtia = chip(&[
        (W_PRIOR, 0x11),
        (W_GRAFP0, 0x80),
        (W_GRAFM, 0x03),
        (W_HPOSP0, 100),
        (W_HPOSM0, 100),
        (W_COLPM0, 0x44),
        (W_COLPF3, 0x7C),
    ]);
    let line = run(&mut gtia, low, |_, _| {});
    assert_eq!(codes(&line, 100), [0x44, 0x44]);
    assert_eq!(codes(&line, 101), [0x7C, 0x7C]);
    assert_eq!(gtia.read(0x08), 0x01);
    assert_eq!(gtia.read(0x00), 0);
    assert_eq!(gtia.read(0x04), 0);
}

#[test]
fn hitclr_clears_three_clocks_after_the_even_clock() {
    for (cycle, expected) in [(48, 0x01), (49, 0x00)] {
        let mut gtia = chip(&[(W_GRAFP0, 0x80), (W_HPOSP0, 100)]);
        run(&mut gtia, filled(4), |g, x| {
            if x == 2 * cycle + 1 {
                g.write(cycle, W_HITCLR, 0);
            }
        });
        assert_eq!(gtia.read(0x04), expected, "cycle {cycle}");
    }
}

#[test]
fn high_resolution_replaces_luminance_per_half() {
    let mut gtia = chip(&[
        (W_PRIOR, 0x01),
        (W_COLPF1, 0x0E),
        (W_COLPF2, 0x94),
        (W_COLBK, 0x30),
        (W_COLPM0, 0x44),
        (W_GRAFP0, 0x80),
        (W_HPOSP0, 100),
        (W_GRAFP1, 0x80),
        (W_HPOSP1, 103),
    ]);
    let code = |x| match x {
        100 => 6,
        101 => 5,
        102 => 0,
        x if inside(x) => 4,
        _ => 3,
    };
    let line = run(&mut gtia, code, |_, _| {});
    assert_eq!(codes(&line, 99), [0x94, 0x94]);
    assert_eq!(codes(&line, 100), [0x4E, 0x44]);
    assert_eq!(codes(&line, 101), [0x94, 0x9E]);
    assert_eq!(codes(&line, 102), [0x30, 0x30]);
    // Only a set data bit collides, and only as PF2.
    assert_eq!(gtia.read(0x04), 0x04);
    assert_eq!(gtia.read(0x05), 0x00);
}

#[test]
fn mode_9_holds_the_even_clock_for_its_pair() {
    let mut gtia = chip(&[
        (W_PRIOR, 0x40),
        (W_COLBK, 0x30),
        (W_COLPM0, 0x44),
        (W_GRAFP0, 0x80),
        (W_HPOSP0, 102),
    ]);
    let code = patched(0, &[(100, 6), (101, 7), (102, 5), (103, 4)]);
    for x in 0..100 {
        gtia.clock(x, code(x));
    }
    let even = gtia.clock(100, code(100));
    assert_eq!(even.current, None);
    assert_eq!(gtia.held_clock(), Some(100));
    let odd = gtia.clock(101, code(101));
    assert_eq!(
        odd.held.map(|c| (c.x, c.codes())),
        Some((100, [0x3B, 0x3B]))
    );
    assert_eq!(odd.current.map(ColourClock::codes), Some([0x3B, 0x3B]));
    assert_eq!(gtia.held_clock(), None);
    gtia.clock(102, code(102));
    let last = gtia.clock(103, code(103));
    // A player is never modified by the value.
    assert_eq!(last.held.map(ColourClock::codes), Some([0x44, 0x44]));
    assert_eq!(last.current.map(ColourClock::codes), Some([0x34, 0x34]));
    assert_eq!(gtia.read(0x04), 0);
}

#[test]
fn mode_11_selects_hue_and_darkens_a_zero_value() {
    let mut gtia = chip(&[(W_PRIOR, 0xC0), (W_COLBK, 0x26)]);
    let line = run(&mut gtia, patched(0, &[(100, 6), (101, 7)]), |_, _| {});
    assert_eq!(codes(&line, 100), [0xB6, 0xB6]);
    assert_eq!(codes(&line, 101), [0xB6, 0xB6]);
    assert_eq!(codes(&line, 102), [0x20, 0x20]);
}

#[test]
fn mode_10_is_one_clock_late_and_collides_only_as_playfield() {
    let mut gtia = chip(&[
        (W_PRIOR, 0x80),
        (W_COLPM0, 0x22),
        (W_COLPM1, 0x34),
        (W_COLPF2, 0x6A),
        (W_COLBK, 0x8E),
        (W_GRAFP0, 0x80),
        (W_HPOSP0, 102),
        (W_GRAFP1, 0x80),
        (W_HPOSP1, 109),
    ]);
    let code = patched(
        0,
        &[
            (100, 5),
            (101, 6),
            (104, 5),
            (108, 4),
            (109, 5),
            (110, 6),
            (111, 4),
        ],
    );
    let line = run(&mut gtia, code, |_, _| {});
    assert_eq!(codes(&line, 50), [0x22, 0x22]);
    assert_eq!(codes(&line, 101), [0x6A, 0x6A]);
    // The pair (104, 105) has a background low half: no playfield signal.
    assert_eq!(codes(&line, 105), [0x8E, 0x8E]);
    assert_eq!(codes(&line, 106), [0x8E, 0x8E]);
    assert_eq!(codes(&line, 110), [0x34, 0x34]);
    assert_eq!(codes(&line, 111), [0x8E, 0x8E]);
    assert_eq!(gtia.read(0x04), 0x04);
    // Value 1 looks like player 1 and never collides as one.
    assert_eq!(gtia.read(0x05), 0);
    assert_eq!(gtia.read(0x0D), 0);
}

#[test]
fn entering_mode_9_mid_line() {
    let mut gtia = chip(&[
        (W_COLBK, 0x20),
        (W_COLPF0, 0x46),
        (W_COLPF1, 0x0E),
        (W_GRAFP0, 0x80),
        (W_HPOSP0, 101),
    ]);
    let code = patched(4, &[(101, 6), (102, 5), (103, 7), (104, 5), (105, 6)]);
    let line = run(&mut gtia, code, |g, x| {
        if x == 101 {
            g.write(50, W_PRIOR, 0x40);
        }
    });
    assert_eq!(codes(&line, 100), [0x46, 0x46]);
    assert_eq!(codes(&line, 102), [0x25, 0x25]);
    assert_eq!(codes(&line, 103), [0x2F, 0x2F]);
    assert_eq!(codes(&line, 104), [0x26, 0x26]);
    assert_eq!(codes(&line, 105), [0x26, 0x26]);
    // Clock p still decodes as before the change.
    assert_eq!(gtia.read(0x04), 0x04);
}

#[test]
fn mode_9_entry_clock_takes_two_luminances_from_the_next_code() {
    let mut gtia = chip(&[(W_COLBK, 0x20), (W_COLPF1, 0x0E)]);
    let line = run(&mut gtia, patched(4, &[(101, 6), (102, 5)]), |g, x| {
        if x == 101 {
            g.write(50, W_PRIOR, 0x40);
        }
    });
    assert_eq!(codes(&line, 101), [0x2F, 0x29]);
}

#[test]
fn entering_mode_10_mid_line() {
    let mut gtia = chip(&[
        (W_COLPM1, 0x34),
        (W_COLPF0, 0x46),
        (W_COLPF1, 0x58),
        (W_COLPF3, 0x7C),
    ]);
    let code = patched(4, &[(101, 5), (103, 5), (104, 5), (105, 7)]);
    let line = run(&mut gtia, code, |g, x| {
        if x == 101 {
            g.write(50, W_PRIOR, 0x80);
        }
    });
    let shown = [101, 102, 103, 104, 105, 106].map(|x| codes(&line, x)[0]);
    assert_eq!(shown, [0x58, 0x46, 0x34, 0x58, 0x7C, 0x7C]);
}

#[test]
fn leaving_mode_9_shows_objects_only_then_replaces_one_collision() {
    let mut gtia = chip(&[
        (W_PRIOR, 0x40),
        (W_COLBK, 0x20),
        (W_COLPF2, 0x68),
        (W_GRAFP0, 0x80),
        (W_HPOSP0, 102),
    ]);
    let line = run(&mut gtia, patched(6, &[(101, 7)]), |g, x| {
        if x == 101 {
            g.write(50, W_PRIOR, 0);
        }
    });
    assert_eq!(codes(&line, 100), [0x2B, 0x2B]);
    assert_eq!(codes(&line, 101), [0x20, 0x20]);
    assert_eq!(codes(&line, 103), [0x68, 0x68]);
    // Clock p + 1 collides as PFn with n the data of clock p.
    assert_eq!(gtia.read(0x04), 0x08);
}

#[test]
fn leaving_mode_10_keeps_it_for_two_clocks() {
    let mut gtia = chip(&[(W_PRIOR, 0x80), (W_COLPF0, 0x46), (W_COLPF2, 0x68)]);
    let line = run(&mut gtia, patched(6, &[(100, 5), (101, 4)]), |g, x| {
        if x == 101 {
            g.write(50, W_PRIOR, 0);
        }
    });
    assert_eq!(codes(&line, 101), [0x46, 0x46]);
    assert_eq!(codes(&line, 102), [0x46, 0x46]);
    assert_eq!(codes(&line, 103), [0x68, 0x68]);
}

#[test]
fn ctia_discards_the_mode_bits() {
    let mut gtia = Gtia::power_on(Config {
        variant: Variant::Ctia,
        ..NTSC
    });
    gtia.write(0, W_PRIOR, 0xC0);
    gtia.write(0, W_COLBK, 0x26);
    let line = run(&mut gtia, low, |_, _| {});
    assert_eq!(codes(&line, 100), [0x26, 0x26]);
    assert_eq!(gtia.held_clock(), None);
}

#[test]
fn triggers_latch_a_press() {
    let mut gtia = Gtia::power_on(NTSC);
    gtia.set_triggers(0x0E);
    assert_eq!(gtia.read(0x10), 0);
    gtia.set_triggers(0x0F);
    assert_eq!(gtia.read(0x10), 1);
    gtia.write(0, W_GRACTL, 4);
    gtia.set_triggers(0x0E);
    gtia.set_triggers(0x0F);
    assert_eq!(gtia.read(0x10), 0);
    assert_eq!(gtia.read(0x11), 1);
    gtia.write(0, W_GRACTL, 0);
    assert_eq!(gtia.read(0x10), 1);
}

#[test]
fn consol_reports_changes_and_reads_undriven_lines() {
    let mut gtia = Gtia::power_on(NTSC);
    assert_eq!(gtia.write(0, W_CONSOL, 0x0F), None);
    assert_eq!(gtia.write(0, W_CONSOL, 0xF4), Some(4));
    assert_eq!(gtia.write(0, W_CONSOL, 4), None);
    assert_eq!(gtia.read(0x1F), 0x0B);
    gtia.set_console_inputs(0x0A);
    assert_eq!(gtia.read(0x1F), 0x0A);
}

struct Bytes(Vec<u8>);

impl Put for Bytes {
    fn put(&mut self, bytes: &[u8]) {
        self.0.extend_from_slice(bytes);
    }
}

/// Saves through the positional codec into a fresh chip.
fn restored(gtia: &Gtia) -> Gtia {
    let mut saved = State::POWER_ON;
    gtia.save_scalars(&mut saved);
    let mut bytes = Bytes(Vec::new());
    saved.put(&mut bytes);
    let mut loaded = State::POWER_ON;
    loaded.get(&mut bytes.0.as_slice()).expect("own bytes");
    Gtia::validate(&loaded, gtia.config()).expect("a reachable state");
    let mut fresh = Gtia::power_on(*gtia.config());
    fresh.load_scalars(&loaded);
    fresh
}

#[test]
fn a_cut_before_any_clock_restores_identically() {
    let base = chip(&[
        (W_PRIOR, 0x40),
        (W_COLPF1, 0x0E),
        (W_GRACTL, 3),
        (W_GRAFP0, 0xA5),
        (W_HPOSP0, 100),
        (W_SIZEP0, 1),
    ]);
    let code = patched(5, &[(100, 6), (101, 7), (140, 4)]);
    let events = |g: &mut Gtia, x: u8| match x {
        100 => g.dma(50, DmaSlot::Missiles, 0x3C, true),
        101 => {
            g.write(50, W_COLBK, 0x50);
            g.write(50, W_HPOSM0, 120);
        }
        139 => {
            g.write(69, W_PRIOR, 0);
        }
        141 => {
            g.write(70, W_PRIOR, 0x40);
        }
        _ => {}
    };
    let mut whole = base.clone();
    let expected = run(&mut whole, &code, events);
    for cut in 0..LINE_CLOCKS {
        let mut split = base.clone();
        let line = run_with_cut(&mut split, &code, events, cut);
        assert_eq!(line, expected, "cut before clock {cut}");
        assert_eq!(split.state, whole.state, "cut before clock {cut}");
    }
}

fn run_with_cut(
    gtia: &mut Gtia,
    code: impl Fn(u8) -> u8,
    mut events: impl FnMut(&mut Gtia, u8),
    cut: u8,
) -> Vec<ColourClock> {
    run(gtia, code, |g, x| {
        if x == cut {
            *g = restored(g);
        }
        events(g, x);
        // And between the bus transfer and the clock that follows it.
        if x == cut {
            *g = restored(g);
        }
    })
}

#[test]
fn invalid_state_is_rejected() {
    let mut state = State::POWER_ON;
    assert!(Gtia::validate(&state, &NTSC).is_ok());
    state.queued = 17;
    assert!(Gtia::validate(&state, &NTSC).is_err());
    state = State::POWER_ON;
    state.hits.player_player[1] = 0x02;
    assert!(Gtia::validate(&state, &NTSC).is_err());
    state = State::POWER_ON;
    state.registers.prior = 0x40;
    let ctia = Config {
        variant: Variant::Ctia,
        ..NTSC
    };
    assert!(Gtia::validate(&state, &ctia).is_err());
}

#[test]
fn state_layout_is_locked() {
    top_state::file::assert_locked_layout(*b"GTIA", 1, top_state::file::layout::<State>());
}

#[test]
fn plain_spans_keep_the_last_resolution_marker_in_every_byte_position() {
    let base = chip(&[(W_COLPF1, 0x0e), (W_COLPF2, 0x46)]);
    for len in 1..=33 {
        for last in 0..len {
            let mut codes = [0xff; 33];
            codes[0] = 0xfb;
            codes[last] = 0xfa;
            let mut single = base.clone();
            // Start past the HPOS matches at zero and end at the window.
            let start = 34 - u8::try_from(len).unwrap();
            for x in 0..start {
                single.clock(x, 3);
            }
            let mut packed = single.clone();
            for (x, &code) in (start..34).zip(&codes) {
                single.clock(x, code);
            }
            let mut words = [[0; 2]; 33];
            packed.clock_packed(start, &codes[..len], &mut words, ColourClock::codes);
            assert_eq!(packed.snapshot(), single.snapshot(), "{len}, {last}");
            assert_eq!(packed.clock(34, 5), single.clock(34, 5));
        }
    }
}

#[test]
fn packed_spans_stop_at_shared_and_repositioned_triggers_after_restore() {
    let mut model = chip(&[
        (W_COLPF1, 0x0e),
        (W_COLPF2, 0x46),
        (W_COLPM0, 0x82),
        (W_COLPM1, 0xc4),
        (W_GRAFP0, 0xff),
        (W_GRAFP1, 0xff),
        (W_GRAFM, 0xff),
        (W_HPOSP0, 63),
        (W_HPOSP1, 63),
        (W_HPOSM0, 64),
        (W_HPOSM1, 128),
        (W_SIZEP0, 3),
    ]);
    let mut packed = restored(&model);
    let mut start = 0;
    for (end, write) in [
        (34, Some((W_COLPF2, 0x68))),
        (62, None),
        (65, Some((W_HPOSP0, 127))), // P1 still owns x63 next line.
        (94, Some((W_PRIOR, 0x31))),
        (129, Some((W_HPOSP0, 192))),
        (150, Some((W_HPOSM1, 255))),
        (LINE_CLOCKS, None),
        (LINE_CLOCKS, None),
    ] {
        let codes: Vec<_> = (start..end)
            .map(|x| match x {
                33 | 210 => 2,
                34 | 211 => 3,
                _ => 0xf4 | (x & 3),
            })
            .collect();
        let expected: Vec<_> = (start..end)
            .zip(&codes)
            .map(|(x, &code)| model.clock(x, code).current.unwrap().codes())
            .collect();
        let mut words = vec![[0; 2]; codes.len()];
        assert_eq!(
            packed.clock_packed(start, &codes, &mut words, ColourClock::codes),
            None
        );
        assert_eq!(words, expected);
        assert_eq!(packed.snapshot(), model.snapshot());
        if end == 65 {
            assert_ne!(packed.read(8) & 3, 0);
            assert_ne!(packed.read(12) & 2, 0);
        }
        if let Some((register, value)) = write {
            model.write(end / 2, register, value);
            packed.write(end / 2, register, value);
            packed = restored(&packed);
        }
        start = end % LINE_CLOCKS;
    }
}

#[test]
fn bulk_matches_individual_clocks_with_register_and_dma_traffic() {
    let mut random = 0x6ab7_189d_u32;
    let mut byte = || {
        random = random.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        random.to_be_bytes()[0]
    };
    for mode in [0, 0x40, 0x80, 0xc0] {
        let mut single = Gtia::power_on(NTSC);
        single.write(0, W_PRIOR, mode);
        let mut bulk = single.clone();
        let mut expected = [None; LINE_CLOCKS as usize + 1];
        for line in 0..192 {
            let codes = [(); LINE_CLOCKS as usize].map(|()| byte());
            let mut x = 0;
            while x < LINE_CLOCKS {
                let cycle = x / 2;
                if x < 12 {
                    let slot = if x < 2 {
                        DmaSlot::Missiles
                    } else {
                        DmaSlot::Player((x / 2 - 1) & 3)
                    };
                    let value = byte();
                    single.dma(cycle, slot, value, line & 1 != 0);
                    bulk.dma(cycle, slot, value, line & 1 != 0);
                }
                let register = u16::from(byte() & 31);
                let mut value = byte();
                if register == W_PRIOR {
                    value = if line % 8 == 0 {
                        value
                    } else {
                        value & 0x3f | mode
                    };
                }
                assert_eq!(
                    single.write(cycle, register, value),
                    bulk.write(cycle, register, value)
                );
                let count = usize::from((1 + byte() % 57).min(LINE_CLOCKS - x));
                let start = usize::from(x);
                let codes = &codes[start..start + count];
                let expected = &mut expected[..=count];
                expected.fill(None);
                for (i, &code) in codes.iter().enumerate() {
                    let at = x + u8::try_from(i).unwrap();
                    let resolved = single.clock(at, code);
                    if let Some(held) = resolved.held {
                        expected[i] = Some(held);
                    }
                    expected[i + 1] = resolved.current;
                }
                let mut actual = [None; LINE_CLOCKS as usize];
                let actual = &mut actual[..count];
                let mut packed = bulk.clone();
                assert_eq!(bulk.clock_bulk(x, codes, actual, Some), expected[0]);
                assert_eq!(&*actual, &expected[1..]);
                assert_eq!(bulk.snapshot(), single.snapshot(), "line {line}, x {x}");
                let encode = |colour: ColourClock| Some(ColourClock { x: 0, ..colour });
                actual.fill(None);
                assert_eq!(packed.clock_packed(x, codes, actual, encode), expected[0]);
                for (word, clock) in actual.iter().zip(&expected[1..]) {
                    assert_eq!(*word, clock.and_then(encode));
                }
                assert_eq!(packed.snapshot(), single.snapshot(), "line {line}, x {x}");
                x += u8::try_from(count).unwrap();
            }
        }
    }
}
