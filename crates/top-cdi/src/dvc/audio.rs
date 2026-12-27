// SPDX-License-Identifier: MPL-2.0
//! # Motorola GSC38GG307 and DSP56001 host interface
//!
//! ## Used in
//!
//! GMPEG and VMPEG Digital Video Cartridges. This is the VMPEG interface.
//!
//! ## Overview and register map
//!
//! The [cartridge register map](super) gives the word offsets from
//! `0xE03000`. The 45 kHz clock and the video timer are shared with the
//! cartridge. Stream delivery (G5) will supply the selected audio header,
//! decoded frame and transfer events. G7 determines when playback starts
//! and the input runs dry. Register writes alone produce no samples.
//!
//! ## Behaviour and quirks
//!
//! 1. **Two sets of flags.** `ADSR` reports decoder state. `AIOR` remembers
//!    events until read, including while masked. A decoded frame sets
//!    `UPD` in both and the first after a stop or underflow also sets `DEC`.
//!    Writing the stream selector immediately changes both stream reads.
//!    The next frame signals `CSU` once, even for a repeated selection.
//!    We keep that event until read as in \[1]. In \[2] a later frame
//!    can erase it. The ISO end marker sets `EOI` in both.
//! 2. **Commands.** Underflow stops playback and replaces `DEC` in status
//!    with `UNF`. Requesting DMA clears that status bit. Transfer completion
//!    drops bit 15 of `ADCR`. Stop clears playback and status, preserving
//!    interrupt events and the last header. Bit 1 reads back only \[1]\[2].
//! 3. **DSP writes.** The driver selects a host port with `DSPA`. Command
//!    `0x93` on CVR opens four TXL writes, one per mixer path in the order
//!    of cartridge quirk 3. A different CVR closes the sequence. Reset
//!    mutes both cross paths and passes left and right straight through.
//!    The ready bit reads high even with a different port selected \[1]\[2].
//!
//! ## Known unknowns
//!
//! - U-4682 covers the constants, unused bits and the DSP's role.
//! - U-4683 covers decoder buffering, including when a low queue hides
//!   `DEC` on a status read in \[1]. No queue is connected here.
//!
//! ## References
//!
//! Single source, low confidence. These models share one lineage.
//!
//! - \[1] MAME `6d6de13e5f38`, `src/devices/sound/gsc38gg307.h:12-17`,
//!   `:56-61`, `:72-82`, `gsc38gg307.cpp:104-148`, `:155-198`, `:273-289`,
//!   `:298-332`, `:360-383`, `:410-546`.
//! - \[2] `CDi_MiSTer` `5f4cc9efa645`, `rtl/vmpeg/vmpeg.sv:532-547`,
//!   `:818-857`, `:915-922`, `:940-997`, `rtl/vmpeg/fma/dsp_registers.sv:89-100`.

use top_state::pod_struct;

const END: u16 = 1;
const STREAM_CHANGE: u16 = 1 << 1;
const UPDATE: u16 = 1 << 2;
const UNDERFLOW: u16 = 1 << 3;
const DECODING: u16 = 1 << 4;
const POLL: u16 = 1 << 8;
const STATUS_BITS: u16 = END | UPDATE | UNDERFLOW | DECODING;
const DMA: u16 = 1 << 15;
const STOP: u16 = 1;
const DIRECT: [u8; 4] = [0, 0x80, 0x80, 0];

/// Audio register state in the cartridge's `CIDV` chunk.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Audio {
    command: u16,
    status: u16,
    pending: u16,
    enable: u16,
    vector: u16,
    stream: u8,
    selected: bool,
    clock_low: u16,
    header: u32,
    running: bool,
    port: u8,
    next_gain: u8,
    gains: [u8; 4],
}

pod_struct!(Audio {
    1 => command: u16,
    2 => status: u16,
    3 => pending: u16,
    4 => enable: u16,
    5 => vector: u16,
    6 => stream: u8,
    7 => selected: bool,
    8 => clock_low: u16,
    9 => header: u32,
    10 => running: bool,
    11 => port: u8,
    12 => next_gain: u8,
    13 => gains: [u8; 4],
});

impl Audio {
    pub(super) const RESET: Self = Self {
        command: 0,
        status: 0,
        pending: 0,
        enable: 0,
        vector: 0,
        stream: 0,
        selected: false,
        clock_low: 0,
        header: 0,
        running: false,
        port: 0,
        next_gain: 4,
        gains: DIRECT,
    };

    /// Audio stream number, low four bits of the system stream ID.
    #[must_use]
    pub const fn stream(&self) -> u8 {
        self.stream
    }

    /// Attenuation bytes in RR, LR, RL, LL order. Bit 7 mutes a path.
    #[must_use]
    pub const fn attenuation(&self) -> [u8; 4] {
        self.gains
    }

    /// Transfer request to the cartridge's DMA interface.
    #[must_use]
    pub const fn dma_requested(&self) -> bool {
        self.command & DMA != 0
    }

    /// End of the requested DMA block.
    pub fn finish_dma(&mut self) {
        self.command &= !DMA;
    }

    /// A frame header arrived in the selected elementary stream.
    pub fn frame_header(&mut self, header: u32) {
        self.header = header;
    }

    /// One frame of the selected stream decoded successfully.
    pub fn decoded_frame(&mut self) {
        if core::mem::take(&mut self.selected) {
            self.pending |= STREAM_CHANGE;
        }
        self.pending |= UPDATE | (DECODING & !self.status);
        self.status |= UPDATE | DECODING;
    }

    /// The first presentation time has arrived.
    pub fn start_playback(&mut self) {
        self.running = true;
    }

    /// The decoder has exhausted the stream while playing.
    pub fn underflow(&mut self) {
        self.running = false;
        self.status = (self.status & !DECODING) | UNDERFLOW;
        self.pending |= UNDERFLOW;
    }

    /// The system stream ended.
    pub fn end_of_stream(&mut self) {
        self.status |= END;
        self.pending |= END;
    }

    pub(super) fn poll(&mut self) {
        self.pending |= POLL;
    }

    pub(super) const fn interrupt(&self) -> bool {
        self.pending & self.enable != 0
    }

    pub(super) const fn vector(&self) -> u8 {
        self.vector.to_be_bytes()[1]
    }

    pub(super) fn read(&mut self, offset: u16, clocks: u64) -> u16 {
        match offset {
            0x00 => self.command,
            0x02 => 0x0200 | self.status,
            0x04 => 7,
            0x06 => 0x0900,
            0x08 | 0x0a => u16::from(self.stream),
            0x0c => self.vector,
            0x0e => 0x0042,
            0x10 => {
                let [.., a, b, c, d] = clocks.to_be_bytes();
                self.clock_low = u16::from_be_bytes([c, d]);
                u16::from_be_bytes([a, b])
            }
            0x12 => self.clock_low,
            0x14 => (self.header >> 16) as u16,
            0x16 => {
                let [.., high, low] = self.header.to_be_bytes();
                u16::from_be_bytes([high, low])
            }
            0x18 => u16::from(self.running),
            0x1a => core::mem::take(&mut self.pending),
            0x1c => self.enable,
            0x24 => 4,
            _ => 0,
        }
    }

    pub(super) fn write(&mut self, offset: u16, value: u16, lanes: u16) {
        let merge = |old: u16| (old & !lanes) | (value & lanes);
        let low = lanes & 0xff != 0;
        let byte = value.to_be_bytes()[1];
        match offset {
            0x00 => {
                self.command = merge(self.command);
                if value & lanes & DMA != 0 {
                    self.status &= !UNDERFLOW;
                }
                if value & lanes & STOP != 0 {
                    self.running = false;
                    self.status = 0;
                }
            }
            0x08 if low => {
                self.stream = byte & 15;
                self.selected = true;
            }
            0x0c => self.vector = merge(self.vector),
            0x1c => self.enable = merge(self.enable),
            0x22 if low => self.port = byte,
            0x24 if low => self.write_dsp(byte),
            _ => {}
        }
    }

    fn write_dsp(&mut self, byte: u8) {
        match self.port {
            1 => self.next_gain = if byte == 0x93 { 0 } else { 4 },
            7 if self.next_gain < 4 => {
                self.gains[usize::from(self.next_gain)] = byte;
                self.next_gain += 1;
            }
            _ => {}
        }
    }

    pub(super) fn valid(&self) -> bool {
        self.stream < 16
            && self.next_gain <= 4
            && self.status & !STATUS_BITS == 0
            && self.pending & !(STATUS_BITS | STREAM_CHANGE | POLL) == 0
            && (self.status & DECODING == 0 || self.status & UPDATE != 0)
    }

    pub(super) fn minimum_writes(&self) -> u8 {
        let dsp = if self.gains != DIRECT || (1..4).contains(&self.next_gain) {
            // Select CVR, arm, select TXL, supply at least one byte.
            4 + u8::from(self.port != 7)
        } else if self.next_gain == 0 {
            2 + u8::from(self.port != 1)
        } else {
            u8::from(self.port != 0)
        };
        dsp + u8::from(self.command != 0)
            + u8::from(self.stream != 0 || self.selected || self.pending & STREAM_CHANGE != 0)
            + u8::from(self.vector != 0)
            + u8::from(self.enable != 0)
    }
}

#[cfg(test)]
mod tests {
    use super::Audio;
    use crate::dvc::{DECODER_CLOCK, State, Target};

    fn audio(offset: u16) -> Target {
        Target::AudioRegister { offset }
    }

    #[test]
    fn audio_registers_reset_and_only_driven_lanes_change() {
        let mut cart = State::RESET;
        for (offset, expected) in [
            (0x00, 0),
            (0x02, 0x0200),
            (0x04, 7),
            (0x06, 0x0900),
            (0x0e, 0x0042),
            (0x18, 0),
            (0x1e, 0),
            (0x20, 0),
            (0x22, 0),
            (0x24, 4),
        ] {
            assert_eq!(cart.read_register(audio(offset), 0), Some(expected));
        }
        cart.write_register(audio(0x09), 0xabcd, 0x00ff, 0);
        cart.write_register(audio(0x08), 0xffff, 0xff00, 0);
        cart.write_register(audio(0x0a), 1, 0xffff, 0);
        assert_eq!(cart.audio.stream(), 13);
        assert_eq!(cart.read_register(audio(0x08), 0), Some(13));
        assert_eq!(cart.read_register(audio(0x0a), 0), Some(13));
        for offset in [0x00, 0x0c, 0x1c] {
            cart.write_register(audio(offset), 0x1212, 0xff00, 0);
            cart.write_register(audio(offset + 1), 0x3434, 0x00ff, 0);
            assert_eq!(cart.read_register(audio(offset), 0), Some(0x1234));
        }
        assert!(cart.is_valid());
        cart.register_writes = 3;
        assert!(!cart.is_valid());

        let mut absent = State::ABSENT;
        absent.write_register(audio(0), 0x8002, 0xffff, 0);
        assert_eq!(absent.read_register(audio(0), 0), None);
        assert_eq!(absent, State::ABSENT);
    }

    #[test]
    fn audio_clock_holds_the_low_word_across_both_wraps_and_restarts_at_reset() {
        let mut cart = State::RESET;
        let origin = 123;
        cart.reset(origin);
        let at = |count: u64| origin + count * DECODER_CLOCK;
        assert_eq!(cart.read_register(audio(0x12), at(50)), Some(0));
        for (wrap, before, after) in [(1_u64 << 16, 0, 1), (1 << 32, 0xffff, 0)] {
            assert_eq!(cart.read_register(audio(0x10), at(wrap) - 1), Some(before));
            assert_eq!(cart.read_register(audio(0x12), at(wrap)), Some(0xffff));
            assert_eq!(cart.read_register(audio(0x11), at(wrap + 9)), Some(after));
            assert_eq!(cart.read_register(audio(0x13), at(wrap + 10)), Some(9));
        }
        // Reset away from a wrap so both words differ from a free-running clock.
        let reset = at((1 << 32) + 0x1_2345);
        cart.reset(reset);
        assert_eq!(cart.read_register(audio(0x12), reset), Some(0));
        let sample = reset + 5 * DECODER_CLOCK;
        assert_eq!(cart.read_register(audio(0x10), sample), Some(0));
        assert_eq!(
            cart.read_register(audio(0x12), sample + DECODER_CLOCK),
            Some(5)
        );
    }

    #[test]
    fn stream_events_distinguish_sticky_status_from_read_to_clear_interrupts() {
        let mut cart = State::RESET;
        cart.write_register(audio(8), 3, 0xffff, 0);
        cart.audio.frame_header(0xfffd_b204);
        assert_eq!(cart.read_register(audio(0x14), 0), Some(0xfffd));
        assert_eq!(cart.read_register(audio(0x16), 0), Some(0xb204));
        assert_eq!(cart.read_register(audio(0x1a), 0), Some(0));
        cart.audio.decoded_frame();
        cart.audio.decoded_frame();
        assert!(!cart.interrupt());
        cart.write_register(audio(0x1c), 2, 0xffff, 0);
        assert!(cart.interrupt());
        assert_eq!(cart.read_register(audio(0x1a), 0), Some(0x16));
        assert!(!cart.interrupt());
        assert_eq!(cart.read_register(audio(2), 0), Some(0x0214));
        cart.audio.decoded_frame();
        assert_eq!(cart.read_register(audio(0x1a), 0), Some(4));
        cart.write_register(audio(8), 3, 0xffff, 0);
        cart.audio.decoded_frame();
        assert_eq!(cart.read_register(audio(0x1a), 0), Some(6));
        cart.audio.start_playback();
        assert_eq!(cart.read_register(audio(0x18), 0), Some(1));
        cart.audio.underflow();
        assert_eq!(cart.read_register(audio(0x18), 0), Some(0));
        assert_eq!(cart.read_register(audio(2), 0), Some(0x020c));

        // Transfer clears underflow in status only. Stopping does not
        // discard the events the handler has yet to collect.
        cart.write_register(audio(0), 0x8002, 0xffff, 0);
        assert!(cart.audio.dma_requested());
        assert_eq!(cart.read_register(audio(2), 0), Some(0x0204));
        cart.audio.finish_dma();
        assert_eq!(cart.read_register(audio(0), 0), Some(2));
        cart.audio.decoded_frame();
        cart.audio.start_playback();
        cart.audio.end_of_stream();
        assert_eq!(cart.read_register(audio(2), 0), Some(0x0215));
        cart.write_register(audio(1), 1, 0x00ff, 0);
        assert_eq!(cart.read_register(audio(2), 0), Some(0x0200));
        assert_eq!(cart.read_register(audio(0x18), 0), Some(0));
        assert_eq!(cart.read_register(audio(0x1b), 0), Some(0x1d));
        assert_eq!(cart.read_register(audio(0x1a), 0), Some(0));
        assert!(cart.is_valid());
    }

    #[test]
    fn dsp_command_arms_exactly_four_attenuation_writes() {
        let mut cart = State::RESET;
        let port = audio(0x22);
        let data = audio(0x24);
        cart.write_register(port, 7, 0xffff, 0);
        cart.write_register(data, 0xff, 0xffff, 0);
        assert_eq!(cart.audio.attenuation(), [0, 0x80, 0x80, 0]);
        for command in [0x93, 0x92] {
            cart.write_register(port, 1, 0xffff, 0);
            cart.write_register(data, command, 0xffff, 0);
        }
        cart.write_register(port, 7, 0xffff, 0);
        cart.write_register(data, 0xff, 0xffff, 0);
        assert_eq!(cart.audio.attenuation(), [0, 0x80, 0x80, 0]);
        cart.write_register(port, 1, 0xffff, 0);
        cart.write_register(data, 0x93, 0x00ff, 0);
        cart.write_register(port, 2, 0xffff, 0);
        assert_eq!(cart.read_register(data, 0), Some(4));
        cart.write_register(port, 7, 0xffff, 0);
        cart.write_register(data, 0xabcd, 0xff00, 0);
        for byte in [1, 0x82, 3, 4, 5] {
            cart.write_register(data, byte, 0x00ff, 0);
            assert!(cart.is_valid());
        }
        assert_eq!(cart.audio.attenuation(), [1, 0x82, 3, 4]);
        cart.reset(0);
        assert_eq!(cart.audio.attenuation(), [0, 0x80, 0x80, 0]);
    }

    #[test]
    fn corrupt_audio_state_rejects_reserved_flags_stream_and_dsp_index() {
        let mut cart = State::RESET;
        cart.register_writes = 64;
        for malformed in [
            Audio {
                stream: 16,
                ..Audio::RESET
            },
            Audio {
                next_gain: 5,
                ..Audio::RESET
            },
            Audio {
                status: 2,
                ..Audio::RESET
            },
            Audio {
                pending: 0x8000,
                ..Audio::RESET
            },
            Audio {
                status: 0x10,
                ..Audio::RESET
            },
        ] {
            cart.audio = malformed;
            assert!(!cart.is_valid());
        }
    }
}
