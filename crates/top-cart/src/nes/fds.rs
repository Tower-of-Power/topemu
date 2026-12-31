// SPDX-License-Identifier: MPL-2.0
//! Famicom Disk System (`HVC-022` drive, `HVC-023` RAM adapter, Ricoh `RP2C33`
//! / `RP2C33A` ASIC, FDS wavetable audio, BIOS catalogue, and timed-drive image
//! normalization).
//!
//! # Used in
//!
//! Famicom Disk System (`Family::Fds`) container parsing, unified timed-drive
//! bitstream normalization, mandatory BIOS hash verification (`Slot::FdsBios`),
//! `RP2C33` RAM adapter & Quick Disk drive emulation, sibling FDS wavetable
//! audio synthesis, `NFDS` savestate persistence, and confirmed-only delta
//! sidecar storage across `top-cart::nes`, `top-content`, `top-core::nes`,
//! `top-audio::nes`, and `top-session::nes` (`M-NES`, epic `#353`, issue
//! `#853`, `ADR-0029` §1.4 & §7.2) \[6]\[7]\[9].
//!
//! # Overview
//!
//! The Famicom Disk System pairs a 60-pin cartridge-slot **RAM adapter**
//! (`HVC-023`, built around the custom Ricoh `RP2C33` / `RP2C33A` ASIC,
//! `32 KiB` PRG-RAM, `8 KiB` CHR-RAM, and an internal `8 KiB` mask BIOS ROM)
//! with a Mitsumi 2.8-inch **Quick Disk** spiral-track magnetic drive
//! (`HVC-022`, or integrated inside Sharp Twin Famicom `AN-500B`/`AN-500R`/
//! `AN-505-BK`/`AN-505-RD` consoles) \[1]\[2]\[3].
//!
//! - **Clock source:** Synchronous to the Famicom CPU `M2` clock
//!   (`f_CPU = 21.477272... MHz / 12 = 19,687,500 / 11 Hz ≈ 1.789773 MHz`,
//!   one CPU cycle = `24` half-master ticks on `DomainId::Nes` NTSC per
//!   `ADR-0029` §2.2) \[6]. The `RP2C33` timer IRQ down-counter, FDS audio
//!   accumulators/envelopes, and Quick Disk byte transfer timing all step on
//!   the CPU `M2` cycle boundary inside `System<Nes>` Phase 3 (`ADR-0029`
//!   §4.1) \[1]\[2]\[6].
//! - **Memory map:**
//!   - CPU `$4020–$4033`: `RP2C33` disk, timer IRQ, mirroring, and external
//!     connector I/O registers (`$4020–$4026` write, `$4030–$4033` read)
//!     \[1]\[2]\[3].
//!   - CPU `$4040–$4092` (plus silicon debug readbacks `$4094–$4097`): `RP2C33`
//!     wavetable & frequency-modulation audio synthesizer \[1]\[2]\[4].
//!   - CPU `$6000–$DFFF`: `32 KiB` linear read/write PRG-RAM (volatile work
//!     RAM; software is loaded from disk into this window) \[1]\[2].
//!   - CPU `$E000–$FFFF`: `8 KiB` read-only FDS BIOS ROM (`Slot::FdsBios`,
//!     strictly user-supplied and hash-verified; no HLE) \[1]\[2]\[6].
//!   - PPU `$0000–$1FFF`: `8 KiB` read/write CHR-RAM \[1]\[2].
//!   - PPU `$2000–$3EFF`: Nametable `CIRAM A10` switched dynamically by
//!     `$4025.3` (`0` = vertical mirroring / horizontal arrangement, `1` =
//!     horizontal mirroring / vertical arrangement) \[1]\[2]\[3].
//! - **Outputs:** Active-low `/IRQ` open-collector wire-OR contribution
//!   combining the 16-bit timer IRQ and disk byte-transfer IRQ; mono 6-bit
//!   wavetable DAC mixed through an analog `~2 kHz` low-pass stage into
//!   Famicom cartridge edge **pin 46** (returning mixed with 2A03 audio from
//!   **pin 45**) \[1]\[2]\[4]\[8].
//!
//! # Register / port map
//!
//! ## CPU disk, timer, and RAM-adapter registers (`$4020–$4033`)
//!
//! ```text
//! Addr   R/W  Name                   Bit layout & semantics (active bits vs open bus)
//! $4020  W    IRQ Reload Low         LLLL LLLL  Timer 16-bit reload value bits 7..0
//! $4021  W    IRQ Reload High        HHHH HHHH  Timer 16-bit reload value bits 15..8
//! $4022  W    IRQ Control            .... ..ER  E(1): timer IRQ enable (gated by $4023.0;
//!                                               0 clears timer IRQ, 1 loads counter = reload)
//!                                               R(0): repeat (1 = reload & keep running on 0)
//! $4023  W    Master I/O Enable      .... ..SD  S(1): enable sound I/O ($4040-$4092)
//!                                               D(0): enable disk/timer I/O (0 disables timer
//!                                               and clears timer + disk IRQs)
//! $4024  W    Write Data             DDDD DDDD  Byte to shift out in write mode; clears disk IRQ
//! $4025  W    FDS Control            IR1C MWTM  I(7): disk byte-transfer IRQ enable
//!                                               R(6): read/write ready (0 = gap/clear CRC)
//!                                               1(5): always written 1 by BIOS (unused/reserved)
//!                                               C(4): CRC transfer control (write/verify CRC)
//!                                               M(3): mirroring (0 = Vertical, 1 = Horizontal)
//!                                               W(2): transfer mode (0 = write, 1 = read)
//!                                               T(1): transfer reset (1 = stop/hold, 0 = scan)
//!                                               M(0): motor control (0 = off, 1 = on)
//! $4026  W    External Connector     .OOO OOOO  7-bit external port output (8-bit latch in Mesen2)
//! $4030  R    Disk Status            BE.C M.FT  T(0): timer IRQ flag (cleared on read)
//!                                               F(1): byte-transfer flag (baseline Mesen2; U-1160)
//!                                               .(2): open bus (RP2C33 DRAM watchdog? U-1160)
//!                                               M(3): mirroring readback ($4025.3)
//!                                               C(4): CRC error (0 = pass, 1 = fail)
//!                                               .(5): open bus
//!                                               E(6): end-of-head (ares/HW; 0 in Mesen2, U-1160)
//!                                               B(7): byte-transfer/R-W ready (ares/HW; 0 in Mesen2)
//! $4031  R    Read Data              DDDD DDDD  Latched byte read from disk; clears disk IRQ
//! $4032  R    Disk Drive Status      .... .WRD  D(0): 0 = disk inserted, 1 = ejected
//!                                               R(1): 0 = ready/scanning, 1 = not ready
//!                                               W(2): 0 = writable, 1 = write-protected/ejected
//!                                               7..3: open bus (Mesen2 & $F8; ares forces bit 6=1)
//! $4033  R    Ext Read / Battery     BIII IIII  B(7): battery status (1 = good, 0 = low; U-1161)
//!                                               6..0: external connector inputs / $4026 loopback
//! ```
//!
//! ## FDS wavetable and modulation audio registers (`$4040–$4097`)
//!
//! ```text
//! Addr         R/W  Name                  Bit layout & semantics
//! $4040-$407F  R/W  Wavetable RAM (64 B)  ..WW WWWW  64 x 6-bit unsigned wave samples (0..63);
//!                                                    writes gated by $4089.7=1; reads return open
//!                                                    bus in bits 7..6 and table[addr&63] ($4089.7=1)
//!                                                    or table[wave_pos] ($4089.7=0)
//! $4080        W    Volume Envelope       MDSS SSSS  M(7): 1 = disable env & set gain = S[5:0]
//!                                                    D(6): 0 = decrease, 1 = increase (clamped 0..32)
//!                                                    S(5..0): env speed (resets env timer on write)
//! $4082        W    Wave Frequency Low    FFFF FFFF  12-bit carrier wave frequency bits 7..0
//! $4083        W    Wave Freq High / Ctrl HE.. FFFF  H(7): halt waveform (resets wave_pos=0 & envs)
//!                                                    E(6): disable vol & mod envelopes + reset timers
//!                                                    F(3..0): carrier frequency bits 11..8
//! $4084        W    Mod Envelope          MDSS SSSS  M(7): 1 = disable mod env & set mod_gain = S
//!                                                    D(6): 0 = decrease, 1 = increase (clamped 0..32)
//!                                                    S(5..0): mod env speed (resets mod env timer)
//! $4085        W    Mod Counter Bias      .CCC CCCC  7-bit signed two's-complement counter (-64..+63)
//! $4086        W    Mod Frequency Low     FFFF FFFF  12-bit modulation frequency bits 7..0
//! $4087        W    Mod Freq High / Ctrl  HF.. FFFF  H(7): disable mod unit, reset mod_overflow=0,
//!                                                    enable $4088 writes
//!                                                    F(6): silicon force-carry test bit (U-1166)
//!                                                    F(3..0): modulation frequency bits 11..8
//! $4088        W    Mod Table Write       .... .TTT  Writes 3-bit signed step code into mod table
//!                                                    (32 x 3-bit entries / 64 paired slots) when
//!                                                    $4087.7 == 1; advances write pointer by 2 slots
//! $4089        W    Master Vol / Wave WE  W... ..VV  W(7): 1 = enable $4040-$407F writes & hold DAC
//!                                                    V(1..0): master volume 0=1, 1=2/3, 2=1/2, 3=2/5
//! $408A        W    Envelope Master Speed SSSS SSSS  8-bit envelope period multiplier (0 = frozen;
//!                                                    BIOS initializes to $E8)
//! $4090        R    Volume Gain Readback  ..GG GGGG  6-bit current volume gain; bits 7..6 open bus
//! $4092        R    Mod Gain Readback     ..GG GGGG  6-bit current mod gain; bits 7..6 open bus
//! $4094-$4097  R    Silicon Debug Reads   (RP2C33)   $4094 mod*gain, $4095 mod inc, $4096 wave out,
//!                                                    $4097 mod counter (unimplemented in refs; U-1166)
//! ```
//!
//! # Behaviour and quirks
//!
//! ## 1. RP2C33 RAM adapter memory map, mirroring, and control registers (`$4020–$4033`)
//!
//! 1. **Fixed memory apertures (`consensus` \[1]\[2]\[3]).**
//!    - The `HVC-023` RAM adapter maps `32 KiB` of volatile read/write PRG-RAM
//!      linearly across CPU `$6000–$DFFF`, `8 KiB` of read-only BIOS ROM
//!      (`Slot::FdsBios`) across CPU `$E000–$FFFF`, and `8 KiB` of read/write
//!      CHR-RAM across PPU `$0000–$1FFF` (`Fds.h:83-90`, `Fds.cpp:20-43`,
//!      `hvc-fmr.cpp:28-54`) \[1]\[2].
//!    - Unlike bank-switched cartridges, there is no PRG or CHR banking: the
//!      FDS BIOS and games load executable code and tile patterns from the
//!      Quick Disk drive directly into `$6000–$DFFF` and PPU `$0000–$1FFF`.
//!    - All RAM-adapter registers sit inside the cartridge address window
//!      `$4020–$4097` (strictly above internal 2A03 `$4000–$401F`), plugging
//!      cleanly into the `top-core::nes` board seam (`read_cpu` returning
//!      `Driven`/`Partial`/`OpenBus`, `write_cpu`, `tick_m2`, `irq_asserted`,
//!      side-effect-free `peek_cpu`/`peek_ppu`, and `audio_strobe()` forwarding
//!      to the sibling `FdsAudio` unit per `ADR-0029` §6.1) \[6]\[7].
//!
//! 2. **Nametable mirroring (`consensus` \[1]\[2]\[3]).**
//!    - Writing `$4025` bit 3 controls PPU `CIRAM A10`: `0` selects **vertical
//!      mirroring** (horizontal arrangement, `CIRAM A10 = PPU A10`), and `1`
//!      selects **horizontal mirroring** (vertical arrangement, `CIRAM A10 =
//!      PPU A11`) (`Fds.cpp:441`, `hvc-fmr.cpp:36,43,50`) \[1]\[2].
//!    - Reading `$4030` bit 3 reflects the latched `$4025.3` value
//!      (`Fds.cpp:477`) \[1]\[3]. (Note: ares `drive.cpp:106-114` omits bit 3
//!      readback.)
//!
//! 3. **Master I/O enable `$4023` gating (`single-source (Mesen2)` \[1], compare \[2]\[3], `U-1161`).**
//!    - `$4023` bit 0 enables disk/timer registers; bit 1 enables FDS audio
//!      registers (`Fds.cpp:418-427`) \[1].
//!    - Clearing `$4023.0` immediately sets `timer_irq_enabled = false` and
//!      clears both pending Timer IRQ and pending Disk IRQ (`Fds.cpp:422-426`,
//!      compare `timer.cpp:52-57` which clears Timer IRQ only) \[1]\[2].
//!    - **Divergence on disabled access:** When `$4023.0 == 0`, Mesen2 ignores
//!      writes to `$4024–$4026` (still accepting `$4020–$4021` reload latches,
//!      while `$4022` forces `timer_irq_enabled = false`) and returns CPU open
//!      bus for reads of `$4030–$4033` (`Fds.cpp:394,409,469,528`) \[1]. ares
//!      ignores writes to `$4022`, `$4024`, `$4025` while keeping `$4030–$4033`
//!      readable (`timer.cpp:40`, `drive.cpp:103-132,145,154`) \[2]. Real
//!      `RP2C33` hardware testing on `NESdev` confirms `$4030–$4033` stay
//!      readable when `$4023.0 == 0` \[3]. `TopEmu` adopts Mesen2's write gating
//!      and `$4023.0` IRQ clearing as baseline while keeping `$4030–$4033`
//!      open-bus vs live-read confirmation tracked in `U-1161`.
//!
//! 4. **Disk status `$4030` bit layout and IRQ clearing (`single-source (Mesen2)` \[1], compare \[2]\[3], `U-1160`).**
//!    - **Mesen2 baseline (`Fds.cpp:471-485`):** Preserves open bus on bits 5
//!      and 2 (`open_bus & $24`), drives bit 0 = Timer IRQ pending, bit 1 =
//!      `_transferComplete` (byte-transfer flag), bit 3 = mirroring (`$4025.3`),
//!      and bit 4 = CRC error (note `TopEmu` exposes live `_badCrc` uniformly for
//!      both `.fds` and `.qd`, see §3.4 & §6.3, rather than gating bit 4 on
//!      `_useQdFormat`). Bits 6 and 7 read `0` in Mesen2 (commented out at
//!      `Fds.cpp:479-480`). Reading `$4030` clears `_transferComplete`, Timer
//!      IRQ, and Disk IRQ \[1].
//!    - **Divergences:** ares (`drive.cpp:106-114`, `timer.cpp:17-22`) drives
//!      bit 0 (timer), bit 1 (byte-transfer pending), bit 4 (live `crc16 != 0`),
//!      bit 6 (`completed` / end-of-head), and bit 7 (`available` / write-ready),
//!      while leaving bit 3 open bus \[2]. Hardware measurements on `NESdev`
//!      report bit 7 as the byte-transfer flag cleared solely by servicing
//!      `$4024`/`$4031` (not by reading `$4030`) and bit 6 as end-of-head, with
//!      early `RP2C33` boards exposing a DRAM-refresh watchdog on `$4030` \[3].
//!      `TopEmu` adopts Mesen2's `$4030` contract for `behaviour_epoch = 1` and
//!      tracks silicon confirmation in `U-1160`.
//!    - **Data register IRQ clears:** Reading `$4031` returns `_readDataReg`,
//!      clears `_transferComplete`, and acknowledges Disk IRQ (`Fds.cpp:487-490`,
//!      `drive.cpp:115-120`) \[1]\[2]. Writing `$4024` latches `_writeDataReg`,
//!      clears `_transferComplete`, and acknowledges Disk IRQ (`Fds.cpp:429-435`,
//!      `drive.cpp:145-149`) \[1]\[2]. Writing `$4025` also acknowledges Disk
//!      IRQ (`Fds.cpp:447-449`, `drive.cpp:154-156`) \[1]\[2].
//!
//! 5. **Drive status `$4032`, write protect, and external connector / battery `$4026`/`$4033` (`consensus` / `single-source (Mesen2)` \[1]\[2]\[3], `U-1161`).**
//!    - Reading `$4032` preserves open bus in bits 7..3 (`& $F8` in Mesen2
//!      `Fds.cpp:492-498`; ares `drive.cpp:122-127` forces bit 6 = `1`) and
//!      drives three active-low status flags (`1` = false / fault):
//!      - bit 0 (`D`): `0` when a disk side is inserted, `1` when ejected.
//!      - bit 1 (`R`): `0` when a disk is inserted and actively scanning
//!        (ready), `1` when ejected or not scanning (`Fds.cpp:497`,
//!        `drive.cpp:124`) \[1]\[2].
//!      - bit 2 (`W`): `0` when writable, `1` when ejected or write-protected
//!        (note Mesen2 `Fds.cpp:498` ignores its own `_diskWriteProtected` field
//!        on `$4032`; `TopEmu` exposes an explicit per-disk read-only /
//!        write-protect tab option driving `$4032.2 = 1` and suppressing writes
//!        when protected) \[1]\[3].
//!    - **`$4026` and `$4033` battery status:** On hardware, `$4033` bit 7 is
//!      driven by the drive's battery voltage comparator (`1` = good, `0` = low
//!      battery -> BIOS Error `01`), while bits 6..0 read external connector
//!      inputs (open-drain coupled with `$4026`) \[3]. Mesen2 (`Fds.cpp:452-454,
//!      522-524`) stores all 8 bits of `$4026` and returns `_extConWriteReg`
//!      directly on `$4033` (relying on the BIOS writing `$80` to `$4026` to
//!      read bit 7 = `1`), whereas ares (`drive.cpp:129-131`) ignores `$4026`
//!      and sets only `$4033.7 = 1` over open bus \[1]\[2]. `TopEmu` returns
//!      `($4026 & $7F) | (battery_good << 7)` (with `battery_good = 1` by
//!      default) so both `$4026` lower-7-bit loopback and the hardware battery
//!      comparator work even if software does not pre-write `$4026.7 = 1`
//!      (`U-1161`).
//!
//! ## 2. 16-bit CPU-cycle timer IRQ (`$4020–$4022`, `$4023.0`, `$4030.0`)
//!
//! 1. **Exact down-counter semantics (`consensus` \[1]\[2]\[3]).**
//!    - `$4020` sets `irq_reload[7:0]` and `$4021` sets `irq_reload[15:8]`
//!      without modifying the running `irq_counter` (`Fds.cpp:399-405`,
//!      `timer.cpp:31-37`) \[1]\[2].
//!    - Writing `$4022` latches `irq_repeat = val & 1` and
//!      `irq_enabled = ((val & 2) != 0) && disk_reg_enabled` (`Fds.cpp:407-415`,
//!      `timer.cpp:39-49`) \[1]\[2]:
//!      - If `irq_enabled` becomes `true`: reloads `irq_counter = irq_reload`
//!        (leaving any already-pending Timer IRQ intact).
//!      - If `irq_enabled` becomes `false`: immediately clears any pending
//!        Timer IRQ on `/IRQ`.
//!    - On every CPU `M2` cycle (Phase 3 of `System<Nes>`, `ADR-0029` §4.1)
//!      while `irq_enabled == true` (`Fds.cpp:138-151`, `timer.cpp:1-12`) \[1]\[2]:
//!      - If `irq_counter == 0`: assert Timer IRQ (`$4030.0 = 1`, driving
//!        `/IRQ` low), reload `irq_counter = irq_reload`, and if
//!        `!irq_repeat` clear `irq_enabled = false`.
//!      - Else: decrement `irq_counter -= 1`.
//!    - Because the zero check precedes decrement, loading `irq_reload = N`
//!      asserts Timer IRQ after **`N + 1` CPU cycles** (e.g., `N = 0` fires on
//!      the very next `M2` cycle; in repeat mode it asserts every `N + 1`
//!      cycles).
//!
//! 2. **Acknowledge & wire-OR behaviour (`consensus` \[1]\[2]\[6]).**
//!    - Timer IRQ is cleared by reading `$4030`, writing `$4022` with bit 1 =
//!      `0`, or writing `$4023` with bit 0 = `0` (`Fds.cpp:414,424,483`,
//!      `timer.cpp:18-19,46-47,54-56`) \[1]\[2].
//!    - On the 6502 bus, `board.irq_asserted()` is the level-sensitive OR
//!      `timer_irq_pending || disk_irq_pending`, wire-ORed with 2A03 APU Frame
//!      and DMC IRQs (`Fds.cpp:142,321,483-484`, `fds.cpp:132-134`) \[1]\[2]\[6].
//!      Clearing only Disk IRQ (via `$4031`/`$4024`/`$4025`) never releases a
//!      pending Timer IRQ, and clearing only Timer IRQ (via `$4022.1 = 0`)
//!      never releases a pending Disk IRQ.
//!
//! ## 3. Quick Disk drive serial bitstream timing, motor/head mechanics, and CRC-16-CCITT
//!
//! 1. **Nominal serial bitrate and CPU-cycle byte period (`single-source (Mesen2)` \[1], compare \[2]\[3], `U-1162`).**
//!    - Mitsumi Quick Disk media records a single continuous spiral track at a
//!      nominal **`96.4 kbit/s`** serial rate; on the `RP2C33`, the nominal
//!      crystal-derived byte period is `21.477272... MHz / 224 = 95,880.68 bit/s`,
//!      i.e., `1,792` master clocks = **`149.333...` NTSC CPU cycles per 8-bit
//!      byte** \[3].
//!    - **Baseline contract (Mesen2 `Fds.cpp:369-375`):** Each byte transfer
//!      uses a fixed **`150` CPU-cycle period** (reloading `byte_delay = 149`,
//!      decrementing `149` cycles, and processing the byte on the 150th cycle).
//!      Mesen2 explicitly records that a `151`-cycle period (`_delay = 150`)
//!      triggers a level-2-to-3 PPU `$2006` corruption race in *Ai Senshi
//!      Nicol*, whereas `150` cycles (`_delay = 149`) avoids the race \[1].
//!      Compare ares (`drive.cpp:42-43`), which uses `160` CPU cycles per byte
//!      \[2]. Crystal-exact `149.333...`-cycle phasing vs `150`-cycle framing
//!      is tracked in `U-1162`.
//!
//! 2. **Motor, scan/stop, head startup, rewind, and end-of-disk (`single-source (Mesen2)` \[1], compare \[2]\[3], `U-1162`).**
//!    - **Motor off (`$4025.0 == 0`) or ejected (`mounted_side == None`):**
//!      Immediately clears `scanning = false` and sets `end_of_head = true`
//!      (head parked / rewound) (`Fds.cpp:272-277`) \[1].
//!    - **Transfer reset hold (`$4025.1 == 1`):** While `scanning == false`,
//!      holds the drive idle without advancing or starting a scan
//!      (`Fds.cpp:279-281`) \[1].
//!    - **Scan start (`$4025.0 == 1`, `$4025.1 == 0`, disk inserted):** When
//!      `end_of_head == true`, sets `byte_delay = 50_000` CPU cycles (`≈ 27.9 ms`
//!      head engagement / lead-in startup), resets `disk_position = 0`, clears
//!      `end_of_head = false` and `gap_ended = false` (`Fds.cpp:283-289`) \[1].
//!      (Compare ares `drive.cpp:10-39`, which models separate `1,600`-cycle
//!      motor spin-up, `16`-cycle-per-byte proportional rewind, and
//!      `960,000`-cycle disk change \[2].)
//!    - **End of disk side:** When `disk_position` reaches `side.len()`, clears
//!      `motor_on = false` (`scanning` stops on the next cycle) and, if
//!      `$4025.7` (`disk_irq_enabled`) is `true`, asserts Disk IRQ (required by
//!      the *Kosodate Gokko* disk copier, `Fds.cpp:356-364`; omitted in ares
//!      `drive.cpp:52-56`, which instead enters proportional rewind and sets
//!      `completed = 1`) \[1]\[2].
//!
//! 3. **Gap structure, start-mark `$80` synchronization, and read/write state machine (`consensus` / `single-source (Mesen2)` \[1]\[2]\[3]).**
//!    - Physical gaps on Quick Disk consist of continuous `0` bits terminated
//!      by a single `1` bit. In LSB-first byte framing, a gap reads as `$00`
//!      bytes followed by the **`$80` block-start mark** (bit 7 = `1`) \[1]\[2]\[3].
//!    - Nominal gap lengths (`consensus` `NESdev` & Mesen2 `FdsLoader.cpp:28-29,
//!      86-87`) \[1]\[3]:
//!      - **Pre-gap (before Block 1):** **`28,300` bits** (`3,537` `$00` bytes
//!        in byte-aligned streams; compare ares `famicom-disk-system.cpp:110`
//!        which emits `0xE00 = 3,584` bytes = `28,672` bits \[2]).
//!      - **Inter-block gap (after each block's 2-byte CRC):** **`976` bits**
//!        (`122` `$00` bytes; compare ares `famicom-disk-system.cpp:116,127,133`
//!        which emits `0x80 = 128` bytes = `1,024` bits \[2]).
//!    - **Read mode (`$4025.2 == 1`) byte step (`Fds.cpp:301-327`, `drive.cpp:69-78`):**
//!      1. Fetch `disk_byte = side[disk_position]`.
//!      2. If `!prev_crc_control`, update CRC accumulator with `disk_byte`
//!         (in Mesen2 this runs before the `$4025.6` check, while `!disk_ready`
//!         resets `crc_accum = 0` immediately afterward, so `$00` gap bytes
//!         leave `crc_accum == 0` until `$80` arrives) \[1].
//!      3. If `!disk_ready` (`$4025.6 == 0`): hold in gap (`gap_ended = false`),
//!         clear `crc_accum = 0` and `bad_crc = false`, and suppress transfer
//!         completion / IRQ.
//!      4. Else if `!gap_ended` and `disk_byte != 0` (start mark `$80`): set
//!         `gap_ended = true` and suppress IRQ on the start-mark byte itself
//!         (`need_irq = false`, matching hardware where `$80` synchronizes the
//!         shifter and enters CRC without raising a byte-transfer IRQ;
//!         `Fds.cpp:312-315`, `drive.cpp:72-76`) \[1]\[2].
//!      5. If `gap_ended`: latch `read_data_reg = disk_byte`, set
//!         `transfer_complete = true`, and if `need_irq` (`disk_irq_enabled`
//!         and not the `$80` byte) assert Disk IRQ (`Fds.cpp:317-323`) \[1].
//!      6. On the rising edge of `$4025.4` (`!prev_crc_control && crc_control`),
//!         latch `bad_crc = (crc_accum != 0)` (`Fds.cpp:325-327`) \[1]. (In the
//!         standard FDS BIOS `CheckBlkCRC` sequence, the BIOS reads the first
//!         CRC byte with `$4025.4 = 0`, then sets `$4025.4 = 1`; on the next
//!         byte step the second CRC byte is fed into `UpdateCrc` while
//!         `!prev_crc_control` is still true, and `crc_accum == 0` iff the
//!         block + 2-byte CRC passed \[1]\[3].)
//!    - **Write mode (`$4025.2 == 0`) byte step (`Fds.cpp:328-352`, `drive.cpp:81-100`):**
//!      1. If `write_protected`: suppress mutation of disk bytes (hardware
//!         prevents write head current when the disk write-protect tab is set).
//!      2. If `!crc_control` (`$4025.4 == 0`): set `transfer_complete = true`,
//!         take `disk_byte = write_data_reg`, and assert Disk IRQ if
//!         `disk_irq_enabled`.
//!      3. If `!disk_ready` (`$4025.6 == 0`): override `disk_byte = $00` (gap
//!         zeros) and clear `crc_accum = 0`.
//!      4. If `!crc_control`: update `crc_accum` with `disk_byte`. Else
//!         (`crc_control == 1`): emit the 2-byte CRC trailer LSB-first
//!         (`disk_byte = crc_accum & $FF`, then `crc_accum >>= 8`) without
//!         raising a byte-transfer IRQ (`Fds.cpp:329,344-347`; compare ares
//!         `drive.cpp:90-100,160` which shifts two `$00` flush bytes into its
//!         16-bit LFSR on the `$4025.4` rising edge and still raises transfer
//!         IRQ during CRC output, `U-1163`) \[1]\[2].
//!      5. Write `disk_byte` to `side[disk_position]` (marking the side dirty
//!         only if the byte changed), and clear `gap_ended = false`,
//!         `bad_crc = false` (`Fds.cpp:126-136,349-351`) \[1].
//!    - Finally, update `prev_crc_control = crc_control` and increment
//!      `disk_position += 1` (`Fds.cpp:354-356`) \[1].
//!
//! 4. **CRC-16-CCITT exact specification (`hw-measured` / `consensus` \[1]\[2]\[3], `U-1163`).**
//!    - **Algorithm:** Standard **`CRC-16/KERMIT`** (CRC-16-CCITT, polynomial
//!      `$1021` = $x^{16} + x^{12} + x^5 + 1$, bit-reflected **`$8408`**,
//!      LSB-first bit order, initial value **`$0000`**, no final XOR) \[1]\[2]\[3].
//!    - **Start-mark inclusion:** The `$80` block-start mark IS included as the
//!      first byte fed into the CRC (preceded by any number of `$00` gap bytes,
//!      which leave the `$0000` accumulator at `$0000`) \[1]\[2]\[3].
//!    - **Equivalence of software update vs 16-bit hardware LFSR:**
//!      - Direct software step (Mesen2 `Fds.cpp:380-390`): XOR `byte` into the
//!        low 8 bits of `crc`, then shift right 8 times `XORing` `$8408` whenever
//!        the shifted-out bit 0 is `1` \[1].
//!      - Hardware 16-bit LFSR shift register (ares `drive.cpp:60-66`,
//!        `famicom-disk-system.cpp:90-107`): shift each input bit (LSB to MSB)
//!        into bit 15 while `XORing` `$8408` whenever the shifted-out bit 0 is
//!        `1`, requiring two trailing `$00` flush bytes to shift the 16-bit
//!        remainder out \[2].
//!      - **Mathematical identity:** For every byte sequence `S = [$80, payload...]`,
//!        `crc_direct(S) == crc_lfsr(S || [$00, $00])`, and storing the 2-byte
//!        trailer `[crc & $FF, crc >> 8]` immediately after `payload` satisfies
//!        `crc_direct(S || [lo, hi]) == $0000 == crc_lfsr(S || [lo, hi])`.
//!    - **No fake-CRC bypass in `TopEmu:`** Mesen2's `.fds` loader injects dummy
//!      CRC bytes `$4D $62` (`FdsLoader.cpp:80-84`) and therefore masks `$4030.4`
//!      with `_useQdFormat && _badCrc` (`Fds.cpp:478`) \[1]. `TopEmu` instead
//!      synthesizes **valid** CRC-16/KERMIT trailers during `.fds` normalization
//!      (§6.1) while preserving `.qd` CRCs verbatim (§6.2), so `$4030.4` always
//!      reflects the real `bad_crc` state uniformly for every disk image \[6].
//!
//! ## 4. FDS wavetable and modulation audio (`$4040–$4097`) and console routing
//!
//! 1. **Architecture and sibling unit placement (`project contract` \[6]\[7]\[8]).**
//!    - Per `ADR-0029` §1.1 & §6.1, `FdsAudio` lives as a sibling expansion-audio
//!      unit inside `top-core::nes`, clocked once per CPU `M2` cycle in Phase 3
//!      and receiving forwarded `$4040–$4092` (and `$4023.1`) strobes from the
//!      FDS board adapter (`BaseExpansionAudio.cpp:15-20`, `Fds.cpp:270`)
//!      \[1]\[6]. All synthesis arithmetic is `#![no_std]` integer / fixed-point
//!      with zero floating-point operations.
//!
//! 2. **64×6-bit wavetable (`$4040–$407F`), wave frequency (`$4082`/`$4083`), and `$4089` (`consensus` / `single-source (Mesen2)` \[1]\[2]\[4], `U-1165`).**
//!    - `$4040–$407F` holds `64` unsigned 6-bit samples (`0..=63`). Writes store
//!      `value & $3F` into `wave_table[addr & $3F]` **only** when `$4089.7 == 1`
//!      (`wave_write_enabled`) (`FdsAudio.cpp:90-93`, `audio.cpp:139-142`) \[1]\[2].
//!    - **Readback (`single-source (Mesen2)` + `hw-measured` \[1]\[4], `U-1165`):**
//!      Bits 7..6 return CPU open bus (`open_bus & $C0`). When `$4089.7 == 1`,
//!      bits 5..0 return `wave_table[addr & $3F]`; when `$4089.7 == 0`, reading
//!      *any* address in `$4040–$407F` returns `wave_table[wave_position]`
//!      (the sample at the active playback index; `FdsAudio.cpp:69-76`, whereas
//!      ares `audio.cpp:116-119` always reads `addr & $3F`) \[1]\[2].
//!    - **Playback during `$4089.7 == 1` (`single-source (Mesen2)` \[1], compare \[2], `U-1165`):**
//!      Mesen2 keeps advancing `wave_overflow` and `wave_position` while holding
//!      the DAC output frozen at `_lastOutput` (`FdsAudio.cpp:39-44,49-51`),
//!      whereas ares halts phase advancement while updating DAC output
//!      (`audio.cpp:95-100`). `TopEmu` adopts Mesen2's DAC-hold baseline and
//!      tracks silicon confirmation in `U-1165`.
//!    - **`$4082`/`$4083` carrier control:** 12-bit unsigned `wave_freq`
//!      (`$4082` low 8 bits, `$4083[3:0]` high 4 bits). `$4083.6` disables both
//!      envelopes and immediately reloads both envelope timers (`FdsAudio.cpp:105,
//!      110-113`, `audio.cpp:164-169`). `$4083.7` (`halt_waveform`) halts
//!      wavetable phase advancement, forces `wave_position = 0`, and pauses
//!      envelopes (`FdsAudio.cpp:25,39,106-109`, `audio.cpp:80,91-94,165`) \[1]\[2].
//!      Writing `$4082` or `$4083` immediately recomputes `mod_output` from the
//!      new `wave_freq` (`FdsAudio.cpp:97-102,114-118`) \[1].
//!    - **Carrier phase step (every CPU cycle when `!halt_waveform`):**
//!      Let `eff_freq = (wave_freq as i32) + mod_output`. If `eff_freq > 0`,
//!      add `eff_freq as u16` (wrapping 16-bit) to `wave_overflow`; on 16-bit
//!      carry (`new_overflow < eff_freq as u16`), advance
//!      `wave_position = (wave_position + 1) & 63` (`FdsAudio.cpp:39-44`,
//!      `audio.cpp:96-100`) \[1]\[2]. Unmodulated fundamental frequency is
//!      `f_wave = f_CPU * wave_freq / 4,194,304`.
//!
//! 3. **Volume (`$4080`) and modulation (`$4084`) envelopes + master speed `$408A` (`consensus` \[1]\[2]\[4]).**
//!    - Both envelopes share identical structure (`BaseFdsChannel.h:31-74`,
//!      `audio.cpp:1-16,150-156,172-178`):
//!      - Bits 5..0: `speed` (`0..=63`); bit 6: `increase` (`0` = decrement,
//!        `1` = increment); bit 7: `envelope_off` (`1` = disable envelope and
//!        load `gain = speed` directly, up to `63`).
//!      - Any write reloads that channel's countdown timer to
//!        `8 * (speed + 1) * master_speed` CPU cycles (`BaseFdsChannel.h:40,
//!        106-109`, `audio.cpp:15,155,177`) \[1]\[2].
//!      - `$408A` writes the shared 8-bit `master_speed` (`0..=255`; `0`
//!        freezes both envelopes). The FDS BIOS initializes `$408A = $E8`
//!        (Mesen2 power-on default `$E8` at `BaseFdsChannel.h:18`; ares uses
//!        `$FF` at `audio.hpp:20`; real hardware boots through BIOS).
//!    - **Envelope clock (every CPU cycle when `!halt_waveform && !disable_envelopes`):**
//!      If `!envelope_off && master_speed > 0`, decrement `timer`; on reaching
//!      `0`, reload `8 * (speed + 1) * master_speed` and step `gain` toward
//!      `32` (`if increase && gain < 32 { gain += 1 }`) or toward `0`
//!      (`if !increase && gain > 0 { gain -= 1 }`) (`BaseFdsChannel.h:58-73`,
//!      `audio.cpp:1-12`) \[1]\[2]. When the modulation envelope changes
//!      `mod_gain`, immediately recompute `mod_output` (`FdsAudio.cpp:27-29`,
//!      `audio.cpp:82-84`) \[1]\[2].
//!    - **Readbacks (`consensus` \[1]\[2]\[4]):** `$4090` returns
//!      `(open_bus & $C0) | volume_gain`; `$4092` returns
//!      `(open_bus & $C0) | mod_gain` (`FdsAudio.cpp:77-83`, `audio.cpp:123-129`).
//!      Both expose the full 6-bit `0..=63` register value even though DAC
//!      volume clamps `volume_gain` at `32`.
//!
//! 4. **Modulation unit (`$4085–$4088`) and exact modulator-to-pitch formula (`hw-measured` / `consensus` \[1]\[2]\[4], `U-1166`).**
//!    - **`$4085` (Mod counter bias):** Loads 7-bit two's-complement signed
//!      `mod_counter` in `-64..=+63` (`if (val & $7F) >= 64 { (val & $7F) - 128 }
//!      else { val & $7F }`) and immediately recomputes `mod_output`
//!      (`ModChannel.h:36-38,59-67`, `FdsAudio.cpp:126-130`,
//!      `audio.cpp:55-62,181-183`) \[1]\[2]. (Silicon reset of mod-table phase
//!      low bit on `$4085` write is tracked in `U-1166`.)
//!    - **`$4086`/`$4087` (12-bit mod frequency & control):** `$4086` sets
//!      `mod_freq[7:0]`, `$4087[3:0]` sets `mod_freq[11:8]`, and `$4087.7` sets
//!      `mod_disabled`. Setting `$4087.7 = 1` resets `mod_overflow = 0` and
//!      enables `$4088` writes (`ModChannel.h:39-45`, `audio.cpp:190-195`) \[1]\[2].
//!      (Divergence: ares `audio.cpp:194` also reloads the mod envelope timer on
//!      `$4087`, whereas Mesen2 does not; hardware `$4087.6` force-carry test
//!      bit is unimplemented in both refs, `FdsAudio.cpp:174`, `U-1166`.)
//!    - **`$4088` (32×3-bit modulation step table):** Ignored unless
//!      `$4087.7 == 1`. Each write stores `value & $07` into two consecutive
//!      slots of a 64-slot ring (`mod_table[pos]` and `mod_table[(pos + 1) & 63]`,
//!      representing the hardware 32-entry table clocked every 2 half-steps) and
//!      advances `pos = (pos + 2) & 63` (`ModChannel.h:49-57`,
//!      `audio.cpp:197-201`) \[1]\[2].
//!    - **Modulator clock (every CPU cycle when `!mod_disabled && mod_freq > 0`):**
//!      Add `mod_freq` to 16-bit `mod_overflow`. On 16-bit overflow, fetch
//!      3-bit code `c = mod_table[mod_pos]`, advance `mod_pos = (mod_pos + 1) & 63`,
//!      update `mod_counter` (wrapping modulo 128 into `-64..=+63`), and
//!      recompute `mod_output` (`ModChannel.h:74-90`, `audio.cpp:24-35`) \[1]\[2]:
//!
//!      ```text
//!      Code c:   0    1    2    3    4 (reset)   5    6    7
//!      Action:  +0   +1   +2   +4    set to 0   -4   -2   -1
//!      ```
//!
//!    - **Exact modulator-to-pitch formula (`hw-measured` \[4], `consensus` `ModChannel.h:92-125`, `audio.cpp:37-53`):**
//!      Given `pitch = wave_freq` (`0..=4095`), `counter = mod_counter`
//!      (`-64..=+63`), and `gain = mod_gain` (`0..=63`):
//!
//!      ```text
//!      1. Multiply & RP2C33 biased right-shift by 4:
//!         t = counter * gain                    // signed i32 in [-4032, +3969]
//!         r = t & 0x0F
//!         t = t >> 4                            // arithmetic right shift
//!         if r > 0 && (t & 0x80) == 0 {
//!             t += if counter < 0 { -1 } else { 2 };
//!         }
//!      2. Wrap 8-bit biased range into [-64, +191]:
//!         if t >= 192      { t -= 256; }
//!         else if t < -64  { t += 256; }
//!      3. Scale by carrier pitch & round-half-up right-shift by 6:
//!         p = (pitch as i32) * t
//!         r2 = p & 0x3F
//!         mod_output = (p >> 6) + if r2 >= 32 { 1 } else { 0 }
//!      ```
//!
//! 5. **Master volume (`$4089.1..0`), DAC output, analog `~2 kHz` LPF, and 2A03 mixing (`hw-measured` / `consensus` \[1]\[2]\[4]\[8], `U-1167`).**
//!    - Master volume weights (`$4089` bits 1..0) map `0..=3` to `[36, 24, 17, 14]`
//!      (nominal ratios `1`, `2/3`, `1/2`, `2/5` relative to denominator `36`;
//!      `FdsAudio.h:15`, `FdsAudio.cpp:53-54`, `audio.cpp:105-109`) \[1]\[2].
//!    - Integer DAC sample (`0..=63`):
//!      ```text
//!      level   = min(volume_gain, 32) * MASTER_VOL_WEIGHT[master_volume]   // 0..=1152
//!      dac_out = (wave_table[wave_position] as u32 * level) / 1152         // 0..=63
//!      ```
//!      (`FdsAudio.cpp:53-54`, `audio.cpp:107-109`) \[1]\[2].
//!    - **Console routing (`ADR-0029` §1.2 & §5.2, `S-NES-APU` §9 \[6]\[8]):**
//!      FDS audio mixes onto Famicom cartridge edge **pin 46** (with 2A03 audio
//!      supplied on **pin 45**): active on `FamicomRf` (`HVC-001`, default for
//!      `Family::Fds`), `AvFamicom` (`HVC-101`), and `Dendy`, and muted on
//!      stock `Nes001`/`Nes101` unless explicit `nes001_exp_audio_mod` is
//!      enabled.
//!    - **Output balance and `~2 kHz` analog LPF (`hw-measured` \[4], `U-1167`):**
//!      On stock `HVC-001` + `HVC-023`, peak FDS amplitude is roughly **`2.4×`**
//!      a single 2A03 pulse channel at volume 15, filtered through an analog
//!      1-pole **low-pass filter at `~2,000 Hz`** before pin 46 summing \[4].
//!      Neither Mesen2 (`NesSoundMixer.cpp:186`, linear weight `* 20`, yielding
//!      `≈ 1.69×` a single pulse) nor ares (`audio.cpp:110`, `out / 255.0 * 0.5`)
//!      implements the `2 kHz` LPF \[1]\[2]. For canonical `AUD1` (`mixer_rev = 1`,
//!      `#![no_std]`, zero floats), `top-audio::nes` integrates the FDS integer
//!      stem using a pinned integer gain ratio and optional deterministic Q16
//!      1-pole LPF coefficient (at `48 kHz`, `2,000 Hz` exponentially matched
//!      `alpha = 15_095 / 65_536`), with exact HVC-001 vs Twin Famicom / HVC-101
//!      bench calibration tracked in `U-1167` and `U-1130` \[6]\[8].
//!
//! ## 5. Retail BIOS revisions (hash catalogue, no HLE, missing-BIOS diagnostic)
//!
//! 1. **Mandatory user-supplied BIOS — zero HLE (`project contract` \[6]\[10]).**
//!    - Every FDS session requires a valid `8,192`-byte (`$2000`) BIOS image in
//!      `Slot::FdsBios` (key `"fds-bios"`, mapped read-only at `$E000–$FFFF`,
//!      `ADR-0029` §1.4) \[6]\[10].
//!    - **Zero BIOS bytes** are ever committed to the repository. High-level
//!      BIOS emulation (HLE) or substituting zero-filled memory (unlike Mesen2's
//!      fallback at `Fds.cpp:25-28` \[1]) is strictly prohibited: missing or
//!      wrong-size BIOS fails preflight atomically with a typed diagnostic
//!      naming `Slot::FdsBios` and expected size `8,192` bytes (`ADR-0029`
//!      §1.4, matching `firmware.rs` §3.1) \[6]\[10].
//!    - Unknown-hash `8,192`-byte images remain `Candidate` (never auto-selected
//!      and accepted only on explicit user choice, recording their exact SHA-256
//!      in machine identity; `ADR-0029` §7.1, `firmware.rs` §1.2–1.3) \[6]\[10].
//!
//! 2. **Catalogued retail BIOS revisions (metadata & digests only — zero bytes) (`single-source` MAME/No-Intro/NESdev \[5]\[11], `U-1168`):**
//!
//! ```text
//! Revision      Hardware / model                Selection  Size   CRC32     SHA-1                                     SHA-256
//! RP2C33A-01A   Nintendo HVC-023 (late/std)     auto #1    8192   5e607dcf  57fe1bdee955bb48d357e463ccbf129496930b62  99c18490ed9002d9c6d999b9d8d15be5c051bdfa7cc7e73318053c9a994b0178
//! RP2C33-01     Nintendo HVC-023 (early launch) auto #2    8192   1c7ae5d5  af5af53f66982e749643fdf8b2acbb7d4d3ed229  (pending owner dump verification; U-1168)
//! RP2C33A-02    Sharp Twin Famicom (AN-500/505) explicit   8192   4df24a6c  e4e41472c454f928e53eb10e0509bf7d1146ecc1  (pending owner dump verification; U-1168)
//! ```
//!
//!    - **Behavioural & visual differences across retail revisions (`consensus` \[5]\[11]):**
//!      - **`RP2C33-01` (Rev 01, early standalone `HVC-023`):** Displays the
//!        `"Nintendo"` boot logo with text drop shadow on the Mario & Luigi
//!        insert-disk screen and original programmer credit string; paired with
//!        early `HVC-023` boards (`M5M4416P` DRAM refresh considerations,
//!        `U-1168`) \[5]\[11].
//!      - **`RP2C33A-01A` (Rev 01A, standard standalone `HVC-023`, `auto #1`):**
//!        Removes drop shadow on the `"Nintendo"` logo and adds `"2C33"` and
//!        `"DEV.NO.2"` internal strings; standard retail BIOS expected by the
//!        vast majority of FDS titles and tests \[5]\[11].
//!      - **`RP2C33A-02` (Rev 02, Sharp Twin Famicom `AN-500B`/`AN-500R`/
//!        `AN-505-BK`/`AN-505-RD`):** Displays `"FAMICOM"` instead of
//!        `"Nintendo"` on the boot screen while keeping the `"2C33"` /
//!        `"DEV.NO.2"` revisions; selected explicitly (never auto-picked over
//!        standalone Nintendo `01A`/`01`) \[5]\[11].
//!      - All three revisions implement the same BIOS API entry points (`$E1F8`
//!        `LoadFiles`, `$E237` `AppendFile`, `$E239` `WriteFile`, `$E445`
//!        `DiskIDCheck`, etc.) and perform the `*NINTENDO-HVC*` licence-screen
//!        verification on Block 1 \[5].
//!      - Machine identity always records the exact runtime **SHA-256** of the
//!        loaded `8,192`-byte BIOS file (`ADR-0029` §1.4 & §7.1); the catalogue
//!        identifies `RP2C33-01` and `RP2C33A-02` by verified SHA-1 + exact
//!        `8,192`-byte length until owner-verified SHA-256 digests are added in
//!        `U-1168` \[6]\[11].
//!
//! ## 6. Disk container formats (fwNES `.fds` and QD `.qd`) and unified timed-drive normalization
//!
//! 1. **Standard FDS logical block layout (`consensus` \[1]\[2]\[3]).**
//!    - Every standard FDS disk side stores four sequential block types
//!      (`FdsLoader.cpp:39-60`, `famicom-disk-system.cpp:78-137`) \[1]\[2]\[3]:
//!      - **Block 1 (`$01`, Disk Info Block, `56` B payload):** `$01` followed
//!        by the 14-byte ASCII verification string `"*NINTENDO-HVC*"`,
//!        manufacturer code, 3-byte game ID, revision, side/disk numbers, boot
//!        file ID (`+$19`), manufacturing/rewrite dates, and disk type flags.
//!      - **Block 2 (`$02`, File Amount Block, `2` B payload):** `$02` + file
//!        count `N`.
//!      - **Block 3 (`$03`, File Header Block, `16` B payload):** `$03`, file
//!        number, file indicate ID, 8-byte ASCII filename, 16-bit LE load
//!        address (`+$0B..$0C`), 16-bit LE file data size `S` (`+$0D..$0E`),
//!        and file kind (`0` = PRG-RAM, `1` = CHR-RAM, `2` = Nametable).
//!      - **Block 4 (`$04`, File Data Block, `1 + S` B payload):** `$04`
//!        followed by `S` data bytes (where `S` comes from the immediately
//!        preceding Block 3).
//!
//! 2. **Structural container detection — never sniff filenames (`project contract` \[6]\[7], contrast \[1]).**
//!    - Mesen2 (`Fds.cpp:51-52`) classifies `.qd` solely from filename suffix
//!      `.qd` \[1], and ares (`famicom-disk-system.cpp:3,34`) supports `.fds`
//!      only \[2]. Per Plan D6 (`ADR-0029` §6.2), `TopEmu` classifies FDS
//!      containers strictly from content bytes and geometry:
//!      - **`FdsContainerKind::FwNesHeadered`:** Starts with 4-byte magic
//!        `"FDS\x1A"` (`$46 $44 $53 $1A`), byte 4 = side count `N >= 1`, bytes
//!        `$05..$0F` zero padding (`16`-byte header), total length
//!        `16 + N * 65,500` bytes (`FdsLoader.cpp:164-168`, `RomLoader.cpp:48`)
//!        \[1]\[3].
//!      - **`FdsContainerKind::FwNesHeaderless`:** Starts with 15-byte Block 1
//!        magic `"\x01*NINTENDO-HVC*"` at offset `0`, total length exact
//!        multiple `N * 65,500` (`N >= 1`), and Block 2 (`$02`) at offset `56`
//!        (`$38`) (`RomLoader.cpp:48`, `famicom-disk-system.cpp:79-85`) \[1]\[2].
//!      - **`FdsContainerKind::Qd`:** No 16-byte header, starts with
//!        `"\x01*NINTENDO-HVC*"` at offset `0`, total length exact multiple
//!        `N * 65,536` (`N >= 1`), and Block 2 (`$02`) at offset `58` (`$3A`,
//!        immediately after Block 1's stored 2-byte CRC at `$38..$39`)
//!        (`FdsLoader.h:11`, `FdsLoader.cpp:54-71`) \[1]\[3].
//!      - Any file failing these structural checks returns a typed
//!        `InvalidImage` / `Foreign::OtherSystem` error (never guessed from
//!        extension).
//!
//! 3. **Deterministic normalization into one unified timed drive view (`ADR-0029` §1.4 \[1]\[2]\[6], `U-1164`).**
//!    - Both `fwNES` and `QD` normalize into identical `TimedDiskSide` byte
//!      streams consumed by the single drive engine (zero format flags inside
//!      the drive state machine):
//!      1. Emit **`3,537` bytes of `$00`** (`28,300 / 8` pre-gap)
//!         (`FdsLoader.cpp:28-29`) \[1].
//!      2. Walk each side from offset `0`:
//!         - **Block 1 (`$01`):** `56` B payload (`+2` stored CRC bytes if `QD`).
//!         - **Block 2 (`$02`):** `2` B payload (`+2` stored CRC bytes if `QD`).
//!         - **Block 3 (`$03`):** `16` B payload (`+2` stored CRC bytes if `QD`),
//!           latching `file_size = u16::from_le_bytes([b[+13], b[+14]])`.
//!         - **Block 4 (`$04`):** `1 + file_size` B payload (`+2` stored CRC
//!           bytes if `QD`).
//!         - Emit **`$80` start mark** + block payload + **2-byte CRC-16**:
//!           - For **`fwNES` (`.fds`)**: compute exact **`CRC-16/KERMIT`** over
//!             `[$80, block_payload...]` (§3.4) and append `[crc_lo, crc_hi]`.
//!           - For **`QD` (`.qd`)**: copy the stored 2-byte CRC from the `.qd`
//!             image **verbatim** without recalculating or repairing it —
//!             intentionally invalid CRCs (copy protection or Error-27 tests)
//!             remain invalid and trigger `$4030.4 = 1` (`ADR-0029` §1.4)
//!             \[1]\[6].
//!         - Emit **`122` bytes of `$00`** (`976 / 8` inter-block gap)
//!           (`FdsLoader.cpp:86-87`) \[1].
//!         - **Trailing / non-standard blocks:** If a byte outside `{1, 2, 3, 4}`
//!           is reached before the end of the side: if all remaining bytes are
//!           `$00`, pad remaining side capacity with `$00`; if non-zero custom /
//!           unlicensed trailing data exists, emit `$80` followed by the
//!           remaining raw bytes verbatim (matching Mesen2 `FdsLoader.cpp:61-65`,
//!           tracked in `U-1164`) \[1].
//!         - Pad normalized side length to at least the container's nominal
//!           side capacity (`65,500` B for `.fds`, `65,536` B for `.qd`,
//!           `FdsLoader.cpp:184-186`) \[1].
//!
//! ## 7. `NFDS` savestate chunk, delta-sidecar persistence, and no-auto-swap policy
//!
//! 1. **`NFDS` v1 savestate chunk (`ADR-0029` §1.4 & §7.2 \[6]).**
//!    - Every exclusive `DomainId::Nes` cut persists the complete FDS machine
//!      continuation in chunk `NFDS` v1 (alongside sibling `NEXP` for `FdsAudio`
//!      or embedded FDS audio fields per `#855` codec lock):
//!      - RP2C33 registers & IRQ state (`irq_reload`, `irq_counter`,
//!        `irq_enabled`, `irq_repeat`, `timer_irq_pending`, `disk_reg_enabled`,
//!        `sound_reg_enabled`, `write_data_reg`, `read_data_reg`, `ext_out_reg`,
//!        `mirroring`, `disk_irq_enabled`, `disk_irq_pending`,
//!        `transfer_complete`).
//!      - Drive motor, head, bit/CRC, and timing state (`motor_on`,
//!        `reset_transfer`, `read_mode`, `crc_control`, `prev_crc_control`,
//!        `disk_ready`, `gap_ended`, `scanning`, `end_of_head`, `bad_crc`,
//!        `crc_accum`, `mounted_side`, `disk_position`, `byte_delay`,
//!        `write_protected`, and any queued timestamped side-change host events).
//!      - Keyed `32 KiB` PRG-RAM and `8 KiB` CHR-RAM blocks.
//!      - Working disk-side deltas relative to the immutable normalized base
//!        sides (zero base `.fds`/`.qd` or BIOS bytes inside savestate files;
//!        compare Mesen2 `Fds.cpp:543-553` which embeds per-side IPS diffs
//!        against `_orgDiskSides` \[1]\[6]).
//!    - Load validation verifies machine identity (`fds_bios_sha256`,
//!      `container_kind`, ordered `base_side_sha256s`), valid `mounted_side`
//!      bounds, and `disk_position <= side.len()` atomically before mutating
//!      any live state (`ADR-0029` §7.2) \[6].
//!
//! 2. **Delta-sidecar save semantics and old-state overwrite guard (`ADR-0029` §1.4 & §7.3 \[6]).**
//!    - **Immutable base image:** The user's original `.fds` or `.qd` file is
//!      **never** modified in place (forbidding Mesen2's `OverwriteOriginalRom`
//!      mode at `Fds.cpp:94-96` \[1]).
//!    - **Base-bound delta sidecar:** All guest disk writes persist exclusively
//!      to a separate delta sidecar keyed by `(Family::Fds, base_image_sha256,
//!      container_kind)`, storing modified ranges/blocks relative to the
//!      immutable base image \[6].
//!    - **Confirmed-only durable writes:** Guest writes mark dirty side pages
//!      in `NFDS` memory and flush to the host delta sidecar **only** at
//!      confirmed frame/session boundaries. Speculative run-ahead, rewind,
//!      reverse-step, and rolled-back debugger execution NEVER write to host
//!      storage \[6].
//!    - **Old-state load detach/replace guard:** Loading an older savestate
//!      (`Slot`, `Positional`, `File`, or rewind) detaches the live in-memory
//!      working disk view from any later confirmed host sidecar and restores
//!      the exact working disk delta carried by the loaded state. Nothing is
//!      written to host storage at load time; only after execution on the
//!      loaded timeline produces confirmed durable writes does the confirmed
//!      writer atomically replace the host delta sidecar (leaving the immutable
//!      base image untouched) \[6].
//!
//! 3. **No automatic disk swap or fast-load by default (`ADR-0029` §1.4 & §9 \[6]\[10]).**
//!    - Disk eject, side flip, and side insert are explicit, timestamped
//!      `HostEvent`s recorded in movies (`ADR-0029` §7.3; compare Mesen2's
//!      BIOS `$E445` snooping auto-insert, `$4032` poll-count auto-eject, and
//!      `FdsFastForwardOnLoad` hacks at `Fds.cpp:159-209,217-255,261-265,
//!      500-519` \[1]).
//!    - Automatic disk swapping and fast disk load are **disabled** in the
//!      emulation contract. Any future convenience auto-swap or fast-load
//!      option requires an explicit registered `HACK-NNNN` entry in
//!      `docs/process/HACKS.md` and `docs/hacks/REGISTRY.toml` (`default = false`,
//!      unconditionally refused under `ADR-0005` `Hardcore`/`Ranked`/`Verify`
//!      claims) \[6]\[9].
//!
//! ## 8. Emulator divergence summary (Mesen2 vs ares vs hardware)
//!
//! Where accurate references disagree, **Mesen2** (`b9fa69dd`) is the Stage 1
//! baseline contract (`single-source (Mesen2)`) per `docs/process/CLEAN-ROOM.md`
//! \[9], except where `ADR-0029` §1.4 mandates stricter hardware/integrity rules
//! (real CRC-16 synthesis on `.fds`, structural `.qd` detection, mandatory
//! BIOS without zero-fill fallback, and no auto-swap):
//!
//! ```text
//! Area                          Mesen2 (b9fa69dd, baseline)     ares (f14ca405, comparison)     TopEmu contract / unknown
//! Byte transfer period          150 CPU cyc (_delay = 149)      160 CPU cyc                     Mesen2 (150 cyc); U-1162
//! Head startup / rewind         50,000 cyc startup              1,600 powerup + 16/B rewind     Mesen2 (50,000 cyc); U-1162
//! End-of-disk IRQ               asserts Disk IRQ + motor off    rewinds, sets completed, no IRQ Mesen2; U-1162
//! $4030 D1/D3/D6/D7             D1=xfer, D3=mirr, D6=0, D7=0    D1=pend, D3=OB, D6=end, D7=rdy  Mesen2 (+ live D4); U-1160
//! $4023.0=0 read $4030-$4033    returns open bus                still readable (matches HW)     Mesen2; U-1161
//! $4033 battery / $4026         returns raw $4026               bit 7=1 over OB (no $4026)      ($4026 & $7F) | (batt<<7); U-1161
//! CRC write flush / IRQ         immediate KERMIT, no CRC IRQ    LFSR + 2x$00 flush, raises IRQ  Mesen2; U-1163
//! fwNES .fds CRC bytes          fake $4D $62 ($4030.4 masked)   real CRC-16/KERMIT              Real CRC-16/KERMIT (ADR-0029)
//! QD .qd support & detection    filename ".qd", verbatim CRCs   unsupported                     Structural detect, verbatim CRCs
//! Pre-gap / inter-block gap     3,537 B / 122 B (28300/976 b)   3,584 B / 128 B (cap 73,728 B)  Mesen2 (3,537 / 122 B); U-1164
//! Audio $4040-$407F read (WE=0) wave_table[wave_position]       wave_table[addr & $3F]          Mesen2 (matches HW); U-1165
//! Audio $4089.7=1 playback      holds DAC, advances phase       halts phase, updates DAC        Mesen2; U-1165
//! Audio $4023.1=0 clocking      clocks audio, gates regs        halts clock & outputs 0.0       Mesen2; U-1165
//! Audio $4087 env timer reload  does not reload mod env timer   reloads mod env timer           Mesen2; U-1166
//! Audio ~2 kHz LPF & gain       no LPF, weight *20 (~1.69x P)   no LPF, out/255*0.5             Q16 LPF/gain contract; U-1167
//! ```
//!
//! # Known unknowns
//!
//! - `U-1160` (`docs/unknowns/U-1160-nes-fds-4030-status-bits-and-irq-clear.md`): `RP2C33` `$4030` status bit layout (`D1` vs `D7` byte-transfer flag, `D6` end-of-head, open-bus mask, DRAM-refresh watchdog, and IRQ clear matrix).
//! - `U-1161` (`docs/unknowns/U-1161-nes-fds-4023-disable-and-4033-battery-ext.md`): `RP2C33` `$4023.0` master I/O disable behaviour on `$4030–$4033` reads and `$4026`/`$4033` external connector & battery comparator wiring.
//! - `U-1162` (`docs/unknowns/U-1162-nes-fds-drive-bitrate-motor-and-end-irq.md`): Quick Disk exact `149.333...`-cycle bit-rate phasing vs `150`-cycle framing, motor spin-up/rewind latency, and end-of-disk IRQ timing.
//! - `U-1163` (`docs/unknowns/U-1163-nes-fds-crc-lfsr-latency-and-4025-edge.md`): `RP2C33` CRC-16-CCITT 16-bit LFSR shift-out latency and `$4025.4` edge timing during reads and writes.
//! - `U-1164` (`docs/unknowns/U-1164-nes-fds-disk-capacity-gaps-and-hidden-blocks.md`): Physical Quick Disk maximum track capacity, gap-length tolerances, and non-standard or hidden-file trailing blocks in `.fds`/`.qd` normalization.
//! - `U-1165` (`docs/unknowns/U-1165-nes-fds-audio-wave-write-readback-and-4023-gate.md`): FDS audio `$4089.7` wave-write playback phase behaviour, `$4040–$407F` readback while playing, and `$4023.1` audio clock gating.
//! - `U-1166` (`docs/unknowns/U-1166-nes-fds-audio-modulator-silicon-and-debug-regs.md`): FDS audio modulator silicon edge cases (`$4085` phase reset, `$4087.6` force-carry test bit, `$4087` envelope timer reload, and `$4094–$4097` debug registers).
//! - `U-1167` (`docs/unknowns/U-1167-nes-fds-audio-lpf-dac-and-console-mix-gain.md`): FDS audio analog `~2 kHz` low-pass filter, 6-bit DAC quantization, and `HVC-001` vs Twin Famicom / `HVC-101` mixing gain.
//! - `U-1168` (`docs/unknowns/U-1168-nes-fds-bios-sha256-catalogue-and-dram-refresh.md`): Owner-verified SHA-256 digests for `RP2C33-01` and Sharp Twin Famicom `RP2C33A-02` BIOS dumps and early `RP2C33` DRAM-refresh watchdog behaviour.
//!
//! # References
//!
//! 1. **Mesen2** (`SourMesen`), <https://github.com/SourMesen/Mesen2>, pinned commit `b9fa69ddc6d0a331fb103fdb5eef6904305703c2` (M-NES behavioural reference):
//!    - `Core/NES/Mappers/FDS/Fds.h:1-130`, `Core/NES/Mappers/FDS/Fds.cpp:20-622` (RAM adapter mapping, timer IRQ, drive state machine, CRC-16/KERMIT, `$4020–$4033`, serialization, IPS saves, auto-swap hacks)
//!    - `Core/NES/Mappers/FDS/FdsAudio.h:1-49`, `Core/NES/Mappers/FDS/FdsAudio.cpp:12-187`, `Core/NES/Mappers/FDS/BaseFdsChannel.h:1-110`, `Core/NES/Mappers/FDS/ModChannel.h:1-141` (wavetable, envelopes, modulator table & pitch formula, `$4040–$4092`)
//!    - `Core/NES/APU/BaseExpansionAudio.cpp:1-20`, `Core/NES/NesSoundMixer.cpp:176-191` (expansion-audio clocking and linear FDS mixer weight)
//!    - `Core/NES/Loaders/FdsLoader.h:1-26`, `Core/NES/Loaders/FdsLoader.cpp:21-198`, `Core/NES/Loaders/RomLoader.cpp:48-50`, `Core/Shared/FirmwareHelper.h:277-293` (`.fds`/`.qd` container loading, gap synthesis, BIOS lookup)
//! 2. **ares** (ares-emulator), <https://github.com/ares-emulator/ares>, pinned commit `f14ca4059b788e1f8e57ccafa98d70b0bdfcb558` (comparison emulator):
//!    - `ares/fc/cartridge/board/hvc-fmr.cpp:1-69` (`HVC-FMR` RAM adapter PRG/CHR/BIOS/mirroring wiring)
//!    - `ares/fc/fds/fds.cpp:1-161`, `ares/fc/fds/drive.hpp:1-35`, `ares/fc/fds/drive.cpp:1-174`, `ares/fc/fds/timer.hpp:1-15`, `ares/fc/fds/timer.cpp:1-60` (Quick Disk drive, LFSR CRC, timer IRQ, `$4020–$4033`)
//!    - `ares/fc/fds/audio.hpp:1-61`, `ares/fc/fds/audio.cpp:1-223` (FDS wavetable & modulation audio)
//!    - `mia/medium/famicom-disk-system.cpp:1-143` (`.fds` loader and real CRC-16/KERMIT synthesis)
//! 3. **`NESdev` Wiki — FDS Hardware & Disk Format References**, <https://www.nesdev.org/wiki/Family_Computer_Disk_System>, <https://www.nesdev.org/wiki/FDS_disk_format>, <https://www.nesdev.org/wiki/FDS_file_format>, <https://www.nesdev.org/wiki/QD_file_format> (`RP2C33` registers `$4020–$4033`, 96.4 kbit/s Quick Disk timing, 28,300/976-bit gaps, `$80` start mark, CRC-16/KERMIT `$1021`/`$8408`, fwNES `.fds` vs `.qd` layouts).
//! 4. **`NESdev` Wiki — FDS Audio**, <https://www.nesdev.org/wiki/FDS_audio> (64×6-bit wavetable, envelopes, 32×3-bit modulator step table, modulator-to-pitch formula, `$4087.6` force-carry, `$4094–$4097` debug registers, `~2 kHz` analog LPF, `~2.4×` pulse output level).
//! 5. **`NESdev` Wiki — FDS BIOS**, <https://www.nesdev.org/wiki/FDS_BIOS> (retail `RP2C33-01` / `RP2C33A-01A` / `RP2C33A-02` revisions, boot logo & string differences, API vectors, DRAM refresh notes).
//! 6. **`TopEmu` ADR-0029 (NES / Famicom family)**, `docs/adr/0029-nes-family.md:71-89,115-147,202-220,332-390` (`Family::Fds`, `Slot::FdsBios`, `.fds`/`.qd` normalization contract, `NFDS` v1 chunk, confirmed-only delta sidecar, old-state detach/replace guard, no-auto-swap policy, `DomainId::Nes` half-master grid, Phase 3/4 tie order).
//! 7. **`TopEmu` Cartridge & Board Contract (`S-NES-BOARD`, `#513`)**, `crates/top-cart/src/nes/mod.rs:113-132,317-489` (board-to-console seam, side-effect-free `peek`, `audio_strobe()`, D6 staged loader).
//! 8. **`TopEmu` NES APU Spec (`S-NES-APU`, `#504`)**, `crates/top-apu/src/lib.rs:774-821` (Famicom pins 45/46 expansion-audio routing, Q16 integer filter conventions, console profile mixing policy).
//! 9. **`TopEmu` Clean-Room & Hacks Policies**, `docs/process/CLEAN-ROOM.md` (research, spec, then code; no copied code; Mesen2 baseline) and `docs/process/HACKS.md` (hack registration requirement for any future auto-swap or fast-load option).
//! 10. **`TopEmu` Host Firmware Contract**, `crates/top-content/src/firmware.rs:44-139` (digest-only BIOS catalogue, `Verified` vs `Candidate` selection, transactional preflight).
//! 11. **MAME & No-Intro FDS BIOS Digest Records**, MAME `src/mame/nintendo/nes.cpp` (`rp2c33-01.bin` CRC32 `1c7ae5d5` / SHA-1 `af5af53f66982e749643fdf8b2acbb7d4d3ed229`; `rp2c33a-02.bin` CRC32 `4df24a6c` / SHA-1 `e4e41472c454f928e53eb10e0509bf7d1146ecc1`) and No-Intro / `RetroArch` `disksys.rom` (`RP2C33A-01A` CRC32 `5e607dcf` / SHA-1 `57fe1bdee955bb48d357e463ccbf129496930b62` / SHA-256 `99c18490ed9002d9c6d999b9d8d15be5c051bdfa7cc7e73318053c9a994b0178`).
//!
//! # Provenance
//!
//! - **Stage 1 researcher:** `gemini-4-neon` (issue `#853`, epic `#353` M-NES).
//! - **Clean-room boundary:** This specification was authored from external
//!   reference emulators (Mesen2 `b9fa69ddc6d0a331fb103fdb5eef6904305703c2`,
//!   ares `f14ca4059b788e1f8e57ccafa98d70b0bdfcb558`), public `NESdev` Wiki
//!   hardware documentation, and public MAME/No-Intro BIOS digest metadata.
//!   Per `docs/process/CLEAN-ROOM.md`, whoever read these sources, the Stage 1
//!   researcher (`gemini-4-neon`) included, may also implement this component.
//!   The implementation is written from this specification and tests, and copies
//!   no reference emulator source.
//! - **Vendor source exposure:** Zero original vendor source code was read,
//!   referenced, or quoted.

#![deny(clippy::float_arithmetic)]

mod audio;
mod media;

use alloc::boxed::Box;

use top_state::{MemBlock, Pod, StateError};
#[cfg(any(feature = "identify", feature = "board-exceptions"))]
use top_state::{MemClass, MemId};

use super::board::{AudioStrobe, CpuReadResult, Mirroring, NesBoardTrait, ciram_index};
pub use audio::{FdsAudio, FdsAudioDebug, FdsEnvelopeDebug};
use media::{Disk, VerifiedBios};
pub use media::{FDS_BIOS_LEN, FDS_BIOS_SHA256, FdsLoadError};

/// Side-effect-free peek snapshot of `RP2C33` FDS timer, drive, and CRC state.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FdsDriveDebug {
    pub irq_reload: u16,
    pub irq_counter: u16,
    pub irq_control: u8,
    pub io_enable: u8,
    pub control: u8,
    pub write_data: u8,
    pub read_data: u8,
    pub external: u8,
    pub side_count: u8,
    pub side: u8,
    pub head_position: u32,
    pub head_delay: u16,
    pub crc_accum: u16,
    /// `bit 0 = timer IRQ pending`, `bit 1 = disk IRQ pending`,
    /// `bit 2 = disk IRQ enabled`, `bit 3 = byte transferred`.
    pub irq_flags: u8,
    /// `bit 0 = inserted`, `bit 1 = scanning`, `bit 2 = synchronized`,
    /// `bit 3 = write protected`, `bit 4 = bad CRC`.
    pub drive_flags: u8,
}

#[cfg(any(feature = "identify", feature = "board-exceptions"))]
const PRG_RAM_LEN: usize = 0x8000;
#[cfg(any(feature = "identify", feature = "board-exceptions"))]
const CHR_RAM_LEN: usize = 0x2000;
const SPIN_UP: u16 = 50_000;
const BYTE_PERIOD: u16 = 150;
const MOTOR: u8 = 0x01;
const HOLD: u8 = 0x02;
const READ: u8 = 0x04;
const HORIZONTAL: u8 = 0x08;
const CRC: u8 = 0x10;
const READY: u8 = 0x40;
const TRANSFER_IRQ: u8 = 0x80;

/// Timestamped operation at the drive's host controls.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FdsDiskEvent {
    Eject,
    Insert(u8),
    Select(u8),
    InsertSelected,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
struct IrqStatus {
    #[id(1)]
    timer_pending: bool,
    #[id(2)]
    disk_pending: bool,
    #[id(3)]
    transferred: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
struct Head {
    #[id(1)]
    side: u8,
    #[id(2)]
    inserted: bool,
    #[id(3)]
    scanning: bool,
    #[id(4)]
    synchronized: bool,
    #[id(5)]
    position: u32,
    #[id(6)]
    delay: u16,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
struct DiskCrc {
    #[id(1)]
    previous_crc: bool,
    #[id(2)]
    bad_crc: bool,
    #[id(3)]
    accum: u16,
}

/// RP2C33 digital continuation. The byte countdown is the serial phase on
/// the 150-M2 grid. CRC and data become visible only at the byte boundary.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct FdsState {
    #[id(1)]
    irq_reload: u16,
    #[id(2)]
    irq_counter: u16,
    #[id(3)]
    irq_control: u8,
    #[id(4)]
    io_enable: u8,
    #[id(5)]
    control: u8,
    #[id(6)]
    irq: IrqStatus,
    #[id(7)]
    write_data: u8,
    #[id(8)]
    read_data: u8,
    #[id(9)]
    external: u8,
    #[id(10)]
    head: Head,
    #[id(11)]
    crc: DiskCrc,
    #[id(12)]
    audio: FdsAudio,
    #[id(13)]
    write_serial: u64,
}

impl FdsState {
    pub(super) const fn cold() -> Self {
        Self {
            irq_reload: 0,
            irq_counter: 0,
            irq_control: 0,
            io_enable: 0,
            control: 0,
            irq: IrqStatus {
                timer_pending: false,
                disk_pending: false,
                transferred: false,
            },
            write_data: 0,
            read_data: 0,
            external: 0,
            head: Head {
                side: 0,
                inserted: false,
                scanning: false,
                synchronized: false,
                position: 0,
                delay: 0,
            },
            crc: DiskCrc {
                previous_crc: false,
                bad_crc: false,
                accum: 0,
            },
            audio: FdsAudio::cold(),
            write_serial: 0,
        }
    }

    pub(super) fn valid_shape(&self) -> bool {
        let max_delay = if self.head.position == 0 {
            SPIN_UP
        } else {
            BYTE_PERIOD
        };
        self.irq_control <= 3
            && self.io_enable <= 3
            && self.control & 0x20 == 0
            && self.external <= 0x7f
            && (self.disk_enabled()
                || (self.irq_control & 2 == 0 && !self.irq.timer_pending && !self.irq.disk_pending))
            && (!self.head.scanning || (self.head.inserted && self.control & MOTOR != 0))
            && (self.head.scanning || (self.head.position == 0 && self.head.delay == 0))
            && self.head.delay < max_delay
            && self.audio.valid_shape()
    }

    /// Held sample derived from the serialized FDS audio continuation.
    #[must_use]
    pub fn expansion_sample(&self) -> i16 {
        self.audio.sample()
    }

    const fn disk_enabled(&self) -> bool {
        self.io_enable & 1 != 0
    }

    const fn audio_enabled(&self) -> bool {
        self.io_enable & 2 != 0
    }

    fn acknowledge_disk(&mut self) {
        self.irq.disk_pending = false;
        self.irq.transferred = false;
    }

    fn park(&mut self) {
        // Parking resets the head and CRC shifter. The last CRC result stays latched
        // until the next transfer clears or replaces it (S-NES-FDS §3).
        self.head.scanning = false;
        self.head.position = 0;
        self.head.delay = 0;
        self.head.synchronized = false;
        self.crc.previous_crc = false;
        self.crc.accum = 0;
    }

    fn tick_timer(&mut self) {
        if self.irq_control & 2 == 0 {
            return;
        }
        if self.irq_counter == 0 {
            self.irq.timer_pending = true;
            self.irq_counter = self.irq_reload;
            if self.irq_control & 1 == 0 {
                self.irq_control = 0;
            }
        } else {
            self.irq_counter -= 1;
        }
    }

    fn read_disk_byte(&mut self, byte: u8) {
        if self.control & READY == 0 {
            self.head.synchronized = false;
            self.crc.accum = 0;
            self.crc.bad_crc = false;
            return;
        }
        if !self.crc.previous_crc {
            self.crc.accum = crc_byte(self.crc.accum, byte);
        }
        let was_synchronized = self.head.synchronized;
        self.head.synchronized |= byte != 0;
        if self.head.synchronized {
            self.read_data = byte;
            self.irq.transferred = true;
            self.irq.disk_pending |=
                was_synchronized && self.control & TRANSFER_IRQ != 0 && self.disk_enabled();
        }
        if !self.crc.previous_crc && self.control & CRC != 0 {
            self.crc.bad_crc = self.crc.accum != 0;
        }
    }

    fn write_disk_byte(&mut self) -> u8 {
        self.head.synchronized = false;
        self.crc.bad_crc = false;
        if self.control & CRC != 0 {
            let [byte, remaining] = self.crc.accum.to_le_bytes();
            self.crc.accum = u16::from(remaining);
            return byte;
        }
        self.irq.transferred = true;
        self.irq.disk_pending |= self.control & TRANSFER_IRQ != 0 && self.disk_enabled();
        if self.control & READY == 0 {
            self.crc.accum = 0;
            0
        } else {
            self.crc.accum = crc_byte(self.crc.accum, self.write_data);
            self.write_data
        }
    }
}

fn crc_byte(crc: u16, byte: u8) -> u16 {
    (0..8).fold(crc ^ u16::from(byte), |bits, _| {
        (bits >> 1) ^ if bits & 1 == 0 { 0 } else { 0x8408 }
    })
}

/// Famicom Disk System RAM adapter and mounted drive.
pub struct FdsBoard {
    bios: VerifiedBios,
    disk: Disk,
    prg: MemBlock,
    chr: MemBlock,
    state: FdsState,
    strobe: Option<AudioStrobe>,
}

impl FdsBoard {
    /// Pattern storage is entirely RAM.
    pub const CHR_ROM_LEN: usize = 0;

    /// Mount verified firmware and an immutable base disk with an optional patch.
    ///
    /// # Errors
    /// Refuses unverified firmware, malformed disk containers and mismatched patches.
    #[cfg(any(feature = "identify", feature = "board-exceptions"))]
    pub fn mount(
        bios: Option<&[u8]>,
        image: &[u8],
        patch: Option<&[u8]>,
        write_protected: bool,
    ) -> Result<Self, FdsLoadError> {
        Self::mount_verified(bios, media::BIOS_SHA256, image, patch, write_protected)
    }

    /// Mount with a SHA-256 explicitly selected by the firmware owner.
    /// Automatic selection uses the retail digest in [`Self::mount`].
    ///
    /// # Errors
    /// Refuses missing firmware, hash mismatches, malformed disks and invalid patches.
    #[cfg(any(feature = "identify", feature = "board-exceptions"))]
    pub fn mount_verified(
        bios: Option<&[u8]>,
        expected_bios_sha256: [u8; 32],
        image: &[u8],
        patch: Option<&[u8]>,
        write_protected: bool,
    ) -> Result<Self, FdsLoadError> {
        Ok(Self::from_media(
            VerifiedBios::verify(bios, expected_bios_sha256)?,
            Disk::load(image, patch, write_protected)?,
        ))
    }

    #[cfg(any(feature = "identify", feature = "board-exceptions"))]
    fn from_media(bios: VerifiedBios, disk: Disk) -> Self {
        let mut state = FdsState::cold();
        state.head.inserted = true;
        Self {
            bios,
            disk,
            prg: ram(1, PRG_RAM_LEN),
            chr: ram(2, CHR_RAM_LEN),
            state,
            strobe: None,
        }
    }

    /// Base image digest, used as the cartridge payload identity.
    #[must_use]
    pub const fn payload_sha256(&self) -> [u8; 32] {
        self.disk.image_hash()
    }

    /// Digest of the mounted BIOS.
    #[must_use]
    pub const fn bios_sha256(&self) -> [u8; 32] {
        *self.bios.digest()
    }

    /// Whether the write-protect tab of the disk is out.
    #[must_use]
    pub const fn write_protected(&self) -> bool {
        self.disk.write_protected
    }

    /// Number of bytes in the original container.
    #[must_use]
    pub const fn image_len(&self) -> u64 {
        self.disk.image_len
    }

    /// Immutable adapter, firmware and ordered timed-side identities.
    #[must_use]
    pub fn board_identity_bytes(&self) -> Box<[u8]> {
        self.disk.identity(self.bios.digest())
    }

    #[must_use]
    pub fn prg_len(&self) -> usize {
        self.bios.bytes().len()
    }

    #[must_use]
    pub fn prg_ram_len(&self) -> usize {
        self.prg.len()
    }

    #[must_use]
    pub const fn prg_ram_block(&self) -> Option<&MemBlock> {
        Some(&self.prg)
    }

    pub const fn prg_ram_block_mut(&mut self) -> Option<&mut MemBlock> {
        Some(&mut self.prg)
    }

    #[must_use]
    pub const fn chr_ram_block(&self) -> Option<&MemBlock> {
        Some(&self.chr)
    }

    pub const fn chr_ram_block_mut(&mut self) -> Option<&mut MemBlock> {
        Some(&mut self.chr)
    }

    /// Cold RAM adapter nametable wiring.
    pub const COLD_MIRRORING: Mirroring = Mirroring::Vertical;

    #[must_use]
    pub const fn disk_block(&self) -> &MemBlock {
        &self.disk.block
    }

    pub const fn disk_block_mut(&mut self) -> &mut MemBlock {
        &mut self.disk.block
    }

    #[must_use]
    pub fn disk_status(&self) -> (u32, u8, bool) {
        (
            self.disk.side_count(),
            self.state.head.side,
            self.state.head.inserted,
        )
    }

    #[must_use]
    pub const fn write_serial(&self) -> u64 {
        self.state.write_serial
    }

    /// Bind an exported media patch to this base image and its container kind.
    #[must_use]
    pub fn export_delta(&self) -> Option<alloc::vec::Vec<u8>> {
        self.disk.export_delta()
    }

    /// Apply a host drive operation at the current cut. Returns false if the
    /// requested side is absent.
    pub fn disk_event(&mut self, event: FdsDiskEvent) -> bool {
        let (side, inserted) = match event {
            FdsDiskEvent::Eject => (self.state.head.side, false),
            FdsDiskEvent::Insert(side) => (side, true),
            FdsDiskEvent::Select(side) => (side, self.state.head.inserted),
            FdsDiskEvent::InsertSelected => (self.state.head.side, true),
        };
        if self.disk.side(side).is_none() {
            return false;
        }
        if (side, inserted) != (self.state.head.side, self.state.head.inserted) {
            self.state.head.side = side;
            self.state.head.inserted = inserted;
            self.state.park();
            self.state.crc.bad_crc = false;
            self.state.acknowledge_disk();
        }
        true
    }

    #[must_use]
    pub const fn save_state(&self) -> FdsState {
        self.state
    }

    /// Side-effect-free snapshot of `RP2C33` timer, drive, and CRC state.
    #[must_use]
    pub fn debug_drive(&self) -> FdsDriveDebug {
        let state = &self.state;
        let irq_flags = u8::from(state.irq.timer_pending)
            | (u8::from(state.irq.disk_pending) << 1)
            | (u8::from(state.control & TRANSFER_IRQ != 0 && state.disk_enabled()) << 2)
            | (u8::from(state.irq.transferred) << 3);
        let drive_flags = u8::from(state.head.inserted)
            | (u8::from(state.head.scanning) << 1)
            | (u8::from(state.head.synchronized) << 2)
            | (u8::from(self.disk.write_protected) << 3)
            | (u8::from(state.crc.bad_crc) << 4);
        FdsDriveDebug {
            irq_reload: state.irq_reload,
            irq_counter: state.irq_counter,
            irq_control: state.irq_control,
            io_enable: state.io_enable,
            control: state.control,
            write_data: state.write_data,
            read_data: state.read_data,
            external: state.external,
            side_count: u8::try_from(self.disk.side_count()).unwrap_or(u8::MAX),
            side: state.head.side,
            head_position: state.head.position,
            head_delay: state.head.delay,
            crc_accum: state.crc.accum,
            irq_flags,
            drive_flags,
        }
    }

    /// Side-effect-free snapshot of `RP2C33` wavetable and modulator audio state.
    #[must_use]
    pub fn debug_audio(&self) -> FdsAudioDebug {
        self.state.audio.debug_snapshot()
    }

    /// # Errors
    /// Refuses noncanonical latches and a head outside its base side.
    pub fn validate_state(&self, state: &FdsState) -> Result<(), StateError> {
        let side = self
            .disk
            .side(state.head.side)
            .ok_or(StateError::InvalidScalar)?;
        if state.valid_shape() && state.head.position < side.end - side.start {
            Ok(())
        } else {
            Err(StateError::InvalidScalar)
        }
    }

    /// # Errors
    /// Refuses malformed continuations before changing drive or audio latches.
    pub fn load_state(&mut self, state: &FdsState) -> Result<(), StateError> {
        self.validate_state(state)?;
        self.state = *state;
        self.strobe = None;
        Ok(())
    }

    fn tick_drive(&mut self) {
        let state = &mut self.state;
        if state.control & MOTOR == 0 || !state.head.inserted {
            state.park();
            return;
        }
        if !state.head.scanning {
            if state.control & HOLD == 0 {
                state.head.scanning = true;
                state.head.delay = SPIN_UP - 1;
            }
            return;
        }
        if state.head.delay != 0 {
            state.head.delay -= 1;
            return;
        }
        let Some(side) = self.disk.side(state.head.side) else {
            return;
        };
        let index = (side.start + state.head.position) as usize;
        if state.control & READ == 0 {
            let byte = state.write_disk_byte();
            if !self.disk.write_protected && self.disk.block.get(index) != Some(byte) {
                let written = self.disk.block.set(index, byte);
                debug_assert!(written);
                state.write_serial = state.write_serial.wrapping_add(1);
            }
        } else if let Some(byte) = self.disk.block.get(index) {
            state.read_disk_byte(byte);
        }
        state.crc.previous_crc = state.control & CRC != 0;
        state.head.position += 1;
        state.head.delay = BYTE_PERIOD - 1;
        if state.head.position == side.end - side.start {
            state.control &= !MOTOR;
            state.irq.disk_pending |= state.control & TRANSFER_IRQ != 0 && state.disk_enabled();
            state.park();
        }
    }

    fn write_drive(&mut self, addr: u16, value: u8) {
        let state = &mut self.state;
        match addr {
            0x4020 => state.irq_reload = (state.irq_reload & 0xff00) | u16::from(value),
            0x4021 => state.irq_reload = (state.irq_reload & 0x00ff) | (u16::from(value) << 8),
            0x4022 => {
                state.irq_control = value & if state.disk_enabled() { 3 } else { 1 };
                if state.irq_control & 2 == 0 {
                    state.irq.timer_pending = false;
                } else {
                    state.irq_counter = state.irq_reload;
                }
            }
            0x4023 => {
                state.io_enable = value & 3;
                if !state.disk_enabled() {
                    state.irq_control &= 1;
                    state.irq.timer_pending = false;
                    state.irq.disk_pending = false;
                }
            }
            0x4024 if state.disk_enabled() => {
                state.write_data = value;
                state.acknowledge_disk();
            }
            0x4025 if state.disk_enabled() => {
                state.control = value & !0x20;
                // The control write acknowledges IRQ. The transfer flag is serviced
                // through the status or data registers (S-NES-FDS §1.4).
                state.irq.disk_pending = false;
                if state.control & MOTOR == 0 {
                    state.park();
                }
            }
            0x4026 if state.disk_enabled() => state.external = value & 0x7f,
            _ => {}
        }
    }

    fn peek_drive(&self, addr: u16) -> CpuReadResult {
        let state = &self.state;
        match addr {
            0x4030 => CpuReadResult::Partial {
                value: u8::from(state.irq.timer_pending)
                    | (u8::from(state.irq.transferred) << 1)
                    | (state.control & HORIZONTAL)
                    | (u8::from(state.crc.bad_crc) << 4),
                mask: !0x24,
            },
            0x4031 => CpuReadResult::Driven(state.read_data),
            0x4032 => CpuReadResult::Partial {
                value: u8::from(!state.head.inserted)
                    | (u8::from(!state.head.scanning) << 1)
                    | (u8::from(!state.head.inserted || self.disk.write_protected) << 2),
                mask: 7,
            },
            0x4033 => CpuReadResult::Driven(0x80 | state.external),
            _ => CpuReadResult::OpenBus,
        }
    }
}

#[cfg(any(feature = "identify", feature = "board-exceptions"))]
fn ram(key: u8, len: usize) -> MemBlock {
    MemBlock::new(
        MemId {
            path: [3, 0, 0, 0],
            key,
        },
        MemClass::Volatile,
        len,
    )
}

impl NesBoardTrait for FdsBoard {
    fn peek_cpu(&self, addr: u16, _open_bus: u8) -> CpuReadResult {
        match addr {
            0x4030..=0x4033 if self.state.disk_enabled() => self.peek_drive(addr),
            0x4040..=0x4092 if self.state.audio_enabled() => self.state.audio.peek(addr),
            0x6000..=0xdfff => {
                CpuReadResult::Driven(self.prg.get(usize::from(addr - 0x6000)).unwrap_or(0))
            }
            0xe000..=0xffff => self
                .bios
                .bytes()
                .as_slice()
                .get(usize::from(addr & 0x1fff))
                .copied()
                .map_or(CpuReadResult::OpenBus, CpuReadResult::Driven),
            _ => CpuReadResult::OpenBus,
        }
    }

    fn read_cpu(&mut self, addr: u16, open_bus: u8, _m2_cycle: u64) -> CpuReadResult {
        let result = self.peek_cpu(addr, open_bus);
        if self.state.disk_enabled() {
            if addr == 0x4030 {
                self.state.irq.timer_pending = false;
            }
            if matches!(addr, 0x4030 | 0x4031) {
                self.state.acknowledge_disk();
            }
        }
        result
    }

    fn write_cpu(&mut self, addr: u16, value: u8, _m2_cycle: u64) -> Option<AudioStrobe> {
        match addr {
            0x4020..=0x4026 => self.write_drive(addr, value),
            0x4040..=0x408a if self.state.audio_enabled() => {
                self.state.audio.write(addr, value);
                return Some(AudioStrobe::WriteReg { addr, value });
            }
            0x6000..=0xdfff => {
                let written = self.prg.set(usize::from(addr - 0x6000), value);
                debug_assert!(written);
            }
            _ => {}
        }
        None
    }

    fn peek_ppu(&self, addr14: u16, ciram: &[u8; 2048]) -> u8 {
        if addr14 < 0x2000 {
            self.chr.get(usize::from(addr14)).unwrap_or(0)
        } else {
            ciram[ciram_index(addr14, self.mirroring())]
        }
    }

    fn write_ppu(&mut self, addr14: u16, value: u8, ciram: &mut [u8; 2048], _m2_cycle: u64) {
        if addr14 < 0x2000 {
            let written = self.chr.set(usize::from(addr14), value);
            debug_assert!(written);
        } else {
            ciram[ciram_index(addr14, self.mirroring())] = value;
        }
    }

    fn prg_rom_len(&self) -> usize {
        self.prg_len()
    }

    fn prg_rom_byte(&self, offset: usize) -> Option<u8> {
        self.bios.bytes().as_slice().get(offset).copied()
    }

    fn prg_rom_offset(&self, addr: u16) -> Option<usize> {
        addr.checked_sub(0xe000).map(usize::from)
    }

    fn mirroring(&self) -> Mirroring {
        if self.state.control & HORIZONTAL == 0 {
            Mirroring::Vertical
        } else {
            Mirroring::Horizontal
        }
    }

    fn tick_m2(&mut self, m2_cycle: u64) {
        self.state.tick_timer();
        self.tick_drive();
        self.state.audio.tick();
        self.strobe = Some(AudioStrobe::TickM2 { m2_cycle });
    }

    fn irq_asserted(&self) -> bool {
        self.state.irq.timer_pending || self.state.irq.disk_pending
    }

    fn audio_strobe(&mut self) -> Option<AudioStrobe> {
        self.strobe.take()
    }

    fn audio_sample(&self) -> Option<i16> {
        Some(self.state.expansion_sample())
    }

    fn reset_m2_only(&mut self) {
        let side = self.state.head.side;
        let inserted = self.state.head.inserted;
        let write_serial = self.state.write_serial;
        self.state = FdsState::cold();
        self.state.head.side = side;
        self.state.head.inserted = inserted;
        self.state.write_serial = write_serial;
        self.strobe = None;
    }
}

#[cfg(all(test, any(feature = "identify", feature = "board-exceptions")))]
mod tests;
