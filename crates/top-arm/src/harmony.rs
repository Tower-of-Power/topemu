// SPDX-License-Identifier: MPL-2.0
//! Harmony and Melody cartridge boards: how the ARM and the 6507 exchange data, how custom ARM
//! code is entered and left, and how ARM execution time is accounted on the 6507 timeline.
//!
//! **A2600-specific.** Depends on [`crate::armv4t`] (instruction and cycle counts) and
//! [`crate::lpc2103`] (memory costs). Protocol details of each scheme are in
//! [`crate::drivers`].
//!
//! # Used in
//!
//! Harmony and Melody (LPC2103 at 70 MHz) running DPC+, CDF, CDFJ and CDFJ+ \[1]\[4].
//! Stella calls the base class `CartridgeARM`; the schemes below it add only their hotspots
//! \[1]. ADR-0020 already requires ARM time to share the 6507 timeline "including wait
//! states" with no per-access rounding (clocks section).
//!
//! # Overview
//!
//! The 6507 cannot see flash. On the physical board the ARM watches the cartridge address
//! lines through GPIO and puts the byte for each read on the data lines within the bus
//! window; its resident **driver** is ARM-state code copied from flash to SRAM at start
//! \[3] (single-source, MAME comment `harmony_melody.cpp:44` and `:94-100`, and the
//! `AtariAge` notes it cites, not opened). Two layers of ARM code exist:
//!
//! ```text
//! driver (resident)   ARM state. Services the 6507 bus reads and the hotspot writes,
//!                     answers register reads, runs the data fetchers, switches banks,
//!                     feeds NOP and JMP while custom code runs, and exposes a small
//!                     function table to custom code.
//! custom code         Thumb state, compiled C. Started by a 6507 write to the CALLFUNCTION
//!                     hotspot. Reads and writes shared SRAM and returns by BX to an ARM-state
//!                     address (the driver).
//! ```
//!
//! # Contract: native driver, interpreted custom code
//!
//! All three references answer the 6507 **natively** in the host language, without
//! executing the resident driver, and interpret only the custom Thumb code \[1]\[2]\[3]
//! (consensus: Stella `CartDPCPlus.cxx`, `CartCDF.cxx`; Gopher2600 `dpcplus.go`, `cdf.go`;
//! MAME maps the cartridge image directly and runs no ARM program at all,
//! `harmony_melody.cpp:102-142`). The contract is the same: a native model of the driver
//! per scheme ([`crate::drivers`]) plus a Thumb interpreter for custom code. The cost is
//! that behaviours produced by the driver's instruction timing are not reproduced; the
//! two DPC+ driver variants called "jitter" and "stable" show such behaviour exists (U-1486).
//! Running the real driver (ARM-state code on the bus-polling loop) would need cycle-exact
//! bus modelling of the GPIO path and is **not** in scope (U-1461).
//!
//! # Entry and exit of custom code
//!
//! Registers are zero except SP, LR and PC, which the board sets; the program counter
//! register holds the entry plus 2 with bit 0 set (Thumb, pipeline) \[1]\[2]. Custom code
//! returns by a `BX` to an even (ARM-state) address, normally `BX LR` with LR still equal to
//! the entry base; both references end the run at that point \[1]\[2] (consensus, see
//! [`crate::armv4t`] note 3).
//!
//! ```text
//! scheme        LR (base)        PC (entry)        SP
//! DPC+          0x0000_0C00      base + 8          0x4000_1FFC
//! CDF, CDFJ     0x0000_0800      base + 8          0x4000_1FFC (Stella) | 0x4000_1FDC (Gopher2600)
//! CDFJ+         word at image    = base            word at image offset 0x17F4
//!               offset 0x17F8,
//!               bit 0 cleared
//! ```
//!
//! The first eight bytes at the base are a header skipped by the entry offset (DPC+, CDF,
//! CDFJ) \[1]\[2] (consensus; CDFJ+ has no header). SP for CDF/CDFJ differs by 0x20 between
//! the references (U-1492). A run is limited. Stella raises an error after 500,000
//! instructions and, outside its autodetect pass, treats it as fatal. Gopher2600 yields at
//! 20,000 cycles per MHz of clock (1,400,000 at 70 MHz); the DPC+ and CDF loops then resume
//! the ARM until the program ends, a hook stops it, or a tight infinite loop is seen,
//! which counts as the end \[1]\[2] (`Thumbulator.cxx:186-187`, `arm.go:52-55,876-885`,
//! `dpcplus.go:546-575`). The contract uses one instruction budget and reports a fault
//! when it is exhausted (U-1482).
//!
//! # Driver function table
//!
//! Custom code calls four helpers of the resident driver by branching to fixed flash
//! addresses; the references intercept them by the address of the `BX` and return to the
//! caller. The helpers exist only in the CDF family (DPC+ has none) \[1]\[2] (consensus on
//! addresses and effect):
//!
//! ```text
//! helper            CDF0 (original)   CDF1, CDFJ, CDFJ+   effect (voice = music channel, 0..2)
//! SetNote           0x0000_06E2       0x0000_0752         frequency[voice] := r3 (r2 = voice)
//! ResetWave         0x0000_06E6       0x0000_0756         counter[voice] := 0
//! GetWavePtr        0x0000_06EA       0x0000_075A         r2 := counter[voice]
//! SetWaveSize       0x0000_06EE       0x0000_075E         waveform shift[voice] := r3
//! ```
//!
//! Stella traps the `BX` four bytes past each address (pipeline) \[1]
//! (`Thumbulator.cxx:1581-1827`); Gopher2600 intercepts by address \[2]
//! (`cdf.go:604-690`). A voice number of 3 or more is an error in both. Their costs differ
//! (see note 6).
//!
//! # ARM time on the 6507 timeline
//!
//! ARM code takes real time, and on the board the 6507 waits for it. The references model
//! it three ways. All three run the whole custom program at the instant of the CALLFUNCTION
//! write and differ only in what they do with its cost.
//!
//! **Model Z (zero time).** Stella with its default (player) settings: no cycles are counted
//! and the 6507 does not stop, "ARM code runs in zero 6507 cycles" (code comment) \[1]
//! (`CartDPCPlus.cxx:226-230`, `CartCDF.cxx:185-190`, `CartARM.cxx:38-54`).
//!
//! **Model K (skip).** Stella with developer settings on (`dev.settings`): cycle counting is
//! enabled, the chip is an LPC2103 at 70 MHz in MAM mode 2, the count is multiplied by a
//! factor (default 1.05), by 1.10 more for IRQ-driven-audio calls (function 254 or 0xFE), and
//! divided by the chip-to-6507 clock ratio; the resulting 6507 cycles are added to the
//! system cycle count, so the 6507 does not execute during them \[1]
//! (`Settings.cxx:351-354`, `CartARM.cxx:38-85`, `Thumbulator.cxx:186-198,212-228`).
//! The ratio uses 1.19318, 1.182298 and 1.1875 MHz as the 6507 clock. ADR-0020 says
//! comparisons record all developer options, so Model K with those defaults is Stella's
//! reference timing configuration.
//!
//! **Model S (stall with NOP and JMP).** Gopher2600 with its defaults (70 MHz, regulator 1.0,
//! not immediate, `arm_preferences.go:138-146`). The cartridge consumes the program's cost
//! in ARM clocks at the ratio of the ARM clock to the 6507 clock, per 6507 cycle \[2]
//! (single-source, `callfn.go:64-175`, `dpcplus.go:784-830`, `arm.go:566-572`). During that
//! time every 6507 read in cartridge space returns the opcode `NOP` ($EA) on the first cycle
//! of each pair and a dummy $00 on the second; bank hotspots and register writes are ignored;
//! the 6507 walks forward through the address space. When the ARM clocks are used up, one more
//! NOP pair is sent, then the three bytes `JMP abs` ($4C, low, high) with the address of the
//! instruction after the CALLFUNCTION write (taken as the last ordinary read address plus
//! one). The 6507 resumes exactly where it would have continued, delayed by the ARM time
//! rounded up to whole NOPs, plus the JMP. Gopher2600's comments state the reason: the
//! ARM's end is unpredictable, so the driver cannot know in which cycle it will finish
//! \[2] (`callfn.go:41-58`).
//!
//! **Contract.** Stall the cartridge for the ARM time and put the NOP/JMP stream on the bus
//! (Model S). It is the only model whose bus cycles match the board's observable protocol, which
//! the ADR's bus observation rules need (`A12` and the cartridge see every cycle). Model K is
//! an allowed cheaper variant with the same duration and no bus cycles; Model Z is a
//! compatibility option equal to Stella's player default. All are deterministic functions
//! of the cartridge state and the call, with no host time. ADR-0020 requires ARM work to
//! share the timeline, so the default is Model S (U-1480).
//!
//! # Accounting arithmetic
//!
//! ADR-0020 fixes one colour clock at 45 scheduler ticks, one CPU cycle at 135 ticks, and the
//! ticks per second H per console (NTSC 161,079,525, PAL 159,610,272, SECAM 160,312,500).
//! The ARM clock is **p/q = 70,000,000 / 1 Hz**. Therefore:
//!
//! ```text
//! console   ARM clocks per 6507 cycle (exact)       scheduler ticks per ARM clock (exact)
//! NTSC      42,000,000 / 715,909   (= 58.66667)      6,443,181 / 2,800,000 (= 2.301136)
//! PAL       98,437,500 / 1,662,607 (= 59.20672)      4,987,821 / 2,187,500 (= 2.280147)
//! SECAM     1,120 / 19             (= 58.94737)      513 / 224             (= 2.290179)
//! ```
//!
//! Procedure for a call that costs A ARM clocks in total (a whole number: the integer model of
//! [`crate::lpc2103`] note 6, no per-access rounding):
//!
//! 1. Dispatch the call at the strobe tick of the CALLFUNCTION write (ADR-0020 timing rules).
//! 2. Add A to the cartridge's ARM-clock account. Convert ARM clocks to scheduler ticks as the
//!    ADR's p/q rule: `edges = (residue + d x p) / (H x q)`, remainder kept, over the elapsed
//!    ticks d. The stall lasts until the account is spent, observed at 6507 read boundaries.
//! 3. Model S then rounds up to the next NOP pair boundary and adds the JMP; the residue of the
//!    ARM-clock account is carried to the next call, never rounded away.
//! 4. Timers the custom code reads (T1TC in [`crate::lpc2103`] note 11) advance with the same
//!    account, plus the ARM clocks equivalent to 6507 time elapsed between calls, using the
//!    same exact ratio. Music and data-fetcher clocks (DPC+ 20 kHz, CDF 20 kHz) are driven
//!    from 6507 cycles and therefore keep running through a stall.
//!
//! # Behaviour and quirks
//!
//! 1. **Run to completion is observably equivalent to interleaving for the stalled 6507.**
//!    During the stall the 6507 reads only NOPs and cannot read or write cartridge
//!    registers; the ARM sees no 6507 state (only its own timer). Executing the program
//!    entirely at the strobe and revealing the effects at the end is therefore
//!    indistinguishable from a cycle-interleaved run, except for effects that act while the
//!    ARM runs: timer reads (note 4), the IRQ-driven audio update (note 5), and Model Z,
//!    where the 6507 runs on \[1] (inferred from the references' structure).
//! 2. **Bank hotspots and register writes during a stall** are ignored in Model S; the
//!    NOP stream's address walk cannot trigger a bank switch \[2] (single-source,
//!    `dpcplus.go:358-363`, `cdf.go:204-208,328-333`). Reads and writes outside cartridge
//!    space (TIA, RIOT) are unaffected.
//! 3. **Nested calls.** A second CALLFUNCTION written during a stall is ignored in Model S;
//!    in Model Z the second call runs immediately and its cost is added to the cycle count
//!    \[1]\[2]. Hardware behaviour is not documented here (U-1482).
//! 4. **Timer reads inside custom code** see ARM clocks, not 6507 cycles: both references scale
//!    by the chip clock to the 6507 clock ratio (note 11 of [`crate::lpc2103`]).
//! 5. **IRQ-driven audio calls.** Function values 254 (DPC+) and 0xFE (CDF family) request that
//!    the driver also update the audio output at its sample rate from an interrupt while the
//!    ARM runs. Both references treat them like the plain call; Stella adds 10 percent to
//!    the cost, Gopher2600 adds nothing \[1]\[2] (`CartDPCPlus.cxx:226-230`, `dpcplus.go:546-548`).
//!    The per-sample AUDV writes during the stall are not modelled (U-1483).
//! 6. **Driver helper costs** (CDF family). Gopher2600 charges the helper in extra ARM cycles:
//!    `SetNote` 13, `ResetWave` 16, `GetWavePtr` 16, `SetWaveSize` 31. Stella's developer mode, for
//!    CDF1/CDFJ/CDFJ+ only, charges `FC+1`, then 6, 6+FC+2, 6+FC+2 or 18+3FC+2, then the return
//!    stub `2+FC+2`: at FC = 4 that is 19, 25, 25 and 45 \[1]\[2]
//!    (`Thumbulator.cxx:1757-1790`, `cdf.go:604-690`). CDF0 charges nothing in Stella. The
//!    contract adopts Stella's formulas for CDF1, CDFJ and CDFJ+. CDF0 uses the same formulas
//!    although Stella charges it nothing, because its helpers sit at the same driver calls
//!    and Gopher2600 charges them (single-source; flagged for measurement, U-1481).
//! 7. **Call cost is deterministic.** The same program, the same inputs and the same MAM state
//!    give the same A; MAM buffer contents (line addresses) are state of the cartridge
//!    and are saved with it, as are the ARM clock residue and the stall remainder.
//!
//! # Known unknowns
//!
//! - U-1480: whether the board stalls with NOP and JMP exactly as Model S does, and the
//!   quantisation of the stall.
//! - U-1481: calibration of ARM cost (Stella's 1.05 and 1.10 factors, helper costs).
//! - U-1482: run granularity, nested calls and 6507 access during a stall.
//! - U-1483: IRQ-driven audio calls.
//!
//! # References
//!
//! 1. Stella `d3b63f664e7a9ea77f19bd7d568ac2fef88d0137`, `src/emucore/CartARM.cxx`,
//!    `CartDPCPlus.cxx`, `CartCDF.cxx`, `Thumbulator.cxx`.
//! 2. Gopher2600 `ad4c8d52bc797dff10d2a2c8e95a0de679235fa2`,
//!    `hardware/memory/cartridge/{arm,dpcplus,cdf}/`, in particular
//!    `arm/callfn/callfn.go`.
//! 3. MAME `c94e98df8fa5e863db1cd7eca379200a96936d6a`, `src/devices/bus/vcs/harmony_melody.cpp`
//!    (device description and memory layout comments; no ARM program is run).
//! 4. Darrell Spice Jr., DPC+ design notes on `AtariAge` (blog entries 11811, 11883, 11903,
//!    11935, 11964, 11988), as listed in \[3]. Not opened.
