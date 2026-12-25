// SPDX-License-Identifier: MPL-2.0
//! Line and field counters, and the moments the control programs run.
//!
//! # Line map
//!
//! Lines are counted from the end of the previous field's active area, so
//! that a field starts with its vertical retrace. The datasheet gives the
//! parts of a field in lines, measured from the vertical sync. Official \[1]
//! tables 5-6 and 5-7:
//!
//! | Field | Sync to active (L) | Active (K) | Active to sync (M) | Total |
//! |---|---|---|---|---|
//! | 50 Hz | 26 | 280 | 6 | 312 |
//! | 50 Hz, interlace, odd | 26 | 280 | 6.5 | 312.5 |
//! | 50 Hz, interlace, even | 26.5 | 280 | 6 | 312.5 |
//! | 60 Hz | 18 | 240 | 4 | 262 |
//! | 60 Hz, interlace, odd | 18 | 240 | 4.5 | 262.5 |
//! | 60 Hz, interlace, even | 18.5 | 240 | 4 | 262.5 |
//!
//! With `ST` = 1 at 50 Hz, 20 lines move from the active part to each of the
//! two others.
//!
//! # Behaviour and quirks
//!
//! 1. **Whole lines.** Between two active areas lie M of one field and L of
//!    the next: 6 + 26 lines before an odd field and 6.5 + 26.5 before an
//!    even field at 50 Hz; 4 + 18 and 4.5 + 18.5 at 60 Hz. Counted this way
//!    an interlaced frame is 312 + 313 or 262 + 263 whole lines, and the half
//!    line only says where the vertical sync falls. Arithmetic on \[1].
//! 2. **Table erratum.** Table 5-7 prints M = 26.5 for the even field with
//!    `ST` = 1, which adds up to 313. The other columns and the 312.5 total
//!    give 26, used here.
//! 3. **ICA.** It runs during the lines of the vertical retrace, one
//!    instruction per 16 CLK and channel: 120 per line at 1920 CLK. The
//!    datasheet's example counts 22 lines * 1920 / 16 = 2640 fetches for a
//!    field. The DRAM slots give the same number (two longwords per 32-CLK
//!    period, `timing` quirk 5), and so does \[3]. The example's opening
//!    sentence speaks of five periods per access; that is not used
//!    ([U-4621]).
//! 4. **ICA enable.** Whether a channel runs its ICA is sampled at the start
//!    of the field, and clearing the enable stops it at the next line.
//!    Inferred; \[3] samples once.
//! 5. **DCA.** Each row of the line table runs between the end of the
//!    previous line and the start of the line it belongs to, so row 0 acts on
//!    the first active line. Green Book \[2] V.4.5.1. \[3] differs: it runs
//!    row 0 after the first active line. The Green Book is followed. The
//!    fetches come one refresh period after the display fetches of the
//!    previous line, \[1] figure 4-2, so a line is counted from the end of
//!    the picture part before it.
//! 6. **DCA counter.** The address counter is loaded from the DCA pointer
//!    when the first active line starts, and moves by 64 bytes per line
//!    whatever the row fetched. "Reload DCP and stop" loads register and
//!    counter, with no step on that line. Official \[1] §5.4.
//! 7. **Parity.** `PA` changes at the start of the field as counted here, in
//!    both scan modes. The parity must be the new one when the ICA starts,
//!    because it selects the start address. That it also alternates without
//!    interlace is taken from \[3]; medium confidence.
//! 8. **Status.** `DA` is high from the start of the first active line to the
//!    end of the last, horizontal retrace included. The clock of each edge is
//!    [U-4620].
//! 9. **Format changes.** A write to `DCR1` or `CSR1W` that changes the
//!    format acts on the running counters at once. Not documented
//!    ([U-4620]).
//! 10. **Reset.** The counters restart at an even field. Inferred from
//!     `PA` = 0 after reset in \[3].
//!
//! # Known unknowns
//!
//! - [U-4620]: clock of the status edges and of each fetch inside the line.
//! - [U-4621]: clocks per instruction when the retrace is shared with the
//!   processor.
//!
//! # References
//!
//! - \[1] Motorola, *MCD212 Video Decoder and System Controller*, MCD212/D
//!   rev 0, 1995, §5.3 (tables 5-5 to 5-7), §5.4 (tables 5-8 to 5-12), §9.
//! - \[2] *CD-i Full Functional Specification* (Green Book), V.4.5.1.
//! - \[3] MAME at commit `6d6de13e5f38`, `src/mame/philips/mcd212.cpp:314`
//!   (ICA), `:383` (DCA), `:996` (field start), `:1026` (line).
//!
//! [U-4620]: ../../../docs/unknowns/U-4620-cdi-mcd212-fetch-positions.md
//! [U-4621]: ../../../docs/unknowns/U-4621-cdi-mcd212-instruction-cost.md

use crate::Mcd212;
use crate::program::{
    Area, CursorControl, DCA_BYTES_PER_LINE, INSTRUCTION_BYTES, Instruction, POINTER_MASK,
};
use crate::regs::Channel;
use crate::timing::{CLK_PER_LINE_30, LINES_PER_FIELD_50HZ, Raster};
use top_state::pod_struct;

/// ICA start of channel 1 and channel 2.
pub const ICA_START: [u32; 2] = [0x00_0400, 0x20_0400];
/// Added to the ICA start in the even field of an interlaced frame.
pub const ICA_EVEN_FIELD_OFFSET: u32 = 4;
/// Quirk 3.
pub const CLK_PER_ICA_INSTRUCTION: u32 = 16;

/// Order in which the channels are served on one line. Channel 1 comes last
/// so that its load of a shared register wins (`program`, quirk 8).
const SERVICE_ORDER: [Channel; 2] = [Channel::Two, Channel::One];

/// Saved position of the raster and of the control program fetches. Arrays
/// are indexed channel 1 first.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Beam {
    /// CLK periods since the start of the line.
    clk: u32,
    /// Line of the field, 0 being the first line of the vertical retrace.
    line: u32,
    /// `PA`.
    odd_field: bool,
    /// The ICA of the channel has not stopped in this field.
    ica_running: [bool; 2],
    ica_address: [u32; 2],
    dca_address: [u32; 2],
    /// Display address counters.
    video_address: [u32; 2],
    /// Control instructions fetched on this line.
    instructions: [u8; 2],
}

pod_struct!(Beam {
    1 => clk: u32,
    2 => line: u32,
    3 => odd_field: bool,
    4 => ica_running: [bool; 2],
    5 => ica_address: [u32; 2],
    6 => dca_address: [u32; 2],
    7 => video_address: [u32; 2],
    8 => instructions: [u8; 2],
});

impl Beam {
    /// Quirk 10.
    pub(crate) const START: Self = Self {
        clk: 0,
        line: 0,
        odd_field: false,
        ica_running: [false; 2],
        ica_address: ICA_START,
        dca_address: [0; 2],
        video_address: [0; 2],
        instructions: [0; 2],
    };

    /// `PA`.
    pub(crate) const fn odd_field(&self) -> bool {
        self.odd_field
    }

    /// CLK periods since the start of the line.
    pub(crate) const fn clk(&self) -> u32 {
        self.clk
    }

    /// Control instructions `channel` fetched on this line.
    pub(crate) fn instructions(&self, channel: Channel) -> u32 {
        u32::from(self.instructions[channel.index()])
    }

    pub(crate) const fn video_address(&self) -> [u32; 2] {
        self.video_address
    }

    pub(crate) const fn set_video_address(&mut self, addresses: [u32; 2]) {
        self.video_address = addresses;
    }

    /// A control instruction reloads the counter of one channel.
    pub(crate) const fn reload_video(&mut self, channel: Channel, address: u32) {
        self.video_address[channel.index()] = address;
    }

    /// Bounds of a position any format can produce.
    pub(crate) fn is_valid(&self) -> bool {
        self.clk < CLK_PER_LINE_30
            && self.line <= LINES_PER_FIELD_50HZ
            && self
                .ica_address
                .iter()
                .chain(&self.dca_address)
                .all(|&address| address & !(POINTER_MASK & !3) == 0)
            && self
                .video_address
                .iter()
                .all(|&address| address <= POINTER_MASK)
            && self
                .instructions
                .iter()
                .all(|&count| u32::from(count) <= CLK_PER_LINE_30 / CLK_PER_ICA_INSTRUCTION)
    }
}

/// What a line of the raster shows.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Line {
    /// Vertical retrace. The first line of it starts the field.
    Retrace { field_start: bool },
    /// Active line, 0 being the topmost shown.
    Active(u32),
}

/// Classifies a line number of a field of the given format and parity.
const fn classify(raster: Raster, odd_field: bool, line: u32) -> Line {
    match line.checked_sub(raster.retrace_lines(odd_field)) {
        Some(active) => Line::Active(active),
        None => Line::Retrace {
            field_start: line == 0,
        },
    }
}

impl Mcd212 {
    /// The line being scanned.
    #[must_use]
    pub const fn line(&self) -> Line {
        let beam = &self.state.beam;
        classify(self.raster(), beam.odd_field, beam.line)
    }

    /// CLK periods until the next line starts. Never zero.
    #[must_use]
    pub const fn clk_to_line(&self) -> u32 {
        let left = self
            .raster()
            .clk_per_line()
            .saturating_sub(self.state.beam.clk);
        // A change to the shorter line past its end: the line ends now.
        if left == 0 { 1 } else { left }
    }

    /// CLK periods until the next field starts, if the format stays as it is.
    /// Never zero.
    #[must_use]
    pub const fn clk_to_field(&self) -> u32 {
        let raster = self.raster();
        let beam = &self.state.beam;
        let after = raster
            .lines_in_field(beam.odd_field)
            .saturating_sub(beam.line + 1);
        self.clk_to_line() + after * raster.clk_per_line()
    }

    /// Length of the field after this one in the format of now, in whole
    /// lines (quirk 1).
    #[must_use]
    pub const fn clk_in_next_field(&self) -> u32 {
        let raster = self.raster();
        raster.lines_in_field(!self.state.beam.odd_field) * raster.clk_per_line()
    }

    /// Moves the raster by `clk` periods, which must not pass the start of
    /// the next line ([`Self::clk_to_line`]).
    ///
    /// When a line starts, the control program instructions that belong to it
    /// run, reading longwords with `fetch(channel, address)`, and the line is
    /// returned with every register ready for its first pixel. A channel
    /// reads only its own DRAM bank; the address is the full 22-bit pointer.
    ///
    /// # Panics
    ///
    /// When `clk` passes the start of the next line.
    pub fn advance<F: FnMut(Channel, u32) -> u32>(&mut self, clk: u32, fetch: F) -> Option<Line> {
        let left = self.clk_to_line();
        assert!(clk <= left, "the raster moves one line at a time");
        if clk < left {
            self.state.beam.clk += clk;
            return None;
        }
        Some(self.start_line(fetch))
    }

    fn start_line<F: FnMut(Channel, u32) -> u32>(&mut self, mut fetch: F) -> Line {
        let raster = self.raster();
        let beam = &mut self.state.beam;
        beam.clk = 0;
        beam.instructions = [0; 2];
        beam.line += 1;
        if beam.line >= raster.lines_in_field(beam.odd_field) {
            beam.line = 0;
            beam.odd_field = !beam.odd_field;
        }
        let line = self.line();
        match line {
            Line::Retrace { field_start } => {
                if field_start {
                    let control = CursorControl::from_parameter(self.state.cursor_control);
                    self.state.blink.step(control);
                    self.start_ica(raster);
                }
                self.run_ica(raster, &mut fetch);
            }
            Line::Active(row) => {
                for channel in SERVICE_ORDER {
                    if row == 0 {
                        let registers = *self.state.channel(channel);
                        let beam = &mut self.state.beam;
                        beam.dca_address[channel.index()] = registers.dca_pointer();
                        beam.video_address[channel.index()] = registers.video_start();
                    }
                    if self.dca_enabled(channel) {
                        self.run_dca(channel, raster, &mut fetch);
                    }
                }
            }
        }
        line
    }

    fn start_ica(&mut self, raster: Raster) {
        let second = raster.sm && !self.state.beam.odd_field;
        let offset = if second { ICA_EVEN_FIELD_OFFSET } else { 0 };
        for channel in SERVICE_ORDER {
            let index = channel.index();
            self.state.beam.ica_running[index] = self.ica_enabled(channel);
            self.state.beam.ica_address[index] = ICA_START[index] + offset;
        }
    }

    /// The ICA instructions of one retrace line, the channels in turn.
    fn run_ica<F: FnMut(Channel, u32) -> u32>(&mut self, raster: Raster, fetch: &mut F) {
        for channel in SERVICE_ORDER {
            self.state.beam.ica_running[channel.index()] &= self.ica_enabled(channel);
        }
        for _ in 0..raster.clk_per_line() / CLK_PER_ICA_INSTRUCTION {
            if self.state.beam.ica_running == [false; 2] {
                return;
            }
            for channel in SERVICE_ORDER {
                let index = channel.index();
                if !self.state.beam.ica_running[index] {
                    continue;
                }
                let address = self.state.beam.ica_address[index];
                let word = fetch(channel, address);
                let instruction = self.execute(channel, Area::Ica, word);
                self.state.beam.instructions[index] += 1;
                self.state.beam.ica_running[index] = !instruction.stops();
                self.state.beam.ica_address[index] = match instruction {
                    // Bits 1-0 are not part of an instruction address; the
                    // datasheet requires bit 2 clear as well (U-4624).
                    Instruction::IcaJump { address } => address & !3,
                    _ => next(address, INSTRUCTION_BYTES),
                };
            }
        }
    }

    /// One row of the DCA of one channel.
    fn run_dca<F: FnMut(Channel, u32) -> u32>(
        &mut self,
        channel: Channel,
        raster: Raster,
        fetch: &mut F,
    ) {
        let row = self.state.beam.dca_address[channel.index()];
        let mut following = next(row, DCA_BYTES_PER_LINE);
        for index in 0..raster.dca_instructions() {
            let word = fetch(channel, next(row, index * INSTRUCTION_BYTES));
            let instruction = self.execute(channel, Area::Dca, word);
            self.state.beam.instructions[channel.index()] += 1;
            if let Instruction::ReloadDcp { address, .. } = instruction {
                following = address & !3;
            }
            if instruction.stops() {
                break;
            }
        }
        self.state.beam.dca_address[channel.index()] = following;
    }
}

/// Steps a 22-bit pointer.
const fn next(address: u32, bytes: u32) -> u32 {
    address.wrapping_add(bytes) & POINTER_MASK
}
