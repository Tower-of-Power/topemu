// SPDX-License-Identifier: MPL-2.0
//! Capcom Cx4 — Hitachi HG51B169 (also catalogued as HG51BS169).
//!
//! # Used in
//!
//! Super NES / Super Famicom, two retail titles. Japan and North America
//! use NTSC console timing, and Europe uses PAL. Both boards have an
//! independent nominal 20 MHz Cx4 oscillator and no battery SRAM.
//! The PCB surveys and software inventories agree on the following
//! populations (consensus) \[2]\[4]\[5]\[6].
//!
//! ```text
//! Title (Japan)              PCB           Program ROM       Mask ROM population
//! Mega Man X2 (Rockman X2)   SHVC-2DC0N-01  12 Mbit (1.5 MiB)  8 Mbit + 4 Mbit
//! Mega Man X3 (Rockman X3)   SHVC-1DC0N-01  16 Mbit (2 MiB)    one 16 Mbit
//! ```
//!
//! Both use the same LoROM-style 32 KiB bank windows and Cx4 apertures.
//! X2 has a non-power-of-two PRG population and a second ROM select;
//! X3 fills the 2 MiB decode with one chip. See note 7 for the X2
//! padding divergence. The $7F52 latch has no remapping effect
//! in the reference contract (U-3034) \[1]\[2]\[3]\[4]\[6]\[9].
//!
//! # Overview
//!
//! The Cx4 runs 16-bit cartridge-ROM instructions on a 24-bit datapath.
//! It provides 3 KiB of shared volatile data RAM, two 256-word instruction
//! cache pages, an eight-entry return stack, byte DMA, and an IRQ output
//! to the S-CPU. The games use its DSP programs for wireframe geometry,
//! sprite transformations and sprite-table work. Results become visible
//! in RAM and shared registers. The Cx4 has no video output (consensus)
//! \[1]\[2]\[3]\[6]\[7]\[8].
//!
//! A Cx4 cycle in the reference model is 50 ns nominal. The oscillator
//! is independent of the S-CPU master clock and of the PAL/NTSC choice.
//! Cache refills, external byte accesses and DMA add waits to the
//! instruction model below. Internal divisors and those timings remain
//! unmeasured here (U-3030) \[1]\[2]\[3]\[6]\[8].
//!
//! # Register / port map
//!
//! Host banks $00–3F and $80–BF decode the following offsets. Multi-byte
//! fields are low byte first and individual byte writes preserve the
//! other lanes. The $6000–6FFF aperture mirrors $7000–7FFF. The table
//! gives the Mesen2 read and write contract, including the status
//! aliases on which ares and bsnes differ \[1]\[2]\[3].
//!
//! ```text
//! Offset       Read                           Write
//! 7000–7BFF    3 KiB shared data RAM          Shared data RAM
//! 7C00–7F3F    $00                            Ignored
//! 7F40–7F42    DMA source, 24 bits            Set DMA source
//! 7F43–7F44    DMA length, 16 bits, bytes     Set DMA length
//! 7F45–7F47    DMA destination, 24 bits       Set destination; high byte starts DMA if halted
//! 7F48         Physical cache page, bit 0     Select page; force preload if halted
//! 7F49–7F4B    24-bit program ROM base        Set cache fetch base
//! 7F4C         Page locks, bits 0 and 1       Set page 0 / page 1 replacement locks
//! 7F4D–7F4E    Start page, 15 bits             Set start/preload page; ignore bit 7 of high byte
//! 7F4F         Start word index               Set index; if halted, start at latched page:index
//! 7F50         RAM wait bits 2:0, ROM 6:4     Set waits; bits 3 and 7 ignored
//! 7F51         IRQ disable, bit 0              Set mask; 1 also clears IRQ latch and S-CPU line
//! 7F52         Single-ROM latch, bit 0        Set latch; no bank-switch side effect in Mesen2
//! 7F53         Status                         Halt and clear DMA fault lock
//! 7F54         Status                         Ignored
//! 7F55–7F5C    Status                         Suspend indefinitely, then 32..224 cycles in steps of 32
//! 7F5D         Status                         Cancel suspend
//! 7F5E         Status                         Clear Cx4 IRQ latch; S-CPU line remains asserted
//! 7F5F         Status                         Ignored
//! 7F60–7F7F    32 vector bytes                Set vector bytes
//! 7F80–7FAF    16 packed 24-bit GPRs           Write addressed byte lane
//! 7FB0–7FBF    $00                            Ignored
//! 7FC0–7FEF    GPR mirror                     GPR mirror
//! 7FF0–7FFF    $00                            Ignored
//! ```
//!
//! Status bits 0/1/6/7 are suspended, IRQ latch, running and busy.
//! All other bits read zero. Busy covers a cache fill, active DMA or a
//! pending external bus wait. Running covers busy or an unhalted core.
//! An instruction-cache hit can therefore run with bit 6 high and bit 7
//! low. Neither status reads nor a suspend write acknowledge IRQ.
//! Start page/index and the cache selector are separate from the live
//! instruction position. See notes 5–8 \[1]\[2]\[3].
//!
//! # Behaviour and quirks
//!
//! 1. **Instruction fields and operand selectors (consensus with noted
//!    divergences).** The fetched word is little-endian. Bits 15:10
//!    select a family, 9:8 select a subform, and 7:0 generally hold a
//!    zero-extended immediate or a register selector (low seven bits).
//!    Below, each hexadecimal family base names a 1,024-word range.
//!    For paired ALU/compare/shift forms the first selects a register
//!    and the second an immediate. Table behavior follows Mesen2 \[1]\[2]\[6].
//!
//!    ```text
//!    Family base(s)          Operation
//!    0000                    NOP
//!    0800/0C00/1000/1400/1800 Jump always / Z / C / N / V set
//!    1C00                    Wait for external byte transfer
//!    2400                    Skip one word on selected flag value
//!    2800/2C00/3000/3400/3800 Call always / Z / C / N / V set
//!    3C00                    Return
//!    4000                    Increment external address modulo 2^24
//!    4800/4C00, 5000/5400    Reverse compare, compare
//!    5800                    Sign-extend A's low byte (subform 1) or word (2)
//!    6000/6400               Load from selector / immediate into A, external
//!                            data, external address, or page buffer (subform 0..3)
//!    6800/6C00               Read internal RAM byte at A / data pointer + immediate
//!    7000/7400               Read internal ROM word indexed by A / low 10 opcode bits
//!    7C00                    Load low / high byte of page buffer (subform 0 / 1)
//!    8000/8400               Add
//!    8800/8C00, 9000/9400    Reverse subtract, subtract
//!    9800/9C00               Signed multiply
//!    A000/A400, A800/AC00    XNOR, XOR
//!    B000/B400, B800/BC00    AND, OR
//!    C000/C400, C800/CC00    Logical right, arithmetic right
//!    D000/D400, D800/DC00    Rotate right, logical left
//!    E000                    Store A / external data to selector (subform 0 / 1)
//!    E800/EC00               Write internal RAM byte at A / data pointer + immediate
//!    F000                    Exchange A with GPR selected by bits 3:0
//!    FC00                    Halt
//!    ```
//!
//!    Selectors $00/$01/$02 are A (read only through this selector) and
//!    the high/low product halves. $03/$08/$0C expose external data,
//!    the internal data-ROM latch and the packed three-byte RAM latch.
//!    $13/$1C/$20/$28 select the external address, data pointer,
//!    live word index and 15-bit page buffer. $2E/$2F initiate a
//!    timed external read or write, according to operand direction.
//!    $60–6F and $70–7F address the same sixteen GPRs. The read-only
//!    hardwired selectors $50–5F give, in order, the following values
//!    (operand constants, independent of the internal ROM) \[1]\[2]\[6].
//!
//!    ```text
//!    000000 FFFFFF 00FF00 FF0000 00FFFF FFFF00 800000 7FFFFF
//!    008000 007FFF FF7FFF FFFF7F 010000 FEFFFF 000100 00FEFF
//!    ```
//!
//!    Unassigned selectors read zero and ignore writes. Families $0400,
//!    $2000, $4400, $5C00, $7800, $E400, $F400 and $F800 are inert in
//!    Mesen2, as are unused lane/load/store subforms. ares clears A,
//!    the page buffer, RAM latch and data pointer for $F800. ares takes
//!    the far indicator from bit 9 alone and uses only the low four
//!    operand bits of the register-source page-buffer load. Use Mesen2's
//!    inert $F800, nonzero far subform and full seven-bit source
//!    selector (single-source (Mesen2), U-3033) \[1]\[2]\[6].
//!
//! 2. **ALU, shifts and internal RAM.** A and all GPR results truncate
//!    to 24 bits. The signed 24 × 24 product is 48 bits and is visible
//!    as two independent 24-bit halves. Multiply consumes one modeled
//!    instruction cycle and leaves flags alone. Logical operations,
//!    sign-extend and barrel shifts update Z and N only. Shift/rotate
//!    count uses the lowest five bits. Counts 24–31 keep A and still
//!    update Z/N in Mesen2. ares applies the shift at 24. Arithmetic
//!    right uses bit 23 for sign fill and rotate uses the 24-bit lane
//!    (consensus except count 24) \[1]\[2]\[6].
//!
//!    Add, subtract and compare update N/Z/C/V. For these and the
//!    binary logical operations, subform 0/1/2/3 first shifts A left
//!    by 0/1/8/16. Compare is subtraction with flags only. Reverse
//!    forms exchange the minuend and subtrahend. In Mesen2 the shifted
//!    input retains up to 32 bits for arithmetic. Wrapping 32-bit
//!    add sets carry when its unsigned result exceeds $FFFFFF and
//!    tests zero on the 24-bit result. Subtract sets carry when its
//!    wrapped 32-bit difference is nonnegative as signed and tests
//!    zero on the whole difference. Both take N from result bit 23
//!    and set V when the inputs agree at bit 23 and the result differs
//!    from the first input there. ares truncates arithmetic inputs
//!    before flag calculation (single-source (Mesen2) for the divergence,
//!    U-3033) \[1]\[2]\[6].
//!
//!    Internal RAM transfers move one lane of the 24-bit RAM latch
//!    per opcode (subform 0..2, low to high). The 12-bit address
//!    comes from A or data pointer + immediate. Internally $C00–FFF
//!    folds onto $800–BFF; host holes remain holes (consensus)
//!    \[1]\[2]\[3].
//!
//! 3. **Data ROM and admission.** The 3 KiB mask ROM is 1,024 packed
//!    24-bit lookup words. Word n takes bytes 3n through 3n+2 in
//!    low, middle, high order. Lookup takes the low ten bits of A
//!    or an immediate and puts a whole word in the data-ROM latch.
//!    The tables cover reciprocals, square roots and first-quadrant
//!    trigonometry. HG51B169 instructions come from game PRG.
//!    The mask ROM has no S-CPU memory window or instruction role
//!    (consensus) \[1]\[2]\[3]\[6]\[7].
//!
//!    `TopEmu` contract (D6): resolve the user-supplied `snes-cx4-data`
//!    role before construction. Require exactly 3,072 bytes and the
//!    canonical digests below. These values match the inventory and
//!    were checked against the existing ares firmware file by size
//!    and digest only. MAME's software list independently matches the
//!    SHA-1. Missing, mismatched and ambiguous roles produce typed
//!    diagnostics before device creation. There is no built-in table,
//!    derived table, zero fill or HLE fallback. Mesen2 embeds its
//!    lookup words, bsnes v115 offers an embedded fallback and an HLE
//!    switch. MAME 0.289 treats the start write as a command, copies
//!    DMA synchronously and omits the shared-RAM alias at $7000.
//!    Its board and firmware metadata remain evidence for admission.
//!    D6 requires the dumped data role and instruction-level execution
//!    \[1]\[2]\[3]\[4]\[9].
//!
//!    ```text
//!    SHA-1    a002f4efba42775a31185d443f3ed1790b0e949a
//!    SHA-256  ae8d4d1961b93421ff00b3caa1d0f0ce7783e749772a3369c36b3dbf0d37ef18
//!    ```
//!
//! 4. **Control flow.** The live PC pairs a 15-bit logical page with
//!    an 8-bit word index. Fetch advances the index before execution,
//!    so calls save the advanced page:index. Jumps/calls take an absolute
//!    word index and use the current logical page for subform 0 or the
//!    page buffer for any nonzero subform. Return restores both fields
//!    from the eight-entry stack. Mesen2 wraps the stack position on
//!    push and pull. ares shifts entries and fills a vacated bottom
//!    entry with zero (single-source (Mesen2) for overflow/underflow).
//!    SKIP matches V/C/Z/N selected by bits 9:8 against bit 0. A match
//!    advances past one instruction with page-wrap effects and no
//!    effects from the skipped opcode. The modeled loop idiom combines
//!    compare or subtract with skip and a backward jump. There is no
//!    modeled dedicated loop counter (consensus) \[1]\[2]\[3]\[6].
//!
//! 5. **Program cache.** Each physical page holds 256 little-endian
//!    instruction words, tagged with the 24-bit cartridge-bus byte
//!    address of its first word. The lookup address is program ROM base
//!    plus 512 times the logical page, modulo 2^24. Check the selected
//!    page first and then the other; locks permit hits but block
//!    miss replacement. On a miss prefer the other page, then the
//!    original if the other is locked. Two locked pages with no hit
//!    halt the core. An explicit halted $7F48 write forces a refill into
//!    the selected page from the host start page, even on a hit or lock,
//!    with the new tag visible on fill completion. ares and bsnes
//!    apply the normal lookup/replacement path to this write.
//!    An index wrap while on physical page 0 requests page 1 and
//!    transfers the page buffer to the live logical page if page 1 is
//!    unlocked. Normal tag lookup can still select the other page.
//!    Wrapping while on page 1, or switching with page 1 locked, halts.
//!    These wrap actions precede the final fetched word's effects.
//!    A jump to index zero by itself does not cause a wrap. Follow the
//!    Mesen2 fill/lock baseline (U-3032) \[1]\[2]\[3].
//!
//! 6. **Cycles, DMA and external bus.** Base opcode cost is one cycle,
//!    plus two for taken jump/call or return and one for a taken skip.
//!    ROM and cartridge save-RAM traffic for refill and DMA uses 1 +
//!    respective wait field per byte. Other mapped targets cost one
//!    per byte. At reset both waits are 3 in Mesen2, giving 2,048
//!    cycles to fill a 512-byte page wholly in PRG ROM. ares and bsnes
//!    charge one wait per word during refill. Mesen2 reads the cache
//!    bytes in low/high order, charging each byte after its read.
//!    DMA charges the source wait before reading and the destination
//!    wait before writing each byte. It advances both 24-bit addresses
//!    modulo 2^24 and clears busy after the last byte, with zero length
//!    copying nothing. In Mesen2 an unmapped endpoint, ROM destination,
//!    or two endpoints of the same memory kind fault before that byte.
//!    Earlier bytes remain written. The fault clears DMA activity,
//!    locks execution and requires a $7F53 write to unlock. ares and
//!    bsnes explicitly fault on ROM-to-ROM and save-RAM-to-save-RAM
//!    and leave DMA enable set when faulting. Cartridge DMA uses the
//!    Cx4 bus, including shared RAM, independently of S-CPU DMA.
//!    Adopt Mesen2 for the divergences (U-3030/U-3032) \[1]\[2]\[3].
//!
//!    External byte instructions latch the external address via
//!    selector $2E (ROM wait) or $2F (RAM wait). A read selector
//!    immediately supplies zero and delivers the byte to external data
//!    on expiry. A write commits the then-current low byte of external
//!    data on expiry. Mesen2 starts these waits at the field value and
//!    charges the issuing instruction's base cycle afterwards. WAIT
//!    drains the remainder before its base cycle. ares and bsnes charge
//!    the base cycle before opcode effects and schedule the bus wait as
//!    one plus the field. Exact silicon phasing is U-3030. Advance
//!    on emulated time, retain fractional oscillator phase against
//!    S-CPU master time and retain pending work across cuts. Observe
//!    status, IRQ and RAM at their ordered guest-visible boundaries.
//!    Reference priority is fault lock, suspend, active cache fill,
//!    active DMA, halted idle, instruction execution. Pending external
//!    waits can drain as cycles elapse even while suspended or halted
//!    (Mesen2 baseline / `TopEmu` deterministic scheduling contract)
//!    \[1]\[2]\[3]\[9].
//!
//! 7. **Host ROM arbitration and gaps (single-source (Mesen2)).** At
//!    $00:8000–FFFF the implementation baseline reads `LoROM` PRG
//!    while idle, while executing on cache hits, and while bit 7 is
//!    high. In particular $00:FFC0–FFFF still reads PRG even when
//!    different values are present at $7F40–7F7F. Mesen2 maps PRG
//!    directly and flags arbitration as unfinished. ares/bsnes use
//!    ordinary PRG while idle and switch host ROM reads to open bus
//!    while busy, with $00:FFC0–FFFF (and $80 mirror) then exposing
//!    $7F40–7F7F. That makes $00:FFE0–FFFF read vector bytes whose
//!    ordinary home is $7F60–7F7F. Fullsnes describes the vector
//!    possibility without settling the takeover edge. Record hardware
//!    gating and open bus under U-3031. The Mesen2 strict board option
//!    maps upper halves of $00–3F and $80–BF only, matching the ares
//!    retail board entries. Its default relaxed map extends upper-half
//!    PRG into $40–7D and $C0–FF from the S-CPU view. Use the named
//!    strict retail windows in this spec. X3 fills banks $00–3F
//!    directly. X2 PRG occupies banks $00–2F; in banks $30–3F the
//!    Mesen2 padding repeats the first 4 KiB of the second mask ROM
//!    at every 4 KiB boundary. ares/bsnes mirror the whole 512 KiB
//!    tail there. Use the Mesen2 padding for this comparison contract
//!    pending board evidence (U-3034). Cx4 holes return zero in the
//!    reference and neither retail board supplies save storage
//!    \[1]\[2]\[3]\[5]\[6]\[9].
//!
//! 8. **Halt, suspend and interrupts.** Reset starts halted with the
//!    single-ROM bit set, IRQ enabled, zero status and $33 wait
//!    readback in Mesen2. Halt from execution can raise both the IRQ
//!    latch and the S-CPU line when enabled. The $7F53 recovery write
//!    forces halt without raising this completion IRQ. $7F55–7F5C
//!    pause execution and cache/DMA progress for the selected duration;
//!    $7F5D resumes. $7F5E clears only the Cx4 IRQ latch; setting bit
//!    0 of $7F51 also deasserts the host line. Mesen2 gives the same
//!    status at every offset $7F53–7F5F, including $7F58 and $7F5A,
//!    for which ares and bsnes give zero. IRQ edge races and reset
//!    details need hardware confirmation (U-3034) \[1]\[2]\[3].
//!
//! # Known unknowns
//!
//! - [U-3030](../../../../../docs/unknowns/U-3030-cx4-cycle-timing.md) — Silicon cycle costs and bus/IRQ transition timing.
//! - [U-3031](../../../../../docs/unknowns/U-3031-cx4-rom-arbitration.md) — Host ROM ownership, vector overlay and open bus.
//! - [U-3032](../../../../../docs/unknowns/U-3032-cx4-cache-dma-interlocks.md) — Forced fills, locks and DMA interlocks.
//! - [U-3033](../../../../../docs/unknowns/U-3033-cx4-opcode-edge-cases.md) — Reserved encodings, arithmetic boundaries and stack wrap.
//! - [U-3034](../../../../../docs/unknowns/U-3034-cx4-board-latches.md) — Dual-ROM select, reset values and IRQ acknowledgement edges.
//!
//! # References
//!
//! 1. `SourMesen`, Mesen2 [pinned source](https://github.com/SourMesen/Mesen2/tree/20ba206cef5ba207c21203176d02cb9f43dda9fb).
//!    Under `Core/SNES/Coprocessors/CX4/`, `Cx4.cpp:14–61,63–215,217–284,286–436,438–494`
//!    and `Cx4.Instructions.cpp:7–99,102–223,234–365,367–545,548–649,652–653`.
//!    `Core/SNES/BaseCartridge.cpp:418–439` and `Core/SNES/MemoryMappings.cpp:6–25` for PRG padding;
//!    `Core/Shared/SettingTypes.h:574–598` for SNES option defaults.
//! 2. ares [pinned source](https://github.com/ares-emulator/ares/tree/f14ca4059b788e1f8e57ccafa98d70b0bdfcb558).
//!    Under `ares/component/processor/hg51b/`, `hg51b.cpp:20–124`,
//!    `instruction.cpp:11–357,360–631`, `instructions.cpp:1–115,143–220,232–269,287–340`,
//!    `registers.cpp:1–106`. Also `ares/sfc/coprocessor/hitachidsp/memory.cpp:26–51,88–273`,
//!    `ares/sfc/cartridge/load.cpp:330–369`, `mia/Database/Super Famicom Boards.bml:260–270,452–462`,
//!    `mia/Database/Super Famicom.bml:2837–2891,10809–10863` and digest-only
//!    verification of `mia/Firmware/Super Famicom/cx4.rom`.
//! 3. Near, [bsnes v115](https://github.com/bsnes-emu/bsnes/tree/v115),
//!    commit `8e80d2f8a43e34a82931e25143b279e5fbcfaedc`.
//!    `bsnes/processor/hg51b/hg51b.cpp:19–124`,
//!    `bsnes/sfc/coprocessor/hitachidsp/memory.cpp:26–51,88–265`,
//!    `bsnes/sfc/coprocessor/hitachidsp/hitachidsp.cpp:22–41`,
//!    `bsnes/sfc/cartridge/load.cpp:405–453`. Comparison uses the LLE path.
//! 4. MAME [0.289](https://github.com/mamedev/mame/tree/mame0289).
//!    `hash/snes.xml:22660–22712,49791–49855` for retail boards, PRG sizes and firmware SHA-1.
//!    `src/devices/bus/snes/snes_carts.cpp:30–34`,
//!    `src/devices/bus/snes/snes_slot.cpp:614–615,818–824,973–977`,
//!    `src/mame/nintendo/snes.cpp:128–146,199–203,1198–1202` and
//!    `src/mame/nintendo/snescx4.cpp:102–153,212–223` for the LoROM/command-level model.
//! 5. Snes Central physical PCB survey, [Mega Man X2](https://snescentral.com/article.php?id=0471)
//!    and [Mega Man X3](https://snescentral.com/article.php?id=0054).
//! 6. Martin Korth (nocash), [Fullsnes](https://patrickjohnston.org/ASM/ROM%20data/snestek.htm),
//!    Capcom Cx4 board, I/O and opcode sections, lines 4620–4812 in the
//!    mirror's text view. Unconfirmed reverse-engineering reports have no
//!    hardware-measured status here.
//! 7. Super Famicom Development Wiki, [Capcom Cx4](https://wiki.superfamicom.org/capcom-cx4-hitachi-hg51b169),
//!    interface, memory layout and data-ROM table ranges. Its report of
//!    two equivalent page/base combinations comes from a flash-programmer
//!    experiment on X2. An opening description conflates data words and
//!    instruction words. Use the separate memory-layout entries.
//! 8. jsgroth, [SNES Coprocessors: Cx4](https://jsgroth.dev/blog/posts/snes-coprocessors-part-3/),
//!    low-level emulation, timings and controller-2 self-test description.
//! 9. `TopEmu` [epic #651](https://github.com/Tower-of-Power/topemu/issues/651),
//!    D4/D6/D8; `corpus/firmware/snes-inventory.toml:157–165`;
//!    `crates/top-cart/src/snes/mod.rs:245,255–260,285–295`.
//!
//! Stage 1 author: gpt-6.2-sol. This was source and PCB-metadata research.
//! Mesen2 baseline uses stock clocks and strict board decoding. Future
//! deterministic captures must record the region and standard controllers,
//! use zero-filled RAM and empty initial saved data, and disable cheats,
//! overclocking and run-ahead. There were no emulator runs, hardware traces
//! or snes9x observations in this pass. snes9x remains black-box only.
//! No vendor source was consulted and no firmware contents were reproduced.
//! The Stage 1 author may not implement #928.
//!
//! # Fixture list
//!
//! - **Shared RAM and register lanes.** Write distinct signatures to both
//!   host mirrors and confirm the same 3 KiB contents. Transfer all three
//!   latch lanes from the DSP, checking the $C00–FFF internal fold and
//!   zero host holes. Check every GPR's low/mid/high order in both windows.
//! - **Arithmetic and branch flags.** Publish result/flag signatures for
//!   $FFFFFF + 1 (A = 0, C/Z set), $7FFFFF + 1 (A = $800000, N/V set),
//!   $000000 − 1 (A = $FFFFFF, C clear, N set), and signed −2 × 3
//!   (product $FFFFFFFFFFFA). Check shifts of $800001 by 0, 1, 23, 24,
//!   25 and 32. In Mesen2, shift by 24 preserves A and by 32 aliases 0.
//!   Check shift/compare flags and flag-preserving moves separately.
//! - **Control flow.** Use subtract/skip/backward jump to count exactly
//!   three iterations from 3. Check skipped writes, near and far calls
//!   and restoration of page:index across a nested return. Exercise
//!   index $FF and both physical pages to distinguish wrap from a
//!   direct jump to index zero. Check the Mesen2 stack wrap and reserved
//!   $F800 signature separately from ordinary call/return.
//! - **Data ROM role.** Read selected indices using immediate and A,
//!   including an A with nonzero bits above bit 9. Compare matching
//!   24-bit latches against independently unpacked user firmware.
//!   A synthetic three-lane packing fixture checks byte order outside
//!   device admission. Missing, wrong-sized and one-bit-changed roles
//!   each fail with the appropriate typed diagnostic before execution.
//! - **Cache and memory timing.** Use distinct program signatures for
//!   both pages and for a miss. Observe 512 ordered byte reads and a
//!   2,048-cycle fill at reset ROM wait. A tag hit transfers no bytes.
//!   Check forced preload of a locked page, then a different-tag
//!   execution miss with both pages locked. The latter halts.
//! - **DMA and external byte waits.** At ROM wait 3, a four-byte ROM
//!   transfer to internal RAM costs 20 chip cycles and copies exactly
//!   the four source bytes. Check status and the advancing prefix on
//!   intermediate cuts. Zero length has no writes. A ROM destination
//!   locks until $7F53; a valid transfer after recovery succeeds.
//!   Read one ROM byte with $2E, increment the address before WAIT,
//!   and confirm the latched address supplied the byte.
//! - **Host arbitration and IRQ.** Poll status during refill, execution,
//!   suspend and halt. A $7F56 pause lasts 32 chip cycles. Set distinct
//!   PRG and shadow vectors and read PRG and $00:FFEA both while busy
//!   and idle; both reads use PRG in the selected contract. Halt with
//!   IRQ enabled, clear the device latch via $7F5E and observe the
//!   asserted line until writing 1 to $7F51. Resume from a mid-transfer
//!   cut and compare the ordered effects and final bytes.
//! - **Retail validation.** With separately provided, hash-identified
//!   PRG for each board and the verified data role, boot the built-in
//!   controller-2 B self-test and expect a pass. Log region and board
//!   selection, then sample a wireframe or sprite effect in each title.
//!   This supplements the project-authored probes with smoke coverage
//!   and supplies no retail assets to the test tree.
//! - **Retail board decode.** Feed address-labelled synthetic PRG at
//!   both retail sizes. Check $20:8000, $2F:FFFF and $30:8000 on both
//!   boards and their high-bank mirrors. On the X2 profile $30:9000
//!   repeats $20:8000 in the Mesen2 contract. On X3 they are different
//!   locations. Write $7F52 and compare the PRG reads again.

use alloc::{boxed::Box, vec, vec::Vec};
use sha1::Sha1;
use sha2::{Digest, Sha256};
use top_cart::snes::{
    CANONICAL_CX4_DATA, CX4_DATA_ROM_BYTES, CX4_DATA_ROM_WORDS, CX4_PRAM_BYTES, CX4_RAM_BYTES,
    Cx4BoardSpec, Cx4FirmwareError, Cx4FirmwareInput, Cx4FirmwareSpec, VerifiedCx4Firmware,
    pack_data_rom_word, unpack_data_rom_word, verify_cx4_firmware_with_hasher,
};
use top_hg51b::{Bus as Hg51bBus, BusKind, Core, CycleResult, ReadBus as Hg51bReadBus};
use top_state::{MemBlock, MemClass, MemId, pod_struct};
use top_time::{DomainId, Time};

use crate::snes::{Board, cart::mirror};

/// Pre-allocated volatile Data RAM block ID for Cx4 (3 KiB shared data RAM).
pub const CX4_RAM_MEM_ID: MemId = MemId {
    path: [0; 4],
    key: 16,
};

/// Pre-allocated volatile Program Cache RAM block ID for Cx4 (2 × 256 words = 1 KiB).
pub const CX4_PRAM_MEM_ID: MemId = MemId {
    path: [0; 4],
    key: 17,
};

/// Exact reduced rational ratio `(num, den)` converting elapsed SNES master clocks
/// to nominal 20 MHz Cx4 oscillator cycles (`floor(dt * num / den)`).
///
/// - NTSC: `20_000_000 / (236_250_000 / 11) = 176 / 189`.
/// - PAL:  `20_000_000 / 21_281_370 = 2_000_000 / 2_128_137`.
#[must_use]
pub const fn clock_ratio(pal: bool) -> (u64, u64) {
    if pal {
        (2_000_000, 2_128_137)
    } else {
        (176, 189)
    }
}

/// Exact Cx4 oscillator cycle budget at a live SNES cut `at` within the timing
/// epoch starting at master edge `epoch_master`.
#[must_use]
pub fn cycle_budget(board: Board, epoch_master: u64, at: Time) -> Option<u64> {
    let (num, den) = clock_ratio(board.pal());
    match at.domain {
        DomainId::SnesMaster => {
            let dt = at.edge.checked_sub(epoch_master)?;
            let product = u128::from(dt).checked_mul(u128::from(num))?;
            u64::try_from(product / u128::from(den)).ok()
        }
        DomainId::SnesApu => {
            let (r, s) = board.clocks().ratio();
            let at_scaled = u128::from(at.edge) * u128::from(s);
            let epoch_scaled = u128::from(epoch_master) * u128::from(r);
            let dt_scaled = at_scaled.checked_sub(epoch_scaled)?;
            let numerator = dt_scaled.checked_mul(u128::from(num))?;
            let denominator = u128::from(r) * u128::from(den);
            u64::try_from(numerator / denominator).ok()
        }
        _ => None,
    }
}

/// Exact Cx4 oscillator cycle budget at master edge `master` within `epoch_master`.
#[must_use]
pub fn cycle_budget_master(board: Board, epoch_master: u64, master: u64) -> Option<u64> {
    cycle_budget(board, epoch_master, Time::snes_master(master))
}

/// Admit and verify user-supplied Cx4 data ROM firmware against an explicit
/// specification (LLE-only, zero HLE fallback, note 3 / D6).
///
/// # Errors
/// Returns a typed [`Cx4FirmwareError`] identifying missing, ambiguous, wrong-sized,
/// or digest-mismatched data ROM inputs.
#[allow(clippy::result_large_err)]
pub fn admit_firmware(
    spec: &Cx4FirmwareSpec,
    input: Cx4FirmwareInput<'_>,
) -> Result<VerifiedCx4Firmware, Cx4FirmwareError> {
    verify_cx4_firmware_with_hasher(spec, input, |bytes| {
        (Sha1::digest(bytes).into(), Sha256::digest(bytes).into())
    })
}

/// Admit and verify user-supplied Cx4 data ROM firmware against the canonical
/// `snes-cx4-data` inventory specification (`corpus/firmware/snes-inventory.toml`).
///
/// # Errors
/// See [`admit_firmware`].
#[allow(clippy::result_large_err)]
pub fn admit_canonical(
    input: Cx4FirmwareInput<'_>,
) -> Result<VerifiedCx4Firmware, Cx4FirmwareError> {
    admit_firmware(&CANONICAL_CX4_DATA, input)
}

/// Compute a [`Cx4FirmwareSpec`] digest descriptor from a 3 KiB little-endian
/// Cx4 data ROM slice (for unit/integration fixtures without retail firmware).
#[must_use]
pub fn digest_data_rom(role_id: &'static str, data_le: &[u8]) -> Cx4FirmwareSpec {
    Cx4FirmwareSpec {
        role_id,
        bytes: data_le.len(),
        sha1: Sha1::digest(data_le).into(),
        sha256: Sha256::digest(data_le).into(),
    }
}

/// Construct a canonical 3 KiB synthetic Cx4 data ROM from up to 1,024 24-bit
/// lookup words (zero-filled beyond `words.len()`) together with its matching
/// [`Cx4FirmwareSpec`] for unit and integration fixtures without retail firmware.
#[must_use]
pub fn synthetic_data_rom(words: &[u32]) -> (Vec<u8>, Cx4FirmwareSpec) {
    let mut bytes = vec![0u8; CX4_DATA_ROM_BYTES];
    for (idx, &word) in words.iter().take(CX4_DATA_ROM_WORDS).enumerate() {
        let base = idx * 3;
        bytes[base..base + 3].copy_from_slice(&pack_data_rom_word(word));
    }
    let spec = digest_data_rom("snes-cx4-data-synthetic", &bytes);
    (bytes, spec)
}

/// Strict retail Cx4 PRG ROM address decode (`cx4.rs` note 7).
///
/// Maps upper halves (`$8000–$FFFF`) of banks `$00–$3F` and `$80–$BF` only.
/// On two-ROM boards (`SHVC-2DC0N-01`, 1.5 MiB), banks `$30–$3F` / `$B0–$BF`
/// repeat the first 4 KiB of the second mask ROM (`$100000–$100FFF`) at every
/// 4 KiB boundary per the Mesen2 comparison contract (U-3034).
#[must_use]
pub(crate) fn rom_offset(two_rom: bool, rom_len: usize, address: u32) -> Option<usize> {
    if rom_len == 0 {
        return None;
    }
    let [lo, hi, bank, _] = address.to_le_bytes();
    if bank & 0x40 != 0 {
        return None;
    }
    let offset = u16::from_le_bytes([lo, hi]);
    if offset < 0x8000 {
        return None;
    }
    let raw = usize::from(bank & 0x3F) * 0x8000 + usize::from(offset & 0x7FFF);
    if two_rom && rom_len > 0x10_0000 && raw >= rom_len {
        let padded = 0x10_0000 + (raw & 0x0FFF);
        if padded < rom_len {
            return Some(padded);
        }
    }
    if raw < rom_len {
        Some(raw)
    } else {
        Some(mirror(raw, rom_len))
    }
}

/// Whether `address` falls in the Cx4 host RAM / register aperture
/// (`$00–$3F,$80–$BF:$6000–$7FFF`).
#[must_use]
pub(crate) const fn is_host_window(address: u32) -> bool {
    let [lo, hi, bank, _] = address.to_le_bytes();
    let offset = u16::from_le_bytes([lo, hi]);
    (bank & 0x40 == 0) && (offset & 0xE000) == 0x6000
}

/// Resolved boot identity of an attached Capcom Cx4 cartridge board.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Cx4BootIdentity {
    pub two_rom: bool,
    pub pcb: Option<&'static str>,
    pub data_role_id: &'static str,
    pub data_sha256: [u8; 32],
}

/// Canonical POD scalar state for an attached Cx4 core (stored at `Scalars` tag `28`).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Cx4Scalars {
    pub core: Core,
    pub epoch_master: u64,
    pub cycles: u64,
}

pod_struct!(Cx4Scalars {
    1 => core: Core,
    2 => epoch_master: u64,
    3 => cycles: u64,
});

impl Cx4Scalars {
    /// Cold power-on state at master epoch `0`.
    #[must_use]
    pub const fn cold() -> Self {
        Self {
            core: Core::power_on(),
            epoch_master: 0,
            cycles: 0,
        }
    }

    /// Rebase the timing epoch on a console warm reset.
    pub const fn reset(&mut self, now_master: u64) {
        self.core.reset();
        self.epoch_master = now_master;
        self.cycles = 0;
    }

    /// Validate POD scalars against `board`, master frontier `master`, and optional `cut`.
    #[must_use]
    pub fn valid(&self, board: Board, master: u64, cut: Option<Time>) -> bool {
        if !self.core.valid() || self.epoch_master > master {
            return false;
        }
        let budget = match cut {
            Some(at) => cycle_budget(board, self.epoch_master, at),
            None => cycle_budget_master(board, self.epoch_master, master),
        };
        budget.is_some_and(|limit| self.cycles <= limit)
    }
}

/// Runtime Cx4 device owned by [`crate::snes::Machine`].
pub(crate) struct Cx4 {
    identity: Cx4BootIdentity,
    data_bytes: Box<[u8]>,
    data_words: Box<[u32]>,
    /// 3 KiB shared volatile data RAM (`MemId` key `16`).
    pub(crate) ram: MemBlock,
    /// 2 × 256-word volatile program cache RAM (`MemId` key `17`).
    pub(crate) pram: MemBlock,
}

impl Cx4 {
    pub(crate) fn from_verified(spec: Cx4BoardSpec, verified: VerifiedCx4Firmware) -> Self {
        let data_words: Vec<u32> = verified
            .data_le
            .chunks_exact(3)
            .map(|chunk| unpack_data_rom_word([chunk[0], chunk[1], chunk[2]]))
            .collect();
        Self {
            identity: Cx4BootIdentity {
                two_rom: spec.two_rom,
                pcb: spec.pcb,
                data_role_id: verified.role_id,
                data_sha256: verified.sha256,
            },
            data_bytes: verified.data_le.into_boxed_slice(),
            data_words: data_words.into_boxed_slice(),
            ram: MemBlock::new(CX4_RAM_MEM_ID, MemClass::Volatile, CX4_RAM_BYTES),
            pram: MemBlock::new(CX4_PRAM_MEM_ID, MemClass::Volatile, CX4_PRAM_BYTES),
        }
    }

    #[must_use]
    pub(crate) const fn identity(&self) -> Cx4BootIdentity {
        self.identity
    }

    #[must_use]
    pub(crate) fn data_bytes(&self) -> &[u8] {
        &self.data_bytes
    }

    #[must_use]
    pub(crate) fn ram_bytes(&self) -> &[u8] {
        self.ram.bytes()
    }

    #[must_use]
    pub(crate) fn pram_bytes(&self) -> &[u8] {
        self.pram.bytes()
    }

    pub(crate) fn reset_pram(&mut self) {
        let zeros = [0u8; CX4_PRAM_BYTES];
        let _ = self.pram.write(0, &zeros);
    }

    #[must_use]
    pub(crate) fn peek_host(&self, core: &Core, rom: &[u8], offset: u16) -> u8 {
        let bus = Cx4BusRead {
            rom,
            two_rom: self.identity.two_rom,
            data_words: &self.data_words,
            ram: self.ram.bytes(),
            pram: self.pram.bytes(),
        };
        core.read_host(&bus, offset)
    }

    pub(crate) fn write_host(&mut self, core: &mut Core, rom: &[u8], offset: u16, value: u8) {
        let mut bus = Cx4BusBridge {
            rom,
            two_rom: self.identity.two_rom,
            data_words: &self.data_words,
            ram: &mut self.ram,
            pram: &mut self.pram,
        };
        core.write_host(&mut bus, offset, value);
    }

    #[must_use]
    pub(crate) fn peek_instruction(&self, core: &Core, rom: &[u8], logical_pc: u32) -> u16 {
        let bus = Cx4BusRead {
            rom,
            two_rom: self.identity.two_rom,
            data_words: &self.data_words,
            ram: self.ram.bytes(),
            pram: self.pram.bytes(),
        };
        core.peek_instruction(&bus, logical_pc)
    }

    pub(crate) fn step_cycle(&mut self, core: &mut Core, rom: &[u8]) -> CycleResult {
        let mut bus = Cx4BusBridge {
            rom,
            two_rom: self.identity.two_rom,
            data_words: &self.data_words,
            ram: &mut self.ram,
            pram: &mut self.pram,
        };
        core.step_cycle(&mut bus)
    }
}

fn classify_cx4_bus(two_rom: bool, rom_len: usize, addr: u32) -> BusKind {
    let [lo, hi, bank, _] = addr.to_le_bytes();
    if bank & 0x40 != 0 {
        return BusKind::Unmapped;
    }
    let offset = u16::from_le_bytes([lo, hi]);
    match offset {
        0x8000..=0xFFFF if rom_offset(two_rom, rom_len, addr).is_some() => BusKind::Rom,
        0x6000..=0x6BFF | 0x7000..=0x7BFF => BusKind::InternalRam,
        _ => BusKind::Unmapped,
    }
}

fn read_cx4_bus(rom: &[u8], two_rom: bool, ram: &[u8], addr: u32) -> u8 {
    match classify_cx4_bus(two_rom, rom.len(), addr) {
        BusKind::Rom => rom_offset(two_rom, rom.len(), addr)
            .and_then(|off| rom.get(off).copied())
            .unwrap_or(0),
        BusKind::InternalRam => {
            let [lo, hi, ..] = addr.to_le_bytes();
            let off = usize::from(u16::from_le_bytes([lo, hi]) & 0x0FFF);
            ram.get(off).copied().unwrap_or(0)
        }
        BusKind::SaveRam | BusKind::Unmapped => 0,
    }
}

struct Cx4BusRead<'a> {
    rom: &'a [u8],
    two_rom: bool,
    data_words: &'a [u32],
    ram: &'a [u8],
    pram: &'a [u8],
}

impl Hg51bReadBus for Cx4BusRead<'_> {
    fn classify_bus(&self, addr: u32) -> BusKind {
        classify_cx4_bus(self.two_rom, self.rom.len(), addr)
    }

    fn read_bus(&self, addr: u32) -> u8 {
        read_cx4_bus(self.rom, self.two_rom, self.ram, addr)
    }

    fn read_ram(&self, offset: usize) -> u8 {
        self.ram.get(offset).copied().unwrap_or(0)
    }

    fn read_cache(&self, offset: usize) -> u8 {
        self.pram.get(offset).copied().unwrap_or(0)
    }

    fn read_data_rom(&self, index: u16) -> u32 {
        self.data_words
            .get(usize::from(index & 0x03FF))
            .copied()
            .unwrap_or(0)
    }
}

struct Cx4BusBridge<'a> {
    rom: &'a [u8],
    two_rom: bool,
    data_words: &'a [u32],
    ram: &'a mut MemBlock,
    pram: &'a mut MemBlock,
}

impl Hg51bReadBus for Cx4BusBridge<'_> {
    fn classify_bus(&self, addr: u32) -> BusKind {
        classify_cx4_bus(self.two_rom, self.rom.len(), addr)
    }

    fn read_bus(&self, addr: u32) -> u8 {
        read_cx4_bus(self.rom, self.two_rom, self.ram.bytes(), addr)
    }

    fn read_ram(&self, offset: usize) -> u8 {
        self.ram.bytes().get(offset).copied().unwrap_or(0)
    }

    fn read_cache(&self, offset: usize) -> u8 {
        self.pram.bytes().get(offset).copied().unwrap_or(0)
    }

    fn read_data_rom(&self, index: u16) -> u32 {
        self.data_words
            .get(usize::from(index & 0x03FF))
            .copied()
            .unwrap_or(0)
    }
}

impl Hg51bBus for Cx4BusBridge<'_> {
    fn write_bus(&mut self, addr: u32, value: u8) {
        if classify_cx4_bus(self.two_rom, self.rom.len(), addr) == BusKind::InternalRam {
            let [lo, hi, ..] = addr.to_le_bytes();
            let off = usize::from(u16::from_le_bytes([lo, hi]) & 0x0FFF);
            let _ = self.ram.set(off, value);
        }
    }

    fn write_ram(&mut self, offset: usize, value: u8) {
        let _ = self.ram.set(offset, value);
    }

    fn write_cache(&mut self, offset: usize, value: u8) {
        let _ = self.pram.set(offset, value);
    }
}
