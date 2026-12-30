// SPDX-License-Identifier: MPL-2.0
//! # Mattel Intellivision machine
//!
//! ## Overview
//!
//! The machine joins the CP1610, the STIC, the board memories, the hand
//! controllers, the firmware images and a cartridge. The processor issues
//! one bus phase per machine cycle; the board keeps the shared address
//! latch, lets every device that decodes the address see the access, and
//! advances the frame position by one cycle. Hardware facts are in the
//! headers of `top-cp1610`, `top-stic` and `top-intv`; this crate holds
//! only the wiring.
//!
//! ## Wiring
//!
//! 1. **Read priority.** The STIC answers its own addresses first, then the
//!    console devices, then the cartridge; an address nobody answers reads
//!    the floating bus (`top-intv` note 3).
//! 2. **Writes reach every decoder.** A write is offered to the STIC, the
//!    console device and the cartridge alike, because each decodes the bus
//!    on its own. This is what makes the STIC write aliases at `$4000`,
//!    `$8000` and `$C000` visible to cartridges (`top-stic` address map).
//! 3. **Access windows.** STIC registers accept accesses only in the
//!    register window and the graphics memories only until the end of the
//!    graphics window (`top-stic` note 1, U-4300). Outside them a write is
//!    dropped, a register read returns what the STIC drives (`top-stic`
//!    note 10) and a graphics memory read the floating bus (U-4302).
//! 4. **Requests.** The STIC raises the maskable interrupt at the start of
//!    every frame and drops it in the INTAK cycle of the interrupt entry
//!    (ADR-0050 §4). A granted bus request stops the processor until the
//!    STIC ends it; the board copies the background words out of system RAM
//!    when the STIC asks for them (`top-stic` notes 1 and 4).
//! 5. **Vectors.** The board answers IAB with the reset address after a
//!    reset and with the interrupt address otherwise (`top-intv` note 1).
//! 6. **Cartridges and JLP.** A mapped cartridge answers from active JLP RAM
//!    and JLP registers first (when configured via `.cfg` `[vars]` `jlp`,
//!    `jlp_accel`, `jlp_flash`), then from mapped RAM, then from its ROM runs,
//!    the later entry first. A write of `$xA5p` to `$xFFF` selects page `p` of
//!    segment `x`; a segment without that page does not answer. JLP hardware
//!    semantics live in `top_intv::jlp`; its scalar state is saved as `IVJL`
//!    v1 at `[4, 1, 0, 0]` only when a JLP board is present, alongside its
//!    volatile RAM (`[4, 1, 0, 0]:1`) and durable flash (`[4, 1, 0, 0]:2`)
//!    blocks. A console soft reset resets JLP registers while preserving
//!    non-volatile flash (U-4315); power-cycling preserves flash as well. An
//!    Intellicart image answers through its own windows (`top-cart`, module
//!    `intv::rom`).
//! 7. **Kernel and saved state.** [`Intellivision`] composes the machine for
//!    `top-core`. NTSC consoles run on `DomainId::Md` (161,079,525 ticks/s,
//!    45 ticks per crystal period, 180 per machine cycle). PAL consoles run
//!    on the existing 16 MHz `DomainId::Lynx` grid (4 ticks per 4 MHz crystal
//!    period, 16 per 1 MHz machine cycle, 1,024 per line, 319,488 per 312-line
//!    frame; ADR-0050 §2, U-4305, U-4318). A cut is the start of any machine
//!    cycle, and a host target is rounded up to one. A state holds one scalar
//!    instance per unit on the paths of ADR-0050 §3 and the words a cartridge
//!    can change; the layouts are in `schemas/intv.lock` and
//!    `schemas/shared.lock`. Firmware and cartridge are launch media, named
//!    by hash. The picture is output and not state.
//! 8. **Sound chip.** It gets two input clocks per machine cycle. Its ports
//!    read the hand controllers while R7 makes them inputs, port A the right
//!    one. The console reset leaves it alone (U-4309).
//!
//! 9. **Picture.** One source, `SourceId::Stic`, with one code per pixel: the
//!    colour number in b3..b0 and [`BORDER`] outside the displayed area,
//!    whose last column is border. `top_stic::palette` has the colours. A
//!    line has [`LINE_CODES`] pixels: 13 of border, 159 displayed, 17 of
//!    border. A field delivers 240 lines, 24 of them border above and 24
//!    below (U-4314, U-4318). The displayed area ends where the STIC requests
//!    its interrupt, so the border below it is in the next frame of the STIC.
//!    A field therefore starts 24 lines after the interrupt with 22 blank
//!    lines on NTSC or 72 on PAL, which are not delivered, and power-on opens
//!    a short one. A border line and a line of a frame without a picture take
//!    the border colour that holds when the line ends. The lines of a card
//!    row are delivered when the STIC draws the row.
//! 10. **Sound.** The three outputs of the sound chip share one node, taken
//!     as a third of their sum (U-4303). That level is averaged over each
//!     interval of the 48 kHz grid that starts at power-on. The AY alone
//!     is unipolar. The open interval is saved.
//!
//! 11. **Intellivoice.** Optional pass-through unit (`BoardProfile::voice`),
//!     decoding `$0080` (SP0256-012 command/ready) and `$0081` (SPB640 64-decle
//!     FIFO/full/reset) ahead of the cartridge on reads and in parallel with it
//!     on writes. Its SP0256-012 produces 10 kHz samples from its 3.12 MHz
//!     crystal. Sample n takes effect at ceil(n × `ticks_per_second` / 10,000)
//!     ticks on the board's reference grid (161,079,525 on NTSC, 16,000,000
//!     on PAL), even between processor cycles (ADR-0050 §2). Each converter
//!     step adds 64 units before clamping to `±32 767` (U-4306). State is
//!     saved as `IVVO` v1 at
//!     `[6, 0, 0, 0]` and the shared `S256` v1 at `[6, 1, 0, 0]` only when
//!     attached, keeping launches without it bit-identical.
//! 12. **Debugger.** Module [`debug`] has the events and the stops.
//! 13. **ECS.** The optional expansion answers before the cartridge, with
//!     a second synchronous PSG, two controllers or one keyboard, RAM and
//!     three ROM windows (see `top_intv::ecs`). Its page latches, device
//!     and contacts are `IVEC` v2 at [5, 0, 0, 0]. Its RAM is block 1
//!     there and the second `AY38` is at [5, 1, 0, 0] (ADR-0050 §3).
//!     It can coexist with Intellivoice and JLP.
//! 14. **Open firmware.** [`Firmware::open`] fills the Executive and graphics
//!     ROM sockets with this project's own images ([`open_firmware`]) for
//!     homebrew that does not call the Executive. The board treats them like
//!     any other image, and a state is bound to them by hash (ADR-0050 §3).
//!
//! ## Provenance
//!
//! Written from the specifications in the three crates named above. No
//! emulator source, vendor source or firmware disassembly was consulted.

#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

mod board;
mod cartridge;
pub mod debug;
mod ecs;
mod machine;
mod output;
mod run;
mod state;
mod voice;

#[cfg(test)]
mod debug_tests;
#[cfg(test)]
mod open_firmware_tests;
#[cfg(test)]
mod tests;

pub use board::{Board, Firmware, FirmwareImage, LEFT, RIGHT, Units};
pub use cartridge::Cartridge;
pub use machine::Machine;
pub use output::{BORDER, FIELD_LINES, FIRST_RASTER, FieldTarget, LINE_CODES, first_raster};
pub use run::{Intellivision, IntellivisionExt, PowerOnError};
pub use state::{Parameters, Scalars};
pub use top_ay::AyChip;
pub use top_intv::{
    MACHINE_TAG,
    cartridge::{
        JLP_FLASH_ROW_WORDS, JLP_FLASH_ROWS_PER_SECTOR, JLP_FLASH_SECTOR_BYTES,
        JLP_FLASH_SECTOR_WORDS, JLP_MAX_FLASH_BYTES, JLP_MAX_FLASH_SECTORS, JlpConfig, JlpMode,
        MapDescription,
    },
    controller::{Action, Contacts, Key},
    ecs::{
        EcsInput, PSG_BASE as ECS_PSG_BASE, RAM_BYTES as ECS_RAM_BYTES, ROM_WORDS as ECS_ROM_WORDS,
    },
    jlp,
    memory::{SCRATCH_SIZE, SYSTEM_SIZE},
    open_firmware,
    profile::{
        BoardProfile, FIRMWARE, FirmwareIdentity, FirmwareRole, LaunchError, Model, VideoStandard,
    },
    psg,
};
pub use top_stic::{self as stic, GRAM_BYTES};
pub use voice::{Voice, speech_rom_from_images};

/// Base revision of the machine's timing and behaviour. The Intellivoice
/// configuration adds the speech clock edge. ECS launches use revision 4.
pub const BEHAVIOUR_EPOCH: u16 = 1;
