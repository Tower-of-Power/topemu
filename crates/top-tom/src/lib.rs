//! # Atari Jaguar Tom ASIC
//!
//! **Used in:** Atari Jaguar NTSC and PAL boards, including the host console
//! when the Jaguar CD add-on is attached. (official \[1])
//!
//! ## Overview
//!
//! Tom contains the Object Processor (OP), GPU, blitter, RAM and external bus
//! control, video timing and RGB output, and a programmable interrupt timer.
//! The OP composes one line-buffer segment from an object list in shared
//! memory while video scans out the other buffer. The system clock drives the
//! OP and PIT. The video clock drives scanout on the common board grid.
//! See `op.rs` for the object, line-buffer, raster and colour contracts.
//! (official \[1])
//!
//! ## Register map
//!
//! | CPU byte address | Function | Evidence |
//! |---|---|---|
//! | `F00000–F00003` | MEMCON1/2, R/W, memory interface and refresh | official \[1] |
//! | `F00004–F00059` | Raster counters, OP registers, video setup and PIT | official \[1] |
//! | `F000E0–F000E3` | INT1 pending/enable/clear, INT2 CPU interrupt resume | official \[1] |
//! | `F00400–F007FF` | Two CLUT windows | official \[1] |
//! | `F00800–F01D9F` | Fixed and selected line-buffer windows, with gaps | official \[1] |
//! | `F02100–F0211F`, `F03000–F03FFF` | GPU control window and 4 KiB local RAM | official \[1] |
//! | `F02200–F0229F` | Blitter registers | single-source (Virtual Jaguar) \[2] |
//!
//! ## Behaviour and quirks
//!
//! 1. Schedule system and video work independently on the same board grid
//!    (ADR-0035, S-JAG-SYS note 3). PCLK and VCLK use the same nominal
//!    frequency, 26,590,906 Hz (NTSC) or 26,593,900 Hz (PAL). Use the
//!    programmed halfline period, even when it differs from the reference's
//!    region-derived interval. (official \[1], single-source (Virtual Jaguar) \[3])
//! 2. INT1 writes replace enables in low bits 0–4 and clear pending sources
//!    where bits 8–12 are set. Reads return pending sources in low bits 0–4.
//!    In order these are video, GPU, OP stop, PIT and Jerry. CPU delivery is
//!    level 2 in the reference. An INT1 enable write can deliver an already
//!    pending source when its enable changes from 0 to 1. Rewriting an
//!    unchanged mask alone leaves the CPU request alone. Tom takes a Jerry
//!    edge only while the Jerry enable is set. A released disc game copies
//!    the pending bits into the enables and would otherwise start an
//!    interrupt storm from the CD unit's GPU service. (official \[1],
//!    single-source (Virtual Jaguar) \[2])
//!
//! ## Known unknowns
//!
//! See `op.rs` and the U-2835 through U-2841 entries in the unknowns index.
//!
//! ## References
//!
//! 1. Atari Corp., *Jaguar Technical Reference Manual*, revision 8,
//!    28 February 2001, pp. 4–8, 10–17, 26–28, 93–94. Copy hosted by
//!    [Mark Fixes Stuff](https://markfixesstuff.com/wp-content/uploads/2026/11/Atari-Jaguar-Technical-Reference-Manual-Rev-8.pdf).
//! 2. Virtual Jaguar libretro v3.16.0, `128e158ea460cdf0ff76b1341b7ff12f1bc6c78e`,
//!    [`src/tom/tom.c:608–660, 2183–2248, 2325–2356`](https://github.com/libretro/virtualjaguar-libretro/blob/128e158ea460cdf0ff76b1341b7ff12f1bc6c78e/src/tom/tom.c#L608-L660).
//! 3. Same revision, [`src/core/jaguar.h:60–63, 93–96`](https://github.com/libretro/virtualjaguar-libretro/blob/128e158ea460cdf0ff76b1341b7ff12f1bc6c78e/src/core/jaguar.h#L60-L96)
//!    and [`src/core/jaguar.c:1351–1354`](https://github.com/libretro/virtualjaguar-libretro/blob/128e158ea460cdf0ff76b1341b7ff12f1bc6c78e/src/core/jaguar.c#L1351-L1354).

#![no_std]
#![forbid(unsafe_code)]

pub mod blitter;
pub mod colour;
pub mod op;
pub mod raster;
