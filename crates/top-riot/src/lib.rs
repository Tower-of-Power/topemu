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
//! $29C                      INTIM  (mirror)     TIM1T with the timer IRQ enabled
//! $29D                      TIMINT (mirror)     TIM8T with the timer IRQ enabled
//! $29E                      INTIM  (mirror)     TIM64T with the timer IRQ enabled
//! $29F                      TIMINT (mirror)     TIM1024T with the timer IRQ enabled
//! ```
//!
//! Read decode uses only A2–A0 inside the I/O space: offsets 4 and 6 read the
//! timer, 5 and 7 the flags, 0–3 the ports; A3 is the generic chip's
//! "timer interrupt enabled" read mirror and carries the same values. Write
//! decode uses A4, A2, A1 and A0 throughout: with A2 = 0 the low two bits
//! A1–A0 select a port register (SWCHA/SWACNT/SWCHB/SWBCNT — dropping A1 here
//! would alias SWCHB onto SWCHA and SWBCNT onto SWACNT); with A2 = 1 and
//! A4 = 0 the address is the edge-detect control (A0 = polarity, and only
//! here is A1 the PA7 IRQ enable, so only here may A1 be ignored); with
//! A2 = 1 and A4 = 1 the low two bits A1–A0 select the prescaler (dropping
//! them would collapse the four dividers into two) and the written byte loads
//! the counter, with A3 as the timer IRQ enable — the one address bit that
//! may be dropped wherever it merely selects an IRQ-enable variant, because
//! the IRQ output is not connected on the board (behaviour 10). Writes at
//! `$298–$29B` (A4 = 1, A2 = 0) fall in the port group by A1–A0 in the
//! reference model \[2].
//!
//! Port B pin meanings on the 2600 (behaviour 4); a 1 bit in DDR means the
//! latch drives the pin, a 0 bit means the pin is read.
//!
//! ```text
//! Bit  Console switch        Pin level        Notes
//! 0    Game Reset            0 while pressed  momentary; a software input, not a chip reset
//! 1    Game Select           0 while pressed  momentary
//! 2    — (unused)            pull-up reads 1   free storage when DDR bit = 1
//! 3    TV type               1 = colour       hardwired to B&W (0) on SECAM boards (no switch)
//! 4    — (unused)            pull-up reads 1   free storage when DDR bit = 1
//! 5    — (unused)            pull-up reads 1   free storage when DDR bit = 1
//! 6    Left difficulty       1 = A, 0 = B
//! 7    Right difficulty      1 = A, 0 = B
//! ```
//!
//! Port A carries both controller connectors. Each connector's digital pins
//! are 1 = up, 2 = down, 3 = left, 4 = right, and each pin drives its bit low
//! when active: bits 4–7 are the left-hand connector's pins 1–4 (up, down,
//! left, right respectively) and bits 3–0 are the right-hand connector's
//! pins 4–1 in reverse order (bit 3 = pin 4/right, bit 0 = pin 1/up).
//! PA7 is therefore the left connector's pin-4 (right) line, and it alone
//! feeds the edge detector.
//!
//! # Behaviour and quirks
//!
//! 1. **Chip select and mirrors.** The chip answers when A12 = 0 and A7 = 1;
//!    A9 = 0 selects RAM (cell bits A6–A0, so the stack page and every higher
//!    mirror alias the same 128 cells), A9 = 1 selects the I/O/timer space
//!    decoded by the low address bits as in the map above (official pin-level
//!    description \[1]; consensus \[2]\[3]). In the RAM space A5 and A6 are
//!    both ordinary cell bits (the cell is A6–A0); the following restriction
//!    applies only to I/O decode: there A5 never participates and A6 is
//!    ignored, both in the reference and in one comparison implementation, so
//!    e.g. `$2A0` reads as SWCHA \[2]\[3]. MAME instead windows the I/O space
//!    to `$280–$29F` (plus the high-bit mirrors) and leaves those A5/A6
//!    mirrors unmapped \[4]; that is a divergence, and the reference
//!    behaviour is the contract (single-source (Stella), corroborated by
//!    Gopher2600 and contradicted by MAME, for the I/O-space mirrors;
//!    consensus for the rest).
//! 2. **RAM.** 128 plain read/write cells addressed by A6–A0 (official \[1]).
//!    There is no separate stack storage: push/pull cycles land in the cells
//!    the A9 = 0 mirrors name. Reads and writes have no side effects.
//! 3. **Port A.** Each bit has an output latch (SWCHA write) and a direction
//!    bit (SWACNT: 1 = output); reading SWACNT returns the stored direction
//!    byte. A data write replaces the entire latch, including bits currently
//!    configured as inputs (their latch bits simply have no pin effect until
//!    the direction changes) \[1]\[2]. The level presented to the peripheral
//!    is the latch bit where the direction is output and a high level where
//!    it is input (consensus \[2]\[3]\[4]), and a new presented level is
//!    published after either a SWCHA write or a SWACNT write \[2]. A read
//!    returns, per bit, the presented
//!    level `ANDed` with the pin level as driven by the arrangement:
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
//!    unless an attached device holds the pin low. This is the datasheet's
//!    rule — port A data "is read directly from the PA pins", even for output
//!    pins, whose readback equals the output register only if the pin voltage
//!    is allowed to reach a logic-one level (official \[1] p. 7) — and the
//!    reference/comparison behaviour \[2]\[3]; the generic device model reads
//!    the latch alone \[4]. Whether an attached device can in fact pull a
//!    driven-high pad below the input threshold is the electrical question
//!    left open (U-1434).
//! 4. **Port B.** The read rule differs from port A: an input bit reads its
//!    pin, an output bit reads its latch unconditionally — the read value is
//!    `(latch & DDR) | (pin & ~DDR)`. The datasheet states the mechanism:
//!    port B's push-pull output buffers are served by "sufficient logic" so
//!    that a read returns the output register instead of the peripheral pin
//!    (official \[1] p. 7; consensus \[2]\[3]). Reading SWBCNT likewise returns
//!    the stored direction byte, and data writes update the whole latch
//!    \[1]\[2].
//!    Consequently the three switchless bits (2, 4, 5) read 1 through their
//!    pull-ups while configured as inputs, and become plain storage — write
//!    the latch, read it back — when configured as outputs; programs do use
//!    them that way \[2]\[3]. The switch bits and polarities are as tabulated
//!    above: Reset and Select are momentary inputs, active low; TV type is
//!    high for colour; each difficulty switch reads high in position A
//!    \[2]\[4]. The Game Reset bit is only an input the program polls; it
//!    does not reset the chip, the CPU or anything else by itself. On SECAM
//!    boards there is no colour switch: bit 3 is grounded, hardwired to the
//!    B&W position, so it reads 0 when configured as an input (Atari's Stella
//!    Programmer's Guide §4.1 and its SECAM conversions note \[6]; the
//!    composition supplies that pin value, it is not chip state).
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
//!    every 256 cycles; within one uninterrupted free run, the cycles
//!    elapsed since the most recent wrap are `($FF − INTIM) mod 256`
//!    (official \[1]; consensus \[2]\[3]\[4]). A read of INTIM in a cycle after the interrupt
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
//!    flag and ends the free run. A `TIMxT` write whose effect falls in the
//!    wrap cycle likewise leaves the flag set even though it fully applies
//!    otherwise — it installs the new value, the new divider and a fresh
//!    prescaler phase \[2] — so the loaded counter then free-runs at ÷1 from
//!    that value until a non-wrap INTIM read (or a later non-wrap `TIMxT`
//!    write, which clears the flag and so ends the free run too). The exact
//!    effect-cycle rule, for both reads and writes, is the contract here and
//!    applies explicitly at the first wrap and at every later free-run
//!    re-wrap (`$00` → `$FF` again, every 256 cycles) \[2]. For the write
//!    protection and the re-wrap protection that is single-source (Stella),
//!    corroborated by Gopher2600's predicate (below); for the read
//!    protection at the interrupt cycle it is also official \[1].
//!    The comparisons differ in shape: MAME clears the flag on any timer
//!    write and, for reads, protects only while the guard
//!    `timeout < now − 1/(2·clock)` is false — a half-cycle window measured
//!    from the *initial* timeout timestamp, which its free-run re-arms do
//!    not refresh \[4]. Gopher2600 protects when its remaining-tick budget
//!    is zero and the counter reads `$FF` \[3]; that predicate can also fire
//!    without a counting wrap — a load of zero underflows in the load's own
//!    step, after which the budget is zero at `$FF`, and adjacent writes
//!    after a load of `$FF` can meet it likewise \[3]. Whether silicon
//!    protects exactly the effect cycle, and at every re-wrap, is U-1433.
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
//! 10. **Interrupts that go nowhere.** The 6532 has a dedicated IRQ pin,
//!     normally high and driven low to signal a timer timeout or an enabled
//!     PA7 edge (official \[1] p. 6, Interface Signal Description). That pin
//!     is distinct from PB7: it is the ROM-bearing 6530 sibling whose
//!     interrupt output is folded onto the PB7 line \[4]. Either way, the
//!     enables (A3 on timer accesses, A1 on edge-control writes) only gate
//!     the IRQ output; the flag bits themselves are set whether or not the
//!     corresponding enable is on (official \[1]\[5]). On the 2600 the 6532's
//!     IRQ pin is not connected — the 6507 has no interrupt input — so both
//!     enables are unobservable and an implementation need not store them;
//!     PB7 is simply the right difficulty input/output bit (consensus
//!     \[2]\[4]). The data byte of an edge-control write is ignored; only its
//!     address bits matter.
//! 11. **PA7 edge flag.** The flag (TIMINT bit 6) is set when the PA7 line
//!     makes the transition selected by the most recent edge-control write
//!     (A0 = 1: low to high; A0 = 0: high to low), whether or not the PA7
//!     interrupt enable (A1) is on (official \[1] p. 7). The sampled line is the
//!     pin when the bit is an input, and the output latch bit when DDRA bit 7
//!     makes it an output — so writing SWCHA or SWACNT can itself produce the
//!     detected edge \[2]\[4]. Reading TIMINT clears the flag after returning
//!     it; reading INTIM or the ports does not. The exact sampling rule
//!     contracted here is the reference emulator's (single-source (Stella)
//!     for the sampling detail; the flag semantics are official \[1]):
//!
//!    - The chip is updated at each new CPU-cycle timestamp, including an
//!      update caused by a RAM access. Repeated accesses within the same
//!      cycle do not advance sampling.
//!    - An update first compares the previously captured sample against the
//!      previous stable level, using the polarity in effect *before* the
//!      current access, and sets the flag if they differ and the new stable
//!      level equals the selected polarity; it then captures the current
//!      raw level for the next update. Both the capture register and the
//!      stable level start high.
//!    - The update runs before the bus operation itself, so a TIMINT read
//!      returns a flag raised by that very update and then clears it. A
//!      port write's new level is only captured by a later update.
//!
//!    The generic model instead compares on the pin change itself with a
//!    single previous-level sample \[4]. MOS warns that the flag may also
//!    be set by changing the active-transition polarity, and recommends
//!    clearing the flag before enabling PA7 interrupting (official \[1]
//!    p. 7) — under the rule above a polarity change can expose a sampled
//!    transition that has not propagated yet. The hardware sampling latency
//!    behind this model is U-1432.
//! 12. **Power-on state.** The console's reset switch is not this chip's
//!    reset (behaviour 4); the state below is the power-on state, and the
//!    composition applies it once at power-on. What RES is documented to do
//!    (official \[1] p. 6): zero all four I/O registers (both DDRs and both
//!    output latches, so every peripheral bus acts as an input), disable the
//!    interrupt capability, and arm the negative PA7 edge (p. 7); RES must
//!    be held low for at least one clock. MOS also warns the PA7 flag may be
//!    set by a negative transition *during* reset, so a clear PA7 flag after
//!    RES is not a documented guarantee (official \[1] pp. 7, 10). The
//!    remaining initial state is the emulators' choice, contracted here
//!    from the reference (single-source (Stella)): both flags clear, timer
//!    flag included, and the timer at ÷1024 with a fresh phase whose first
//!    decrement lands 1024 CPU cycles after the power-on cycle origin
//!    \[2]; Gopher2600 likewise starts at ÷1024 with the budget full \[3].
//!    Undefined parts, recorded as such and seeded by the session (plan
//!    D10): the 128 RAM cells and the timer counter's initial value, which
//!    no reference settles for hardware (U-1430). The references zero the
//!    RAM or take a randomised value at power-on and seed the counter
//!    likewise \[2]\[3]; the composition instead derives both from its
//!    durable seed, never from wall-clock time.
//!
//! # Known unknowns
//!
//! - [U-1430] — Power-on contents of RAM and the timer counter (session-seeded meanwhile).
//! - [U-1431] — Prescaler phase when an INTIM read ends the free run.
//! - [U-1432] — PA7 edge sampling latency and the cycle the flag becomes visible.
//! - [U-1433] — Exact wrap-cycle protection window for INTIM reads and `TIMxT` writes.
//! - [U-1434] — Port A output-bit readback when a peripheral holds the pin low.
//!
//! # References
//!
//! 1. MOS Technology, [6532 RIOT datasheet](http://retro.hansotten.nl/uploads/riot653x/mos_6532_riot.pdf)
//!    (official): p. 6 Interface Signal Description (RES, IRQ pin), p. 7
//!    Internal Organization (port reads, PA7 edge control), pp. 8–9 Interval
//!    Timer and Interrupt Flag Register, p. 10 Addressing and Table 1
//!    (address decode).
//! 2. Stella contributors, [Stella at d3b63f66](https://github.com/stella-emu/stella/tree/d3b63f664e7a9ea77f19bd7d568ac2fef88d0137) —
//!    the reference emulator for the 2600 (D1); `src/emucore/M6532.cxx:47-77`
//!    (power-on), `:106-140` (PA7 sampling), `:142-188,191-215,217-365,367-396`,
//!    `M6532.hxx:254-318`, `Switches.cxx:24-145` (SWCHB bits, TV-type polarity).
//! 3. `JetSetIlly`, [Gopher2600 at ad4c8d52](https://github.com/JetSetIlly/Gopher2600/tree/ad4c8d52bc797dff10d2a2c8e95a0de679235fa2) —
//!    `hardware/riot/timer/timer.go:26-261`, `hardware/riot/ports/ports.go:326-598`,
//!    `hardware/memory/memorymap/memorymap.go:90-151`, `hardware/memory/cpubus/cpubus.go:168-193`.
//! 4. MAME contributors, [MAME at c94e98df](https://github.com/mamedev/mame/tree/c94e98df8fa5e863db1cd7eca379200a96936d6a) —
//!    generic 6532 device `src/devices/machine/mos6530.cpp:44-76,138-188,195-348,394-594`
//!    and 2600 board wiring `src/mame/atari/a2600.cpp:267-268,349-387,514-560,624-629`.
//! 5. Rockwell, [R6532 RIOT datasheet](http://retro.hansotten.nl/uploads/riot653x/Rockwell%20R6532%20RAM%20IO%20Internal%20Timer%20Device%20(RIOT).pdf)
//!    (official, second vendor): Table 2 Register Addressing (A3/A1 IRQ-enable
//!    addressing) and the PA7/RES paragraphs.
//! 6. Atari, [Stella Programmer's Guide](http://atarihq.com/danb/files/stella.pdf)
//!    §4.1 Port B — Console Switches (bit meanings and polarities) and the
//!    SECAM conversions note (colour/B&W switch hardwired as black & white)
//!    (official board wiring).
//!
//! [U-1430]: archived source
//! [U-1431]: archived source
//! [U-1432]: archived source
//! [U-1433]: archived source
//! [U-1434]: archived source
#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

use top_state::{MemBlock, MemClass, MemId, Pod, file::PowerOn};

pub const RAM_LEN: usize = 128;
const DIVIDERS: [u16; 4] = [1, 8, 64, 1024];

#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
struct Port {
    #[id(1)]
    latch: u8,
    #[id(2)]
    ddr: u8,
}

impl Port {
    const INPUT: Self = Self { latch: 0, ddr: 0 };

    const fn outputs(self) -> u8 {
        self.latch | !self.ddr
    }
}

/// Timer, ports and PA7 continuation. RAM is a separate stamped block.
#[allow(clippy::struct_excessive_bools, reason = "independent chip latches")]
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct Registers {
    #[id(1)]
    ports: [Port; 2],
    #[id(2)]
    count: u8,
    #[id(3)]
    divider: u16,
    #[id(4)]
    remaining: u16,
    #[id(5)]
    free_running: bool,
    #[id(6)]
    wrapped: bool,
    #[id(7)]
    rising_edge: bool,
    #[id(8)]
    pa7_flag: bool,
    #[id(9)]
    pa7_sample: bool,
    #[id(10)]
    pa7_stable: bool,
}

impl Registers {
    /// The levels published to the port A peripherals.
    #[must_use]
    pub const fn port_a_outputs(self) -> u8 {
        self.ports[0].outputs()
    }

    /// Whether the cycle just clocked is the one where the counter wrapped from `$00`
    /// to `$FF` (behaviour 7). An access in that cycle sees the wrap protection.
    #[must_use]
    pub const fn wrap_cycle(self) -> bool {
        self.wrapped
    }

    /// The debugger's copy, with no effect on the chip.
    #[must_use]
    pub const fn view(self) -> RegistersView {
        RegistersView {
            timer: self.count,
            interval: self.divider,
            remaining: self.remaining,
            timer_flag: self.free_running,
            edge_flag: self.pa7_flag,
            rising_edge: self.rising_edge,
            latch: [self.ports[0].latch, self.ports[1].latch],
            direction: [self.ports[0].ddr, self.ports[1].ddr],
        }
    }

    #[must_use]
    pub fn valid(self) -> bool {
        DIVIDERS.contains(&self.divider)
            && (1..=self.divider).contains(&self.remaining)
            && (!self.wrapped || self.free_running)
    }
}

/// The timer, flags and port registers as the debugger shows them.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct RegistersView {
    /// The counter that INTIM reads. It counts down once per `interval`
    /// cycles until it wraps, then once per cycle.
    pub timer: u8,
    /// Cycles per count while the prescaler runs: 1, 8, 64 or 1024.
    pub interval: u16,
    /// Cycles until the prescaler's next count, 1..=`interval`.
    pub remaining: u16,
    /// INSTAT bit 7: the timer has wrapped and now counts every cycle. A
    /// read of INTIM clears it, and loading the timer restarts the count.
    pub timer_flag: bool,
    /// INSTAT bit 6: PA7 has made the edge the program selected.
    pub edge_flag: bool,
    /// The edge PA7 detects: rising when set, falling when clear.
    pub rising_edge: bool,
    /// SWCHA and SWCHB output latches.
    pub latch: [u8; 2],
    /// SWACNT and SWBCNT: a set bit makes the pin an output.
    pub direction: [u8; 2],
}

/// 2600-wired MOS 6532. The board calls `clock` once per CPU cycle before
/// the optional memory access at that cycle's strobe.
pub struct Riot {
    pub registers: Registers,
    pub ram: MemBlock,
}

impl Riot {
    /// # Panics
    /// The allocated RAM must match the chip's 128-byte geometry.
    #[must_use]
    pub fn power_on(path: [u8; 4], power: PowerOn) -> Self {
        let mut ram = MemBlock::new(MemId { path, key: 1 }, MemClass::Volatile, RAM_LEN);
        let bytes: [u8; RAM_LEN] = core::array::from_fn(|i| power.byte(path, 1, 1, i as u64));
        assert!(ram.write(0, &bytes));
        Self {
            ram,
            registers: Registers {
                ports: [Port::INPUT; 2],
                count: power.byte(path, 2, 2, 0),
                divider: 1024,
                remaining: 1024,
                free_running: false,
                wrapped: false,
                rising_edge: false,
                pa7_flag: false,
                pa7_sample: true,
                pa7_stable: true,
            },
        }
    }

    /// The levels published to the port A peripherals.
    #[must_use]
    pub const fn port_a_outputs(&self) -> u8 {
        self.registers.port_a_outputs()
    }

    pub const fn clock(&mut self, controller_pins: u8) {
        let r = &mut self.registers;
        r.wrapped = false;
        r.remaining -= 1;
        let prescale_tick = r.remaining == 0;
        if prescale_tick {
            r.remaining = r.divider;
        }
        if prescale_tick || r.free_running {
            r.wrapped = r.count == 0;
            r.count = r.count.wrapping_sub(1);
            r.free_running |= r.wrapped;
        }

        Self::clock_pa7(r, controller_pins);
    }

    /// Clock an interval without a CPU access or a change to the input pins.
    pub fn clock_run(&mut self, cycles: u64, controller_pins: u8) {
        if cycles == 0 {
            return;
        }
        let r = &mut self.registers;
        let divider = u64::from(r.divider);
        let remaining = u64::from(r.remaining);
        let prescaled = if let Some(after_first) = cycles.checked_sub(remaining) {
            let extra = after_first & (divider - 1);
            r.remaining = r.divider - u16::try_from(extra).unwrap_or_default();
            1 + (after_first >> divider.trailing_zeros())
        } else {
            r.remaining -= u16::try_from(cycles).unwrap_or_default();
            0
        };
        let start_count = u64::from(r.count);
        if r.free_running {
            r.wrapped = (cycles - 1).to_le_bytes()[0] == r.count;
            r.count = r.count.wrapping_sub(cycles.to_le_bytes()[0]);
        } else if prescaled > start_count {
            let after_wrap = cycles - remaining - start_count * divider;
            r.free_running = true;
            r.wrapped = after_wrap.to_le_bytes()[0] == 0;
            r.count = 255_u8.wrapping_sub(after_wrap.to_le_bytes()[0]);
        } else {
            r.wrapped = false;
            r.count -= prescaled.to_le_bytes()[0];
        }

        Self::clock_pa7(r, controller_pins);
        if cycles > 1 {
            // After the second clock the synchronizer holds the static pin
            // on both sides, so later clocks cannot latch a new edge.
            Self::clock_pa7(r, controller_pins);
        }
    }

    const fn clock_pa7(r: &mut Registers, controller_pins: u8) {
        r.pa7_flag |= r.pa7_sample != r.pa7_stable && r.pa7_sample == r.rising_edge;
        r.pa7_stable = r.pa7_sample;
        let a = r.ports[0];
        r.pa7_sample = ((a.latch & a.ddr) | (controller_pins & !a.ddr)) & 0x80 != 0;
    }

    /// The selected chip's memory or I/O, with no side effects.
    #[must_use]
    pub fn peek(&self, address: u16, controller_pins: u8, switch_pins: u8) -> u8 {
        if address & 0x200 == 0 {
            return self.ram.bytes()[usize::from(address & 0x7f)];
        }
        let r = &self.registers;
        let [a, b] = r.ports;
        match address & 7 {
            0 => a.outputs() & controller_pins,
            1 => a.ddr,
            2 => (b.latch & b.ddr) | (switch_pins & !b.ddr),
            3 => b.ddr,
            4 | 6 => r.count,
            _ => (u8::from(r.free_running) << 7) | (u8::from(r.pa7_flag) << 6),
        }
    }

    pub fn read(&mut self, address: u16, controller_pins: u8, switch_pins: u8) -> u8 {
        let result = self.peek(address, controller_pins, switch_pins);
        if address & 0x204 == 0x204 {
            if address & 1 != 0 {
                self.registers.pa7_flag = false;
            } else if !self.registers.wrapped {
                self.registers.free_running = false;
            }
        }
        result
    }

    /// # Panics
    /// Panics if the board replaced RAM with an incompatible block.
    pub fn write(&mut self, address: u16, data: u8) {
        if address & 0x200 == 0 {
            assert!(self.ram.set(usize::from(address & 0x7f), data));
            return;
        }
        let r = &mut self.registers;
        let port = usize::from((address >> 1) & 1);
        match address & 0x15 {
            0 | 0x10 => r.ports[port].latch = data,
            1 | 0x11 => r.ports[port].ddr = data,
            4 | 5 => r.rising_edge = address & 1 != 0,
            _ => {
                r.count = data;
                r.divider = DIVIDERS[usize::from(address & 3)];
                r.remaining = 1;
                r.free_running = r.wrapped;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use top_state::file::FillProfile;

    fn riot() -> Riot {
        Riot::power_on(
            [3, 0, 0, 0],
            PowerOn {
                seed: 0,
                profile: FillProfile::Zeros,
            },
        )
    }

    fn clock(riot: &mut Riot, count: u16) {
        for _ in 0..count {
            riot.clock(0xff);
        }
    }

    #[test]
    fn a2600_timer_prescale_and_underflow() {
        for (index, divider) in (0_u16..).zip(DIVIDERS) {
            let mut r = riot();
            r.write(0x29c + index, 2);
            clock(&mut r, 1);
            assert_eq!(r.read(0x28c, 0xff, 0xff), 1);
            clock(&mut r, divider * 2 - 1);
            assert_eq!(r.read(0x284, 0xff, 0xff), 0);
            assert_eq!(r.peek(0x285, 0xff, 0xff), 0);
            clock(&mut r, 1);
            assert_eq!(r.read(0x284, 0xff, 0xff), 0xff);
            assert_eq!(r.read(0x285, 0xff, 0xff), 0x80);
            clock(&mut r, 1);
            assert_eq!(r.read(0x284, 0xff, 0xff), 0xfe);
            assert_eq!(r.read(0x285, 0xff, 0xff), 0);
        }
    }

    #[test]
    fn a2600_timer_rewrap_reload_and_preserved_phase() {
        let mut r = riot();
        clock(&mut r, 1023);
        assert_eq!(r.peek(0x284, 0xff, 0xff), 0);
        clock(&mut r, 1);
        assert_eq!(r.read(0x284, 0xff, 0xff), 0xff);
        clock(&mut r, 256);
        assert_eq!(r.read(0x284, 0xff, 0xff), 0xff);
        r.write(0x295, 10);
        assert_eq!(r.read(0x284, 0xff, 0xff), 10);
        assert_eq!(r.read(0x285, 0xff, 0xff), 0x80);
        clock(&mut r, 3);
        assert_eq!(r.read(0x284, 0xff, 0xff), 7);
        clock(&mut r, 5);
        assert_eq!(r.read(0x284, 0xff, 0xff), 7);
        clock(&mut r, 1);
        assert_eq!(r.read(0x284, 0xff, 0xff), 6);
    }

    #[test]
    fn a2600_port_readback_and_pa7_pipeline() {
        let mut r = riot();
        r.write(0x2b8, 0x80);
        r.write(0x2b9, 0x80);
        r.write(0x29a, 0x80);
        r.write(0x29b, 0x80);
        assert_eq!(r.peek(0x280, 0x7f, 0xff), 0x7f);
        assert_eq!(r.peek(0x282, 0xff, 0x7f), 0xff);
        r.clock(0x7f);
        r.clock(0x7f);
        assert_eq!(r.read(0x285, 0x7f, 0xff), 0);

        r.write(0x280, 0);
        r.clock(0xff);
        assert_eq!(r.read(0x285, 0xff, 0xff), 0);
        r.clock(0xff);
        assert_eq!(r.peek(0x285, 0xff, 0xff), 0x40);
        assert_eq!(r.read(0x287, 0xff, 0xff), 0x40);
        assert_eq!(r.read(0x285, 0xff, 0xff), 0);

        r.write(0x285, 0);
        r.write(0x281, 0);
        r.clock(0xff);
        assert_eq!(r.read(0x285, 0xff, 0xff), 0);
        r.clock(0xff);
        assert_eq!(r.read(0x285, 0xff, 0xff), 0x40);
    }
}
