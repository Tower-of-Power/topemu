// SPDX-License-Identifier: MPL-2.0
//! Atari POKEY — C012294, four-channel audio and I/O controller.
//!
//! # Used in
//!
//! Atari 8-bit computers, Atari 5200, Atari arcade boards and POKEY-equipped
//! Atari 7800 cartridges (official part and pinout \[3], single-source
//! deployment \[1] §§5, 13 and \[6]). The driver for each machine supplies
//! clocks, address decode, pin signals and board audio gains. The 5200 board
//! specification is #466 and the 7800 cartridge delta is #585.
//!
//! # Overview
//!
//! Four 8-bit dividers drive four waveform latches and a shared mono audio
//! terminal. The timers also feed IRQ and serial logic. An eight-input
//! comparator/counter measures pot charge time, and an independent 6-bit
//! keyboard scanner drives K0–K5 and senses KR1/KR2. The chip receives its
//! phase-2 clock from the caller. Nominal input clocks near 1.78977 MHz NTSC
//! and 1.77345 MHz PAL yield internal divisors 28 and 114 (official \[3],
//! consensus \[1]\[2]\[4]\[5]). All times below count POKEY input clocks.
//! The caller can present a different clock cadence and supplies pot and
//! keyboard sense levels and serial pin state at the corresponding chip time.
//!
//! In a constant span, `advance_constant_tail` replaces `clock_half` only
//! between bus or pin changes, with filters and timer-driven serial off.
//! Only muted, IRQ-disabled timers may pulse. A linked pair is watched as a
//! unit because a low pulse visits the high byte and a high pulse reloads
//! both. The span stops before keyboard or POT taps in use, timer strobes
//! and observable borrows. Noise advances to each pulse and the cut, and
//! pot charge advances once. Outside INIT, `advance_slow_visit` can replace
//! `Timers::clock` through one independent slow visit when no borrow or
//! waveform is pending, no fast byte underflows and the pipeline drains
//! before the cut. In that case `isolated_pulses` applies the same waveform
//! rule to the taps at the pulse, with no intermediate observer. Otherwise
//! run both pipelines normally. Call `clock_half` for the single-edge model.
//!
//! # Register / port map
//!
//! ```text
//! Offset  Read                  Write
//! $0      POT0                  AUDF1
//! $1      POT1                  AUDC1
//! $2      POT2                  AUDF2
//! $3      POT3                  AUDC2
//! $4      POT4                  AUDF3
//! $5      POT5                  AUDC3
//! $6      POT6                  AUDF4
//! $7      POT7                  AUDC4
//! $8      ALLPOT                AUDCTL
//! $9      KBCODE                STIMER
//! $A      RANDOM                SKRES
//! $B      $FF                   POTGO
//! $C      $FF                   unused
//! $D      SERIN                 SEROUT
//! $E      IRQST                 IRQEN
//! $F      SKSTAT                SKCTL
//!
//! AUDFn   [7:0] reload byte
//! AUDCn   [7] bypass poly5 gate   [6] choose poly4 over poly9/17
//!         [5] toggle instead of noise sample   [4] force DAC on
//!         [3:0] volume
//! AUDCTL  [7] poly9 instead of poly17   [6] fast timer 1   [5] fast timer 3
//!         [4] link 1→2   [3] link 3→4   [2] filter 1 from 3
//!         [1] filter 2 from 4           [0] ÷114 instead of ÷28
//! SKCTL   [7] force serial break        [6:4] serial clock mode
//!         [3] two-tone                 [2] fast pot scan
//!         [1] keyboard scan            [0] keyboard debounce
//! IRQEN   [7:0] BREAK, key, RX ready, TX ready, TX complete, timer 4, 2, 1
//! IRQST   same allocation as IRQEN, pending is 0
//! SKSTAT  [7] RX framing error   [6] keyboard overrun   [5] RX overrun
//!         [4] SID pin level      [3] Shift down         [2] key down
//!         [1] RX busy            [0] 1
//!         Bits 7, 6, 5, 3, 2 and 1 are active low.
//! KBCODE  [7] Control down       [6] Shift down         [5:0] scan code
//! ALLPOT  [7:0] 1 while the corresponding POT register tracks the counter
//! ```
//!
//! The selected chip decodes four local address bits. Reads and writes at
//! the same offset select different functions. Unassigned reads return
//! `$FF`, unused writes have no effect, and the write data at the three
//! strobe offsets is ignored. Reads have no acknowledge side effects.
//! SKRES sets SKSTAT[7:5] to ones and leaves the IRQ latches alone
//! (official \[3] sheets 15–32, single-source \[1] p.103 and pp.436–452,
//! consensus for register assignments \[2]\[4]\[5]).
//!
//! # Behaviour and quirks
//!
//! 1. **Cold state, initialization and prescalers.** The part has no reset
//!    input. A reproducible cold instance follows Altirra with AUDF1–4,
//!    AUDC1–4, AUDCTL, SKCTL and IRQEN zero, IRQST `$F7`, KBCODE, SERIN,
//!    SEROUT, ALLPOT and POT0–7 zero, and SKSTAT `$7F` for inactive keys
//!    and high SID. The Altirra cold profile initializes the active-low
//!    framing-error latch to zero, so it reads asserted before any byte
//!    has arrived. SKRES clears this startup flag. Timer bytes start at
//!    zero with no borrow in flight. Waveform and filter latches start
//!    at one, with all DACs at zero volume.
//!    The serial output machine is idle, with its stored bit zero in this
//!    cold profile. Cold RANDOM is `$FF`. Physical power-on state is
//!    indeterminate (single-source \[1] pp.103–104, \[2], U-1935).
//!
//!    SKCTL[1:0]=0 is INIT. It holds the two prescalers, resets the noise
//!    generators and keyboard scan, and resets the serial frame machinery.
//!    It preserves programmed audio registers, divider bytes, audio latches,
//!    KBCODE, SERIN, IRQEN and the latched IRQ sources. Slow timers stop
//!    counting but already pending borrows can finish. Fast timers continue,
//!    subject to async serial receive control for timers 3/4. The timer
//!    prescalers free-run independently of the AUDCTL mux. Following an
//!    INIT exit at bus cycle S, the Altirra 4.40 chip ticks are S+22+28k
//!    and S+81+114k, respectively, starting with k=0. Neither STIMER nor
//!    AUDCTL changes that phase. From a zero counter, those first ticks
//!    yield visible unlinked timer IRQ flags at S+25 and S+84 in this
//!    profile. The manual reports S+24 and S+83 on hardware. Keyboard and
//!    pot scan use the ÷114 tap regardless of AUDCTL. A short INIT pulse
//!    uses the same restart phase in the model (single-source \[1]
//!    pp.103–105, 111, \[2], U-1936).
//!
//! 2. **Timer clocks, underflows and reloads.** A visit decrements the
//!    current byte. A decrement of zero wraps to `$FF` and starts a
//!    three-input-clock borrow pipeline. The completed borrow at F is the
//!    timer pulse used by IRQ, the waveform path and other chip consumers.
//!    Channels 1 and 3 can use one visit per input clock. All unlinked slow
//!    channels share the currently selected ÷28 or ÷114 phase. An unlinked
//!    pulse reloads its own AUDF byte for future visits. In bus-cycle terms
//!    the reload deadline is F−1. A write strictly before the deadline
//!    feeds the reload. At F the new countdown is ready, and its next visit
//!    is strictly after F. With no intervening control changes, the pulse
//!    spacing is AUDF+4 fast or (AUDF+1) × divisor slow. Divide these pulse
//!    rates by two only when computing the pitch of a pure square wave
//!    (consensus for periods \[1]\[2]\[4]\[5], single-source for reload
//!    deadlines \[1] pp.104–110 and \[2]).
//!
//!    Reading IRQST on F sees the published flag. AUDF writes change the
//!    reload source and leave elapsed increments intact. AUDCTL can change
//!    the clock feeding a live byte or route a low borrow to the high byte.
//!    Preserve elapsed counts, the phases of both slow clocks and a
//!    borrow already in flight across these changes. Subsequent visits use
//!    the new clock or linkage. Prefer this phase-preserving model for
//!    live writes within a borrow, where Altirra has partial coverage
//!    (single-source \[2], U-1937).
//!
//! 3. **Linked counters.** AUDCTL[4] joins 1→2, and [3] joins 3→4.
//!    Timer 1 or 3 remains the low byte, driven by its selected input.
//!    The low byte free-runs through underflow. Its completed borrow F
//!    clocks the high byte instead of the high byte's ordinary prescaler.
//!    Nonterminal low pulses are therefore 256 low visits apart. A high
//!    underflow completes at F+3, fires the high channel and reloads both
//!    bytes by the high channel's reload deadline. The reload cancels
//!    further free-running counts of the low byte, with no synthetic low
//!    pulse. Low pulses still feed their own channel and, for timer 1,
//!    IRQ and two-tone logic. The high pulse repeats after N+7 fast input
//!    clocks or (N+1) × divisor slow clocks, where N is low AUDF plus
//!    256 × high AUDF. After each paired reload the low byte first visits
//!    its programmed interval and emits high AUDF+1 pulses before the next
//!    paired reload, including the pulse that causes it. For example,
//!    with N=`$0140` the low byte first counts from `$40`, then wraps after
//!    another 256 visits, and the high pulse follows the second low pulse
//!    by three input clocks. Audio waveform and volume do not participate
//!    in chaining (consensus for pairing and periods \[1]\[2]\[4]\[5],
//!    single-source for the low pulse timing \[1] pp.105–106, \[2]).
//!
//! 4. **STIMER.** For a strobe on bus cycle T, all four reload deadlines
//!    are T+3. Use AUDF writes through T+2. The effective counter reload
//!    and preset of all four waveform latches to one are visible at T+4
//!    in the digital model. The filter sample latches, prescaler phase,
//!    polynomial phase, IRQ flags and serial phase are retained. STIMER
//!    itself emits no borrow. A strobe up through F−4 can suppress a
//!    pending timer pulse at F; a later write still reloads but cannot
//!    preempt that pulse. On the cycle of the effective reload, reload
//!    wins over a fresh countdown visit. A new STIMER strobe supersedes
//!    a strobe that has yet to reach its T+3 stage (single-source \[1]
//!    pp.108–110, \[2], U-1937).
//!
//!    For AUDF1 zero at fast clock, a strobe at T yields unlinked timer 1
//!    pulses at T+8, +12 and +16. With AUDF1 and AUDF2 zero and linked,
//!    the first timer 1 and 2 pulses are T+8 and T+11, and the next ones
//!    T+15 and T+18. The first paired reload after the strobe has its last
//!    admissible AUDF write at T+9. A timer using a slow prescaler first
//!    consumes the next visit after the effective reload. These phase
//!    rules follow Altirra (single-source \[1] pp.108–110, \[2], U-1937).
//!
//! 5. **Polynomials and RANDOM.** Number state bits from the least
//!    significant end, starting at zero. Each row gives the recurrence
//!    from a zero state. Shift right by one each input clock, inserting
//!    the XNOR of the two old tap bits at the high end. The audio tap is
//!    read from the resulting state. The all-ones state would lock up.
//!
//!    ```text
//!    Width    Tap bits    Period     Audio tap     RANDOM bits, complemented
//!       4       0,1           15         0          —
//!       5       0,2           31         0          —
//!       9       0,5          511         0          7:0
//!      17       0,5      131,071         8         15:8
//!    ```
//!
//!    The polynomials in delay notation are 1+x³+x⁴, 1+x³+x⁵,
//!    1+x⁴+x⁹ and 1+x¹²+x¹⁷, respectively. All channels use these same
//!    free-running streams. In the reference profile the two long streams
//!    advance in parallel and AUDCTL[7] selects the visible stream for
//!    RANDOM and for subsequent audio sampling without restarting either.
//!    The manual describes a common physical register with a bypassable
//!    section. A live width switch therefore has model-defined phase
//!    until confirmed on silicon (single-source \[1] pp.111–112,
//!    App. A and \[2], U-1938).
//!
//!    For INIT exit S, let state n be the result of n shifts from zero.
//!    Index it modulo its period, including for negative n. RANDOM at
//!    S+n for n≥0 uses state n after the INIT-exit write takes effect.
//!    For example in poly9 mode RANDOM reads
//!    `$FF,$FF,$7F,$3F,$1F` at S through S+4 after a settled INIT.
//!    The output inverts all eight visible bits and reading it never
//!    clocks the generator. On entering INIT, the prior stream still
//!    advances for readback while its top bits progressively become ones.
//!    At offset d input clocks after the INIT write, force the upper
//!    clamp(d−1, 0, 8) bits of the otherwise normal RANDOM value to
//!    ones. It is fully `$FF` by offset 9. Altirra re-seeds both streams
//!    on every INIT exit. Use those phases even for a short INIT pulse,
//!    which can leave residual silicon state (hw-measured poly9 sample
//!    pattern reported in \[1] p.112 and \[2]; single-source for exact
//!    model phases \[2], U-1938).
//!
//! 6. **Waveform and high-pass paths.** For a completed borrow at F after
//!    INIT exit S, channel c (1–4) uses polynomial state number
//!    F−S−(c−1) for the noise sample and one earlier state for the poly5
//!    gate. If AUDC[7] is clear, the poly5 tap must be one for a waveform
//!    update. Otherwise every borrow updates it. An admitted pulse
//!    toggles the waveform latch with AUDC[5]=1, or replaces it with the
//!    selected noise bit with [5]=0. AUDC[6] picks poly4 when set and the
//!    long stream selected by AUDCTL[7] when clear. The waveform latch
//!    takes effect at F+2. Altirra 4.40 renders all taps as one during
//!    INIT. The manual describes settled taps 0, 1, 0, 0 for 4, 5, 9, 17,
//!    respectively (single-source \[1] pp.106–108, 111–112, \[2],
//!    U-1938). MAME uses a common tap phase across channels \[5].
//!
//!    A timer 3 borrow updates channel 1's filter latch at F+½; a timer
//!    4 borrow does the same for channel 2. The latch takes the target's
//!    current waveform bit at that instant. This path is 1½ clocks
//!    earlier than the source channel's normal waveform edge. A filter
//!    uses the timer, even if its source DAC is muted. When disabled its
//!    filter latch is forced to one, so the low channel's digital output
//!    is inverted. Re-enabling retains that one until the next sample.
//!    The digital gate for channels 1 and 2 is waveform XOR filter latch;
//!    for channels 3 and 4 it is the waveform latch alone. Volume-only
//!    (AUDC[4]) forces the final gate on after this logic. It and zero
//!    volume leave hidden waveform and filter clocks running. At a given
//!    output timestamp apply due waveform edges and register writes before
//!    publishing the level held until the next edge, with the half-cycle
//!    filter edge kept at its own timestamp. A borrow already assigned an
//!    output time uses the audio controls in effect at that output edge
//!    (single-source \[1] pp.107–109, \[2], U-1939).
//!
//! 7. **IRQ and status.** IRQST bits 0, 1 and 2 latch completed borrows of
//!    timers 1, 2 and 4. Timer 3 has no dedicated bit. For bits 0–2 and
//!    4–7, an event with its IRQEN bit set latches IRQST low. Disabled
//!    sources discard events. Writing an IRQEN bit to zero clears the
//!    associated pending latch to one, including on an all-zero write.
//!    Writing a one leaves the pending latch at its current value.
//!    Re-enabling does not replay a discarded event. IRQST[3] is a live
//!    indication of transmitter idle even with IRQEN[3]=0. The output
//!    pin /IRQ asserts only if any bit of IRQEN AND (inverted IRQST) is
//!    set. Enabling bit 3 while idle can therefore assert the pin
//!    immediately. The chip publishes a pin level; CPU interrupt
//!    recognition and board routing are external.
//!
//!    Use the effective IRQEN byte at the completed event, with scheduled
//!    events first and a same-timestamp bus write applied afterward.
//!    IRQEN writes immediately recompute the pin from remaining pending
//!    sources. The manual reports a wider hardware enable/disable
//!    aperture and CPU acknowledge variation. The reference does not
//!    model that aperture as a chip IRQEN pipeline (official mapping
//!    \[3], consensus active-low flags \[1]\[2]\[4]\[5], single-source
//!    timing \[1] pp.123–124, 449–450 and \[2], U-1940).
//!
//! 8. **Keyboard scan and BREAK.** SKCTL[1] enables a six-bit counter
//!    beginning at zero. At each ÷114 tap, sample KR1 for the current
//!    code and any applicable KR2 input, then advance modulo 64. Use
//!    asserted sense levels at the pins; external key arrays, ghosting
//!    from shared switch paths and input selection determine the pin
//!    signals. Clearing scan enable holds the counter at zero, clears
//!    the state machine to Idle and releases SKSTAT[2] to one. It
//!    preserves KBCODE, Shift/Control/BREAK latches and pending IRQ
//!    status. Re-enable starts from code zero on the next tap.
//!
//!    The comparator supplies the same match signal to all four states.
//!    With debounce on, it matches only the captured code. With debounce
//!    off (SKCTL[0]=0), every sample counts as a match, including release
//!    samples at other codes in Held and Confirm release. Changing
//!    debounce alone preserves the current scan position and state.
//!
//!    - Idle. A pressed sample saves the current scan code for comparison
//!      and enters Confirm press.
//!    - Confirm press. A matching pressed sample accepts the *current*
//!      code and enters Held. A matching released sample or a different
//!      pressed sample returns to Idle. A different released sample waits.
//!    - Held. A matching released sample enters Confirm release. All
//!      other samples leave it Held.
//!    - Confirm release. A matching released sample returns to Idle and
//!      raises SKSTAT[2]. A matching pressed sample returns to Held.
//!      A different code leaves the state unchanged.
//!
//!    Acceptance puts the scan code and the current latched Shift and
//!    Control bits into KBCODE and clears SKSTAT[2]. It also requests the
//!    key IRQ. If it is already pending, clear the sticky SKSTAT[6]
//!    keyboard overrun flag and still overwrite KBCODE. Reading KBCODE
//!    leaves the latch and status intact. Release changes no KBCODE or
//!    IRQ bits. There is no autonomous typematic repeat.
//!
//!    Sample KR2 at code `$00` for Control, `$10` for Shift, and `$30`
//!    for BREAK before KR1 processing on those cycles. Shift also updates
//!    SKSTAT[3] independently of key acceptance. For BREAK, only a new
//!    assertion relative to the last sample at `$30` requests IRQST[7].
//!    Release rearms the edge detector. A held input does not retrigger,
//!    including if the IRQ enable changes after its first assertion.
//!    SKCTL[0] does not affect the KR2 path (official scanner \[3],
//!    single-source exact state and phase \[1] pp.124–129 and \[2]).
//!
//!    **5200 pin-level fixture.** With debounce off and idle KR2, hold
//!    keypad 0 (board keypad value v=2), asserting KR1 at `$04/$05` and
//!    `$24/$25`. Starting in Idle, `$04` enters Confirm press, `$05`
//!    latches KBCODE and enters Held, `$06` enters Confirm release, and
//!    `$07` returns to Idle. The same sequence from `$24` latches `$25`
//!    32 scan ticks after `$05`. With debounce on, the duplicate
//!    assertions reject a steady key from Idle. In general, a four-bit
//!    board keypad value v produces KR1 at 2v, 2v+1, 2v+`$20` and 2v+`$21`.
//!    A continuously asserted KR2, as with the top trigger, is sampled as
//!    all three functions. It sets Shift and Control in any subsequent
//!    accepted key after the corresponding sample, and requests BREAK at
//!    the first enabled `$30` edge. KR1 can stay idle throughout.
//!    The board owns the keypad-to-pin conversion and controller selection.
//!    Atari800 approximates acceptance at frame cadence. MAME reproduces
//!    the duplicate KR1 pairs but only couples the top trigger to Shift
//!    in its 5200 pin callback (consensus on duplicate scan codes
//!    \[1] pp.411–412, \[2]\[4]\[5], single-source exact phase and KR2
//!    behavior \[1]\[2], U-1941).
//!
//! 9. **Pot scan.** POTGO restarts the common count at zero even if a
//!    measurement is still active. Recompute the initial ALLPOT bits
//!    from which inputs are below threshold. Preserve charge and
//!    completed POT latches. An already high input stays at its old POT
//!    value. Release the discharge switch during the scan. Until timeout
//!    update each comparator at input-clock cadence, even between ÷114
//!    taps. A low input tracks the common count. On the rising comparator
//!    crossing, copy the stable count into `POTn` and clear the associated
//!    ALLPOT bit. A drop below threshold during a scan resumes tracking.
//!    Once all comparators cross, the common count still runs to timeout.
//!    When it expires, any tracking channels get the terminal count and
//!    ALLPOT clears. The discharge switch is on only while idle in slow
//!    mode. It is off whenever fast mode is selected, even between scans.
//!
//!    - Slow mode consumes the next ÷114 tap after POTGO, then one per
//!      114 input clocks. INIT suspends counter visits while comparators
//!      can still latch. The regular stock scan terminates at 228 (`$E4`).
//!      At the transition from 227 to 228 a tracking read shows `$E0`,
//!      then `$E4` on the next read cycle, then ALLPOT clears one cycle
//!      later. For Altirra bus phase, the transitional read is one
//!      cycle before the effective ÷114 tap.
//!    - Fast mode consumes one visit per input clock and runs in INIT.
//!      The first count step takes effect at T+3 for POTGO on T.
//!      Detection at 228 pipelines one additional visit. The timeout
//!      stores 229 (`$E5`) and ALLPOT is zero at T+231. MAME's fixed
//!      228 limit in both modes differs from this reference.
//!    - A tracking read on the transitional cycle returns the bitwise AND
//!      of adjacent counter values. In fast mode apply this on each
//!      active read using the current count and current count+1. In slow
//!      mode apply it only on the cycle before the next active tap.
//!      Reads of completed latches return all captured bits, including
//!      odd values. Changing SKCTL[2] preserves count, charge and
//!      latches. Advance old analog/fast timing through the write plus
//!      two clocks before switching; rebase slow counting at the current
//!      ÷114 phase on returning to slow. Leaving INIT resumes slow timing
//!      from its newly reset phase.
//!
//!    For a deterministic charge approximation, the reference uses a
//!    threshold of `$40000000`, a cap at `$96666666`, and subtracts
//!    `$03936C71` per discharge clock to a floor of zero. Each charging
//!    cycle adds the caller-selected rate and clamps at the cap. A
//!    reference-style position p in units of 1/65536 slow ticks maps to
//!    floor((threshold × 65536)/(114 × max(1,p))) charge units per
//!    clock, clamped to the threshold. Use 64-bit intermediates for
//!    both products. An open input has zero charging rate. Grounding
//!    clears charge immediately and reopens tracking if
//!    active. This models residual charge on restart without prescribing
//!    controller calibration or external circuitry (official strobe and
//!    normal timing \[3], consensus normal limit \[1]\[2]\[4]\[5],
//!    single-source detailed charge/fast/transition model \[1] pp.129–132,
//!    \[2], U-1942).
//!
//! 10. **Serial registers, timer interaction and pin timing.** The serial
//!     frame is a low start bit, eight bits least significant first and
//!     a high stop bit. SID is the raw input level on SKSTAT[4] regardless
//!     of clock mode. In the following clock table, timer clocks are
//!     divided by two for the bit shifters. External clock means a
//!     bidirectional clock pin configured as an input.
//!
//!     ```text
//!     SKCTL[6:4]    Receive clock       Transmit clock     I/O clock output
//!         000        External             External         —
//!         001        Timer 4 (async)      External         —
//!         010        Timer 4              Timer 4          Timer 4
//!         011        Timer 4 (async)      Timer 4          —
//!         100        External             Timer 4          —
//!         101        Timer 4 (async)      Timer 4          —
//!         110        Timer 4              Timer 2          Timer 4
//!         111        Timer 4 (async)      Timer 2          —
//!     ```
//!
//!     At bit-clock boundaries transmit advances on rising edges and
//!     receive samples on falling edges for a shared clock. With an
//!     internal output source, Altirra toggles the output clock phase on
//!     the selected timer pulse and commits a rising-edge shifter event
//!     two chip clocks later. With async receive, SKCTL[4] holds timers
//!     3/4 at reload until a start edge. A borrow already in flight can
//!     finish. A start edge releases the timers; the first timer 4 pulse
//!     samples the start bit and every second pulse samples subsequent
//!     bits. The 19th pulse takes the stop bit, commits the receive byte
//!     and returns 3/4 to the wait state. Modes 011 and 101 share the
//!     stalled timer as the transmit clock while waiting for a start bit.
//!
//!     SEROUT is one write latch, initially invalid. A second write
//!     before the next shifter load overwrites the first. On the first
//!     transmit bit edge with pending data and an empty shifter, move the
//!     byte into the shifter, invalidate the write latch, and drive the
//!     start bit. This sets IRQST[3] to one and requests IRQST[4]. The
//!     shifter can take another byte immediately after the stop cell. If
//!     it has none, it becomes idle and IRQST[3] goes low. If it has
//!     another byte, IRQST[3] stays high and it requests IRQST[4] again.
//!     Writing SEROUT alone leaves both flags unchanged. On the input
//!     side, SKSTAT[1] goes low when the start is sampled and high when
//!     the stop is sampled. Commit SERIN and request IRQST[5] even on a
//!     low stop bit, which clears sticky SKSTAT[7]. Overwriting SERIN
//!     with receive IRQ already pending also clears sticky SKSTAT[5].
//!     A read of SERIN never acknowledges reception.
//!
//!     SKCTL[6:4]=000 resets internal serial clock phase. INIT aborts
//!     shifter activity, invalidates the transmit queue, sets receive
//!     idle and reports transmit complete, retaining the receive byte
//!     and last transmitted bit. SKCTL[7] forces the output pin low in
//!     ordinary mode. An unconnected input can be supplied as high and
//!     no external clock edges need be supplied. The chip still runs
//!     its internal serial clocks and exposes the flags; software can
//!     observe them without an attached serial device. Expansion-port
//!     wiring and peripheral protocols have their own specification
//!     (official data and flags \[3], single-source details \[1]
//!     pp.112–124 and \[2], U-1943).
//!
//! 11. **Two-tone.** SKCTL[3] gives serial output a separate divide-by-two
//!     stage. A timer 2 pulse always clocks it. A timer 1 pulse clocks it
//!     when the serial shifter bit is one and force BREAK is clear. If
//!     both pulses are eligible on the same cycle there is one clock.
//!     Force BREAK now selects timer 2 alone. Disabling two-tone clears
//!     the divide-by-two stage. STIMER does not clock or clear it. This
//!     data selection is independent of audio waveform controls.
//!
//!     Each accepted two-tone clock also schedules a reload of timers 1
//!     and 2 at F+2, where F is the timer pulse. Apply both current AUDF
//!     values and clear pending timer 1/2 borrows. This reload has no
//!     waveform preset. A borrow at the exact resync time is suppressed;
//!     one clock earlier it is still effective and can schedule a second
//!     resync one clock after the first. With only fast timer 1 resyncing
//!     and AUDF1 zero, the pulses after STIMER move to T+8, +14, +20.
//!     Slow clock reload latency usually fits before the next prescaler
//!     tick. This behavior applies even if the serial pin is unconnected
//!     (single-source \[1] pp.109–110, 122–123 and \[2], U-1943).
//!
//! 12. **Native audio transport and mix.** The four integer stems are the
//!     current gated DAC codes 0–15. Zero means the DAC is off or
//!     programmed zero. Emit or retain their native edge times in input
//!     half-clocks, keeping changes from the high-pass path. The pin
//!     voltage falls as enabled volume rises. For the Altirra 4.40
//!     nonlinear transfer, count the set bits across the four gated
//!     codes as n0 through n3, one count 0–4 for each bit position.
//!     Define x = (12n0 + 26n1 + 56n2 + 112n3) / 824. The normalized
//!     signed excursion from the all-off level is
//!
//!     ```text
//!     x ≤ 0.14   →  −2.1 × x
//!     x > 0.14   →  −2.1 × [0.14 + (1 − exp(−2.85 × (x − 0.14)))/2.85]
//!     ```
//!
//!     Altirra 4.40 uses the scale 2.1. The manual's unity-normalized
//!     fit uses 2.171. The `TopEmu` mixed level is the excursion times
//!     32767 rounded to the nearest integer, with ties away from zero.
//!     Use the following exact integer levels at runtime. Both tables
//!     have row k = n2 + 2n3. Choose the group for n1 and the column
//!     within that group for n0, from 0 to 4.
//!
//!     ```text
//!                 n1=0 (n0 0–4)            |           n1=1 (n0 0–4)            |           n1=2 (n0 0–4)
//!      0       0  -1002  -2004  -3006  -4008 |  -2171  -3173  -4175  -5178  -6180 |  -4342  -5345  -6347  -7349  -8351
//!      1   -4676  -5679  -6681  -7683  -8685 |  -6848  -7850  -8852  -9853 -10826 |  -9019 -10018 -10984 -11911 -12800
//!      2   -9353 -10344 -11297 -12211 -13088 | -11452 -12360 -13230 -14066 -14867 | -13372 -14202 -14998 -15761 -16493
//!      3  -13652 -14471 -15256 -16009 -16731 | -15383 -16131 -16848 -17537 -18197 | -16965 -17649 -18304 -18933 -19537
//!      4  -17196 -17870 -18517 -19137 -19733 | -18622 -19238 -19829 -20397 -20941 | -19926 -20489 -21029 -21547 -22045
//!      5  -20116 -20671 -21204 -21715 -22206 | -21291 -21799 -22286 -22753 -23201 | -22365 -22829 -23274 -23701 -24111
//!      6  -22522 -22979 -23418 -23839 -24243 | -23490 -23908 -24309 -24694 -25063 | -24374 -24757 -25123 -25475 -25813
//!      7  -24504 -24881 -25242 -25589 -25922 | -25301 -25646 -25976 -26294 -26598 | -26030 -26345 -26647 -26937 -27215
//!      8  -26137 -26447 -26745 -27031 -27305 | -26794 -27078 -27350 -27611 -27862 | -27394 -27654 -27903 -28142 -28371
//!      9  -27482 -27738 -27984 -28219 -28445 | -28024 -28257 -28482 -28697 -28904 | -28518 -28732 -28937 -29134 -29323
//!     10  -28591 -28802 -29004 -29198 -29384 | -29037 -29229 -29414 -29592 -29762 | -29444 -29621 -29790 -29952 -30107
//!     11  -29504 -29678 -29844 -30004 -30158 | -29872 -30030 -30183 -30329 -30469 | -30207 -30353 -30492 -30625 -30754
//!     12  -30257 -30400 -30537 -30669 -30795 | -30559 -30690 -30816 -30936 -31052 | -30836 -30956 -31070 -31180 -31286
//!     ```
//!
//!     ```text
//!                 n1=3 (n0 0–4)            |           n1=4 (n0 0–4)
//!      0   -6514  -7516  -8518  -9520 -10506 |  -8685  -9687 -10666 -11606 -12507
//!      1  -11141 -12061 -12944 -13791 -14604 | -13088 -13929 -14736 -15510 -16253
//!      2  -15127 -15885 -16613 -17310 -17980 | -16731 -17424 -18089 -18727 -19339
//!      3  -18411 -19036 -19635 -20210 -20762 | -19733 -20304 -20851 -21377 -21881
//!      4  -21117 -21632 -22125 -22599 -23054 | -22206 -22676 -23128 -23561 -23976
//!      5  -23346 -23770 -24177 -24568 -24942 | -24243 -24631 -25003 -25360 -25702
//!      6  -25183 -25533 -25868 -26189 -26498 | -25922 -26242 -26548 -26842 -27124
//!      7  -26696 -26984 -27261 -27525 -27780 | -27305 -27569 -27821 -28063 -28296
//!      8  -27943 -28181 -28408 -28626 -28836 | -28445 -28662 -28870 -29069 -29261
//!      9  -28971 -29166 -29354 -29533 -29706 | -29384 -29563 -29734 -29898 -30056
//!     10  -29817 -29978 -30133 -30281 -30423 | -30158 -30305 -30446 -30582 -30711
//!     11  -30515 -30647 -30774 -30897 -31014 | -30795 -30916 -31033 -31144 -31251
//!     12  -31089 -31198 -31303 -31404 -31500 | -31320 -31420 -31516 -31608 -31696
//!     ```
//!
//!     Add gated DAC contributions before applying the compression.
//!     Unequal DAC bit weights matter even if the sum of the four codes
//!     is the same. A steady or ultrasonic channel contributes bias
//!     before compression and can change the audible output of other
//!     channels. Use the four stems for inspection and the pin mix for
//!     normal playback. Board AC coupling, external audio sources, amplifier
//!     gain and anti-aliased conversion to 48 kHz belong in the machine
//!     audio path and `top-audio`. To resume between native edges, preserve
//!     counter and polynomial phases, pending borrows and reloads, current
//!     DAC codes, waveform/filter latches and outstanding half-clock
//!     output transitions. Input and serial progress likewise survives
//!     across a save and restore (project determinism contract).
//!
//!     The bit weights and pin compression are based on published
//!     800XL scope measurements (hw-measured \[1] App. E, pp.512–513).
//!     The fit is single-source \[2]; Atari800's nonlinear audio path
//!     uses a table indexed by summed code and MAME offers a different
//!     resistor/load approximation \[4]\[5] (U-1944).
//!
//! 13. **Computer keyboard and SIO.** Drive KR1 for normal keys, with
//!     Control, Shift and BREAK in the KR2 column on rows $00–07,
//!     $10–17 and $30–37. Shared switch paths can form phantom keys.
//!     For example, L, J and V also close Help as seen by the scan.
//!     Supply the resolved levels through the six-bit scan callback
//!     and use the debounce and IRQ rules in §8. A full scan is
//!     64 × 114 input clocks. Matrix wiring belongs to #1808.
//!     (Consensus on matrix scan, single-source on the ghost example
//!     and precise sampling. \[1] pp.125–128, \[2]\[4]\[5])
//!
//!     Standard disk SIO sends with SKCTL=$23 and receives with $13.
//!     AUDF3/4=$28/$00 and AUDCTL=$28 link 3+4 at the input clock.
//!     The settled timer 4 period is 47 input clocks (§2), giving
//!     94 clocks per bit, about 19,040 baud NTSC or 18,866 baud PAL.
//!     An 810 times its own bits and ignores the clock lines. Advance
//!     the chip through DMA, WSYNC and blanking. Apply resolved SID
//!     changes at their timestamps and observe SOD after timer events
//!     and writes. Command, motor and response timing belong to #1810
//!     and #1811. (Single-source for setup and rates. \[1] pp.115–121,
//!     217–224, 282, 289–290; \[2])
//!
//!     - **U-1840.** The standard turnaround waits for the final byte
//!       to load and for transmit complete, then selects async receive
//!       before the first reply. SID falling releases 3+4 and establishes
//!       the receive phase anew. No in-flight output bit needs a mode
//!       handoff in this exchange. Keep the current choices for
//!       deliberately switching a live shifter and for false starts.
//!       (Single-source. \[1] pp.113–114, 118–121, 223; \[2])
//!     - **U-1841.** Disk transfers have two-tone disabled. Cassette
//!       playback supplies baseband SID. Recording uses two-tone SOD
//!       and the F+2 timer 1/2 resync from §11. The manual documents
//!       that delay and the initial pulse after STIMER, leaving the
//!       exact STIMER/resync tie unconfirmed. Keep the existing
//!       STIMER-wins choice. The pot-mode pipeline is independent
//!       of SIO. (Single-source. \[1] pp.106–110, 122–123, 129–132; \[2])
//!     - **U-1943.** Use the rising clock phase for transmit and the
//!       odd timer 4 pulses from the SID start edge for async receive.
//!       Mode 000 resets the clock dividers, INIT aborts the frame
//!       and flushes the transmit latch while retaining the last SOD
//!       bit, and disabling two-tone clears its phase. Standard SIO
//!       observes the byte and IRQ transitions in §10. First external
//!       clock edges, mid-byte INIT/mux transitions and two-tone ties
//!       retain the current choices. Altirra's byte receive path,
//!       Atari800's scheduled byte IRQs and MAME's different serial
//!       model give no independent confirmation of those phases.
//!       (Single-source. \[1] pp.113–123; \[2]\[4]\[5])
//!
//!     **Serial witnesses.** Trace SID, SOD, SERIN, IRQST[5:3],
//!     SKSTAT[7,5,4,1] and /IRQ on both machine clocks.
//!
//!     - With $23 and the disk divider, transmit $4F. Expect a low
//!       start, data 1,1,1,1,0,0,1,0 and a high stop, in 94-clock
//!       cells. SEROUT alone leaves the flags unchanged. On the
//!       shifter load IRQST[4] goes low if enabled and IRQST[3]
//!       goes high. Queue a second byte before the first stop cell
//!       ends, acknowledge ready between loads, and observe complete
//!       only once both full stop cells have elapsed.
//!     - Select $13 after the final stop cell and inject an 810-style
//!       $41 ACK on SID at 52 µs per bit (26 nominal 810 clocks),
//!       with no external clock transitions. Sweep its initial phase
//!       across one POKEY input clock. Repeat with synthetic 94-clock
//!       cells, aligned to the chip clock from a
//!       held timer pair. Check SKSTAT[4] at each line change and
//!       SKSTAT[1] low at the first timer 4 sample, 47 clocks from
//!       the start. Sample 19 at 893 clocks commits SERIN=$41, lowers
//!       enabled IRQST[5] and restores SKSTAT[1] high. Try a second
//!       start immediately after a valid stop cell. A low stop commits
//!       the byte and clears SKSTAT[7]. Receiving again with IRQST[5]
//!       pending overwrites SERIN and clears SKSTAT[5], even if the
//!       previous SERIN was read. Acknowledge via IRQEN, clear sticky
//!       errors via SKRES and confirm a subsequent valid byte.
//!     - Compare continuous, split and restored traces around the
//!       start edge, stop sample and turnaround. For cassette record,
//!       use the ÷28 clock with AUDF1=$05 and AUDF2=$07. Check
//!       settled SOD periods of 336 clocks for mark and 448 for space,
//!       and the associated timer 1/2 resync. For cassette
//!       playback check raw SID on SKSTAT[4] before setting the receive
//!       divisor. (Derived witnesses. \[1] pp.113–123, 223, 289.)
//!
//!     **Interface changes for the computers: none.** Use
//!     [`Pokey::clock_half`] for KR1/KR2, [`Pokey::set_pot_inputs`] for
//!     paddles, [`Pokey::set_serial_inputs`] for SID and external clock,
//!     [`Pokey::serial_output`] for SOD, [`Pokey::serial_clock_output`]
//!     for the driven bidirectional clock and [`Pokey::irq_asserted`]
//!     for /IRQ. These disk and cassette exchanges require no shared
//!     bit clock. A peripheral that uses the separate SIO CLOCK OUT
//!     as its bit clock requires its own contract (\[1] pp.115, 347, 360).
//!
//! # Known unknowns
//!
//! - [U-1840] — Serial clock and shifter handoff.
//! - [U-1841] — Coincident reload and mode-change stages.
//! - [U-1935] — Cold latches and board-to-board power-on variance.
//! - [U-1936] — Prescaler restart phases and short INIT pulses.
//! - [U-1937] — Live divider mux changes and STIMER overlap with borrows.
//! - [U-1938] — Noise phase when changing width or pulsing INIT.
//! - [U-1939] — Filter and waveform edges across closely timed audio writes.
//! - [U-1940] — IRQEN setup/hold aperture and /IRQ propagation.
//! - [U-1941] — Keyboard sample boundaries and overlapping keypad inputs.
//! - [U-1942] — Pot comparator/count collision, clock changes and discharge.
//! - [U-1943] — Serial edge/reset details on the expansion pins.
//! - [U-1944] — DAC fit across chip revisions and output loads.
//!
//! [U-1840]: https://github.com/Tower-of-Power/topemu/blob/main/docs/unknowns/U-1840-pokey-serial-mode-handoff.md
//! [U-1841]: https://github.com/Tower-of-Power/topemu/blob/main/docs/unknowns/U-1841-pokey-overlapping-reloads.md
//! [U-1935]: https://github.com/Tower-of-Power/topemu/blob/main/docs/unknowns/U-1935-pokey-cold-latches.md
//! [U-1936]: https://github.com/Tower-of-Power/topemu/blob/main/docs/unknowns/U-1936-pokey-prescaler-init-phase.md
//! [U-1937]: https://github.com/Tower-of-Power/topemu/blob/main/docs/unknowns/U-1937-pokey-timer-write-overlap.md
//! [U-1938]: https://github.com/Tower-of-Power/topemu/blob/main/docs/unknowns/U-1938-pokey-polynomial-phase.md
//! [U-1939]: https://github.com/Tower-of-Power/topemu/blob/main/docs/unknowns/U-1939-pokey-audio-edge-order.md
//! [U-1940]: https://github.com/Tower-of-Power/topemu/blob/main/docs/unknowns/U-1940-pokey-irqen-aperture.md
//! [U-1941]: https://github.com/Tower-of-Power/topemu/blob/main/docs/unknowns/U-1941-pokey-key-sample-edges.md
//! [U-1942]: https://github.com/Tower-of-Power/topemu/blob/main/docs/unknowns/U-1942-pokey-pot-transition.md
//! [U-1943]: https://github.com/Tower-of-Power/topemu/blob/main/docs/unknowns/U-1943-pokey-serial-pin-timing.md
//! [U-1944]: https://github.com/Tower-of-Power/topemu/blob/main/docs/unknowns/U-1944-pokey-dac-load.md
//!
//! # References
//!
//! 1. Avery Lee, [Altirra Hardware Reference Manual, 2026-01-02 edition](
//!    https://www.virtualdub.org/downloads/Altirra%20Hardware%20Reference%20Manual.pdf), §§5.1–5.9,
//!    Atari 5200 §§13.2–13.3 (pp.410–412), chapter 14 POKEY register
//!    entries (pp.436–452), App. A (pp.477–480), App. E (pp.512–513).
//! 2. Avery Lee, [Altirra 4.40 source release](
//!    https://www.virtualdub.org/downloads/Altirra-4.40-src.7z). File and line ranges in
//!    that release (research provenance).
//!
//!    - `src/ATAudio/source/pokey.cpp:80–126,175–278` — cold state.
//!    - `src/ATAudio/source/pokey.cpp:863–965,1553–1770,1811–2142,2671–2719,2815–2928,4022–4050`
//!      — timer, mode and reload timing.
//!    - `src/ATAudio/source/pokeytables.cpp:24–75` and
//!      `src/ATAudio/source/pokey.cpp:2466–2495,2853–2887` — LFSRs and RANDOM.
//!    - `src/ATAudio/source/pokeyrenderer.cpp:96,157–208,331–359,548–645,721–834,934–1191`
//!      — audio phase, gating and filter.
//!    - `src/ATAudio/source/pokey.cpp:679–692,826–835,1410–1549,2741–2789,2941–2989,3675–3808`
//!      and `src/Altirra/source/inputcontroller.cpp:1232–1253` — IRQ and KR samples.
//!    - `src/ATAudio/source/pokey.cpp:1248–1284,2424–2463,2833–2842,2928–2933,3838–4007`,
//!      `src/h/at/ataudio/pokey.h:455–470` — pot conversion.
//!    - `src/ATAudio/source/pokey.cpp:355–539,967–1118,2127–2142,2496–2544,2721–2740,2889–2926,3810–3832`
//!      — serial state.
//!    - `src/ATAudio/source/pokey.cpp:3513–3573` and
//!      `src/ATAudio/source/pokeyrenderer.cpp:1169–1180` — DAC fit.
//!    - `src/ATTest/source/TestEmu_PokeyTimers.cpp:45–324` and
//!      `src/ATTest/source/TestEmu_PokeyPots.cpp:45–108` — reference test
//!      expectations, inspected as text.
//! 3. Atari, [POKEY C012294 engineering specification](
//!    https://blog.3b2.sk/igi/file.axd?file=2012%2F12%2Fpokey.pdf),
//!    Atari Historical Society scan, sheets 3–33.
//! 4. Atari800, [revision c85992c782f0ba04133e437e7d676b9f409c9936](
//!    https://github.com/atari800/atari800/tree/c85992c782f0ba04133e437e7d676b9f409c9936).
//!    `src/pokey.c:110–160,279–387,450–507,563–650,663–804`
//!    (I/O, RANDOM and timers), `src/input.c:469–535` (keyboard),
//!    `src/mzpokeysnd.c:41–68` (mix).
//! 5. MAME, [revision 83e7f7b5b91124bb5ce351468b944e8415277726](
//!    https://github.com/mamedev/mame/tree/83e7f7b5b91124bb5ce351468b944e8415277726).
//!    `src/devices/sound/pokey.cpp:500–613,624–825,931–1148,1177–1226,1280–1404`
//!    (scanner, timers, register and waveform paths, pot and DAC models),
//!    `src/mame/atari/atari400.cpp:736–815,2073,2329` and
//!    `src/mame/atari/atari400_m.cpp:113–152` (5200 input binding).
//! 6. [Atari 7800 Development Wiki, POKEY C012294 documentation, revision 101](
//!    https://7800.8bitdev.org/index.php?title=POKEY_C012294_Documentation&oldid=101),
//!    §§1–2. Atari, [CX5200 Field Service Manual, June 1983 revision](
//!    https://www.atarimania.com/documents/Atari_5200_Field_Service_Manual.pdf),
//!    §1, theory of operation and parts.
#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

mod audio;
mod input;
mod inspect;
mod serial;
mod timer;

use audio::{Audio, Noise};
use input::{Keyboard, PotClock, Pots};
use serial::Serial;
use timer::Timers;
use top_state::{StateError, Stateful, pod_struct};

pub use audio::{AudioOutput, mix_dac};
pub use input::{PotInput, PotState};
pub use inspect::{Channel, Distortion, DividerClock, Inspection, channel};

const fn in_init(skctl: u8) -> bool {
    // Both SKCTL keyboard bits must be clear.
    skctl.trailing_zeros() >= 2
}

/// Complete digital and analog-approximation state at a native half-clock cut.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PokeyState {
    half_clock: u64,
    audctl: u8,
    skctl: u8,
    irqen: u8,
    irqst: u8,
    skstat: u8,
    timers: Timers,
    audio: Audio,
    noise: Noise,
    keyboard: Keyboard,
    pots: Pots,
    serial: Serial,
}

pod_struct!(PokeyState {
    1 => half_clock: u64,
    2 => audctl: u8,
    3 => skctl: u8,
    4 => irqen: u8,
    5 => irqst: u8,
    6 => skstat: u8,
    7 => timers: Timers,
    8 => audio: Audio,
    9 => noise: Noise,
    10 => keyboard: Keyboard,
    11 => pots: Pots,
    12 => serial: Serial,
});

impl PokeyState {
    /// Cold profile of quirk 1 (U-1935).
    const COLD: Self = Self {
        half_clock: 0,
        // The control registers are zero, which selects INIT.
        audctl: 0,
        skctl: 0,
        irqen: 0,
        // The idle transmitter pulls IRQST[3] low.
        irqst: 0xf7,
        // Keys released, SID high, and the framing-error latch still set.
        skstat: 0x7f,
        timers: Timers::COLD,
        audio: Audio::COLD,
        noise: Noise::COLD,
        keyboard: Keyboard::COLD,
        pots: Pots::COLD,
        serial: Serial::COLD,
    };

    /// A zeroed buffer to save or decode into. This is not a chip state.
    const BLANK: Self = Self {
        half_clock: 0,
        audctl: 0,
        skctl: 0,
        irqen: 0,
        irqst: 0,
        skstat: 0,
        timers: Timers::COLD,
        audio: Audio::BLANK,
        noise: Noise::BLANK,
        keyboard: Keyboard::COLD,
        pots: Pots::COLD,
        serial: Serial::BLANK,
    };
}

impl Default for PokeyState {
    /// A zeroed buffer for `save_scalars` or a decoder to overwrite. The
    /// power-on state is the one [`Pokey::new`] starts with.
    fn default() -> Self {
        Self::BLANK
    }
}

/// Passive audio and timer view for a fitted POKEY.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DebugView {
    pub audf: [u8; 4],
    pub audc: [u8; 4],
    pub audctl: u8,
    pub skctl: u8,
    pub counters: [u8; 4],
    pub output: AudioOutput,
}

/// POKEY with caller-driven clock, bus transactions and external pins.
///
/// Even half-clock timestamps are input-clock boundaries. Advance through the
/// scheduled events at a timestamp, apply its bus writes, then sample the
/// outputs to obtain the level held until the next timestamp.
#[derive(Clone, Debug)]
pub struct Pokey {
    state: PokeyState,
    output: AudioOutput,
    pot_clock: PotClock,
}

impl Default for Pokey {
    fn default() -> Self {
        Self::new()
    }
}

impl Pokey {
    /// Deterministic cold profile described in quirk 1, at half-clock zero.
    #[must_use]
    pub fn new() -> Self {
        Self {
            state: PokeyState::COLD,
            output: AudioOutput::default(),
            pot_clock: PotClock::new(&Pots::COLD),
        }
    }

    /// The current timestamp, in half-clocks from power-on (wrapping).
    #[must_use]
    pub const fn half_clock(&self) -> u64 {
        self.state.half_clock
    }

    /// Advance one native half-clock. On a scan tap, calls `sense_keys` with
    /// the current K0–K5 code and samples the returned asserted (KR1, KR2).
    pub fn clock_half(&mut self, sense_keys: impl FnOnce(u8) -> (bool, bool)) {
        let st = &mut self.state;
        let was_whole = st.half_clock & 1 == 0;
        st.half_clock = st.half_clock.wrapping_add(1);
        if was_whole {
            if st.audio.clock_filter(st.audctl) {
                self.refresh_output();
            }
            return;
        }

        let init = in_init(st.skctl);
        st.noise.clock(init);
        let taps = st.timers.prescalers(init);
        let hold = st.serial.hold_timers(st.skctl);
        let (pulses, preset) = st.timers.clock(st.audctl, taps, hold, &mut st.audio);
        let due = st.audio.clock_waveform(pulses, &st.noise, init);
        st.request_irq(
            u8::from(pulses[0]) | (u8::from(pulses[1]) << 1) | (u8::from(pulses[3]) << 2),
        );

        if taps[1] && st.skctl & 2 != 0 {
            let (kr1, kr2) = sense_keys(st.keyboard.code);
            let irq = st
                .keyboard
                .sample(kr1, kr2, st.skctl & 1 != 0, st.irqst, &mut st.skstat);
            st.request_irq(irq);
        }
        st.pots.clock(taps[1], &mut self.pot_clock);
        let resync = st
            .serial
            .clock(pulses, st.skctl, &mut st.irqst, &mut st.skstat, st.irqen);
        if resync {
            st.timers.schedule_resync();
        }
        if !hold && st.serial.hold_timers(st.skctl) {
            st.timers.hold_serial_pair();
        }
        if preset || due {
            self.refresh_output();
        }
    }

    /// Number of upcoming half-clocks that can be advanced together without
    /// changing the IRQ or audio output or calling the keyboard pin callback.
    /// Query again after any bus or pin change.
    #[must_use]
    pub fn quiet_half_clocks(&self) -> u16 {
        if !self.state.audio.pipeline_empty() {
            return 0;
        }
        self.quiet_timer_half_clocks([true; 4])
    }

    #[inline]
    fn quiet_timer_half_clocks(&self, watched: [bool; 4]) -> u16 {
        let st = &self.state;
        let odd_edge = u16::from(st.half_clock & 1 == 0);
        let init = in_init(st.skctl);
        if !st.pots.quiet_without_tap() || !st.serial.quiet_without_pulses(st.skctl) {
            return odd_edge;
        }
        let mut clocks =
            st.timers
                .quiet_clocks(st.audctl, init, st.serial.hold_timers(st.skctl), watched);
        if !init && (st.skctl & 2 != 0 || st.pots.needs_tap()) {
            clocks = clocks.min(st.timers.before_long_tap());
        }
        2 * u16::from(clocks) + odd_edge
    }

    /// Upcoming half-clocks with constant DAC and IRQ pins and no keyboard tap.
    /// Returns the full span, which can contain events of muted timers, and
    /// its event-free prefix. Query again after a register or pin change.
    #[must_use]
    pub fn constant_half_clocks(&self) -> (u16, u16) {
        let quiet = self.quiet_half_clocks();
        let st = &self.state;
        let filtered = st.audctl & 6 != 0;
        let serial_clocked_by_timers = st.skctl & 0x78 != 0;
        // Independent slow visits can cross a long quiet prefix in bulk.
        // Keep the cheaper bound for linked pairs and full-length batches.
        let linked = st.audctl & 0x18 != 0;
        if quiet >= 128 || (linked && quiet >= 16) || filtered || serial_clocked_by_timers {
            return (quiet, quiet);
        }
        let mut watched =
            core::array::from_fn(|i| st.audio.audc[i] & 15 != 0 || st.irqen & [1, 2, 0, 4][i] != 0);
        for (pair, channels) in watched.chunks_exact_mut(2).enumerate() {
            if st.audctl & (0x10 >> pair) != 0 && (channels[0] || channels[1]) {
                channels.fill(true);
            }
        }
        if watched == [true; 4] || !st.audio.watched_pipeline_empty(watched) {
            return (quiet, quiet);
        }
        (self.quiet_timer_half_clocks(watched).max(quiet), quiet)
    }

    /// Advance within the last span from [`Self::constant_half_clocks`].
    /// Pass its returned quiet prefix unchanged, even for a shorter advance.
    ///
    /// # Panics
    /// Debug builds check the span and its event-free prefix.
    #[inline]
    pub fn advance_constant(&mut self, halves: u16, quiet_prefix: u16) {
        debug_assert!({
            let (bound, quiet) = self.constant_half_clocks();
            halves <= bound && quiet_prefix == quiet
        });
        if halves <= quiet_prefix {
            self.advance_quiet(halves);
        } else {
            if quiet_prefix != 0 {
                self.advance_quiet(quiet_prefix);
            }
            self.advance_constant_tail(halves - quiet_prefix);
        }
    }

    fn advance_constant_tail(&mut self, halves: u16) {
        let st = &mut self.state;
        let init = in_init(st.skctl);
        let clocks = halves
            .midpoint(u16::from(st.half_clock & 1 != 0))
            .to_le_bytes()[0];
        if st.half_clock & 1 == 0 {
            st.audio.clock_filter(st.audctl);
        }
        st.half_clock = st.half_clock.wrapping_add(u64::from(halves));
        if clocks == 0 {
            return;
        }
        st.pots.advance_quiet(clocks, &mut self.pot_clock);
        let mut pending = 0;
        let mut left = clocks;
        if !init && st.audio.pipeline_empty() {
            while let Some((elapsed, pulses)) = st.timers.advance_slow_visit(st.audctl, left) {
                if pulses != [false; 4] {
                    // The visit is the first clock, the pulse the fourth.
                    st.noise.advance(false, pending + 4);
                    st.audio.isolated_pulses(pulses, &st.noise, st.audctl);
                    pending = elapsed - 4;
                } else {
                    pending += elapsed;
                }
                left -= elapsed;
            }
        }
        while left != 0 {
            left -= 1;
            let taps = st.timers.prescalers(init);
            let (pulses, preset) = st.timers.clock(st.audctl, taps, false, &mut st.audio);
            debug_assert!(!preset);
            pending += 1;
            if pulses != [false; 4] {
                st.noise.advance(init, pending);
                pending = 0;
            }
            st.audio.clock_waveform(pulses, &st.noise, init);
            // A whole-clock cut leaves the due waveform uncommitted.
            if left != 0 || st.half_clock & 1 != 0 {
                st.audio.clock_filter(st.audctl);
            }
            if left >= 8 && st.audio.pipeline_empty() {
                let skip = st
                    .timers
                    .quiet_clocks(st.audctl, init, false, [true; 4])
                    .min(left);
                if skip != 0 {
                    st.timers.advance_quiet(st.audctl, init, skip);
                    pending += skip;
                    left -= skip;
                }
            }
        }
        st.noise.advance(init, pending);
    }

    /// Advance by at most the last queried quiet bound, with no intervening
    /// register or pin changes.
    ///
    /// # Panics
    /// Debug builds check the quiet bound.
    pub fn advance_quiet(&mut self, halves: u16) {
        debug_assert!(halves <= self.quiet_half_clocks());
        let st = &mut self.state;
        let clocks = halves
            .midpoint(u16::from(st.half_clock & 1 != 0))
            .to_le_bytes()[0];
        st.half_clock = st.half_clock.wrapping_add(u64::from(halves));
        if clocks != 0 {
            let init = in_init(st.skctl);
            st.timers.advance_quiet(st.audctl, init, clocks);
            st.noise.advance(init, clocks);
            st.pots.advance_quiet(clocks, &mut self.pot_clock);
        }
    }

    /// Read a register at the current cut. Only the low four address bits are decoded.
    #[must_use]
    pub fn read(&self, address: u8) -> u8 {
        let st = &self.state;
        match usize::from(address & 15) {
            channel @ 0..=7 => st
                .pots
                .read(channel, st.timers.before_pot_tap(in_init(st.skctl))),
            8 => st.pots.tracking,
            9 => st.keyboard.kbcode,
            10 => st.noise.random(st.audctl),
            13 => st.serial.serin,
            14 => st.irqst,
            15 => st.skstat,
            _ => 0xff,
        }
    }

    /// Write a register at the current cut, after scheduled events.
    /// Only the low four address bits are decoded.
    pub fn write(&mut self, address: u8, value: u8) {
        let st = &mut self.state;
        match usize::from(address & 15) {
            channel @ 0..=7 if channel & 1 == 0 => {
                st.timers.audf[channel / 2] = value;
                if channel >= 4 && st.serial.hold_timers(st.skctl) {
                    st.timers.hold_serial_pair();
                }
            }
            channel @ 0..=7 => st.audio.audc[channel / 2] = value,
            8 => {
                st.audctl = value;
                st.audio.select_filters(value);
            }
            9 => st.timers.strobe(),
            10 => st.skstat |= 0xe0,
            11 => {
                st.pots.start();
                self.pot_clock.select_moving(&st.pots);
            }
            13 => st.serial.write(value),
            14 => {
                st.irqen = value;
                st.irqst |= !value & 0xf7;
            }
            15 => st.write_skctl(value),
            _ => {}
        }
        self.refresh_output();
    }

    /// Set all eight pot inputs at the current cut. Grounding discharges
    /// immediately. Charging rates advance on the input clock.
    pub fn set_pot_inputs(&mut self, inputs: [PotInput; 8]) {
        self.state.pots.set_inputs(inputs);
        self.pot_clock = PotClock::new(&self.state.pots);
    }

    /// Inspect all eight pots at the current cut without altering the scan.
    #[must_use]
    pub fn pot_state(&self) -> [PotState; 8] {
        self.state.pots.state()
    }

    /// Whether POKEY is currently closing the pot discharge switch.
    #[must_use]
    pub const fn pot_discharge(&self) -> bool {
        self.state.pots.discharge()
    }

    /// Drive SID and the external serial clock at the current cut.
    /// Repeating the same clock level generates no edge.
    pub fn set_serial_inputs(&mut self, sid: bool, clock: bool) {
        let st = &mut self.state;
        st.serial.set_inputs(
            sid,
            clock,
            st.skctl,
            &mut st.irqst,
            &mut st.skstat,
            st.irqen,
        );
    }

    /// Current serial data output pin level (true is high).
    #[must_use]
    pub const fn serial_output(&self) -> bool {
        self.state.serial.output(self.state.skctl)
    }

    /// Driven serial clock level, or `None` if POKEY is not driving the pin.
    #[must_use]
    pub const fn serial_clock_output(&self) -> Option<bool> {
        self.state.serial.clock_output(self.state.skctl)
    }

    /// Whether the active-low IRQ pin is asserted.
    #[must_use]
    #[inline]
    pub const fn irq_asserted(&self) -> bool {
        self.state.irqen & !self.state.irqst != 0
    }

    /// Snapshot the sound registers, timer counters and current pin level.
    #[must_use]
    pub fn debug_view(&self) -> DebugView {
        DebugView {
            audf: self.state.timers.audf,
            audc: self.state.audio.audc,
            audctl: self.state.audctl,
            skctl: self.state.skctl,
            counters: self.state.timers.counters,
            output: self.audio(),
        }
    }

    /// The four DAC codes and exact nonlinear pin level at the current cut.
    #[must_use]
    #[inline]
    pub fn audio(&self) -> AudioOutput {
        self.output
    }

    fn refresh_output(&mut self) {
        self.output = self
            .state
            .audio
            .output(self.state.audctl, self.half_clock() & 1 == 0);
    }
}

impl PokeyState {
    fn request_irq(&mut self, sources: u8) {
        self.irqst &= !(self.irqen & sources);
    }

    fn write_skctl(&mut self, value: u8) {
        let previous = self.skctl;
        self.skctl = value;
        match (in_init(previous), in_init(value)) {
            (true, false) => {
                self.timers.restart_prescalers();
                self.noise.exit_init();
            }
            (false, true) => self.noise.enter_init(),
            _ => {}
        }
        if value & 2 == 0 {
            self.keyboard.disable(&mut self.skstat);
        }
        if (previous ^ value) & 4 != 0 {
            self.pots.select_fast(value & 4 != 0);
        }
        self.serial
            .control(previous, value, &mut self.irqst, &mut self.skstat);
        if self.serial.hold_timers(value) {
            self.timers.hold_serial_pair();
        }
    }
}

impl Stateful for Pokey {
    type Scalars = PokeyState;
    type Config = ();
    const CHUNK: [u8; 4] = *b"POKY";
    const VERSION: u16 = 1;

    fn config(&self) -> &Self::Config {
        &()
    }

    fn save_scalars(&self, out: &mut Self::Scalars) {
        *out = self.state;
    }

    fn load_scalars(&mut self, source: &Self::Scalars) {
        self.state = *source;
        self.pot_clock = PotClock::new(&source.pots);
        self.refresh_output();
    }

    fn validate(st: &Self::Scalars, (): &Self::Config) -> Result<(), StateError> {
        if st.timers.valid()
            && st.audio.valid()
            && st.noise.valid()
            && st.keyboard.valid()
            && st.pots.valid()
            && st.serial.valid()
        {
            Ok(())
        } else {
            Err(StateError::InvalidScalar)
        }
    }

    fn blocks<F: FnMut(&top_state::MemBlock)>(&self, _f: F) {}

    fn blocks_mut<F: FnMut(&mut top_state::MemBlock)>(&mut self, _f: F) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reference_clock_half(st: &mut PokeyState, sense_keys: impl FnOnce(u8) -> (bool, bool)) {
        let was_whole = st.half_clock & 1 == 0;
        st.half_clock = st.half_clock.wrapping_add(1);
        if was_whole {
            st.audio.reference_clock_filter(st.audctl);
            return;
        }

        let init = in_init(st.skctl);
        st.noise.reference_clock(init);
        let taps = st.timers.reference_prescalers(init);
        let hold = st.serial.hold_timers(st.skctl);
        let pulses = st
            .timers
            .reference_clock(st.audctl, taps, hold, &mut st.audio);
        st.audio.reference_clock_waveform(pulses, &st.noise, init);
        st.request_irq(
            u8::from(pulses[0]) | (u8::from(pulses[1]) << 1) | (u8::from(pulses[3]) << 2),
        );

        if taps[1] && st.skctl & 2 != 0 {
            let (kr1, kr2) = sense_keys(st.keyboard.code);
            let irq = st
                .keyboard
                .sample(kr1, kr2, st.skctl & 1 != 0, st.irqst, &mut st.skstat);
            st.request_irq(irq);
        }
        st.pots.reference_clock(taps[1]);
        let resync =
            st.serial
                .reference_clock(pulses, st.skctl, &mut st.irqst, &mut st.skstat, st.irqen);
        if resync {
            st.timers.schedule_resync();
        }
        if !hold && st.serial.hold_timers(st.skctl) {
            st.timers.hold_serial_pair();
        }
    }

    // Xorshift32 gives repeatable register changes and input edges.
    fn next(bits: &mut u32) -> [u8; 4] {
        *bits ^= *bits << 13;
        *bits ^= *bits >> 17;
        *bits ^= *bits << 5;
        bits.to_le_bytes()
    }

    fn assert_same(fast: &Pokey, reference: &Pokey) {
        assert_eq!(fast.state, reference.state);
        let at_whole = reference.half_clock() & 1 == 0;
        assert_eq!(
            fast.audio(),
            reference
                .state
                .audio
                .reference_output(reference.state.audctl, at_whole)
        );
        assert_eq!(fast.irq_asserted(), reference.irq_asserted());
    }

    #[test]
    fn pot_clock_matches_original_through_slow_timeout_and_discharge() {
        let mut fast = Pokey::new();
        let mut reference = Pokey::new();
        for chip in [&mut fast, &mut reference] {
            chip.write(15, 3);
            chip.set_pot_inputs([
                PotInput::Open,
                PotInput::Level(false),
                PotInput::Level(true),
                PotInput::Charge(0x0400_0000),
                PotInput::Charge(0x0001_0000),
                PotInput::Charge(1),
                PotInput::Charge(0),
                PotInput::Grounded,
            ]);
            chip.write(11, 0);
        }
        for half in 0..53_000 {
            fast.clock_half(|_| (false, false));
            reference_clock_half(&mut reference.state, |_| (false, false));
            assert_same(&fast, &reference);
            if half % 113 == 0 {
                fast.load_scalars(&reference.state);
                assert_same(&fast, &reference);
            }
        }
    }

    #[test]
    fn quiet_batches_match_single_half_clocks_with_register_and_pin_traffic() {
        let mut batch = Pokey::new();
        let mut single = Pokey::new();
        let mut seed = 0x79c6_9a1d;
        let mut advanced = 0;
        for _ in 0..8192 {
            let [register, value, pins, duration] = next(&mut seed);
            for chip in [&mut batch, &mut single] {
                chip.write(register, value);
                chip.set_serial_inputs(pins & 1 != 0, pins & 2 != 0);
                if register.trailing_zeros() >= 3 {
                    let rate = u32::from(value) << 19;
                    chip.set_pot_inputs([
                        PotInput::Charge(rate),
                        PotInput::Charge(rate >> 8),
                        PotInput::Grounded,
                        PotInput::Level(pins & 4 != 0),
                        PotInput::Open,
                        PotInput::Charge(rate >> 12),
                        PotInput::Open,
                        PotInput::Open,
                    ]);
                }
            }

            let keys = |code: u8| (code & pins != 0, pins & 128 != 0);
            let mut left = u16::from(duration) + 1;
            while left != 0 {
                let quiet = batch.quiet_half_clocks().min(left);
                let clocks = quiet.max(1);
                let outputs = (batch.irq_asserted(), batch.audio());
                if quiet != 0 {
                    batch.advance_quiet(quiet);
                    advanced += u32::from(quiet);
                } else {
                    batch.clock_half(keys);
                }
                for _ in 0..clocks {
                    single.clock_half(keys);
                    if quiet != 0 {
                        assert_eq!((single.irq_asserted(), single.audio()), outputs);
                    }
                }
                assert_same(&batch, &single);
                assert_eq!(batch.pot_clock, single.pot_clock);
                left -= clocks;
            }
        }
        assert!(advanced > 100_000);
    }

    #[test]
    fn constant_batches_cross_muted_borrows_without_losing_chip_state() {
        let mut batch = Pokey::new();
        let mut single = Pokey::new();
        for chip in [&mut batch, &mut single] {
            chip.write(15, 3); // Start clocks and key scan.
            chip.write(8, 0x40); // Channel 1 fast; other timers still run.
            chip.write(0, 127);
            chip.write(1, 0xaf);
            chip.write(9, 0);
        }
        let mut extended = 0;
        for limit in (1..=129).cycle().take(16384) {
            let (bound, quiet) = batch.constant_half_clocks();
            let count = bound.min(limit);
            let pins = (batch.irq_asserted(), batch.audio());
            if count == 0 {
                batch.clock_half(|_| (false, false));
            } else {
                batch.advance_constant(count, quiet);
                extended += u32::from(count.saturating_sub(quiet));
            }
            for _ in 0..count.max(1) {
                single.clock_half(|_| (false, false));
                if count != 0 {
                    assert_eq!((single.irq_asserted(), single.audio()), pins);
                }
            }
            assert_same(&batch, &single);
            assert_eq!(batch.pot_clock, single.pot_clock);
        }
        assert!(extended > 1_000);
    }

    #[test]
    fn independent_slow_visits_match_every_cut_through_borrow_and_waveform() {
        for audctl in [0, 0x20, 0x40, 0xe0, 0x81, 0xc1] {
            let mut chip = Pokey::new();
            chip.write(15, 1); // Run both prescalers without a key scan.
            chip.write(8, audctl);
            for (reg, control) in [(1, 0xa0), (3, 0x40), (5, 0x80), (7, 0)] {
                chip.write(reg, control);
            }
            if audctl & 0x40 != 0 {
                chip.write(0, 200);
            }
            if audctl & 0x20 != 0 {
                chip.write(4, 200);
            }
            chip.write(9, 0);
            // Start 18 clocks before either selected prescaler tap. All
            // slow bytes are zero, with new values to sample during borrow.
            let elapsed = if audctl & 1 == 0 { 4 } else { 63 };
            for _ in 0..2 * elapsed {
                chip.clock_half(|_| (false, false));
            }
            chip.write(0, 9);
            chip.write(4, 3);
            chip.write(6, 1);
            for _ in 0..2 {
                let (bound, quiet) = chip.constant_half_clocks();
                assert!(quiet >= 34 && bound > quiet + 14);
                let mut model = chip.clone();
                for count in 1..=bound {
                    model.clock_half(|_| panic!("unexpected scan"));
                    let mut batch = chip.clone();
                    batch.advance_constant(count, quiet);
                    assert_same(&batch, &model);
                    assert_eq!(batch.pot_clock, model.pot_clock);
                    // Reveal gated phases and the retained low reloads.
                    let mut exposed = model.clone();
                    for device in [&mut batch, &mut exposed] {
                        device.write(8, audctl | 0x18);
                        device.write(3, 0xaf);
                        device.write(7, 0x8f);
                        device.clock_half(|_| (false, false));
                    }
                    assert_same(&batch, &exposed);
                }
                chip.clock_half(|_| (false, false));
            }
        }
    }

    #[test]
    fn muted_linked_pairs_match_every_half_clock_cut() {
        for (audctl, low) in [(0x28, 4), (0x50, 0), (0x78, 4), (0xa8, 4)] {
            let mut chip = Pokey::new();
            chip.write(15, 3);
            chip.write(8, audctl);
            chip.write(low + 1, 0xa0);
            chip.write(low + 3, 0x40);
            chip.write(low ^ 4, 97);
            chip.write((low ^ 4) + 1, 0xaf);
            chip.write(9, 0);
            chip.write(11, 0);
            chip.set_pot_inputs([PotInput::Charge(0x0100_0000); 8]);
            let mut longest = 0;
            for step in 0..256 {
                // Include changes within a borrow and a pulse still on its
                // way to the waveform latch at the next register write.
                match step {
                    51 => chip.write(low, 3),
                    89 => chip.write(low + 3, 0x80),
                    127 => chip.write(low + 1, 0x20),
                    159 => chip.write(low, 0),
                    191 => chip.write(low + 3, 0xaf),
                    211 => chip.write(low + 3, 0),
                    233 => chip.write(14, 7),
                    _ => {}
                }
                let (bound, quiet) = chip.constant_half_clocks();
                longest = longest.max(bound - quiet);
                let mut model = chip.clone();
                for count in 1..=bound {
                    model.clock_half(|_| panic!("batch crossed a keyboard scan"));
                    assert_eq!(model.audio(), chip.audio());
                    assert_eq!(model.irq_asserted(), chip.irq_asserted());
                    let mut batch = chip.clone();
                    batch.advance_constant(count, quiet);
                    assert_same(&batch, &model);
                    assert_eq!(batch.pot_clock, model.pot_clock);
                }
                chip.clock_half(|_| (false, false));
            }
            assert!(longest >= 64);
        }
    }

    #[test]
    fn fast_clock_matches_original_chip_at_each_half_clock() {
        let mut fast = Pokey::new();
        let mut reference = Pokey::new();
        let mut seed = 0x9835_17e2;
        for control in 0..=u8::MAX {
            for chip in [&mut fast, &mut reference] {
                chip.write(8, control);
                chip.write(15, control.rotate_left(3));
                chip.write(14, 0xff);
                chip.write(9, 0);
                chip.write(11, 0);
            }
            for _ in 0..2048 {
                let [event, address, value, pins] = next(&mut seed);
                match event {
                    0..=3 => {
                        for chip in [&mut fast, &mut reference] {
                            chip.write(address, value);
                        }
                    }
                    4 => {
                        let inputs = core::array::from_fn(|_| {
                            let bytes = next(&mut seed);
                            match bytes[0] & 7 {
                                0 => PotInput::Open,
                                1 => PotInput::Grounded,
                                2 => PotInput::Level(false),
                                3 => PotInput::Level(true),
                                4 => PotInput::Charge(0),
                                _ => PotInput::Charge(u32::from_le_bytes(bytes) >> (bytes[1] & 31)),
                            }
                        });
                        for chip in [&mut fast, &mut reference] {
                            chip.set_pot_inputs(inputs);
                        }
                    }
                    5..=12 => {
                        for chip in [&mut fast, &mut reference] {
                            chip.set_serial_inputs(pins & 1 != 0, pins & 2 != 0);
                        }
                    }
                    13 => fast.load_scalars(&reference.state),
                    _ => {}
                }
                if event <= 13 {
                    assert_same(&fast, &reference);
                }
                let keys = |code: u8| (code & pins != 0, pins & 128 != 0);
                fast.clock_half(keys);
                reference_clock_half(&mut reference.state, keys);
                assert_same(&fast, &reference);
            }
        }
    }
}
