// SPDX-License-Identifier: MPL-2.0
//! MOS 6532 RIOT — 128-byte RAM, two bidirectional ports and the interval timer
//! (also sold as the Rockwell R6532; the ROM-bearing sibling is the 6530).
//!
//! # Used in
//!
//! Atari 2600 / VCS (all revisions), where it is the only RAM and the console's
//! joystick/switch and timing peripheral. The 6507 has no interrupt input, so
//! the chip's IRQ output is not connected on the board (see behaviour 10).
//!
//! # Overview
//!
//! Three functions share one chip select: 128 bytes of static RAM, two 8-bit
//! ports (A for the two controller connectors, B for the console switches),
//! each with an output latch and a per-bit data-direction register, and an
//! 8-bit down-counter with a programmable prescaler of 1, 8, 64 or 1024 CPU
//! cycles. The timer sets a readable flag at underflow and then keeps counting
//! once per CPU cycle. A further flag records a programmable-polarity edge on
//! port A bit 7 (PA7). Reads of the timer and of the flag register have side
//! effects (behaviours 6–9). The chip is clocked by the CPU cycle; in
//! driver-output levels an input-configured bit presents a high level to the
//! peripheral, an output-configured bit presents its latch level (behaviour 3).
//!
//! ```text
//! Function        Size / prescalers              Side-effecting read
//! RAM             128 bytes, cell = A6–A0        none
//! Port A          8 bits + DDR                   none
//! Port B          8 bits + DDR                   none
//! Interval timer  8-bit count, ÷1/8/64/1024      INTIM read (behaviour 6)
//! Flag register   bit 7 timer, bit 6 PA7 edge    TIMINT read clears bit 6
//! ```
//!
//! # Register / port map
//!
//! The 6507 presents 13 address bits. The RIOT in the 2600 is selected while
//! A12 = 0 and A7 = 1, wherever the remaining high bits sit; A9 then chooses
//! RAM (0) or the I/O/timer space (1). Canonical addresses (the ones programs
//! use) are in the left column. A8, A10 and A11 never participate, so e.g. the
//! stack at `$180–$1FF` is the same cells as zero-page RAM at `$080–$0FF`, and
//! the I/O space repeats under every mirror of its canonical window
//! (behaviour 1).
//!
//! ```text
//! CPU address (canonical)   Read                Write
//! $080–$0FF (+ mirrors)     RAM cell A6–A0      RAM cell A6–A0
//! $280                      SWCHA  (port A)     port A output latch
//! $281                      SWACNT (DDR A)      DDR A
//! $282                      SWCHB  (port B)     port B output latch
//! $283                      SWBCNT (DDR B)      DDR B
//! $284                      INTIM  (timer)      edge control: negative, IRQ off
//! $285                      TIMINT (flags)      edge control: positive, IRQ off
//! $286                      INTIM  (mirror)     edge control: negative, IRQ on
//! $287                      TIMINT (mirror)     edge control: positive, IRQ on
//! $294                      INTIM  (mirror)     TIM1T:    load, ÷1
//! $295                      TIMINT (mirror)     TIM8T:    load, ÷8
//! $296                      INTIM  (mirror)     TIM64T:   load, ÷64
//! $297                      TIMINT (mirror)     TIM1024T: load, ÷1024
//! $298–$29B                 port mirrors        port mirrors (by A1–A0)
//! $29C–$29F                 port/timer mirrors  TIMxT with the timer IRQ enabled
//! ```
//!
//! Read decode uses only A2–A0 inside the I/O space: offsets 4 and 6 read the
//! timer, 5 and 7 the flags, 0–3 the ports; A3 is the generic chip's
//! "timer interrupt enabled" read mirror and carries the same values. Write
//! decode uses A4, A2, A1 and A0: with A2 = 0 the low two bits select a port
//! register; with A2 = 1 and A4 = 0 the address is the edge-detect control
//! (A0 = polarity, A1 = PA7 IRQ enable); with A2 = 1 and A4 = 1 the low two
//! bits select the prescaler and the written byte loads the counter (A3 is the
//! timer IRQ enable). Writes at `$298–$29B` (A4 = 1, A2 = 0) fall in the port
//! group by A1–A0 in the reference model \[2]; on the board the IRQ-enable
//! bits have no observable effect at all (behaviour 10), so an implementation
//! may decode writes with A3 and A1 simply dropped, keeping A0 (edge
//! polarity) and the prescaler bits.
//!
//! Port B pin meanings on the 2600 (behaviour 4); a 1 bit in DDR means the
//! latch drives the pin, a 0 bit means the pin is read.
//!
//! ```text
//! Bit  Console switch        Pin level        Notes
//! 0    Game Reset            0 while pressed  momentary; a software input, not a chip reset
//! 1    Game Select           0 while pressed  momentary
//! 2    — (unused)            pull-up reads 1   free storage when DDR bit = 1
//! 3    TV type               1 = colour       fixed at 1 on SECAM boards (no switch)
//! 4    — (unused)            pull-up reads 1   free storage when DDR bit = 1
//! 5    — (unused)            pull-up reads 1   free storage when DDR bit = 1
//! 6    Left difficulty       1 = A, 0 = B
//! 7    Right difficulty      1 = A, 0 = B
//! ```
//!
//! Port A carries both controller connectors: bits 7–4 are the left-hand
//! connector's digital pins 4–1 and bits 3–0 the right-hand connector's
//! pins 4–1, in each case the pin that drives its bit low when active
//! (up/down/left/right for a joystick). PA7 is therefore the left
//! connector's pin-4 line, and it alone feeds the edge detector.
//!
//! # Behaviour and quirks
//!
//! 1. **Chip select and mirrors.** The chip answers when A12 = 0 and A7 = 1;
//!    A9 = 0 selects RAM (cell bits A6–A0, so the stack page and every higher
//!    mirror alias the same 128 cells), A9 = 1 selects the I/O/timer space
//!    decoded by the low address bits as in the map above (official pin-level
//!    description \[1]; consensus \[2]\[3]). A5 never participates, and A6
//!    participates only as a RAM cell bit: in the I/O space the reference and
//!    one comparison implementation ignore both, so e.g. `$2A0` reads as
//!    SWCHA \[2]\[3]. MAME instead windows the I/O space to `$280–$29F` (plus
//!    the high-bit mirrors) and leaves the A5/A6 mirrors unmapped \[4]; that
//!    is a divergence, and the reference behaviour is the contract
//!    (single-source (Stella) for the A5/A6 mirrors, consensus for the rest).
//! 2. **RAM.** 128 plain read/write cells addressed by A6–A0 (official \[1]).
//!    There is no separate stack storage: push/pull cycles land in the cells
//!    the A9 = 0 mirrors name. Reads and writes have no side effects.
//! 3. **Port A.** Each bit has an output latch (SWCHA write) and a direction
//!    bit (SWACNT: 1 = output). The level presented to the peripheral is the
//!    latch bit where the direction is output and a high level where it is
//!    input (consensus \[2]\[3]\[4]). A read returns, per bit, the presented
//!    level ANDed with the pin level as driven by the arrangement:
//!
//!    ```text
//!    DDR bit   Latch bit   Pin driven by    Read bit
//!    input     x           peripheral       pin level
//!    output    1           peripheral low   0   (the switch wins: wired-AND)
//!    output    1           released         1
//!    output    0           either           0
//!    ```
//!
//!    So an input bit reads its pin, and an output bit reads back its latch
//!    unless an attached device holds the pin low. The wired-AND outcome for
//!    output bits is the reference and comparison behaviour \[2]\[3]; the
//!    generic device model reads the latch alone \[4] (U-1434).
//! 4. **Port B.** The read rule differs from port A: an input bit reads its
//!    pin, an output bit reads its latch unconditionally — the read value is
//!    `(latch & DDR) | (pin & ~DDR)` (consensus \[2]\[3]).
//!    Consequently the three switchless bits (2, 4, 5) read 1 through their
//!    pull-ups while configured as inputs, and become plain storage — write
//!    the latch, read it back — when configured as outputs; programs do use
//!    them that way \[2]\[3]. The switch bits and polarities are as tabulated
//!    above: Reset and Select are momentary inputs, active low; TV type is
//!    high for colour; each difficulty switch reads high in position A
//!    \[2]\[4]. The Game Reset bit is only an input the program polls; it
//!    does not reset the chip, the CPU or anything else by itself. On SECAM
//!    boards there is no colour switch and the composition supplies bit 3
//!    permanently high (board wiring, see the plan's D9; the pin value is an
//!    input to this chip, not chip state).
//! 5. **Timer load.** A write to TIM1T/TIM8T/TIM64T/TIM1024T loads the counter
//!    with the data byte, selects the prescaler from A1–A0 (1, 8, 64, 1024
//!    cycles per count) and restarts the prescaler phase so that the first
//!    decrement lands one cycle after the write's effect cycle, then one
//!    every prescaler count (official \[1]: a load of 52 at ÷8 reaches the
//!    interrupt 52 × 8 + 1 cycles after the write). Loading 0 therefore
//!    underflows at the first prescale tick, one cycle after the write at
//!    ÷1. The write also clears the timer flag, subject to the wrap-cycle
//!    exception in behaviour 7. All three implementations agree on the load
//!    timing (consensus \[2]\[3]\[4]).
//! 6. **Underflow and free run.** Counts decrement only on prescale ticks
//!    until the tick that takes the counter from `$00` to `$FF`: that is the
//!    interrupt cycle, D × N + 1 cycles after a load of N at divider D, and
//!    it sets the timer flag (TIMINT bit 7). From then on the counter
//!    decrements once per CPU cycle, wrapping through `$00` back to `$FF`
//!    every 256 cycles; the elapsed cycles since the interrupt can be read
//!    as the two's-complement distance from `$FF` (official \[1],
//!    consensus \[2]\[3]\[4]). A read of INTIM in a cycle after the interrupt
//!    cycle (behaviour 7) clears the flag, ends the free run and returns the
//!    counter to prescaled decrements; which prescaler phase it resumes with
//!    is U-1431, and the contract meanwhile is behaviour 8.
//! 7. **The wrap cycle.** Accesses observe the timer already advanced through
//!    their own cycle's tick. A read of INTIM whose effect falls in the very
//!    cycle the counter wraps `$00` → `$FF` returns `$FF` and does **not**
//!    clear the flag or end the free run (official \[1]: "the reading of the
//!    timer at the same time the interrupt occurs will not reset the
//!    interrupt flag"). One cycle earlier the same read returns `$00` with
//!    the flag still clear; one cycle later it returns `$FE`, clears the
//!    flag and ends the free run. A TIMxT write in the wrap cycle likewise
//!    leaves the flag set \[2]\[3] even though it loads the new value — the
//!    loaded counter then free-runs from that value until a non-wrap INTIM
//!    read. The generic device model clears the flag on any timer write and
//!    protects reads inside an approximately two-cycle window instead of
//!    the exact effect cycle \[4] (U-1433). The reference model also
//!    protects a read landing exactly on a later free-run wrap
//!    (`$00` → `$FF` again, 256 cycles on) \[2]\[3]; whether only the first
//!    wrap is protected is part of U-1433.
//! 8. **Reading INTIM away from the wrap.** The returned byte is the counter
//!    after the current cycle's tick. The read clears the timer flag
//!    (already clear before underflow, where it changes nothing) and, if the
//!    free run was active, ends it. It does not clear the PA7 flag, and a
//!    read before underflow does not disturb the prescaler phase (consensus
//!    \[2]\[3]\[4]). For the phase after a post-underflow read, the contract
//!    chosen here is the reference model's: the prescaler phase keeps
//!    cycling through the free run (it is not restarted by the read), so the
//!    next prescaled decrement lands on the next prescaler boundary, between
//!    1 and D cycles after the read \[2]. The comparison implementation
//!    restarts the phase on the read \[3]\[4] (U-1431). A debugger peek at
//!    INTIM must return the same byte with no clearing and no free-run end.
//! 9. **Reading TIMINT.** Bits 7 and 6 are the timer and PA7 flags; bits 5–0
//!    always read zero (official \[1], consensus \[2]\[3]\[4]). The read
//!    returns the flags as of its cycle, then clears the PA7 flag only; the
//!    timer flag and any free run are untouched. A TIMINT read in the wrap
//!    cycle therefore reports bit 7 set. A side-effect-free peek returns the
//!    same byte and clears nothing.
//! 10. **Interrupts that go nowhere.** The generic chip can gate its IRQ
//!    output (driven onto the PB7 line) with the A3 bit on timer accesses
//!    and the A1 bit on edge-control writes, and the flag bits are set
//!    whether or not the corresponding enable is on (official \[1]\[5]).
//!    On the 2600 the IRQ function is not connected — the 6507 has no
//!    interrupt input — so both enables are unobservable and an
//!    implementation need not store them; PB7 is simply the right
//!    difficulty input/output bit (consensus \[2]\[4]). The data byte of an
//!    edge-control write is ignored; only its address bits matter.
//! 11. **PA7 edge flag.** The flag (TIMINT bit 6) is set when the PA7 line
//!    makes the transition selected by the most recent edge-control write
//!    (A0 = 1: low to high; A0 = 0: high to low), whether or not the PA7
//!    interrupt enable (A1) is on (official \[1]). The sampled line is the
//!    pin when the bit is an input, and the output latch bit when DDRA bit 7
//!    makes it an output — so writing SWCHA or SWACNT can itself produce the
//!    detected edge \[2]\[4]. Reading TIMINT clears the flag after returning
//!    it; reading INTIM or the ports does not. The control write alone does
//!    not set the flag merely because the current level matches the new
//!    polarity; a transition is required \[2]\[4]. *When* the flag becomes
//!    visible after a pin transition is not settled: the reference samples
//!    the line through a two-flip-flop synchroniser, evaluated when the chip
//!    is next accessed \[2], while the generic model compares on the pin
//!    change itself with a single previous-level sample \[4] (U-1432). The
//!    contract meanwhile is the reference sampling.
//! 12. **Power-on state.** The console's reset switch is not this chip's
//!    reset (behaviour 4); the state below is the power-on state, and the
//!    composition applies it once at power-on. Defined parts: both DDRs and
//!    both output latches are zero, both flags are clear, the edge polarity
//!    is negative (the chip's RES sets exactly this much: interrupts
//!    disabled, negative edge armed — official \[1]\[5], consensus
//!    \[2]\[4]), and the timer starts at the ÷1024 prescaler with a fresh
//!    phase (consensus \[2]\[3]). Undefined parts, recorded as such and
//!    seeded by the session (plan D10): the 128 RAM cells and the timer
//!    counter's initial value, which no reference settles for hardware
//!    (U-1430). Implementations of the references zero the RAM or take a
//!    randomised value at power-on and seed the counter likewise \[2]\[3];
//!    the composition instead derives both from its durable seed, never from
//!    wall-clock time.
//!
//! # Known unknowns
//!
//! - [U-1430] — Power-on contents of RAM and the timer counter (session-seeded meanwhile).
//! - [U-1431] — Prescaler phase when an INTIM read ends the free run.
//! - [U-1432] — PA7 edge sampling latency and the cycle the flag becomes visible.
//! - [U-1433] — Exact wrap-cycle protection window for INTIM reads and TIMxT writes.
//! - [U-1434] — Port A output-bit readback when a peripheral holds the pin low.
//!
//! # References
//!
//! 1. MOS Technology, [6532 RIOT datasheet](http://retro.hansotten.nl/uploads/riot653x/mos_6532_riot.pdf),
//!    Interval Timer, Interrupt Flag Register and PA7 sections (official).
//! 2. Stella contributors, [Stella at d3b63f66](https://github.com/stella-emu/stella/tree/d3b63f664e7a9ea77f19bd7d568ac2fef88d0137) —
//!    the reference emulator for the 2600 (D1); `src/emucore/M6532.cxx:142-188,191-215,217-365,367-396`,
//!    `M6532.hxx:254-318`, `Switches.cxx:59-145` (SWCHB bits).
//! 3. JetSetIlly, [Gopher2600 at ad4c8d52](https://github.com/JetSetIlly/Gopher2600/tree/ad4c8d52bc797dff10d2a2c8e95a0de679235fa2) —
//!    `hardware/riot/timer/timer.go:26-261`, `hardware/riot/ports/ports.go:326-598`,
//!    `hardware/memory/memorymap/memorymap.go:90-151`, `hardware/memory/cpubus/cpubus.go:168-193`.
//! 4. MAME contributors, [MAME at c94e98df](https://github.com/mamedev/mame/tree/c94e98df8fa5e863db1cd7eca379200a96936d6a) —
//!    generic 6532 device `src/devices/machine/mos6530.cpp:44-76,138-188,195-348,394-594`
//!    and 2600 board wiring `src/mame/atari/a2600.cpp:267-268,349-387,514-560,624-629`.
//! 5. Rockwell, [R6532 RIOT datasheet](http://retro.hansotten.nl/uploads/riot653x/Rockwell%20R6532%20RAM%20IO%20Internal%20Timer%20Device%20(RIOT).pdf),
//!    register addressing table and PA7 section (official, second vendor).
//!
//! [U-1430]: archived source
//! [U-1431]: archived source
//! [U-1432]: archived source
//! [U-1433]: archived source
//! [U-1434]: archived source
#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]
