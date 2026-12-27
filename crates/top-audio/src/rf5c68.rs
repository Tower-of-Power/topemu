// SPDX-License-Identifier: MPL-2.0
//! Ricoh RF5C68
//!
//! **Used in** FM Towns Marty, whose part is marked RU6101MF (U-4706).
//!
//! **Overview.** The 8 MHz input drives eight sign-magnitude PCM channels over
//! 64 KiB of wave RAM. A stereo frame takes 384 input clocks.
//!
//! **Register map** (chip byte offsets).
//!
//! | Offset | Access | Function |
//! |---|---|---|
//! | 00, 01 | W | Envelope and right/left 4-bit pan |
//! | 02–03, 04–05 | W | Address step and loop pointer, low byte first |
//! | 06 | W | Start page |
//! | 07 | W | Global enable and channel or wave bank select |
//! | 08 | W | Active-low channel enables |
//! | 1000–1FFF | R/W | Wave RAM in the selected 4 KiB bank |
//!
//! **Behaviour and quirks**
//!
//! 1. **Samples.** Bit 7 set is positive and `80h` is zero. `FFh` is the loop
//!    marker. An address has 16 bits and 11 of fraction. `official` \[1].
//! 2. **Loop marker.** A channel that reads a marker reads again at the loop
//!    address and then steps, all in one frame. A marker at the loop address
//!    too leaves the channel there in silence. `consensus` \[2]\[3]. The
//!    RF5C164 model does not step in that frame.
//! 3. **Stopped channels.** A silent channel stays at its start address, and a
//!    write of the start page moves it at once. A stopped chip holds every
//!    channel that way and gives zero. `consensus` \[2]\[3]; that a stop moves
//!    the channels at once is `single-source` \[2].
//! 4. **Product.** Magnitude, envelope and pan give 19 bits. The low 5 are cut
//!    before the sign is applied, so the two signs are symmetric. The top 10 of
//!    the 16 bits of the sum go to the converter. `official` \[1].
//! 5. **Limiter.** A sum that leaves 16 bits at any channel sets the output to
//!    that end of the range, also when later channels bring the sum back; the
//!    last overflow counts. `single-source` \[2]. \[3] limits the total only.
//! 6. **Wave window.** The processor reads `FFh` while the chip runs. A write
//!    always works. `single-source` \[2]; \[3] always gives the byte.
//! 7. **Power-on.** Wave RAM is `FFh`. The chip is stopped and every channel is
//!    silent. `consensus` \[2]\[3]. A reset leaves wave RAM alone, `consensus`
//!    \[2]\[3], and clears the registers of the channels, `single-source` \[2].
//!
//! 8. **Blocks.** Wave RAM has sixteen blocks of 4 KiB. A channel leaves one
//!    when a step ends in another, the wrap of the address included, or when it
//!    reads a marker on the last byte of the block. A jump from any other byte
//!    does not count. `consensus` \[2]\[3]. What follows is up to the board.
//!
//! **Known unknowns.** U-4706 covers the identity of the console's part and
//! U-0022 the differences between the two chips.
//!
//! **References**
//!
//! \[1] *FM TOWNS Technical Databook*, 3rd ed., pp. 169–189.
//! \[2] Geartowns `src/audio/rf5c68.cpp:36–122,228–338`,
//! `rf5c68_inline.h:49–75` at c2fcd462.
//! \[3] `Marty_MiSTer` `rtl/chips/rf5c68/rf5c68.sv:135–308` at 06075787.
//!
//! The sources were read for behaviour; no code is taken from them.

use top_state::Pod;

use crate::rf5c::{ADDRESS_MASK, Model, Voices};
pub use crate::rf5c::{Channel, WAVE_BYTES};

/// Input clocks in one frame.
pub const FRAME_CLOCKS: u64 = 384;
/// Value of every wave RAM byte at power-on.
pub const WAVE_FILL: u8 = 0xff;
/// Bits of the sum that the converter does not get.
const CONVERTER_CUT: i32 = 0x3f;

const SILENT: Channel = Channel {
    env: 0,
    pan: 0,
    fd: 0,
    ls: 0,
    st: 0,
    addr: 0,
};

/// Registers and channel addresses of the chip. Wave RAM is the owner's.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct Rf5c68 {
    #[id(1)]
    channels: [Channel; 8],
    #[id(2)]
    on: bool,
    #[id(3)]
    bank: u8,
    #[id(4)]
    selected: u8,
    #[id(5)]
    off: u8,
}

impl Default for Rf5c68 {
    fn default() -> Self {
        Self::RESET
    }
}

impl Model for Rf5c68 {
    const JUMP_STEPS: bool = true;
    const STOP_REWINDS: bool = true;
}

impl Rf5c68 {
    /// The chip at power-on and after a reset.
    pub const RESET: Self = Self {
        channels: [SILENT; 8],
        on: false,
        bank: 0,
        selected: 0,
        off: 0xff,
    };

    fn voices(&mut self) -> Voices<'_> {
        Voices {
            channels: &mut self.channels,
            on: &mut self.on,
            bank: &mut self.bank,
            selected: &mut self.selected,
            off: &mut self.off,
        }
    }

    /// Whether the chip runs.
    #[must_use]
    pub const fn on(&self) -> bool {
        self.on
    }

    /// Channel behind registers 0 to 6, retained across bank selections.
    #[must_use]
    pub const fn selected_channel(&self) -> u8 {
        self.selected
    }

    /// Bank in the 4 KiB wave window, retained across channel selections.
    #[must_use]
    pub const fn wave_bank(&self) -> u8 {
        self.bank
    }

    /// Register 8, one bit per disabled channel, independent of global enable.
    #[must_use]
    pub const fn channel_off(&self) -> u8 {
        self.off
    }

    /// Registers and address of each channel.
    #[must_use]
    pub const fn channels(&self) -> &[Channel; 8] {
        &self.channels
    }

    /// Write one of the registers 0 to 8. Others do nothing.
    pub fn write_register(&mut self, register: u8, value: u8) {
        self.voices()
            .write_register::<Self>(usize::from(register), value);
    }

    /// Place in wave RAM behind an offset in the 4 KiB window.
    #[must_use]
    pub const fn window(&self, offset: u16) -> usize {
        (self.bank as usize) << 12 | (offset & 0xfff) as usize
    }

    /// Run one frame and give its output, left and right. `left` gets the
    /// number of each 4 KiB block of wave RAM that a channel leaves.
    ///
    /// # Panics
    /// `wave` is shorter than [`WAVE_BYTES`].
    pub fn frame(&mut self, wave: &[u8], left: impl FnMut(u32)) -> [i16; 2] {
        let mut sides = [Side::default(); 2];
        self.voices().frame::<Self>(
            wave,
            |_, c, sample| {
                for (side, pan) in sides.iter_mut().zip([c.pan & 15, c.pan >> 4]) {
                    side.add(sample, c.env, pan);
                }
            },
            left,
        );
        sides.map(Side::output)
    }

    /// Whether a sequence of accesses can lead to the state.
    #[must_use]
    pub fn valid(&self) -> bool {
        self.bank < 16
            && self.selected < 8
            && self.channels.iter().enumerate().all(|(n, c)| {
                let sounds = self.on && self.off & (1 << n) == 0;
                c.addr <= ADDRESS_MASK && (sounds || c.addr == u32::from(c.st) << 19)
            })
    }
}

/// Sum of one output side.
#[derive(Clone, Copy, Default)]
struct Side {
    total: i32,
    /// End of the range that the last overflow reached.
    limit: Option<i16>,
}

impl Side {
    fn add(&mut self, sample: u8, env: u8, pan: u8) {
        let level = (i32::from(sample & 0x7f) * i32::from(env) * i32::from(pan)) >> 5;
        self.total += if sample & 0x80 != 0 { level } else { -level };
        if self.total > i32::from(i16::MAX) {
            self.limit = Some(i16::MAX);
        } else if self.total < i32::from(i16::MIN) {
            self.limit = Some(i16::MIN);
        }
    }

    #[expect(
        clippy::cast_possible_truncation,
        reason = "without a limit the total was inside the range at every step"
    )]
    fn output(self) -> i16 {
        let level = self.limit.map_or(self.total, i32::from);
        (level & !CONVERTER_CUT) as i16
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use std::{vec, vec::Vec};

    use super::*;

    const CONTROL: u8 = 7;
    const SILENCE: u8 = 8;
    /// Loud samples, and a silent one.
    const UP: u8 = 0xfe;
    const DOWN: u8 = 0x7e;
    const ZERO: u8 = 0x80;

    struct Bench {
        chip: Rf5c68,
        wave: Vec<u8>,
        /// Blocks that channels left.
        left: Vec<u32>,
    }

    impl Bench {
        /// The chip runs with every channel silent.
        fn new() -> Self {
            let mut chip = Rf5c68::RESET;
            chip.write_register(CONTROL, 0x80);
            Self {
                chip,
                wave: vec![WAVE_FILL; WAVE_BYTES],
                left: Vec::new(),
            }
        }

        /// Registers of a channel: envelope, pan, step, loop, start page.
        fn channel(&mut self, n: u8, env: u8, pan: u8, step: u16, ls: u16, st: u8) {
            self.chip.write_register(CONTROL, 0xc0 | n);
            let [fdl, fdh] = step.to_le_bytes();
            let [lsl, lsh] = ls.to_le_bytes();
            for (register, value) in (0..).zip([env, pan, fdl, fdh, lsl, lsh, st]) {
                self.chip.write_register(register, value);
            }
        }

        fn frame(&mut self) -> [i16; 2] {
            let output = self.chip.frame(&self.wave, |block| self.left.push(block));
            assert!(self.chip.valid());
            output
        }

        fn address(&self, n: usize) -> u32 {
            self.chip.channels()[n].addr
        }
    }

    #[test]
    fn the_sign_is_applied_after_the_cut() {
        // Magnitude 1 at envelope 255 and pan 15 is 119.5, cut to 119.
        for (sample, envelope, pan, expected) in [
            (0x81, 255, 0xff, [64, 64]),
            (0x01, 255, 0xff, [-128, -128]),
            (0xfe, 255, 0x0f, [15040, 0]),
            (0x7e, 255, 0xf0, [0, -15104]),
            (0x7f, 255, 0xff, [-15232, -15232]),
            // 31 is cut to zero with either sign.
            (0x81, 31, 0x11, [0, 0]),
            (0x01, 31, 0x11, [0, 0]),
            (0x80, 255, 0xff, [0, 0]),
            (0x00, 255, 0xff, [0, 0]),
        ] {
            for n in 0..8 {
                let mut bench = Bench::new();
                bench.wave[0] = sample;
                bench.channel(n, envelope, pan, 0, 0, 0);
                bench.chip.write_register(SILENCE, !(1 << n));
                assert_eq!(bench.frame(), expected, "channel {n}, {sample:02x}");
            }
        }
    }

    #[test]
    fn envelope_and_pan_scale_the_sample() {
        let mut bench = Bench::new();
        bench.wave[0] = 0x80 | 64;
        bench.chip.write_register(SILENCE, 0xfe);
        for (envelope, pan, expected) in [
            (0, 0xff, [0, 0]),
            (128, 0x08, [2048, 0]),
            (128, 0x84, [1024, 2048]),
            (64, 0x84, [512, 1024]),
            (255, 0x1f, [7616, 448]),
        ] {
            bench.channel(0, envelope, pan, 0, 0, 0);
            assert_eq!(bench.frame(), expected, "{envelope} {pan:02x}");
        }
    }

    #[test]
    fn an_overflow_holds_the_limit() {
        // Three loud channels leave the range; later ones bring the sum back.
        let run = |samples: [u8; 8]| {
            let mut bench = Bench::new();
            for (n, sample) in (0..).zip(samples) {
                bench.wave[usize::from(n) << 8] = sample;
                bench.channel(n, 255, 0x0f, 0, 0, n);
            }
            bench.chip.write_register(SILENCE, 0);
            bench.frame()[0]
        };
        assert_eq!(run([UP; 8]), 0x7fc0);
        assert_eq!(run([DOWN; 8]), i16::MIN);
        assert_eq!(run([UP, UP, UP, DOWN, DOWN, DOWN, ZERO, ZERO]), 0x7fc0);
        assert_eq!(run([DOWN, DOWN, DOWN, UP, UP, UP, ZERO, ZERO]), i16::MIN);
        // The last overflow counts. A small third sample just passes the first
        // limit, which leaves room to pass the other one.
        assert_eq!(run([DOWN, DOWN, 0x17, UP, UP, UP, UP, UP]), 0x7fc0);
        assert_eq!(run([UP, UP, 0x97, DOWN, DOWN, DOWN, DOWN, DOWN]), i16::MIN);
        // The order matters: this sum never leaves the range.
        assert_eq!(run([UP, DOWN, UP, DOWN, UP, DOWN, ZERO, ZERO]), 0);
    }

    #[test]
    fn a_marker_jumps_and_steps_in_one_frame() {
        let mut bench = Bench::new();
        // One byte a frame: 0, 1, marker at 2, loop at 0x10.
        bench.wave[0] = 0x81;
        bench.wave[1] = 0x82;
        bench.wave[0x10] = 0x83;
        bench.wave[0x11] = 0x84;
        bench.channel(0, 255, 0x0f, 0x800, 0x10, 0);
        bench.chip.write_register(SILENCE, 0xfe);
        for (level, next) in [
            (64, 0x01),
            (192, 0x02),
            (320, 0x11),
            (448, 0x12),
            (320, 0x11),
        ] {
            assert_eq!(bench.frame(), [level, 0]);
            assert_eq!(bench.address(0), next << 11);
        }
    }

    #[test]
    fn a_marker_at_the_loop_address_is_silent() {
        let mut bench = Bench::new();
        bench.wave[0x21] = 0x90;
        bench.channel(0, 255, 0xff, 0x800, 0x20, 0);
        bench.chip.write_register(SILENCE, 0xfe);
        for _ in 0..3 {
            assert_eq!(bench.frame(), [0, 0]);
            assert_eq!(bench.address(0), 0x20 << 11);
        }
        // New data under the channel plays on.
        bench.wave[0x20] = 0x90;
        assert_ne!(bench.frame(), [0, 0]);
        assert_eq!(bench.address(0), 0x21 << 11);
    }

    #[test]
    fn an_address_wraps_and_skips_markers() {
        let mut bench = Bench::new();
        bench.wave.fill(0x80);
        bench.wave[0xff01] = 0xff;
        bench.channel(0, 255, 0xff, 0xffff, 0x1234, 0xff);
        bench.chip.write_register(SILENCE, 0xfe);
        let mut expected = 0xff00 << 11;
        for _ in 0..100 {
            bench.frame();
            expected = (expected + 0xffff) & ADDRESS_MASK;
            assert_eq!(bench.address(0), expected);
        }
    }

    #[test]
    fn a_step_into_another_block_leaves_the_first() {
        let mut bench = Bench::new();
        bench.wave.fill(0x80);
        let mut frames = 0;
        // Almost 32 bytes a frame, from the end of block 14 on.
        bench.channel(0, 0, 0, 0xffff, 0, 0xef);
        bench.chip.write_register(SILENCE, 0xfe);
        // The ends of the two blocks are 256 and 4352 bytes away.
        for (frame, blocks) in [(8, &[][..]), (9, &[14]), (136, &[14]), (137, &[14, 15])] {
            while frames < frame {
                bench.frame();
                frames += 1;
            }
            assert_eq!(bench.left, blocks, "{frame}");
        }
        assert!(bench.address(0) < 0x20 << 11);
        // Every channel reports for itself.
        bench.left.clear();
        for n in 0..8 {
            bench.channel(n, 0, 0, 0x800, 0, 0);
            bench.chip.write_register(CONTROL, 0x40);
        }
        bench.chip.write_register(CONTROL, 0x80);
        bench.chip.write_register(SILENCE, 0);
        for _ in 0..0xfff {
            bench.frame();
        }
        assert!(bench.left.is_empty());
        bench.frame();
        assert_eq!(bench.left, [0; 8]);
    }

    #[test]
    fn a_marker_leaves_a_block_from_its_last_byte_only() {
        // Place of the marker, loop address, blocks left in the jump.
        for (marker, ls, blocks) in [
            (0x1fff_u16, 0x0000, &[1][..]),
            (0x1fff, 0x1800, &[1]),
            (0x1ffe, 0x0000, &[]),
            (0x1000, 0x5000, &[]),
            // The step after the jump counts too.
            (0x1fff, 0x4fff, &[1, 4]),
            (0x1ffe, 0x4fff, &[4]),
            (0xffff, 0xffff, &[15]),
        ] {
            let mut bench = Bench::new();
            bench.wave.fill(0x80);
            bench.wave[usize::from(marker)] = 0xff;
            let [page, offset] = marker.to_be_bytes();
            bench.channel(0, 0, 0, 0x800, ls, page);
            bench.chip.write_register(SILENCE, 0xfe);
            for _ in 0..offset {
                bench.frame();
            }
            assert!(bench.left.is_empty());
            bench.frame();
            assert_eq!(bench.left, blocks, "{marker:04x} {ls:04x}");
        }
        // A channel that waits on such a marker leaves the block in each frame.
        let mut bench = Bench::new();
        bench.channel(0, 0, 0, 0x800, 0x2fff, 0x20);
        bench.chip.write_register(SILENCE, 0xfe);
        for _ in 0..4 {
            bench.frame();
        }
        assert_eq!(bench.left, [2; 3]);
    }

    #[test]
    fn a_silent_channel_waits_at_its_start() {
        let mut bench = Bench::new();
        bench.wave.fill(0x81);
        bench.channel(0, 255, 0xff, 0x800, 0, 0x12);
        assert_eq!(bench.address(0), 0x1200 << 11);
        bench.chip.write_register(SILENCE, 0xfe);
        bench.frame();
        // A new start page leaves a sounding channel alone.
        bench.chip.write_register(6, 0x34);
        assert_eq!(bench.address(0), 0x1201 << 11);
        bench.chip.write_register(SILENCE, 0xfe);
        assert_eq!(bench.address(0), 0x1201 << 11);
        bench.chip.write_register(SILENCE, 0xff);
        assert_eq!(bench.address(0), 0x3400 << 11);
        assert_eq!(bench.frame(), [0, 0]);
    }

    #[test]
    fn a_stopped_chip_holds_the_channels_at_their_start() {
        let mut bench = Bench::new();
        bench.wave.fill(0x81);
        bench.channel(0, 255, 0xff, 0x800, 0, 0x12);
        bench.chip.write_register(SILENCE, 0xfe);
        bench.frame();
        bench.chip.write_register(CONTROL, 0x40);
        assert_eq!(bench.address(0), 0x1200 << 11);
        assert_eq!(bench.frame(), [0, 0]);
        assert_eq!(bench.address(0), 0x1200 << 11);
        // The start page moves the channel, though its silence bit is clear.
        bench.chip.write_register(6, 0x56);
        assert_eq!(bench.address(0), 0x5600 << 11);
        bench.chip.write_register(CONTROL, 0xc0);
        assert_ne!(bench.frame(), [0, 0]);
        assert_eq!(bench.address(0), 0x5601 << 11);
    }

    #[test]
    fn the_control_register_selects_a_channel_or_a_bank() {
        let mut chip = Rf5c68::RESET;
        chip.write_register(CONTROL, 0x8a);
        assert_eq!(chip.window(0x0123), 0xa123);
        chip.write_register(CONTROL, 0xc5);
        assert_eq!(chip.window(0x1fff), 0xafff);
        chip.write_register(0, 0x77);
        for (n, channel) in chip.channels().iter().enumerate() {
            assert_eq!(channel.env, if n == 5 { 0x77 } else { 0 });
        }
        let before = chip;
        for register in 9..=0xff {
            chip.write_register(register, 0x55);
        }
        assert_eq!(chip, before);
    }

    #[test]
    fn impossible_states_are_not_valid() {
        assert!(Rf5c68::RESET.valid());
        let bad = |change: fn(&mut Rf5c68)| {
            let mut chip = Rf5c68::RESET;
            change(&mut chip);
            assert!(!chip.valid());
        };
        bad(|chip| chip.bank = 16);
        bad(|chip| chip.selected = 8);
        bad(|chip| chip.channels[3].addr = 1);
        bad(|chip| {
            chip.on = true;
            chip.off = 0;
            chip.channels[7].addr = ADDRESS_MASK + 1;
        });
    }
}
