// SPDX-License-Identifier: MPL-2.0
//! Game Boy Advance system bus and Game Pak wait-state controller (AGB `SoC`).
//!
//! **Used in** AGB-001, AGS-001/101 and OXY-001 GBA mode. DS and DS Lite
//! compatibility mode is mentioned only where its address decode differs.
//!
//! **Overview.** The ARM7TDMI and DMA channels share a little-endian memory
//! map at 16,777,216 Hz. The video controller contends for its own memory
//! ports. All times below are board clocks, with the base clock included.
//! N means non-sequential and S means sequential. ARM supplies the access
//! class and whether an access is an instruction fetch, data or locked cycle.
//!
//! ## Memory map and bus timing
//!
//! Each row gives the cost of 8/16/32-bit transfers, with no DMA or PPU
//! contention and with Game Pak prefetch disabled. Programmed timings replace
//! the default WAITCNT costs. The open-bus rows also specify write timing.
//!
//! ```text
//! Address range        Region                  Bus   N 8/16/32  S 8/16/32
//! 00000000–00003FFF    BIOS ROM, 16 KiB          32    1/1/1      1/1/1
//! 00004000–01FFFFFF    Open bus                 —     1/1/1      1/1/1
//! 02000000–02FFFFFF    EWRAM, 256 KiB            16    3/3/6      3/3/6
//! 03000000–03FFFFFF    IWRAM, 32 KiB             32    1/1/1      1/1/1
//! 04000000–04FFFFFF    MMIO, sparse             32    1/1/1      1/1/1
//! 05000000–05FFFFFF    Palette RAM, 1 KiB        16    1/1/2      1/1/2
//! 06000000–06FFFFFF    VRAM, 96 KiB              16    1/1/2      1/1/2
//! 07000000–07FFFFFF    OAM, 1 KiB                32    1/1/1      1/1/1
//! 08000000–09FFFFFF    Game Pak ROM, WS0         16    5/5/8      3/3/6
//! 0A000000–0BFFFFFF    Game Pak ROM, WS1         16    5/5/10     5/5/10
//! 0C000000–0DFFFFFF    Game Pak ROM, WS2         16    5/5/14     9/9/18
//! 0E000000–0FFFFFFF    Game Pak backup           8     5/5/5      5/5/5
//! 10000000–FFFFFFFF    Open bus                 —     1/1/1      1/1/1
//! ```
//!
//! ## I/O register map
//!
//! Offsets are from `04000000`, spans are inclusive, and masks are hexadecimal.
//! Every row is 16-bit unless indicated. Reset is the reference cold-reset
//! state, before BIOS writes. For write-only fields it describes internal
//! state where relevant. R identifies bits supplied by the device. W marks
//! writable bits including triggers. Other bits in a decoded readable lane
//! read zero. Whole lanes without read decode use open bus except for the
//! explicit zero lanes below. See notes 3 and 6 for access and clock rules.
//!
//! ```text
//! Offset       Name                  R         W          Reset
//! 000          DISPCNT               FFFF      FFFF       0000
//! 002          GREENSWAP             0001      0001       0000
//! 004          DISPSTAT              FF3F      FF38       0003
//! 006          VCOUNT                00FF      0000       00E1
//! 008,00A      BG0CNT,BG1CNT          DFFF      DFFF       0000
//! 00C,00E      BG2CNT,BG3CNT          FFFF      FFFF       0000
//! 010–01F      BG0–3 HOFS/VOFS        —         01FF       0000
//! 020–027      BG2PA,PB,PC,PD         —         FFFF       0100/0/0/0100
//! 028,02C      BG2X,BG2Y (words)      —         0FFFFFFF   0
//! 030–037      BG3PA,PB,PC,PD         —         FFFF       0100/0/0/0100
//! 038,03C      BG3X,BG3Y (words)      —         0FFFFFFF   0
//! 040–047      WIN0H,WIN1H,WIN0V,WIN1V —         FFFF       0000
//! 048,04A      WININ,WINOUT           3F3F      3F3F       0000
//! 04C          MOSAIC                —         FFFF       0000
//! 050          BLDCNT                3FFF      3FFF       0000
//! 052          BLDALPHA              1F1F      1F1F       0000
//! 054          BLDY                  —         001F       0000
//! 060          SOUND1CNT_L           007F      007F       0000
//! 062          SOUND1CNT_H           FFC0      FFFF       0000
//! 064          SOUND1CNT_X           4000      C7FF       0000
//! 068          SOUND2CNT_L           FFC0      FFFF       0000
//! 06C          SOUND2CNT_H           4000      C7FF       0000
//! 070          SOUND3CNT_L           00E0      00E0       0000
//! 072          SOUND3CNT_H           E000      E0FF       0000
//! 074          SOUND3CNT_X           4000      C7FF       0000
//! 078          SOUND4CNT_L           FF00      FF3F       0000
//! 07C          SOUND4CNT_H           40FF      C0FF       0000
//! 080          SOUNDCNT_L            FF77      FF77       0000
//! 082          SOUNDCNT_H            770F      FF0F       0000
//! 084          SOUNDCNT_X            008F      0080       0000
//! 088          SOUNDBIAS             C3FE      C3FE       0200
//! 090–09F      WAVE_RAM (16 bytes)    FF/byte   FF/byte    00/byte
//! 0A0,0A4      FIFO_A,B (words)       —         FFFFFFFF   empty
//! 0B0–0DF      DMA0–3                 see dma.rs for every register
//! 100–10F      Timer 0–3              see timers.rs for every register
//! 120          SIODATA32 (word)      FFFFFFFF  FFFFFFFF   hardware only
//! 120–127      SIOMULTI0–3           FFFF      FFFF       hardware only
//! 128          SIOCNT                by mode  by mode    0000
//! 12A          SIOMLT_SEND/SIODATA8  FFFF/00FF FFFF/00FF  hardware only
//! 130          KEYINPUT              03FF      0000       03FF
//! 132          KEYCNT                C3FF      C3FF       0000
//! 134          RCNT                  C1FF      C1FF (*)   0000
//! 136          IR (prototype only)   zero      ignored    0000 (baseline)
//! 140          JOYCNT                0047      0047       hardware only
//! 150,154      JOY_RECV/TRANS (word)  FFFFFFFF  FFFFFFFF   hardware only
//! 158          JOYSTAT               003A      0030       hardware only
//! 200          IE                    3FFF      3FFF       0000
//! 202          IF                    3FFF      3FFF       0000 (W1C)
//! 204          WAITCNT               DFFF      5FFF       0000
//! 208          IME                   0001      0001       0000
//! 300          POSTFLG (byte)        01        01         00
//! 301          HALTCNT (byte)        zero      80         command only
//! 410          Undocumented (byte)   —         ignored    —
//! 800          Internal WRAM (word)  FF00002F  FF00002F   0D000020
//! ```
//!
//! The PPU and APU rows give the board-facing masks and reset contract.
//! DISPCNT bit 3 and `BGxCNT` bits 4–5 are stored/read in the reference,
//! although GBATEK labels the former CGB mode/read-only and the latter unused.
//! BG0/1 ignore bit 13. Display status bits 0–2 are live. The affine
//! coordinates use 28 bits, signed. FIFO writes supply bytes to the sound
//! block, with a native halfword or word write passed as one transaction.
//! Sound master enable gates PSG and FIFO writes as specified by the APU;
//! SOUNDBIAS and the Direct Sound controls are independent of that gate.
//! `SOUNDCNT_H` FIFO reset bits 11 and 15 and the PSG start bits read zero.
//! PPU reset phase is the reference's measured-handheld-compatibility
//! starting point (VCOUNT 225 in HBlank/VBlank from a 3DS capture). \[1\]\[2\]\[7\]
//!
//! **Serial note.** Hardware map from GBATEK, with mode-selected overlapping
//! registers. SIOCNT masks (R/W) are normal `7F8F/7F8B`, multiplayer
//! `7FFF/7F83` (parent) or `7FFF/7F03` (child), UART `7FFF/7F8F`.
//! RCNT low nibble reads pin states and writes drive outputs in GPIO mode
//! when the corresponding direction is output (*) and bits 9–13 read zero.
//! JOYCNT flags 0–2 are W1C. JOYSTAT bits 1 and 3 are status and bits 4–5
//! are scratch. The pinned NanoBoyAdvance partial serial model stores SIOCNT and RCNT
//! with masks FFFF/FFFF and reset 0000. In that stub, SIOCNT bit 7 starts a
//! timed transfer and stays set until completion. The four delays for
//! SIOCNT bits (12,1) = (0,0), (0,1), (1,0), (1,1) are 512, 64, 2048,
//! 256 clocks. The hardware-only rows have open-bus reads and ignored
//! writes in this reference model. The prototype IR slot reads zero
//! because the serial decoder supplies a zero upper halfword with RCNT.
//! The `sio.rs` device defines the implemented register masks and wire timing
//! for Normal, Multiplayer and GPIO. The board supplies wait states and
//! lane ordering. UART and JOY Bus are separate cuts. \[2\]\[8\]
//!
//! ## Behaviour and quirks
//!
//! 1. **Address decode and alignment (consensus except as marked).** BIOS is
//!    not mirrored. EWRAM and IWRAM repeat at 256/32 KiB, palette and OAM at
//!    1 KiB. VRAM repeats at 128 KiB. Inside that interval, 18000–1FFFF maps
//!    down by 8000, except in bitmap modes 3–5 the 18000–1BFFF subrange
//!    reads zero and discards writes (NanoBoyAdvance, U-2610). MMIO does not
//!    repeat except internal WRAM control every 64 KiB. The three 32 MiB ROM
//!    windows select the same address bits with separate timings. Backup is
//!    mirrored by the chip's own decode (32 KiB SRAM repeats twice in a 64 KiB
//!    window, which repeats across 0E/0F). Use natural alignment on the normal
//!    bus (halfword clears bit 0, word clears bits 0–1) and select the lane
//!    in little-endian order. ARM load rotation and odd signed-halfword
//!    behavior belong to the CPU, and DMA aligns without rotating. Backup
//!    accepts the raw byte address for all widths. \[1\]\[3\]\[4\]
//! 2. **Video contention (consensus, reference timing).** Arbitration is per
//!    port (palette, BG VRAM, OBJ VRAM or OAM), at each clock. For every
//!    required beat advance one clock, then retry if that port is in use by
//!    the PPU. Use OBJ boundary 10000 in tile modes and 14000 in bitmap modes
//!    (reference uses 14000 for modes 6/7 too). Palette and BG VRAM byte
//!    writes duplicate the byte on both lanes of the containing halfword;
//!    OBJ VRAM and OAM byte writes do not affect memory. A palette/VRAM word
//!    costs two 16-bit beats even when both hit the same location's port;
//!    writes take effect low half first. OAM has one 32-bit beat. \[1\]\[4\]
//! 3. **MMIO access (single-source, NanoBoyAdvance).** After one bus clock,
//!    read or write the selected lanes; decompose ordinary wide accesses
//!    low lane first in one bus clock. In particular write DMA count before
//!    its enable, apply KEYCNT as one halfword, read timer count atomically
//!    per halfword, and deliver 32-bit timer writes as one reload/control
//!    transaction. Synchronize video before writes to `000–054`. Explicit
//!    zero lanes in addition to the readable registers' reserved bits:
//!    `066–067,06A–06B,06E–06F,076–077,07A–07B,07E–07F,086–087,08A–08B`,
//!    DMA `CNT_L`, `136–137,142–143,15A–15B,206–207,209–20B,301–303`.
//!    All other holes, write-only video registers and FIFO reads in this
//!    board baseline receive open bus per byte lane, even in a mixed word.
//!    GBATEK describes zero lanes using the larger word's decode instead.
//!    Emulator debug/log ports are outside the hardware map. \[1\]\[2\]
//! 4. **Open bus (single-source, NanoBoyAdvance).** Return the appropriate
//!    byte/halfword lane from the following word, using the aligned transfer
//!    address, then apply any ARM load rotation at the CPU. The preceding
//!    completed DMA transaction takes priority and selects the shared DMA
//!    residue; an ordinary CPU bus transaction replaces that provenance,
//!    including an open-bus read. Otherwise ARM uses the newest pipeline
//!    word (`instruction address +8` during its data access). In Thumb, P0
//!    and P1 are the older and newer pipeline halfwords (`+2,+4`).
//!    Tuples below are (low, high). The alignment test is visible R15 bit 1.
//!
//!    ```text
//!    Thumb execution region          bit 1 clear   bit 1 set
//!    EWRAM, palette, VRAM and ROM    (P1,P1)       (P1,P1)
//!    BIOS and OAM                    (P0,P1)       (P1,P1)
//!    IWRAM                           (P0,P1)       (P1,P0)
//!    Other                           (0,0)         (0,0)
//!    ```
//!
//!    GBATEK describes BIOS/OAM as `(+4,+6)` or `(+2,+4)` for the two
//!    respective alignments, and IWRAM as retaining one half of earlier bus
//!    data. Mesen2 maintains byte-lane latches for IWRAM and other internal
//!    accesses. The table above is the pipeline approximation (U-2611).
//!    This residue is independent of Game Pak prefetch. \[1\]\[3\]\[9\]
//! 5. **BIOS protection and boot flag (single-source where noted).** With
//!    visible R15 in the 16 KiB BIOS, any successful BIOS read refreshes the
//!    protected latch with the aligned 32-bit ROM word in NanoBoyAdvance.
//!    GBATEK calls it the last fetched opcode; the difference is a BIOS data
//!    read as the last successful access (U-2612). An outside execution
//!    context receives the retained BIOS word (reset zero) with lane select,
//!    independent of the regular open-bus word. A write to BIOS is ignored.
//!    BIOS-only writes to POSTFLG OR in bit 0, so a warm jump through the
//!    reset vector can see a flag set by the BIOS. Outside BIOS neither
//!    POSTFLG nor HALTCNT can be written. A halfword at `300` applies
//!    POSTFLG and then HALTCNT as independent byte lanes. See `irq.rs` for
//!    low power. \[1\]\[2\]\[3\]
//! 6. **WAITCNT and cartridge transfers (consensus unless marked).** Bits
//!    0–1 select backup wait. WS0 first/second selectors are 2–3/4, WS1
//!    5–6/7 and WS2 8–9/10. First and backup selector codes 0–3 cost
//!    `5,4,3,9` clocks. Second selector 0/1 costs `3/2` for WS0,
//!    `5/2` for WS1 and `9/2` for WS2. Bits 11–12 store PHI clock select
//!    (off, board clock divided by 4, by 2, or undivided); the baseline has
//!    no PHI pin waveform. Bit 13 reads zero, 14 controls prefetch, 15 is
//!    read-only Game Pak type (0 on GBA). New selections take effect when
//!    the MMIO write completes. ROM bytes use one halfword bus beat. ROM
//!    words use two beats, and the second always uses S. Force the first
//!    beat to N at addresses divisible by 128 KiB and for a CPU ROM access
//!    immediately following any DMA bus access. Normal Game Pak reads
//!    capture the cart address on N; S uses and advances the cart halfword
//!    address latch without recapturing. Outside populated ROM return the
//!    low 16 bits of that latched halfword address per beat. Image-size
//!    mirroring and peripherals in the ROM window belong to the cartridge.
//!    ROM byte writes drive a duplicated byte and word writes drive low
//!    then high halfword in the reference (U-2617). Backup performs a single
//!    8-bit transfer at any width. Reads duplicate the returned byte and
//!    writes select byte `address mod width` from the word or halfword.
//!    No backup chip returns FF. \[1\]\[2\]\[3\]\[5\]
//! 7. **Internal WRAM control (documented, with conflicting decode).**
//!    `04000800–803` is mirrored on the same low 16 address bits throughout
//!    page 04. Read the stored writable fields and zero elsewhere. Reset
//!    `0D000020` maps both RAMs. Bit 5 clear aliases EWRAM to IWRAM at
//!    IWRAM speed. Bits 24–27 select `15-field` waits, plus one base clock
//!    per 16-bit beat. Fields D and E give 3/3/6 and 2/2/4 clocks. E works
//!    on AGB-001 and AGS-001/101; OXY-001 locks up at E. F locks up on
//!    those three families. DS/DS Lite GBA mode has no register. Lockup
//!    means no completion of the affected EWRAM access; the MMIO write
//!    itself takes its ordinary clock. Bits 1–2 and 28–31 are preserved
//!    with no known board effect; bit 3 is the CGB boot ROM control (no
//!    effect in GBA mode). GBATEK gives both WRAM disable and a later
//!    report of a swap for bit 0. Use the latter: exchange the 00/01 and
//!    02/03 address pairs before decode, with BIOS protection following
//!    the relocated BIOS (U-2613). NanoBoyAdvance and Mesen2 omit this
//!    register; the reported hardware behavior supplies the contract.
//!    BIOS writes FF to 410, with no demonstrated side effect (U-2614).
//!    \[1\]\[2\]\[9\]
//!
//! ### Game Pak opcode prefetch
//!
//! 8. **Arm a stream (single-source, NanoBoyAdvance).** Reset leaves it
//!    inactive. A ROM code request that misses gets the normal N or S
//!    timing, then arms an empty stream at the next opcode if WAITCNT.14
//!    is set. Its duty is the S cost of one opcode for that region and
//!    width, taken at arming. Thumb queues eight halfword opcodes, ARM
//!    four word opcodes. The in-flight opcode starts with a full duty
//!    countdown. Internal cycles and completed clocks on internal buses
//!    (including internal DMA) advance the countdown. Each completion
//!    adds a contiguous entry. While below capacity and enabled, start
//!    the next opcode immediately with the same duty. \[6\]
//! 9. **Reply or replace (single-source, NanoBoyAdvance).** If the
//!    requested opcode is at the head of the completed queue, pop it and
//!    spend one clock (which advances the stream). If it is the in-flight
//!    opcode with a positive countdown, wait precisely that many clocks
//!    and consume it and any older entries, leaving the following opcode
//!    at the new head. Any other ROM code address discards the old stream,
//!    uses the requested bus timing and may arm a new stream. A CPU branch
//!    that addresses the head can still hit. Internal code accesses do
//!    not explicitly discard the stream. ROM data reads/writes and backup
//!    accesses by either bus master stop it before taking the cartridge.
//!    A stop while R15 is in 08–0D costs one extra clock when 1 clock
//!    remains, or in ARM state when `duty/2+1` clocks remain. This is the
//!    reference's halfword-boundary turnaround. A forced N from note 6
//!    changes miss timing; the reference can still satisfy a hit there.
//!    \[3\]\[6\]
//! 10. **Full and disabled states (single-source, NanoBoyAdvance).** At a
//!     completion that reaches capacity or finds WAITCNT.14 cleared, there
//!     is no successor scheduled: the in-flight address stays at the last
//!     completed address. The reference keeps the stream marked active.
//!     Its countdown stays expired; later steps continue crediting a
//!     completion to the queue without a new duty when still at/above
//!     capacity or disabled. This models its observable consecutive
//!     one-clock head hits after saturation, including beyond the original
//!     buffer. If a completion can extend the burst again (enabled and
//!     occupancy below capacity), it advances the in-flight address and adds
//!     the duty to the countdown. A 1→0 WAITCNT.14 write lets already buffered
//!     data hit and latches a forced N on the next code miss. A rise alone
//!     does not arm a stream. The reference substitutes the WS0 N cost for
//!     a miss whose incoming cost matches the addressed window's S cost;
//!     this test checks the halfword cost first even in ARM state. It then
//!     clears the latch. Ordinary active-stream duties are unchanged by a
//!     WAITCNT rewrite. Mesen2 models halfword granularity, buffer exhaustion
//!     before restart and a boundary-stalled fill. Retain the reference
//!     timing for comparison and keep the silicon differences open under
//!     U-2615/2616. \[2\]\[6\]\[9\]
//!
//! ## Independent test vectors
//!
//! Assume reset, ordinary ROM data, no DMA, and no PPU contention unless
//! specified. Costs refer to transactions, excluding instruction execution.
//!
//! 1. With WAITCNT=0, WS0/1/2 N word reads cost 8/10/14, and S word reads
//!    cost 6/10/18. Write `FFFF` to WAITCNT → `5FFF`; 8-bit backup cost
//!    9 and all three S halfword costs 2. \[1\]\[2\]\[6\]
//! 2. With WAITCNT=0, S word sequence `0801FFFC,08020000` → 6 then 8.
//!    Immediately after a DMA-marked internal access, a CPU S-requested
//!    WS0 word (prefetch disabled) → 8. \[1\]\[3\]\[6\]
//! 3. Write byte AB at `05000401` → read `05000000` as ABAB at one
//!    clock. In mode 0, write halfword 1234 at `06010000`, then byte FF
//!    there → read `06018000` as 1234. In mode 3, `06018000` reads zero.
//!    \[1\]\[4\]
//! 4. In ARM state with newest fetched word `AABBCCDD`, CPU byte read at
//!    `01000002` → BB. CPU word load from `01000001` → `DDAABBCC` after
//!    rotation. In Thumb IWRAM with P0=`1122`, P1=`3344`, aligned and
//!    unaligned visible R15 → `33441122` and `11223344` respectively. \[3\]
//! 5. With a BIOS read of `11223344` as the last legal access, move R15
//!    outside BIOS, then read protected `00000002` as a halfword → `1122`
//!    in one clock. Read `00004002` with CPU open bus `AABBCCDD` → `AABB`.
//!    \[1\]\[3\]
//! 6. AGB, reset: read `04FF0800` → `0D000020` in one clock. Set `0E000020`
//!    through the alias → EWRAM byte/half/word cost 2/2/4. The same test
//!    on OXY enters lockup at the EWRAM access. \[1\]
//! 7. Thumb WS0, WAITCNT=`4000`, N fetch at `08000010` takes 5 clocks and
//!    arms `08000012` with duty 3. After one internal clock, fetch
//!    `08000012` → 2 clocks, not 3. Alternatively after three internal
//!    clocks the same fetch → one clock. \[6\]
//! 8. ARM WS0, WAITCNT=`4000`, first N word at `08000010` takes 8 and
//!    arms duty 6. Wait two internal clocks to leave 4, then do an N
//!    ROM data halfword read while R15 is in ROM → 6 (1 turnaround + 5),
//!    stream inactive. Do the data read after one internal clock instead
//!    → 5. \[3\]\[6\]
//! 9. Thumb WS0, WAITCNT=`4000`, first N halfword takes 5; leave at least
//!    24 internal clocks after arming. Sequential requests at the next
//!    nine opcode addresses cost one clock each under the pinned reference
//!    baseline, including the ninth (U-2615). \[6\]
//! 10. With no active stream and WAITCNT bit 14 just transitioned 1→0,
//!     first WS1 S halfword miss → 5 (WS0 N at reset fields). Set WS0 first
//!     selection 2 before this test to distinguish it: miss → 3; next
//!     WS1 S halfword → 5. \[2\]\[6\]
//! 11. In ARM state with newest fetched word `AABBCCDD`, read halfwords
//!     at `04000136` and `04000138` → `0000` and `CCDD`, respectively.
//!     The RCNT upper half is decoded zero; the neighboring word is open
//!     bus. \[2\]\[3\]
//!
//! ## Known unknowns
//!
//! - U-2610 — bitmap VRAM hole and contention at invalid PPU modes.
//! - U-2611 — Thumb open-bus lanes and I/O hole granularity.
//! - U-2612 — last legal BIOS data transfer versus opcode in protected latch.
//! - U-2613 — internal WRAM remapping, lock and model distinctions.
//! - U-2614 — reset/meaning of port 410 and undocumented I/O decode.
//! - U-2615 — prefetch saturation/restart, 128 KiB boundaries and width changes.
//! - U-2616 — prefetch disable/wait rewrite and cartridge turnaround phases.
//! - U-2617 — cartridge bus write strobes and SRAM/Flash DMA lane selection.
//!
//! ## References
//!
//! 1. Martin Korth, [GBATEK](https://problemkaputt.de/gbatek.htm), local
//!    snapshot `gbatek.htm:490–735,3525–3662,6787–6892`.
//! 2. NanoBoyAdvance \[NBA\], `src/nba/src/bus/io.cc:12–230,233–398,437–562,573–682`
//!    and `src/nba/src/bus/io.hh:98`. Issue #465 designates this reference.
//! 3. \[NBA\], `src/nba/src/bus/bus.cc:26–43,81–351`,
//!    `src/nba/src/arm/arm7tdmi.hh:49–70` and `src/nba/src/arm/handlers/memory.inl:26–58`.
//! 4. \[NBA\], `src/nba/src/bus/bus.hh:128–239`, `src/nba/src/hw/ppu/ppu.hh:45–138`.
//! 5. \[NBA\], `src/nba/include/nba/rom/rom.hh:118–218`.
//! 6. \[NBA\], `src/nba/src/bus/timing.cc:9–171`.
//! 7. \[NBA\], `src/nba/src/hw/ppu/ppu.cc:37–85`,
//!    `src/nba/src/hw/ppu/registers.cc:9–148,151–246`,
//!    `src/nba/src/hw/apu/apu.cc:25–33`, `src/nba/src/hw/apu/registers.cc:8–121,141–165`,
//!    `src/nba/src/hw/apu/channel/quad_channel.cc:17–25,50–118`,
//!    `src/nba/src/hw/apu/channel/wave_channel.cc:16–32,73–131` and
//!    `src/nba/src/hw/apu/channel/noise_channel.cc:18–28,84–139`.
//! 8. Martin Korth, [GBATEK, GBA Serial Communication](https://problemkaputt.de/gbatek.htm#gbacommunicationports),
//!    local snapshot `gbatek.htm:2465–2505,2593–2649,2731–2785,2809–2854,2911–2936`.
//! 9. [Mesen2](https://github.com/SourMesen/Mesen2)
//!    `b9fa69ddc6d0a331fb103fdb5eef6904305703c2`,
//!    `Core/GBA/GbaMemoryManager.cpp:263–293,387–439,589–648`,
//!    `Core/GBA/GbaRomPrefetch.h:61–66,80–146,149–225`.
//!
//! \[NBA\] [NanoBoyAdvance](https://github.com/nba-emu/NanoBoyAdvance)
//! revision `55b5cf0ae3d929582ac5bfd486558173502b8354`.

use alloc::boxed::Box;
use core::num::NonZeroU64;

use sha2::{Digest, Sha256};
use top_agb_ppu::{
    VideoReadMapping,
    ports::{CaptureControl, Mmio, MmioReply, PortGrant, PortOp, VideoBeat, VideoSpace},
};
use top_arm::gba::{GbaBusContext, GbaBusReceipt, GbaConfig as ArmConfig, GbaCpu, GbaInputs};
use top_bus::arm::{ArmCycleKind, ArmEndian, ArmMeta, arm_cycle_req, extract_read};
use top_bus::av::{FrameSink, PcmBatch};
use top_bus::{
    Access, Bus, Cycle, CycleKind, CycleReq, CycleStatus, Finish, Limit, Master, MasterId,
    ProbeEvent, Received, SampleAt, Size, Timing,
};
use top_state::{MemBlock, MemClass, MemId, Pod, StateError};
use top_time::{DomainId, Time};

#[path = "guest.rs"]
mod guest;
#[path = "quiet.rs"]
mod quiet;
pub(super) use quiet::{Lead, Overwritten};

use super::{
    BiosImage, GbaBoot, GbaConsole, GbaContent, GbaCut, GbaIdentity, GbaInput, GbaTimebase,
    MasterCycle, SaveHardware, SeatId, SioSignals,
    cart::{
        CartCold, CartError, CartWiring, Cartridge, GpioReadback, GpioWiring, ROM_MAX, RtcSeed,
        video_pak,
    },
    debug::{GbaBeat, GbaEvent, GbaWait, GbaWriter},
    devices::{Devices, Slot},
    dma::Dma,
    firmware::{self, Firmware},
    frame::PixelOutput,
    irq::Irq,
    log_ports::{self, LogPorts},
    ports::{
        ByteOp, CartAccess, DmaChannel, DmaRequest, PakBeat, PakInitiator, PakSequence, PakWindow,
        RomOp,
    },
    power::{GAME_PAK, Power, SIO},
    prefetch::{Prefetch, PrefetchRead},
    timers::Timers,
};

crate::exec::register_masters!(Initiator {
    Arm,
    Dma0,
    Dma1,
    Dma2,
    Dma3
});
pub(super) const MASTER_COUNT: usize = Initiator::COUNT;
pub(super) const ARM: ArmConfig = ArmConfig {
    master: Initiator::Arm as u8,
    domain: DomainId::Gba,
};
const DMA: [u8; 4] = [
    Initiator::Dma0 as u8,
    Initiator::Dma1 as u8,
    Initiator::Dma2 as u8,
    Initiator::Dma3 as u8,
];
const CHANNELS: [DmaChannel; 4] = [
    DmaChannel::Dma0,
    DmaChannel::Dma1,
    DmaChannel::Dma2,
    DmaChannel::Dma3,
];
pub(super) const FIELD: u64 = 280_896;
const CYCLE: u64 = GbaTimebase::MASTER_CYCLE;
const WAIT_PREFETCH: u16 = 0x4000;
const HOT_WRAM: u32 = 0x0d00_0020;
const WRAM_MASK: u32 = 0xff00_002f;
pub(super) const INPUT_CAPACITY: u16 = 64;
const INPUT_SLOTS: usize = INPUT_CAPACITY as usize;

/// Immutable firmware and media resolved by the caller.
pub struct GbaConfig {
    pub identity: GbaIdentity,
    pub instance: NonZeroU64,
    pub bios: Box<[u8]>,
    pub rom: Box<[u8]>,
    /// The Game Pak board around `rom`. Leave the default for an empty slot.
    pub cartridge: GbaCartConfig,
}

/// Board wiring and cold inputs of a Game Pak. `identity.save_hardware`
/// names the backup chip.
#[derive(Default)]
pub struct GbaCartConfig {
    /// Repeat the image through the window at its next power of two.
    pub mirroring: bool,
    /// Devices behind the GPIO overlay, if the board decodes it.
    pub gpio: Option<GpioWiring>,
    /// Canonical backup payload. `None` starts from an erased chip.
    pub save: Option<Box<[u8]>>,
    /// Calendar at power-on, used by boards with an RTC.
    pub rtc: RtcSeed,
    /// The board carries the 64 MiB Video Pak mapper.
    pub video_pak: bool,
    pub ereader: Option<super::cart::EReader>,
    /// The board carries the parallel tilt ADC.
    pub tilt: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GbaConfigError {
    UnsupportedDevice,
    Firmware,
    Rom,
    Revisions,
    Cartridge(CartError),
    State(StateError),
}

/// The wiring that selects a different machine for the same media.
fn wiring_record(save: SaveHardware, cart: &GbaCartConfig) -> [u8; 5] {
    let (chip, manufacturer, device) = match save {
        SaveHardware::None => (0, 0, 0),
        SaveHardware::Sram32K => (1, 0, 0),
        SaveHardware::Flash64K(id) => (2, id.manufacturer, id.device),
        SaveHardware::Flash128K(id) => (3, id.manufacturer, id.device),
        SaveHardware::Eeprom512B => (4, 0, 0),
        SaveHardware::Eeprom8K => (5, 0, 0),
        SaveHardware::EepromUnresolved => (6, 0, 0),
    };
    let gpio = cart.gpio.map_or(0, |gpio| {
        1 | u8::from(gpio.rtc) << 1
            | u8::from(gpio.readback == GpioReadback::Merged) << 2
            | u8::from(gpio.solar) << 3
            | u8::from(gpio.gyro) << 4
            | u8::from(gpio.rumble) << 5
    });
    // Board layout bits. Zero mapper, reader and tilt bits leave older
    // fingerprints unchanged.
    let layout = u8::from(cart.mirroring)
        | u8::from(cart.video_pak) << 1
        | cart.ereader.map_or(0, |reader| reader as u8) << 2
        | u8::from(cart.tilt) << 4;
    [chip, manufacturer, device, layout, gpio]
}

impl GbaConfig {
    /// Canonical digest of the currently supported Game Pak wiring.
    #[must_use]
    pub fn wiring_digest(save: SaveHardware, cart: &GbaCartConfig) -> [u8; 32] {
        Sha256::digest(wiring_record(save, cart)).into()
    }

    pub(super) fn validate(&self) -> Result<[u8; 16], GbaConfigError> {
        let id = self.identity;
        if (
            id.behavior_epoch,
            id.clock_rev,
            id.tie_rev,
            id.frame_cut_rev,
            id.audio_rev,
        ) != (super::GBA_BEHAVIOR_EPOCH, 1, 1, 1, 1)
            || id.schema_sha256 != super::state::layout_identity()
            || id
                .boot
                .entry()
                .is_some_and(|(_, rev)| rev != firmware::DIRECT_PRESET_REV)
        {
            return Err(GbaConfigError::Revisions);
        }
        let (kind, bios) = match id.boot.image() {
            BiosImage::Stock(hash) if hash == firmware::STOCK_BIOS_SHA256 => (0, hash),
            BiosImage::Open(hash) if hash == firmware::OPEN_BIOS_SHA256 => (1, hash),
            _ => return Err(GbaConfigError::Firmware),
        };
        if !firmware::verifies(&self.bios, bios) {
            return Err(GbaConfigError::Firmware);
        }
        let boot = match (id.boot, id.content) {
            (
                GbaBoot::StockIntro(_) | GbaBoot::OpenIntro(_),
                GbaContent::NoPak | GbaContent::Cartridge(_),
            ) => 0,
            (GbaBoot::DirectCart { .. }, GbaContent::Cartridge(_)) => 1,
            (GbaBoot::DirectMultiboot { .. }, GbaContent::Multiboot(_)) => 2,
            // The cartridge-less cable receiver of a multiboot image.
            (GbaBoot::StockIntro(_) | GbaBoot::OpenIntro(_), GbaContent::Multiboot(_)) => 3,
            _ => return Err(GbaConfigError::Rom),
        };
        let rom_max = if self.cartridge.video_pak {
            video_pak::IMAGE_MAX
        } else {
            ROM_MAX
        };
        if !match id.content {
            GbaContent::NoPak => self.rom.is_empty() && self.empty_pak(),
            GbaContent::Cartridge(media) => {
                (1..=rom_max).contains(&self.rom.len())
                    && (!self.cartridge.video_pak || self.rom.len() >= 2 && self.rom.len() % 2 == 0)
                    && media_matches(media, &self.rom)
            }
            GbaContent::Multiboot(media) => {
                self.empty_pak()
                    && (super::GBA_MULTIBOOT_IMAGE_MIN..=super::GBA_MULTIBOOT_IMAGE_MAX)
                        .contains(&self.rom.len())
                    && media_matches(media, &self.rom)
            }
        } {
            return Err(GbaConfigError::Rom);
        }
        let mut h = Sha256::new();
        h.update(b"GBA1");
        h.update([id.console as u8, kind, boot]);
        h.update(id.boot.entry().map_or(0, |(_, rev)| rev).to_le_bytes());
        h.update(bios);
        if let GbaContent::Cartridge(media) | GbaContent::Multiboot(media) = id.content {
            h.update(media.len.to_le_bytes());
            h.update(media.sha256);
            h.update(wiring_record(id.save_hardware, &self.cartridge));
        }
        h.update(id.wiring_sha256);
        h.update(id.extensions_sha256);
        h.update(id.schema_sha256);
        let mut out = [0; 16];
        out.copy_from_slice(&h.finalize()[..16]);
        Ok(out)
    }

    fn empty_pak(&self) -> bool {
        self.identity.save_hardware == SaveHardware::None
            && !self.cartridge.mirroring
            && self.cartridge.gpio.is_none()
            && self.cartridge.save.is_none()
            && self.cartridge.ereader.is_none()
            && !self.cartridge.video_pak
            && !self.cartridge.tilt
    }
}

fn media_matches(media: super::MediaId, bytes: &[u8]) -> bool {
    media.len == bytes.len() as u64 && <[u8; 32]>::from(Sha256::digest(bytes)) == media.sha256
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Pod)]
struct Context {
    #[id(1)]
    pc: u32,
    #[id(2)]
    execute: u32,
    #[id(3)]
    pipe: [u32; 2],
    #[id(4)]
    thumb: bool,
}

impl From<GbaBusContext> for Context {
    fn from(cpu: GbaBusContext) -> Self {
        Self {
            pc: cpu.pc,
            execute: cpu.execute,
            pipe: cpu.pipe,
            thumb: cpu.thumb,
        }
    }
}

#[derive(Clone, Copy, Default, Pod)]
pub(super) struct Mutation {
    #[id(1)]
    pub(super) edge: u64,
    #[id(2)]
    pub(super) address: u32,
    #[id(3)]
    pub(super) size: Size,
    #[id(4)]
    pub(super) value: u32,
}

#[derive(Clone, Copy, Pod)]
#[retired(3)]
pub(super) struct Input {
    #[id(1)]
    pub(super) edge: u64,
    #[id(2)]
    pub(super) seq: u64,
    #[id(4)]
    pub(super) record: [u8; 41],
}

impl Default for Input {
    fn default() -> Self {
        Self {
            edge: 0,
            seq: 0,
            record: [0; 41],
        }
    }
}

impl Input {
    pub(super) const fn is_reset(self) -> bool {
        self.record[0] == 0
    }

    fn valid(self) -> bool {
        GbaInput::from_record(self.record).is_some()
    }
}

#[derive(Clone, Copy, Default, Pod)]
struct Posted {
    #[id(1)]
    req: CycleReq,
    #[id(2)]
    context: Context,
}

#[derive(Clone, Copy, Default, Pod)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "The held bus beat retains independent pin and prefetch state"
)]
struct Transfer {
    #[id(1)]
    req: CycleReq,
    #[id(2)]
    context: Context,
    #[id(3)]
    grant: u64,
    #[id(4)]
    due: u64,
    #[id(5)]
    beat_grant: u64,
    #[id(6)]
    index: u8,
    #[id(7)]
    count: u8,
    #[id(8)]
    n: bool,
    #[id(9)]
    data: u32,
    #[id(10)]
    status: CycleStatus,
    #[id(11)]
    prefetch: bool,
    #[id(12)]
    buffered: bool,
    #[id(13)]
    turnaround: bool,
    #[id(14)]
    dma_channel: Option<u8>,
    #[id(15)]
    wram: u32,
    #[id(16)]
    end: Option<u64>,
    #[id(17)]
    video_mapping: Option<u8>,
}

#[derive(Clone, Copy, Pod)]
#[retired(4, 5, 15, 16, 17)]
pub(super) struct Board {
    #[id(1)]
    pub(super) tick: u64,
    #[id(2)]
    pub(super) waitcnt: u16,
    #[id(3)]
    wram: u32,
    #[id(6)]
    last_dma: bool,
    #[id(7)]
    dma_latch: u32,
    #[id(8)]
    pak_latch: u32,
    #[id(9)]
    context: Context,
    #[id(10)]
    irq: Irq,
    #[id(11)]
    pub(super) prefetch: Prefetch,
    #[id(12)]
    posted: Option<Posted>,
    #[id(13)]
    held: Option<Transfer>,
    #[id(14)]
    lock: bool,
    #[id(18)]
    pub(super) inputs: [Option<Input>; INPUT_SLOTS],
    #[id(19)]
    pub(super) last_input: Option<Input>,
    #[id(20)]
    pub(super) mutation: Option<Mutation>,
    #[id(21)]
    pub(super) field_start: u64,
    #[id(22)]
    pub(super) fields: u64,
}

pub struct Machine {
    pub(super) identity: GbaIdentity,
    pub(super) fingerprint: [u8; 16],
    pub(super) cpu: GbaCpu,
    pub(super) board: Board,
    pub(super) ewram: MemBlock,
    pub(super) iwram: MemBlock,
    pub(super) bios: Box<[u8]>,
    pub(super) firmware: Firmware,
    multiboot: Option<Box<[u8]>>,
    pub(super) devices: Devices,
    pub(super) dma: Dma,
    pub(super) timers: Timers,
    pub(super) mutation_admitted: bool,
    pub(super) cheats: super::cheats::Cheats,
    /// The developer log ports, only on an identity that asks for them.
    pub(super) log_ports: Option<Box<LogPorts>>,
}

pub(super) struct BusPhase {
    pub(super) oscillator: bool,
    gated: bool,
    result: Option<(Transfer, u32)>,
}

pub(super) const fn reference(at: u64) -> u64 {
    at.saturating_mul(CYCLE)
}

pub(super) const fn mask(size: Size) -> u32 {
    u32::MAX >> (32 - 8 * size as u32)
}

const fn aligned(addr: u32, size: Size) -> u32 {
    addr & !(size as u32 - 1)
}

pub(super) const fn low_halfword(value: u32) -> u16 {
    let [lo, hi, ..] = value.to_le_bytes();
    u16::from_le_bytes([lo, hi])
}

pub(super) const fn merge_bytes(old: u32, lane: u16, size: Size, value: u32) -> u32 {
    let bits = mask(size) << (lane * 8);
    (old & !bits) | ((value << (lane * 8)) & bits)
}

pub(super) fn ram(key: u8, len: usize) -> MemBlock {
    MemBlock::new(
        MemId {
            path: *b"GBAB",
            key,
        },
        MemClass::Volatile,
        len,
    )
}

pub(super) fn read_bytes(bytes: &[u8], at: usize, size: Size) -> u32 {
    let mut value = [0; 4];
    let len = size as usize;
    value[..len].copy_from_slice(&bytes[at..at + len]);
    u32::from_le_bytes(value)
}

pub(super) fn ram_access(block: &mut MemBlock, at: usize, size: Size, write: Option<u32>) -> u32 {
    if let Some(value) = write {
        let written = block.write(at, &value.to_le_bytes()[..size as usize]);
        debug_assert!(written);
        0
    } else {
        read_bytes(block.bytes(), at, size)
    }
}

pub(super) fn read_mmio_lanes(
    offset: u16,
    size: Size,
    mut get: impl FnMut(u16) -> Option<u8>,
) -> MmioReply {
    let mut reply = MmioReply::default();
    for lane in 0..size as u16 {
        if let Some(byte) = get(offset + lane) {
            reply.decoded_lanes |= 1 << lane;
            reply.value |= u32::from(byte) << (lane * 8);
        }
    }
    reply
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Region {
    Bios,
    Open,
    Ewram,
    Iwram,
    Io,
    Video(VideoSpace),
    Rom(PakWindow),
    Backup,
}

impl Region {
    pub(super) fn at(addr: u32, wram: u32) -> Self {
        let page = addr >> 24;
        let decoded = if wram & 1 != 0 && page < 4 {
            page ^ 2
        } else {
            page
        };
        match decoded {
            0 if addr & 0x00ff_ffff < 0x4000 => Self::Bios,
            2 if wram & 0x20 != 0 => Self::Ewram,
            2 | 3 => Self::Iwram,
            4 => Self::Io,
            5 => Self::Video(VideoSpace::Palette),
            6 => Self::Video(VideoSpace::Vram),
            7 => Self::Video(VideoSpace::Oam),
            8 | 9 => Self::Rom(PakWindow::Ws0),
            10 | 11 => Self::Rom(PakWindow::Ws1),
            12 | 13 => Self::Rom(PakWindow::Ws2),
            14 | 15 => Self::Backup,
            _ => Self::Open,
        }
    }

    const fn split(self) -> bool {
        matches!(
            self,
            Self::Ewram | Self::Rom(_) | Self::Video(VideoSpace::Palette | VideoSpace::Vram)
        )
    }

    const fn cartridge(self) -> bool {
        matches!(self, Self::Rom(_) | Self::Backup)
    }
}

fn pak_wait(waitcnt: u16, window: PakWindow, sequential: bool) -> u8 {
    let index = match window {
        PakWindow::Ws0 => 0,
        PakWindow::Ws1 => 1,
        PakWindow::Ws2 => 2,
    };
    if sequential {
        if waitcnt & (1 << (4 + 3 * index)) != 0 {
            2
        } else {
            [3, 5, 9][index]
        }
    } else {
        [5, 4, 3, 9][usize::from((waitcnt >> (2 + 3 * index)) & 3)]
    }
}

impl Transfer {
    fn dma_residue_channel(self) -> Option<u8> {
        self.dma_channel
            .filter(|_| self.req.addr < 0x0200_0000 && !self.req.kind.is_write())
    }

    fn region(self) -> Region {
        if self.dma_residue_channel().is_some() {
            Region::Open
        } else {
            Region::at(self.req.addr, self.wram)
        }
    }

    fn beat_addr(self) -> u32 {
        aligned(self.req.addr, self.req.size).wrapping_add(u32::from(self.index) * 2)
    }

    fn beat_size(self) -> Size {
        if self.count == 2 {
            Size::Word
        } else {
            self.req.size
        }
    }

    fn grant_receipt(self, power: Power) -> super::debug::GbaGrant {
        super::debug::GbaGrant {
            writer: self.writer(),
            request: CycleReq {
                request: Time::gba(power.edge(self.req.request.edge)),
                ..self.req
            },
            grant: GbaCut::new(power.edge(self.grant)),
            end: self.end.map(|end| GbaCut::new(power.edge(end))),
        }
    }

    fn writer(self) -> GbaWriter {
        self.dma_channel.map_or(GbaWriter::Arm, GbaWriter::Dma)
    }
}

impl Board {
    fn cold(tick: u64) -> Self {
        Self {
            tick,
            waitcnt: 0,
            wram: HOT_WRAM,
            last_dma: false,
            dma_latch: 0,
            pak_latch: 0,
            context: Context::default(),
            irq: Irq::default(),
            prefetch: Prefetch::default(),
            posted: None,
            held: None,
            lock: false,
            inputs: [None; INPUT_SLOTS],
            last_input: None,
            mutation: None,
            field_start: 0,
            fields: 0,
        }
    }

    fn open_word(&self, context: Context) -> u32 {
        if self.last_dma {
            return self.dma_latch;
        }
        let [first, second] = context.pipe;
        if !context.thumb {
            return second;
        }
        let first = first & 0xffff;
        let second = second & 0xffff;
        let high = context.pc & 2 != 0;
        match Region::at(context.execute, self.wram) {
            Region::Ewram
            | Region::Rom(_)
            | Region::Video(VideoSpace::Palette | VideoSpace::Vram) => second * 0x1_0001,
            Region::Bios | Region::Video(VideoSpace::Oam) if high => second * 0x1_0001,
            Region::Bios | Region::Iwram | Region::Video(VideoSpace::Oam) if !high => {
                first | second << 16
            }
            Region::Iwram => second | first << 16,
            _ => 0,
        }
    }
}

impl Board {
    fn begin(
        &mut self,
        req: CycleReq,
        context: Context,
        at: u64,
        dma: Option<(u8, bool)>,
        console: GbaConsole,
        video_mapping: u8,
    ) -> Transfer {
        let region = if dma.is_some() && req.addr < 0x0200_0000 && !req.kind.is_write() {
            Region::Open
        } else {
            Region::at(req.addr, self.wram)
        };
        let addr = aligned(req.addr, req.size);
        let seq = dma.map_or_else(|| req.fc & 1 != 0, |(_, seq)| seq);
        // The caller already classified a DMA source (dma.rs, quirk 3).
        let dma_read = dma.is_some() && !req.kind.is_write();
        let mut n = !seq
            || matches!(region, Region::Rom(_))
                && (addr & 0x1fffe == 0 && !dma_read || dma.is_none() && self.last_dma);
        let mut count = if req.size == Size::Long && region.split() {
            2
        } else {
            1
        };
        let mut data = 0;
        let mut prefetch = false;
        let mut buffered = false;
        let mut turnaround = false;
        let mut clocks = self.wait(region, n, console);
        if let Region::Rom(window) = region {
            if req.kind == CycleKind::Fetch && dma.is_none() {
                if let Some(wait) = self.prefetch.wait(addr, req.size) {
                    let head = self.prefetch.take(addr);
                    prefetch = true;
                    buffered = head.is_some();
                    data = head.unwrap_or(0);
                    count = 1;
                    clocks = wait;
                } else {
                    if self.prefetch.force_n {
                        let same = clocks == pak_wait(self.waitcnt, window, true);
                        self.prefetch.force_n = false;
                        if same {
                            clocks = pak_wait(self.waitcnt, PakWindow::Ws0, false);
                            n = true;
                        }
                    }
                    self.prefetch.stop(false, context.thumb);
                }
            }
        }
        if region.cartridge() && (req.kind != CycleKind::Fetch || dma.is_some()) {
            let in_rom = matches!(Region::at(context.pc, self.wram), Region::Rom(_));
            turnaround = self.prefetch.stop(in_rom, context.thumb) != 0;
            clocks += u8::from(turnaround);
        }
        if req.kind == CycleKind::RmwRead && dma.is_none() {
            self.lock = true;
        }
        let due = if clocks == 0 {
            u64::MAX
        } else {
            at + u64::from(clocks)
        };
        let end = if due == u64::MAX || matches!(region, Region::Video(_)) {
            None
        } else {
            Some(
                due + if count == 2 {
                    u64::from(self.wait(region, false, console))
                } else {
                    0
                },
            )
        };
        Transfer {
            req,
            context,
            grant: at,
            due,
            beat_grant: at,
            index: 0,
            count,
            n,
            data,
            status: CycleStatus::Ok,
            prefetch,
            buffered,
            turnaround,
            dma_channel: dma.map(|(ch, _)| ch),
            wram: self.wram,
            end,
            video_mapping: (matches!(region, Region::Video(_)) && !req.kind.is_write())
                .then_some(video_mapping),
        }
    }

    /// Start the opcode stream behind a completed Game Pak fetch.
    fn arm_prefetch(&mut self, tx: &Transfer) {
        if !tx.prefetch && tx.req.kind == CycleKind::Fetch && self.waitcnt & WAIT_PREFETCH != 0 {
            if let Region::Rom(window) = tx.region() {
                let duty = pak_wait(self.waitcnt, window, true) * tx.count;
                self.prefetch.arm(tx.beat_addr() + 2, tx.req.size, duty);
            }
        }
    }

    fn wait(&self, region: Region, n: bool, console: GbaConsole) -> u8 {
        match region {
            Region::Rom(window) => pak_wait(self.waitcnt, window, !n),
            Region::Backup => [5, 4, 3, 9][usize::from(self.waitcnt & 3)],
            Region::Ewram => match (self.wram.to_le_bytes()[3] & 15, console) {
                (15, _) | (14, GbaConsole::Oxy001) => 0,
                (wait, _) => 16 - wait,
            },
            _ => 1,
        }
    }

    fn wait_cause(tx: Transfer) -> GbaWait {
        if tx.due == u64::MAX {
            GbaWait::WramLocked
        } else if tx.prefetch {
            GbaWait::Prefetch
        } else if tx.turnaround && tx.index == 0 {
            GbaWait::Turnaround
        } else {
            match tx.region() {
                Region::Ewram => GbaWait::Ewram,
                Region::Rom(_) | Region::Backup => GbaWait::GamePak,
                Region::Video(_) => GbaWait::Video,
                _ => GbaWait::Internal,
            }
        }
    }
}

impl Machine {
    pub(super) fn mount(config: GbaConfig, fingerprint: [u8; 16]) -> Result<Self, GbaConfigError> {
        let (pak, multiboot) = match config.identity.content {
            GbaContent::Cartridge(_) => (
                Some(
                    Cartridge::new(
                        config.rom,
                        CartWiring {
                            save: config.identity.save_hardware,
                            mirroring: config.cartridge.mirroring,
                            gpio: config.cartridge.gpio,
                            video_pak: config.cartridge.video_pak,
                            tilt: config.cartridge.tilt,
                            ereader: config.cartridge.ereader,
                        },
                        CartCold {
                            save: config.cartridge.save.as_deref(),
                            rtc: config.cartridge.rtc,
                        },
                        MemId {
                            path: if config.cartridge.ereader.is_some() {
                                super::state::READER
                            } else {
                                *b"GBAC"
                            },
                            key: 1,
                        },
                    )
                    .map_err(GbaConfigError::Cartridge)?,
                ),
                None,
            ),
            GbaContent::NoPak => (None, None),
            // Only the direct preset holds the image; a cable receiver gets
            // it over the wire.
            GbaContent::Multiboot(_) => (
                None,
                matches!(config.identity.boot, GbaBoot::DirectMultiboot { .. })
                    .then_some(config.rom),
            ),
        };
        let (firmware, cpu) = Firmware::boot(config.identity.boot, 0);
        let mut board = Board::cold(0);
        board.context = cpu.bus_context().into();
        let mut machine = Self {
            identity: config.identity,
            fingerprint,
            cpu,
            board,
            ewram: ram(1, 256 * 1024),
            iwram: ram(2, 32 * 1024),
            bios: config.bios,
            firmware,
            multiboot,
            devices: Devices::new(pak),
            dma: Dma::default(),
            timers: Timers::default(),
            mutation_admitted: false,
            cheats: super::cheats::Cheats::default(),
            log_ports: (config.identity.extensions_sha256 == log_ports::gba_log_ports_extensions())
                .then(Box::default),
        };
        machine.apply_boot_preset();
        Ok(machine)
    }

    pub(super) fn grant(&self) -> Option<super::debug::GbaGrant> {
        self.board
            .held
            .map(|tx| tx.grant_receipt(self.firmware.power))
    }

    pub(super) fn next(&self) -> u64 {
        self.firmware
            .power
            .next(self.board.tick)
            .min(self.devices.sound.next_sample_edge().edge())
            .min(self.devices.sound.next_area_edge().edge())
            .min(
                self.devices
                    .cart
                    .next_deadline()
                    .map_or(u64::MAX, GbaCut::edge),
            )
            .min(self.board.inputs[0].map_or(u64::MAX, |input| input.edge))
            .min(self.board.mutation.map_or(u64::MAX, |write| write.edge))
            .min(self.cheats.pending.map_or(u64::MAX, |set| set.at))
    }

    pub(super) fn resets_at(&self, edge: u64) -> bool {
        self.board
            .inputs
            .iter()
            .map_while(Option::as_ref)
            .take_while(|input| input.edge <= edge)
            .any(|input| input.edge == edge && input.is_reset())
    }

    pub(super) fn next_frame(&self) -> u64 {
        let ceiling = self.board.field_start.saturating_add(reference(FIELD));
        let live = self
            .firmware
            .power
            .next(self.devices.ppu.next_field_edge().0);
        if self.resets_at(live) {
            ceiling
        } else {
            live.min(ceiling)
        }
    }

    fn apply_boot_preset(&mut self) {
        if self.firmware.post {
            assert!(self.iwram.fill(0x7e00, 0x200, 0));
            self.devices.ppu.mmio(
                MasterCycle(self.board.tick),
                Mmio::Write {
                    offset: 0,
                    size: Size::Word,
                    value: 0x80,
                },
            );
        }
        if let Some(image) = &self.multiboot {
            assert!(self.ewram.write(0, image));
            // Preset v1 models a preloaded Multiplayer child in slot 1.
            assert!(self.ewram.write(0xc4, &[3, 1]));
            assert!(self.iwram.write(0x7ffa, &[1]));
        }
    }

    fn reset(&mut self, edge: u64) {
        let at = self.board.tick;
        let mut power = self.firmware.power;
        if power.stopped {
            power.resume(edge, at);
        }
        (self.firmware, self.cpu) = Firmware::boot(self.identity.boot, at);
        self.firmware.power.adopt_clock(power);
        self.board = Board {
            inputs: self.board.inputs,
            last_input: self.board.last_input,
            mutation: self.board.mutation,
            field_start: self.board.field_start,
            fields: self.board.fields,
            context: self.cpu.bus_context().into(),
            irq: self.board.irq.reset(),
            ..Board::cold(at)
        };
        self.devices.ppu.reset_raster(MasterCycle(at));
        self.devices.sio.reset();
        self.devices
            .sound
            .reset_at(MasterCycle(at), GbaCut::new(edge));
        self.devices.cart.reset(GbaCut::new(edge));
        self.dma = Dma::default();
        self.timers = Timers::default();
        if let Some(ports) = &mut self.log_ports {
            ports.reset();
        }
        self.apply_boot_preset();
    }

    pub(super) fn step(
        &mut self,
        edge: u64,
        out: &mut dyn FrameSink,
        trace: Option<&mut dyn FnMut(GbaEvent)>,
    ) {
        self.step_with_freezes(edge, out, trace, &[], None);
    }

    pub(super) fn debug_ram_region(&self, address: u32) -> Option<super::GbaRegion> {
        match Region::at(address, self.board.wram) {
            Region::Ewram => Some(super::GbaRegion::Ewram),
            Region::Iwram => Some(super::GbaRegion::Iwram),
            _ => None,
        }
    }

    pub(super) fn step_with_freezes(
        &mut self,
        edge: u64,
        out: &mut dyn FrameSink,
        mut trace: Option<&mut dyn FnMut(GbaEvent)>,
        freezes: &[super::GbaRamFreeze<'_>],
        pwm: Option<&mut Option<super::sound::MonitorPwm>>,
    ) {
        let (mut serial, cart_irq) = self.begin_edge(edge, out, true);
        let shift = self.stage_sio_clock(edge);
        let wire = self.devices.sio.resolve_detached(shift);
        serial.serial_irq |= wire.serial_irq;
        serial.gpio_si_wake |= wire.gpio_si_wake;
        if !freezes.is_empty()
            && edge == self.firmware.power.next(self.board.tick)
            && (edge == 0 || self.devices.ppu.next_field_edge() == MasterCycle(self.board.tick))
        {
            self.apply_debug_freezes(edge, freezes, &mut trace);
        }
        let phase = self.bus_phase(edge, out, serial, cart_irq, &mut trace, pwm);
        let wire = self.devices.sio.resolve_detached(false);
        self.post_sio(edge, wire, phase.oscillator);
        self.finish_edge(&phase, &mut trace);
    }

    fn apply_debug_freezes(
        &mut self,
        edge: u64,
        freezes: &[super::GbaRamFreeze<'_>],
        trace: &mut Option<&mut dyn FnMut(GbaEvent)>,
    ) {
        for freeze in freezes {
            let (ram, base, len) = match freeze.region {
                super::GbaRegion::Ewram => (&mut self.ewram, 0x0200_0000, 0x40000),
                super::GbaRegion::Iwram => (&mut self.iwram, 0x0300_0000, 0x8000),
                _ => continue,
            };
            if freeze
                .offset
                .checked_add(freeze.bytes.len())
                .is_none_or(|end| end > len)
            {
                continue;
            }
            for (offset, &value) in (freeze.offset..).zip(freeze.bytes) {
                if ram_access(ram, offset, Size::Byte, None) == u32::from(value) {
                    continue;
                }
                ram_access(ram, offset, Size::Byte, Some(u32::from(value)));
                let address = base + u32::try_from(offset).unwrap_or_default();
                emit(trace, || {
                    GbaEvent::Beat(GbaBeat {
                        at: GbaCut::new(edge),
                        grant: GbaCut::new(edge),
                        seat: SeatId(0),
                        writer: GbaWriter::Freeze,
                        sequence: 0,
                        address,
                        ram: Some(freeze.region),
                        size: Size::Byte,
                        lanes: 1 << (address & 3),
                        kind: CycleKind::Write,
                        requested_sequential: false,
                        effective_sequential: false,
                        wait: GbaWait::Internal,
                        data: u32::from(value),
                    })
                });
            }
        }
    }

    pub(super) fn begin_edge(
        &mut self,
        edge: u64,
        out: &mut dyn FrameSink,
        detached: bool,
    ) -> (SioSignals, u16) {
        self.publish_audio(edge, out);
        self.apply_inputs(edge, detached)
    }

    pub(super) fn sio_running(&self, edge: u64) -> bool {
        let power = self.firmware.power;
        !power.waiting() || power.next(self.board.tick) == edge
    }

    pub(super) fn stage_sio_clock(&mut self, edge: u64) -> bool {
        let tick = self.board.tick;
        edge == self.firmware.power.next(tick) && self.devices.sio.clock_edge(MasterCycle(tick))
    }

    pub(super) fn post_sio(&mut self, edge: u64, signals: SioSignals, oscillator: bool) {
        let enabled = self.board.irq.enabled();
        if signals.gpio_si_wake && self.firmware.power.waiting() && enabled & SIO != 0 {
            self.firmware
                .power
                .wake(edge, self.board.tick + u64::from(oscillator), enabled, SIO);
            return;
        }
        if signals.serial_irq {
            self.board.irq.request(SIO);
        }
    }

    pub(super) fn bus_phase(
        &mut self,
        edge: u64,
        out: &mut dyn FrameSink,
        serial: SioSignals,
        cart_irq: u16,
        trace: &mut Option<&mut dyn FnMut(GbaEvent)>,
        pwm: Option<&mut Option<super::sound::MonitorPwm>>,
    ) -> BusPhase {
        let at = self.board.tick;
        let was_stopped = self.firmware.power.stopped;
        let oscillator = edge == self.firmware.power.next(at);
        let sio_irq = if serial.serial_irq { SIO } else { 0 };
        let field =
            oscillator && (edge == 0 || self.devices.ppu.next_field_edge() == MasterCycle(at));
        self.apply_cheats(edge, field, trace);
        let result = if oscillator {
            self.oscillator_bus(edge, at, sio_irq | cart_irq, out, trace, pwm)
        } else {
            let cart_irq = cart_irq | self.cart_edge(edge);
            if self.firmware.power.waiting() {
                let sources = self.board.irq.take_key_compare() | cart_irq;
                self.firmware
                    .power
                    .wake(edge, at, self.board.irq.enabled(), sources);
            } else {
                self.board.irq.request(cart_irq);
            }
            self.post_sio(edge, serial, false);
            self.mutate(edge, at, trace);
            None
        };
        if let Some(ports) = &mut self.log_ports {
            ports.drain(edge, out);
        }
        // Gate after the current bus effect, before the next reference edge.
        let gated = !was_stopped && self.firmware.power.stopped;
        if gated {
            self.devices.sound.enter_stop_at(GbaCut::new(edge));
        }
        BusPhase {
            oscillator,
            gated,
            result,
        }
    }

    fn oscillator_bus(
        &mut self,
        edge: u64,
        at: u64,
        input_irq: u16,
        out: &mut dyn FrameSink,
        trace: &mut Option<&mut dyn FnMut(GbaEvent)>,
        pwm: Option<&mut Option<super::sound::MonitorPwm>>,
    ) -> Option<(Transfer, u32)> {
        let cycle = MasterCycle(at);
        if self.firmware.power.waiting() {
            self.devices.sound.leave_stop(cycle, GbaCut::new(edge));
        }
        // Capture the publication from the preceding clock before collecting
        // new device requests. Expose the resulting pin only in phase four.
        let mut irq = self.board.irq;
        irq.step(at);
        let wake = self.firmware.power.take_wake();
        if wake != 0 {
            self.cpu.wake_at(at);
        }
        let mut raises = input_irq | wake;
        if self.devices.ppu.next_deadline() == Some(cycle) {
            let field = self.devices.ppu.next_field_edge() == cycle;
            let signals = self
                .devices
                .ppu
                .advance_edge(cycle, &mut PixelOutput::new(out, self.firmware.power));
            if field {
                self.board.fields += 1;
                self.board.field_start = edge;
            }
            raises |= signals.irq_bits;
            if trace.is_some() && self.devices.ppu.at_hblank_start() {
                emit(trace, || GbaEvent::Peripheral {
                    at: GbaCut::new(edge),
                    kind: super::debug::PeripheralEdge::HBlank,
                });
            }
            for (active, request) in [
                (signals.vblank, DmaRequest::VBlank),
                (signals.hblank, DmaRequest::HBlank),
                (signals.capture_line, DmaRequest::CaptureLine),
            ] {
                if active {
                    self.dma.request(cycle, request);
                }
            }
            if let Some(cmd) = signals.capture_control {
                let armed = self.dma.capture_control(cycle, cmd);
                if cmd == CaptureControl::SampleArm {
                    self.devices.ppu.latch_capture(cycle, armed);
                }
            }
        }
        raises |= self.cart_edge(edge);

        self.devices.sound.clock_psg(cycle);
        self.timers.step(at, |id, bits| {
            raises |= bits;
            let requests = self.devices.sound.timer_overflow(cycle, id);
            emit(trace, || GbaEvent::Peripheral {
                at: GbaCut::new(edge),
                kind: super::debug::PeripheralEdge::Timer {
                    channel: id as u8,
                    fifo_requests: u8::from(requests.a) | (u8::from(requests.b) << 1),
                },
            });
            if requests.a {
                self.dma.request(cycle, DmaRequest::FifoA);
            }
            if requests.b {
                self.dma.request(cycle, DmaRequest::FifoB);
            }
        });
        if self.devices.sound.next_deadline() == Some(cycle) {
            self.devices.sound.latch_pwm(cycle);
            if let Some(pwm) = pwm {
                *pwm = Some(self.devices.sound.monitor_pwm());
            }
        }
        raises |= self.prefetch_edge(at, trace);

        self.board.irq = irq;
        self.board.irq.queue_key_compare();
        if raises != 0 {
            self.board.irq.request(raises);
            emit(trace, || GbaEvent::IrqRequest {
                at: GbaCut::new(edge),
                bits: raises,
            });
        }
        self.mutate(edge, at, trace);

        self.apply_held(at, out, trace)
    }

    pub(super) fn finish_edge(
        &mut self,
        phase: &BusPhase,
        trace: &mut Option<&mut dyn FnMut(GbaEvent)>,
    ) {
        if !phase.oscillator {
            return;
        }
        let at = self.board.tick;
        let result = phase.result;
        if let Some((tx, data)) = result {
            if let Some(ch) = tx.dma_channel {
                self.complete_dma(at, ch, tx, data, trace);
            } else {
                let cycle = Cycle {
                    grant: tx.grant,
                    sample: SampleAt::None,
                    effect: at,
                    end: at,
                    data,
                    status: tx.status,
                };
                self.arm_step(at, Some((tx.req.seq, cycle)), true, trace);
            }
        }
        if !phase.gated {
            self.start_new(
                at,
                result.is_some_and(|(tx, _)| tx.dma_channel.is_none()),
                trace,
            );
        }
        self.board.tick += 1;
    }

    fn apply_inputs(&mut self, edge: u64, detached: bool) -> (SioSignals, u16) {
        let mut serial = SioSignals::default();
        let mut cart_irq = 0;
        while let Some(input) = self.board.inputs[0].filter(|e| e.edge == edge) {
            self.board.inputs.rotate_left(1);
            self.board.inputs[INPUT_SLOTS - 1] = None;
            match GbaInput::from_record(input.record) {
                Some(GbaInput::Keys(keys)) => self.board.irq.set_keys(keys.bits()),
                Some(GbaInput::ExternalSio(pins)) => {
                    self.devices.sio.external(pins);
                    if detached {
                        let shift = self.sio_running(edge);
                        let signal = self.devices.sio.resolve_detached(shift);
                        serial.serial_irq |= signal.serial_irq;
                        serial.gpio_si_wake |= signal.gpio_si_wake;
                    }
                }
                Some(GbaInput::Reset) => {
                    self.reset(edge);
                    serial = SioSignals::default();
                    cart_irq = 0;
                }
                Some(GbaInput::Cartridge(input)) => {
                    if let Some(cart) = &mut self.devices.cart.0 {
                        let signals = cart.apply_input(GbaCut::new(edge), &input);
                        if signals.game_pak_irq {
                            cart_irq |= GAME_PAK;
                        }
                    }
                }
                None => {}
            }
        }
        (serial, cart_irq)
    }

    /// Row 1 of the same-edge table: close the audio window and publish the
    /// sample due at `edge`.
    fn publish_audio(&mut self, edge: u64, out: &mut dyn FrameSink) {
        let cut = GbaCut::new(edge);
        self.devices.sound.close_area(cut);
        if self.devices.sound.next_sample_edge() != cut {
            return;
        }
        if let Some(sample) = self.devices.sound.publish_sample(cut) {
            out.pcm(PcmBatch {
                first: sample.index,
                rate: 48_000,
                frames: &[sample.frame],
            });
        }
    }

    fn cart_edge(&mut self, edge: u64) -> u16 {
        let cut = GbaCut::new(edge);
        if self.devices.cart.next_deadline() == Some(cut) {
            if self.devices.cart.advance(cut).game_pak_irq {
                GAME_PAK
            } else {
                0
            }
        } else {
            0
        }
    }

    fn apply_cheats(
        &mut self,
        edge: u64,
        field: bool,
        trace: &mut Option<&mut dyn FnMut(GbaEvent)>,
    ) {
        use top_cheats::gba::{Operation, Target, Test};
        let pending = self.cheats.pending.filter(|pending| pending.at == edge);
        if let Some(pending) = pending {
            self.cheats.pending = None;
            self.cheats.active = pending.patches;
        }
        if !field && pending.is_none() {
            return;
        }

        let mut index = 0;
        let mut skip_until = 0;
        let mut overlay_changed = pending.is_some();
        while let Some((op, next, was_active)) = self.cheats.active.op(index) {
            let execute = index >= skip_until;
            if matches!(op, Operation::Patch(patch) if patch.kind == Target::Rom) {
                if was_active != execute {
                    self.cheats.active.set_rom_active(index, execute);
                    overlay_changed = true;
                }
            } else if execute {
                match op {
                    Operation::If {
                        address,
                        width,
                        value,
                        test,
                        skip,
                    } => {
                        if test == Test::Never
                            || !test.matches(width, self.read_cheat(address, width), value)
                        {
                            skip_until = self.cheats.active.skip(next, skip);
                        }
                    }
                    Operation::Jump(skip) => skip_until = self.cheats.active.skip(next, skip),
                    _ => self.execute_cheat(edge, op, trace),
                }
            }
            index = next;
        }
        if overlay_changed
            && self
                .devices
                .cart
                .0
                .as_mut()
                .is_some_and(|cart| cart.install_overlay(&self.cheats.active))
        {
            self.board.prefetch.stop(false, false);
            if let Some(tx) = self.board.held.as_mut().filter(|tx| tx.prefetch) {
                // Preserve the accepted grant, but refresh the uncommitted opcode.
                let at = GbaCut::new(edge);
                let half = tx.req.addr >> 1;
                tx.data = u32::from(self.devices.cart.peek_rom(at, half));
                if tx.req.size == Size::Long {
                    tx.data |= u32::from(self.devices.cart.peek_rom(at, half + 1)) << 16;
                }
                tx.buffered = true;
            }
        }
    }

    fn execute_cheat(
        &mut self,
        edge: u64,
        op: top_cheats::gba::Operation,
        trace: &mut Option<&mut dyn FnMut(GbaEvent)>,
    ) {
        use top_cheats::gba::{Operation, RawPatch, Target, Width, ram_address};
        match op {
            Operation::Patch(patch) => self.write_cheat(edge, patch, trace),
            Operation::Slide {
                start,
                count,
                stride,
                increment,
            } => {
                for i in 0..count {
                    let patch = RawPatch {
                        address: start.address + i * stride,
                        value: start.value.wrapping_add(i.wrapping_mul(increment))
                            & start.width.mask(),
                        ..start
                    };
                    self.write_cheat(edge, patch, trace);
                }
            }
            Operation::Pointer {
                source,
                offset,
                width,
                value,
            } => {
                let base = self.read_cheat(source, Width::Word);
                if let Some(address) = base
                    .checked_add(offset)
                    .filter(|&address| ram_address(address, width))
                {
                    self.write_cheat(
                        edge,
                        RawPatch {
                            kind: Target::Ram,
                            address,
                            width,
                            value,
                        },
                        trace,
                    );
                }
            }
            Operation::Update { mut patch, op } => {
                let old = self.read_cheat(patch.address, patch.width);
                patch.value = op.apply(old, patch.value) & patch.width.mask();
                self.write_cheat(edge, patch, trace);
            }
            Operation::Io {
                address,
                width,
                value,
            } => {
                let size = cheat_size(width);
                self.mmio(
                    MasterCycle(self.board.tick),
                    address,
                    size,
                    Some(value),
                    self.board.context,
                );
                trace_cheat(edge, address, size, value, trace);
            }
            Operation::If { .. }
            | Operation::Jump(_)
            | Operation::Nop
            | Operation::RomHalf { .. } => {}
        }
    }

    fn read_cheat(&self, address: u32, width: top_cheats::gba::Width) -> u32 {
        let size = cheat_size(width);
        match address >> 24 {
            2 => read_bytes(self.ewram.bytes(), (address - 0x0200_0000) as usize, size),
            3 => read_bytes(self.iwram.bytes(), (address - 0x0300_0000) as usize, size),
            _ => self.peek_io(self.board.tick, address, size).value,
        }
    }

    fn write_cheat(
        &mut self,
        edge: u64,
        patch: top_cheats::gba::RawPatch,
        trace: &mut Option<&mut dyn FnMut(GbaEvent)>,
    ) {
        let (block, addr) = if patch.address < 0x0300_0000 {
            (&mut self.ewram, patch.address - 0x0200_0000)
        } else {
            (&mut self.iwram, patch.address - 0x0300_0000)
        };
        let size = cheat_size(patch.width);
        ram_access(block, addr as usize, size, Some(patch.value));
        trace_cheat(edge, patch.address, size, patch.value, trace);
    }

    fn mutate(&mut self, edge: u64, at: u64, trace: &mut Option<&mut dyn FnMut(GbaEvent)>) {
        let Some(write) = self.board.mutation.filter(|write| write.edge == edge) else {
            return;
        };
        self.board.mutation = None;
        let req = CycleReq {
            addr: write.address,
            size: write.size,
            kind: CycleKind::Write,
            data: write.value,
            request: Time::gba(at),
            ..CycleReq::default()
        };
        let region = Region::at(req.addr, self.board.wram);
        let count = if req.size == Size::Long && region.split() {
            2
        } else {
            1
        };
        if region.cartridge() {
            self.board.prefetch.stop(false, false);
        }
        let mut tx = Transfer {
            req,
            context: self.board.context,
            grant: at,
            due: at,
            beat_grant: at,
            index: 0,
            count,
            n: true,
            data: 0,
            status: CycleStatus::Ok,
            prefetch: false,
            buffered: false,
            turnaround: false,
            dma_channel: None,
            wram: self.board.wram,
            end: Some(at),
            video_mapping: None,
        };
        for index in 0..count {
            tx.index = index;
            self.effect(at, &mut tx);
            emit(trace, || {
                GbaEvent::Beat(GbaBeat {
                    at: GbaCut::new(edge),
                    grant: GbaCut::new(edge),
                    writer: GbaWriter::Debugger,
                    ..self.beat(tx, at, req.data >> (16 * index))
                })
            });
        }
    }

    fn prefetch_edge(&mut self, at: u64, trace: &mut Option<&mut dyn FnMut(GbaEvent)>) -> u16 {
        if self.prefetch_blocked() {
            return 0;
        }
        let mut irq = 0;
        let power = self.firmware.power;
        let cart = &mut self.devices.cart;
        let latch = &mut self.board.pak_latch;
        self.board
            .prefetch
            .step(self.board.waitcnt & WAIT_PREFETCH != 0, |read| {
                let access = prefetch_beat(cart, latch, power, at, read, trace);
                irq |= u16::from(access.signals.game_pak_irq) << 13;
                access.data
            });
        irq
    }

    fn beat(&self, tx: Transfer, at: u64, data: u32) -> GbaBeat {
        let address = tx.beat_addr();
        let size = match tx.region() {
            Region::Backup => Size::Byte,
            Region::Rom(_) if !tx.prefetch => Size::Word,
            _ => tx.beat_size(),
        };
        let address = if tx.region() == Region::Backup {
            tx.req.addr
        } else {
            aligned(address, size)
        };
        GbaBeat {
            at: GbaCut::new(self.firmware.power.edge(at)),
            grant: GbaCut::new(self.firmware.power.edge(tx.beat_grant)),
            seat: SeatId(0),
            writer: tx.writer(),
            sequence: tx.req.seq,
            address,
            ram: match tx.region() {
                Region::Ewram => Some(super::GbaRegion::Ewram),
                Region::Iwram => Some(super::GbaRegion::Iwram),
                _ => None,
            },
            size,
            lanes: ((1 << size as u8) - 1) << (address & 3),
            kind: tx.req.kind,
            requested_sequential: tx.req.fc & 1 != 0,
            effective_sequential: !tx.n || tx.index != 0,
            wait: Board::wait_cause(tx),
            data,
        }
    }

    fn apply_held(
        &mut self,
        at: u64,
        out: &mut dyn FrameSink,
        trace: &mut Option<&mut dyn FnMut(GbaEvent)>,
    ) -> Option<(Transfer, u32)> {
        let mut tx = self.board.held.filter(|tx| tx.due == at)?;
        let driven = tx.req.data >> (tx.index * 16);
        if let Region::Video(space) = tx.region() {
            let clock = MasterCycle(at);
            let beat = video(tx.beat_addr(), tx.beat_size(), space);
            let grant = tx.video_mapping.map_or_else(
                || self.devices.ppu.try_port(clock, beat),
                |mapping| {
                    self.devices.ppu.try_read_port(
                        clock,
                        beat,
                        VideoReadMapping::from_mode(mapping),
                    )
                },
            );
            if grant == PortGrant::Retry {
                emit(trace, || {
                    GbaEvent::VideoRetry(self.beat(tx, at, driven & mask(tx.beat_size())))
                });
                tx.due += 1;
                self.board.held = Some(tx);
                return None;
            }
            tx.beat_grant = at;
        }
        let physical = !tx.prefetch;
        if physical {
            emit(trace, || {
                GbaEvent::BeforeBeat(self.beat(tx, at, driven & mask(tx.beat_size())))
            });
        }
        let data = self.effect(at, &mut tx);
        if out.wants_gba_guest_facts() && !tx.prefetch {
            self.observe_guest_access(at, tx, data, out);
        }
        if tx.prefetch {
            emit(trace, || GbaEvent::PrefetchDemand {
                at: GbaCut::new(self.firmware.power.edge(at)),
                cycles: at.saturating_sub(tx.beat_grant),
                buffered: tx.buffered,
            });
        }
        if physical {
            emit(trace, || {
                GbaEvent::Beat(self.beat(
                    tx,
                    at,
                    if tx.req.kind.is_write() {
                        driven & mask(tx.beat_size())
                    } else if tx.video_mapping.is_some() {
                        (data >> (tx.index * 16)) & mask(tx.beat_size())
                    } else {
                        data
                    },
                ))
            });
        }
        if tx.video_mapping.is_some() {
            tx.data = data;
        } else {
            tx.data |= data << (tx.index * 16);
        }
        if tx.index + 1 < tx.count {
            tx.index += 1;
            tx.beat_grant = at;
            tx.due = tx.end.unwrap_or(at + 1);
            self.board.held = Some(tx);
            return None;
        }
        self.board.held = None;
        self.board.last_dma = tx.dma_channel.is_some();
        if tx.req.kind == CycleKind::RmwWrite && tx.dma_channel.is_none() {
            self.board.lock = false;
        }
        self.board.arm_prefetch(&tx);
        Some((tx, tx.data))
    }

    /// `MemoryPort::complete` in `quiet.rs` mirrors the memory arms for quiet
    /// stretches; change both together.
    fn effect(&mut self, at: u64, tx: &mut Transfer) -> u32 {
        if tx.prefetch {
            return if tx.buffered {
                tx.data
            } else {
                self.board.prefetch.take(tx.req.addr).unwrap_or_default()
            };
        }
        let cycle = MasterCycle(at);
        let addr = tx.beat_addr();
        let size = tx.beat_size();
        let write = tx
            .req
            .kind
            .is_write()
            .then(|| tx.req.data >> (16 * tx.index));
        if let Some(channel) = tx.dma_residue_channel() {
            return self.dma.channels[usize::from(channel)].data & mask(size);
        }
        match tx.region() {
            Region::Bios if write.is_none() => read_bios(
                &self.bios,
                &mut self.firmware.protected_word,
                tx,
                addr,
                size,
            ),
            Region::Bios => 0,
            Region::Open => {
                if write.is_some() {
                    return 0;
                }
                tx.status = CycleStatus::OpenBus;
                extract(self.board.open_word(tx.context), addr, size)
            }
            Region::Ewram => ram_access(&mut self.ewram, (addr & 0x3ffff) as usize, size, write),
            Region::Iwram => ram_access(&mut self.iwram, (addr & 0x7fff) as usize, size, write),
            Region::Io => {
                let open = extract(self.board.open_word(tx.context), addr, size);
                let access = self.mmio(cycle, addr, size, write, tx.context);
                if write.is_none() && access.decoded_lanes != (1 << size as u8) - 1 {
                    tx.status = CycleStatus::OpenBus;
                }
                combine(access, open)
            }
            Region::Video(space) => {
                let video_at = self.devices.ppu.settled_cycle();
                if let Some(mapping) = tx.video_mapping {
                    if tx.index + 1 < tx.count {
                        return 0;
                    }
                    let beat = video(aligned(tx.req.addr, tx.req.size), tx.req.size, space);
                    return self.devices.ppu.finish_read(
                        video_at,
                        beat,
                        VideoReadMapping::from_mode(mapping),
                    );
                }
                let beat = video(addr, size, space);
                self.devices.ppu.apply_port(
                    video_at,
                    beat,
                    write.map_or(PortOp::Read, PortOp::Write),
                )
            }
            Region::Rom(window) => self.rom(cycle, *tx, addr, window, write),
            Region::Backup => {
                let lane = (tx.req.addr & (size as u32 - 1)) as usize;
                let byte = |data: u32| data.to_le_bytes()[lane];
                let access = self.devices.cart.backup_byte(
                    GbaCut::new(self.firmware.power.edge(at)),
                    tx.req.addr,
                    write.map_or(ByteOp::Read, |data| ByteOp::Write(byte(data))),
                );
                self.board
                    .irq
                    .request(u16::from(access.signals.game_pak_irq) << 13);
                if tx.dma_channel.is_some() {
                    self.dma.pak_sequential = true;
                }
                if write.is_some() {
                    0
                } else {
                    (u32::from(access.data) * 0x0101_0101) & mask(size)
                }
            }
        }
    }

    fn rom(
        &mut self,
        at: MasterCycle,
        tx: Transfer,
        addr: u32,
        window: PakWindow,
        write: Option<u32>,
    ) -> u32 {
        let n = tx.index == 0 && tx.n;
        if n {
            self.board.pak_latch = (addr >> 1) & 0x00ff_ffff;
        }
        let size = tx.req.size;
        let data = match write {
            None => RomOp::Read,
            Some(value) if size == Size::Byte => {
                RomOp::Write(u16::from(value.to_le_bytes()[0]) * 0x101)
            }
            Some(value) => RomOp::Write(low_halfword(value)),
        };
        let access = self.devices.cart.rom_beat(
            GbaCut::new(self.firmware.power.edge(at.0)),
            PakBeat {
                raw_addr: if size == Size::Byte {
                    tx.req.addr
                } else {
                    addr
                },
                window,
                halfword_addr: self.board.pak_latch,
                sequence: if n {
                    PakSequence::NonSequential
                } else {
                    PakSequence::Sequential
                },
                initiator: tx.dma_channel.map_or(PakInitiator::Arm, |ch| {
                    PakInitiator::Dma(CHANNELS[usize::from(ch)])
                }),
                logical_addr: tx.req.addr,
                logical_size: size,
                logical_write: tx.req.kind.is_write().then_some(tx.req.data),
                beat_index: tx.index,
                beat_count: tx.count,
                dma: tx
                    .dma_channel
                    .map(|ch| self.dma.channels[usize::from(ch)].framing()),
            },
            data,
        );
        self.board.pak_latch = (self.board.pak_latch + 1) & 0x00ff_ffff;
        if tx.dma_channel.is_some() {
            self.dma.pak_sequential = true;
        }
        self.board
            .irq
            .request(u16::from(access.signals.game_pak_irq) << 13);
        if write.is_some() {
            0
        } else if size == Size::Byte {
            u32::from(access.data.to_le_bytes()[(addr & 1) as usize])
        } else {
            u32::from(access.data)
        }
    }
}

fn video(addr: u32, size: Size, space: VideoSpace) -> VideoBeat {
    VideoBeat {
        addr,
        space,
        size,
        lanes: (1 << size as u8) - 1,
    }
}

fn combine(reply: MmioReply, open: u32) -> u32 {
    top_bus::arm::merge_lanes(open, reply.value, reply.decoded_lanes)
}

fn extract(word: u32, addr: u32, size: Size) -> u32 {
    extract_read(word, size, addr, ArmEndian::Little)
}

const fn cheat_size(width: top_cheats::gba::Width) -> Size {
    use top_cheats::gba::Width;
    match width {
        Width::Byte => Size::Byte,
        Width::Half => Size::Word,
        Width::Word => Size::Long,
    }
}

fn trace_cheat(
    edge: u64,
    address: u32,
    size: Size,
    value: u32,
    trace: &mut Option<&mut dyn FnMut(GbaEvent)>,
) {
    let cut = GbaCut::new(edge);
    emit(trace, || {
        GbaEvent::Beat(GbaBeat {
            at: cut,
            grant: cut,
            seat: super::SeatId(0),
            writer: GbaWriter::Cheat,
            sequence: 0,
            address,
            ram: match address >> 24 {
                2 => Some(super::GbaRegion::Ewram),
                3 => Some(super::GbaRegion::Iwram),
                _ => None,
            },
            size,
            lanes: ((1 << u32::from(size as u8)) - 1) << (address & 3),
            kind: CycleKind::Write,
            requested_sequential: false,
            effective_sequential: false,
            wait: GbaWait::Internal,
            data: value,
        })
    });
}

fn emit(trace: &mut Option<&mut dyn FnMut(GbaEvent)>, event: impl FnOnce() -> GbaEvent) {
    if let Some(trace) = trace {
        trace(event());
    }
}

impl Machine {
    fn mmio(
        &mut self,
        at: MasterCycle,
        addr: u32,
        size: Size,
        data: Option<u32>,
        context: Context,
    ) -> MmioReply {
        let offset = low_halfword(addr);
        if offset & !3 == 0x0800 {
            if !self.has_wram_control() {
                return MmioReply::default();
            }
            if let Some(value) = data {
                self.board.wram = merge_bytes(self.board.wram, offset & 3, size, value) & WRAM_MASK;
                return MmioReply::default();
            }
            return MmioReply {
                value: extract(self.board.wram, addr, size),
                decoded_lanes: (1 << size as u8) - 1,
            };
        }
        if addr & 0x00ff_0000 != 0 {
            return self.log_port(at, addr, size, data);
        }
        let op = data.map_or(Mmio::Read { offset, size }, |value| Mmio::Write {
            offset,
            size,
            value,
        });
        match offset {
            0..=0x57 => return self.devices.ppu.mmio(self.devices.ppu.settled_cycle(), op),
            0x60..=0xa7 => return self.devices.sound.mmio(at, op),
            0x120..=0x12f | 0x134..=0x15b => return self.devices.sio.mmio(at, op),
            _ => {}
        }
        let Some(value) = data else {
            return self.peek_io(at.0, addr, size);
        };
        match offset {
            0xb0..=0xdf => self.dma.write(at.0, offset, size, value),
            0x100..=0x10f => self.timers.write(at.0, offset, size, value),
            0x130..=0x133 => {
                if offset >= 0x132 {
                    self.board.irq.key_control(offset - 0x132, size, value);
                } else if size == Size::Long {
                    self.board.irq.key_control(0, Size::Word, value >> 16);
                }
            }
            0x204..=0x205 => {
                let old = self.board.waitcnt;
                let next =
                    low_halfword(merge_bytes(u32::from(old), offset - 0x204, size, value)) & 0x5fff;
                if old & WAIT_PREFETCH != 0 && next & WAIT_PREFETCH == 0 {
                    self.board.prefetch.force_n = true;
                }
                self.board.waitcnt = next;
            }
            0x200..=0x203 | 0x208..=0x20b => {
                for lane in 0..size as u16 {
                    self.board
                        .irq
                        .write_byte(offset + lane, value.to_le_bytes()[usize::from(lane)]);
                }
            }
            0x300..=0x303 if Region::at(context.pc, self.board.wram) == Region::Bios => {
                if offset == 0x300 {
                    self.firmware.post |= value & 1 != 0;
                }
                if offset <= 0x301 && offset + size as u16 > 0x301 {
                    let halt = value >> (8 * (0x301 - offset));
                    if halt & 0x80 == 0 {
                        self.firmware.power.halt_at = Some(at.0 + 1);
                    } else if !self.firmware.power.waiting() {
                        self.firmware.power.stopped = true;
                    }
                }
            }
            _ => {}
        }
        MmioReply::default()
    }

    /// I/O above the first 64 KiB, which only the developer log ports decode.
    fn log_port(&mut self, at: MasterCycle, addr: u32, size: Size, data: Option<u32>) -> MmioReply {
        let Some(value) = data else {
            return self.peek_log_port(at.0, addr, size);
        };
        if addr & 0x00ff_0000 != 0x00ff_0000 {
            return MmioReply::default();
        }
        let Some(ports) = &mut self.log_ports else {
            return MmioReply::default();
        };
        if let Some(string) = ports.write(low_halfword(addr), size, value) {
            self.log_string(at, string);
        }
        MmioReply::default()
    }

    fn peek_log_port(&self, at: u64, addr: u32, size: Size) -> MmioReply {
        match &self.log_ports {
            Some(ports) if addr & 0x00ff_0000 == 0x00ff_0000 => {
                read_mmio_lanes(low_halfword(addr), size, |lane| ports.read(lane, at))
            }
            _ => MmioReply::default(),
        }
    }

    fn log_string(&mut self, at: MasterCycle, string: log_ports::StringOut) {
        let edge = GbaCut::new(self.firmware.power.edge(at.0));
        for offset in 0..log_ports::MAX_STRING {
            let address = string.address.wrapping_add(offset);
            let byte = self.peek(edge, address, Size::Byte).to_le_bytes()[0];
            if byte == 0 {
                break;
            }
            if let Some(ports) = &mut self.log_ports {
                ports.push(byte);
            }
        }
        if string.linefeed
            && let Some(ports) = &mut self.log_ports
        {
            ports.push(b'\n');
        }
    }

    const fn has_wram_control(&self) -> bool {
        !matches!(self.identity.console, GbaConsole::Ds | GbaConsole::DsLite)
    }

    fn peek_io(&self, at: u64, addr: u32, size: Size) -> MmioReply {
        let offset = low_halfword(addr);
        if self.has_wram_control() && offset & !3 == 0x0800 {
            return MmioReply {
                value: extract(self.board.wram, addr, size),
                decoded_lanes: (1 << size as u8) - 1,
            };
        }
        if addr & 0x00ff_0000 != 0 {
            return self.peek_log_port(at, addr, size);
        }
        match offset {
            0..=0x57 => self.devices.ppu.peek_mmio(offset, size),
            0x60..=0xa7 => self.devices.sound.peek(MasterCycle(at), offset, size),
            _ => read_mmio_lanes(offset, size, |lane| match lane {
                0xb0..=0xdf => self.dma.read(lane),
                0x100..=0x10f => Some(self.timers.read(at, lane)),
                0x120..=0x12f | 0x134..=0x15b => self.devices.sio.read(lane),
                0x130..=0x133 | 0x200..=0x203 | 0x208..=0x209 => self.board.irq.read(lane),
                0x204..=0x205 => Some(self.board.waitcnt.to_le_bytes()[usize::from(lane & 1)]),
                0x206..=0x207 | 0x20a..=0x20b | 0x301..=0x303 => Some(0),
                0x300 => Some(u8::from(self.firmware.post)),
                _ => None,
            }),
        }
    }

    pub(super) fn peek(&self, at: GbaCut, address: u32, size: Size) -> u32 {
        let addr = aligned(address, size);
        let context = self.board.context;
        match Region::at(addr, self.board.wram) {
            Region::Bios if Region::at(context.pc, self.board.wram) == Region::Bios => {
                read_bytes(&self.bios, (addr & 0x3fff) as usize, size)
            }
            Region::Bios => extract(self.firmware.protected_word, addr, size),
            Region::Open => extract(self.board.open_word(context), addr, size),
            Region::Ewram => read_bytes(self.ewram.bytes(), (addr & 0x3ffff) as usize, size),
            Region::Iwram => read_bytes(self.iwram.bytes(), (addr & 0x7fff) as usize, size),
            Region::Io => combine(
                self.peek_io(self.board.tick.saturating_sub(1), addr, size),
                extract(self.board.open_word(context), addr, size),
            ),
            Region::Video(space) if size == Size::Long && space != VideoSpace::Oam => {
                let low = self.devices.ppu.peek_port(video(addr, Size::Word, space));
                let high = self
                    .devices
                    .ppu
                    .peek_port(video(addr + 2, Size::Word, space));
                low | (high << 16)
            }
            Region::Video(space) => self.devices.ppu.peek_port(video(addr, size, space)),
            Region::Backup => {
                (u32::from(self.devices.cart.peek_backup(address)) * 0x0101_0101) & mask(size)
            }
            Region::Rom(_) => peek_rom(&self.devices.cart, at, addr, size),
        }
    }

    fn start_new(
        &mut self,
        at: u64,
        arm_committed: bool,
        trace: &mut Option<&mut dyn FnMut(GbaEvent)>,
    ) {
        self.dma.activate(at);
        if self.dma.drain == Some(at) {
            self.dma.drain = None;
        }
        if self.board.held.is_none() && !self.board.lock && self.dma.drain.is_none() {
            if let Some(ch) = self.dma.ready() {
                if self.dma.startup.is_some_and(|due| due <= at) || self.dma.segment.is_some() {
                    self.dma.startup = None;
                    if self.dma.segment != Some(ch) {
                        self.dma.segment = Some(ch);
                        self.dma.pak_sequential = false;
                    }
                    self.dma.unit = Some(ch);
                    let channel = self.dma.channels[usize::from(ch)];
                    self.start_dma(at, ch, channel.source, channel.size(), None, trace);
                } else if self.dma.startup.is_none() {
                    self.dma.startup = Some(at + 1);
                }
            } else if self.dma.segment.take().is_some() || self.dma.startup.take().is_some() {
                self.dma.drain = Some(at + 1);
            }
        }
        if self
            .firmware
            .power
            .halt_at
            .is_some_and(|deadline| deadline <= at)
            && self.cpu_can_halt()
        {
            self.firmware.power.halt_at = None;
            self.firmware.power.halted = true;
        }
        if self.firmware.power.halted
            && self.board.irq.wake
            && self.firmware.power.halt_wake_at.is_none()
        {
            self.firmware.power.halt_wake_at = Some(at + 1);
        }
        if self.firmware.power.halt_wake_at == Some(at) {
            self.firmware.power.halted = false;
            self.firmware.power.halt_wake_at = None;
            let woke = self.cpu.wake_at(at);
            debug_assert!(woke || self.board.posted.is_some());
        }
        if !(self.firmware.power.halted
            || self.firmware.power.halt_at.is_some() && self.cpu_can_halt())
        {
            self.arm_step(at, None, arm_committed, trace);
        }
    }

    /// Between instructions, or waiting for a bus that DMA owns.
    fn cpu_can_halt(&self) -> bool {
        self.cpu.at_boundary() || self.board.posted.is_some()
    }

    fn start_dma(
        &mut self,
        at: u64,
        ch: u8,
        address: u32,
        size: Size,
        data: Option<u32>,
        trace: &mut Option<&mut dyn FnMut(GbaEvent)>,
    ) {
        let sequential = self.dma.pak_sequential
            && (data.is_some()
                || !self.dma.channels[usize::from(ch)].follows_block_end(self.board.wram));
        let req = arm_cycle_req(
            DMA[usize::from(ch)],
            self.dma.seq,
            if data.is_some() {
                CycleKind::Write
            } else {
                CycleKind::Read
            },
            address,
            size,
            data.unwrap_or_default(),
            Time::gba(at),
            ArmMeta {
                cycle: if sequential {
                    ArmCycleKind::Sequential
                } else {
                    ArmCycleKind::NonSequential
                },
                privileged: false,
            },
        );
        self.dma.seq = self.dma.seq.wrapping_add(1);
        let tx = self.board.begin(
            req,
            self.board.context,
            at,
            Some((ch, sequential)),
            self.identity.console,
            self.devices.ppu.begin_read().mode(),
        );
        self.board.held = Some(tx);
        emit(trace, || {
            GbaEvent::Grant(tx.grant_receipt(self.firmware.power))
        });
    }

    fn complete_dma(
        &mut self,
        at: u64,
        index: u8,
        tx: Transfer,
        data: u32,
        trace: &mut Option<&mut dyn FnMut(GbaEvent)>,
    ) {
        if tx.req.kind.is_write() {
            let irq = self.dma.complete_unit(index, tx.req.size);
            self.board.irq.request(irq);
            if irq != 0 {
                emit(trace, || GbaEvent::IrqRequest {
                    at: GbaCut::new(self.firmware.power.edge(at)),
                    bits: irq,
                });
            }
        } else {
            let ch = &mut self.dma.channels[usize::from(index)];
            if tx.req.addr >= 0x0200_0000 {
                ch.data = if tx.req.size == Size::Word {
                    (data & 0xffff) * 0x1_0001
                } else {
                    data
                };
                self.board.dma_latch = ch.data;
            }
            let dest = ch.dest;
            let data = if tx.req.size == Size::Word {
                (ch.data >> (8 * (dest & 2))) & 0xffff
            } else {
                ch.data
            };
            self.start_dma(at, index, dest, tx.req.size, Some(data), trace);
        }
    }

    fn arm_step(
        &mut self,
        at: u64,
        result: Option<(u32, Cycle)>,
        committed_here: bool,
        trace: &mut Option<&mut dyn FnMut(GbaEvent)>,
    ) {
        if self.cpu.now() > at && result.is_none() {
            return;
        }
        let irq = Received {
            level: u8::from(self.board.irq.pin),
            since: self.board.irq.pin_since,
            edge_id: 0,
        };
        let blocked = self.board.held.is_some()
            || !self.board.lock
                && (self.dma.unit.is_some()
                    || self.dma.startup.is_some()
                    || self.dma.drain.is_some()
                    || self.dma.segment.is_some());
        // The CPU's internal deadline and bank-conflict counters are measured
        // in oscillator cycles. The board converts only at its public seam.
        let completion_only = result.is_some();
        let mut bus = ArmPort {
            board: &mut self.board,
            power: self.firmware.power,
            at,
            result,
            blocked,
            console: self.identity.console,
            video_mapping: self.devices.ppu.begin_read().mode(),
            committed_here,
            trace,
        };
        if completion_only {
            bus.board.context = self.cpu.bus_context().into();
            self.cpu.run(
                &mut bus,
                &GbaInputs { irq },
                Limit {
                    until: at + 1,
                    steps: 1,
                },
            );
        } else {
            // A CPU bus transaction starts once, but local micro-operations
            // on the same oscillator edge may precede it.
            loop {
                bus.board.context = self.cpu.bus_context().into();
                self.cpu.run(
                    &mut bus,
                    &GbaInputs { irq },
                    Limit {
                        until: at + 1,
                        steps: 1,
                    },
                );
                if self.cpu.now() > at
                    || bus.board.held.is_some_and(|tx| tx.dma_channel.is_none())
                    || bus.board.posted.is_some()
                {
                    break;
                }
            }
        }
        self.board.context = self.cpu.bus_context().into();
    }

    pub(super) fn valid_board(
        b: &Board,
        dma: &Dma,
        timers: &Timers,
        cpu: &GbaCpu,
        cut: GbaCut,
        power: Power,
    ) -> bool {
        let next = b.tick;
        let edge = cut.edge();
        let phase_ok = power.valid(next, edge)
            && b.field_start <= edge
            && b.field_start % CYCLE == 0
            && b.mutation
                .is_none_or(|m| m.edge == edge && edge != u64::MAX);
        if !phase_ok {
            return false;
        }
        b.wram & !WRAM_MASK == 0
            && b.waitcnt & !0x5fff == 0
            && b.pak_latch <= 0x00ff_ffff
            && b.prefetch.valid()
            && b.irq.valid(next)
            && dma.valid(next)
            && timers.valid(next)
            && (cpu.now() <= next
                || b.held
                    .is_some_and(|tx| tx.dma_channel.is_none() && tx.end == Some(cpu.now())))
            && b.context == Context::from(cpu.bus_context())
            && b.last_input.is_none_or(Input::valid)
            && b.inputs.iter().flatten().all(|i| {
                i.edge >= edge
                    && i.edge < u64::MAX
                    && i.valid()
                    && b.last_input
                        .is_some_and(|last| (i.edge, i.seq) <= (last.edge, last.seq))
            })
            && b.inputs.windows(2).all(|pair| {
                pair[1].is_none_or(|right| {
                    pair[0].is_some_and(|left| (left.edge, left.seq) < (right.edge, right.seq))
                })
            })
            && power
                .halt_wake_at
                .is_none_or(|at| power.halted && at == next)
            && (!power.halted || cpu.at_boundary() || b.posted.is_some())
            && b.posted.is_none_or(|posted| {
                posted.req.master == ARM.master && valid_request(posted.req, next)
            })
            && b.held.is_none_or(|tx| {
                tx.index < tx.count
                    && (1..=2).contains(&tx.count)
                    && tx.req.request.edge <= tx.grant
                    && tx.grant <= tx.beat_grant
                    && tx.beat_grant < next
                    && tx.due >= next
                    && tx.end.is_none_or(|end| (tx.due..=next + 18).contains(&end))
                    && tx.wram & !WRAM_MASK == 0
                    && tx.video_mapping.is_some()
                        == (matches!(tx.region(), Region::Video(_)) && !tx.req.kind.is_write())
                    && tx.video_mapping.is_none_or(|mode| mode < 8)
                    && valid_request(tx.req, next)
                    && tx
                        .dma_channel
                        .is_none_or(|ch| ch < 4 && tx.req.master == ch + 1)
            })
            && b.held.and_then(|tx| tx.dma_channel) == dma.unit
            && match (
                b.posted,
                b.held.filter(|tx| tx.dma_channel.is_none()),
                cpu.bus_receipt(),
            ) {
                (Some(posted), None, Some(GbaBusReceipt::Posted(req))) => posted.req == req,
                (None, Some(tx), Some(GbaBusReceipt::Granted { request, effect })) => {
                    tx.req == request && tx.end == effect
                }
                (None, None, None) => true,
                _ => false,
            }
    }
}

/// The BIOS drives its word only while the CPU executes there.
fn read_bios(bios: &[u8], protected: &mut u32, tx: &Transfer, addr: u32, size: Size) -> u32 {
    if Region::at(tx.context.pc, tx.wram) == Region::Bios {
        *protected = read_bytes(bios, (addr & 0x3ffc) as usize, Size::Long);
    }
    extract(*protected, addr, size)
}

fn peek_rom(cart: &Slot, at: GbaCut, addr: u32, size: Size) -> u32 {
    let halfword = addr >> 1;
    let low = cart.peek_rom(at, halfword);
    match size {
        Size::Byte => u32::from(low.to_le_bytes()[(addr & 1) as usize]),
        Size::Word => u32::from(low),
        Size::Long => u32::from(low) | (u32::from(cart.peek_rom(at, halfword + 1)) << 16),
    }
}

fn valid_request(req: CycleReq, next: u64) -> bool {
    req.request.domain == DomainId::Gba
        && req.request.edge < next
        && matches!(
            req.kind,
            CycleKind::Read
                | CycleKind::Write
                | CycleKind::Fetch
                | CycleKind::RmwRead
                | CycleKind::RmwWrite
        )
        && req.fc <= 3
        && req.refresh.is_none()
        && req.extra_clocks == 0
}

/// One halfword of the opcode stream, answered by the cartridge.
fn prefetch_beat(
    cart: &mut Slot,
    latch: &mut u32,
    power: Power,
    at: u64,
    read: PrefetchRead,
    trace: &mut Option<&mut dyn FnMut(GbaEvent)>,
) -> CartAccess<u16> {
    let raw_addr = read.addr.wrapping_add(u32::from(read.index) * 2);
    let Region::Rom(window) = Region::at(raw_addr, 0) else {
        return CartAccess::default();
    };
    *latch = (raw_addr >> 1) & 0x00ff_ffff;
    if trace.is_none() {
        if let Some(data) = cart.plain_read(*latch) {
            *latch = latch.wrapping_add(1) & 0x00ff_ffff;
            return CartAccess {
                data,
                ..CartAccess::default()
            };
        }
    }
    let edge = GbaCut::new(power.edge(at));
    let beat = GbaBeat {
        at: edge,
        grant: GbaCut::new(power.edge(at.saturating_sub(u64::from(read.clocks)))),
        seat: SeatId(0),
        writer: GbaWriter::Prefetch,
        sequence: read.addr >> 1,
        address: raw_addr,
        ram: None,
        size: Size::Word,
        lanes: 3 << (raw_addr & 2),
        kind: CycleKind::Fetch,
        requested_sequential: true,
        effective_sequential: true,
        wait: GbaWait::Prefetch,
        data: 0,
    };
    emit(trace, || GbaEvent::BeforeBeat(beat));
    let access = cart.rom_beat(
        edge,
        PakBeat {
            raw_addr,
            window,
            halfword_addr: *latch,
            sequence: PakSequence::Sequential,
            initiator: PakInitiator::Prefetch,
            logical_addr: read.addr,
            logical_size: read.size,
            logical_write: None,
            beat_index: read.index,
            beat_count: read.size as u8 / 2,
            dma: None,
        },
        RomOp::Read,
    );
    *latch = latch.wrapping_add(1) & 0x00ff_ffff;
    emit(trace, || {
        GbaEvent::Beat(GbaBeat {
            data: u32::from(access.data),
            ..beat
        })
    });
    access
}

struct ArmPort<'b, 't, 'p> {
    board: &'b mut Board,
    power: Power,
    at: u64,
    result: Option<(u32, Cycle)>,
    blocked: bool,
    console: GbaConsole,
    video_mapping: u8,
    committed_here: bool,
    trace: &'t mut Option<&'p mut dyn FnMut(GbaEvent)>,
}

impl Bus for ArmPort<'_, '_, '_> {
    const OBSERVED: bool = true;

    fn wants_arm_debug(&self) -> bool {
        self.trace.is_some()
    }

    fn arm_debug(&mut self, at: u64, event: top_bus::arm::ArmDebugEvent) {
        emit(self.trace, || GbaEvent::Flow {
            clock: at,
            at: GbaCut::new(self.power.edge(at.min(self.at))),
            event,
            committed: self.committed_here
                || !matches!(event, top_bus::arm::ArmDebugEvent::Instruction { .. }),
        });
    }

    fn cycle(&mut self, req: &CycleReq) -> Access {
        if !valid_request(*req, self.at + 1)
            || req.master != ARM.master
            || self.board.posted.is_some_and(|posted| posted.req != *req)
        {
            return Access::Posted;
        }
        if self.blocked || self.board.held.is_some() {
            self.board.posted.get_or_insert(Posted {
                req: *req,
                context: self.board.context,
            });
            return Access::Posted;
        }
        let context = self
            .board
            .posted
            .take()
            .map_or(self.board.context, |posted| posted.context);
        let tx = self.board.begin(
            *req,
            context,
            self.at,
            None,
            self.console,
            self.video_mapping,
        );
        self.board.held = Some(tx);
        emit(self.trace, || GbaEvent::Grant(tx.grant_receipt(self.power)));
        Access::Granted(Timing {
            grant: self.at,
            sample: SampleAt::None,
            effect: tx.end,
            end: tx.end,
        })
    }

    fn finish(&mut self, master: MasterId, seq: u32) -> Finish {
        if master != ARM.master || self.result.is_none_or(|(token, _)| token != seq) {
            Finish::Pending
        } else {
            self.result
                .take()
                .map_or(Finish::Pending, |(_, cycle)| Finish::Done(cycle))
        }
    }

    fn granted(&self, master: MasterId, seq: u32) -> bool {
        master == ARM.master
            && (self
                .board
                .held
                .is_some_and(|tx| tx.req.master == master && tx.req.seq == seq)
                || self.result.is_some_and(|(token, _)| token == seq))
    }

    fn abandon(&mut self, master: MasterId, at: u64) -> u64 {
        if master == ARM.master {
            self.board.held = self.board.held.filter(|tx| tx.req.master != master);
            self.board.posted = None;
            self.board.lock = false;
        }
        at
    }

    fn dismiss(&mut self, _: MasterId, _: u64) {}

    fn until(&self) -> u64 {
        self.at + 1
    }

    fn charge(&mut self, nominal: u16) -> u32 {
        u32::from(nominal)
    }

    fn arm_execute(&mut self, _: MasterId, _: u64, execute: u32, pc: u32) {
        self.board.context.execute = execute;
        self.board.context.pc = pc;
    }

    fn instruction_retired(&mut self, at: u64) {
        // Internal work completes architecturally when charged, whose commit
        // is the current scheduler edge even if the next CPU edge is later.
        emit(self.trace, || GbaEvent::Retired {
            clock: at,
            at: GbaCut::new(self.power.edge(at.min(self.at))),
        });
    }

    fn committed(&mut self, at: u64) {
        self.committed_here |= at == self.at;
    }

    fn probe_boundary(&mut self, event: &ProbeEvent, _: u64) {
        if matches!(event, ProbeEvent::HandlerEntry { .. }) {
            self.probe(event);
        }
    }

    fn probe(&mut self, event: &ProbeEvent) {
        if let Some(trace) = self.trace {
            if let Some(event) = GbaEvent::arm(*event, self.committed_here, self.power) {
                trace(event);
            }
        }
    }
}

#[cfg(test)]
impl Machine {
    pub(super) fn seed_firmware_io(&mut self, offset: u32, size: Size, value: u32) {
        self.mmio(
            MasterCycle(0),
            0x0400_0000 + offset,
            size,
            Some(value),
            self.board.context,
        );
    }

    pub(super) fn seed_rom_fixture(&mut self, thumb: bool, prefetch: bool) {
        let mut regs = self.cpu.snapshot().architecture;
        regs.cpsr |= u32::from(thumb) << 5;
        regs.r[0] = 0x1234_5678;
        regs.r[1] = 1;
        self.cpu = GbaCpu::boot(ARM, 0, 0x0800_0000, regs);
        self.board.context = self.cpu.bus_context().into();
        self.board.waitcnt = if prefetch { WAIT_PREFETCH } else { 0 };
    }

    pub(super) fn seed_dma_fixture(&mut self, at: u64, source: u32, count: u16) {
        self.dma.write(at, 0xd4, Size::Long, source);
        self.dma.write(at, 0xd8, Size::Long, 0x0300_0100);
        self.dma
            .write(at, 0xdc, Size::Long, 0x8000_0000 | u32::from(count));
    }

    /// Stop the CPU so only devices and DMA use the bus.
    pub(super) fn seed_halt_fixture(&mut self) {
        // HALT takes effect only between instructions.
        self.cpu = GbaCpu::from_prefetched(ARM, 0, self.cpu.snapshot().architecture, true);
        self.board.context = self.cpu.bus_context().into();
        self.firmware.power.halted = true;
    }

    pub(super) fn seed_split_fixture(&mut self) {
        ram_access(&mut self.iwram, 0, Size::Long, Some(0x89ab_cdef));
        self.dma.write(0, 0xd4, Size::Long, 0x0300_0000);
        self.dma.write(0, 0xd8, Size::Long, 0x0200_0000);
        self.dma.write(0, 0xdc, Size::Long, 0x8400_0001);
    }
}

#[cfg(test)]
mod tests {
    use super::{Board, GbaConsole, Region, Size};

    #[test]
    fn wram_rows_resolve_aliases_and_lockup() {
        let mut board = Board::cold(0);
        assert!(Region::at(0x02ff_ffff, board.wram) == Region::Ewram);
        assert_eq!(board.wait(Region::Ewram, true, GbaConsole::Agb001), 3);
        board.wram = 0x0e00_0020;
        assert_eq!(board.wait(Region::Ewram, true, GbaConsole::Ags101), 2);
        assert_eq!(board.wait(Region::Ewram, false, GbaConsole::Oxy001), 0);
        board.wram = 0x0f00_0020;
        assert_eq!(board.wait(Region::Ewram, false, GbaConsole::Agb001), 0);
        board.wram = 0x0d00_0000;
        assert!(Region::at(0x0200_0000, board.wram) == Region::Iwram);
        board.wram = 0x0d00_0021;
        assert!(Region::at(0x0200_0000, board.wram) == Region::Bios);
        assert!(Region::at(0x0000_0000, board.wram) == Region::Ewram);
        assert_eq!(super::extract(board.wram, 0x04ff_0802, Size::Word), 0x0d00);
    }
}
