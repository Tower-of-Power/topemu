// SPDX-License-Identifier: MPL-2.0
//! Dreamcast machine: the assembly of ADR-0060.
//!
//! # Overview
//!
//! [`Machine`] joins the processor (`top-sh7750`) with the board (`top-dc`) and
//! gives every part its time. It runs with a disc or without, and with a
//! controller in any port. The chips carry their own specifications; the notes below cover
//! what only the assembly decides.
//!
//! The time is a tick of [`top_time::DcTimebase`]. The processor runs one part
//! of a step at a time. Everything else waits for the next tick at which it can
//! change something that the processor sees without asking, or for an access
//! that asks.
//!
//! | Module | Content |
//! |---|---|
//! | [`machine`] | the processor, the order inside a step, resets |
//! | `console` | the board with its memories, seen from the processor's bus |
//! | `schedule` | the ticks of the parts and the durations |
//! | `events` | what happens at a tick |
//! | `maple` | the exchange with a controller port |
//! | `disc` | the lid, the disc and its music |
//! | `output` | lines, fields and sound for the host |
//! | [`run`] | the machine on the kernel, host access at a cut |
//! | [`state`] | saved states |
//!
//! # Register / port map
//!
//! See `top_dc::map` for the board and `top_sh7750::chip` for the processor.
//!
//! # Behaviour and quirks
//!
//! 1. **Parts of a step.** Part `n` of a step starts `n` core clocks after the
//!    step, and its access takes effect at that moment. The next step starts
//!    when the clocks of the instruction are over, and not before the last
//!    part. (`choice`, U-5204)
//! 2. **An access to a device** first brings the board to its tick. Main memory,
//!    texture memory and the boot ROM hold nothing that a device changes on its
//!    own, so they do not. Neither do the two polls of `top_holly::poll`
//!    before the next event of the raster and the renders: the read of
//!    `SPG_STATUS` moves the raster alone, and the one of `SB_ISTNRM` nothing.
//!    The board gets the rest of the time at the next device access, the next
//!    event or the cut, which leaves the same state. With a journal of the
//!    traffic each of them is an access like any other.
//! 3. **One tick.** Events of one tick go in the order of ADR-0060 §4 item 5,
//!    the processor last. (`choice`, tie revision 1)
//! 4. **DMA and the processor** do not slow each other down (`choice`, U-5226,
//!    U-5244). No unit moves between the read and the write of TAS.B.
//! 5. **Sound.** The sound chip and its processor run one whole output sample
//!    at the end of its time. An access of the main processor in the middle of
//!    a sample sees the state from the end of the last one. (simplification,
//!    U-5253)
//! 6. **A render** reads its input and writes its pixels when it starts. Only
//!    the interrupts come later. (`choice`, U-5228, U-5241)
//! 7. **Maple.** A device answers when the request has been sent. The reply is
//!    in memory at that moment, and the transfer goes on after the time the
//!    reply takes. A port that does not answer gets its word when the time-out
//!    is over. The two patterns around a frame count no time. A controller
//!    reports its occupied expansion sockets (`0..2`) in the sender address of
//!    its replies and routes sub-device frames to any docked Visual Memory Unit
//!    (`MPL-05`, `MPL-06`, `MPL-07`, `ADR-0078`). (`choice`, U-5271)
//! 8. **Clock ratios.** The processor keeps the ratios 1, 1/2 and 1/4 of its
//!    core, bus and module clock, whatever FRQCR says. The standby modes act
//!    like sleep. (simplification)
//! 9. **A cut** at any core clock changes nothing: a run in two parts gives the
//!    same machine as a run in one. An event at the tick of the cut comes after
//!    the cut.
//! 10. **Reset.** The program's system reset puts the processor and the board
//!     back at the end of the part that asks for it. The memories, the clock and
//!     the controllers stay.
//! 11. **Saved states** hold everything at a cut but the boot ROM and the
//!     discs, whose hashes are in the identity, and the sound that the host has not taken. The profile
//!     is part of the identity too: another cable is another machine.
//! 12. **Picture.** A line goes to the host when it ends, with the registers and
//!     the frame buffer of that moment. It is the whole line: no colour during
//!     blanking, then the border and the picture in pixels of the frame buffer.
//!     A pixel that the end of its part cuts is shorter. Where a pixel buffer
//!     inside the chip would make an earlier change visible is not modelled.
//!     (simplification)
//! 13. **Fields.** Field 1 of an interlaced frame is the even one, because its
//!     first line is the first of the frame buffer. A reset ends the line and
//!     the field. A new pixel clock starts inside its period. (`choice`)
//! 14. **Sound.** The host gets 48,000 frames a second through the filter of
//!     `top_audio::CdResampler`. Frame `n` is the one at tick `n` of that grid.
//! 15. **A run** stops in front of an instruction that the processor crate does
//!     not have.
//! 16. **The disc.** The user opens the lid, changes the disc and closes the
//!     lid, each at a cut. A set can have several discs. The power
//!     switch and the system reset leave both alone, and the disc spins up
//!     again.
//! 17. **A frame that the host cannot read** stops the run at the last cut
//!     before the event that needs it. Another run tries again, and the machine
//!     goes on as if nothing had happened.
//! 18. **Music.** The drive puts a whole frame of 588 samples in a buffer, and
//!     the sound chip takes one for each of its own. Both run from one clock
//!     here. A pause is heard when the frame is over, and an open lid at once.
//!     (`choice`, U-5261)
//! 19. **Render jobs.** The tiles of a render are drawn from a frozen copy of
//!     the texture memory, by the executor of the run, and stored in the order
//!     of the region array. How many jobs there are and the order in which they
//!     end change nothing. (ADR-0068 §3.5)
//! 20. **Another renderer.** A Play run can bring a
//!     [`FrameRenderer`](top_pvr2::renderer::FrameRenderer), such as one on a
//!     graphics device. It gets the frozen copy of each frame, and the run waits
//!     until the frame is stored. It must store the bytes that the render jobs
//!     store. A frame that it declines goes to the jobs. The duration of a
//!     render does not depend on it, and the machine does not keep it. It also
//!     hears which lines of the frame buffer the display read, so that the host
//!     can show them in more detail. Nothing comes back from that.
//!     (ADR-0096, note of 2026-12-31)
//! 21. **The boot ROM during the drive's DMA.** The ROM shares the G1 bus with
//!     the drive, so an access on the bus reads 0 and raises an error
//!     (`official`, \[1] §2.6.3). An access that a cache holds does not go out
//!     on the bus (`official`, \[2] §4.3 and §4.4), so a fetch or a read that a
//!     cache covers gets the content of the ROM and raises nothing. That
//!     includes a 64-bit `FMOV`, which is two longword reads. The lines
//!     themselves are not modelled: an access that misses on the console counts
//!     as a hit here (`choice`, `top_sh7750::cache` quirk 7). The flash ROM
//!     keeps the rule of the bus for every access, because programs read it once
//!     and not in loops (`choice`).
//!
//! # Known unknowns
//!
//! - U-5287 — how the board wires the mode pins, and whether the processor's
//!   real-time clock has a crystal. It has none here, so its time stands still.
//! - U-5203 — the version register. It reads the value of the SH7750.
//! - U-5228, U-5226, U-5244, U-5261 and U-5271 — the durations in `schedule`.
//!
//! # References
//!
//! 1. Sega Enterprises, *Dreamcast / `Dev.Box` System Architecture*, developer
//!    documentation, 2 September 1999: §2.6 (DMA), §4.2 (G2 bus), §5.1 (Maple).
//! 2. Renesas, *SH7750, SH7750S, SH7750R Group User's Manual: Hardware*,
//!    R01UH0456EJ0702: §4 (caches), §10 (clocks), §13 (area settings), appendix C (mode
//!    pins) and appendix J (version registers).
//! 3. [ADR-0060](../../../docs/adr/0060-dreamcast-family.md).

#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

mod console;
mod disc;
mod events;
mod inspect;
pub mod machine;
mod maple;
mod output;
pub mod play;
pub mod run;
mod schedule;
pub mod state;

pub use machine::{BuildError, Halt, Machine, Setup, VmuError, VmuMount};
pub use play::{
    DcBlockRunner, DcFastBus, DcMachineSlot, DcPlayMemoryPolicy, DcPlayRunSummary, DcPlayRunner,
    dc_canonical_phys,
};
pub use run::{Dc, DcExt, HostError, PowerOnError};
pub use state::OTHER_VMU;
pub use top_aica::clock::Clock as BatteryClock;
pub use top_aica::{SLOTS as AICA_SLOTS, SampleFormat, filter::is_bypassed as filter_bypassed};
pub use top_arm::armv3::{Arm60Mode, ArmInstruction};
pub use top_dc::{Broadcast, Cable, ConsoleProfile, ConsoleRegion, Language, firmware, traffic};
pub use top_disc::{DiscSet, LidAction, LidError};
pub use top_maple::{
    ControllerCondition, Header as MapleHeader, VMU_FLASH_LEN, Vmu, VmuButtons,
    format_default_flash,
};
pub use top_pvr2::renderer::{Declined, Drawn, FrameRenderer, MAX_SCALE, RunJobs, ShownLine};
pub use top_sh7750::mmu::{
    Entry as Sh4TlbEntry, INSTRUCTION as SH4_ITLB_ENTRIES, UNIFIED as SH4_UTLB_ENTRIES,
};
pub use top_sh7750::peripherals::ccn as sh4_ccn;
pub use top_sh7750::play::{
    CompiledBlock, NativeBlocks, NativeCompile, NativeContext, NativeFailure, NativeHandle,
    NativeStats, NativeStatus, Sh4PlayConfig, Sh4PlayEngine,
};
pub use top_sh7750::regs::{Registers as Sh4Registers, fpscr as sh4_fpscr, sr as sh4_sr};
pub use top_state::file::{FillProfile, PowerOn};

/// Read-only access to the board's display list, the renderer's decoders and
/// its tile jobs.
pub mod graphics {
    pub use top_dc::graphics::snapshot;
    pub use top_holly::core_regs as reg;
    pub use top_pvr2::number::Real;
    pub use top_pvr2::params::Primitive;
    pub use top_pvr2::readout;
    pub use top_pvr2::scene::{
        ListPointer, ObjectEntry, Objects, Registers, Snapshot, SubPixel, TILE_PIXELS,
    };
    pub use top_pvr2::series::{Canvas, Series};
    pub use top_pvr2::texture::{PixelFormat, Texture, TextureControl, TspWord, palette_colour};
}

/// Behaviour of the machine as saved states see it. A change that a state
/// could notice is a new epoch.
pub const BEHAVIOUR_EPOCH: u16 = 15;
/// Machine tag of saved states (ADR-0060 §3).
pub const MACHINE_TAG: [u8; 4] = *b"DCST";
/// Order of events on one tick (ADR-0060 §4). A change is a new revision.
pub const TIE_REVISION: u16 = 1;
