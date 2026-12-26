// SPDX-License-Identifier: MPL-2.0
//! Nintendo 64 board (`NUS-CPU-01` to `-09`): memory map, clocks and the
//! small interfaces of the Reality Co-Processor.
//!
//! # Used in
//!
//! - Nintendo 64 (`NUS-001`), NTSC, PAL and MPAL boards.
//!
//! # Overview
//!
//! One VR4300 processor and the Reality Co-Processor (RCP) share RDRAM. The
//! RCP contains the signal processor and the display processor, which have
//! their own crates, and six small interfaces that this crate holds: MIPS
//! (interrupts), video, audio, peripheral (cartridge bus), RDRAM and serial
//! (PIF). The PIF microcontroller holds the boot ROM, checks the cartridge's
//! lockout chip (CIC) and runs the joybus \[1]\[2].
//!
//! This crate holds the [`board`] that joins the devices, the physical
//! memory map and its decode, the clock tree
//! as exact rationals, the interrupt controller, the audio, peripheral and
//! serial interfaces with their transfers, the line counter of the video
//! interface and its pixel path ([`scan`]), and the PIF with the lockout chips
//! ([`pif`], [`cic`], [`boot`]). The transfers run when
//! the machine calls them and report their cost in RCP cycles; the rest of
//! the behaviour is plan group IO (`docs/research/n64/plan.md`).
//!
//! Evidence labels: `hardware-verified` means an expected result of \[7],
//! whose author ran it on consoles, or a console recording of \[8]; `doc-verified` means read in the cited
//! page on 2026-12-23 or 2026-12-24;
//! `reference` means that only another implementation states it;
//! `derived` is arithmetic on verified values.
//!
//! # Register / port map
//!
//! ```text
//! Physical address           Device
//! 0x0000_0000-0x03EF_FFFF    RDRAM (4 MiB fitted, 8 MiB with the Expansion Pak)
//! 0x03F0_0000-0x03FF_FFFF    RDRAM module registers (see `rdram`)
//! 0x0400_0000-0x0400_1FFF    signal processor memory (data, then instruction)
//! 0x0404_0000, 0x0408_0000   signal processor registers, program counter
//! 0x0410_0000, 0x0420_0000   display processor command and span registers
//! 0x0430_0000                MIPS interface      (see `mi`)
//! 0x0440_0000                video interface     (see `vi`)
//! 0x0450_0000                audio interface     (see `ai`)
//! 0x0460_0000                peripheral interface (see `pi`)
//! 0x0470_0000                RDRAM interface     (see `ri`)
//! 0x0480_0000                serial interface    (see `si`)
//! 0x0500_0000-0x05FF_FFFF    cartridge bus, domain 2: disk drive registers
//! 0x0600_0000-0x07FF_FFFF    cartridge bus, domain 1: disk drive ROM
//! 0x0800_0000-0x0FFF_FFFF    cartridge bus, domain 2: cartridge save memory
//! 0x1000_0000-0x1FBF_FFFF    cartridge bus, domain 1: cartridge ROM
//! 0x1FC0_0000-0x1FC0_07BF    PIF boot ROM
//! 0x1FC0_07C0-0x1FC0_07FF    PIF RAM
//! 0x1FC0_0800-0x1FCF_FFFF    PIF range without a known use
//! 0x1FD0_0000-0x7FFF_FFFF    cartridge bus, domain 1
//! ```
//!
//! The cartridge-bus rows are `doc-verified` \[5]; the rest is `doc-verified`
//! \[1]. For the disk drive registers \[1] says domain 1, against the table
//! of \[5] and against \[10]. The gaps, `0x040C_0000` to `0x040F_FFFF`,
//! `0x0490_0000` to `0x04FF_FFFF` and everything from `0x8000_0000` on, have
//! no device: an access there stops the processor for good, see
//! [`map::ANSWERS`].
//!
//! # Behaviour and quirks
//!
//! 1. Two unrelated crystals: one gives the video clock, which also times
//!    audio; the other gives the 62.5 MHz RCP clock, from which the
//!    processor's 93.75 MHz is made (`doc-verified` \[2]\[9]). See [`clock`].
//! 2. The video clock is 13.6 colour-subcarrier periods on NTSC and MPAL
//!    boards and 11.2 on PAL boards (`doc-verified` \[3], "Derivation of
//!    numbers"), which gives the rationals in [`clock`] (`derived`).
//! 3. Six RCP interrupt sources are latched in the MIPS interface, masked,
//!    and merged into one processor interrupt line (`doc-verified` \[1]). See
//!    [`mi::Mi`].
//! 4. The audio interrupt is raised when a buffer starts playing, not when
//!    it ends (`doc-verified` \[4]). The carry of its address counter
//!    arrives late, see [`ai::Ai::fetch`].
//! 5. The peripheral interface length registers hold the byte count minus
//!    one, and a write starts the transfer (`doc-verified` \[5]). Odd
//!    lengths and misaligned addresses follow the rules in [`pi`].
//! 6. RDRAM bytes have a ninth bit that only the display processor and the
//!    video interface use (`doc-verified` \[1], *MIPS Interface*). See
//!    [`rdram`].
//! 7. Reads of addresses between the fitted RDRAM and `0x03EF_FFFF` return
//!    zero and writes are lost (`doc-verified` \[11]). The memory is not
//!    repeated there.
//! 8. The save memory of a cartridge is on its bus or on the joybus, see
//!    [`cartridge`] and [`flash`].
//! 9. The processor waits once per cache line transferred to or from
//!    RDRAM (`single-source (ares)` \[24]). See [`board`] rule 6.
//!
//! # Known unknowns
//!
//! - U-5103: measured processor bus waits and RDRAM contention.
//! - U-5155: video interface behaviour for out-of-specification values.
//! - U-5157: audio lengths of zero or written while two buffers are held.
//! - U-5158: serial interface 4-byte transfers and address after a transfer.
//! - U-5159: limit of the module current, and words read without a module.
//! - U-5160: ninth bits after writes by the processor and the transfers.
//! - U-5161: writes above `0x8000_0000`.
//! - U-5162: lines of the two fields of an interlaced picture.
//! - U-5163: boot codes that no known lockout chip accepts.
//! - U-5164: processor registers that the boot ROM leaves.
//! - U-5165: peripheral interface transfers towards the cartridge bus.
//! - U-5166: PIF timing.
//! - U-5167: MPAL PIF ROM identity.
//! - U-5169: words after the program counter, and writes of 5 to 7 bytes.
//! - U-5170: noise of the video interface.
//! - U-5171: challenges of fewer than 15 bytes.
//! - U-5180: remaining details of the `FlashRAM`.
//!
//! # References
//!
//! 1. N64brew wiki, *Memory map* and *MIPS Interface*,
//!    <https://n64brew.dev/wiki/Main_Page>.
//! 2. N64brew wiki, *Motherboard*, <https://n64brew.dev/wiki/Motherboard>.
//! 3. N64brew wiki, *Video Interface*,
//!    <https://n64brew.dev/wiki/Video_Interface>.
//! 4. N64brew wiki, *Audio Interface*,
//!    <https://n64brew.dev/wiki/Audio_Interface>.
//! 5. N64brew wiki, *Peripheral Interface*,
//!    <https://n64brew.dev/wiki/Peripheral_Interface>.
//! 6. N64brew wiki, *PIF-NUS* and *CIC-NUS*,
//!    <https://n64brew.dev/wiki/PIF-NUS>, <https://n64brew.dev/wiki/CIC-NUS>.
//! 7. n64-systemtest, a test ROM run on consoles by its author (MIT),
//!    <https://github.com/lemmy-64/n64-systemtest>, commit
//!    `196f5421173220eb2f63a7a99c64795dc0ea0698`.
//! 8. `n64_pi_dma_test`, a test ROM with recordings from a console,
//!    <https://github.com/rasky/n64_pi_dma_test>, commit
//!    `fea460b063f6f3069c67ff8c6c200455f2224db0`.
//! 9. libdragon, a development kit whose programs run on consoles,
//!    <https://github.com/DragonMinded/libdragon>, commit
//!    `e356bf3f56f7afbf7e5246329562f145965cfdfc`: `src/audio.c:23-27` (video
//!    clocks), `include/n64sys.h:47-52` (RCP and processor clocks).
//! 10. ares, commit `99a40a48677075c4b6b120ef69c656fe48fbed98`:
//!     `ares/n64/pi/io.cpp:89-91`, `ares/n64/pi/bus.hpp:19-24`,
//!     `ares/n64/rdram/`, `ares/n64/ri/` and `ares/n64/pif/io.cpp`. Read for behaviour; no code was
//!     taken.
//! 11. N64brew wiki, *RDRAM Interface*,
//!     <https://n64brew.dev/wiki/RDRAM_Interface>.
//! 12. N64brew wiki, *RDRAM*, <https://n64brew.dev/wiki/RDRAM>.
//! 13. N64brew wiki, *Serial Interface*,
//!     <https://n64brew.dev/wiki/Serial_Interface>.
//! 14. angrylion-rdp-plus, a software renderer of the display processor and
//!     the video interface, commit
//!     `9c8b9ed3e7d7f00dff8bc872ccdd3fba1a3673fc`: `src/core/n64video/vi.c` and
//!     `src/core/n64video/vi/`. Read for behaviour and run for expected
//!     values; no code was taken.
//! 15. `PifChecksum`, <https://github.com/jago85/PifChecksum>, commit
//!     `9cceba3b390191a3ffb2251f16aecbe456215409`: `PifChecksum.c`, linked by
//!     \[6]. Read for behaviour and run for expected values; no code was
//!     taken.
//! 16. `UltraCIC`, <https://github.com/jago85/UltraCIC_C>, commit
//!     `3450b4403a1df190b9abb2dbe071ce07a546179b`: `cic_c.c:292-322`, linked
//!     by \[6]. Read and run in the same way.
//! 17. libdragon, commit `39d0d6096130836a65710da6730290701d060272`:
//!     `boot/boot_trampoline.S:27-30` (registers at the end of the boot ROM)
//!     and `boot/ipl3.c:84-90,270-278,327-339,371-378` (what registers 19 to
//!     23 hold, warm-boot RDRAM preservation, cache clearing and low-memory
//!     boot words written by the cartridge boot code).
//! 18. N64brew wiki, *Initial Program Load*,
//!     <https://n64brew.dev/wiki/Initial_Program_Load>. Read 2026-12-24.
//! 19. A disassembly of the PIF firmware with a C model,
//!     <https://github.com/GenericHeroGuy/pif-sm5-rom>, commit
//!     `69dfe40baeb806271e55a3bb69733ce08b1390c3`: `cmodel.c` and, for the
//!     challenge, `pif.sm5.asm`, linked by \[6]. Read for behaviour; no code was taken.
//! 20. mupen64plus-core, commit `eb403312affbf1e17ad3338367e9a998b2dc90a0`:
//!     `src/device/pif/bootrom_hle.c`, `src/device/pif/pif.c:161-186` and
//!     `src/device/r4300/interrupt.c:433-464`. Read for behaviour; no code was
//!     taken.
//! 21. N64brew wiki, *Flash*, <https://n64brew.dev/wiki/Flash>. Read
//!     2026-12-24.
//! 22. ares, the commit of \[10]: `ares/n64/cartridge/flash.cpp` and
//!     `ares/n64/cartridge/cartridge.hpp`. Read for behaviour; no code was
//!     taken.
//! 23. N64brew wiki, *Joybus Protocol*,
//!     <https://n64brew.dev/wiki/Joybus_Protocol>.
//! 24. ares, commit of \[10], under `ares/n64/`: `cpu/cpu.hpp:208-221`
//!     and `cpu/dcache.cpp:6-20` (line transfers), `cpu/cpu.cpp:78-80,120`
//!     (two time units per processor clock), `cpu/memory.cpp:129-146,157-174,187-193`,
//!     `memory/bus.hpp:1-5,43-50`, `mi/bus.hpp:1-7,73-85` and
//!     `rdram/rdram.hpp:41-59,84-102` (uncached main memory).

#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

pub mod ai;
pub mod board;
pub mod boot;
pub mod cartridge;
pub mod cic;
pub mod clock;
pub mod flash;
pub mod map;
pub mod mi;
pub mod pi;
pub mod pif;
pub mod ram;
pub mod rdram;
pub mod ri;
pub mod save_table;
pub mod scan;
pub mod si;
pub mod vi;

/// Bytes of one cartridge SRAM.
pub const SAVE_SRAM_BYTES: usize = 32 * 1024;

/// Bytes of a `FlashRAM`.
pub const SAVE_FLASH_BYTES: usize = 128 * 1024;
