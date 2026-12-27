// SPDX-License-Identifier: MPL-2.0
//! Fairchild Channel F console board: ports, video and tone circuits.
//!
//! # Used in
//!
//! Fairchild Video Entertainment System / Channel F (1976, first board),
//! Channel F System II (second board) and the PAL consoles built on the two
//! boards. Only the first NTSC board is described by a schematic we could
//! read; the other timings follow the reference (U-4080).
//!
//! # Overview
//!
//! One 3850 CPU, two 3851 program storage units with the 2 KiB firmware
//! (`top-f8`), a 128×64 frame buffer of 2 bits per cell made of four 4096×1
//! dynamic RAMs and discrete counters, a tone multiplexer fed by the
//! vertical counter, four front-panel buttons and two hand controllers of
//! eight switches each. The only RAM a program can read is the CPU's
//! scratchpad. No video signal reaches the CPU and the board wires no
//! interrupt source: programs time themselves with loops. \[1]\[2]\[3]
//!
//! Clocks, first NTSC board \[2] (official for the circuit, derived for the
//! figures): crystal 315/88 MHz; CPU clock = crystal / 2; dot clock =
//! crystal × 4/7; 128 dots = 112 CPU clocks per scanline; 4 scanlines per
//! row; 66 rows = 264 scanlines = 29,568 CPU clocks per frame, about
//! 60.53 Hz. [`Timing::FIRST_NTSC`] holds them on the kernel's grid of 45
//! ticks per crystal period (ADR-0049 §2).
//!
//! System II uses the same NTSC rates. Both PAL profiles use a 2 MHz
//! processor and 256 half-dots at 4 MHz per line, hence 128 CPU clocks.
//! Five lines repeat each row. Line 311 ends the frame after only two
//! lines of row 62. These are the reference timings (single-source, MAME
//! \[10], U-4080). The competing second PAL rate is discussed in U-4080.
//! Reusing the first board's tone logic is a modelling choice. Neither the
//! physical crystals nor the custom chips' tone taps are established.
//!
//! # Register / port map
//!
//! ```text
//! Port  Chip        Write (program terms)             Read
//! 0     CPU         bit 5 write strobe                bits 3..0 buttons START HOLD MODE TIME
//!                   bit 6 controller buffers off      bits 7 and 4 not connected
//! 1     CPU         bits 7..6 cell colour             right hand controller
//! 4     first PSU   bits 6..0 column, complemented    left hand controller
//! 5     first PSU   bits 5..0 row, complemented       nothing connected
//!                   bits 7..6 tone select
//!
//! Controller bit  7     6     5      4       3        2     1     0
//!                 push  pull  twist  twist   forward  back  left  right
//!                             cw     ccw
//!
//! Cell colour     00 green   01 red   10 blue   11 background
//! Tone select     00 silence 01 row bit 1   10 row bit 2   11 row bits 3 AND 5
//! ```
//!
//! Sources: \[2] sheets 1 and 2 (official), \[4] `Port` and
//! `Reading_Controllers` (hardware wiki, in agreement).
//!
//! # Behaviour and quirks
//!
//! 1. The line rate is about 15,980 Hz, not the broadcast 15,734 Hz, and the
//!    frame has 264 lines without interlace. \[2] (derived); \[1] says "every
//!    63 microseconds" for a line and 65 rows, where the schematic decodes
//!    the counter reset at 66 (U-4083).
//! 2. Port pins carry the complement of the program's value and a read gives
//!    latch OR outside (see `top-f8`). A released switch asserts its bit, so
//!    a pressed switch reads 0. The program must write 0 to the bits it
//!    reads; port 1 bits 7 and 6 are shared between the colour latch and the
//!    right controller's pull and push switches. \[2]\[4]
//! 3. Port 0 bit 6 disables the controller buffers, but the right
//!    controller's bits 5 to 0 go through plain inverters and are never
//!    gated: the bit affects all eight left bits and only bits 7 and 6 of
//!    the right controller. \[2] sheet 1 (derived).
//! 4. Frame-buffer writes: the program latches colour, column and row, sets
//!    port 0 bit 5 and clears it. Clearing releases a sequencer that writes
//!    the cell at the next horizontal retrace: one cell per scanline, up to
//!    112 NTSC or 128 PAL CPU clocks later, with no busy flag. The latches must hold until
//!    then, and a second request made before the first landed replaces it.
//!    \[1] (official for one write per line), \[2] sheet 2 (derived), \[4]
//!    `Accessing_VRAM`. The exact phase and the lost-write rule are U-4082.
//! 5. The frame buffer cannot be read back. Each row's background comes from
//!    its cells in columns 125 and 126; on the black background every
//!    foreground colour shows white. About 102×58 cells are visible. \[1]\[4]
//!    Bit 1 of the two cells selects the background ([`video::Video::background`]);
//!    encoding and colour values are the references' \[6]\[7] (consensus, U-4081).
//! 6. Tone: the multiplexer output follows a row-counter tap ([`tone`]), so
//!    the two higher tones have one stretched phase per frame and the low
//!    tone is two pulses per frame. An RC stage lets the sound decay in
//!    about 50 ms unless the program rewrites the port. \[2] sheet 1
//!    (derived), \[4] `Outputting_Sound`. The decay restarts when the
//!    selection changes, not when the same tone is written again \[8]\[9]
//!    (consensus). [`tone::Envelope`] models it with one rate; the output
//!    filter is not modelled (U-4102).
//! 7. The cartridge connector has no address bus: data, the five ROMC lines,
//!    the two clocks, INT REQ and power. A cartridge is a set of F8 memory
//!    devices ([`slot::Cartridge`]): a row of 3851 chips ([`slot::PsuSet`])
//!    with or without a 1-bit RAM on two ports ([`ram_board::RamBoard`]), or
//!    a 3853 with ordinary memory behind it ([`smi_board::SmiBoard`]).
//!    [`board::Board`] walks the CPU, the two firmware chips and the
//!    cartridge in every machine cycle; its header has the order of events. Neither firmware chip has its
//!    interrupt pins wired; INT REQ comes only from the connector. \[2] sheet 1 (derived), \[4] `Pinouts`.
//!
//! # Known unknowns
//!
//! - U-4080 — Clocks and video timing of the second board and of both PAL generations.
//! - U-4081 — Row palette encoding and the colour values: the references' table, not measured.
//! - U-4082 — Write sequencer: the retrace phase in which the cell is written and what happens to overlapping requests.
//! - U-4083 — 65 or 66 rows per frame on the first NTSC board. Use 66.
//! - U-4084 — The data bus value when no device drives or several do, and the firmware chips' priority input. Undriven reads give `FF`.
//! - U-4100 — Port wiring of the 1-bit RAM boards. See [`ram_board`].
//! - U-4101 — The addresses that switch the light of the 3853 board. See [`smi_board`].
//! - U-4102 — The rate of the tone decay and what restarts it. See [`tone`].
//! - U-4103 — Memory contents at power-on. Cells start on the background colour, cartridge RAM with zeros.
//!
//! # References
//!
//! 1. US patent 4,095,791, detailed description,
//!    <https://patents.google.com/patent/US4095791A/en>.
//! 2. Console board schematic FVE100, drawing 06-9002-00 (1977), sheets 1
//!    and 2, community redraw hosted by the hardware wiki \[4].
//! 3. Fairchild, *F8 User's Guide*, 67095665 (1976),
//!    <https://archive.org/details/bitsavers_fairchildf_10195648>.
//! 4. Hardware wiki, <https://channelf.se/veswiki/>, pages `Port`,
//!    `Reading_Controllers`, `VRAM`, `Accessing_VRAM`, `Resolution`,
//!    `Outputting_Sound`.
//! 5. `TopEmu`, `docs/research/channelf/hardware.md` and `plan.md`.
//! 6. MAME at commit `43299ee947b34307404b8c726a19cefd1357d1ad`,
//!    `src/mame/fairchild/channelf_v.cpp:9` and `:46`, read for behaviour only.
//! 7. `BizHawk` at commit `b477505714cbfb0656f2022e3c904c007dbe2ab1`,
//!    `src/BizHawk.Emulation.Cores/Consoles/Fairchild/ChannelF/ChannelF.IVideoProvider.cs:13`,
//!    read for behaviour only.
//! 8. MAME at the commit of \[6], `src/mame/fairchild/channelf_a.cpp:62`,
//!    read for behaviour only.
//! 9. `BizHawk` at the commit of \[7], `ChannelF.ISoundProvider.cs:12`, read
//!    for behaviour only.
//! 10. MAME at the commit of \[6], `src/mame/fairchild/channelf.cpp:213-287`,
//!     CPU and raster configurations. See `docs/unknowns/U-4080-channelf-second-board-and-pal-timing.md`.

#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

extern crate alloc;

pub mod board;
pub mod cartridge;
pub mod ports;
pub mod ram_board;
pub mod slot;
pub mod smi_board;
pub mod timing;
pub mod tone;
pub mod video;

pub use timing::{Model, Timing};

/// The family machine tag for chunked state files.
pub const MACHINE_TAG: [u8; 4] = *b"CHNF";
