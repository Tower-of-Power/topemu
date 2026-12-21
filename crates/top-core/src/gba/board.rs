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
//! Route the hardware-only rows to `sio.rs` when its device is present. That
//! header defines serial register behavior and pin timing for TopEmu. \[2\]\[8\]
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
