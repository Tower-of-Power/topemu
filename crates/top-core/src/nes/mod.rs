// SPDX-License-Identifier: MPL-2.0
//! Ricoh RP2A03 / RP2A07 / Dendy UA6527P `SoC` and NES / Famicom system board
//!
//! # Used in
//!
//! NES-001 (NTSC front-loader), NES-101 (NTSC top-loader), HVC-001 (RF
//! Famicom), HVC-101 (AV Famicom), PAL front-loading NES, and the discrete
//! UMC UA6527P ÷15 / UA6538 Dendy-class board profile. The Famicom Disk
//! System RAM adapter attaches in place of a cartridge. \[1]\[2]\[3] (consensus).
//!
//! # Physical units and connectors
//!
//! | Physical unit | Implementation | Needs the kernel? |
//! | --- | --- | --- |
//! | NES-001, NES-101, PAL NES, HVC-001, HVC-101, Dendy boards | `machine`, `top_nes::profile`, `scheduler`, `state` | Assembly only |
//! | Ricoh CPU, APU and OAM/DMC DMA | `top-6502`, `top-apu`, `top_nes::cpu`, `apu_stub`, `dma` | Scheduler hookup only |
//! | PPU and CIRAM | `top-ppu`, `ppu_regs` | No |
//! | NES 72-pin / Famicom 60-pin cartridge slot | `board::NesBoard` | No in production |
//! | NROM, discrete, MMC1/2/3/4/5, FME-7, VRC2/4/6/7, Namco 163 and tier-2 cartridges | `top-cart::nes` | No |
//! | Sunsoft 5B PSG and VRC7 OPLL | `top_nes::{sunsoft5b, vrc7_audio}` | No |
//! | Game Genie pass-through | `top_nes::game_genie`, `machine` | Board routing only |
//! | FDS HVC-023 RAM adapter, HVC-022 drive, drive connection and Quick Disk | `top-cart::nes::fds` | No |
//! | NES/Famicom 7-pin controller ports, hardwired pad leads, DA-15 and bottom expansion wiring | `top_nes::{joy, profile}`, `machine`, `top_io::nes` | Board routing only |
//! | Standard pads and RF Famicom pad 2 microphone | `top_nes::joy` | No |
//! | Zapper, Four Score, Hori 4 Players, Vaus, Power Pad, Family Trainer, SNES Mouse and passive adapter | `top_io::nes`, `top_nes::joy` | No |
//! | HVC-007 Family BASIC keyboard and HVC-008 Data Recorder | `top_nes::family_basic`, `top_io::nes_famibasic`, `top_io::cassette` | No |
//! | HVC-031 3D glasses and HVC-032 adapter | `shutter` | No; depends on Sega's shared eye type |
//!
//! # Overview
//!
//! The CPU package contains a 6502 with decimal correction disabled, the
//! five-channel APU, controller I/O and two DMA units. The separate PPU
//! generates the picture and the CPU's NMI. Both chips divide the same
//! board oscillator. These rates are exact nominal values in Hz. Oscillator
//! tolerance is outside this timing model. \[1]\[4]\[5]\[6] (consensus).
//!
//! ```text
//! Profile  Master          CPU (divider, rate)          PPU dot (divider, rate)
//! NTSC     236250000/11     /12 = 19687500/11            /4 = 59062500/11
//! PAL      53203425/2      /16 = 53203425/32            /5 = 10640685/2
//! Dendy    53203425/2      /15 = 3546895/2              /5 = 10640685/2
//!
//! Profile  Half-master ticks per CPU cycle / PPU dot   Dots per frame   Frames/s
//! NTSC      24 / 8   full frame                        341 × 262         29531250/491381
//! NTSC      24 / 8   rendering with alternating skip   341 × 262 − 1/2  39375000/655171
//! PAL       32 / 10                                     341 × 312        322445/6448
//! Dendy     30 / 10                                     341 × 312        322445/6448
//! ```
//!
//! The master rates are six times the respective color subcarriers. NTSC
//! master is about 21,477,272.727 Hz, CPU 1,789,772.727 Hz and PPU
//! 5,369,318.182 Hz. PAL and Dendy share a 4,433,618.75 Hz subcarrier,
//! 26,601,712.5 Hz master and 5,320,342.5 Hz PPU. CPU rates are
//! 1,662,607.03125 Hz for PAL and 1,773,447.5 Hz for Dendy. The NTSC
//! rendering average uses 178,683 dots over two frames when the odd
//! pre-render line skips one dot. Vblank begins on line 241 on NTSC and PAL and line 291
//! on Dendy (dot 1). Mesen2 publishes rounded CPU rates and uses these
//! same dividers. ares derives frequencies from the subcarriers. \[4]\[5]\[6]\[16]
//! (consensus).
//!
//! The half-master grid represents both master-clock edges. With tick 0 at
//! M2 falling (cycle start), RP2A03G M2 rises at +9 and falls at +24,
//! high for 15/24 ticks. **RP2A07 M2 rises at +13 and falls at +32,
//! high for 19 of 32 ticks. Both nominal PAL M2 edges fall on the
//! half-master grid.** The internal φ2 half-cycle starts at +12 or +16,
//! respectively. The cartridge sees valid address and R/W during M2 high,
//! with data timing referenced to its falling edge. The grid accommodates
//! the known nominal edges for ADR #516. Actual propagation delays and
//! exact CPU/PPU sampling races are separate questions (U-1100). Mesen2
//! splits whole master clocks around the CPU transfer and ares advances
//! in CPU-cycle steps. Neither comparison measures the M2 pulse. \[1]\[5]\[6]
//! (hw-measured for duty, consensus for divider).
//!
//! # Register / port map
//!
//! Stock console decode. A cartridge can supply a response on otherwise
//! undriven addresses. \[1]\[2]\[6]\[7]\[8] (consensus).
//!
//! ```text
//! CPU address    Read                          Write
//! $0000–$1FFF    2 KiB work RAM ×4              Same; index A0..A10
//! $2000–$3FFF    PPU port, repeats every 8      Same; index A0..A2
//! $4000–$4013    Open bus                       APU channel control
//! $4014          Open bus                       D7..D0 OAM DMA source page
//! $4015          APU flags, D5 floats           D4..D0 channel enables; clears DMC IRQ
//! $4016          Port 1 data + open bus         D2..D0 to OUT2..OUT0
//! $4017          Port 2 data + open bus         D7 frame mode, D6 frame IRQ inhibit
//! $4018–$401F    Open bus on retail board       No stock function
//! $4020–$FFFF    Cartridge / RAM adapter       Cartridge / RAM adapter
//! ```
//!
//! # Behaviour and quirks
//!
//! ## 1. Bus observation and open bus
//!
//! The board presents every externally visible CPU access to the cartridge,
//! including dummy accesses and the original addresses of mirrored PPU ports.
//! MMC5 can observe $2000/$2001 writes and a $2002 read while the PPU owns
//! the port. Present DMA bus accesses under the same rule. Observation is
//! separate from selecting the readback driver or applying a mapper write.
//! The cartridge sees A0..A14, M2 and the M2-qualified /ROMSEL which conveys
//! A15. A $4015 read is internal to the CPU package and its readback is
//! isolated from the external bus. Deliver no external $4015 data strobe on
//! that basis. ares routes all accesses through the cartridge first. Mesen2
//! installs handlers for specific MMC5 accesses such as $2000–$2007 writes.
//! \[1]\[2]\[6]\[7]\[9] (consensus for board observation and isolation).
//!
//! Charge on undriven data lines can retain the previously driven value.
//! The deterministic board model retains the external byte from ordinary
//! reads and writes, including those driven by DMA. For a partially driven
//! read, replace driven bits and retain the other bits. For a wholly
//! undriven read return that byte. The PPU's own port latch is separate.
//! $4015 uses retained D5, returns flags on the other seven bits and leaves
//! external history intact. Capture status before clearing frame IRQ. If a
//! frame IRQ becomes set at the same instant, preserve the newly set flag
//! (APU contract). Writing $4015 clears DMC IRQ instead. CPU bus decay or
//! cartridge leakage has no fixed interval in the references (U-1104).
//! The digital reference retains the byte without decay. RP2A03G test
//! functions at $4018–$401A need a test strap change. RP2A07 pin 30 instead
//! gates RDY. \[1]\[7]\[8] (consensus, unknown for decay).
//!
//! ## 2. Controller wiring and clocks
//!
//! $4016 latches D0–D2 for OUT0–OUT2. Apply pending OUT levels at the
//! get-to-put boundary. A one-cycle write between those boundaries can be
//! superseded before reaching the pins. OUT0 feeds both standard pads.
//! High loads button state in parallel, low enables serial shifting. Reads
//! of $4016 and $4017 select /OE1 and /OE2 respectively. On the falling
//! clock edge the input buffer captures the data. On release (rising edge)
//! a standard pad shifts, with its input lines inverted at the CPU. Reads
//! starting with OUT0 low deliver A, B, Select, Start, Up, Down, Left,
//! Right, then ones for a stock pad. RF Famicom board logic gates the
//! clock with M2, so consecutive reads each generate a clock. NES-001 and
//! AV Famicom keep /OE active across consecutive same-port reads. NES-101
//! uses that contiguous behavior in the reference. RP2A07 gates /OE with
//! internal φ2, producing separate clocks for consecutive reads.
//! \[10]\[11]\[12]\[13] (hw-measured for observed clocking, single-source
//! (Mesen2) for the NES-101 DMA clock policy).
//!
//! ```text
//! Profile        $4016 input connections           $4017 input connections
//! NES-001 / PAL  D0/D3/D4 pad 1; D0–4 expansion    D0/D3/D4 pad 2; D0–4 expansion
//! NES-101        D0/D3/D4 pad 1                   D0/D3/D4 pad 2
//! FamicomRf      D0 pad 1, D1 ext, D2 pad 2 mic   D0 pad 2 and ext; D1–4 ext
//! AvFamicom      D0 jack 1, D1 ext                D0 jack 2 and ext; D1–4 ext
//! ```
//!
//! The RF Famicom's second pad has neither Start nor Select, so both
//! positions return zero. Its microphone is an immediate D2 input on
//! $4016 and is also fed into the audio path. The AV model has the same
//! DA-15 expansion input routing and two 7-pin jacks wired for D0 only,
//! with no stock mic. On NES detachable jacks D3/D4 can serve peripherals
//! such as the Zapper. Pull-ups on unconnected wired inputs cause zero
//! after inversion. On NES-001/PAL the open-bus masks for ports 1/2 are
//! $E0/$E0, NES-101 $E4/$E0 and RF/AV Famicom $F8/$E0. On AV Famicom
//! the reference leaves $4016 D2 at zero without a microphone device.
//! $40 on an absolute controller read is usually the preceding operand
//! high byte. Some PAL NES ports have
//! protection diodes and require compatible controller wiring.
//! \[2]\[10]\[12]\[13] (consensus for primary wiring, single-source (Mesen2)
//! for AV D2 readback).
//!
//! For emulated hot-plug, commit connection changes at a recorded tick
//! on exposed jacks only. NES-001/PAL allow both controller jacks and
//! the 48-pin expansion connector, NES-101 both controller jacks, RF
//! Famicom its DA-15, and AV Famicom both jacks and DA-15. Keep the RF
//! pads attached, and apply the Dendy board's declared connector topology.
//! These are input topology rules for the emulator. Live electrical
//! transients are outside the device model. \[2]\[10]\[14] (documented
//! topology, `TopEmu` policy for hot-plug, U-1103 for Dendy).
//!
//! ## 3. Shared DMA arbiter
//!
//! Each APU cycle spans two CPU cycles, get then put. These names track
//! APU phase. A cycle number may be called even for get only after the
//! initial phase is chosen. Either CPU/APU alignment can occur on a real
//! power-up. A pending halt retries on each eligible CPU proposal. On
//! 2A03G and the Dendy reference profile, test
//! `Proposal::would_read_now()`. Writes proceed, including both RMW
//! writes and up to three consecutive stack writes on interrupt entry.
//! See §5 for the RP2A07 qualifier. \[5]\[6]\[11]\[15] (consensus).
//!
//! OAM DMA requests halt on the cycle after the $4014 write. The latest
//! page wins if another write precedes a successful halt. After one
//! halt, add a put idle only if the halt occupied a get. Then alternate
//! 256 reads from $XX00 through $XXFF with 256 writes to $2004. The PPU
//! handles OAMADDR and rendering/refresh restrictions on each write.
//! The total is 513 or 514 cycles from halt through final put, excluding
//! any earlier denied halt attempts. \[5]\[6]\[11] (consensus).
//!
//! DMC DMA is eligible only with an empty sample buffer and bytes remaining.
//! A $4015 D4 enable that starts the reader schedules a load for the get
//! of the second APU cycle after the write's APU cycle. Counting the write
//! as +0, the first halt attempt is +4 after a get write or +3 after a put
//! write. In the reference, a 2-clock countdown after a put write or a
//! 3-clock countdown after a get write expires one CPU cycle before
//! the halt attempt. A reload is requested when playback transfers the
//! buffered byte into the shifter and empties the buffer with bytes
//! remaining. The normal reload first attempts halt on put, following the
//! get that clocks the buffer handoff. A failed halt retries on the next
//! CPU cycle. \[5]\[6]\[11] (consensus for load delay and reload phase).
//!
//! From the successful halt, DMC uses halt, dummy, optional put alignment,
//! then get. A get halt gives G/P/G (3 clocks), and a put halt gives
//! P/G/P/G (4 clocks). DMC consumes one byte, increments the read address
//! with $FFFF wrapping to $8000 and advances the reader's remaining count.
//! \[5]\[11] (consensus).
//!
//! DMC setup may run during OAM halt, get, put or idle. If both engines
//! want a get, DMC takes it. Retain the OAM source index and skip the
//! following put because there is no OAM byte for it. Resume at the next
//! get. This normally adds two cycles (one stolen get plus one realignment).
//! For a reload halting on the penultimate OAM put, setup overlaps the last
//! OAM pair and the DMC get adds one cycle. If it halts on the last put,
//! the DMC dummy, alignment and get add three cycles. Thus the usual post-OAM
//! get phase is conditional on the overlap. ares agrees on regular get
//! priority and realignment but simplifies the DMC setup path.
//! \[5]\[6]\[11] (consensus for priority, single-source (Mesen2) with the
//! `NESdev` timing examples for overlap endpoints).
//!
//! Stopping the DMC reader on either cycle of the APU cycle before a
//! scheduled reload can allow the halt strobe but abort before dummy or
//! get. A write delaying that halt can suppress it entirely. An implicit
//! stop of a one-byte, non-looping load can hit the same window. In the
//! next APU window on late RP2A03G and RP2A03H, the implicit stop instead
//! allows a full second fetch of the same byte. Mesen2 exposes that
//! duplication as an option with default off. Use the early-G behavior
//! for the base reference profile and preserve the late-G distinction
//! when selecting a measured revision. \[5]\[11]\[13] (hw-measured for
//! the NTSC revision split, unknown for PAL and clone coverage, U-1101
//! and U-1102).
//!
//! ## 4. RP2A03G repeated reads and shared register decode
//!
//! Halt, dummy and alignment clocks with no DMA transfer can strobe the
//! CPU read address. The halt read, and any subsequent visible repeats,
//! have ordinary I/O side effects. The CPU consumes the released read only.
//! A get-halted DMC transfer presents two extra read cycles and a
//! put-halted one presents three. At $2002 they clear vblank and the
//! $2005/$2006 write toggle, subject to the vblank race. At $2007 they
//! reach the PPU port, where accepted reads update the buffer and advance
//! the VRAM address. Consecutive strobes need not each be accepted. The
//! Mesen2 PPU suppresses a read in its six-dot window following an accepted
//! read. S-NES-PPU owns the exact PPU-side rules. At $4015 a visible
//! read acknowledges frame IRQ, with the same status/read race as §1.
//! \[5]\[8]\[11]\[16] (consensus for strobes, single-source (Mesen2) for
//! the PPUDATA suppression window).
//!
//! For $4016/$4017 on NES-001/101 and AV Famicom, merge contiguous
//! selections of the same port into one pulse. In a normal controller
//! collision the DMA memory access splits the pulse, producing one extra
//! shift. On RF Famicom clock each visible read cycle, so an ordinary
//! four-cycle reload produces three extra clocks before the final CPU read.
//! Count edges of the physical selection, including the DMA get when it
//! selects a controller. \[5]\[10]\[11]\[13] (hw-measured on NES-001 and
//! the two Famicom designs, single-source (Mesen2) for NES-101).
//!
//! The register decoder combines the held CPU's A15..A5 with the
//! DMA-driven A4..A0. If the held CPU address is in $4000–$401F, a DMA
//! get from any $XX15/$XX16/$XX17 can therefore select $4015/$4016/$4017
//! internally while the actual DMA address is driven externally. With the
//! held CPU address outside that window, even an OAM get in $4000–$401F
//! does not select the `SoC` registers. Unmapped external bytes then
//! return open bus. \[5]\[11]\[13] (hw-measured).
//!
//! If the split decode selects $4015, the DMC/OAM byte is the internal
//! APU status result and frame IRQ is acknowledged. Any distinct external
//! source strobe still occurs. If it selects $4016 or $4017, both the
//! input buffer and the DMA source can drive the external data bus.
//! The reference ANDs driven controller bits with the external byte and
//! retains the external byte on undriven controller bits. With the same
//! physical and internal address, perform one access. A get selecting the
//! same port as the held read can keep its clock low throughout the
//! transfer on a contiguous-clock board. For example, with a put halt
//! on $4016 and DMC get from $C016, this yields zero extra shifts on the
//! NES-001 and four on an RF Famicom. A get from $C017 instead gives one
//! extra clock of port 2 plus the usual extras on port 1. \[5]\[11]\[13]
//! (hw-measured for pulse effects, single-source (Mesen2) for the bitwise
//! conflict approximation).
//!
//! ## 5. PAL and Dendy DMA variants
//!
//! PAL hardware traces show RP2A07 DMC DMA waiting for a logical opcode
//! fetch. The Mesen2 PAL gate covers both DMA engines. For initial halt,
//! require `would_read_now()` and `logical_sync`, including a discarded
//! opcode fetch at interrupt entry. An already held opcode fetch stays
//! SYNC-qualified while OAM and DMC overlap. Ordinary $2002/$2007/$4016/$4017
//! operand reads therefore run without the NTSC DMA repeats. OAM DMA
//! from $4000 demonstrates that the halt still reads the next opcode,
//! whose byte appears in the undriven source range. Published PAL DMC
//! traces also show repeat fetch addresses. RP2A07 φ2-gated /OE is a
//! second difference. The rare case of executing directly out of I/O
//! remains open. Mesen2 suppresses PAL DMA-get controller clocks in its
//! approximation. Use that policy for split decode while retaining the
//! halt read. \[5]\[11]\[17] (hw-measured for the observed halt and /OE,
//! single-source (Mesen2) for the general PAL arbiter and suppression,
//! U-1101 for exceptional addresses and sequences).
//!
//! Dendy uses NTSC APU rate tables and the reference's non-PAL DMA grant
//! and decode. UA6527P-based clones have been reported to exhibit both
//! an aborted reload and an extra-fetch case, with implicit-stop tests
//! requiring the sample-ending fetch one APU cycle earlier than on
//! official CPUs. Mesen2 does not model this clone-specific offset. ares
//! shares its CPU DMA path across regions. Keep the reference rule for
//! the baseline until the exact ÷15 part and board are traced.
//! \[5]\[6]\[11]\[18] (single-source (Mesen2) for the clone contract,
//! unknown for full revision coverage, U-1102).
//!
//! ## 6. Power, reset, interrupts and board integration
//!
//! Real cold WRAM is chip-dependent. The Mesen2 default is pseudorandom,
//! with all-zero and all-one options. Use the same choices with a recorded
//! seed or a precomputed image for the random profile. Initialize WRAM
//! only on power-up and preserve it across reset. For the measured
//! RP2A03G start, cold A/X/Y/S are zero before entry, then S=$FD after
//! the three reset stack reads. Warm reset preserves A/X/Y, subtracts
//! three from S and sets I. Both take the reset vector at $FFFC/$FFFD.
//! The APU channels start disabled, pending frame IRQ is cleared and
//! the frame counter starts as if $4017=$00 were written about ten CPU
//! cycles before the first instruction. On the measured warm reset,
//! the frame mode and inhibit setting survive and the sequence restarts.
//! Mesen2 preserves the mode and clears inhibit. Its default alignment
//! uses zero CPU offset and a one-master-clock PPU offset. Its DMA
//! arbiter selects get when the pre-cycle counter is even. For cold boot
//! give the board a recorded initial get/put phase independently of PPU
//! phase. On ordinary $4017 writes, the frame sequencer restarts on the
//! second get after the write (+3 CPU cycles on GET / even cycle, +4 on PUT / odd cycle,
//! hardware timing discussed in \[19]).
//! See S-NES-APU for frame/DMC counters. \[5]\[15]\[19] (hw-measured for
//! the NES-CPU-07 baseline, `TopEmu` policy for deterministic inputs,
//! U-1105 for cross-board startup phase).
//!
//! NES-001 and the PAL front-loader route reset to CPU/APU and PPU.
//! NES-101, RF Famicom and AV Famicom reset CPU/APU and keep the PPU
//! running. At power-on the RF board can release the PPU ahead of the CPU.
//! A PPU going through its reset warm-up rejects writes to
//! $2000/$2001/$2005/$2006 until its first pre-render boundary, around
//! 29,658 NTSC or 33,132 PAL CPU clocks in simultaneous-reset measurements.
//! Those counts depend on power history/phase. A CPU-only reset does not
//! restart PPU warm-up. Mesen2 resets the PPU model on all console soft
//! resets and its first-frame restrictions are optional. The board
//! contract follows wiring and the measured warm-up. See S-NES-PPU for
//! the individual registers. \[5]\[16]\[19] (hw-measured for stock reset
//! behavior, unknown for precise startup offsets, U-1105).
//!
//! Route PPU /NMI to the CPU. Treat APU frame, DMC and cartridge /IRQ
//! requests as a wired OR of asserted levels, so acknowledging one source
//! leaves /IRQ low while another asserts. Supply `Lines { irq_low,
//! nmi_low, so_low: false }` at the board's φ2 sample. The CPU handles
//! the NMI edge latch, IRQ level/I polling and interrupt entry races in
//! its §§9–10. \[5]\[6]\[15]\[19] (consensus).
//!
//! The board owns timing and physical strobes under the frozen
//! `top-6502` protocol. \[15] (`TopEmu` contract).
//!
//! - On each denied read, call `hold(id, lines)` with that clock's
//!   sampled levels. Advance board time, APU phase and the PPU while the
//!   CPU proposal remains pending. Produce any halt/dummy/alignment
//!   strobe in the board's bus path, and deliver its result only to the
//!   appropriate bus latch or DMA unit. Preserve latched NMI and prior
//!   poll decisions. The core takes no interrupt during a held cycle.
//! - On the indexed dummy of SHX/SHY/SHA/TAS, capture initial
//!   `pin_address` before the first `hold()`. A held dummy can change
//!   its driven address to that of the final write for subsequent visible
//!   waits and release. Refresh the proposal's pins under the same ID.
//!   The final write uses that destination but drops the high-byte data
//!   mask. The scope of the silicon witness is in U-1402. Mesen2's write
//!   result agrees with the mask drop. \[5]\[15] (frozen contract).
//! - On an eligible CPU transfer, call `grant(id, g, timing)` with the
//!   board sample/effect edges and end at g + 24/32/30 ticks by profile.
//!   Keep sample and effect distinct in the receipt. Resolve an initially
//!   open edge via `reissue()` before consuming it. At each due edge
//!   call `sample()` and `effect()` respectively. The effect callback
//!   captures read data before read side effects or applies the write once.
//!   Use `complete()` at the agreed end after both edges. A resumed CPU
//!   read uses only release data. The elapsed cost returned by completion
//!   is already accounted for. At an exclusive cut, persist the pending DMA/OUT/phase state
//!   and the receipt's sample/effect progress so no strobe is replayed.
//! - Pass the assertion and release to `reset(true)` and `reset(false)`.
//!   Finish an irrevocable CPU receipt, clear DMA at accepted CPU/APU
//!   reset and advance board time during assertion. The seven CPU reset
//!   reads after release follow the frozen core contract, including the
//!   three stack reads and two vector reads. U-1404 covers pre-entry
//!   pin activity. A reset on CPU only leaves the PPU advancing under
//!   the same clock. Mesen2 loads the vector directly and advances eight
//!   startup clocks. Use the frozen core contract for the visible trace. \[5]\[15]
//!   (frozen contract, unknown for pre-entry strobes).
//!
//! ## 7. Console profile data
//!
//! M2 is high ticks/CPU-cycle ticks. PAL/Dendy emphasis swaps the NTSC
//! red and green assignments. Only PAL front-loader has the RP2C07
//! forced OAM refresh window (scanlines 265–310, beginning 24 lines
//! after NMI). S-NES-PPU defines port behavior during that window.
//! Audio loop means APU audio goes to the cartridge and mixed sound returns.
//! RF Famicom's expansion audio tap is before the loop and AV's is after it.
//! \[1]\[2]\[4]\[10]\[16]\[18] (consensus for Nintendo profiles, clone
//! connectors depend on board revision).
//!
//! ```text
//! Profile    CPU / PPU          Dividers  M2     Reset PPU  Hard pads  Mic
//! NES-001    RP2A03G/RP2C02G   12/4      15/24  yes        no         no
//! NES-101    RP2A03G/RP2C02G   12/4      15/24  no         no         no
//! FamicomRf  RP2A03G/RP2C02G   12/4      15/24  no         yes        yes
//! AvFamicom  RP2A03G/RP2C02G   12/4      15/24  no         no         no
//! PalNes     RP2A07/RP2C07     16/5      19/32  yes        no         no
//! Dendy      UA6527P/UA6538    15/5      U-1100 board      board      board
//!
//! Profile    Expansion    Audio loop  Emphasis  Forced refresh  DMA / port clock
//! NES-001    48-pin       no          NTSC      no              2A03 / contiguous
//! NES-101    none         no          NTSC      no              2A03 / contiguous
//! FamicomRf  DA-15        yes         NTSC      no              2A03 / per cycle
//! AvFamicom  DA-15        yes         NTSC      no              2A03 / contiguous
//! PalNes     48-pin       no          swapped   265–310         2A07 / phi2
//! Dendy      board        board       swapped   no              2A03 ref / board
//! ```
//!
//! Nintendo part numbers name the timing baselines, with package/revision
//! substitutions possible on stock boards. The Dendy profile selects the
//! discrete Steepler-class pair by board and a measured ÷15 CPU. Some marked UA6527P chips (such as lot 8916S)
//! divide by 16. DE-9/DA-15 connector assignments, hardwired pads,
//! reset and audio loop require board data (U-1103). Use the stock
//! detachable, no-mic 2A03 reference I/O configuration for a timing-only
//! Dendy profile and require explicit wiring for a named board.
//! \[5]\[10]\[18] (hw-measured for divider variants, `TopEmu` policy for
//! timing-only wiring).
//!
//! ## 8. Regression media
//!
//! Manifest SHA-256 values identify the media. These are probe targets,
//! with expected results to be qualified by console and silicon revision.
//! \[13]\[20] (corpus and test author documentation).
//!
//! ```text
//! AccuracyCoin                         a4af6a36a575df33e0c7e5f8e96c271b90b1e495bdf5368013748a779c08a4d8
//! cpu_dummy_reads                      db4f91b80c5fbc123e7dcb420fb7fea9b8a18613edf4de7f3d1e3ed95e3117c9
//! cpu_interrupts_v2                    ccbac4e824eb96ecfe8b82d331a083be186eb6776aa57e25c52251eaf7df9c4f
//! cpu_interrupts_v2/4-irq_and_dma       6d7b4c1947ada64679af56cf0c227286b2408afe1747dfaa4dc7363d57ff87f6
//! dmc_dma_during_read4/dma_2007_read    a2e0fa3f6f155cbe0b8c9517b2f6a57f1fd68f13711c11d6d2fe5676c522d7b2
//! dmc_dma_during_read4/double_2007_read 779e6e7db863a7405a3dda8723b8517a23d271e78ce4802970fb0a7d3039ce6b
//! dmc_dma_during_read4/dma_4016_read    c6af72e11c197b449129921a9992db2351d9121bb593b3d0ab71895b646b0ebe
//! read_joy3/count_errors               3cfa68394b8202d5fb84b8b0bea9994de70ed7b12ce2f70117edb1e4332cf2ea
//! read_joy3/thorough_test              e59de3d542043acd1dbca1e499ea9987b581f8be168ba88603e6e90826f87cf9
//! sprdma_and_dmc_dma                    db3199bc1b0bdc07a316b3ab999d8fd8bb361456d2154e364c132cb06a26a10f
//! sprdma_and_dmc_dma_512                3789f5134b0561b4344e3f4ce08b4d2a416f67435e083917a80d87fdb9d3583c
//! ```
//!
//! # Known unknowns
//!
//! - U-1100 — Dendy M2 duty and subcycle pin/sample placement across profiles.
//! - U-1101 — RP2A07 DMA from I/O opcode fetches and stop edge cases.
//! - U-1102 — UA6527P DMA clone variation and implicit-stop timing.
//! - U-1103 — Dendy board wiring, controller clocks and reset/audio routing.
//! - U-1104 — Retention and decay of the CPU's undriven data bus.
//! - U-1105 — Board-specific CPU/APU/PPU power and reset phase offsets.
//!
//! # References
//!
//! 1. `NESdev` community, [CPU pinout](https://www.nesdev.org/wiki/CPU_pin_out_and_signal_description),
//!    [CPU variants](https://www.nesdev.org/wiki/CPU_variants) and
//!    [CPU memory map](https://www.nesdev.org/wiki/CPU_memory_map).
//! 2. `NESdev` community, [Cartridge connector](https://www.nesdev.org/wiki/Cartridge_connector),
//!    [Expansion port](https://www.nesdev.org/wiki/Expansion_port) and
//!    [Family Computer](https://www.nesdev.org/wiki/Famicom).
//! 3. `NESdev` community, [Famicom Disk System](https://www.nesdev.org/wiki/Famicom_Disk_System).
//! 4. `NESdev` community, [Cycle reference chart](https://www.nesdev.org/wiki/Cycle_reference_chart),
//!    [PPU frame timing](https://www.nesdev.org/wiki/PPU_frame_timing) and
//!    [PPU rendering](https://www.nesdev.org/wiki/PPU_rendering).
//! 5. Sour, [Mesen2 CPU, clocking and DMA](https://github.com/SourMesen/Mesen2/tree/b9fa69ddc6d0a331fb103fdb5eef6904305703c2/Core/NES),
//!    `b9fa69ddc6d0a331fb103fdb5eef6904305703c2`,
//!    `Core/NES/NesCpu.cpp:85–165,294–569`, `Core/NES/NesCpu.h:716–773,812–817`,
//!    `Core/NES/NesConstants.h:9–25`, `Core/NES/NesConsole.cpp:64–74,125–137,204–211,385–388`,
//!    `Core/NES/APU/DeltaModulationChannel.cpp:20–116,143–158,246–289`,
//!    `Core/NES/APU/NesApu.cpp:273–281` and `Core/NES/APU/ApuFrameCounter.h:46–68,192–211`.
//! 6. ares contributors, [Famicom CPU and system](https://github.com/ares-emulator/ares/tree/f14ca4059b788e1f8e57ccafa98d70b0bdfcb558/ares/fc),
//!    `f14ca4059b788e1f8e57ccafa98d70b0bdfcb558`, `ares/ares/ares.hpp:67–68`,
//!    `ares/fc/system/system.cpp:49–73,118–127`, `ares/fc/ppu/ppu.hpp:22`,
//!    `ares/fc/cpu/memory.cpp:9–81`, `ares/fc/cpu/timing.cpp:1–122` and
//!    `ares/fc/apu/dmc.cpp:1–42`.
//! 7. `NESdev` community, [Open bus behavior](https://www.nesdev.org/wiki/Open_bus_behavior),
//!    [APU Status](https://www.nesdev.org/wiki/APU_Status) and
//!    [CPU Test Mode](https://www.nesdev.org/wiki/CPU_Test_Mode).
//! 8. Sour, [Mesen2 CPU bus handlers](https://github.com/SourMesen/Mesen2/tree/b9fa69ddc6d0a331fb103fdb5eef6904305703c2/Core/NES),
//!    `b9fa69ddc6d0a331fb103fdb5eef6904305703c2`,
//!    `Core/NES/NesMemoryManager.cpp:18–39,50–57,125–143,171–179`,
//!    `Core/NES/OpenBusHandler.h:8–19,27–45`, `Core/NES/APU/NesApu.cpp:74–145`.
//! 9. `NESdev` community, [MMC5](https://www.nesdev.org/wiki/MMC5), PPU port
//!    observation. Sour, Mesen2 `b9fa69ddc6d0a331fb103fdb5eef6904305703c2`,
//!    [MMC5 port routing](https://github.com/SourMesen/Mesen2/blob/b9fa69ddc6d0a331fb103fdb5eef6904305703c2/Core/NES/Mappers/Nintendo/MMC5.h#L339-L369),
//!    `Core/NES/Mappers/Nintendo/MMC5.h:339–369`.
//! 10. `NESdev` community, [Controller reading](https://www.nesdev.org/wiki/Controller_reading),
//!     [Standard controller](https://www.nesdev.org/wiki/NES_controller),
//!     [Input devices](https://www.nesdev.org/wiki/Input_devices) and
//!     [Controller port pinout](https://www.nesdev.org/wiki/Controller_port_pinout).
//! 11. `NESdev` community, [DMA](https://www.nesdev.org/wiki/DMA), including
//!     cycle traces, register conflicts and 2A07 OAM halt readback. Fiskbit,
//!     [CPU/APU notes](https://www.nesdev.org/wiki/User:Fiskbit), OUT and APU phase.
//! 12. Sour, [Mesen2 controller I/O](https://github.com/SourMesen/Mesen2/tree/b9fa69ddc6d0a331fb103fdb5eef6904305703c2/Core/NES),
//!     `b9fa69ddc6d0a331fb103fdb5eef6904305703c2`,
//!     `Core/NES/NesControlManager.cpp:196–213,238–276` and
//!     `Core/NES/Input/NesController.h:74–126`.
//! 13. 100thCoin, [AccuracyCoin diagnostics](https://github.com/100thCoin/AccuracyCoin/tree/1de8bbccff1487e16a247c1f03627b515823df7d),
//!     `1de8bbccff1487e16a247c1f03627b515823df7d`, `README.md:208–251,302–324,384–390,818–844`. bunnyboy et al., [DPCM generates extra $4016 read pulse](https://forums.nesdev.org/viewtopic.php?t=4116).
//! 14. Nintendo, [NES Control Deck instruction manual](https://www.retrogames.cz/manualy/konzole/NES_-_Manual.pdf#page=15),
//!     controller installation.
//! 15. `TopEmu` contributors, frozen [CPU specification](https://github.com/Tower-of-Power/topemu/blob/b18ff8101b370c829b2e396ca6a3cdda7ec67530/crates/top-6502/src/lib.rs),
//!     `crates/top-6502/src/lib.rs:45–71,366–457,665–830`,
//!     `crates/top-6502/src/bus.rs:43–106,177–286` and
//!     `crates/top-6502/src/cpu.rs:494–517,528–554,628–689`. See U-1402–U-1404.
//! 16. `NESdev` community, [PPU registers](https://www.nesdev.org/wiki/PPU_registers)
//!     and [PPU OAM](https://www.nesdev.org/wiki/PPU_OAM). Sour, Mesen2
//!     `b9fa69ddc6d0a331fb103fdb5eef6904305703c2`,
//!     [PPU ports and timing](https://github.com/SourMesen/Mesen2/blob/b9fa69ddc6d0a331fb103fdb5eef6904305703c2/Core/NES/NesPpu.cpp),
//!     `Core/NES/NesPpu.cpp:163–198,318–405,434–475,525–557,946–957,1335–1354,1498–1503`.
//! 17. Fiskbit and lidnariq, [PAL DMA behavior](https://forums.nesdev.org/viewtopic.php?t=25939),
//!     2025 logic traces and SYNC and /OE analysis.
//! 18. Eugene.S et al., [Dendy clones](https://forums.nesdev.org/viewtopic.php?t=5070),
//!     [UA6527P ÷16 report](https://forums.nesdev.org/viewtopic.php?p=283517),
//!     and [Dendy architecture and programming](https://dendy.migera.ru/files/dendy.pdf),
//!     controller port descriptions (PDF page 20).
//! 19. `NESdev` community, [CPU power up state](https://www.nesdev.org/wiki/CPU_power_up_state),
//!     [PPU power up state](https://www.nesdev.org/wiki/PPU_power_up_state),
//!     [IRQ](https://www.nesdev.org/wiki/IRQ) and blargg,
//!     [Power-up and reset measurements](https://forums.nesdev.org/viewtopic.php?p=5483),
//!     Fiskbit and rev, [frame counter write delay](https://forums.nesdev.org/viewtopic.php?t=26816).
//!     Sour, [Mesen2 settings](https://github.com/SourMesen/Mesen2/tree/b9fa69ddc6d0a331fb103fdb5eef6904305703c2/Core/Shared),
//!     `b9fa69ddc6d0a331fb103fdb5eef6904305703c2`,
//!     `Core/Shared/SettingTypes.h:638–659`, `Core/Shared/EmuSettings.cpp:558–576`
//!     and `Core/NES/NesConsole.cpp:648–652`.
//! 20. `TopEmu` contributors, NES regression manifest `corpus/testroms/nes.sha256:2–6,56–70,127–132`.
//!     blargg et al., [nes-test-roms](https://github.com/christopherpow/nes-test-roms/tree/95d8f621ae55cee0d09b91519a8989ae0e64753b),
//!     `95d8f621ae55cee0d09b91519a8989ae0e64753b`.
//!
//! # Provenance
//!
//! Stage 1 researcher gpt-6.2-sol, issue #508, M-NES epic #353. Research
//! used the pinned emulator sources as behavioral evidence. Zero original
//! vendor source exposure. The Stage 1 researcher may also implement this
//! component, using the spec and tests and copying no reference code.

mod apu_stub;
mod apu_view;
mod board;
mod board_view;
mod cheats;
mod debug;
mod dma;
mod ext;
mod fault_probe;
mod machine;
mod nrom;
mod ppu_regs;
mod ppu_view;
mod scheduler;
mod shutter;
mod state;

#[cfg(test)]
mod apu_tests;
#[cfg(test)]
mod discrete_tests;
#[cfg(test)]
mod dma_tests;
#[cfg(test)]
mod expmix_tests;
#[cfg(test)]
mod fme7_tests;
#[cfg(test)]
mod mmc1_tests;
#[cfg(test)]
mod mmc24_tests;
#[cfg(test)]
mod mmc3_tests;
#[cfg(test)]
mod mmc5_tests;
#[cfg(test)]
mod n163_tests;
#[cfg(test)]
mod pal_tests;
#[cfg(test)]
mod periph_tests;
#[cfg(test)]
mod ppu_tests;
#[cfg(test)]
mod seam_tests;
#[cfg(test)]
mod state_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tier2_ing022_tests;
#[cfg(test)]
mod tier2_mapper165_tests;
#[cfg(test)]
mod tier2_mapper167_tests;
#[cfg(test)]
mod tier2_mapper216_tests;
#[cfg(test)]
mod tier2_mapper519_tests;
#[cfg(test)]
mod tier2_maxi15_tests;
#[cfg(test)]
mod tier2_tests;
#[cfg(test)]
mod tier2_waixing_vrc4_tests;
#[cfg(test)]
mod vrc24_tests;
#[cfg(test)]
mod vrc6_tests;
#[cfg(test)]
mod vrc7_tests;
#[cfg(test)]
mod zapper_tests;

pub use top_apu::{
    ApuDebugSnapshot, ApuDmcView, ApuEnvelopeView, ApuFrameCounterView, ApuNoiseView, ApuPulseView,
    ApuStems, ApuTriangleView, ExpansionAudioRouting, NES_APU_SOURCE, NesApuRevision,
    NesMixerRevision, Resampler, mix_versioned,
};
pub use top_cart::nes::{
    NESC_CHUNK, NESC_VERSION, NesCartState,
    board::{AudioStrobe, CpuBusOp, CpuReadResult, NesBoardTrait},
    discrete::{DiscreteBoard, DiscreteConfig, DiscreteLoadError, DiscreteState, DiscreteVariant},
    fds::{FDS_BIOS_LEN, FDS_BIOS_SHA256, FdsBoard, FdsDiskEvent, FdsLoadError},
    fme7::{Fme7Board, Fme7Config, Fme7State, Sunsoft5bState},
    loader::{LoadError, ResolvedCartridge},
    mmc1::{Mmc1Board, Mmc1Config, Mmc1State, Mmc1Variant},
    mmc3::{Mmc3Board, Mmc3Config, Mmc3Revision, Mmc3State},
    mmc5::{
        Mmc5AudioState, Mmc5Board, Mmc5Config, Mmc5LoadError, Mmc5PulseState, Mmc5Revision,
        Mmc5State, mix_mmc5_audio,
    },
    mmc24::{Mmc24Board, Mmc24Config, Mmc24State, Mmc24Variant},
    n163::{N163AudioLevel, N163Board, N163Config, N163LoadError, N163State},
    tier2::{DatachState, JyCompanyState},
    vrc6::{
        VRC6_STEP_Q15, Vrc6Board, Vrc6Config, Vrc6LoadError, Vrc6PulseState, Vrc6SawState,
        Vrc6State, Vrc6Variant,
    },
    vrc7::{Vrc7Board, Vrc7Config, Vrc7LoadError, Vrc7State, Vrc7Variant},
    vrc24::{Vrc24Board, Vrc24Config, Vrc24State, Vrc24Variant},
};
pub use top_io::nes::{
    FOUR_SCORE_TURBO_NTSC_DOTS, FamilyTrainerState, FourScoreState, Hori4PlayersState, MatSide,
    MicInputMode, MultitapMode, NesExpansionDevice, NesPortDevice, PowerPadState, SnesMouseState,
    VAUS_CENTER_POS, VAUS_MAX_POS, VAUS_MIN_POS, VausState, ZAPPER_APERTURE_HEIGHT,
    ZAPPER_APERTURE_WIDTH, ZAPPER_DARK_THRESHOLD_MV, ZAPPER_DOTS_PER_LINE, ZapperState,
    ZapperTrigger, four_score_turbo_half_period_ticks, snes_mouse_magnitude, zapper_luminance_mv,
    zapper_persistence_dots, zapper_pixel_persistence_ticks, zapper_trigger_release_ticks,
};
pub use top_nes::cpu::RicohCpu;
use top_nes::{joy, profile, sunsoft5b, three_d_block, vrc7_audio, ym2413_audio};
pub use top_ppu::{
    DotClass, NesVideoEvidence, NesVideoMetadata, PpuRevision, carrier_phase_at_dot, nesv_digest,
};
pub use top_time::NesTimingProfile;

pub use apu_stub::ApuFrameState;
pub use apu_view::{
    NesApuSnapshot, NesDmcDmaSnapshot, NesExpansionAudioSample, NesExpansionAudioSnapshot,
    NesFdsAudioSnapshot, NesFdsEnvelopeView, NesMmc5AudioSnapshot, NesMmc5PcmView,
    NesMmc5PulseView, NesN163AudioSnapshot, NesN163ChannelView, NesSunsoft5bAudioSnapshot,
    NesSunsoft5bChannelView, NesVrc6AudioSnapshot, NesVrc6PulseView, NesVrc6SawView,
    NesVrc7AudioSnapshot, NesVrc7ChannelView,
};
pub use board::NesBoard;
pub use board_view::{
    NesBoardIrqState, NesBoardKind, NesBoardRegisters, NesBoardSnapshot, NesNametableSlot,
    NesPrgBacking, NesPrgWindow,
};
pub use debug::{
    NesDebugEvent, NesDebugHook, NesDebugState, NesDebugView, NesEditError, NesMemory,
    NesMemoryChange,
};
pub use dma::{
    DmaArbiter, DmaState, DmaStepOutcome, DmcRequestKind, DmcTransfer, NES_MASTER_CPU,
    NES_MASTER_DMC_DMA, NES_MASTER_OAM_DMA, ScriptedDmcAction, ScriptedDmcEvent,
    ScriptedDmcRequester, contiguous_controller_oe, next_dmc_addr,
};
pub use ext::{NesDebugExt, NesExt, NesStateExt};
pub use fault_probe::NesFaultProbe;
pub use machine::{NesMachine, NesPowerOnError, NesRasterPosition};
pub use nrom::{Mirroring, NromCart, NromLoadError, NromPrgRamPolicy};
pub use ppu_regs::PpuRegState;
pub use ppu_view::{NesChrBankMap, NesChrBankSelect, NesPpuSnapshot, physical_nametable_pages};
pub use scheduler::{NesFrameRun, NesFrameSteps, NesFrameWorkspace};
pub use state::{
    Core1Snapshot, Core1SnapshotError, NesBootMedia, NesContinuation, NesFileTools, NesHostEvent,
    NesHostEventError, NesSnapshotScalars,
};
pub use top_6502::{AccessKind as NesCpuAccess, Registers as NesCpuRegisters};
pub use top_io::{
    cassette::{CassetteKey, CassetteRate},
    nes_famibasic::FamilyBasicKey,
};
pub use top_nes::family_basic::{FamilyBasicState, NesTapeImage};
pub use top_nes::joy::{JoyButton, JoyPortsState};
pub use top_nes::nsf::{
    Nsf2FeatureMask, NsfBoardCadence, NsfBoardConfig, NsfBoardError, NsfExpansionMask,
    NsfExpansionSamples, NsfMixLevels, NsfPlayerBoard, NsfVrc7Chip, NsfVrc7Config,
};
pub use top_nes::profile::{NesConfig, NesConsoleProfile, PowerOnRamPattern};
pub use top_nes::sunsoft5b::{Sunsoft5bAudio, scale_sunsoft5b};
pub use top_nes::three_d_block::{NPIC_CHUNK, NPIC_VERSION, ThreeDBlockState};
pub use top_nes::vrc7_audio::{NVRC_CHUNK, NVRC_VERSION, Vrc7AudioState};
pub use top_nes::ym2413_audio::{NOPL_CHUNK, NOPL_VERSION, Ym2413AudioState};

/// Native NES / Famicom / Dendy family marker for [`crate::System`].
pub struct Nes;

/// The family's extension traits for [`crate::System`].
pub mod prelude {
    pub use super::{NesDebugExt, NesExt, NesStateExt};
}

mod owner {
    /// Capability for editing and running the NES machine.
    pub struct Key(());
    pub(super) const KEY: Key = Key(());
}

impl crate::MachineOwner for Nes {
    type Key = owner::Key;
}
