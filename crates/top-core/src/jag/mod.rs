//! Atari Jaguar system board (Tom, Jerry and MC68000).
//!
//! ## Used in
//!
//! Retail Atari Jaguar in NTSC and PAL configurations, with or without the
//! Jaguar CD expansion. An Alpine development system uses a Stubulator ROM
//! in the console firmware socket. Region and firmware identity are separate
//! inputs. Official for board roles, single-source for Alpine. \[1\] \[2\] \[8\]
//!
//! ## Overview
//!
//! Tom decodes the external bus and contains the GPU, Object Processor (OP),
//! blitter and video timing generator. Jerry contains the DSP, serial audio,
//! timers and peripheral interface. The MC68000 starts from console ROM and
//! configures the shared memory map. Jaguar CD attaches on the cartridge bus
//! and supplies its own expansion ROM and external serial clock. Official.
//! \[1\] \[2\] \[3\]
//!
//! ## Physical units
//!
//! ```text
//! Unit                          Code                         Attached to
//! Tom: raster, OP, blitter      top-tom + tom, op, blitter   Main bus
//! Tom: GPU                      top-jrisc + gpu              Main bus, own local bus
//! Jerry: audio, timers, pins    top-jerry + jerry            Main bus, DSP local bus
//! Jerry: DSP                    top-jrisc + jerry            Main bus, own local bus
//! MC68000                       top-m68000                   Main bus
//! Console board, ROMs, DRAM     board, bus, firmware         Every unit
//! Cartridge and its EEPROM      top-cart + cart              Cartridge bus, Jerry GPIO
//! CD unit: Butch, drive, NVM    top-butch + cdunit, drive, nvm   Cartridge bus, Jerry serial
//! Skunkboard cartridge          top-cart + cart              Cartridge bus
//! GameDrive cartridge           top-cart + cart              Cartridge bus, Jerry GPIO
//! Memory Track cartridge        nvm                          CD unit pass-through
//! Controllers and adapters      ports                        Joystick ports
//! Development upload            sideload                     Console board
//! ```
//!
//! The scheduler contact is confined to `machine`, `bus::arbiter` and
//! `debug`. Shared MC68000 start-up values still come from the Mega Drive
//! module.
//!
//! ## Memory and register map
//!
//! The addresses below are inclusive and apply after configuration with
//! ROMHI set. They describe board decode and the pinned reference's exposed
//! windows. Device-local decode applies inside each Tom and Jerry window.
//! Bus transfers and arbitration are specified in [#541]. Cartridge mappings,
//! containers, EEPROM and controller registers are specified in [#571].
//! Official for chip selects, single-source (Virtual Jaguar) for the exposed
//! windows where the references differ. \[1\] \[4\] \[6\]
//!
//! ```text
//! Address (hex)       MC68000 program/data         GPU and DSP external bus
//! 000000–1FFFFF       2 MiB shared DRAM            Same storage
//! 200000–7FFFFF       Unpopulated expansion        Reference read aliases only
//! 800000–DFFFFF       Cartridge / expansion       Same chip select
//!   800000–83FFFF     CD firmware (CD profile)     Same expansion ROM
//!   DFFF00–DFFFFF     Butch window (CD profile)    Same expansion registers
//! E00000–E1FFFF       Console ROM, 128 KiB          Same ROM
//! E20000–E3FFFF       Reference ROM aperture       Same aperture, see U-2801
//! F00000–F0FFFF       Tom (GPU, OP, video, blitter) Tom, including GPU local space
//! F10000–F1FFFF       Jerry (DSP, audio, I/O)       Jerry, including DSP local space
//! ```
//!
//! ```text
//! Address     Register    Access    Board-facing fields
//! F00000      MEMCON1     R/W       b0 ROMHI, b2:1 ROMWIDTH, first write ends reset map
//! F00002      MEMCON2     R/W       b1:0/b5:4 COLS0/1, b3:2/b7:6 DWIDTH0/1
//! F00028      VMODE       W         b11:9 PWIDTH (one less than pixel divisor)
//! F000E0      INT1        R/W       b4:0 pending (R) / enable (W), b12:8 clear (W)
//! F000E2      INT2        W         Resume normal bus priorities after IRQ service
//! F02114      G_CTRL      R/W       b0 GO, starts the GPU at G_PC (note 5)
//! F10020      JINTCTRL    R/W       b5:0 pending (R) / enable (W), b13:8 clear (W)
//! F1A150      SCLK        W         b7:0 internal serial clock divider
//! F1A154      SMODE       W         b0 INTERNAL selects Jerry as serial clock source
//! ```
//!
//! ## Behaviour and quirks
//!
//! 1. **Address and width decode.** Both external views use the low 24 address
//!    bits. The 68000 has a 16-bit big-endian bus and a longword uses two word
//!    transfers in address order. RISC local accesses are distinct from
//!    external accesses. MEMCON1 ROMWIDTH and MEMCON2 `DWIDTHn` select 8, 16, 32
//!    or 64 bits for encodings 0, 1, 2 and 3. `COLSn` encodes 256, 512, 1024 or
//!    2048 DRAM columns. These are bus configuration fields. The installed
//!    device still determines which addresses drive data. With ROMHI set,
//!    Tom's nominal DRAM0/DRAM1 selects start at `$000000`/`$400000` and
//!    ROM1/ROM0 at `$800000`/`$E00000`. With ROMHI clear, ROM0/ROM1
//!    start at `$000000`/`$200000` and DRAM1/DRAM0 at
//!    `$800000`/`$C00000`. The ASIC window moves with ROM0.
//!    Official for the select and width rules, consensus for the 24-bit
//!    external view. \[1\] \[4\] \[6\]
//!
//! 2. **Holes and reference differences.** Virtual Jaguar returns all ones in
//!    its generic unmapped read handlers and drops writes to unpopulated DRAM.
//!    Its 68000 data path treats `$200000–$7FFFFF` as unmapped, while external
//!    RISC reads of that range alias the low 2 MiB. MAME mirrors DRAM reads
//!    and writes across that range on both views. Follow the Virtual Jaguar
//!    split provisionally. MAME maps only 128 KiB of console ROM, whereas
//!    Virtual Jaguar exposes a 256 KiB storage aperture. That wider aperture
//!    is evidence of emulator decode. Physical ROM aliases and undriven
//!    lane values remain open (U-2800, U-2801). On a CD profile route the
//!    last 256 bytes of ROM1 through the Butch decoder per Virtual Jaguar.
//!    MAME explicitly maps only its first 64 bytes. Bare cartridge boards
//!    use ROM1 as their cartridge select. Single-source (Virtual Jaguar)
//!    where the views differ. \[1\] \[4\] \[6\]
//!
//! 3. **Clock domains.** NTSC PCLK and VCLK run at 26,590,906 Hz and PAL at
//!    26,593,900 Hz. The GPU and DSP use PCLK directly. The corresponding
//!    68000 rates are 13,295,453 Hz and 13,296,950 Hz, one CPU tick per two
//!    system ticks. The PAL CPU cell on p. 6 of the V10 reproduction
//!    disagrees with its stated divide-by-two and PAL master clock. Tom
//!    clocks a dot every `1 + VMODE.PWIDTH` VCLK ticks in either region.
//!    Jerry in internal mode uses `2 × (SCLK + 1)` system ticks per serial
//!    bit and 32 bit periods per stereo frame in 16-bit mode. Its first
//!    complete frame takes a full frame period after starting the divider
//!    (single-source, Virtual Jaguar). With CD supplying the clock, the
//!    sector cadence is 75/s at 1× and 150/s at 2×, or 588 32-bit transfers
//!    per sector. This gives external frame cadences of 44,100/s and
//!    88,200/s at 1× and 2× data respectively, with CD audio at 44,100 stereo
//!    frames/s. ADR-0035 puts the separate cadences and retained phases on
//!    one exact integer grid. Official for hardware dividers and nominal
//!    CD rates, with external wire timing under U-2867. \[1\] \[2\] \[3\] \[4\]
//!
//! 4. **Cold reset and overlay.** Reset starts with the 2 MiB ROM0 view
//!    repeated across the 16 MiB address space, including the ASIC register
//!    carve-out at offsets `$100000–$11FFFF`. The 68000 fetches initial
//!    supervisor SP and PC from the ROM at addresses 0 and 4. Those
//!    transactions leave DRAM intact. The first accepted MEMCON1 write
//!    ends the overlay and makes subsequent fetches use the configured
//!    selects. Under ROMHI=1 the ROM at `$E00000` remains available while
//!    low memory becomes DRAM. The reset ROM width comes from board straps.
//!    Official. Virtual Jaguar's retail cart reset seeds the first eight
//!    bytes of RAM from ROM to start the CPU and is weaker evidence for
//!    overlay behavior. \[1\] \[4\]
//!
//! 5. **GPU reset state, no lock modelled.** Reset stops the GPU with GO
//!    clear. From the first 68000 cycle the host reads and writes GPU
//!    registers and local RAM normally, and the OP and blitter may run
//!    as soon as the program enables or launches them. GO starts the GPU
//!    at `G_PC`, which resets to `$F03000`; there is no forced start
//!    address and no completion event. A cold start, a soft reset and a CD
//!    boot use this same state. No lock flag exists in the machine or in
//!    savestates. Consensus (Virtual Jaguar, MAME) for the stopped GPU and the
//!    absence of a lock, single-source (Virtual Jaguar) for the `G_PC` reset
//!    value; MAME never assigns one at reset. \[4\] \[6\] \[10\]
//!
//!    The manual describes a stricter machine: a LOCK bit set by reset
//!    leaves the GPU invisible to the 68000 except for GO, which executes
//!    from `$FF0008`, and disables the OP and blitter until requirements
//!    in the ROM are met. It states that the mechanism is not documented
//!    further. \[1\] No reference models it, so the difference on real
//!    boards stays in U-2806 and the first-cycle timing in U-2802.
//!    The choice does not touch cartridge acceptance: the console ROM still
//!    runs its own check on the emulated GPU and decides the result (note 6).
//!
//! 6. **Retail firmware and cartridge acceptance.** Start the selected
//!    console ROM from reset, and let it set memory and clocks, run the GPU
//!    bootstrap, initialize display and sound, and execute its own cartridge
//!    boot path. The familiar retail sequence shows the Jaguar mark and the
//!    Atari letters/cube with startup sound before normal cartridge
//!    handoff. The encrypted startup block belongs to the cartridge image.
//!    The running firmware uses the GPU to process and validate that block.
//!    Preserve the retail ROM's acceptance decision by executing the supplied
//!    ROM and cartridge on the emulated devices. A successful ordinary
//!    retail handoff runs the 68000 cartridge program, typically at
//!    `$802000`, in supervisor mode with SSP `$4000`. Both firmware
//!    revisions leave USP uninitialized. A failed cartridge check stays in
//!    firmware without handing control to the game. A red screen after the
//!    logo is a documented user-visible cart failure, while malformed layouts
//!    can stop earlier. The loader's file recognition and the guest's
//!    authentication result are separate. Single-source (Virtual Jaguar)
//!    for the reference handoff and early stop, single-source (Jaguar FAQ)
//!    for the red-screen report, project policy for real firmware execution.
//!    \[5\] \[7\] \[9\]
//!
//!    - **Series K.** The original retail image installs a RAM workspace
//!      and a small 68000 continuation without building a complete software
//!      exception vector table. Pin this revision for a stock Series K trace.
//!      Single-source (Virtual Jaguar). \[4\] \[5\]
//!    - **Model M.** The later retail image follows its own startup
//!      sequence through the same conventional supervisor-mode handoff.
//!      Virtual Jaguar documents a different boot workspace layout. Use
//!      the selected ROM's actual writes and interrupt schedule through the
//!      animation and into the cartridge. Exact per-revision timing and
//!      handoff residue are U-2803. Single-source (Virtual Jaguar). \[5\]
//!    - **Stubulator '93 / '94.** Select the matching development ROM at the
//!      console ROM position. The startup role is to initialize the console
//!      and provide the Alpine host debugger's memory-transfer and execution
//!      control endpoint. The two versions have distinct image identities.
//!      Revision-specific startup and debugger differences are U-2804.
//!      Single-source (Alpine description and Virtual Jaguar identity list).
//!      \[5\] \[8\]
//!
//! 7. **Interrupt route.** Tom latches video (VI compare), GPU, OP stop,
//!    Tom PIT and Jerry in INT1 bits 0–4 respectively. Jerry's external,
//!    DSP, timer 1, timer 2, UART and synchronous serial sources funnel
//!    through JINTCTRL to DINT, which Tom observes as a rising edge. Tom
//!    alone drives the console's level-2 68000 interrupt through IPL1.
//!    On level-2 acknowledge Tom supplies vector `$40` (vector table
//!    address `$000100`). INT1 pending bits are cleared by writes to
//!    their corresponding high-byte bits. End service with a write to INT2
//!    to restore bus priorities. Virtual Jaguar drops its CPU request on
//!    acknowledge, independently of the source latches. U-2805 tracks
//!    whether the pin reasserts when another enabled source is still pending.
//!    Official for source routing and software clear, consensus for the
//!    level and vector, single-source (Virtual Jaguar) for request release.
//!    \[1\] \[4\] \[6\]
//!
//! 8. **Firmware roles.** The catalogue identifies 128 KiB console ROM
//!    images by hash. Reference CRC32 values are `FB731AAA` (Series K),
//!    `AE25BDF5` (Model M), `E60277BB` (Stubulator '93) and `8D15DBC6`
//!    (Stubulator '94). Retail and developer Jaguar CD firmware are separate
//!    expansion ROM roles, in addition to the selected console ROM on a
//!    cold CD boot. Report an unresolved required role before reset, naming
//!    the missing console, development or CD firmware as applicable.
//!    An installed ROM reaching a guest error screen is a running machine
//!    with a firmware outcome. Project policy for required roles and
//!    reporting, single-source (Virtual Jaguar) for CRC identities. \[5\] \[9\]
//!
//! ## Known unknowns
//!
//! - U-2832 — Guest diagnostics for host GPU SRAM contention and USP
//!   provenance; see also U-2829 for DSP grant timing.
//!
//! - U-2800 — Board open-bus values and absent DRAM selects. Blocked on
//!   hardware. Probe undriven addresses from both masters after alternating
//!   known bus values, with byte, word and long reads.
//! - U-2801 — Physical console ROM mirrors beyond the confirmed 128 KiB
//!   window. Blocked on hardware. Compare ROM select and address strobes on
//!   K and M boards during reset and after MEMCON1 configuration.
//! - U-2802 — First eligible GPU, OP and blitter bus cycle after reset.
//!   Blocked on hardware. Observe the stock firmware's startup and first
//!   GPU, OP and blitter bus activity after reset.
//! - U-2803 — Retail revision timing and final handoff register state.
//!   Blocked on captures. Compare stock K and M with the same accepted
//!   cartridge in each region, recording video, audio and first game fetch.
//! - U-2804 — Stubulator startup and debugger changes. Compare reset-to-ready
//!   behavior and ordinary Alpine host commands on each stock development ROM.
//! - U-2805 — IPL1 timing across IACK and multiple pending sources. Blocked
//!   on hardware. Capture IPL1, FC lines and INT1/INT2 writes with two
//!   independent pending sources.
//! - U-2806 — Hardware reset lock described by the manual. The model has
//!   none (note 5). Blocked on hardware. Passively observe an ordinary stock
//!   startup and note the first host access to the GPU.
//!
//! ## References
//!
//! \[1\] Atari, [Jaguar Technical Reference Manual, Revision 8][trm], scan
//! hosted by Hill Software. Pp. 7–11 (bus and memory), 16–17 (INT1/INT2),
//! 59–62 (GPU control), 83–92 (Jerry), 113–125 (pins) and 133 (reset lock).
//!
//! \[2\] Atari, [Jaguar Technical Reference V10.0][v10], `SgM` Electrosoft
//! transcription hosted by Device.Report, pp. 6–8 (video and system clocks).
//!
//! \[3\] Atari, Jaguar CD-ROM developer manual (1995), via the Atari Jaguar
//! Developer Reference [hardware][cd] and [sector terminology][sectors]
//! transcriptions.
//!
//! \[4\] [Virtual Jaguar libretro v3.16.0][vj], commit
//! `128e158ea460cdf0ff76b1341b7ff12f1bc6c78e`.
//! `src/core/jaguar.h:58–61` (rates), `src/core/jaguar.c:89–97,464–482,
//! 582–602,626–654,1060–1124,1137–1155,1584–1592` (IRQ, decode and reset),
//! `src/tom/tom.c:610–647,2320–2357` (pending and enable),
//! `src/jerry/jerry.c:345–365,382–409` (serial timing).
//!
//! \[5\] [Virtual Jaguar libretro v3.16.0][vj], same pin.
//! `docs/bios.md:13–25,32–55,64–78`, `src/core/biosdb.c:20–23`.
//!
//! \[6\] [MAME Jaguar driver][mame], commit
//! `492ba87b59b1c76884736f05c209c36cf4d59270`.
//! `src/mame/atari/jaguar.cpp:1074–1086,1129–1141,1272–1297,1317–1330`
//! (console decode and CPU space).
//!
//! \[7\] Robert A. Jung, [Atari Jaguar FAQ][faq], Jaguar red-screen reports.
//!
//! \[8\] Glenn Bruner, [Alpine Development System][alpine], Stubulator role.
//!
//! \[9\] [M-JAG plan r2][plan], D3, D4 and D11.
//!
//! \[10\] GPU reset and host access. [Virtual Jaguar][vj], same pin as \[4\]:
//! `src/tom/gpu.c:1274–1300,1451–1560,1822–1900`. [MAME][mamecpu], same
//! commit as \[6\]: `src/devices/cpu/jaguar/jaguar.cpp:1518–1545` (GO)
//! and `src/mame/atari/jaguar.cpp:415–462,1074–1086` (GPU halted at reset,
//! ungated host map).
//!
//! [#541]: https://github.com/Tower-of-Power/topemu/issues/541
//! [#571]: https://github.com/Tower-of-Power/topemu/issues/571
//! [trm]: https://www.hillsoftware.com/files/atari/jaguar/jag_v8.pdf
//! [v10]: https://device.report/m/d954ae688fc4d2361ffae8bcf0c944b0f16674d5ab77460d7c17ba0d67391b53.pdf
//! [cd]: https://asterick.github.io/jag-docs/cdrom/hardware.html
//! [sectors]: https://asterick.github.io/jag-docs/cdrom/overview.html
//! [vj]: https://github.com/libretro/virtualjaguar-libretro/tree/128e158ea460cdf0ff76b1341b7ff12f1bc6c78e
//! [mame]: https://github.com/mamedev/mame/blob/492ba87b59b1c76884736f05c209c36cf4d59270/src/mame/atari/jaguar.cpp
//! [mamecpu]: https://github.com/mamedev/mame/blob/492ba87b59b1c76884736f05c209c36cf4d59270/src/devices/cpu/jaguar/jaguar.cpp
//! [faq]: https://www.atariage.com/Jaguar/faq/index.html?SystemID=JAGUAR
//! [alpine]: https://www.jagware.org/jag_uploads/dev/glenn_bruner_atarishowroom/alpine.htm
//! [plan]: https://plans.paulo.dev/p/m-jag-atari-jaguar-e-jaguar-cd-2da3dea0

pub mod bus;
pub mod cd_bios;
pub mod debug;
mod faults;
pub mod ports;

mod av;
mod blitter;
mod board;
mod cart;
mod cdunit;
mod device;
mod draw;
mod drive;
mod firmware;
mod gpu;
mod jerry;
mod machine;
mod nvm;
mod occupancy;
mod op;
mod open_boot;
mod open_cd;
mod options;
mod play;
mod save;
mod sideload;
mod stages;
mod state;
mod tom;

pub use cart::{Cartridge, CartridgeBoard, CartridgeFormat, CartridgeProfile};
pub use firmware::{Board, BootError, Console, Expansion, Firmware, Profile, Role};
pub use machine::{EPOCH as BEHAVIOUR_EPOCH, Jag, JagBootError, JagMachine};
pub use nvm::MemoryTrack;
pub use occupancy::{BUS_MASTERS, BusOccupancy, MasterOccupancy};
pub use open_boot::OPEN_BOOT_SHA1;
pub use open_cd::{OPEN_CD_SHA1, image as open_cd_image};
pub use options::{CdSpeed, ClockScale, ExecutionProfile, JagOptions};
pub use play::PLAY_BEHAVIOUR_EPOCH;
/// Version and turn length bound by the Play fingerprint.
pub const PLAY_SCHEDULE: (u32, u64) = (play::SCHEDULE_VERSION, play::TURN_CLOCKS);
#[cfg(feature = "jag-play-stats")]
pub use play::stats::{
    BatchStopStats, BlitterFallbackCount, BlitterFallbackStats, CpuFallbackStats, EdgeStats,
    OpFallbackStats, PlayFallbackStats,
};
pub use ports::{Controller, Pad};
pub use save::{SaveImage, SaveKind};
pub use sideload::{Executable, ExecutableFormat, MAX_EXECUTABLE_LEN, Sideload, SideloadError};
pub use state::{
    AUDIO_CHUNK, DEVICE_CHUNKS, JagFileTools, STATE_REQUIRES_EXACT, STATE_REQUIRES_OLDER_PLAY,
    STATE_REQUIRES_PLAY, STATE_SETTINGS,
};
pub use top_cart::host_files::{
    DATA_LEN as HOST_FILES_DATA_LEN, HostFileError, HostFileImage,
    MAX_FILES as HOST_FILES_MAX_FILES, MAX_INPUT_LINES as HOST_FILES_MAX_INPUT_LINES,
    MAX_LINE_LEN as HOST_FILES_MAX_LINE_LEN, MAX_NAME_LEN as HOST_FILES_MAX_NAME_LEN,
};
pub use top_time::{JagStandard, JagTimebase};
pub use top_tom::colour as present;

#[cfg(test)]
mod open_cd_tests;
#[cfg(test)]
mod tests;

pub use top_tom::blitter::Unsupported as JagBlitterUnsupported;
pub use top_tom::op::Unsupported as JagOpUnsupported;

impl crate::System<Jag> {
    /// Live `B_CMD` status at the current cut.
    #[must_use]
    pub fn jag_blitter_status(&self) -> u32 {
        self.machine.sys.board.blitter.status()
    }

    /// The latest blitter launch rejected for a reserved generator mode.
    /// The diagnostic remains available until reset.
    #[must_use]
    pub fn jag_blitter_unsupported(&self) -> Option<JagBlitterUnsupported> {
        self.machine.sys.board.blitter.unsupported()
    }
}
