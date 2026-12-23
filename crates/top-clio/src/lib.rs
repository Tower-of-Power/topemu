// SPDX-License-Identifier: MPL-2.0
//! 3DO CLIO system I/O, interrupt, timer, XBUS and audio/video interface ASIC —
//! Blue (`0x0200_0000`), Red (`0x0201_0000`), Green (`0x0202_0000`, Panasonic
//! IC140 / `MN7A02IUDB`), Preen (`0x0202_2000`) and Anvil (`0x0400_0000`).
//!
//! # Used in
//!
//! 3DO Interactive Multiplayer consoles: Panasonic FZ-1 (`Green` CLIO, IC140),
//! Panasonic FZ-10 (`Green` and late combined `Anvil` MADAM+CLIO revisions),
//! `GoldStar` GDO-101M (`Green` / `Anvil`), Sanyo IMP-21J Try (`Preen` /
//! `Anvil`), and Creative 3DO Blaster (`Green`). Early development hardware
//! used `Blue` and `Red` silicon; production retail software targets `Green`
//! and `Anvil` (official \[1]\[2]\[3], consensus \[4]\[5]).
//!
//! Provenance and clean-room separation: this specification was authored from
//! period 3DO hardware documentation \[1]\[2], the Panasonic FZ-1 Technical
//! Guide \[3], and cross-checked against pinned Opera libretro \[4] and MAME
//! \[5] sources. Every table and behavioural contract is written in `TopEmu`'s
//! own words without copying code, comments or emulator-private identifiers.
//! Per `docs/process/CLEAN-ROOM.md`, **the Stage 1 researchers who authored
//! and updated this specification (including the cold-boot POST `AUDIN`/
//! `AUDOUT` and `WDOG` update, the `U-1078` XBUS `ExpCtl`/DIPIR update, and
//! the `U-1039` raster/VCNT/serial-clock/`ROD` update) read pinned Opera,
//! MAME, and Portfolio vendor sources and will NOT implement `top-clio`,
//! `top-dspp`, or `top-core`**.
//!
//! # Overview
//!
//! CLIO is the secondary digital system ASIC of the 3DO architecture, paired
//! with MADAM (memory controller, DMA address stacks, CEL engine, MMU, matrix
//! engine; see S-MADAM `#439`) and AMY / external video encoder (Brooktree or
//! VP536). CLIO integrates:
//!
//! - **Interrupt controller**: two 32-bit interrupt status/enable banks
//!   (`INT0`, `INT1`) plus a `BADBITS` error register, driving the ARM60
//!   `nFIQ` input (production `nIRQ` is unconnected) (official \[1]\[2]).
//! - **System timers**: 16 16-bit down-counters with reload, cascade chaining,
//!   a programmable `SLACK` real-time prescaler, and odd-timer interrupts
//!   (official \[1]\[2]).
//! - **Expansion bus (XBUS) host interface**: 8-bit bi-directional host
//!   controller with programmable bus timing (`TYPE1..4`), DIPIR media-change
//!   protection latches, DMA handshake, and Device 15 overflow/hot-plug
//!   monitoring toward `top-machine-tdo::drive` (cross-reference `#445`)
//!   (official \[1]\[2]\[3]).
//! - **DSPP host interface and audio FIFOs**: register and memory windows into
//!   the embedded DSPP core (specified in `crates/top-dspp/src/lib.rs`), 13
//!   RAM-to-DSPP input FIFOs, 4 DSPP-to-RAM output FIFOs, DMA request/enable
//!   controls, and serial I2S audio output dividers (`AUDOUT`) (official
//!   \[1]\[2]\[3]).
//! - **Video display line processor (VDLP) pixel pipeline and sync counters**:
//!   `HCNT`/`VCNT`/`HDELAY`, `VINT0`/`VINT1` scanline interrupts, `PCSC` sync
//!   pulses to MADAM, triple 32-entry CLUT, background/bypass/dither logic,
//!   and horizontal/vertical positional interpolation driving the 12-bit
//!   multiplexed RGB bus to AMY/video encoder (official \[1]\[3]).
//! - **System control**: reset cause and soft/DIPIR reset controller
//!   (`CSTATBITS`), analog-RC watchdog (`WDOG`), 4-bit general-purpose I/O
//!   (`ADBIO`/`ADBCTL`), and video/system PRNG (`SEED`/`RAND`) (official
//!   \[1]\[2]).
//!
//! Clock domains (official \[1]\[3]):
//!
//! - **System clock (`X25M`)**: 50.000 MHz master oscillator divided by 2 in
//!   MADAM to **25.000 MHz** (40 ns tick). Clocks CLIO control logic, timers,
//!   XBUS timing, DMA handshake, and the embedded DSPP core. ARM60 runs at
//!   `X25M / 2 = 12.500 MHz`.
//! - **Video clock (`V25M` / `XV25M`)**: 24.5454 MHz crystal on NTSC boards
//!   (pixel clock 12.2727 MHz = square-pixel RS-170A; PAL uses a 29.500 MHz
//!   oscillator — half of the 59,000,000 Hz video root modelled in `#433` —
//!   for a 14.750 MHz pixel clock; see `U-1005`). Connected directly to CLIO and
//!   buffered to MADAM and the video encoder (official \[1]\[3]).
//! - **Audio DAC clock (`XACLK`)**: external **16.9344 MHz** crystal
//!   (`44,100 Hz * 384`, IC200/IC210 on FZ-1) driving CLIO's `AUDOUT` bit
//!   clock (`AUDBCK`) and word-select (`AUDWS`) dividers (official \[1]\[3]).
//!
//! # Register / port map
//!
//! CLIO occupies `0x0340_0000..=0x0340_3FFF` (16 KiB) within the 64 KiB
//! `0x0340_0000..=0x0340_FFFF` window; MADAM supplies `A15..A2` to CLIO and
//! decodes `A15:A14 = 00` for CLIO, `01` for `Other-1`, `10` for `Other-2`,
//! and `11` for `UNCLE` (`0x0340_C000..=0x0340_FFFF`, FMV/Woody cartridge).
//! `0x0341_0000..=0x034F_FFFF` is reserved. All CLIO accesses are 32-bit
//! waited cycles (minimum 5 `X25M` ticks non-sequential, 3 ticks sequential);
//! CPU byte writes to CLIO hardware registers trigger a MADAM data abort
//! (`BITE`), whereas byte reads are permitted (official \[1]\[2]).
//!
//! ## Core system, video counters, interrupts and GPIO (`0x0000..=0x0088`)
//!
//! ```text
//! Offset       Name           Access  Fields / notes
//! 0x0000       CLIOREV        R       ASIC ID: 0x0200_0000 Blue, 0x0201_0000 Red,
//!                                     0x0201_0001 Red wirewrap, 0x0202_0000 Green,
//!                                     0x0202_2000 Preen, 0x0400_0000 Anvil
//! 0x0004       CSYSBITS       R/W     31:16 SoftRev, 11:9 BIST, rest spare
//! 0x0008       VINT0          W       10:0 scanline target for VINT0 (R: see §3)
//! 0x000C       VINT1          W       10:0 scanline target for VINT1 (R: see §3)
//! 0x0010..1F   MULTICHIP      R/W     Green multi-chip; Anvil: 0x0010 DigVidEnc,
//!                                     0x0014 SbusState (see U-1050)
//! 0x0020       AUDIN          R/W     1 Enable, 0 Format (0=I2S, 1=FM); reset to 0 on PON/ROD (not read-clear)
//! 0x0024       AUDOUT         R/W     31 ENABLE, 30 LEFTHIGH, 29 POSHIGH,
//!                                     19:16 BITCLKR ((b+1)*2), 15:8 WRDSTRT,
//!                                     7:0 WRDREL ((r+1)*2); reset to 0 on PON/ROD (not read-clear)
//! 0x0028       CSTATBITS      R/W     11:9 BIST, 6 DIPIRES (W0C), 5 CLRDIP (W),
//!                                     4 SOFTRES (W), 3 WDOG counter==8 (R),
//!                                     2 WDOG pin (R), 1 RODBIT (W0C), 0 PONBIT (W0C)
//! 0x002C       WDOG           W       Low nibble 0xB restarts watchdog; R ignored
//! 0x0030       HCNT           R/W     10:0 horizontal counter (test write only)
//! 0x0034       VCNT           R/W     11 F0 (0=even/left, 1=odd), 10:0 V count
//! 0x0038       SEED           R/W     32-bit video/PRNG seed (see U-1048)
//! 0x003C       RAND           R       Current pseudo-random value (see U-1048)
//! 0x0040       SetInt0Bits    R/W     R: INT0 pending; W: set bits (b31 summary)
//! 0x0044       ClrInt0Bits    R/W     R: INT0 pending; W: clear bits
//! 0x0048       SetInt0EnBits  R/W     R: INT0 enable (b31 reads 1); W: set enables
//! 0x004C       ClrInt0EnBits  R/W     R: INT0 enable (b31 reads 1); W: clear enables
//! 0x0050       SetMode        R/W     W: set DMA IRQ mode bits (1=EOL, 0=EOD+empty)
//! 0x0054       ClrMode        R/W     W: clear DMA IRQ mode bits
//! 0x0058       BadBits        R/W     27 DMANFW dir, 26:22 DMANFW ch, 21 DMANFW,
//!                                     20 PRIV, 19:16 EO ovf, 14:13 AudIn unf,
//!                                     12:0 EI unf; Green: any write clears 20..27
//! 0x0060       SetInt1Bits    R/W     R: INT1 pending; W: set bits
//! 0x0064       ClrInt1Bits    R/W     R: INT1 pending; W: clear bits
//! 0x0068       SetInt1EnBits  R/W     R: INT1 enable; W: set enables
//! 0x006C       ClrInt1EnBits  R/W     R: INT1 enable; W: clear enables
//! 0x0080       HDELAY         R/W     7:0 HSYNC input delay (delay = value + 1)
//! 0x0084       ADBIO          R/W     7:4 DDR (0=in,1=out), 3:0 pads (R=live pad:
//!                                     b0 NTSC/PAL, b1 audio enable, b2 ROM bank,
//!                                     b3 force WDOG); 22k pulldowns, DDR=0 on R
//! 0x0088       ADBCTL         R/W     1:0 encoder bus (00=12b Philips, 01=24b BT)
//! ```
//!
//! ## System timers (`0x0100..=0x0220`)
//!
//! ```text
//! Offset       Name           Access  Fields / notes
//! 0x0100+8*n   TimerN         R/W     15:0 current 16-bit count (n = 0..15); 31:16=0
//! 0x0104+8*n   TimerBackN     R/W     15:0 reload value (n = 0..15); 31:16=0
//! 0x0200       SetTm0         R/W     R: ctrl timers 0..7; W: set bits (4 bits/tm)
//! 0x0204       ClrTm0         R/W     R: ctrl timers 0..7; W: clear bits
//! 0x0208       SetTm1         R/W     R: ctrl timers 8..15; W: set bits (4 bits/tm)
//! 0x020C       ClrTm1         R/W     R: ctrl timers 8..15; W: clear bits
//! 0x0220       SLACK          R/W     9:0 timer slack reload (see U-1045)
//! ```
//!
//! ## Audio FIFO and DMA control (`0x0300..=0x03FF`)
//!
//! ```text
//! Offset       Name           Access  Fields / notes
//! 0x0300       FIFOINIT       W       19:16 DSPP->DMA[0:3], 14:13 AudIn (unimpl),
//!                                     12:0 DMA->DSPP[0:12]; resets FIFO & clears
//!                                     matching DMAREQEN bit
//! 0x0304       DMAREQEN       R/W     W: set DMA req enables (Red: W-only; Green: R/W)
//! 0x0308       DMAREQDIS      W/R     W: clear DMA req enables (R: returns enable)
//!                                     Bits: 30 Ext->DMA, 29 Uncle->DMA, 20 XBUS,
//!                                     19:16 DSPP->DMA[0:3], 15 DMA->DSPP N-mem,
//!                                     14 DMA->Ext, 13 DMA->Uncle, 12:0 DMA->DSPP
//! 0x0380..B0   EIFifoStat     R       Channels 0..12 (stride 4): 3:0 count,
//!                                     4 underflow, 5 EOD (0x03B4/B8 unimpl)
//! 0x03C0..CC   EOFifoStat     R       Channels 0..3 (stride 4): 3:0 count,
//!                                     4 overflow, 5 flush
//! ```
//!
//! ## Expansion bus (XBUS) host interface (`0x0400..=0x05FF`)
//!
//! ```text
//! Offset       Name           Access  Fields / notes
//! 0x0400       SetExpCtl      R/W     15 EXPRST (R/W level), 14 DMARST (W1 pulse;
//! 0x0404       ClrExpCtl      R/W     R=EXPRST), 11 DMAON (R/W), 10 DMAACT (R),
//!                                     9 DMAWR (R/W, 1=to XBUS, 0=from),
//!                                     7 ARMCTL (R/clr, W1S on SetExpCtl),
//!                                     6 ARMCTLRQ (R)
//! 0x0408       TYPE0_4        R/W     31:24 TYPE1 (int WRSEL/WRDAT), 23:16 TYPE2
//!                                     (int RD), 15:8 TYPE3 (ext WRSEL/WRDAT),
//!                                     7:0 TYPE4 (ext RD); per byte: 7:5 setup-1,
//!                                     4:2 strobe-1, 1:0 hold-1; TYPE0 fixed
//! 0x040C       XFRCNT         R/W     23:0 XBUS DMA byte count (do not write live)
//! 0x0410       DIPIR1         R       Green: 15 DPR1, 14 OLDDPR1, 7:0 dev#
//!                                     (Red packs DIPIR1 in 31:16, DIPIR2 in 15:0)
//! 0x0414       DIPIR2         R       Green: 15 DPR2, 14 OLDDPR2, 7:0 dev#
//! 0x0500..3F   SEL            R/W     W: latch dev#[7:0], start WR_SEL, request/
//!                                     grant ARMCTL; R: read latch (no bus cycle);
//!                                     16-word mirror
//! 0x0540..7F   POLL           R/W     RD_POL / WR_POL cycle (7:0 byte); 16-word mirror
//! 0x0580..BF   CMDSTAT        R/W     RD_STAT / WR_COM cycle (7:0 byte); 16-word mirror
//! 0x05C0..FF   DATA           R/W     RD_DATA / WR_DATA cycle (7:0 byte); 16-word mirror
//! ```
//!
//! ## DSPP host interface (`0x17D0..=0x3FFF`)
//!
//! ```text
//! Offset         Name         Access  Fields / notes
//! 0x17D0         SEMAPHORE    R/W     R: 19 ARM_WR, 18 DSP_WR, 17 ARM_ACK,
//!                                     16 DSP_ACK, 15:0 data; W: 15:0 data (sets b19,
//!                                     clears b18..16)
//! 0x17D4         SEMAACK      W       Any write sets ARM_ACK (bit 17)
//! 0x17E0         DSPPDMA      R/W     DSPP write address for N-stack DMA (CRC 15)
//! 0x17E4         DSPPRST0     W       1-tick DSPP reset (retains current DSPPRLD)
//! 0x17E8         DSPPRST1     W       2-tick DSPP reset (loads default DSPPRLD=565)
//! 0x17F0         NOISE        R       15:0 DSPP white-noise generator output
//! 0x17F4         DSPPPC       R       15:0 current DSPP PC
//! 0x17F8         DSPPNR       R       15:0 current DSPP instruction register (NR)
//! 0x17FC         DSPPGW       R/W     Green/Red: 4 Error, 3 Reset, 2 Sleep(R),
//!                                     1 GW-step, 0 GW (run); Blue omits bit 1
//! 0x1800..1BFF   DSPPN32      W       N-memory (512x16b), 2 DSP words/32-bit write
//!                                     (0x1C00..1FFF mirror/unused; see U-1056)
//! 0x2000..27FF   DSPPN16      W       N-memory (512x16b), 1 DSP word in 15:0/write
//!                                     (0x2800..2FFF mirror/unused; see U-1056)
//! 0x3000..30FF   DSPPEI32     W       EI memory (128x16b), 2 DSP words/32-bit write
//!                                     (0x3100..31FF unused; 0x3200..33FF reserved)
//! 0x3400..35FF   DSPPEI16     W       EI memory (128x16b), 1 DSP word in 15:0/write
//!                                     (0x3600..37FF unused)
//! 0x3800..39FF   DSPPEO32     R       EO memory, 2 DSP words/32-bit read
//!                                     (0x3800..381F quick-out; 0x39DC INT|DSPPRLD)
//! 0x3C00..3FFF   DSPPEO16     R       EO memory, 1 DSP word in 15:0/read
//!                                     (0x3C00..3C3F quick-out; 0x3FB8 INT;
//!                                     0x3FBC DSPPRLD)
//! ```
//!
//! # Behaviour and quirks
//!
//! ## 1. Interrupt controller (`INT0`, `INT1`, `BADBITS`) and ARM60 routing
//!
//! 1. **Line routing to ARM60 (`nFIQ` vs `nIRQ`).** All operational hardware
//!    interrupts in CLIO aggregate onto the single ARM60 `nFIQ` input line.
//!    `nIRQ` was reserved for development/debug hardware and is unconnected on
//!    production boards (official \[1] §3.11 p. 69, consensus \[4]\[5]). When
//!    `nFIQ` is asserted while MADAM's CEL engine is active, MADAM pauses the
//!    CEL engine at the next CEL boundary so the CPU can take the exception;
//!    in-flight coprocessor operations are allowed to finish gracefully before
//!    interrupt entry (official \[1] §3.11 p. 69). CLIO suppresses transitions
//!    on `nFIQ` while `MCLK` is high (`U-1047`).
//! 2. **Complete `INT0` bit map (`0x0040..=0x004C`).** Every edge-sensitive
//!    source sets an internal flip-flop; level-sensitive sources pass the live
//!    state directly into the enable gate (official \[1] §3.11.1 p. 70–71,
//!    \[2] p. 24–25):
//!
//! ```text
//! Bit    Name       Source                        Mode?  Trigger
//! 0      VINT0      Vertical scanline compare 0   no     edge
//! 1      VINT1      Vertical scanline compare 1   no     edge
//! 2      EXINT      Expansion bus (XBUS) INT-     no     level
//! 3      TIMINT15   Timer 15 underflow            no     edge
//! 4      TIMINT13   Timer 13 underflow            no     edge
//! 5      TIMINT11   Timer 11 underflow            no     edge
//! 6      TIMINT9    Timer 9 underflow             no     edge
//! 7      TIMINT7    Timer 7 underflow             no     edge
//! 8      TIMINT5    Timer 5 underflow             no     edge
//! 9      TIMINT3    Timer 3 underflow             no     edge
//! 10     TIMINT1    Timer 1 underflow             no     edge
//! 11     DSPPINT    DSPP write to EO 0x3EE        no     edge
//! 12..15 DDRINT0..3 DMA DSPP->RAM ch 0..3         no     edge
//! 16..28 DRDINT0..12 DMA RAM->DSPP ch 0..12       yes    edge
//! 29     DEXINT     DMA <-> XBUS completion       yes    edge
//! 30     SWINT      Software interrupt            no     edge (W1S only)
//! 31     SCNDPINT   INT1 enabled-pending summary  no     level (Red/Green)
//! ```
//!
//! 3. **Complete `INT1` bit map (`0x0060..=0x006C`) and `BADBITS` (`0x0058`).**
//!    All `INT0`, `INT1`, enable, mode, and `BADBITS` latches clear on hard
//!    reset `(R)` (official \[2] p. 24–25):
//!
//! ```text
//! INT1 bit  Name        Source                          Trigger
//! 0         PLYINT      Player bus (control port) DMA   edge
//! 1         DIPIR       Expansion bus media change      edge
//! 2         PDINT       SlowBus / Woody (UNCINT-)       level
//! 3         DRDNINT     DMA RAM->DSPP N-mem (CRC 15)    edge
//! 4         DUNCW       DMA RAM->Uncle (CRC 13)         edge
//! 5         DUNCR       DMA Uncle->RAM (CRC 29)         edge
//! 6         DEXTW       DMA RAM->External (CRC 14)      edge
//! 7         DEXTR       DMA External->RAM (CRC 30)      edge
//! 8         BADBITS     PRIV or DMANFW active (Red+)    level
//! 9         DSPPUNDER   Any EI/AudIn FIFO underflow     level (Red+)
//! 10        DSPPOVER    Any EO FIFO overflow            level (Red+)
//! ```
//!
//!    `BADBITS` (`0x0058`) reports: bits `12:0` underflow on `DMA->DSPP[0:12]`,
//!    bits `14:13` underflow on `AudIn->DSPP[13:14]` (unimplemented), bits
//!    `19:16` overflow on `DSPP->DMA[0:3]` (each cleared by `FIFOINIT` of that
//!    channel); bit `20` `PRIV` (MADAM DMA/REGIS/SVF privilege violation via
//!    `CLIOCODE` info 4), bit `21` `DMANFW` (DMA channel underflow / busy
//!    request rejection via `CLIOCODE` info 6), bits `26:22` first offending
//!    CLIO DMA channel number, bit `27` direction (`1 = CLIO->DMA`). Only the
//!    first `DMANFW` channel is latched until cleared; subsequent `DMANFW`
//!    events still shut down their channels without overwriting bits `27:22`.
//!    On `Red`, bits `27:20` clear when the `BADBITS` interrupt is cleared; on
//!    `Green`, any write to `0x0058` clears bits `27:20` (official \[1] §3.18.3
//!    p. 96, \[2] p. 25).
//! 4. **Set/clear pairs, `SCNDPINT`, and priority.** Writing `1` bits to
//!    `0x0040`/`0x0060` sets pending bits (allowing software triggering); writing
//!    `1` bits to `0x0044`/`0x0064` clears pending bits. Reading either address
//!    of a pair returns the same pending or enable word (consensus \[4]\[5],
//!    official \[2] p. 24). On `Red`/`Green` silicon, `INT0` bit 31
//!    (`SCNDPINT`) has no storage or enable flip-flop: it reads as
//!    `(INT1_pending & INT1_enable) != 0` in `INT0` pending, always reads as
//!    `1` in `INT0` enable (`0x0048`/`0x004C`), and ignores writes; on `Blue`
//!    silicon bit 31 was a latched bit requiring software clear after clearing
//!    `INT1` (official \[1] §3.11.1 p. 71, \[2] p. 24–25, consensus \[4]\[5]).
//!    The ARM60 `nFIQ` output is asserted whenever
//!    `((INT0_pending & INT0_enable) & 0x7FFF_FFFF) != 0 || (INT1_pending & INT1_enable) != 0`.
//!    CLIO enforces no hardware interrupt priority among bits; Portfolio's FIQ
//!    dispatcher scans from higher bit indices downward (official \[1] §3.11.1
//!    p. 71).
//! 5. **DMA interrupt mode (`SetMode` `0x0050` / `ClrMode` `0x0054`).** Applies
//!    to the 14 channels in `INT0` bits `16..=29` (`DRDINT0..12` and `DEXINT`).
//!    When `mode = 1`, the interrupt fires immediately upon MADAM's `CLIOCODE`
//!    end-of-length (`EOL`) notification (whether looping or terminating). When
//!    `mode = 0`, the interrupt fires only after MADAM signals end-of-data
//!    (`EOD`, i.e., `EOL` with `NextAddr == 0`) **and** the channel's FIFO has
//!    been completely drained by its consumer. For XBUS DMA (`bit 29`) into
//!    RAM (`DMAWR = 0`), hardware forces `mode = 1` semantics regardless of the
//!    mode bit; `DDRINT0..3` (DSPP-to-RAM) always behave as `mode = 1`
//!    (official \[1] §3.18.1 & §3.18.3 p. 94–96, \[2] p. 24). *Divergence:*
//!    Opera libretro leaves `0x0050`/`0x0054` disabled (`#if 0` in
//!    `opera_clio.c:558-568`) and fires `DRDINT` on buffer exhaustion; MAME
//!    checks `BIT(m_mode, 16 + channel)` in `3do_clio.cpp:69-70` (firing only
//!    when mode bit is set, omitting the `mode=0` EOD+empty path). Implement
//!    the official dual-mode contract.
//!
//! ## 2. System timers and `SLACK` prescaler
//!
//! 6. **16-timer stack and scan period.** CLIO implements 16 16-bit
//!    down-counters (`Timer0..Timer15`) paired with 16-bit reload registers
//!    (`TimerBack0..TimerBack15`) at `0x0100..=0x017C`. Upper 16 bits read as
//!    zero and must be written zero. Hardware visits the 16 timers sequentially
//!    at **4 `X25M` ticks per slot** (3 ticks read-decrement-write + 1 spare
//!    tick for CPU access = 64 `X25M` ticks = 2.56 µs per full scan at 25 MHz)
//!    (official \[1] §3.12 p. 72, consensus \[4]\[5]).
//! 7. **`SLACK` real-time prescaler (`0x0220`).** After scanning all 16 slots
//!    (64 ticks of `X25M`), CLIO loads `SLACK` into an internal non-readable
//!    down-counter and waits until it reaches zero before starting the next
//!    64-tick scan, giving a full timer period of **`64 + SLACK` ticks of
//!    `X25M`** (at 25 MHz, Portfolio programs `SLACK = 336` (`0x150`) to obtain
//!    `400` ticks = **16.000 µs** per tick, and cascades timers 14 and 15 to
//!    derive the 1 ms system tick) (official \[1] §3.12 p. 72–73, \[2] p. 28,
//!    consensus \[4]\[5]). *Divergence:* `opera_hw_addresses_1993` p. 28 and
//!    Opera (`opera_clio.c:790`) mask `SLACK` to 10 bits (`0x3FF`), whereas
//!    MAME (`3do_clio.cpp:544`) masks to 11 bits (`0x7FF`); Opera steps one
//!    timer slot every 4 `X25M` ticks and inserts `SLACK` after slot 15
//!    (`opera_clock.c:29-31,329-348`), whereas MAME batches all 16 timers once
//!    every `64 + SLACK` ticks (`3do_clio.cpp:912`). Prefer Opera's per-slot
//!    schedule (matching the official 4-tick-per-slot hardware scan) and 10-bit
//!    `SLACK` mask; track mask width and reset default in `U-1045`.
//! 8. **Per-timer control nibbles and countdown semantics.** Control words
//!    `0x0200`/`0x0204` (`SetTm0`/`ClrTm0`, timers 0..7) and `0x0208`/`0x020C`
//!    (`SetTm1`/`ClrTm1`, timers 8..15) pack four bits per timer (timer `k` at
//!    bit shift `(k & 7) * 4`), all cleared to zero on hard reset `(R)`:
//!    - bit 0: `DECREMENT` — enable counting.
//!    - bit 1: `RELOAD` — on underflow (`0 -> underflow`), reload `TimerN`
//!      from `TimerBackN`; if clear, set `TimerN = 0xFFFF` (`-1`) and clear
//!      hardware bit 0 (`DECREMENT`).
//!    - bit 2: `CASCADE` — decrement only when the immediately preceding timer
//!      (`N - 1`) underflowed on the same scan pass (chaining is arbitrarily
//!      cascadable: `0 -> 1 -> ... -> 15`).
//!    - bit 3: `FLABLODE` — hardware function undocumented (`U-1045`).
//!
//!    A loaded value `N` produces **`N + 1` ticks** before underflow (`3, 2, 1,
//!    0, reload`; `0` counts 1 tick and underflows immediately). Only **odd-
//!    numbered timers** (`1, 3, 5, 7, 9, 11, 13, 15`) assert an interrupt edge
//!    on underflow (`INT0` bit `10 - (timer >> 1)`, mapping Timer 1 to bit 10
//!    and Timer 15 to bit 3) (official \[1] §3.12 p. 72–73, \[2] p. 24, 27,
//!    consensus \[4]\[5]). *Divergence:* Opera clears the carry flag at timer 0
//!    and whenever a timer is disabled (`opera_clio.c:1032-1064`), whereas MAME
//!    seeds `carry_val = 1` before timer 0 and leaves carry unchanged across
//!    disabled timers (`3do_clio.cpp:876-907`). Adopt Opera's clear-on-0 and
//!    clear-on-disabled carry semantics as the baseline (`U-1045`).
//! 9. **Independence from video counters (`VCNT`/`HCNT`).** The 16 system
//!    timers run strictly from `X25M` (50 MHz / 2) and are completely decoupled
//!    from the video `V25M` crystal domain (`HCNT`/`VCNT`/`VINT0`/`VINT1`);
//!    a `GenLock` vertical wait or video sync stretch does not pause or correct
//!    system timers (official \[1] §2.5 p. 29).
//!
//! ## 3. Video sync counters (`HCNT`/`VCNT`/`VINT0`/`VINT1`) and MADAM ownership
//!
//! 10. **Video responsibility split (CLIO vs MADAM; coordinate with `#439`).**
//!     - **MADAM owns**: DRAM/VRAM/SPORT bus arbitration, the VDL/CLUT/video
//!       DMA address stacks (`0x0330_0580..=0x0330_059C`), the CEL rendering
//!       engine, and its own 11-bit H-counter re-synced to `1` on every `PCSC`
//!       serial burst from CLIO (official \[1] §2.5 p. 29, §5.0 p. 108).
//!     - **CLIO owns**: the `V25M` oscillator input, `HDELAY` (`0x0080`,
//!       delay = value + 1), `HCNT` (`0x0030`, 11-bit), `VCNT` (`0x0034`, bit
//!       11 = `F0` field parity `0=even/left, 1=odd`, bits `10:0` = vertical
//!       count), `VINT0`/`VINT1` comparators (`0x0008`/`0x000C`), `PCSC`
//!       horizontal-start signalling to MADAM, the VDLP display pixel pipeline
//!       (receiving 32-bit VRAM serial-port pixels and MADAM CLUT-DMA command
//!       words, applying the triple 32-entry RGB CLUT, background register 32,
//!       fixed bypass CLUT, PRNG dither, and horizontal/vertical positional
//!       interpolation), and the 12-bit `V25M` `TMUXSEL`/`AMYCTL` digital
//!       video output bus to AMY / Brooktree / VP536 (official \[1] §3.15
//!       p. 77–89, \[3] §3-1-3 p. 3-2).
//! 11. **`VINT0`/`VINT1`, counter wrap windows, Portfolio VBL/VDL alignment,
//!     and VRAM serial-clock window (`U-1039`, `U-1046`).** `VINT0` (`0x0008`)
//!     and `VINT1` (`0x000C`) fire an interrupt edge when `VCNT[10:0]` matches
//!     the programmed 11-bit scanline at `HCNT` positions `4..=6`; programming
//!     a line already passed in the current field suppresses the interrupt
//!     until the next field (official \[1] §3.11.1 p. 71). On sync receipt
//!     from AMY, `HCNT` restarts at `0` (window `1400..=1800`, self-restart at
//!     `1800`) and `VCNT` restarts at `4` (counts `0..=3` do not exist; window
//!     `260..=2047`, self-restart at `2047`, toggling `F0` at bit 11)
//!     (official \[1] §2.5 p. 29). Official forced CLUT transfer fires near
//!     the end of line `5` (fields 1/3) or line `4` (fields 2/4), taking
//!     effect on line `6`, with VIRS on line `19` and 240 active NTSC lines
//!     on `22..=261` (official \[1] §3.15.6 p. 84).
//!
//!     **Portfolio `VInt1` / `VCNT` / VDL alignment (official vendor source
//!     \[8]):** Portfolio's kernel routes all VBL FIRQ handlers (`graphicsFirq`
//!     pri 250, `ControlPortSetup` pri 200, `SPORTFirqC` pri 0, `kernelVBL`
//!     pri 0) through `INT_V1` with `DEFAULT_HLINT_LINE = 5` (`VInt1 = 5`,
//!     writing `~0` to disable; `VInt0` unused on stock retail titles; \[8]
//!     `kernel/firq.c:71,262,275,374,1000,1303–1352`). Both `graphicsFirq`
//!     (\[8] `graphics/firq.c:129–156`) and `ControlPortSetup` (\[8]
//!     `ControlPort.c:204–210` full `VCNT` read, `296` bit 11 `F0` test)
//!     actively sample `VCNT` bit 11 (`F0`) to synchronize even/odd VDL and
//!     controller flip parity. Portfolio's VBL manager (\[8]
//!     `vblmgr.c:124–131` default tags with `VBL_TAG_FORCELINE = 6`, `392–401`
//!     `sportlines = [7, 17)` / PAL-wide `+3` slew math, `703–705` `forced`
//!     line count; `vdl.c:57–61` `VDL_DMA_BLANK`/`VDL_DMA_LAST`, `183–214`
//!     `gf_VDLPreDisplay`/`gf_VDLPostDisplay`) builds a VBL VDL chain starting
//!     at `VBL_TAG_FORCELINE = 6`: `forced` covers 13 lines (`6..=18`) with
//!     `VDL_ENVIDDMA = 0` (no VRAM bitmap serial scanout), `dispvirs` enables
//!     `VDL_ENVIDDMA = 1` for 1 line on line `19`, `killvirs` and
//!     `gf_VDLPreDisplay` clear `VDL_ENVIDDMA = 0` on lines `20..=21`, active
//!     display enables `VDL_ENVIDDMA = 1` for 240 lines (`22..=261`), and
//!     `gf_VDLPostDisplay` (`persist_len = 0`, `VDL_ENVIDDMA = 0`) terminates
//!     scanout until next field's forced transfer. Portfolio therefore bounds
//!     `Function 0` (`SPORT` copy/clone) to `sportlines = [7, 17)` NTSC
//!     (`[10, 20)` PAL-wide with `+3` slew when `VDL_PALSEL` is set; fallback
//!     `[10, 13)` before graphics folio opens; \[8] `sportdev.c:52–53,114–138`),
//!     whereas `FLASHWRITE_CMD` (`Function 1` `SetColor` + `Function 2`
//!     `FlashFill`) runs immediately at any `VCNT`/`HCNT` including active
//!     display (`sportdev.c:288–312`).
//!
//!     **VRAM serial-clock (`SC`) boolean contract for `Function 0` `SPSC`
//!     (`U-1039`):** At a `Function 0` (`Transfer` R/W) CPU strobe
//!     (`effect_tick`), VRAM serial clocks are active — causing MADAM to latch
//!     `ABORT::SPORT_SERIAL` and assert ARM60 Data Abort — **iff** any of the
//!     following three SC sources is active
//!     (`bitmap_sc || clut_sc || slipstream_sc`; official \[1] §§2.4.1,
//!     3.1.1.1, 3.15.9, 6.2 pp. 27, 33, 89, 115):
//!     - **Bitmap SC (`bitmap_sc`):** `MCTL[14]` (`VSCTXEN`)
//!       `&& vdlp_line_active && VDL_ENVIDDMA` (VDL control bit 21,
//!       `bitmap_enabled`) `&& !line_blank && hcnt in [vdlp_h_start, vdlp_h_start + active_dots)`,
//!       where `active_dots = vdlp.line_dots()` (640 NTSC/320-doubled or S640,
//!       768 PAL 384-doubled) and `vdlp_h_start = (base_h_start + HDELAY).min(line_dots - active_dots)`
//!       (`base_h_start = 120` NTSC / `144` PAL, `line_dots = 780` NTSC / `944`
//!       PAL). Here `vdlp_line_active` means the current scanline lies in the
//!       VDL-driven region (`5..261` NTSC / `8..312` PAL) with a loaded VDL
//!       entry and is not force-blanked, and `line_blank` is the VDLP
//!       per-line blank latch. Zero-persistence terminator entries (`persist_len = 0`,
//!       `VDL_ENVIDDMA = 0`) and `VBlank` `forced` entries (`VDL_ENVIDDMA = 0`)
//!       clear `VDL_ENVIDDMA` and keep `bitmap_sc = false`.
//!     - **CLUT SC (`clut_sc`):** `MCTL[13]` (`CLUTXEN`) during an active
//!       `HBlank` CLUT/VDL transfer beat/window, **independent of `VSCTXEN`**.
//!       Under `TopEmu`'s atomic line-start (`hcnt == 0`) VDL/CLUT capture
//!       model (Step 2 before tied CPU cycles), no sub-line `HBlank` CLUT
//!       transfer beat overlaps a CPU `effect_tick`, so `clut_sc` evaluates
//!       `false` in Stage 2 (guaranteeing `Function 0` inside `VBlank`
//!       `sportlines = [7, 17)` when `VDL_ENVIDDMA = 0` never spuriously
//!       faults; exact `HBlank` CLUT-beat collision timing remains `U-1039`).
//!     - **`SlipStream` SC (`slipstream_sc`):** `MCTL[17]` (`SLIPXEN`) `&&` VDL
//!       bit 22 during an active `SlipStream` capture (independent of `VSCTXEN`;
//!       evaluates `false` while `SlipStream` capture is unmodeled).
//!
//!     *Divergence:* Opera updates `VCNT` across `0..262` (NTSC) or `0..311`
//!     (PAL), triggers both `VINT0` and `VINT1` on every field
//!     (`opera_3do.c:193–203`), starts forced VDL at line `5` (`8` when
//!     `VDL_PALSEL` is set; `opera_vdlp.c:29–30,868–895`), and displays
//!     visible lines `21..261` NTSC (`opera_region.c:8–18`), shifting the
//!     effective VDL chain 1 line earlier than official silicon (`forced` on
//!     `5..=17`, `dispvirs` on `18`, active screen on `21..=260`) while still
//!     keeping Portfolio's `[7, 17)` NTSC and `[10, 20)` PAL-wide `Function 0`
//!     SPORT windows inside the `VDL_ENVIDDMA = 0` `forced` span. MAME
//!     triggers only `VINT1` on every field (`3do_clio.cpp:837–840`) and
//!     starts VDLP at scanline `16` (`22 - 6`); 3DOessence claims `VINT0` is
//!     even-field only and `VINT1` is odd-field only. Follow Opera's
//!     both-fields `VINT` firing and `5..261` / `8..312` VDL range for
//!     compatibility and track exact hardware phase and field gating in
//!     `U-1046`.
//!
//! ## 4. XBUS host interface and DIPIR protection (cross-reference `#445`)
//!
//! 12. **Bus transactions and 16-word mirror apertures.** CLIO drives an 8-bit
//!     shared data/address bus (`ADB[7:0]`), three transaction-select lines
//!     (`SEL-`, `CMD-`, `WR-`), strobe (`STB-`), ready/media-access (`RDY-`),
//!     open-collector interrupt (`INT-`), daisy-chain auto-config (`IDIN`/
//!     `IDOUT`), and `RESET-`. The four XBUS register ranges (`0x0500..=0x05FF`)
//!     each repeat across 16 consecutive word offsets so ARM `LDM`/`STM` bursts
//!     can stream bytes efficiently; writes use bits `7:0` and reads zero-extend
//!     bits `31:8` (official \[1] §3.22 p. 103, \[2] p. 31–32):
//!
//! ```text
//! Offset range   R/W  SEL- CMD- WR-  Bus transaction  Effect
//! 0x0500..053F   W    0    1    0    WR_SEL           Latch dev# (bit 7=ext timing,
//!                                                     bits 3:0=ID), immediately grant
//!                                                     ARMCTL=1 and clear ARMCTLRQ
//! 0x0500..053F   R    -    -    -    (none)           Read latched dev# (no cycle)
//! 0x0540..057F   W    0    0    0    WR_POL           Write device poll register
//! 0x0540..057F   R    0    0    1    RD_POL           Read device poll register
//! 0x0580..05BF   W    1    0    0    WR_COM           Push command byte to device
//! 0x0580..05BF   R    1    0    1    RD_STAT          Pop status byte from device
//! 0x05C0..05FF   W    1    1    0    WR_DATA          Push data byte to device
//! 0x05C0..05FF   R    1    1    1    RD_DATA          Pop data byte from device
//! ```
//!
//! 13. **Polling, `EXINT`, `ExpCtl` ownership state machine, and XBUS DMA
//!     handshake (`U-1078`).** Each XBUS device exposes an 8-bit poll register:
//!     bits `2:0` enable interrupts for status-valid (`b0`), read-data-valid
//!     (`b1`), and write-data-valid (`b2`); bit `3` asserts local device reset;
//!     bits `6:4` report latched status-valid (`b4`), read-chunk-valid (`b5`),
//!     and write-chunk-valid (`b6`), updated on the trailing edge of any write
//!     transaction strobe; bit `7` reports Media Access (`MDAFF`, cleared by
//!     writing `1` to bit `7`). When any enabled poll status bit is active, the
//!     device pulls `INT-` low, raising level-sensitive `EXINT` (`INT0` bit 2)
//!     (official \[1] §3.22.4 p. 106–107; official vendor source \[8]
//!     `clio.h:80-96`; Opera \[4] pairs poll bit 6 `0x40` with enable bit 2
//!     `0x04` in its FIQ predicate at `opera_xbus.c:90-95`, while its read-only
//!     CD-ROM device never asserts bit 6).
//!
//!     For bulk transfers toward `top-machine-tdo::drive` (`#445`), software
//!     programs MADAM's XBUS DMA channel (`0x0330_0540` address, `0x0330_0544`
//!     length-4, CRC 20), writes `XFRCNT` (`0x040C`), configures `ExpCtl`
//!     (`0x0400`/`0x0404`), and enables bit `20` in `DMAREQEN` (`0x0304`)
//!     (official \[1] §3.18.1, \[2] p. 30–31; official vendor source \[8]
//!     `xbusdevice.c:559-572,610-622`). Crucially, Portfolio's XBUS driver
//!     releases `ARMCTL` when idle (`xbusdevice.c:342-349,1457`), later
//!     re-acquires the bus via `WR_SEL` followed by spinning on
//!     `SetExpCtl & ARMCTL` (`xbusdevice.c:201-213,280-282`), and even
//!     preempts an active XBUS DMA from `cExpInt` via `WR_SEL` (`0x8F`) +
//!     `WaitXBus()` (`xbusdevice.c:887-899`) before handing the bus back with
//!     `ClrExpCtl = ARMCTL` (`xbusdevice.c:330-339,1015`).
//!
//!     **Settled Stage 2 `SetExpCtl` (`0x0400`) / `ClrExpCtl` (`0x0404`) /
//!     `WR_SEL` (`0x0500..=0x053F`) ownership contract (`U-1078`):**
//!     Reading either `0x0400` or `0x0404` returns the same 16-bit live
//!     `ExpCtl` word (bits `31:16` zero):
//!     - **Bit 15 (`EXPRST`, R/W level-latched):** Set to `1` by `SetExpCtl`
//!       bit 15; cleared to `0` by `ClrExpCtl` bit 15 (official \[2] p. 30:
//!       "Bus is reset when this bit is high. Set on, Clr off"; official vendor
//!       source \[8] `xbusdevice.c:1752-1755`, `cdipir.c:727`; single-source
//!       MAME \[5] `3do_clio.cpp:571-574` latches bit 15 via `0xCA80`). By
//!       official design (\[1] §3.22.1 p. 103, \[2] p. 30), on `0 -> 1` CLIO
//!       asserts XBUS `RESET-`, disarms XBUS DMA (clearing `DMAON`, `DMAACT`,
//!       `ARMCTLRQ`, and `DMAREQEN` bit 20), and resets attached XBUS device
//!       transport state (preserving physical tray/media); while `EXPRST == 1`,
//!       XBUS DMA cannot run, attached devices remain held in reset, and bit 14
//!       (`DMARST`) reads `1`; on `1 -> 0` (via `ClrExpCtl` bit 15), CLIO
//!       releases `RESET-` and attached devices latch `MDAFF` (`POLL` bit 7 =
//!       `1`). (Neither MAME `571-574` nor Portfolio `1752-1755` specifies
//!       those internal `DMAREQEN[20]`/`ARMCTLRQ` side effects.) Cleared to `0`
//!       on `PON`, `ROD`, and `SOFTRES | CLRDIP`.
//!     - **Bit 14 (`DMARST`, W1 pulse on `SetExpCtl`; reads `EXPRST`):**
//!       Writing `1` to `SetExpCtl` bit 14 pulses XBUS DMA reset/flush
//!       (official \[2] p. 30: "Setting this bit pulses DMARST. DMARST also
//!       high if `BusReset`"). It disarms any in-flight XBUS DMA transfer and
//!       clears `DMAACT` (and any active DMA beat continuation) while
//!       **preserving `DMAWR` (bit 9)** and honoring other writable bits in
//!       the same `SetExpCtl` write (such as `DMARST | DMAWR` in \[8]
//!       `xbusdevice.c:613` and `DMARST | ARMCTL` in \[8] `xbusdevice.c:433`).
//!       Bit 14 does not latch after the pulse; it reads `1` iff `EXPRST == 1`.
//!       `ClrExpCtl` ignores bit 14. (*Divergence:* MAME \[5]
//!       `3do_clio.cpp:571-574` latches bit 14 through its `0xCA80` set/clear
//!       mask instead of pulsing it.)
//!     - **Bit 11 (`DMAON`, R/W):** Set by `SetExpCtl` bit 11; cleared by
//!       `ClrExpCtl` bit 11 (and cleared on `EXPRST`, `PON`, `ROD`, and
//!       `SOFTRES | CLRDIP`). Normal DMA completion (`EOD`) clears `DMAREQEN`
//!       bit 20, leaving `DMAON` to be cleared explicitly by software's
//!       `ClrExpCtl(DMAON)` (official vendor source \[8] `xbusdevice.c:1033`).
//!       (*Divergence:* Opera \[4] `opera_clio.c:636-643` ignores `SetExpCtl`
//!       writes with bit 11 set and stores other writes raw; MAME \[5]
//!       `3do_clio.cpp:225-240,571-574` masks bit 11 via `0xCA80` and omits
//!       auto-clearing `DMAON` on completion.)
//!     - **Bit 10 (`DMAACT`, R):** Read-only; writes to `SetExpCtl`/`ClrExpCtl`
//!       ignore bit 10. Per official *Opera Hardware Addresses* (\[2] p. 30),
//!       `DMAACT` reads `1` whenever `DMAON == 1` **or** a DMA cycle is
//!       running, clears to `0` once `DMAON == 0` and no DMA cycle is active,
//!       and is held `0` during `EXPRST` / reset. (*Divergence:* Opera \[4]
//!       does not model bit 10; MAME \[5] `3do_clio.cpp:225-229,245` clears
//!       bit 10 on `dexp_w` and sets bit 10 whenever ARM releases the bus via
//!       `arm_ctl_w(0)`.)
//!     - **Bit 9 (`DMAWR`, R/W):** `1` = RAM->XBUS, `0` = XBUS->RAM. Set by
//!       `SetExpCtl` bit 9, cleared by `ClrExpCtl` bit 9, preserved across
//!       `DMARST`.
//!     - **Bit 7 (`ARMCTL`, R / clear via `ClrExpCtl` / grant on `WR_SEL`,
//!       `EOD`, or `SetExpCtl` bit 7):** Initialized to `1` on `PON`, `ROD`,
//!       and `SOFTRES | CLRDIP` (consensus \[4] `opera_clio.c:961`, \[5]
//!       `3do_clio.cpp:94`).
//!       - Writing `WR_SEL` (`0x0500..=0x053F`) latches `dev_sel = val & 0xFF`,
//!         raises `ARMCTLRQ` (bit 6), and arbitrates the bus to ARM at the
//!         next XBUS beat boundary. Under `TopEmu`'s atomic 32-bit beat model,
//!         no sub-beat transfer is in flight at a CPU write, so **`WR_SEL`
//!         grants `ARMCTL = 1` and clears `ARMCTLRQ = 0` immediately**,
//!         whether DMA is idle (`DMAACT == 0`) or armed/running (`DMAACT == 1`).
//!       - Writing `SetExpCtl` bit 7 sets `ARMCTL = 1` and clears `ARMCTLRQ = 0`
//!         (matching \[8] `xbusdevice.c:433` and MAME `0xCA80` mask \[5]
//!         `3do_clio.cpp:574`; *Opera Hardware Addresses* \[2] p. 30 lists
//!         `R/Clr` only).
//!       - Writing `ClrExpCtl` bit 7 clears `ARMCTL = 0` without asserting
//!         `ARMCTLRQ` or re-granting `ARMCTL`, releasing the bus back to DMA
//!         (\[8] `xbusdevice.c:330-349,565,615`).
//!       - While `ARMCTL == 1`, any armed XBUS DMA is **paused cleanly at the
//!         beat boundary** without disarming, clearing `DMAON`/`DMAREQEN[20]`,
//!         or losing MADAM descriptor/`XFRCNT` progress; clearing `ARMCTL` via
//!         `ClrExpCtl` resumes the paused transfer. Arming `DMAON` or
//!         `DMAREQEN[20]` while `ARMCTL == 1` does **not** forcibly clear
//!         `ARMCTL`; XBUS DMA beats execute only when
//!         `ARMCTL == 0 && EXPRST == 0 && DMAON == 1 && DMAREQEN[20] == 1 && dipir_allows_dma`
//!         (see note 15 for `dipir_allows_dma`).
//!       - On DMA completion (`EOD`), CLIO restores `ARMCTL = 1`, clears
//!         `ARMCTLRQ = 0` and `DMAREQEN` bit 20, and raises `DEXINT` (`INT0`
//!         bit 29) (Opera \[4] clears `DMAREQEN` bit 20 synchronously at
//!         handler start before its copy loops at `opera_clio.c:402` and
//!         restores `ARMCTL` / raises `DEXINT` at `opera_clio.c:423,443,447`;
//!         MAME \[5] restores `ARMCTL`, clears `DMAREQEN` bit 20, and raises
//!         `DEXINT` at `3do_madam.cpp:576-578` / `3do_clio.cpp:225-240`).
//!     - **Bit 6 (`ARMCTLRQ`, R):** Read-only; writes to `SetExpCtl`/`ClrExpCtl`
//!       are ignored. Asserted transiently on `WR_SEL` until `ARMCTL` is
//!       granted (`1`), so it reads `0` immediately after `WR_SEL` under the
//!       atomic beat model (sub-beat grant latency remains `U-1049`).
//!
//!     *Divergence:* Opera ignores `DMAWR` (both branches of `clio_handle_dma`
//!     at `opera_clio.c:405-444` copy XBUS->DRAM), executes the entire DMA
//!     synchronously, and stores raw `SetExpCtl` writes without bit-wise
//!     set/clear semantics (`opera_clio.c:636-643`); MAME masks both
//!     `SetExpCtl` and `ClrExpCtl` by `0xCA80` (latching `DMARST` instead of
//!     pulsing it), delegates XBUS DMA stepping to MADAM via
//!     `exp_dma_enable_cb` (`3do_clio.cpp:564-579`), and omits `ARMCTLRQ` and
//!     beat-boundary `WR_SEL` preemption. `TopEmu` follows the bidirectional
//!     `DMAWR` contract, the beat-boundary `ARMCTL` ownership state machine
//!     above, and MADAM-arbitrated bursts (`U-1049`, `U-1078`).
//! 14. **Device absence timeout and Device 15 (`0x8F`).** Selecting an
//!     unpopulated unit (`0..=14`) via `WR_SEL` (`0x0500..=0x053F`) **never**
//!     aborts; only issuing `POLL`/`CMDSTAT`/`DATA` (`0x0540..=0x05FF`) to an
//!     unpopulated unit fails to receive `RDY-`, causing a `CREADY` timeout
//!     and MADAM `CLIOT` data abort to ARM60 (official \[1] §2.4 p. 25, §5.0
//!     p. 109; consensus \[4] `opera_xbus.c:125-134,342-346`, \[5]
//!     `3do_clio.cpp:206-220,610-685`).
//!     Device 15 (`0x8F`, always external bit 7 set) represents the motherboard
//!     expansion buffer controller: it monitors daisy-chain `IDIN`/`IDOUT`
//!     overflow (>15 devices, poll bit 7) and post-configuration hot-plugged
//!     devices (poll bit 4, reset via bit 3, IRQ enable via bit 0) (official
//!     \[1] §3.22.5 p. 107; official vendor source \[8] `clio.h:94-96`).
//!     *Divergence:* Opera ignores bit 7 for device presence and emulates a
//!     minimal built-in `0x83` Read-ID responder on `xb_sel_l == 0x0F`
//!     (`opera_xbus.c:74-79,127-128,156-165`), whereas MAME responds only to
//!     exact `0x00` and `0x8F` and treats `0x8F` purely as the motherboard
//!     "new device" poll port (`3do_clio.cpp:206-209,638-640,658`). `TopEmu`
//!     matches unit 0 (drive) and unit 15 (motherboard controller poll port)
//!     by low nibble without a synthetic `0x83` reply on unit 15, compatible
//!     with Portfolio's `0x8F` / `0x00..0x0E` / `0x81..0x8E` probe order.
//!     Cross-reference `#445` for full drive and Device 15 protocol details.
//! 15. **DIPIR (Disk Inserted, Provide Interrupt Response) latches.** During
//!     `WR_COM` or `WR_POL` (before `WR_POL` clears `MDAFF`), a device with
//!     pending media change drives `RDY-`. CLIO records up to two distinct
//!     offending 8-bit device addresses in `DIPIR1` (`0x0410`) and `DIPIR2`
//!     (`0x0414`) (bit 15 = active `DPR`, bit 14 = occurred before soft reset
//!     `OLDDPR`, bits 7:0 = device address; `Red` packed both into `0x0410`)
//!     and raises `INT1` bit 1 (`DIPIR`) on the first capture. While active,
//!     CLIO enforces hardware access gating:
//!     - **1 active latch (`DIPIR1` or `DIPIR2`)**: `SEL` and `POLL` remain
//!       permitted for all devices; `CMDSTAT`, `DATA`, and XBUS DMA to the
//!       latched device are blocked.
//!     - **Both latches active**: `SEL` is permitted for all devices; `POLL` is
//!       permitted only for the two latched devices; all other transactions and
//!       XBUS DMA are blocked.
//!     - Blocked CPU transactions trigger a `CREADY`/`CLIOT` abort; blocked
//!       XBUS DMA remains enabled and stalls without progressing.
//!     - **Settled Stage 2 `SOFTRES | CLRDIP` (`0x30` -> `CSTATBITS`) reset
//!       contract (`U-1078`):** Clearing DIPIR requires clearing the device's
//!       `MDAFF` via `WR_POL` (bit 7 = `1`) and writing `SOFTRES | CLRDIP`
//!       (`0x30`) to `CSTATBITS` (`0x0028`). For each of `DIPIR1` and
//!       `DIPIR2`: if `DPR` (bit 15) is `1`, the latch transitions to
//!       `0x4000 | (latch & 0x00FF)` (`OLDDPR = 1`, `DPR = 0`, device number
//!       retained); if `DPR` (bit 15) is `0`, the latch **clears to `0x0000`**
//!       (erasing any stale `OLDDPR` from an earlier DIPIR cycle so subsequent
//!       firmware checks such as `dipir1 == 0 && dipir2 == 0` in \[8]
//!       `cdipir.c:1910` observe the fresh reset state; consensus \[4]
//!       `opera_clio.c:971-1003`, \[5] `3do_clio.cpp:315-316`). Per official
//!       *Opera Hardware Specification* §3.22.1 ("will clear the expansion bus
//!       interface", \[1] pp. 103–104, §6.1 p. 111, \[2] pp. 23, 31),
//!       `SOFTRES | CLRDIP` also sets `DIPIRES` (bit 6), clears `INT1` bit 1
//!       (`DIPIR`), resets CLIO's XBUS host registers (`exp_ctl = ARMCTL`,
//!       `dev_sel = 0`, `xfrcnt = 0`, `type0_4 = 0`, and clears `DMAREQEN` bit
//!       20; external XBUS devices themselves are **not** reset), and resets
//!       ARM60/MADAM into ROM overlay. (*Divergence:* Opera \[4] shifts only
//!       the DIPIR latches in `opera_clio.c:971-1003` and resets its XBUS
//!       controller object in `opera_3do.c:164-172` / `opera_xbus.c:378-382`
//!       without explicitly rewriting CLIO's `ExpCtl`/`XFRCNT`/`TYPE0_4` or
//!       `DMAREQEN` words; MAME \[5] shifts the DIPIR latches, clears the DIPIR
//!       IRQ, and pulses `softreset_cb` in `3do_clio.cpp:312-328`, while
//!       `3do.cpp:415-422` resets only ARM, overlay, and ROM1.)
//!
//! ## 5. DSPP host interface, audio clocking, reset, watchdog and GPIO
//!
//! 16. **DSPP host windows and control registers.** CLIO exposes the embedded
//!     DSPP core at `0x17D0..=0x3FFF` (full DSPP internal semantics live in
//!     `crates/top-dspp/src/lib.rs`). Key host-side rules:
//!     - `SEMAPHORE` (`0x17D0`) and `SEMAACK` (`0x17D4`): reading `0x17D0`
//!       returns status in bits `19:16` (`b19` = ARM wrote last, `b18` = DSPP
//!       wrote last, `b17` = ARM `ACKed`, `b16` = DSPP `ACKed`) and the 16-bit
//!       mailbox word in bits `15:0`. Writing `0x17D0` loads bits `15:0`, sets
//!       bit 19, and clears bits `18:16`. Writing `0x17D4` sets bit 17
//!       (official \[2] p. 33, \[6] p. 17; MAME `dspp.cpp:1993-2025`; Opera
//!       omits `0x17D4`).
//!     - `DSPPRST0` (`0x17E4`, 1-tick reset) resets DSPP sequential logic while
//!       retaining the current `DSPPRLD` reload value; `DSPPRST1` (`0x17E8`,
//!       2-tick reset) resets DSPP and reloads default `DSPPRLD = 565` (568-tick
//!       cycle). Both clear `DSPPGW` bit 0 so the CPU must re-enable execution
//!       (official \[2] p. 33, \[6] p. 19–21).
//!     - `FIFOINIT` (`0x0300`) resets the selected audio FIFOs (bits `12:0` EI,
//!       bits `19:16` EO), clears their `BADBITS` underflow/overflow flags, and
//!       clears their matching `DMAREQEN` bits (official \[2] p. 25, 29).
//!     - `AUDOUT` (`0x0024`) configures the serial I2S output clock dividers.
//!       The bit clock divides the audio input clock by `(BITCLKR + 1) * 2`,
//!       and each half-word (L or R) spans `(WRDREL + 1) * 2` bit clocks
//!       (`AUDWS` full stereo period = `2 * (WRDREL + 1) * 2` bit clocks)
//!       (official \[1] §3.13.1 p. 73–74, \[2] p. 22). The `AUDWS`
//!       right-to-left transition drives DSPP frame restart when
//!       `AUDLOCK = 1`.
//!
//!       **The retail boot word is `0xC005_0F0F`** (`ENABLE=1`, `LEFTHIGH=1`,
//!       `POSHIGH=0`, `BITCLKR=5`, `WRDREL=15`), and it gives 44,100 Hz
//!       (`high`). The FZ-1 US system ROM (SHA-1
//!       `34bf189111295f74d7b7dfc1f304d98b8d36325a`) writes it on both reset
//!       paths without a condition, and the ten retail and arcade system ROMs
//!       inspected all contain it. The audio folio of that ROM keeps the ROM's
//!       word unless it is started with a clock option, and its DSPP limits are
//!       565 ticks and 44,100 frames per second in both cases. A film whose
//!       header declares 22,050 Hz (disc data track SHA-1
//!       `d0e83eabd8347fa9ad693017167e4639bbf624ad`) plays at that rate only
//!       if this word means 44,100 Hz.
//!
//!       Those 768 input clocks per frame imply an input of 33.8688 MHz, twice
//!       the 16.9344 MHz that \[3] §3-1-8 p. 3-5 gives for the FZ-1. The model
//!       keeps `XACLK` at 16.9344 MHz and counts `4 * (BITCLKR + 1) *
//!       (WRDREL + 1)` of its ticks per frame. `0xC002_0F0F` is the folio's
//!       optional word and a ROM diagnostic writes it too. It would give
//!       44,100 Hz on a board with a 16.9344 MHz input, and gives 88,200 Hz
//!       here (`low`, see U-1058).
//!     - **`AUDIN` (`0x0020`) and `AUDOUT` (`0x0024`) reset vs read semantics
//!       (official + consensus):** The `(R)->go to 0` annotation in *Opera
//!       Hardware Addresses* (\[2] pp. 22–23) denotes hardware real reset (`PON`
//!       and `ROD`, defined in \[2] p. 5), **not** a CPU read side effect.
//!       Both registers are plain 32-bit R/W latches cleared to `0` on `PON`/
//!       `ROD`; CPU reads return the stored word with no side effects and
//!       never clear `AUDIN`/`AUDOUT` or disturb DAC scheduling (official \[2]
//!       pp. 5, 22–23; consensus: Opera \[4] `libopera/opera_clio.c:802,877` and
//!       MAME \[5] `src/mame/misc/3do_clio.cpp:282–297`).
//!     - `AUDIN` (`0x0020`) and EI FIFOs 13–14 (`0x03B4`/`0x03B8`) for an
//!       external I2S/FM deserializer are explicitly marked **NOT IMPLEMENTED**
//!       in production Opera silicon (official \[2] p. 29–30).
//! 17. **Reset types, `CSTATBITS` (`0x0028`) and Watchdog (`0x002C`).** CLIO
//!     distinguishes four reset classes visible in `CSTATBITS` (`PONBIT` b0,
//!     `RODBIT` b1, `DIPIRES` b6; plus MADAM `DIAGRESBIT`): `PON` (power-on),
//!     `ROD` (watchdog rollover), `SOFTRES` (write bit 4), and `DIPIR` reset
//!     (write bits `4 | 5`). `PONBIT`, `RODBIT`, and `DIPIRES` are **write-0-to-
//!     clear** (software clears them by writing `0`, whereas writing `1` leaves
//!     them unchanged; `PON` clears `RODBIT`/`DIPIRES`, `ROD` clears
//!     `PONBIT`/`DIPIRES`). The watchdog circuit is inactive after `PON`, `ROD`,
//!     or `SOFTRES` until the first write of low nibble `0xB` to `0x002C`,
//!     which resets an internal vertical-clocked counter to `0` (writes with
//!     other low nibbles are ignored; reads return `0`). While `< 8` (8 fields,
//!     ~133 ms NTSC), CLIO holds the `WDOG` pin low to discharge the external
//!     RC capacitor; at count `8` CLIO releases and samples the `WDOG` pin (if
//!     already high, no capacitor is fitted and the counter holds at `8`,
//!     setting `CSTATBITS` bit 3); otherwise it advances to `9` and **holds at
//!     `9`** while the external RC network charges through its pull-up resistor,
//!     then advances to `10` and issues a 4-tick `ROD` hard reset once the pin
//!     reaches high (**0.25–3 s** normal charge window, ~4 s nominal on p. 112).
//!     Driving `ADBIO` bit 3 high as an output (`adbio & 0x88 == 0x88`) charges
//!     the capacitor rapidly to force `ROD` within **25–200 ms** (official \[1]
//!     §6.1.1 p. 112, §6.3 pp. 115–116, \[2] pp. 23, 26; `U-1050`).
//!     Neither Opera (`libopera/opera_clio.c:59,73,671–698,829–830`) nor MAME
//!     (`src/mame/misc/3do_clio.cpp:333–340`) runs an automatic rollover timer
//!     on `0x002C` writes.
//!     - **Settled Stage 2 retail watchdog contract (`U-1050`):** Do **not**
//!       advance straight from count `8 -> 9 -> 10` on consecutive fields
//!       (which would trigger a premature `ROD` hard reset after only 10
//!       fields ≈ 166 ms NTSC, shorter than both the official 0.25–3 s RC
//!       window and the stock BIOS's ~600 ms cold-boot XBUS startup wait).
//!       Instead, model the vertical-clocked counter with a deterministic
//!       implementation dwell modelling the external analog RC charge period
//!       inside state `9` (this is an emulator model of the analog RC charge,
//!       not a 189-step silicon counter):
//!       - Counts `0..=7` (8 fields after a `0x0B` tickle): discharge phase
//!         (`CSTATBITS` bit 3 = `0`, bit 2 = `0`).
//!       - Count `8`: capacitor-check boundary (`CSTATBITS` bit 3 = `1`,
//!         bit 2 = `0` on retail capacitor-fitted boards).
//!       - Normal RC charge-hold dwell (`9..=188`, 180 vertical fields after
//!         count `8`, giving `WDOG_EXPIRY = 189` fields ≈ **3.15 s** NTSC /
//!         3.78 s PAL total from the last `0x0B` tickle, fitting in a single
//!         `u8` field): `CSTATBITS` bit 3 = `0`, bit 2 = `0` while charging;
//!         on reaching expiry (`189`), `CSTATBITS` bit 2 reads `1` and CLIO
//!         asserts a `ROD` hard reset.
//!       - Forced watchdog (`ADBIO` bit 3 driven high as output,
//!         `adbio & 0x88 == 0x88`): `CSTATBITS` bit 2 reflects the high pin
//!         (`1`), and while the watchdog is armed, the next vertical field
//!         tick (~16.7 ms NTSC / 20 ms PAL) jumps immediately to expiry and
//!         asserts `ROD`. Note that next-field expiry is an immediate digital
//!         approximation faster than the official 25–200 ms RC charge window
//!         (tracked in `U-1050`) that preserves deterministic software-forced
//!         `ROD`.
//!       - Any `0x0B` write resets the counter to `0`; `PON`, `ROD`, and
//!         `SOFTRES` disarm the watchdog and reset the counter to `0`. Exact
//!         per-board RC time constants remain open under `U-1050`.
//!       - **`ROD` (`Clio::watchdog_reset`) preservation contract (official
//!         \[1] §6.1–6.1.2 pp. 110–114, \[2] pp. 22–24, 27):** Per *Opera
//!         Hardware Addresses* pp. 22–23 & 27, `VINT0` (`0x0008`), `VINT1`
//!         (`0x000C`), `HCNT` (`0x0030`), `VCNT` (`0x0034`, including `F0`),
//!         and timer count/backup registers (`0x0100..=0x017C`) specify
//!         `(R) -> no change` across hardware reset (raster counters pause
//!         only during the 4-tick `ROD` pulse while AMY sync is held in reset,
//!         then resume immediately on release), whereas `INT0`/`INT1` pending
//!         and enables (`0x0040..=0x006C`), `SetMode`/`ClrMode` (`0x0050`/
//!         `0x0054`), `BADBITS` (`0x0058`, p. 24), `AUDIN`/`AUDOUT` (`0x0020`/
//!         `0x0024`), `ADBIO` DDR (`0x0084` `[7:4]`), timer control words
//!         (`0x0200..=0x020C`, p. 27), XBUS host state, and `WDOG` clear to
//!         `0` (`WDOG` disarmed) and `CSTATBITS` becomes `RODBIT`. Stock FZ-1
//!         BIOS executes its full cold sequence on `RODBIT = 1`, including
//!         polling `VCNT == 10` on two consecutive fields to re-enable
//!         `CLUTXEN` and `VSCTXEN` (\[1] p. 114, MAME \[5] `3do_m.cpp:39–40`).
//!         Accordingly, Stage 2 `Clio::watchdog_reset` MUST NOT overwrite
//!         those preserved fields via a full `ClioState::power_on(...)` reset:
//!         it MUST preserve live raster phase (`hcnt`, `vcnt`, `f0_odd`,
//!         `field_index`, `dot_emitted`, `vint_sampled`), `VINT0`/`VINT1`
//!         compare registers (`vint0`, `vint1`), and timer count/backup
//!         registers (`timer_count`, `timer_reload`, while clearing
//!         `timer_ctrl` to `0` so all timers stop counting), while resetting
//!         `INT0`/`INT1` pending & enables, `dma_mode`, `BADBITS`,
//!         `AUDIN`/`AUDOUT`, `ADBIO` DDR, XBUS host, `WDOG`, and setting
//!         `CSTATBITS = RODBIT` (other `(R) -> no change` registers such as
//!         `CSYSBITS` `0x0004`, `SEED` `0x0038`, `RAND` `0x003C`, and `SLACK`
//!         `0x0220` remain a `U-1009` choice; MAME \[5] `3do_clio.cpp:350–353`
//!         likewise reads live `m_screen->vpos()`, which never resets to `0`).
//! 18. **`ADBIO` (`0x0084`) and `ADBCTL` (`0x0088`).** Bits `7:4` of `ADBIO`
//!     set direction (`0 = input`, `1 = output`; cleared to `0` on hard reset)
//!     for pins `3:0` (each has a 22 kOhm external pulldown). Reads return live
//!     pin states, not the output latch: bit `0` is the NTSC (`0`) / PAL (`1`)
//!     board strap sampled at `PON`; bit `1` enables analog audio output
//!     (`0` / input = muted, output `1` = unmuted); bit `2` selects the
//!     alternate ROM bank (`OTHERROM`, e.g. Kanji ROM); bit `3` forces watchdog
//!     charge. `ADBCTL` (`0x0088`) bits `1:0` select `00` (12-bit Philips video
//!     interface) or `01` (24-bit Brooktree video interface) (official \[2]
//!     p. 26, consensus \[4]\[5]).
//! 19. **Reference comparison summary.**
//!
//! ```text
//! Topic               Official spec [1][2][3]   Opera libretro [4]        MAME [5]
//! INT0 bit 31         Red/Green level summary   Level summary (Green)     Level summary (Green)
//! SetMode 0x0050      Dual EOL / EOD+empty      Disabled (#if 0)          Only EOL check on bit=1
//! SLACK mask/sched    10-bit; 64+SLACK ticks    10-bit; 4 ticks/slot      11-bit; batched 64+SLACK
//! Timer cascade       Chained N-1 -> N          Clears carry on disabled  Starts carry=1 at tm 0
//! VINT0/VINT1         HCNT 4..6 on target line  Both fire every field     Only VINT1 fires
//! XBUS DMA dir        Bidirectional via DMAWR   Always XBUS->RAM          Via MADAM callback
//! DSPP SEMAACK        0x17D4 sets ARM_ACK       Not implemented           Implemented
//! BADBITS 0x0058      28-bit unf/ovf/PRIV/NFW   Not modeled               Stored only
//! ```
//!
//! # Known unknowns
//!
//! - U-1045 — CLIO timer `FLABLODE` flag, cascade carry across disabled timers, `SLACK` width and reset default.
//! - U-1046 — CLIO `VINT0`/`VINT1` field gating, `HCNT` trigger phase, and `HCNT`/`VCNT` sync-window bounds.
//! - U-1047 — CLIO `nFIQ` `MCLK`-high gating, set/clear write race precedence, and `CLIOCODE` interrupt latency.
//! - U-1048 — CLIO `SEED`/`RAND` (`0x0038`/`0x003C`) and DSPP `NOISE` (`0x17F0`) LFSR polynomial and clock rate.
//! - U-1049 — CLIO XBUS `TYPE0..4` timing, `CREADY` abort timeout ticks, and non-word-aligned `XFRCNT` behaviour.
//! - U-1050 — CLIO watchdog RC timing, `SOFTRES` register retention, `ADBIO` pad readback, and Anvil `0x0010..0x0024` extensions.
//! - U-1051 — CLIO internal DMA requester priority order and 14-tick inter-burst `DMAREQ`/`CLIOCODE` timing.
//! - U-1058 — CLIO `AUDOUT` input clock on retail boards and the exact meaning of `BITCLKR`.
//! - U-1078 — Stock FZ-1 BIOS / Portfolio XBUS `ExpCtl` arbitration, DIPIR handoff, and MEI cold-boot contracts.
//!
//! # References
//!
//! 1. The 3DO Company, *Opera Hardware Specification* (1993-08-18 / rev 1993-11-16),
//!    archived at [3dodev.com](https://3dodev.com/_media/documentation/hardware/opera/opera_-_specification_1993-08-18_.pdf):
//!    §2.2–2.5 (clocks, aborts, video sync p. 16–29), §3.11 (interrupts p. 69–72),
//!    §3.12 (timers p. 72–73), §3.13 (audio p. 73–77), §3.15 (VDLP p. 77–89),
//!    §3.18 (DMA p. 92–96), §3.22 (XBUS/DIPIR p. 103–107), §5.0–5.1 (CLIO codes
//!    p. 108–110), §6.0–6.3 (reset & watchdog p. 110–116).
//! 2. The 3DO Company, *Opera Hardware Addresses* (1993-10-20 / rev 1993-11-16),
//!    archived at [3dodev.com](https://3dodev.com/_media/documentation/hardware/opera/opera_-_hardware_addresses_1993-10-20_.pdf):
//!    §1.0 release-from-reset notation (p. 5), §2.3 MADAM DMA stack (p. 17),
//!    §2.4 CLIO register map (p. 21–34), §2.5–2.7 Other-1/Other-2/UNCLE (p. 35–36).
//! 3. Matsushita / Panasonic & The 3DO Company, *Panasonic FZ-1 Technical Guide (US)*,
//!    archived at [3dodev.com](https://3dodev.com/_media/documentation/manuals/panasonic_fz-1_-_technical_guide_us.pdf):
//!    §3-1-2–3-1-8 (clocks, video, XBUS, audio circuit p. 3-1–3-5), §4-3 (CD-ROM
//!    interface p. 4-6–4-7), §4-5 (FMV connector p. 4-11–4-12), §5-1-5–5-1-7
//!    (pinout and clock verification p. 5-4–5-6).
//! 4. Opera libretro contributors, [opera-libretro](https://github.com/libretro/opera-libretro/tree/ad9d717a44076282f059830ddf52f716bbd844d2)
//!    at `ad9d717a44076282f059830ddf52f716bbd844d2`:
//!    `libopera/opera_clio.c:57–74,385–449,558–568,636–648,671–698,790,802–878,960–1074`,
//!    `libopera/opera_xbus.c:74–165,221–382`,
//!    `libopera/opera_clock.c:10–386`, `libopera/opera_3do.c:151–250`,
//!    `libopera/opera_vdlp.c:29–30,868–895`, `libopera/opera_region.c:8–18`,
//!    `libopera/opera_arm.c:99–201`.
//! 5. MAME contributors, [MAME](https://github.com/mamedev/mame/tree/043dda967f580d5d926124c2f866b9e5ce46f663)
//!    at `043dda967f580d5d926124c2f866b9e5ce46f663`:
//!    `src/mame/misc/3do.cpp:415–422,465–620`, `src/mame/misc/3do_m.cpp:39–40`,
//!    `src/mame/misc/3do_clio.h:1–199`,
//!    `src/mame/misc/3do_clio.cpp:52–929` (`m_expctl` init `94`, `xbus_unit_present`/`dexp_w`/`arm_ctl_w` `206–247`, `AUDIN`/`AUDOUT` `282–297`, `CSTATBITS`/`DIPIR` `308–328`, `WDOG` `333–340`, `SetExpCtl`/`ClrExpCtl` `564–579`, `SEL`/`POLL`/`CMDSTAT` `610–685`),
//!    `src/mame/misc/3do_madam.cpp:400–596`.
//! 6. Donald Gray / The 3DO Company, *Digital Signal Processor Architecture*
//!    (PCT/US93/00119, `WO 94/16383`), archived at
//!    [3dodev.com](https://3dodev.com/_media/documentation/patents/wo09416383a1_-_digital_signal_processor_architecture.pdf):
//!    pp. 15–24 (RAM/IO, semaphore, reset, FIFOs).
//! 7. 3dodev.com community hardware documentation:
//!    [CLIO](https://3dodev.com/documentation/hardware/opera/clio),
//!    [XBUS](https://3dodev.com/documentation/hardware/opera/xbus),
//!    [VDLP](https://3dodev.com/documentation/hardware/opera/vdlp),
//!    [Memory Mappings](https://3dodev.com/documentation/hardware/opera/memory_mappings).
//! 8. The 3DO Company, archived Portfolio OS vendor source at
//!    [bee7b0c8e4287083c73cb5497b658880c9e7af8e](https://github.com/trapexit/portfolio_os/tree/bee7b0c8e4287083c73cb5497b658880c9e7af8e):
//!    `src/kernel/includes/clio.h:19–96,158–159,335–338`,
//!    `src/kernel/firq.c:71,262,275,374,902,1000,1303–1352`,
//!    `src/kernel/exceptions.c:45–73,199–244,289–340,412–441`,
//!    `src/graphics/vblmgr.c:124–131,392–401,703–705`,
//!    `src/graphics/vdl.c:57–61,183–214`,
//!    `src/graphics/firq.c:129–156,247–249`,
//!    `src/app/oper/sportdev.c:52–61,114–138,288–326`,
//!    `src/app/oper/ControlPort.c:183–210,296`,
//!    `src/app/oper/duckandcover.c:13–14,42–79`,
//!    `src/app/oper/xbusdevice.c:201–213,274–349,433–434,559–572,610–622,887–899,1012–1036,1457,1752–1755`,
//!    `src/dipir/cdipir.c:725–748,1881–1887,1910–1922,1980–1983`.
#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

mod clut;
mod dspp_host;
mod interrupt;
pub mod present;
mod regs;
pub mod state;
mod sync;
mod timers;
mod vdl;
mod vdlp;
mod xbus;

#[cfg(test)]
mod tests;

pub use dspp_host::{
    AUDIO_DMA_MASK, AUDOUT_ENABLE, DSPPGW_ERROR, DSPPGW_RESET, DSPPGW_RUN, DSPPGW_SLEEP,
    DSPPGW_STEP, DsppHostMirror, INT0_DSPP, INT0_EI_BASE, INT0_EO_BASE, STOCK_AUDOUT_DIVIDER,
};
pub use regs::{ClioReadOutcome, ClioWriteOutcome, DsppResetKind};
pub use state::{ClioRevision, ClioStandard, ClioState};
pub use sync::ClioSyncEvents;
pub use vdl::{VdlCommand, VdlDmaControl, VdlHeader, VdlpError};
pub use vdlp::{TDO_CLIO_SOURCE_ID, Vdlp, VdlpDot, VdlpLine, VdlpState};
pub use xbus::{XbusCpuReadOp, XbusCpuWriteOp};

use top_state::StateError;

/// Savestate chunk tag.
pub const CHUNK: [u8; 4] = *b"CLIO";
/// Savestate chunk version.
pub const VERSION: u16 = 2;
/// CLIO's register window in bytes, excluding the other MADAM apertures.
pub const WINDOW_SIZE: u32 = 0x4000;

/// CLIO's chip-local state and register interface. The board owns bus
/// decoding, external devices and the application of reset requests.
pub struct Clio {
    state: ClioState,
}

impl Clio {
    /// Initializes a cold chip at the first timer slot and video field.
    #[must_use]
    pub const fn power_on(rev: ClioRevision, standard: ClioStandard) -> Self {
        Self {
            state: ClioState::power_on(rev, standard),
        }
    }

    /// Returns the complete scalar state.
    #[must_use]
    pub const fn state(&self) -> &ClioState {
        &self.state
    }

    /// Constructs a chip at a saved cut.
    ///
    /// # Errors
    /// Returns `InvalidScalar` if a saved register or timing phase is invalid.
    pub fn from_state(state: ClioState) -> Result<Self, StateError> {
        state.validate()?;
        Ok(Self { state })
    }

    /// Replaces the chip state after validation.
    ///
    /// # Errors
    /// Returns `InvalidScalar` if a saved register or timing phase is invalid.
    pub fn load_state(&mut self, state: ClioState) -> Result<(), StateError> {
        state.validate()?;
        self.state = state;
        Ok(())
    }

    /// Checks the current chip state against its timing and register bounds.
    ///
    /// # Errors
    /// Returns `InvalidScalar` if a saved register or timing phase is invalid.
    pub fn validate(&self) -> Result<(), StateError> {
        self.state.validate()
    }

    /// Applies a software reset after the board finishes the requesting cycle.
    /// A DIPIR reset also changes active media latches into previous-device
    /// records. The chip retains its raster, timers, GPIO and interrupt state.
    pub fn soft_reset(&mut self, clear_dipir: bool) {
        if clear_dipir {
            self.clear_dipir();
            self.state.cstatbits |= regs::DIPIRES;
        }
        self.reset_xbus_host(clear_dipir);
        self.state.wdog_armed = false;
        self.state.wdog_count = 0;
        self.state.dspp_gw &= !1;
    }

    /// Applies a watchdog reset, retaining the raster phase, VINT compares,
    /// and timer count and reload registers.
    pub fn watchdog_reset(&mut self) {
        self.state = ClioState {
            cstatbits: regs::RODBIT,
            hcnt: self.state.hcnt,
            vcnt: self.state.vcnt,
            f0_odd: self.state.f0_odd,
            field_index: self.state.field_index,
            dot_emitted: self.state.dot_emitted,
            vint_sampled: self.state.vint_sampled,
            raster_retime: self.state.raster_retime,
            vint0: self.state.vint0,
            vint1: self.state.vint1,
            timer_count: self.state.timer_count,
            timer_reload: self.state.timer_reload,
            ..ClioState::power_on(self.state.revision, self.state.standard)
        };
    }
}
