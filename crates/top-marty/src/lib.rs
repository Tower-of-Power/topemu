// SPDX-License-Identifier: MPL-2.0
//! # Fujitsu FM Towns Marty, board logic
//!
//! Used in: FM Towns Marty, Marty 2, Car Marty.
//!
//! **Staged.** This crate is not a workspace member yet. It holds the clock
//! grid, the memory and I/O decoders and the firmware layout. The devices
//! arrive with the tickets of `docs/research/marty/plan.md`.
//!
//! # Overview
//!
//! The console is a reduced FM Towns computer: a 16 MHz 80386SX with 2 MiB of
//! memory, 512 KiB of video memory, a sprite engine that draws into video
//! memory, an FM chip, an eight-channel PCM chip, a CD-ROM drive, a floppy
//! drive and an IC card slot. The picture is always a television field. The
//! processor, the support chips and the FM chip are separate crates that know
//! nothing about this board.
//!
//! # Modules
//!
//! | Module | Content |
//! |---|---|
//! | [`clock`] | tick grid, periods, exact divider |
//! | [`map`] | physical memory map and its switches |
//! | [`port`] | owner of each I/O port |
//! | [`firmware`] | parts, packagings, digests |
//!
//! # Behaviour and quirks
//!
//! Numbers point to the research note \[1], which has the sources of each
//! claim. `FMT` and `Geartowns` are its keys \[2] and \[3]; they have one
//! author and count as one voice.
//!
//! 1. **Low memory.** Port `0404h` bit 7 clear shows the FM-R windows at
//!    `C0000h`-`EFFFFh`. Inside that view, `D0000h`-`D9FFFh` answers only when
//!    port `0480h` bit 0 is set, and `DA000h`-`EFFFFh` never does.
//!    `consensus` \[3]\[4].
//! 2. **System ROM window.** `F8000h` shows the last 32 KiB of the system ROM
//!    until port `0480h` bit 1 is set. `F0000h`-`F7FFFh` is always memory.
//!    `consensus` \[3]\[4].
//! 3. **Two battery-backed memories.** The settings memory is at `F40000h`,
//!    8 KiB, `consensus` \[2]\[4]; its first 2 KiB are also at the even ports
//!    from `3000h`, `single-source (FMT)`. The backup memory is at `F42000h`,
//!    24 KiB, on the console only, `single-source (Geartowns)`.
//! 4. **Backup protection.** Bits 1, 2 and 3 of port `0486h` stop writes to
//!    the first, second and third 8 KiB of the backup memory.
//!    `single-source (Geartowns)`.
//! 5. **Console addresses.** The operating system ROM is at `600000h` and the
//!    extension ROM at `680000h`; the 24-bit computers place the first at
//!    `E00000h`. `consensus` \[3]\[4]\[5].
//! 6. **Field.** Its period is 16 683 µs in every display mode that \[2]
//!    checks, `single-source (FMT)`. The clock of 270/11 MHz and the 262.5 lines
//!    of 1560 clocks are `inferred` from that period.
//! 7. **Open bus** reads as ones, in memory and on ports.
//!    `consensus` \[3]\[4].
//!
//! 8. **End of the extension ROM.** Nothing answers from `880000h`,
//!    `consensus` \[4]\[5]. Geartowns reads zeros there for 512 KiB more.
//! 9. **FM-R registers** answer at `CFF80h` in memory and at ports `FF80h` and
//!    up. `consensus` \[3]\[4].
//!
//! # Known unknowns
//!
//! - U-4711: memory expansion.
//! - U-4712: mirrors of the video memory views.
//! - U-4713: ports `0487h`, `0488h`, `0494h` and `0496h`.
//! - U-4714: extra hardware of the Car Marty.
//! - U-4716: which mask ROM digests belong to good dumps.
//! - U-4722: where the console shows the 20-dot font.
//!
//! # References
//!
//! 1. Project research, `docs/research/marty/README.md`.
//! 2. `fmtowns-tests`, commit `248c37a0`: `disc1-cpu-board/t12_memory.c`,
//!    `disc2-video/t21_sync.c`.
//! 3. Geartowns, commit `c2fcd462`: `system/memory.cpp`,
//!    `system/machine_profiles.h`, `system/system_control.cpp`,
//!    `system/io.cpp`.
//! 4. `Marty_MiSTer`, commit `06075787`: `rtl/mainboard/towns_memmap.sv`.
//! 5. MAME, commit `938df4c2`: `fujitsu/fmtowns.cpp`, console memory map and
//!    firmware digests.
//!
//! The sources were read for behaviour; no code is taken from them.

#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]
#![allow(
    clippy::cast_lossless,
    clippy::cast_possible_truncation,
    clippy::match_same_arms,
    clippy::struct_excessive_bools,
    reason = "address and register fields are fixed bit patterns"
)]

pub mod clock;
pub mod firmware;
pub mod map;
pub mod port;
