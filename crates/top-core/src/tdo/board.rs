// SPDX-License-Identifier: MPL-2.0
//! 3DO Opera board (ARM60, MADAM MN7A020UDA, CLIO MN7A021UDB) and Anvil (rev. 4 marking 00745-004-02).
//!
//! # Used in
//!
//! Panasonic FZ-1 and early FZ-10, `GoldStar` GDO-101M and Sanyo TRY IMP-21J
//! are the discrete-chip profiles under study. The GDO-101P association is
//! open. Later FZ-10 boards, including FZ-10E, use Anvil. The chip numbers above identify documented specimens,
//! with alternate part markings and revisions discussed in note 10. Board
//! market, encoder standard, ASIC revision and ROM identity are independent
//! profile fields (official \[1]\[2], single-source \[7]\[11]).
//!
//! # Overview
//!
//! MADAM arbitrates RAM, decodes the ARM bus and runs CEL, matrix and DMA
//! operations. CLIO controls video fetch and timing, DSPP audio, interrupts,
//! timers, XBUS and peripheral I/O. VRAM has both a CPU-visible parallel port
//! and a serial scanout port. Anvil integrates MADAM, CLIO and the encoder.
//! The ARM60 remains external. The system, video and audio oscillators are
//! distinct clock sources. The clock table and range audit are in notes 6–7
//! (official \[1]\[2]\[3]).
//!
//! # Register / port map
//!
//! Inclusive CPU byte addresses. The first two rows show the fitted retail
//! layout after the reset overlay is removed (see note 1 for live `MSYSBits`
//! decode). W = aligned 32-bit word, B = 8-bit byte. See notes 1–5 for
//! discrepancies and width behavior.
//!
//! ```text
//! Address range          Access     CPU view
//! 00000000–001FFFFF      R/W B,W    2 MiB DRAM in two 1 MiB sets
//! 00200000–002FFFFF      R/W B,W    1 MiB VRAM
//! 00000000–02FFFFFF      reset R    ROM shadow across low decode (note 1)
//! 03000000–030FFFFF      R B,W      Selected 1 MiB ROM bank, ROM1 at power-on
//! 03100000–0313FFFF      R/W W      SlowBus slot 0, board-dependent peripheral
//! 03140000–0315FFFF      R/W W      32 KiB SRAM, one byte per word on D7:0
//! 03160000–0317FFFF      R/W W      NVRAM alias of 03140000–0315FFFF
//! 03180000–031BFFFF      R/W W      SlowBus slot 2, additional expansion
//! 031C0000–031FFFFF      R/W W      SlowBus slot 3, population-dependent
//! 03200000–032FFFFF      R/W W      Special VRAM functions (SPORT and related)
//! 03300000–033007FF      R/W W      MADAM register block within 1 MiB decode
//! 03400000–03403FFF      R/W W      CLIO, including XBUS and DSPP apertures
//! 03404000–0340BFFF      R/W W      Two CLIO-selected peripheral apertures
//! 0340C000–0340FFFF      R/W W      UNCLE expansion aperture (FMV)
//! 03600000–03FFFFFF      optional   Trace and external debug space in vendor map
//! 06000000–060FFFFF      R B,W      ROM alias seen in FZ-10E boot (note 10)
//! Other ranges           varies     Unclaimed address/abort behavior (note 4)
//! ```
//!
//! MADAM byte offsets from `03300000`. Accesses are word-oriented. Readback,
//! some write effects and hardware revision fields are covered below.
//!
//! ```text
//! Offset(s)              CPU view
//! 0000 / 0004            ASIC identity / fitted-memory and layout controls
//! 0008 / 000C            Memory and DMA controls / SlowBus timing
//! 0020 / 0024 / 0028     Abort cause / privilege / engine status
//! 0044                   Anvil feature field (variant-dependent)
//! 0100–010C              CEL start, stop, continue, pause strobes
//! 0110–015C              CEL setup, clipping, base pointers and geometry
//! 0180–01BF / 0200–027F  Palette writes / protection-fence storage
//! 0400–053F              DMA descriptors incl. RAM to/from DSPP
//! 0540–057F              Expansion and player-bus DMA channels
//! 0580–05BC              Video list and CEL fetch descriptor group
//! 05C0–05FF              Additional variant-dependent DMA descriptors
//! 0600–069C / 07F0–07FC  Matrix operands/results and control/status/start
//! ```
//!
//! CLIO byte offsets from `03400000`. Separate set/clear writes let software
//! change selected bits. The table shows the board-facing groups.
//!
//! ```text
//! Offset(s)              CPU view
//! 0000 / 0004            ASIC identity / system controls and straps
//! 0008 / 000C            Two scanline interrupt comparisons
//! 0010 / 0014            Anvil encoder control / sampled SlowBus state
//! 0020 / 0024            Audio serial input and output controls
//! 0028 / 002C            Reset causes and commands / watchdog
//! 0030 / 0034            H count / V count and field parity
//! 0038 / 003C            Video random seed / sample
//! 0040/44, 0048/4C       Primary pending and enable (set/clear pairs)
//! 0050/54, 0058          Mode bits (set/clear), hardware fault status
//! 0060/64, 0068/6C       Secondary pending and enable (set/clear pairs)
//! 0080 / 0084 / 0088     Horizontal delay / external I/O incl. ROM select / format
//! 0100+8n / 0104+8n      Timer n live count and reload (n=0..15, D15:0)
//! 0200/04, 0208/0C       Timer control set/clear (0..7, 8..15)
//! 0220                   Timer scheduler slack
//! 0300 / 0304 / 0308     FIFO initialization / DMA request enable and clear
//! 0380–03FF              DSPP incoming and outgoing FIFO status
//! 0400/04, 0408, 040C    XBUS control set/clear, timings, transfer count
//! 0410 / 0414            Media-change reset latches (Green layout)
//! 0500–053F / 0540–057F  XBUS device select / poll
//! 0580–05BF / 05C0–05FF  XBUS command/status / data FIFO
//! 17D0–17FC              DSPP semaphore, tick, DMA and execution controls
//! 1800–1FFF / 2000–2FFF  DSPP data writes, two/one DSP words per ARM word
//! 3000–33FF / 3400–37FF  DSPP program writes, two/one DSP words per ARM word
//! 3800–3BFF / 3C00–3FFF  DSPP internal reads, two/one DSP words per ARM word
//! ```
//!
//! Board ranges and bus organization are official \[1]\[3]. Retail fitting,
//! mirrors and decoded subranges also use \[6]\[7]\[9]. Register offsets are
//! backed by period headers \[4] and emulator inspection \[6]\[7]. See
//! S-3DO-MADAM and S-3DO-CLIO/DSPP for chip-local behavior.
//!
//! # Behaviour and quirks
//!
//! 1. **Reset shadow and physical memory.** Both hardware reset and CLIO
//!    soft reset make the first instruction at zero come from ROM. The
//!    production boot path first jumps into permanent ROM and drops the
//!    shadow with a low-address store (official \[3], pp. 20–21, 110–114).
//!    Opera repeats the selected 1 MiB bank for low reads through
//!    `02FFFFFF`. A byte or word store inside fitted DRAM both removes the
//!    shadow and reaches RAM. MAME shadows 2 MiB, consumes the triggering
//!    store and makes warm reset explicitly select ROM1. Opera retains
//!    the ROM select across warm reset. The period spec describes reads
//!    over the low decode and a clearing store in the `00XXXXX` low region
//!    (`0x0000_0000..=0x00FF_FFFF`, official \[3] p. 21). The FZ-1 guide
//!    describes the alias in the lowest MiB. Exact retail boundaries and
//!    first-store data visibility remain open (official \[1]\[3],
//!    single-source per model \[6]\[7], U-1000).
//!
//!    **Reset-overlay contract (settled for Stage 2).** While the reset
//!    overlay is active, CPU reads across `0x0000_0000..=0x02FF_FFFF`
//!    mirror the selected 1 MiB ROM bank (`addr & 0x000F_FFFF`). Any CPU
//!    byte or word write to `0x0000_0000..=0x00FF_FFFF` (official \[3]
//!    p. 21) clears the reset overlay regardless of the live `MSYSBits`
//!    layout (even if `MSYSBits` currently places VRAM or unclaimed space
//!    at address zero), and forwards the store to the `MSYSBits`-decoded
//!    physical RAM target if mapped and allowed by active fences (Opera
//!    forwarding \[6], dropped if unclaimed). Non-CPU requesters (DMA,
//!    CEL, VDL, PBUS, XBUS) bypass the reset overlay and never clear it
//!    (official \[3] p. 21, consensus \[6]\[7]).
//!
//!    **`MSYSBits` (`0x0330_0004`) memory-sizing decode (settled contract,
//!    U-1001).** Green MADAM exposes `MSYSBits` as a 32-bit R/W register
//!    (official \[14] p. 10; MAME \[7]). In the vendor docs, the second
//!    DRAM field (`[4:3]`) is called `set3` in \[14] and `SET1` in \[4],
//!    and the first DRAM field (`[6:5]`) is called `set2` in \[14] and
//!    `SET0` in \[4]:
//!
//!    ```text
//!    Bits      Field      Meaning on Green (and Anvil note)
//!    [2:0]     VRAMSIZE   VRAM sets in 1 MiB units: 0=illegal/absent,
//!                         1=1 MiB (set 0), 2=2 MiB (sets 0+1), 3..7 NU
//!    [4:3]     DRAM set1  Second DRAM set: 00=0, 01=1 MiB, 10=4 MiB,
//!                         11=16 MiB
//!    [6:5]     DRAM set0  First DRAM set: 00=0, 01=1 MiB, 10=4 MiB,
//!                         11=disallowed on Green
//!    [8:7]     spare      Unused on Green
//!    [11:9]    BIST       Built-in self-test control
//!    [12]      PBTEST     High-speed player-bus test mode
//!    [15:13]   spare      Unused on Green (Anvil bit 13: DRAM x8 parts)
//!    [31:16]   SoftRev    Software-revision hardware control bits
//!    ```
//!
//!    Green hardware resets `MSYSBits` to `0x0000_0000` (illegal
//!    `VRAMSIZE = 0`, official \[3] p. 113, \[14] p. 10), Opera initializes
//!    it to `0x0000_0029` (2 MiB DRAM + 1 MiB VRAM) and treats writes as
//!    ignored/read-only (\[6]), and MAME initializes it to `0x0000_0051`
//!    and implements full 32-bit R/W with dynamic decode on `[6:0]` (\[7]).
//!    Soft reset (`SR`) and DIPIR reset preserve `MSYSBits` (official \[3]
//!    p. 111, \[14] p. 5; consensus \[6]\[7]). `TopEmu` retains cold
//!    `COLD_MSYSBITS = 0x0000_0029` so stock tests without firmware boot
//!    start in the retail 2 MiB DRAM + 1 MiB VRAM layout, while making
//!    `MSYSBits` full 32-bit R/W and dynamically decoding `[6:0]` on every
//!    write (stock BIOS always writes `MSYSBits` before probing RAM).
//!
//!    *Why stock FZ-1 USA BIOS passes on Opera and MAME:* During cold-boot
//!    discovery, the BIOS walks a descending table of `(MSYSBits, total_MiB)`
//!    candidates from 16 MiB down to 1 MiB (`0x1A`, `0x19`, ..., `0x2A`,
//!    `0x22`, `0x0A`, `0x29`, ...; single-source \[9]), writing distinct
//!    patterns to the first words of each declared MiB and verifying no
//!    aliasing or missing bank occurs. Notice `0x22` (1 MiB DRAM set 0 +
//!    0 MiB DRAM set 1 + 2 MiB VRAM = 3 MiB) precedes `0x29` (1 + 1 MiB
//!    DRAM + 1 MiB VRAM = 3 MiB). On Opera's fixed 3 MiB map, `0x22`'s
//!    3 MiB probe falsely succeeds, **but** Opera ignores writes to
//!    `MSYSBits` (`opera_madam.c:1051–1053`), so the BIOS's subsequent
//!    `MSYSBits` readback still returns `0x29` (encoded by
//!    `opera_mem.c:119–124` and initialized at `opera_madam.c:1506`),
//!    keeping CPU VRAM at `0x0020_0000` aligned with SPORT. Conversely,
//!    making `MSYSBits` writable without updating CPU address decode leaves
//!    `0x22` latched, so the BIOS places CPU VRAM at `0x0010_0000` (hitting
//!    physical DRAM set 1) and fails its SPORT diagnostic on offsets `0x2b4`
//!    and `0x598`. On MAME (and real hardware), writing `0x22` maps 1 MiB
//!    DRAM set 0 at `0x0000_0000`, 1 MiB fitted VRAM set 0 at `0x0010_0000`,
//!    and leaves unpopulated VRAM set 1 at `0x0020_0000` unmapped; the
//!    BIOS probe rejects `0x22` (and `0x0A`) on the missing second VRAM
//!    bank and settles on `0x29` (`3do.cpp:364–400`). Under M-3DO D1 (\[13])
//!    and `CLEAN-ROOM.md`, `TopEmu` adopts the hardware/MAME dynamic
//!    `MSYSBits` decode contract (`official` layout \[3]\[4]\[14],
//!    `single-source (MAME)` transient mirroring \[7]).
//!
//!    *Adopted dynamic decode rule for `0x0000_0000..=0x02FF_FFFF` (retail
//!    fitted banks: 1 MiB DRAM set 0, 1 MiB DRAM set 1, 1 MiB VRAM set 0,
//!    VRAM set 1 unpopulated):*
//!    - Decode each 2-bit DRAM field (`set0_code = (msysbits >> 5) & 3`,
//!      `set1_code = (msysbits >> 3) & 3`) with the uniform shift rule
//!      `((1 << (code * 2)) >> 2) * 1 MiB` giving `0`, `1 MiB`, `4 MiB`,
//!      or `16 MiB` (official Portfolio formula \[4], MAME \[7]; note
//!      \[14] p. 10 disallows `[6:5] = 11` and \[9] reports FZ-10 BIOS
//!      `0x0300_0518` decodes `[6:5] = 11` as 4 MiB, though no BIOS probe
//!      entry uses it).
//!    - Decode `vram_declared = min((msysbits & 7) * 1 MiB, 16 MiB)`
//!      (`0`, `1 MiB`, or `2 MiB` for legal codes `0..=2`; `3..=7` clamp
//!      within the 16 MiB RAM space).
//!    - Enforce the 16 MiB (`0x0100_0000`) Green physical RAM ceiling
//!      (official \[3] pp. 20–21, \[4] `mem.c:361–367`, MAME \[7]):
//!      `dram_cap = 16 MiB - vram_declared`,
//!      `set0_end = min(set0_raw, dram_cap)`,
//!      `dram_end = min(set0_raw + set1_raw, dram_cap)`,
//!      `vram_base = dram_end`,
//!      `vram_fitted_end = dram_end + min(vram_declared, 1 MiB)`.
//!    - When `overlay_active == false`, decode CPU reads and writes in
//!      `0x0000_0000..=0x02FF_FFFF` as:
//!      - `0 <= addr < set0_end` -> physical DRAM set 0 at
//!        `addr & 0x000F_FFFF` (4/16 MiB declarations mirror every 1 MiB
//!        onto the fitted 1 MiB DRAM set 0).
//!      - `set0_end <= addr < dram_end` -> physical DRAM set 1 at
//!        `0x0010_0000 | (addr & 0x000F_FFFF)` (4/16 MiB declarations
//!        mirror every 1 MiB onto the fitted 1 MiB DRAM set 1).
//!      - `vram_base <= addr < vram_fitted_end` -> physical VRAM set 0 at
//!        `addr - vram_base` (`== addr & 0x000F_FFFF`).
//!      - `addr >= vram_fitted_end` (unpopulated VRAM set 1 in
//!        `[dram_end + 1 MiB .. dram_end + vram_declared)`, space above
//!        declared DRAM + VRAM, and `0x0100_0000..=0x02FF_FFFF`) ->
//!        unclaimed: reads return `0xBADA_CCE5` (lane-extracted for byte
//!        reads) and writes are ignored, both with `CycleStatus::Ok` and
//!        no CPU Data Abort. *Manual vs emulator divergence:* *Opera
//!        Hardware Specification* (\[3] pp. 25–26) specifies a CPU abort
//!        for RAM-region accesses outside `DRAMSIZE`/`VRAMSIZE` (p. 113
//!        notes no abort only on the early "8 reads to 4 banks" probe);
//!        Stage 2 adopts emulator no-abort (`consensus` \[6]\[7]) so boot
//!        probes running before RAM abort vectors exist succeed without
//!        faulting, while leaving silicon abort edges open in U-1003.
//!    - At stock `MSYSBits = 0x29`, this reduces identically to
//!      `0x0000_0000..=0x000F_FFFF` (DRAM set 0),
//!      `0x0010_0000..=0x001F_FFFF` (DRAM set 1), and
//!      `0x0020_0000..=0x002F_FFFF` (VRAM set 0).
//!    - **Non-CPU requesters and fences:** CEL DMA, audio DMA, PBUS DMA,
//!      and XBUS DMA use the same live `MSYSBits`-decoded DRAM/VRAM map
//!      (bypassing `overlay_active`; official \[3] pp. 21, 24, MAME \[7]). VDL
//!      DMA is physically wired only to VRAM (official \[3] p. 25) and
//!      therefore reads only the live fitted VRAM window
//!      `[dram_end .. dram_end + min(vram_declared, 1 MiB))` (empty / no
//!      mapped VRAM when `vram_declared == 0`; physical offset
//!      `addr - dram_end`). RAM protection fences (`MCTL` bit 16 + fence
//!      words `0..3`) also follow the live `MSYSBits` DRAM/VRAM split
//!      (official \[14] pp. 14–15; see `top-madam` note 1). Open silicon
//!      measurement questions remain tracked in U-1001.
//!
//! 2. **Access widths and ordering.** Retail ARM60 is strapped for 32-bit
//!    program and data addressing and big-endian byte order. The lowest
//!    address of a word is D31:24. ARM60 has byte and word single data
//!    transfers and no native halfword load/store instruction. Its
//!    unaligned single word load uses aligned bus address and CPU-side
//!    rotation. Software can combine bytes for a 16-bit RAM value. A
//!    debugger or DMA request for a halfword must not imply a native
//!    halfword MMIO strobe. The ROM read path assembles a word from four
//!    strobes on an 8-bit device. The period hardware spec allows byte
//!    reads of MADAM and CLIO, reserves word transfers for hardware writes,
//!    and specifies waited CLIO accesses. Opera's byte path handles RAM,
//!    ROM and NVRAM with no general byte read handler for either ASIC.
//!    MAME exposes mapped registers through masked word handlers. Per-register
//!    lane readback and side effects remain open (official \[1]\[3]\[5],
//!    single-source per model \[6]\[7], U-1002).
//!
//! 3. **`SlowBus` and SPORT.** A `SlowBus` word uses only D7:0, with zeros in
//!    the upper bits per the period specification. The 32 KiB NVRAM indexes
//!    one byte per word. The second aperture repeats the same bytes
//!    (official \[1]\[3]\[14], consensus \[6]\[7]\[9]). Opera's separate byte
//!    path also aliases all four byte addresses in an SRAM word and
//!    responds at addresses with the SRAM select bit even beyond the
//!    word SRAM windows. MAME applies only the low byte mask and models
//!    slot 0 as RAM and slot 2 as a separate serial/diagnostic peripheral.
//!    Opera uses a diagnostic read/write path across the upper half of
//!    the `SlowBus` word range (`0x0318_0000..=0x031F_FFFF`) returning `0`
//!    when no diagnostic test fixture is attached (`opera_3do.c:110`,
//!    `opera_diag_port.c:41–114`), while letting slot 0 reads fall through
//!    to `0xBADA_CCE5` and ignoring slot 0 writes (`opera_arm.c:2055–2063,
//!    2112–2123`). During cold-boot POST, stock FZ-1 and FZ-10 firmware
//!    writes Brooktree setup to slot 0 (`0x0310_0000`; \[7] `3do_m.cpp:14`,
//!    mapped as RAM at `3do.cpp:160`, \[9]) and reads `0x0318_0000` four
//!    times checking bit 0 for the `1, 0, 1, 0` (`0xA`) diagnostic-mode
//!    trigger (\[7] `3do_m.cpp:76–139`, which shifts a non-`0xA` bit
//!    sequence `0x4` rather than flat zero; \[9]).
//!    **Cold-boot `SlowBus` contract (settled for Stage 2):**
//!    - Slot 0 (`0x0310_0000..=0x0313_FFFF`, Brooktree aperture): writes
//!      complete without aborting (`CycleStatus::Ok`), and reads retain
//!      Opera's `0xBADA_CCE5` fallback unless Brooktree readback is
//!      modelled (slot 0 readback remains open in U-1003; `single-source
//!      (Opera)` \[6] vs MAME RAM \[7]).
//!    - Unpopulated slots 2 and 3 (`0x0318_0000..=0x031F_FFFF`, Opera's
//!      upper diagnostic half with no fixture attached): reads return idle
//!      `0x0000_0000` (upper 24 bits zero per official \[3] p. 30, \[14]
//!      p. 21; idle zero value `single-source (Opera)` \[6]) and writes
//!      complete without aborting (`CycleStatus::Ok`).
//!
//!    SPORT/SVF (`0x0320_0000..=0x032F_FFFF`) uses the 9-bit page address,
//!    1-bit VRAM set selector (bit 11), and 3-bit special function selector
//!    (`[15:13]`) to perform SAM transfers (`Function 0`), latch a flash-fill
//!    word (`Function 1`), flash-fill masked pixels (`Function 2`), or issue
//!    CBR reset (`Function 3`) (official \[3] pp. 21, 32–33, \[14] p. 21; see
//!    `top-madam` note 14 for the full decode, `MSYSBits` VRAM coherence, and
//!    `U-1039` fault-routing contract). Only `Function 0` (`SPORT` read/write
//!    transfer) is gated by active VRAM serial clocks — faulting iff
//!    `bitmap_sc || clut_sc || slipstream_sc` (see `top-madam` note 14 and
//!    `top-clio` §3 note 11; `ABORT` bit 8 `SPSC` -> ARM60 Data Abort,
//!    checked before `PRIV`); `Function 1` (`SetColor`),
//!    `Function 2` (`FlashFill`), and `Function 3` (`CbrReset`) are RAM-port
//!    operations exempt from serial-clock aborts (`official (vendor source)`
//!    \[4] `sportdev.c:60–61,288–312`, corroborated by \[3] pp. 21, 32–33).
//!    For declared-`VRAMSIZE` range checks, `Function 1` and `Function 3`
//!    ignore `set`, `Functions 4..=7` return `Done`, and `Function 0` /
//!    `Function 2` with `set >= (MSYSBits & 7)` suppress the transfer, latch
//!    MADAM `PRIV` bit 4, raise CLIO `BADBITS[20]` (`PRIVINT` -> `INT1[8]`
//!    `nFIQ`), and complete with `CycleStatus::Ok` (`0` on read) rather than
//!    asserting ARM60 Data Abort (official \[3] §2.4.2 p. 27, \[14] pp. 11,
//!    25; vendor source \[4] `exceptions.c:412–441`).
//!    Opera dispatches writes across 1 MiB and accepts source reads in the
//!    first 8 KiB without `SPSC`/`PRIVINT` checks. MAME maps 64 KiB for both
//!    directions without `SPSC`/`PRIVINT` checks (single-source per model
//!    \[6]\[7], U-1002, U-1003, U-1039).
//!
//! 4. **Unclaimed cycles and expansion.** Opera returns `BADACCE5` for
//!    many unhandled reads and drops unhandled writes, with exceptions
//!    for device-specific paths. It dispatches word reads over the 1 MiB
//!    MADAM and CLIO apertures, limits MADAM writes to 2 KiB and CLIO writes
//!    to 64 KiB. Those broad read dispatches are model behavior, with no
//!    general mirror rule. Within its DSPP map Opera repeats the packed
//!    write window at offset 1C00 and the unpacked write window at 2800,
//!    and repeats the packed internal read window at 3A00. MAME maps
//!    packed internal reads only through 39FF. The online map's first
//!    1 KiB of CLIO contains the basic controls. XBUS and DSPP extend
//!    CLIO to 16 KiB, and the
//!    three neighboring apertures have distinct chip selects in the
//!    vendor decode. MAME leaves the optional ranges unmapped apart from
//!    its UNCLE handler. In the follow-on implementation, retain Opera's
//!    fallback value as the reference where no device responds and track
//!    actual bus data, timeouts, aliasing and abort conditions in U-1003
//!    (official \[3], single-source \[6]\[7]\[9]). A CLIO/XBUS timeout
//!    (`CLIOT`) or other enforced MADAM `ABORT` (`0x0020`) fault (such as
//!    `Function 0` `SPORT` during active serial clocks `SPSC`, `ROMW`,
//!    `HARDU`, `FENCEV`, or `BITE`) latches write-once in MADAM `ABORT` and
//!    asserts an ARM60 Data Abort (`CycleStatus::BusError` -> vector
//!    `0x0000_0010`), distinct from a CLIO fast interrupt (`nFIQ`, vector
//!    `0x0000_001C`). By contrast, MADAM `PRIV` (`0x0024`) violations
//!    (including `PRIV_SPORT_RANGE` bit 4 for SVF accesses above declared
//!    `VRAMSIZE`) never assert ARM60 Data Abort; MADAM suppresses the
//!    transfer, latches `PRIV`, and raises CLIO `BADBITS[20]` (`PRIVINT` ->
//!    `INT1[8]` `nFIQ`) (official \[3] §§2.4.1–2.4.2 pp. 26–27, \[5], \[14]
//!    pp. 11, 25; vendor source \[4] `exceptions.c:200–244,289–340,412–441`;
//!    `top-madam` note 14; single-source \[6]\[7]).
//!
//!    CD data uses CLIO's FIFO or MADAM expansion
//!    DMA. CLIO selects the target, exposes ready/enable state in the
//!    poll register and exchanges bytes through the low data lane of
//!    the command/status and data ports. An unpopulated target can
//!    time out, with device discovery treated separately. Opera aliases
//!    each 64-byte port group and uses status and read-data enables in
//!    its poll interrupt logic. MAME also defines write-ready enable
//!    and explicitly masks the low lane for poll writes. Board-level XBUS DMA
//!    stepping MUST gate beats on
//!    `ARMCTL == 0 && EXPRST == 0 && DMAON == 1 && DMAREQEN[20] == 1 && dipir_allows_dma`,
//!    pausing cleanly at beat boundaries whenever ARM reclaims `ARMCTL` via
//!    `WR_SEL` and resuming on `ClrExpCtl` bit 7 (`ARMCTL`); `EXPRST` is
//!    level-latched (latching drive `MDAFF` on `1 -> 0` release), and `DMARST`
//!    pulses DMA flush while preserving `DMAWR`. Full `ExpCtl`/DIPIR and drive
//!    protocol contracts live in `top-clio` §4 and [#445] (`U-1078`) (official
//!    \[3]\[4]\[14], single-source \[6]\[7]).
//!
//! 5. **ROM select.** ROM1 contains the system firmware. Where fitted,
//!    ROM2 occupies the same CPU aperture when CLIO ADBIO bit 2 is driven
//!    high (direction bit 6). Returning the output low selects ROM1.
//!    The optional bank is passive data as far as the board decoder is
//!    concerned. Opera's bank-switch write tests the output value
//!    without requiring bit 6. Opera uses a zeroed ROM2 backing if
//!    absent. MAME fills
//!    an absent bank with FF and has no `06000000` mapping in its generic
//!    board driver. Opera supplies the high alias even on the generic
//!    discrete profile. The FZ-10E firmware gives evidence for the high
//!    alias on Anvil. U-1004 tracks absent bank electrical behavior,
//!    address and phase of switching, and whether both apertures see
//!    ROM2 on fitted Anvil. The trimmed 933636-byte Kanji alias
//!    (`acd39a8fee1b9d2950d5ab447846c11fb31af63e`, `PadFfTo1MiB` → K1 in
//!    `crates/top-content/src/firmware/tdo.rs`) pads trailing `0xFF` to 1 MiB.
//!    See notes 8 and 10 (official pin assignment
//!    \[4], consensus for bank selection \[6]\[7], single-source \[9]\[10]
//!    for the firmware and font observations).
//!
//! 6. **Clock sources and reference differences.** Values below are exact
//!    nominal rates in Hz under the stated assumptions. They describe a
//!    free-running stock board. Reset phase, oscillator tolerance,
//!    genlock and revision-specific dividers require measurements.
//!
//!    ```text
//!    Clock                   Nominal Hz and relationship
//!    System root S           50000000
//!    MADAM/CLIO bus tick B    S/2 = 25000000
//!    ARM60 nominal           B/2 = 12500000 (MADAM can stretch memory cycles)
//!    DSPP issue clock         B = 25000000
//!    XACLK, audio crystal     16934400
//!    Native stereo DAC rate   XACLK/384 = 44100
//!    Red Book CD-DA           44100 stereo pairs/s, 588 per sector at 75/s
//!    Canonical output        48000 stereo pairs/s, rate ratio to DAC 160/147
//!
//!    Profile             Video root or crystal       Video bus    Full output pixel
//!    Discrete NTSC N     270000000/11                root         root/2
//!    Discrete PAL P      59000000                    root/2       root/4
//!    Anvil NTSC A-N      540000000/11 (inferred)      root/2       root/4
//!    Anvil PAL A-P       59000000                    root/2       root/4
//!    ```
//!
//!    N applies to FZ-1 US/JP, discrete FZ-10 US/JP, GDO-101M and TRY.
//!    P applies to FZ-1 EU and is only a comparison for the unverified
//!    GDO-101P. A-N applies provisionally to later NTSC FZ-10. A-P uses
//!    the FZ-10E oscillator marking. The FZ-1 US guide documents S, B and
//!    ARM clock routing and gives the nominal NTSC relationship. The
//!    service manual's 25 MHz shorthand for the CPU conflicts with the
//!    guide's pin-level 12.5 MHz. P and A-P use the documented PAL source
//!    and the encoder's 2:1 interface/display relationship as a timing
//!    hypothesis. The other models inherit the appropriate profile until
//!    a board is measured (official \[1]\[2]\[3] for the documented rates,
//!    single-source \[7]\[11] and inference for the assignments, U-1005).
//!
//!    N uses exact NTSC color reference `315000000/88`, giving line rate
//!    `(315000000/88) * 2/455 = 15750000/1001`. Multiply by 780 for pixel
//!    rate `135000000/11`. Interlace spans `525/2` lines per field and
//!    gives `60000/1001` fields/s. The guide's printed `24545400` clock
//!    is rounded and differs from this nominal synthesis. The PAL model
//!    uses 944 output pixels per full line, `14750000/944 = 15625` lines/s,
//!    and `625/2` lines per field at 50 fields/s. MAME counts bus clocks,
//!    using 1560 and 1888 clocks per row, integer fields of 263 and 313
//!    rows and NTSC root `49090000`. MAME's NTSC comment also considers
//!    1592 bus clocks per line, while the period spec gives 1560.
//!    Opera schedules 263 NTSC or 312 PAL rows at `3928227/65536`
//!    or `3276800/65536 = 50` fields/s, with
//!    scanline intervals rounded down in its fixed-point CPU cycle
//!    accumulator. Its PAL1 and PAL2 differ in output width. Neither
//!    emulator confirms the exact half-line phase. A GDO-203 conversion
//!    report lists `49090000` and `50000000` oscillator labels for
//!    NTSC/PAL and concerns a separate Anvil board (official \[1]\[3] for
//!    NTSC design, single-source \[6]\[7]\[11], U-1005 and U-1006).
//!
//!    DSPP advances on the system-side clock while output cadence comes
//!    from the audio oscillator and the programmed serial dividers.
//!    Portfolio describes about 568 system ticks per pair. At 25 MHz the
//!    exact ratio is `250000/441` system ticks per pair. For edge-aligned
//!    domains this means 47 intervals containing 566 ticks and 394
//!    containing 567 in each 441-pair repetition. The 568 SDK budget is
//!    not an exact divider. The earlier audio-locked design point named
//!    in the vendor spec was `50097600 = 2 * 568 * 44100` at S. The
//!    documented FZ-1 uses 50 MHz. The vendor design can also trigger DSPP
//!    restart from its own programmable counter. Opera runs DSPP on a
//!    44.1 kHz accumulator callback with a 568-tick budget. MAME clocks
//!    DSPP at twice its modeled 12.5 MHz CLIO input and schedules DAC
//!    delivery at 44100 separately. The period audio folio budgets
//!    565 issue ticks from integer division followed by a one-tick
//!    allowance. The instruction budget, phase and restart selection
//!    remain U-1007 (official \[1]\[3]\[4]\[12],
//!    single-source \[6]\[7]).
//!
//! 7. **Exact grid and narrow fields for [#451].** For reduced clock
//!    frequencies `f_i = p_i/q_i` in Hz, the minimum integer tick rate is
//!    `T = lcm(p_i)`, with period `T/p_i * q_i`. In these profiles the
//!    reduced denominators have GCD 1. LCM inputs at stock are
//!    S, B, ARM, DSPP, video root/bus/pixel, 16934400, 44100 and 48000.
//!    Include the oscillators even where the CPU or serializer uses a
//!    divided signal. Scanline/field events derive from pixel counts and
//!    use the same grid, including the half-line. The stock N and A-N
//!    grids are equal because 540000000 divides the full stock NTSC grid
//!    264600000000 (264600000000 / 540000000 = 490). P and A-P are equal
//!    as well.
//!
//!    Audit every multiplier exposed by pinned Opera as exact rationals.
//!    In this calculation the effective system root is `S * m` for
//!    the overclocked ARM, bus, CEL and timers. Opera charges timer
//!    visits a fixed number of ARM cycles, so they also speed up with
//!    its CPU option. Retain the stock clock for DSPP and the audio,
//!    video and CD cadence. The values above stock model
//!    a scheduler option, with no retail oscillator change implied.
//!    Stock and all thirteen other Opera multiplier options
//!    (`0.5x`–`4.0x`, pinned `libretro_core_options.c:78-91`) are grouped
//!    by identical grid results.
//!
//!    ```text
//!    Profile   ARM multiplier(s)                                     T ticks/s        Pixel ticks     Full line ticks
//!    N/A-N     1/2, 3/5, 7/10, 4/5, 9/10, 1, 6/5, 3/2, 9/5, 2, 3, 4  264600000000          21560            16816800
//!    N/A-N     8/5                                                   529200000000          43120            33633600
//!    N/A-N     11/10                                                2910600000000         237160           184984800
//!    P/A-P     1/2, 3/5, 7/10, 4/5, 9/10, 1, 6/5, 3/2, 9/5, 2, 3, 4  15611400000000      1058400           999129600
//!    P/A-P     8/5                                                 31222800000000        2116800          1998259200
//!    P/A-P     11/10                                              171725400000000       11642400         10990425600
//!    ```
//!
//!    ADR-0031 gives `ClockDef` a nonzero u64 period and u64 phase.
//!    Reduce phases modulo the period. Physical phase relationships
//!    remain open. Field cut offsets, line lengths and span timing use
//!    u64 ticks, including any clipped prefix. PAL 11/10 now fits even
//!    with a 5495212800-tick half-line prefix. Keeping the stock root
//!    and scaling ARM alone or ARM plus B gives the same table except
//!    that 8/5 shares the stock grid.
//!
//!    The PAL rate in each row is divisible by the corresponding NTSC
//!    rate. The least grid across all rows is 343450800000000 ticks/s.
//!    Its 44100 and 48000 periods (7788000000 and 7155225000) fit, but
//!    the absolute timestamp horizon falls to about 14.9 hours.
//!    ADR-0026 retains the smaller stock grids and multiplier allowlist.
//!    Keep offsets line-local. A field takes 4414410000 ticks on stock
//!    NTSC and 312228000000 on stock PAL. A sector at 75/s takes
//!    588 CD-DA pair periods, or 208152000000 ticks on stock PAL.
//!    Check derived counts such as programmed CLIO timer laps for
//!    overflow independently of the primitive periods. The audit covers
//!    nominal edges without asserting physically coincident reset edges
//!    (timing assumptions \[1]\[3]\[6]\[7], field definitions \[13]).
//!
//!    The following comparisons use the former u32 timing limits.
//!    ADR-0031 widens those fields while retaining u64 timestamps.
//!    Treating alternate source rates as exact makes a material
//!    difference. Literal MAME NTSC root 49090000 gives a stock grid of
//!    1298921400000000, a 44100 period of 29454000000 and a line of
//!    82555200000 ticks. Literal 24545400 gives 10824521400000000,
//!    245454000000 and 687960000000 respectively. Both fail the
//!    audio period and line checks at stock, so none of the listed
//!    overclocks rescue them. Opera also multiplies its ARM frequency
//!    in binary32 before converting to an integer. Reinterpreting
//!    1.2× through that arithmetic can give 15000001 Hz. Using that
//!    value and its doubled bus clock makes stock-audio periods
//!    90000006000000 (N) and 5310000354000000 (P), both out of range.
//!    The multiplier table uses exact rational settings. MAME PAL
//!    has the P grid and full line limit above. A separate exact
//!    model of Opera's configured raster rate,
//!    combining system, audio and configured line rates (263x/312x field)
//!    with no hardware pixel clock, gives
//!    91121510428200000000 ticks/s at NTSC stock (exceeding `u64::MAX`) and a line of
//!    5780275200000000. That is a bound for synthesizing the configured
//!    fraction, not a reconstruction of Opera's rounded accumulator.
//!    The analogous PAL stock values are 3439800000000 and 220500000,
//!    with worst case 37837800000000 and 2425500000 at 11/10 (44.1 kHz
//!    period 858000000). These are separate comparisons, not hardware
//!    profile rates. Arithmetic overflow in the LCM itself must be
//!    checked before narrowing, independently of period/offset fitting.
//!
//! 8. **Cold state, warm reset and interrupt routing.** The ARM60 resets
//!    to supervisor mode at vector 0 with IRQ and FIQ masked. The data
//!    sheet leaves the saved reset PC and status undefined. Hardware
//!    PON sets CLIO status bit 0, clears other cause latches and disarms
//!    the watchdog. Firmware sets safe MADAM controls and initializes
//!    RAM before use. Battery SRAM survives power cycles and soft resets.
//!    Physical RAM and VRAM startup data are unspecified in the available
//!    reference. For reference replay Opera allocates zeroed DRAM, VRAM,
//!    absent ROM2 and fresh SRAM, resets CPU registers and starts video
//!    and timers at their emulated origins. Its cold CLIO starts with
//!    the power-on bit set, blank pending and enables, zero raster
//!    comparisons, expansion control `80` and timer slack 64. MADAM
//!    exposes ID `01020000`, the configured memory-size fields and an
//!    idle CEL with player-bus DMA length `FFFFFFFC`. MAME uses FF for
//!    fresh SRAM, disabled comparisons and slack 336. These are recorded
//!    initial model states, before firmware writes (official \[1]\[3]\[5],
//!    single-source \[6]\[7], U-1008).
//!
//!    A software reset is requested through CLIO status bit 4. With bit
//!    5 set it also resets the DIPIR path, leaves a distinct status in
//!    bit 6 and reinitializes the expansion interface. The ROM branches
//!    on the reset cause, then clears the acknowledged cause bits by
//!    writing zeros to their positions. Plain soft reset
//!    stops CEL and preserves RAM, video sequencing, timer and most
//!    controller state in Opera. It resets the DSPP and uses the
//!    interrupted PC and CPSR for the reset banks. On a DIPIR reset, both
//!    emulators shift active media-change latches into previous-device state
//!    (`DPR == 1` -> `0x4000 | dev`, `DPR == 0` -> `0x0000`, erasing stale
//!    `OLDDPR`), while the official specification (§3.22.1, \[3] pp. 103–104)
//!    clears CLIO's XBUS host interface (`exp_ctl = ARMCTL`, `dev_sel = 0`,
//!    `xfrcnt = 0`, `type0_4 = 0`, `DMAREQEN[20] = 0`) without resetting
//!    external XBUS devices (`top-clio` §4 note 15, `U-1078`). Opera resets
//!    its XBUS controller object while retaining external devices; MAME's warm
//!    callback resets the ARM, reinstalls the overlay and selects ROM1. The
//!    vendor also describes watchdog rollover (`ROD`, cause bit 1, cold-like
//!    chip reset) and a diagnostic restart pin with reduced reset scope.
//!    Across `ROD`, official *Opera Hardware Addresses* (\[14] pp. 22–24, 27)
//!    specifies `(R) -> no change` for CLIO `HCNT`, `VCNT` (including `F0`),
//!    `VINT0`, `VINT1`, and timer count/backup registers (`0x0100..=0x017C`),
//!    while clearing `INT0`/`INT1` pending & enables, `SetMode`/`ClrMode`,
//!    `BADBITS` (`0x0058`), `AUDIN`/`AUDOUT`, `ADBIO` DDR, timer control words
//!    (`0x0200..=0x020C`), XBUS host, and `WDOG`, and setting `CSTATBITS = RODBIT`.
//!    Stage 2 `Clio::watchdog_reset` MUST therefore stop using a full
//!    `ClioState::power_on` overwrite for those preserved fields so live
//!    raster phase, `VINT0`/`VINT1`, and timer counts/backups survive `ROD`
//!    and BIOS `VCNT` polling (`VCNT == 10`) after reboot advances without
//!    stalling at `0` (`top-clio` §5 note 17).
//!    Timing of those inputs, effects of reset with a grant in flight
//!    and differences in watchdog behavior on Anvil are open (official
//!    \[3]\[4]\[5]\[14], single-source \[6]\[7], U-1008 and U-1009).
//!
//!    CLIO combines enabled sources into the ARM60 fast interrupt path
//!    (active-low nFIQ, vector `1C`, CPSR F gate). The ARM also has nIRQ
//!    (vector `18`, CPSR I gate). The period production design leaves nIRQ
//!    unconnected and reserves it for development or diagnostics. Both
//!    emulator board paths use FIQ for CLIO.
//!    MADAM contributes DMA-completion events to CLIO and separately
//!    reports bus faults. The period primary and secondary source
//!    numbering is given below. Pending and enable are independent,
//!    with write-one set/clear ports. Both references derive primary
//!    bit 31 from enabled secondary pending and let that summary
//!    assert FIQ independently of a software-cleared primary enable.
//!    The period architecture distinguishes edge-latched from live
//!    level inputs and prohibits changing FIQ while MCLK is high.
//!    Opcode/edge boundary, acknowledgment and reassertion still need
//!    a board trace (official \[3]\[4]\[5], consensus \[6]\[7], U-1010).
//!
//!    ```text
//!    Group     Bits       Source
//!    Primary   0,1        VINT0, VINT1
//!    Primary   2          XBUS peripheral request
//!    Primary   3–10       Timer 15,13,11,9,7,5,3,1 underflow
//!    Primary   11         DSPP program interrupt
//!    Primary   12–15      Four DSPP-to-RAM DMA requests/completions
//!    Primary   16–28      Thirteen RAM-to-DSPP DMA requests/completions
//!    Primary   29,30,31   Expansion DMA, software request, secondary summary
//!    Secondary 0,1,2,3    Player-bus DMA, media-change DIPIR, power-down,
//!                         DSPP program load
//!    Secondary 4–7        DMA to/from UNCLE, DMA to/from external device
//!    Secondary 8–10       Hardware fault summary, DSPP underrun/overrun
//!    Secondary 11–13      Anvil CD DMA 0/1 and overflow
//!    ```
//!
//!    The list identifies bit assignments including optional hardware.
//!    A timed edge is only qualified for a modeled or measured source.
//!    Opera raises both VINT compares on line equality. MAME's scan
//!    callback raises VINT1 and leaves VINT0 and field gating open.
//!    The community map reports proposed even-field VINT0 and odd-field
//!    VINT1 restrictions that differ from both references.
//!    XBUS status/data-ready or enabled media events can request FIQ
//!    through the expansion controller. Exact FIFO reassertion, board
//!    VINT parity, Anvil secondary sources and coincident events are
//!    U-1006, U-1010 and U-1011 (official \[3]\[4], single-source \[6]\[7]\[9]).
//!
//! 9. **Timers.** Each 16-bit count and reload is accessed with a word
//!    transfer using D15:0. Each control nibble uses bit 0 for count
//!    enable, bit 1 for reload and bit 2 for cascade. Bit 3 remains
//!    unresolved. The period design scans in
//!    increasing timer order for four bus ticks per slot. The next
//!    visit is `64 + slack` bus ticks later. A preset N underflows
//!    after N+1 enabled visits. Underflow reloads or leaves FFFF and
//!    disables counting. A cascaded timer consumes an underflow from
//!    its predecessor. Only odd-numbered timers raise FIQ. The design
//!    considered omitting the even timer hardware. Both emulator
//!    models expose 16 timers. Opera steps individual slots in its
//!    cycle accumulator and ignores the fourth nibble bit when
//!    evaluating count. MAME steps a whole lap together and clamps
//!    slack to 11 bits. Opera masks slack to 10 bits. With slack 336
//!    at stock, one lap is exactly 400 bus ticks or 16 µs.
//!    Firmware calibrates slack against video and
//!    can pair timers for longer intervals. Set/clear timing relative
//!    to a visit, watchdog cadence and timer 0 carry remain open
//!    (official \[3]\[4], single-source \[6]\[7], U-1009 and U-1012).
//!
//! 10. **Board and firmware identity.** This is an evidence table for
//!     stock retail profiles. Every populated ROM SHA-1 in the table
//!     identifies 1048576 bytes. No image was read for this spec.
//!     The maintainer's six system ROM hashes (and K1/K2) match
//!     `crates/top-content/src/firmware/tdo.rs`. The two rows marked `†`
//!     are catalogue-only (absent from the verified local pool). `GoldStar`'s M/P marks remain a provenance
//!     ambiguity. JP denotes market, not a different NTSC clock.
//!
//!     ```text
//!     Board / market             Video     ASIC              ROM1 SHA-1                                 ROM2    Boot inventory
//!     FZ-1 US                    N         Discrete          34bf189111295f74d7b7dfc1f304d98b8d36325a   —       A
//!     FZ-1 JP                    N         Discrete          ec7ec62d60ec0459a14ed56ebc66761ef3c80efc   K1      B
//!     FZ-1 EU                    P         Discrete               1d0db81e171ebc1d07cefc8ce8ab082306186e56†  —       C
//!     FZ-10 US early             N         Discrete               3c912300775d1ad730dc35757e279c274c0acaad   —       B
//!     FZ-10 US late              A-N       Anvil rev. 4           Unresolved board/ROM1 association          —       C
//!     FZ-10 EU (FZ-10E)          A-P       Anvil                  a900371f0cdcdc03f79557f11d406fd71251a5fd   —       D
//!     FZ-10 JP early             N         Discrete (provisional) fe7f9c9c6a98910013bf13f2cf798de9fea52acd†  K1?     B
//!     FZ-10 JP late (FZ-10JA)     A-N       Anvil             Unresolved board/ROM1 association          K2      C
//!     GoldStar GDO-101M US       N         Discrete          c4a2e5336f77fb5f743de1eea2cda43675ee2de7   —       B
//!     GoldStar GDO-101P          P?        Unresolved        Same digest attributed to M and P           ?       C
//!     Sanyo TRY IMP-21J JP       N         Discrete/Preen    b01c53da256dde43ffec4ad3fc3adfa8d635e943   ?       B
//!
//!     ROM2 ID     SHA-1
//!     K1          884515605ee243577ab20767ef8c1a7368e4e407
//!     K2          2e857b957803d0331fd229328df01f3ffab69eee
//!     ```
//!
//!     Dash means no separately fitted bank is documented for the row.
//!     The community catalogue associates K1 with early Panasonic JP
//!     boards and K2 with FZ-10JA Anvil. MAME pairs the unresolved early
//!     JP FZ-10 ROM1 with K2 and uses K1 as a provisional stand-in for
//!     TRY. Its `GoldStar` digest is labeled GDO-101M, while the community
//!     catalogue labels that digest GDO-101P. Do not equate the two
//!     physical boards on a shared hash label. Region strap, ASIC
//!     population and a verified firmware pairing are required to
//!     qualify each unresolved row (single-source \[6]\[7]\[9]\[10]\[11],
//!     U-1004 and U-1013).
//!
//!     Anvil advertises a different revision family and includes CLIO
//!     encoder control at offset 0x10, sampled `SlowBus` state at 0x14 and
//!     MADAM feature bits at 0x44. The period headers expose additional
//!     audio input polarity/sync and CD DMA flags. FZ-10E firmware
//!     branches into the high ROM window early. The later FZ-10 board
//!     survey and `GoldStar` board parts record identify Anvil rev. 4.
//!     The latter `GoldStar` specimen is from the GDO-202 family, outside
//!     the GDO-101 rows. TRY has a reported MADAM ID `01022000`.
//!     These distinctions are insufficient to infer all reset readback
//!     values or to identify an ASIC from the ROM alone. Pinned Opera
//!     reports generic Green revisions and lacks a separate Anvil
//!     register model in the board paths cited here (official
//!     \[2]\[4], single-source \[6]\[7]\[9]\[11], U-1013).
//!
//! 11. **Firmware-to-Portfolio boot.** The common path for each retail
//!     row is the following. Exact per-ROM module manifests are U-1014.
//!
//!     - ARM executes through the reset shadow with both interrupt
//!       masks set. Firmware branches to permanent ROM, reads CLIO
//!       reset status, and selects the cold or resume path. The
//!       vendor cold path sets safe memory controls, releases the
//!       shadow, primes DRAM refresh and VRAM, probes bank sizes,
//!       configures video/audio and continues diagnostics in RAM
//!       (official \[3]\[5], FZ-1/FZ-10 corroboration \[9]).
//!     - ROM firmware initializes devices and runs the media detection
//!       and verification path (DIPIR), including the warm media-change
//!       path. XBUS reaches the drive for disc class and data.
//!       Retail firmware authenticates the disc's boot content before
//!       transferring control to it. Missing or rejected application
//!       media leaves firmware in the built-in interface. Red Book audio can run
//!       the ROM player without any Portfolio boot files. See [#445] for
//!       CD state and the authentication handoff (official \[3]\[12],
//!       single-source \[9]\[10]).
//!     - The ROM can start its own base system environment. For an
//!       application CD, reports describe loading newer compatible OS
//!       components from the verified disc when present. Portfolio
//!       startup initializes RAM vectors and kernel state, starts the
//!       operator and filesystem services, mounts the boot volume and
//!       starts the disc's `LaunchMe` task under the shell. Disc-dependent
//!       files include `LaunchMe`, title assets and the disc's supplied
//!       System modules and drivers. The exact ROM-vs-disc ownership of
//!       the running modules depends on the BIOS and the disc. Developer
//!       builds support separate ROM-application and disc boot contexts
//!       (official \[4]\[12], single-source \[10], U-1014).
//!
//!     ROM inventory evidence per row (the A–D annotations above) is
//!     single-source catalogue evidence \[10]. A reports audio,
//!     graphics and math version metadata from the early generation.
//!     B reports later audio, graphics and math metadata. C has no
//!     qualified module inventory for that exact board and firmware.
//!     D names the ROM kernel (Sherry), operator, filesystem, Event
//!     Broker and audio folio. All rows use the disc for the application's
//!     `LaunchMe` and title content. For A, B and C, the full ROM kernel,
//!     filesystem, operator and driver sets, and for all rows, the
//!     exact selection of disc replacements, remain open. The SDK
//!     documents ROM Red Book playback across retail boards. A period
//!     FAQ's disc-only description describes application software and
//!     conflicts with a literal reading that ROM contains no OS code
//!     (official \[4]\[12], single-source \[10], U-1014).
//!
//! # Known unknowns
//!
//! - [U-1000] — Reset overlay boundaries, bank and first-write visibility.
//! - [U-1001] — Transient DRAM/VRAM decoding and sizing aliases.
//! - [U-1002] — Subword MMIO and `SlowBus` lanes, waits and side effects.
//! - [U-1003] — Physical mirrors, SPORT and unclaimed bus/abort behavior.
//! - [U-1004] — ROM2 population, absent-bank readback and Anvil alias.
//! - [U-1005] — Oscillator/divider inventory and phase by model and region.
//! - [U-1006] — Raster totals, half-line phasing and VINT parity.
//! - [U-1007] — DSPP execution/restart and DAC/CD-DA phase.
//! - [U-1008] — Cold and warm memory, register and latch state.
//! - [U-1009] — Watchdog and reset sequencing during device activity.
//! - [U-1010] — FIQ pin timing and source acknowledgment.
//! - [U-1011] — XBUS/DIPIR versus MADAM DMA interrupt ordering.
//! - [U-1012] — Timer slot, cascade and slack-write timing.
//! - [U-1013] — ASIC revisions, firmware pairings and regional straps.
//! - [U-1014] — Per-ROM resident modules and disc OS selection.
//! - [U-1078] — Stock FZ-1 BIOS / Portfolio XBUS `ExpCtl`, DIPIR, and MEI cold-boot handoff.
//!
//! # References
//!
//! 1. Panasonic/3DO, [FZ-1 Technical Guide, CPD9310013G0](https://3dodev.com/_media/documentation/manuals/panasonic_fz-1_-_technical_guide_us.pdf),
//!    §§1-2, 2-2, 3-1-1 to 3-1-7, 4-2 and 5-1-3. Official.
//! 2. Panasonic, [FZ-1 C/E service manual](https://3dodev.com/_media/documentation/manuals/panasonic_fz-1_-_service_manual_ca_eu.pdf),
//!    §§1-4, 1-5 and logic board parts list, and
//!    [FZ-10E Service Manual IMD9504003C2](https://www.scribd.com/document/620147373/Panasonic-3DO-FZ-10-Service-Manual-E-For-UK),
//!    block explanation, Anvil pin functions and oscillator parts. Official.
//! 3. The 3DO Company, [Opera Hardware Specification](https://3dodev.com/_media/documentation/hardware/opera/opera_-_specification_1993-08-18_.pdf),
//!    surviving scan with 1993-11-16 footer. Printed pp. 15–16 (clocks),
//!    20–24 (decode), 30–31 (`SlowBus`), 69–74 (FIQ/timers/audio),
//!    97–104 (peripherals and expansion), 110–116 (reset/watchdog).
//!    Official design intent with unfinished and preproduction details.
//! 4. The 3DO Company, [Portfolio source, public mirror](https://github.com/trapexit/portfolio_os/tree/bee7b0c8e4287083c73cb5497b658880c9e7af8e),
//!    at `bee7b0c8e4287083c73cb5497b658880c9e7af8e`.
//!    `src/includes/madam.h:20–134,216–306`;
//!    `src/kernel/includes/clio.h:19–96,130–219,250–338,347–435,443–464`;
//!    `src/kernel/mem.c:314–386`; `src/dipir/dipirutils.c:43–83`;
//!    `src/kernel/exceptions.c:45–73,199–244,289–340,412–441`;
//!    `src/app/oper/sportdev.c:52–61,114–138,288–326`;
//!    `src/app/oper/sportxfer.s:108–119,178–192`;
//!    `scripts/3DOBoot.doc:5–28`;
//!    `src/kernel/startup.s:74–117,217–290`;
//!    `src/audio/audiofolio/dspp_instr.c:220–245`. Period interface and
//!    development boot evidence.
//! 5. GEC Plessey, [ARM60 Datasheet, issue 0.81](https://3dodev.com/_media/documentation/hardware/arm60_datasheet_-_gec_plessey_semiconductors.pdf),
//!    pin descriptions, memory organization, interrupts and reset.
//!    Official for the CPU; board wiring comes from \[1]\[3].
//! 6. Libretro Opera, [pinned source](https://github.com/libretro/opera-libretro/tree/ad9d717a44076282f059830ddf52f716bbd844d2)
//!    at `ad9d717a44076282f059830ddf52f716bbd844d2`.
//!    `libopera/opera_arm.c:99–117,160–177,790–853,1976–1984,1993–2190,2255–2264`;
//!    `libopera/opera_mem.c:98–159,161–197`;
//!    `libopera/opera_madam.c:400–482,884–896,1047–1053,1502–1507,2881–2887`;
//!    `libopera/opera_clio.c:57–74,110–140,333–359,464–571,612–805,808–878,903–1074`;
//!    `libopera/opera_3do.c:74–114,149–205,209–245`;
//!    `libopera/opera_diag_port.c:41–114`;
//!    `libopera/opera_clock.c:10–35,106–166,253–271,310–377`;
//!    `libopera/opera_timing.h:4–7`, `libopera/opera_region.c:36–65`;
//!    `libopera/opera_dsp.c:49,1015–1016,1041–1049,1444`;
//!    `libopera/opera_xbus.c:74–139,174–191,242–278,309–381`;
//!    `libopera/opera_sport.c:39–66,176–206`;
//!    `libopera/opera_bios.c:33–148,168–203`;
//!    `libretro_core_options.c:41–288`.
//! 7. MAME, [3DO driver](https://github.com/mamedev/mame/blob/043dda967f580d5d926124c2f866b9e5ce46f663/src/mame/misc/3do.cpp),
//!    [3DO misc/SVF](https://github.com/mamedev/mame/blob/043dda967f580d5d926124c2f866b9e5ce46f663/src/mame/misc/3do_m.cpp),
//!    [MADAM device](https://github.com/mamedev/mame/blob/043dda967f580d5d926124c2f866b9e5ce46f663/src/mame/misc/3do_madam.cpp)
//!    and [CLIO device](https://github.com/mamedev/mame/blob/043dda967f580d5d926124c2f866b9e5ce46f663/src/mame/misc/3do_clio.cpp)
//!    at `043dda967f580d5d926124c2f866b9e5ce46f663`.
//!    `src/mame/misc/3do.cpp:58–89,117–179,340–422,425–498,502–604,674–775,838–851`;
//!    `src/mame/misc/3do_m.cpp:7–43,76–229`;
//!    `src/mame/misc/3do_madam.cpp:62–63,123–166,468–595,605–733`;
//!    `src/mame/misc/3do_clio.cpp:50–59,138–155,250–535,536–704,704–829,830–927`.
//! 8. Libretro Opera, [historical option definitions](https://github.com/libretro/opera-libretro/blob/899ef5ea8b2c4c2265c65709ab7461d3257bef5e/libretro_core_options.c#L315-L384)
//!    at `899ef5ea8b2c4c2265c65709ab7461d3257bef5e`,
//!    `libretro_core_options.c:315–384`.
//! 9. 3DO Development Repo, [Memory Mappings](https://3dodev.com/documentation/hardware/opera/memory_mappings),
//!    [Memory Configurations](https://www.3dodev.com/documentation/hardware/opera/memory_configurations),
//!    [BIOS Information](https://3dodev.com/documentation/software/opera/bios_information)
//!    and [Terminology](https://3dodev.com/documentation/terminology_and_specifications).
//!    Community register and firmware notes, single-source where uncorroborated.
//! 10. Maintainer-provided #433 SHA-1 inventory and 3DO Development Repo
//!     [ROM metadata](https://3dodev.com/software/roms) and
//!     [compatibility notes](https://3dodev.com/documentation/games/region_locks_and_compatibility).
//!     The [period FAQ](https://www.cs.cmu.edu/afs/cs.cmu.edu/Web/People/buffa/videogames/3do_faq2.4.html)
//!     describes the disc OS and the nominal hardware. Metadata only.
//! 11. The Visual Archive, [FZ-10 board survey](https://archive3do.com/retail-panasonic-fz-10/)
//!     and [TRY board survey](https://archive3do.com/sanyo-try-imp-21j-2/),
//!     3DO Development Repo [Anvil NTSC/PAL Region Mod](https://3dodev.com/documentation/hardware_mods/anvil_ntsc_pal_conversion)
//!     and `RetroTechCollection` [TRY revision notes](https://retrotechwiki.com/Sanyo_IMP-21J_TRY_3DO).
//!     Single-source board observations for the named specimens.
//! 12. The 3DO Company, Portfolio SDK, [Audio Hardware](https://3dodev.com/documentation/development/opera/pf25/ppgfldr/mgsfldr/mpgfldr/audio_hardware),
//!     [Audio Software](https://3dodev.com/documentation/development/opera/pf25/ppgfldr/mgsfldr/mpgfldr/audio_software),
//!     [Starting and Ending Tasks](https://3dodev.com/documentation/development/opera/pf25/ppgfldr/pgsfldr/spg/starting_and_ending_tasks)
//!     [CD-ROM Mastering Guide](https://3dodev.com/documentation/development/opera/pf25/ppgfldr/smmfldr/cdmfldr/cd_rom_mastering_guide)
//!     and [File System Interface](https://ext.3dodev.com/3DO/Portfolio_2.5/OnLineDoc/DevDocs.backup/ppgfldr/pgsfldr/spg/11spg001.html).
//!     Official software-visible behavior.
//! 13. `TopEmu` [#451], `crates/top-time/src/lib.rs:412–417,941–1112` and
//!     `crates/top-bus/src/av.rs:90–119,193–205,311–360`. Clock and
//!     output range constraints. [Epic #422](https://github.com/Tower-of-Power/topemu/issues/422)
//!     supplies D1 (reference hierarchy) and D13 (hardware availability)
//!     through the [approved plan](https://plans.paulo.dev/p/m-3do-3do-interactive-multiplayer-cf4ba76b).
//! 14. The 3DO Company, [Opera Hardware Addresses](https://3dodev.com/_media/documentation/hardware/opera/opera_-_hardware_addresses_1993-10-20_.pdf),
//!     surviving scan with 1993-11-16 footer, §§1.0, 2.0–2.4 (pp. 4–31,
//!     36). Official revision-specific register map.
//!
//! Research exposure includes the two pinned emulator sources, the
//! historical Opera option definitions and the original Portfolio files
//! named above. FreeDO/4DO and Phoenix were not run or inspected. No
//! original media and no real console or emulator trace were used. No
//! `hw-measured` confidence is claimed. The Stage 1 researchers who
//! authored and updated this specification (including the `U-1001` /
//! cold-boot POST update, the `U-1078` XBUS/DIPIR handoff update, and the
//! `U-1039` SPORT/`ABORT`/`PRIVINT`/`ROD` update) read pinned Opera, MAME
//! and Portfolio source and will **not implement this component**.
//!
//! Pinned Opera comparison profile for future traces (source inspection
//! only here) is fixed `opera_random_seed=0x00000001`, matched retail
//! ROM/ROM2 and region, stock 2 MiB DRAM and 1 MiB VRAM, CPU 1×, stock
//! CEL, disc nominal 2×, hardware matrix, SWI HLE off, threaded DSP off,
//! RGB565 frontend pixel format and no CLUT bypass or high-resolution mode. All
//! other non-stock overrides are off. The pinned revision exposes no
//! per-game hack switches. The historical `opera_hack_timing_1`,
//! `opera_hack_timing_3`, `opera_hack_timing_5`, `opera_hack_timing_6`
//! and `opera_hack_graphics_step_y` are all off in the baseline if a
//! revision exposes them (\[6]\[8]).
//!
//! [#445]: https://github.com/Tower-of-Power/topemu/issues/445
//! [#451]: https://github.com/Tower-of-Power/topemu/issues/451
//! [U-1000]: https://github.com/Tower-of-Power/topemu/blob/main/docs/unknowns/U-1000-reset-overlay.md
//! [U-1001]: https://github.com/Tower-of-Power/topemu/blob/main/docs/unknowns/U-1001-memory-sizing.md
//! [U-1002]: https://github.com/Tower-of-Power/topemu/blob/main/docs/unknowns/U-1002-bus-widths.md
//! [U-1003]: https://github.com/Tower-of-Power/topemu/blob/main/docs/unknowns/U-1003-unclaimed-bus.md
//! [U-1004]: https://github.com/Tower-of-Power/topemu/blob/main/docs/unknowns/U-1004-rom2-bank.md
//! [U-1005]: https://github.com/Tower-of-Power/topemu/blob/main/docs/unknowns/U-1005-clock-sources.md
//! [U-1006]: https://github.com/Tower-of-Power/topemu/blob/main/docs/unknowns/U-1006-raster-cadence.md
//! [U-1007]: https://github.com/Tower-of-Power/topemu/blob/main/docs/unknowns/U-1007-dspp-clock-phase.md
//! [U-1008]: https://github.com/Tower-of-Power/topemu/blob/main/docs/unknowns/U-1008-power-on-state.md
//! [U-1009]: https://github.com/Tower-of-Power/topemu/blob/main/docs/unknowns/U-1009-reset-domains.md
//! [U-1010]: https://github.com/Tower-of-Power/topemu/blob/main/docs/unknowns/U-1010-firq-edge.md
//! [U-1011]: https://github.com/Tower-of-Power/topemu/blob/main/docs/unknowns/U-1011-xbus-interrupt-order.md
//! [U-1012]: https://github.com/Tower-of-Power/topemu/blob/main/docs/unknowns/U-1012-timer-slots.md
//! [U-1013]: https://github.com/Tower-of-Power/topemu/blob/main/docs/unknowns/U-1013-board-revisions.md
//! [U-1014]: https://github.com/Tower-of-Power/topemu/blob/main/docs/unknowns/U-1014-firmware-module-inventory.md
//! [U-1078]: https://github.com/Tower-of-Power/topemu/blob/main/docs/unknowns/U-1078-tdo-roadrash-stock-handoff.md
