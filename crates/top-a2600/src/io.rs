// SPDX-License-Identifier: MPL-2.0
//! Atari 2600 (VCS, CX2600 family) controller ports, console switches and TV
//! standards — the two DE-9 jacks, their RIOT SWCHA and TIA INPT0–5 wiring,
//! the electrical model of each supported controller, the console switches
//! on SWCHB, and the per-standard crystal clocks and visible-window rules.
//!
//! # Used in
//!
//! Every Atari 2600 model: the six-switch CX2600 (1977 "heavy sixer" and
//! 1978 "light sixer"), the four-switch CX2600A / 2600A (including the
//! all-black "Vader"), and the 2600 Jr. \[8\]. NTSC, PAL and SECAM consoles
//! share the same port and switch wiring; they differ in crystal frequency,
//! nominal lines per frame and, for SECAM, the grounded TV-type switch input
//! (§12, §13). \[1\]\[3\]\[7\]
//!
//! # Overview
//!
//! Each DE-9 jack carries four RIOT port-A lines (pins 1–4), two TIA analog
//! input lines (pins 5 and 9, the paddle pots), one TIA latched digital
//! input (pin 6, the fire button), +5 V (pin 7) and ground (pin 8).
//! \[1\]\[2\]\[3\] The RIOT (6532) owns SWCHA: software decides per pin
//! whether it drives (output, through SWACNT) or listens (input). The TIA
//! owns INPT0–5, read in bit 7 only: INPT0–3 are the comparator outputs of
//! four RC charging circuits, INPT4/5 are the two pin-6 fire lines, subject
//! to the VBLANK latch bit. \[1\]\[2\]
//!
//! Controllers are therefore of three electrical kinds, and a correct core
//! models all three at pin level rather than at "gamepad event" level:
//!
//! - **Digital switches to ground** (joystick directions, keypad rows,
//!   driving-controller Gray outputs, pointing-device quadrature): a
//!   pressed direction pulls its SWCHA pin low; the RIOT input reads 0.
//! - **Ground/VCC/disconnected onto the RC nodes** (paddles, keypad
//!   columns, Booster Grip, Mega Drive C button): the TIA capacitor charges
//!   or discharges and the INPT comparator flips when the voltage crosses
//!   its threshold (§3).
//! - **Driven lines** (SaveKey/AtariVox I²C, keypad rows, `CompuMate`
//!   columns): the RIOT drives SWCHA pins as outputs and the peripheral
//!   answers on the same pins or on INPT lines (§5, §9, §11).
//!
//! This module implements the controller specification for M-A26 (epic #317, plan
//! decisions D2, D4 and D9 \[10\]). Where the
//! reference emulator Stella \[1\] and the comparators Gopher2600 \[2\] and
//! MAME \[3\] disagree, Stella is the contract and the divergence is named.
//!
//! # Implementation
//!
//! - RC charging and discharging use a Q48 fixed-point exponential.
//! - Driving steps advance the Gray sequence modulo four.
//! - Joypad bits 0–3 carry up, down, left and right in that order.
//! - Extra buttons follow jack pin order 5, then 9.
//! - Each jack stores the device plugged into it in its savestate chunk.
//!   `Config::controllers` is only the power-on choice, and part of the
//!   identity. Swapping a controller needs no restart (owner rule): an
//!   `Input::Attach` is an ordinary timestamped input, applied before any
//!   guest bus effect at its tick. It unplugs the old device and plugs in
//!   the new one released (zero sample, Gray step 0), republishes the pins
//!   and re-anchors both RC nodes at that tick. The capacitors keep their
//!   charge, as on a real jack. A power cycle keeps the devices, since it
//!   resets the console and not the plugs. Samples are admitted against
//!   the device plugged in at their tick, and an attach that would strand
//!   a queued sample is refused. The right jack hosts a `SaveKey` or
//!   `AtariVox` only when the machine carries the 32 KiB image block
//!   (`Config::eeprom_slot`, implied by a power-on EEPROM). Attaching one
//!   wakes the chip on whatever levels the guest presents, so the attach
//!   itself is no START. Detaching releases the lines and idles the chip,
//!   and the durable image keeps its bytes.
//! - The Trak-Ball, Atari mouse and Amiga mouse (§8) take relative motion
//!   in encoder counts: positive X is right and positive Y is down. A mouse
//!   keeps an X and a Y count modulo four, and each count walks the Gray
//!   tables of items 38 and 39 either way. The Trak-Ball keeps the same
//!   counts for its phase pins and latches its last X and Y directions on
//!   pins 1 and 3 (item 37). All three share pin 6 as the only button, held
//!   while any host button is down (item 40). Power-on and a fresh attach
//!   start at count 0.
//! - The `CompuMate` (§9) fills both jacks: an attach to either port plugs
//!   both, and replacing it with another device frees the other jack as
//!   well. The key matrix lives in the left jack's sample (one nibble per
//!   column, bit n = row n), the modifier bits in the right jack's, and the
//!   column counter in the left jack's encoder byte. The counter follows
//!   the resolved SWCHA levels at every port-A change: D5 high resets it
//!   and wins over D6, and a rising edge on D6 with D5 low advances it
//!   (item 42's hardware rule, not Stella's level trigger). The cartridge
//!   side (CM bank select, RAM window, cassette) does not touch it. Function
//!   and Shift read high while pressed (item 44) and INPT1 and INPT2 sit at
//!   VCC (item 45). A power cycle puts the counter back at column 0 and
//!   keeps held keys.
//! - The `MindLink` (§10) keeps its word in the sample and its shift state
//!   in the encoder byte: the number of bits presented so far (it
//!   saturates at 16, so the word never wraps) and whether pins 3 and 4 are
//!   low. Every write to SWCHA, in any mirror and changing the pins or not,
//!   runs one present-step while pin 1 resolves high. The step runs on SWCHA
//!   writes only: a SWACNT write that merely changes a resolved level does
//!   not clock the word (U-1456 leaves the choice open). A host reload
//!   restarts the word and runs one step at once, so the first bit is
//!   already on pin 4 when the guest looks. A fresh attach loads the
//!   power-on word 0x2A00.
//!
//! # Register / port map
//!
//! ## DE-9 jack pin map (both jacks)
//!
//! ```text
//!        Pin  Left jack                 Right jack              Kind
//!        1    SWCHA D4 (up)             SWCHA D0 (up)           RIOT A
//!        2    SWCHA D5 (down)           SWCHA D1 (down)         RIOT A
//!        3    SWCHA D6 (left / SDA*)    SWCHA D2 (left / SDA*)  RIOT A
//!        4    SWCHA D7 (right / SCL*)   SWCHA D3 (right / SCL*) RIOT A
//!        5    INPT0                     INPT2                   TIA analog RC
//!        6    INPT4 (fire)              INPT5 (fire)            TIA latched dig.
//!        7    +5 V                      +5 V                    power
//!        8    GND                       GND                     power
//!        9    INPT1                     INPT3                   TIA analog RC
//! ```
//!
//! *SDA/SCL are the SaveKey/AtariVox functions on the right jack (§11);
//! on the left jack the same pins remain ordinary SWCHA lines. The pin map
//! is consensus \[1\]\[2\]\[3\] (`Control.hxx:43-53` in Stella).
//!
//! ## Port A registers ($280 SWCHA, $281 SWACNT) and port B ($282/$283)
//!
//! Canonical I/O addresses (mirrored through the I/O page per the RIOT
//! specification \[11\]): SWCHA `$0280`, SWACNT `$0281`, SWCHB `$0282`,
//! SWBCNT `$0283`. SWCHA is the port-A output latch, SWACNT the port-A
//! direction register (1 = output), and likewise for port B. Reading
//! SWACNT/SWBCNT returns the stored direction byte.
//!
//! ```text
//! Bit   Left jack pin   Right jack pin    Typical input reading
//! D7    4               — (right D3)      0 = pressed / driven low
//! D6    3               — (right D2)
//! D5    2               — (right D1)
//! D4    1               — (right D0)
//! D3    —               4                 paddle A fire (right), SCL (§3, §11)
//! D2    —               3                 paddle B fire (right), SDA (§3, §11)
//! D1    —               2
//! D0    —               1
//! ```
//!
//! **Resolved pin level (what the peripheral sees).** For each bit, the
//! level presented to the peripheral's write path is the SWCHA latch bit
//! where SWACNT configures the pin as an output, and **high (released)**
//! where it configures the pin as an input — regardless of the latch bit.
//! A new presented level is published to the peripheral after *either* a
//! SWCHA write or a SWACNT write. A SWCHA read returns, per bit, the
//! presented level `ANDed` with the pin level driven by the peripheral:
//! an input bit reads its pin; an output bit reads back its latch unless
//! the peripheral holds the pin low (the switch wins — wired-AND).
//! Unpressed digital inputs therefore read 1; a closed switch to ground
//! reads 0; and peripherals are driven or released by direction-register
//! changes exactly as by latch changes (§11). This is the RIOT
//! specification's port-A rule \[11\] and Stella's implementation
//! (`M6532.cxx:228-240,365-385` \[1\]). The RIOT cut owns the latch/DDR
//! state itself; this cut owns what the jacks do with it.
//!
//! ## TIA input ports and the VBLANK bits that drive them
//!
//! ```text
//! Read    Jack pin   Circuit                       Write that controls it
//! INPT0   left 5     RC comparator, paddle A       VBLANK D7 = dump (§3)
//! INPT1   left 9     RC comparator, paddle B       VBLANK D7 = dump
//! INPT2   right 5    RC comparator, paddle A       VBLANK D7 = dump
//! INPT3   right 9    RC comparator, paddle B       VBLANK D7 = dump
//! INPT4   left 6     digital, optionally latched   VBLANK D6 = latch (§3.4)
//! INPT5   right 6    digital, optionally latched   VBLANK D6 = latch
//! ```
//!
//! INPT uses D7 for data, drives D6 low and leaves D5–D0 open (D10 refinement, `top-tia` §9, U-1414).
//!
//! ## SWCHB (RIOT port B, `$0282`, console switches)
//!
//! ```text
//! Bit   Meaning                Active    Reading
//! D0    Game Reset             low       0 while pressed, else 1
//! D1    Game Select            low       0 while pressed, else 1
//! D2    (no console switch)    —         1 as an input (see §12.3)
//! D3    TV type                high=col. 1 = Color, 0 = B&W; SECAM input: 0
//! D4    (no console switch)    —         1 as an input
//! D5    (no console switch)    —         1 as an input
//! D6    Left difficulty        high=A    1 = A, 0 = B
//! D7    Right difficulty       high=A    1 = A, 0 = B
//! ```
//!
//! Consensus \[1\]\[3\] (`Switches.hxx:100,112`; MAME `SWB` port bits
//! `a2600.cpp:515-545`). Power is not a SWCHB bit (§12.1).
//!
//! # Behaviour and quirks
//!
//! ## 1. The jacks and the direction of each pin
//!
//! 1. **Pins 1–4 are bidirectional through the RIOT, with a resolved
//!    level per bit** (register map above): output bits present the SWCHA
//!    latch bit to the peripheral, input bits present high (released),
//!    and either register's write republishes the levels. The guest can
//!    therefore drive a line low, drive it high, or release it — by
//!    latch changes *or* by direction changes — and SaveKey/AtariVox
//!    drivers use both mechanisms. A SWCHA read is the presented level
//!    AND the peripheral's pin level, so a peripheral holding a line low
//!    wins over a driven-high output. A peripheral that answers on a pin
//!    (`SaveKey` SDA, §11) is read while the guest releases that pin
//!    (input mode, or latch high) for the ACK/read phases.
//!    \[1\]\[11\] (consensus Stella + RIOT spec)
//! 2. **Pins 5 and 9 never carry RIOT signals.** They connect only to the
//!    TIA RC circuits (§3). Software can neither drive them nor read them
//!    except through INPT0–3. Peripherals nevertheless use them as
//!    slow digital lines by tying them to VCC, ground or nothing — the
//!    reading then depends on charge state, not on an instantaneous level
//!    (§5–§7). \[1\] (single-source (Stella) for the internal-resistance
//!    detail, §5.2)
//! 3. **Pin 6 is a plain digital input with an optional latch.** Pressed =
//!    low = INPT4/5 D7 0, released = high = D7 1, unless the latch (§3.4)
//!    has captured a press and is holding it. \[1\]\[2\] (consensus)
//! 4. **Pin 7 is fixed +5 V on the console.** It is not software-driven on
//!    any model. This one fact decides what a Mega Drive pad can ever
//!    report (§7). \[8\]\[9\] (consensus)
//! 5. **Left/right asymmetry is only in the SWCHA nibble.** The left jack
//!    uses D7–D4, the right jack D3–D0; pin functions are identical.
//!    Peripherals that use both jacks at once exist (`CompuMate`, §9), so
//!    the core's input model must allow one device to span both. \[1\]\[2\]
//!    (consensus; the two-port span is single-source (Stella))
//! 6. **Nothing is sampled once per frame on real hardware.** Every Stella
//!    pin read above is evaluated at the cycle of the guest's read, and
//!    momentary inputs (fire, directions, Reset/Select) can change between
//!    two reads inside one frame. The core must therefore timestamp input
//!    changes and evaluate pins at read time, not latch a per-frame input
//!    snapshot. \[1\] (single-source (Stella); the plan's timestamped-input
//!    rule, D9 \[10\])
//!
//! ## 2. Joystick (CX40 and compatible digital sticks)
//!
//! 7. **Directions are pins 1–4 to ground, active low:** pin 1 up, pin 2
//!    down, pin 3 left, pin 4 right. Diagonals are simply two pins low at
//!    once; opposite directions can both be low if the host device allows
//!    it, and the core must not cancel them. \[1\]\[2\]\[3\] (consensus)
//! 8. **Fire is pin 6 to ground,** read through INPT4 (left) / INPT5
//!    (right), subject to the §3.4 latch. \[1\]\[2\]\[3\] (consensus)
//! 9. **Pins 5 and 9 are disconnected** in a plain joystick (the analog
//!    nodes hold whatever charge they had; §3.3). Games that probe for a
//!    paddle or a Mega Drive pad by dumping and watching INPT0–3 (§7)
//!    rely on a joystick *not* charging those nodes quickly. \[1\]
//!    (single-source (Stella))
//!
//! ## 3. Paddles — two per jack, four players total
//!
//! A paddle pair in one jack holds two potentiometers: paddle A drives
//! pin 5 (INPT0 left / INPT2 right), paddle B drives pin 9 (INPT1 / INPT3).
//! Each fire button is a plain switch, but it does **not** use pin 6: the
//! A button grounds pin 4 and the B button grounds pin 3, i.e. they are
//! read on SWCHA (left: D7 = A, D6 = B; right: D3 = A, D2 = B), active low.
//! Pin 6 with paddles fitted is held high, which is why INPT4/5 read
//! "no fire" — software probing for paddles checks exactly that.
//! \[1\]\[2\]\[3\] (consensus; MAME paddle port bits name pins 3/4 as the
//! two buttons, `paddles.cpp` input-port definition)
//!
//! ### 3.1 The dump-and-charge cycle
//!
//! 10. **Dump = discharge.** While VBLANK D7 is 1, each INPT0–3 capacitor
//!     discharges through a low dump resistance and the comparator reads 0
//!     (D7 = 0) regardless of the pot. Writing VBLANK with D7 = 0 releases
//!     the dump; the capacitor then charges toward +5 V through the series
//!     resistor plus the pot resistance (VCC connection), discharges toward
//!     ground through the same path when the pin is grounded, or holds its
//!     voltage when disconnected. The model is evaluated lazily at each
//!     event/read with elapsed colour clocks `dt` (Stella
//!     `AnalogReadout.cxx:29-124` \[1\]):
//!
//!     ```text
//!     model clock  f = 60*228*262 Hz (NTSC) | 50*228*312 Hz (PAL, SECAM)
//!     threshold    U_thr = 5 * (1 - exp(-379*228 / (f * (1e6+1800) * 68n)))
//!                          ~= 1.490 V (NTSC model) | 1.500 V (PAL/SECAM model)
//!     dumped:      U *= exp(-dt / (50 * 68n * f))
//!     VCC conn.:   U = 5 * (1 - (1 - U/5) * exp(-dt / ((R+1800) * 68n * f)))
//!     ground conn: U *= exp(-dt / ((R+1800) * 68n * f))
//!     disconnected: U unchanged
//!     read:        INPT D7 = 1  iff  (not dumped) and U > U_thr   (strict)
//!     ```
//!
//!     The model clock is Stella's nominal-rate clock, **not** the §13
//!     crystal exactly (3,584,640 Hz nominal vs 3,579,545 Hz NTSC crystal);
//!     because the threshold is derived from the same nominal clock, all
//!     crossing times in colour clocks are identical either way (§3.2).
//!     \[1\] (single-source (Stella) for the equations and constants; the
//!     dump-then-time protocol itself is consensus \[1\]\[2\])
//! 11. **Comparator polarity:** INPT D7 reads 1 once the capacitor voltage
//!     has risen above the trip point, and 0 while it is still below it
//!     (including during dump). \[1\]\[2\] (consensus as implemented;
//!     one Stella header comment states the opposite and contradicts its
//!     own code — the code wins, and U-1451 records the silicon check)
//! 12. **Typical guest protocol:** hold dump for some lines (often much of
//!     VBLANK), release it, then poll INPT0–3 each line and count lines
//!     until each goes 1; the count is the paddle position. A second poll
//!     on SWCHA reads the fire buttons. Games read the four paddles in
//!     this way up to four times per frame (once per player pair per
//!     port), so the dump must be re-applied and released cleanly many
//!     times per frame — the model is purely a function of dump edges and
//!     elapsed colour clocks, with no per-frame state. \[1\]\[2\]\[10\]
//!     (consensus)
//!
//! ### 3.2 Charge time as a function of resistance
//!
//! 13. **Stella's circuit constants and startup state** (single-source
//!     (Stella), `AnalogReadout.hxx:156-167`, `AnalogReadout.cxx:29-39`):
//!     series resistor R0 = 1.8 kΩ, timing capacitor C = 68 nF, dump
//!     resistor 50 Ω, supply 5 V, maximum pot resistance 1 MΩ. The
//!     comparator trip voltage is defined as the voltage the capacitor
//!     reaches after **379 scanlines at maximum resistance**, which makes
//!     the trip point standard-dependent in volts but
//!     standard-independent in colour clocks (below). At reset/power-on
//!     each circuit starts at **U = 0 (discharged), not dumped,
//!     disconnected, with the NTSC threshold** until the console timing
//!     is first set. A VBLANK write first advances the charge to the
//!     write cycle, then sets dump from D7 (set when D7 = 1, cleared when
//!     D7 = 0 and previously dumped — i.e. level-sensitive).
//!     \[1\] (single-source (Stella), U-1451)
//! 14. **Crossing time from a fully discharged capacitor**, in colour
//!     clocks, with pot resistance R in ohms:
//!
//!     ```text
//!     t_cc(R) = 379 lines × 228 cc/line × (R + 1800) / 1_001_800
//!             ≈ 86_412 × (R + 1800) / 1_001_800   colour clocks
//!     ```
//!
//!     i.e. ≈155 colour clocks (≈0.68 lines) at R = 0 and exactly 379
//!     lines (86,412 colour clocks ≈ 28,804 CPU cycles) at R = 1 MΩ.
//!     Because the trip voltage is derived per standard from the same
//!     379-line definition, this colour-clock formula is **identical for
//!     NTSC, PAL and SECAM**; only the wall-clock duration differs.
//!     \[1\] (derived from the cited constants; single-source (Stella))
//! 15. **Incomplete dumps matter only at the margin.** The dump time
//!     constant is 50 Ω × 68 nF ≈ 3.4 µs ≈ 12 colour clocks, so any dump
//!     held for more than a few dozen colour clocks discharges the
//!     capacitor essentially to zero. A dump shorter than that leaves a
//!     residual voltage and shifts the next crossing earlier; the core
//!     must keep the exponential discharge (and, symmetrically, the
//!     exponential charge/discharge/hold of §3.1 item 10) rather than
//!     resetting to zero on every dump edge, if it wants Stella's
//!     behaviour for pathological guests. \[1\] (single-source (Stella))
//! 16. **Gopher2600 models this differently and loses:** a charge counter
//!     incremented once per `resistance` steps, with the host resistance
//!     clamped to 20–200 steps (`paddle.go:37-38,267-303` \[2\]).
//!     The crossing times do not match Stella's RC curve at the extremes.
//!     Per the reference rule the contract is Stella's model above.
//!     \[1\]\[2\] (divergence recorded; single-source (Stella))
//! 17. **Moved pots mid-charge:** if the host changes R (or the connection
//!     kind) while charging, the voltage continues from its current value
//!     toward the new target with the new time constant. The implementer
//!     should integrate the existing voltage, not restart the timer.
//!     \[1\] (single-source (Stella))
//!
//! ### 3.3 The 16-bit resistance step (core/host contract)
//!
//! 18. Plan D9 fixes the host→core boundary: a paddle position arrives as
//!     a **16-bit resistance step** `s` ∈ [0, 65535], and mouse/analog
//!     mapping stays in the host. \[10\] This specification fixes the
//!     meaning of the step so both sides agree: `s` is the fraction of the
//!     1 MΩ pot travel: `R_ohm = s × 1_000_000 / 65535` (integer
//!     division, truncating).
//!     `s = 0` is minimum resistance (≈155 cc crossing), `s = 65535` is
//!     1 MΩ (379-line crossing). One step is ≈15.3 Ω ≈ 1.3 colour clocks
//!     of crossing time, far below one scanline — the resolution games
//!     can observe is set by their poll loop (usually whole scanlines),
//!     not by the step. \[1\]\[10\] (Stella's internal model is a float
//!     fraction of the same 1 MΩ range, `Paddles.cxx` analog paths; the
//!     u16 step is this plan's contract, not Stella's)
//! 19. **Fire buttons are digital and timestamped** like joystick fire
//!     (§1 item 6): they change SWCHA between reads inside a frame.
//!     \[1\] (single-source (Stella))
//!
//! ### 3.4 The INPT4/5 latch (VBLANK D6)
//!
//! 20. Writing VBLANK with D6 = 1 enables latching on INPT4/5: a press
//!     (pin low) captured while enabled holds INPT D7 at 0 until a VBLANK
//!     write with D6 = 0 clears the latch (held value becomes released),
//!     after which INPT follows the pin again. This exists so games can
//!     poll fire buttons once per frame without missing short presses
//!     during paddle charge timing. \[1\]\[2\]
//! 21. **Capture timing — hardware vs Stella (definite rule).** On
//!     hardware the latch is an asynchronous circuit inside the TIA: a
//!     low pulse on pin 6 is captured at the moment it occurs while
//!     latching is enabled, whether or not the guest reads INPT4/5 in
//!     between. Stella instead captures lazily, at INPT read time only
//!     (`LatchedInput.cxx:28-53`, called from `TIA.cxx:587-597` \[1\]), so
//!     a low pulse that both starts and ends between two INPT reads is
//!     **missed by Stella and captured by hardware**. Contract for this
//!     core: the I/O layer delivers pin-6 level transitions with
//!     timestamps, and capture-while-enabled is asynchronous, owned by
//!     the TIA specification (R-TIA, #362); Stella's read-time capture is
//!     a recorded divergence for pulses shorter than the guest's read
//!     spacing. Latch power-on state is likewise the TIA cut's business
//!     (Stella starts held-at-pressed until a D6 = 0 write; U-1451).
//!     \[1\] (single-source (Stella) for the read-time behaviour; the
//!     asynchronous rule is the hardware contract, owner #362)
//!
//! ## 4. Driving controller (Indy 500 wheel, CX50)
//!
//! 22. The wheel is a rotary encoder, not a potentiometer. Its two encoder
//!     lines are pins 1 and 2 (SWCHA up/down bits); pins 3/4 carry nothing
//!     on the hardware controller (Stella's optional splitter buttons on
//!     pins 3/4 are a host-mapping convenience, not part of the device,
//!     and are out of scope for the core contract). \[1\]\[3\]
//!     (consensus for pins 1/2; single-source (Stella) for the splitter
//!     exclusion)
//! 23. **Gray sequence on (pin2, pin1)**, one step per detent. Advancing
//!     Stella's index walks `11 → 01 → 00 → 10 → 11 …` (table
//!     {0x03, 0x01, 0x00, 0x02} on pins 1/2, `Driving.cxx:79-85` \[1\]);
//!     retarding walks it backwards. MAME's lookup walks the same
//!     4-cycle from a different start phase in the opposite index
//!     direction as its host wheel value increases
//!     (`00 → 01 → 11 → 10`, `wheel.cpp:72-76` \[3\]). Each step changes
//!     exactly one pin, which is what lets games decode direction by
//!     sampling SWCHA twice per frame (or oftener). **Reset phase:**
//!     Stella constructs at index 0, presenting `(pin2,pin1) = (1,1)`;
//!     that is the contract phase at machine reset. Which physical
//!     rotation (clockwise viewed from the player) advances the index is
//!     a host-mapping definition: the host must map its wheel direction
//!     onto index advance/retard consistently and state the choice; the
//!     core contract is only the cycle, the single-pin steps, and the
//!     reset phase. \[1\]\[3\] (consensus on the cycle; reset phase
//!     single-source (Stella))
//! 24. **Fire is pin 6** (INPT4/5), an ordinary active-low button with the
//!     §3.4 latch. \[1\]\[3\] (consensus)
//! 25. **Sampling-time consequence:** the encoder state must be evaluated
//!     at the cycle of each SWCHA read, and a host wheel that turns more
//!     than one detent between two guest reads aliases — that is faithful
//!     hardware behaviour, and the host mapping (not the core) is
//!     responsible for spreading wheel motion across the frame. \[1\]\[10\]
//!     (single-source (Stella) for the host-side spreading; the aliasing is
//!     inherent)
//!
//! ## 5. Keypad / keyboard controller (12-key pad)
//!
//! The classic 12-key pad (1–9, \*, 0, #) is a 4-row × 3-column matrix
//! with **fixed physical wiring**: rows are the four SWCHA pins
//! (pin 1 = keys 1/2/3, pin 2 = 4/5/6, pin 3 = 7/8/9, pin 4 = \*/0/#) and
//! columns are pin 5 = column 1 (INPT0/2), pin 9 = column 2 (INPT1/3),
//! pin 6 = column 3 (INPT4/5). The guest drives one row low at a time
//! (inactive rows high, or released via SWACNT — §1 item 1) and reads
//! the three columns. \[1\]\[2\]\[3\] (consensus; wiring verified in
//! Stella `Keyboard.cxx:59-117` and MAME `keypad.cpp:82-100`)
//!
//! ```text
//! Row (SWCHA pin)   Column 1 (pin 5)   Column 2 (pin 9)   Column 3 (pin 6)
//! pin 1             1                  2                  3
//! pin 2             4                  5                  6
//! pin 3             7                  8                  9
//! pin 4             *                  0                  #
//! ```
//!
//! 26. **Row drive:** the guest sets the row pins as SWCHA outputs. The
//!     inactive rows are held high (or left high-impedance via SWACNT);
//!     the scanned row is pulled low. A pressed key connects its column to
//!     its row. \[1\]\[2\]\[3\] (consensus)
//! 27. **Column reading is through the RC/latch circuits, literally:**
//!     - a column whose pressed key ties it to a row held **low** reads 0
//!       (capacitor discharged through the key);
//!     - a column tied to a row held **high** reads 1 after the capacitor
//!       charges through the key with near-zero external resistance
//!       (Stella `connectToVcc()` with R = 0 external, §5.2);
//!     - the pin-6 column reads directly (with the §3.4 latch applied if
//!       the guest enabled it — keypad drivers normally keep D6 = 0 while
//!       scanning).
//!       **Several keys in one column:** if keys in the same column connect
//!       it to different rows, a pressed key on **any low row wins**: the
//!       column reads ground regardless of other pressed keys on high rows
//!       (Stella checks all low-row keys in the column before any high-row
//!       key, `Keyboard.cxx:59-75` \[1\] — the wired-AND result of the low
//!       row shorting the column). **Idle columns** (no key pressed): the
//!       pin-5 and pin-9 columns are pulled to VCC through 4.7 kΩ (§5.2),
//!       and the pin-6 column reads high (digital, no key means not
//!       grounded). \[1\] (wiring consensus \[1\]\[2\]\[3\]; multi-key
//!       result and idle resistances single-source (Stella))
//! 28. **Settle time — two different numbers, do not conflate.** (a) The
//!     Stella Programmer's Guide tells the *guest programmer* to wait
//!     ≈400 µs between driving a row and reading the columns (quoted in
//!     Gopher2600 `keypad.go:225` \[2\], which does not emulate any
//!     delay). (b) In Stella's RC model the idle column (VCC through
//!     4.7 kΩ + R0) rises across the trip point in ≈560 colour clocks
//!     ≈ **156 µs** from discharged; a key tied to a high row charges
//!     through near-zero external resistance (≈155 colour clocks,
//!     ≈43 µs); a key tied to a low row discharges through the key.
//!     The 400 µs guide figure is a safe guest-side bound covering the
//!     slowest (idle-column) case on hardware, not a simulator constant.
//!     The core must therefore *not* latch column values at row-write
//!     time; the guest-visible settle falls out of §3's circuit.
//!     U-1452 records whether silicon matches this explanation.
//!     \[1\]\[2\] (guide figure single-source via \[2\]; RC times
//!     single-source (Stella))
//!
//! ### 5.2 Idle-column resistance (Stella detail)
//!
//! 29. With no key pressed in a column, Stella presents the pin-5/pin-9
//!     columns as VCC through an internal 4.7 kΩ resistance
//!     (`Keyboard.hxx:83`, `Keyboard.cxx:77-88` \[1\]), so an idle column
//!     charges to 1 in ≈ (4700+1800) Ω terms — roughly 560 colour clocks
//!     (≈156 µs, ≈2.5 lines) — and a column tied to a low row discharges through
//!     the key (near-zero resistance) almost immediately. If the core
//!     instead needs a simpler contract, this resistance is the knob that
//!     sets the observed settle time of item 28. \[1\] (single-source
//!     (Stella), U-1452)
//!
//! ## 6. Booster Grip (CBS Electronics, Omega Race)
//!
//! 30. A normal joystick (pins 1–4 directions, pin 6 fire) plus **two extra
//!     buttons on the paddle pins**: one on pin 5 (INPT0/2) and one on
//!     pin 9 (INPT1/3). Unlike a Mega Drive C button (§7), a Booster button
//!     is *pulled to VCC only while pressed* and disconnected otherwise:
//!     pressed charges its capacitor to 1 quickly (no pot resistance),
//!     unpressed leaves the node holding its charge (0 after a dump).
//!     Games that use the Booster dump the ports each frame and poll
//!     INPT0–3 like paddles with only two positions. \[1\]\[3\]
//!     (consensus; MAME names the same pins, `joybooster.cpp:37-43`)
//! 31. **Polarity warning:** Booster-pressed reads INPT = 1; Mega-Drive-
//!     C-pressed reads INPT = 0 (§7). Software distinguishes the devices
//!     by this polarity and by which pin is alive. The core must keep the
//!     two polarities distinct per device type. \[1\]\[2\] (consensus)
//!
//! ## 7. Sega Mega Drive / Genesis pad (and the `Joy2B`+ pattern)
//!
//! 32. **What works on a stock 2600:** directions on pins 1–4, **B button
//!     as pin-6 fire**, and **C button on pin 9** (INPT1 left / INPT3
//!     right), active low against a held-high idle: unpressed C presents
//!     VCC (INPT reads 1 after charging), pressed C presents ground (INPT
//!     reads 0). Pin 5 (INPT0/2) is modelled held at VCC, which games use
//!     as a works-like-a-Mega-Drive-pad presence flag after a dump.
//!     \[1\]\[2\]\[9\] (consensus Stella + Gopher2600 for directions,
//!     B, active-low C and the pin-5 presence flag; startup wiring
//!     `Genesis.cxx:21-27` and `Genesis.cxx:40-45` \[1\])
//!     32a. **Modelling divergence — how C reaches INPT.** Stella drives the
//!     pin-9 RC node (VCC idle / ground pressed, §3) so C inherits dump
//!     and recharge timing; Gopher2600 writes the INPT1/3 value directly
//!     with no RC (`gamepad.go` secondInptx \[2\]). Contract: Stella's
//!     RC presentation (item 35). On real pads the pin-5 supply story is
//!     variant-dependent: the pad expects +5 V on pin 5, which on a 2600
//!     is an analog input node, and its mux chip/select pull-up behaviour
//!     varies by construction — the pin-5 "presence" level is an
//!     emulator-modelled idealisation, not a measured pad property
//!     (U-1455). \[9\] (hardware pin-5/mux detail confidence low; the
//!     emulator agreement above is separate from that hardware claim)
//! 33. **Why only B and C:** the pad multiplexes its buttons with a select
//!     line on DE-9 pin 7 (TH). On the console pin 7 is fixed +5 V (§1
//!     item 4), so the pad is permanently in its "high-select" state:
//!     pins 1–4 = directions, pin 6 = B, pin 9 = C. **A and Start (the
//!     low-select pair on pins 6/9), and X/Y/Z/Mode on six-button pads,
//!     are unreachable on an unmodified 2600** — software cannot toggle
//!     pin 7. Rewiring adapters that swap pins 5/7 are hardware
//!     modifications, not console behaviour, and are out of scope.
//!     \[8\]\[9\] (consensus for the limitation; confidence medium)
//! 34. **Six-button and third-party pads are unreliable here:** their
//!     internal multiplexers are powered from the wrong pin on a 2600 and
//!     some stop responding entirely. The core contract is the
//!     well-behaved pad of item 32 (Stella/Gopher model); pad-variant
//!     breakage is a hardware-lab question (U-1455). \[9\] (single-source,
//!     confidence low)
//! 35. **Dump interaction:** because C is read through the RC node, a
//!     guest that dumps the ports every frame (paddle-style polling)
//!     must release the dump and wait for the idle-VCC charge before
//!     reading C as "not pressed"; immediately after release every pad
//!     reads C-pressed. Competent two-button homebrew polls C without
//!     dumping, or accounts for the recharge. The core needs no special
//!     case: §3's circuit produces this. \[1\] (single-source (Stella))
//! 36. **`Joy2B`+ (two-extra-button joystick)** follows the Booster pin
//!     pattern with the Mega Drive polarity: C-equivalent on pin 9 and a
//!     third button on pin 5, both ground-when-pressed against VCC idle.
//!     \[1\] (single-source (Stella), `Joy2BPlus.cxx:49-56`)
//!
//! ## 8. Pointing devices: Trak-Ball, Atari mouse, Amiga mouse
//!
//! All three are quadrature encoders on pins 1–4 with a pin-6 fire button;
//! they differ only in how the four encoder lines are encoded.
//! \[1\]\[3\] (consensus on the wiring)
//!
//! 37. **Atari CX22/CX80 Trak-Ball (trackball mode only).** The hardware
//!     unit has a mode switch; MAME's device explicitly covers trackball
//!     mode only, not its joystick-emulation mode (`trakball.cpp` header
//!     \[3\]), and this specification likewise covers trackball mode
//!     only (joystick mode is §2). Per axis the encoder presents a
//!     **direction level** and a **phase level**, in this explicit pin
//!     order (values are pin levels, higher-numbered pin first):
//!
//!     ```text
//!     X axis (pin2, pin1): phase 0: right (0,0)  left (0,1)
//!                          phase 1: right (1,0)  left (1,1)
//!     Y axis (pin4, pin3): phase 0: up    (0,1)  down (0,0)
//!                          phase 1: up    (1,1)  down (1,0)
//!     ```
//!
//!     i.e. pin 1 is high exactly when the last X motion was leftward,
//!     pin 3 is **low when the last Y motion was downward** (high = up),
//!     and pins 2/4 are the phase bits toggling once per count. Rolling
//!     right advances the X phase count, left retards it; rolling down
//!     advances the Y phase count, up retards it. **On reversal** the
//!     direction level flips immediately while the phase count is
//!     retained, so the next step walks the phase the other way — the
//!     direction line is a latch of the last step direction, not a
//!     function of position. Power-on phase is count 0 with last
//!     direction right/up: `(pin2,pin1) = (0,0)`, `(pin4,pin3) = (0,1)`.
//!     MAME's CX22 model (`trakball.cpp:136-148` \[3\]) agrees on this
//!     structure (direction bit + phase bit, same polarities); Stella's
//!     tables are `TrakBall.hxx:44-55` \[1\]. \[1\]\[3\] (consensus
//!     for the structure and polarities)
//! 38. **Atari mouse (homebrew).** True Gray-code quadrature, direction-
//!     independent (reversing motion reverses the walk). In explicit
//!     higher-pin-first order, advancing count walks:
//!
//!     ```text
//!     X axis (pin2, pin1): (0,0) -> (0,1) -> (1,1) -> (1,0) -> (0,0)
//!     Y axis (pin4, pin3): (0,0) -> (0,1) -> (1,1) -> (1,0) -> (0,0)
//!     ```
//!
//!     Power-on phase is count 0: all four pins low. (`AtariMouse.hxx:44-55`
//!     \[1\]) \[1\] (single-source (Stella), U-1454)
//! 39. **Amiga mouse (homebrew).** Gray-style, but the axes use different
//!     pin pairs — **X on pins 4/2, Y on pins 3/1** — in this explicit
//!     order (higher-numbered pin first), advancing count walks:
//!
//!     ```text
//!     X axis (pin4, pin2): (0,0) -> (1,0) -> (1,1) -> (0,1) -> (0,0)
//!     Y axis (pin3, pin1): (0,0) -> (1,0) -> (1,1) -> (0,1) -> (0,0)
//!     ```
//!
//!     Power-on phase is count 0: all four pins low. This is consistent
//!     with the Amiga hardware pinout (H-pulse pin 2 / HQ-pulse pin 4,
//!     V-pulse pin 1 / VQ-pulse pin 3 \[12\], official). The difference
//!     from item 38 is exactly why the device type must be chosen per
//!     port: a game written for one encoding misreads the other.
//!     (`AmigaMouse.hxx:44-55` \[1\]) \[1\] (single-source (Stella) for
//!     the tables, U-1454; pin pairing corroborated by \[12\])
//! 40. **Buttons.** Left/fire is pin 6 in all three, with the §3.4 latch.
//!     On real Amiga hardware the **right button is on pin 9** (and a
//!     third button on pin 5) \[12\] (official) — on a 2600 those land
//!     on the INPT1/3 (and INPT0/2) RC nodes. Stella does **not** model
//!     the pin-9 button as a pin signal: its host layer ORs both host
//!     mouse buttons onto the pin-6 fire (`PointingDevice.cxx:96-105`
//!     \[1\]). Contract: pin-6 fire only for the core device model; a
//!     pin-9 right-button reading is a possible homebrew-specific
//!     extension, not part of the adopted contract (U-1454).
//!     \[1\]\[12\] (single-source (Stella) for the pin-6-only model)
//! 41. **Motion spreading is a host problem:** a real encoder changes
//!     lines as the ball/hand moves, at times unrelated to frames. The
//!     core contract is only that each SWCHA read returns the encoder
//!     state at that cycle (§1 item 6, §4 item 25), advancing/retarding
//!     the counts of items 37–39 as the host's timestamped transitions
//!     arrive. Stella spaces host mouse motion evenly across the cycles
//!     of a frame (`PointingDevice.cxx:53-105` \[1\]); the core accepts
//!     timestamped quadrature transitions from the host instead.
//!     \[1\]\[10\] (single-source (Stella) for the spreading,
//!     plan D9 for the timestamped contract)
//!
//!
//! ## 9. `CompuMate` keyboard (`SpectraVideo`)
//!
//! The `CompuMate` is not a one-jack device: its keyboard occupies **both
//! jacks at once** and its column selection is driven by the cartridge
//! (the CM scheme, owned by the cartridge cut), not by the RIOT alone.
//! What the I/O layer must provide is this pin contract:
//! \[1\] (single-source (Stella))
//!
//! 42. **Column counter (4017) — hardware rule and Stella divergence.**
//!     The keyboard matrix is scanned by a 4017 decade counter in the
//!     `CompuMate` unit, clocked and reset from the cartridge side of SWCHA
//!     (the CM cartridge scheme, owned by the cartridge cut):
//!
//!     - **Reset:** SWCHA D5 **high** resets the counter to column 0 and
//!       inhibits clocking while high (`CartCM.hxx:49-77` \[1\]).
//!     - **Advance:** a **rising edge** on SWCHA D6 advances the column by
//!       one (mod 10), only while D5 is low.
//!     - **Priority:** reset wins over clock — a D6 edge with D5 high does
//!       not advance. (The 4017's asynchronous master-reset behaviour;
//!       hardware.)
//!
//!     Stella diverges twice (`CartCM.cxx:86-102` \[1\]): it reacts only
//!     to writes to the exact address `$0280`, advances on **every** such
//!     write whose D6 bit is high (level, not edge), and applies reset
//!     *then* advance within one write — so a write with D5|D6 both high
//!     lands on column 1 where hardware stays at 0. **Contract: the
//!     hardware rule above** (edge-triggered advance, reset priority),
//!     because the 4017 behaviour is documented in the reference's own
//!     hardware notes; Stella's level trigger is recorded as a divergence
//!     (a driver that holds D6 high across writes, expecting one advance
//!     per write, is non-conforming guest code). The counter state is
//!     owned jointly: the cartridge cut owns the counter and its SWCHA
//!     bit meanings (bank/RAM/cassette share D0–D7); this I/O cut owns
//!     consuming the selected column to drive the row lines below. The
//!     handoff is a single integer `column ∈ 0..9`, updated by the cart
//!     side on each SWCHA write and read by the I/O side when presenting
//!     row states. \[1\] (hardware rule from the reference's own notes;
//!     Stella divergence single-source (Stella))
//! 43. **Key matrix (10 columns × 4 rows)** and **row lines.** The
//!     *selected* column exposes exactly four row lines, all active low:
//!     left pin 6 (INPT4 = row 0), right pin 3 (SWCHA D2 = row 1), right
//!     pin 6 (INPT5 = row 2), right pin 4 (SWCHA D3 = row 3). A pressed
//!     key in the selected column pulls its row line low; lines for
//!     unselected columns are not presented at all. The full matrix
//!     (rows 0–3 top to bottom, columns 0–9 left to right; `ent` = Enter,
//!     `spc` = Space, `<`/`>` = brackets) is:
//!
//!     ```text
//!     row 0:  7   6   8   2   3   0   9   5   1   4
//!     row 1:  U   Y   I   W   E   P   O   T   Q   R
//!     row 2:  J   H   K   S   D   ent L   G   A   F
//!     row 3:  M   N   <   X   C   spc >   B   Z   V
//!     ```
//!
//!     (`CartCM.hxx:79-95`, `CompuMate.cxx:100-143` \[1\])
//!     \[1\] (single-source (Stella))
//! 44. **Modifier lines (Func/Shift) — polarity resolved.** Hardware
//!     notes in Stella's own header are internally contradictory: the
//!     bit list says INPT0/INPT3 read `1 = key pressed`, while a later
//!     sentence says the buttons "pull the paddle input low when
//!     pressed". Stella's implementation follows the bit list: Func
//!     (left pin 5 = INPT0) and Shift (right pin 9 = INPT3) rest at
//!     **ground (INPT reads 0)** and present **VCC (reads 1) while
//!     pressed** (`CompuMate.cxx:63-75,136-143` \[1\]). **Contract:
//!     Stella's polarity** (pressed = 1), with the pull-low sentence
//!     recorded as erroneous documentation; confidence medium (the
//!     header's own bit list corroborates Stella). Like keypad columns,
//!     these read through the §3 RC nodes: read them without an
//!     intervening dump, or allow recharge time after one.
//!     \[1\] (single-source (Stella); confidence medium)
//! 45. **Idle analog pins INPT1/INPT2.** Left pin 9 (INPT1) and right
//!     pin 5 (INPT2) carry no key signal. Stella drives both to VCC with
//!     no resistance (`CompuMate.hxx` `CMControl` defaults,
//!     `CompuMate.cxx:63-68` \[1\]); the hardware notes describe them
//!     "always HIGH (pulled high thru 20K resistor)" (`CartCM.hxx:62-63`).
//!     **Contract: Stella's driven-high presentation** (INPT1/2 read 1
//!     promptly after any dump releases), recording the 20 kΩ pull-up
//!     (which would recharge in ≈1,900 colour clocks) as the hardware
//!     note divergence. A guest probing "`CompuMate` present" by dumping
//!     and watching INPT1/2 sees 1 either way after a few lines.
//!     \[1\] (single-source (Stella) vs hardware note; confidence low)
//! 46. **Both-ports consequence for the host model:** selecting a
//!     `CompuMate` on one jack must consume the other jack too. The
//!     host event model needs a two-port device kind (plan D9 level B
//!     \[10\]).
//!
//!
//! ## 10. `MindLink` (unreleased head controller)
//!
//! `MindLink` (1984, unreleased) sends a 16-bit sensor word to the guest one
//! bit per SWCHA write. \[1\] (single-source (Stella), via z26)
//!
//! 47. **Transfer (core terms, no wrap).** The device state is a 16-bit
//!     word `W`, a bit mask that starts at bit 0, and the four digital
//!     pin levels. Pins 2 (and the idle defaults of 1/3/4) rest high;
//!     pin 6 is not used. Three events act on the mask:
//!
//!     - **Reload (host presents a new word):** mask := bit 0, then the
//!       present-step below runs once. In core terms the host delivers a
//!       fresh 16-bit word with a timestamp (typically once per frame /
//!       input poll); the device itself has no reload trigger. Before
//!       the first reload the word is the power-on default (Stella:
//!       `0x2A00`, `MindLink.hxx:130-134` \[1\]) with mask at bit 0 and
//!       pins 1–4 all high.
//!     - **Present-step (on reload, and on each SWCHA write to the port
//!       — Stella's `controlWrite`, `MindLink.cxx:28-67` \[1\]):** if the
//!       *effective* pin-1 level is high (the resolved level presented
//!       to the device, §1 item 1: guest driving pin 1 low blocks the
//!       step; pin 1 as an input presents high and allows it), then
//!       pin 3 := low, pin 4 := (bit `W[mask]`), mask <<= 1. If pin 1
//!       is low, **nothing changes** — pins keep their levels and the
//!       mask does not advance.
//!     - **Exhaustion:** after bit 15 is presented, the mask shifts to
//!       bit 16 and beyond. The word has no such bit, so pin 4 reads low
//!       on every further qualifying present-step and pin 3 stays low;
//!       **the device does not wrap to bit 0** — only a reload restarts
//!       the word. A guest that writes SWCHA more than sixteen times
//!       per host word sees trailing zeros, exactly as in Stella.
//!
//!     Bits go least-significant first. \[1\] (single-source (Stella),
//!     via z26; the no-wrap behaviour is an implementation fact, U-1456)
//! 48. **Word format.** Bits 14–0 are the sensor position (Stella's host
//!     mapping clamps its mouse-derived value to `0x0B00..0x6500`;
//!     `MindLink.hxx:112-114` \[1\]). **Bit 15 is not original hardware
//!     signalling:** Stella's code says explicitly that setting it from
//!     the host mouse button is an "additional option (NOT existing in
//!     original hardware!)" (`MindLink.cxx:43-47` \[1\]). The real
//!     trigger mechanism (a muscle-tension threshold on the sensor
//!     value, per the title-specific thresholds noted in the header) is
//!     not asserted here. Contract: the host supplies all sixteen bits
//!     as a host-mapping choice; the core presents them verbatim.
//!     \[1\] (single-source (Stella) for the clamp/default; bit 15
//!     explicitly host-added per the reference's own comment, U-1456)
//! 49. Pins 5, 9, 6 carry no `MindLink` signal: the RC nodes are
//!     disconnected and pin 6 reads high. \[1\] (single-source (Stella))
//!
//!
//! ## 11. `SaveKey` and `AtariVox` (right jack, 24LC256 EEPROM)
//!
//! 50. **One device, two products.** The `SaveKey` is a bare 32 KiB
//!     24LC256 I²C EEPROM in a DE-9 shell; the `AtariVox` is the same EEPROM
//!     plus a `SpeakJet` speech chip. Both plug into the **right jack**
//!     (plan D9; homebrew drivers assume right-port wiring). Electrically
//!     Stella also allows the left jack — same pins, other SWCHA nibble —
//!     but games are written for the right, so the core contract is
//!     right-jack-only. \[1\]\[2\]\[5\]\[10\] (consensus for the right jack;
//!     single-source (Stella) for left-jack tolerance)
//! 51. **Pin assignment (right jack):** pin 3 (SWCHA D2) = **SDA**, pin 4
//!     (SWCHA D3) = **SCL**. Pins 1 and 2 are unused by the `SaveKey`; on
//!     the `AtariVox` pin 1 = `SpeakJet` DATA and pin 2 = `SpeakJet` READY
//!     (§11.3). Pins 5, 6, 9 are unused (pin 6 reads high). \[1\]\[2\]
//!     (consensus)
//!
//! ### 11.1 I²C protocol over SWCHA
//!
//! 52. **Line resolution and the simultaneous-write rule.** The guest
//!     drives SCL (pin 4) and SDA (pin 3) through SWCHA/SWACNT (§1
//!     item 1): output bits present their latch level to the peripheral,
//!     input bits present high/released, and **either register's write
//!     republishes both pins in the same CPU cycle**. The device sees
//!     only the resolved pair `(SCL_new, SDA_new)` together with the old
//!     pair `(SCL_old, SDA_old)` and its own SDA drive state. Processing
//!     order within one simultaneous update (Stella
//!     `MicroChip24LC.hxx:420-465`, `SaveKey.cxx:52-68` \[1\]):
//!
//!     1. **Clock first:** if SCL fell (old high, new low), the falling
//!        edge is processed with the *old* SDA level (bit sample / ACK
//!        advance / read-bit output — item 55). If SCL rose, only the
//!        clock level updates.
//!     2. **Data second:** a START is recognised only if SDA fell while
//!        the (already updated) SCL is high **and** the device is not
//!        itself holding SDA low; a STOP likewise only on SDA rising
//!        with SCL high and the device not holding SDA low. A
//!        simultaneous SDA+SCL fall therefore samples the bit and
//!        cannot be a START; a simultaneous SDA fall + SCL rise *is* a
//!        START (clock update lands first).
//!
//!     The SDA line read back by the guest is wired-AND: high only if
//!     the master presents high **and** the device is not pulling low
//!     (`readSDA`, `MicroChip24LC.hxx:71-76` \[1\]). The guest reads
//!     ACKs and read data by releasing pin 3 (SWACNT input, or latch
//!     high) and reading SWCHA D2. \[1\] (single-source (Stella) for the
//!     processing order, U-1453)
//! 53. **Bytes are MSB-first; device byte `1010_000w`.** `0xA0` = write,
//!     `0xA1` = read (A2/A1/A0 strapped 000). Any other first byte aborts
//!     (no ACK, back to idle). ACK = device pulls SDA low for the ninth
//!     clock (item 55). Host bytes are shifted in MSB-first on SCL
//!     falling edges. \[1\]\[2\]\[6\] (consensus; datasheet \[6\] §§4–5)
//! 54. **Addressing.** After a write device byte, two address bytes
//!     follow, high then low. The word address is **15 bits**
//!     (`0x0000–0x7FFF`): the top bit of the address-high byte is a
//!     don't-care and is ignored (datasheet Fig. 5-2 \[6\]); the
//!     effective address is `(high & 0x7F) << 8 | low`. The internal
//!     address pointer starts at **0** at power-on, is loaded by the
//!     address bytes of a write transaction, and is the pointer a bare
//!     read (`0xA1` with no preceding address bytes in that
//!     transaction) starts from — the "current address read" of the
//!     datasheet. After a byte/page write commits, the pointer sits
//!     past the last byte written (within page-wrap rules, item 56);
//!     after read bytes it increments per byte and rolls over from
//!     `0x7FFF` to `0x0000` (datasheet §8 \[6\]). \[1\]\[6\]
//!     (official datasheet for the 15-bit/don't-care/roll-over rules)
//! 55. **ACK and read-data drive edges (device side).** The device
//!     changes its SDA drive **only on SCL falling edges**, and only
//!     then:
//!
//!     - completing a host byte (8th falling edge): drive SDA low
//!       (= ACK) for device/address/data bytes; for a read device byte,
//!       drive low for the ACK clock as well;
//!     - at the ACK clock's falling edge: release SDA (address/data
//!       ACKs), or load the byte at the pointer and drive its MSB
//!       (read data), then drive successive bits on each falling edge;
//!     - after the eighth read bit: release SDA for the master's
//!       ACK/NAK clock and advance the pointer; a master NAK (SDA high
//!       at that clock) ends the read.
//!
//!     \[1\] (single-source (Stella) for the falling-edge drive points;
//!     the ACK/read sequence itself is consensus \[1\]\[2\]\[6\], U-1453)
//! 56. **Write transaction and page wrap (explicit exception).** START,
//!     `0xA0`, ACK, address-high, ACK, address-low, ACK, data bytes
//!     (`ACKed`, buffered in a 64-byte page buffer), STOP. **Page size is
//!     64 bytes** (512 pages). On STOP the buffer commits to the image,
//!     wrapping within the page if the guest wrote past its end
//!     (datasheet §6.2 \[6\], official). **Stella diverges:** it
//!     truncates at the page end and discards the remainder
//!     (`MicroChip24LC.hxx:552-572` \[1\]). **Contract: hardware wrap**
//!     (recorded exception to Stella, like §9 item 42); conforming
//!     drivers never cross a page, so the divergence is observable only
//!     to broken guests. \[1\]\[2\]\[6\] (official datasheet vs
//!     single-source (Stella); datasheet wins as hardware truth)
//! 57. **Incomplete byte / aborted write.** Bytes already `ACKed` into
//!     the page buffer are **not** committed unless the transaction
//!     ends with a STOP after a complete address-plus-at-least-one-data
//!     byte sequence and no partial byte in flight: a STOP mid-byte
//!     (host bits shifted but byte incomplete), a repeated START
//!     mid-byte, or a STOP with address bytes but no data discards the
//!     whole buffered write, forgets the loaded address, and does
//!     **not** arm the write-cycle timer. \[1\] (single-source (Stella),
//!     `MicroChip24LC.hxx:506-600`)
//! 58. **Read transaction:** START, `0xA1`, ACK, data bytes out MSB-first
//!     (item 55), master ACKs each byte (SDA low) except the last
//!     (NAK = SDA high), STOP. **Random read** (the usual pattern) is
//!     write-address-bytes then repeated START (no STOP) then `0xA1`;
//!     a repeated START must not commit any buffered write (there is
//!     none in a read-address sequence) and must not be treated as a
//!     STOP. \[1\]\[2\]\[6\] (consensus)
//!
//! ### 11.1a Guest timing limits and write-cycle timer
//!
//! 59. **Datasheet limits the guest must respect** (24LC256 at
//!     2.5–5.5 V, DS20001203 Table 1-2, §§4–8 \[6\], official): SCL
//!     frequency **≤ 400 kHz**; SCL high time **≥ 600 ns**; SCL low time
//!     **≥ 1,300 ns**; data setup to SCL rising edge **≥ 100 ns** (data
//!     stable while SCL is high, changes only while SCL is low except
//!     START/STOP). At 6507 speeds a compliant bit-bang loop is three
//!     orders of magnitude inside these limits (one SCL period is tens
//!     of CPU cycles ≈ tens of µs). The core imposes **no** minimum SCL
//!     period or frequency gate of its own — it is edge-driven per
//!     items 52/55, as in Stella; guests violating the datasheet limits
//!     still get Stella's edge behaviour. Whether real silicon (with
//!     its input spike filter) agrees for sub-100 ns violations is
//!     U-1453. \[6\] (official limits)
//!
//! 60. **Write-cycle (busy) timer — chosen rule.** The datasheet
//!     specifies the internal write cycle as **5 ms maximum** (TWC,
//!     Table 1-2 \[6\]); during it the device does not ACK (ACK polling
//!     is the normal readiness test). Stella instead uses a fixed
//!     **5,965 CPU cycles on every standard** (NTSC-derived:
//!     `5 ms × 3,579,545 / 3`, truncated; `MicroChip24LC.hxx:732-768`
//!     \[1\]), which exceeds 5 ms slightly at PAL/SECAM CPU rates.
//!     **Contract: per-standard timer, `ceil(0.005 × f_CPU)` CPU cycles**
//!     (NTSC 5,966; PAL 5,912; SECAM 5,938), counted from the committing
//!     STOP; the device is busy (no ACK, STARTs ignored) while elapsed
//!     is strictly less than that count. Recorded divergence from
//!     Stella's fixed count; observable only to guests that poll ACK
//!     with sub-5 ms timeouts. \[1\]\[6\] (official bound; divergence
//!     recorded)
//!
//! ### 11.2 Persistence contract
//!
//! 61. **Image:** exactly **32 KiB (32,768 bytes)**, initialised to `0xFF`
//!     when no image exists. Erased state is `0xFF`, not `0x00`.
//!     \[1\]\[2\] (consensus)
//! 62. **STOP commits in-emulation; the session persists later.** At the
//!     committing STOP (item 56) the buffered page lands in the
//!     emulator's EEPROM image immediately — subsequent reads in the
//!     same run see the new bytes, and the write-cycle timer of item 60
//!     starts. That is distinct from *persisting* the image to storage:
//!     the session layer may write the file only from non-speculative
//!     state (never from rewind/run-ahead frames; plan session rules
//!     \[10\]), and a crash before that write loses the bytes exactly
//!     as a power cut during the chip's internal write cycle would.
//!     Stella writes its file on device destruction when dirty
//!     (`MicroChip24LC.hxx` destructor \[1\]); the multi-frame
//!     durability policy is session-owned, not this cut's. One shared
//!     image per profile serves `SaveKey` and `AtariVox` (Stella merges
//!     legacy separate files into one \[1\]). \[1\]\[10\] (consensus for
//!     size/init/shared image; commit-vs-persist split is this plan's
//!     session contract)
//! 63. **Savestate identity:** the EEPROM *contents* are external media
//!     (item 62), but the in-flight I²C transaction state (partial byte,
//!     page buffer, busy-timer start cycle, line levels, address
//!     pointer) is machine state and must be saved/restored, or a state
//!     loaded mid-byte continues with a corrupted transaction. \[1\]
//!     (single-source (Stella))
//!
//! ### 11.3 `AtariVox` `SpeakJet` line (speech ignored, deterministic)
//!
//! 64. **Framing and READY — definite model.** The guest bit-bangs an
//!     asynchronous serial stream on pin 1 (idle high): **19,200 baud,
//!     8N1 framing** (one start bit, eight LSB-first data bits, one stop
//!     bit) to the `SpeakJet`; pin 2 is READY, high when the chip can
//!     accept a byte. **This core ignores speech** (plan D9 \[10\]), so
//!     the contract is fixed as follows, with no hidden state:
//!
//!     - **READY (pin 2) is permanently high** in the speech-disabled
//!       model, so guest drivers that poll READY never hang.
//!     - Byte reception (only needed if a future cut logs or synthesises
//!       speech) follows Stella's measured receiver: any falling edge on
//!       the idle-high line starts a byte (no start-bit validation);
//!       data bit 0 is sampled **87 CPU cycles** after the start edge
//!       (25-cycle sample offset + one 62-cycle bit period), then one bit
//!       every **62 CPU cycles**, LSB first, eight bits, no stop-bit
//!       check, byte acted on whatever its stop level
//!       (`AtariVox.hxx:151-153`, `AtariVox.cxx:121-165` \[1\]; Gopher2600
//!       uses the same 62-cycle count \[2\]). At NTSC CPU rate 62 cycles
//!       ≈ 19,244 baud; the fixed cycle count (not a per-standard baud
//!       conversion) is the contract, matching both references.
//!     - Pin-1 traffic must not disturb the EEPROM lines: the driver's
//!       I²C writes pulse pin 1 low as a side effect and a real `SpeakJet`
//!       would hear those as garbage bytes. Emitting or dropping them is
//!       presentation policy, not machine state; no receiver state enters
//!       savestate identity while speech stays disabled.
//!       \[1\]\[2\]\[10\] (consensus for framing/timing; READY-always-high
//!       is this plan's definite choice for the disabled model)
//!
//!
//! ## 12. Console switches
//!
//! ### 12.1 Power is the only machine reset
//!
//! 65. **Power (on/off) is hardware.** It cuts/restores console power;
//!     turning it on is the only event that produces a true power-on
//!     reset of CPU, TIA, RIOT and cartridge. There is no other machine
//!     reset in the system. \[1\]\[7\]\[10\] (consensus)
//! 66. **Game Reset is not a reset.** It is momentary SWCHB D0 (active
//!     low) and nothing more: no CPU reset, no TIA/RIOT reset, no banking
//!     change. Games poll it (often as "start") and restart themselves.
//!     Same for Select (D1). \[1\]\[3\]\[7\] (consensus)
//! 67. **Momentary vs latching:** Reset/Select are momentary inputs with
//!     timestamps — a press/release between two SWCHB reads inside one
//!     frame must be visible to the second read (Stella replays them at
//!     the read's window position, `Switches.cxx:119-141` \[1\];
//!     momentary update `Switches.cxx:100-118`).
//!     Difficulty and TV type are latching configuration switches; they
//!     read as their current set state. \[1\]\[10\] (consensus for the
//!     semantics; single-source (Stella) for the replay mechanism)
//! 68. **Power-on switch defaults are configuration**, set from the
//!     session/catalog (plan D5/D10), not hardware constants: the
//!     reference defaults are difficulty A/A, colour TV type, Reset and
//!     Select released (SWCHB = `0xFF` with difficulty and colour bits
//!     set), which matches Stella's initial `0xFF` plus property
//!     overrides in `Switches.cxx:28-52`. \[1\] (single-source (Stella)
//!     for the default values; the configurability is plan D10 \[10\])
//!
//! ### 12.2 SECAM hardwires the TV-type bit low
//!
//! 69. On SECAM consoles there is no working Color/B&W switch input:
//!     SWCHB D3 is **grounded and reads 0 (B&W)** as an input; with
//!     SWBCNT D3 = 1 it reads its latch (RIOT behaviour 4). SECAM software
//!     reads the B&W luma tables and the encoder colours them (§13).
//!     \[7\]\[10\] (medium confidence for the grounded pin value)
//!
//! ### 12.3 Unused SWCHB bits
//!
//! 70. Bits D2, D4, D5 have no console switch. Read as inputs they read 1
//!     (pulled up) in both references \[1\]\[3\]. They are not dead,
//!     however: with SWBCNT configuring PB2/PB4/PB5 as outputs the guest
//!     can store bits there (Combat does), which is RIOT-cut behaviour,
//!     noted here only so the switch table
//!     is not misread as "bits are constant". \[7\] (confidence medium)
//!
//! ### 12.4 Model differences (heavy/light sixer, four-switch, Jr.)
//!
//! 71. **No electrically observable I/O difference is known between
//!     models.** All models present the same two DE-9 jacks, the same
//!     SWCHA/SWCHB/INPT wiring and the same six switches.
//!     What changed is mechanical and cosmetic: heavy sixer → light sixer
//!     (thinner case/shielding, 1978), four-switch models move the two
//!     difficulty switches from the front to the rear next to the jacks
//!     (CX2600A, c. 1980–81) and consolidate two boards into one, and the
//!     Jr. (1984 EU / 1986 US) shrinks the case with slider switches.
//!     \[8\] (single-source survey \[8\], confidence medium)
//! 72. **Contract:** the core exposes one switch set (§12.1–12.3) for all
//!     models; model selection, if offered at all, is presentation
//!     (switch placement in the UI). If a future hardware test shows an
//!     electrical difference (e.g. drive strength after the four-switch
//!     board consolidation removed discrete buffers), it arrives as a new
//!     unknown revision, not as a silent change. U-1458.
//!
//! ## 13. TV standards: clocks and lines
//!
//! ### 13.1 Three distinct rates: TIA clock, video oscillator, scheduler rate
//!
//! Three rates must not be conflated:
//!
//! - **TIA (colour) clock — the scheduler rate.** The TIA's pixel/CPU
//!   clock: CPU clock = TIA clock ÷ 3, one scanline = 228 colour clocks
//!   = 76 CPU cycles. This is the only rate the core scheduler needs.
//! - **Video oscillator — chroma/subcarrier generation (presentation).**
//!   NTSC uses the TIA clock itself as the colour subcarrier
//!   (3,579,545 Hz). PAL and SECAM boards carry a **separate video
//!   oscillator** in a 5:4 ratio to the TIA clock: PAL 4,433,618 Hz
//!   (4.43361875 MHz subcarrier; 4/5 × it = 3,546,894 Hz TIA clock),
//!   SECAM 4,453,125 Hz (4/5 × it = 3,562,500 Hz TIA clock) \[13\].
//!   The video oscillator affects RF/composite colour encoding
//!   (presentation/palette domain), **not** CPU/TIA timing, and the core
//!   does not schedule from it. Confidence: medium (board reconstruction
//!   \[13\]; the 5:4 ratio is exact arithmetic on the tabulated rates).
//! - **Scheduler (Md tick) rate** — ADR-0020 uses 45 ticks per colour
//!   clock on each console's grid (§13.3). This is exact for NTSC and
//!   SECAM and a scheduling approximation for PAL.
//!
//! | Standard | TIA clock (scheduler) | Video oscillator | CPU clk (÷3) | Nominal lines | Hz/frame |
//! |---|---|---|---|---|---|
//! | NTSC | 3,579,545 Hz | = TIA clock | 1,193,182 Hz | 262 | 59.92 Hz (≈60) |
//! | PAL | 3,546,894 Hz | 4,433,618 Hz | 1,182,298 Hz | 312 | 49.86 Hz (≈50) |
//! | SECAM | 3,562,500 Hz | 4,453,125 Hz | 1,187,500 Hz | 312 | 50.08 Hz (≈50) |
//!
//! Sources: NTSC/PAL crystals and CPU rates agree in Stella
//! (`ConsoleTiming.hxx:26-28` \[1\], CPU-clk constants in `CartARM.cxx:62-63`
//! and peers), Gopher2600 (`clocks.go:31-34` \[2\], sourced there from the
//! Woodgrain Wizard clock-speed survey \[4\]), and MAME (NTSC
//! `3.579575_MHz_XTAL` on the base `a2600` driver vs `3.579545` on the
//! POP variant — a 30 Hz documentation-level discrepancy in MAME, and
//! PAL `3.546894` on both PAL drivers, `a2600.cpp:189,200,211,242` \[3\]).
//! **Contract values are the table above** (NTSC 3,579,545, the value that
//! also makes the plan-D2 1/15-of-MD-master identity exact, §13.3).
//! SECAM CPU rate 1,187,500 Hz (= 3,562,500 ÷ 3) is consensus
//! \[1\]\[2\]; no MAME SECAM driver exists (MAME has NTSC and PAL `a2600`
//! drivers only \[3\]). (consensus, except the MAME 30 Hz NTSC typo-level
//! divergence noted)
//!
//! 73. **"Nominal" is a convention, not a console property.** Nothing in
//!     the hardware generates 262 or 312 lines: the TIA counts whatever
//!     the guest's VSYNC program produces (§14). 262/312 are the line
//!     counts at which the frame rate lands on ≈60/≈50 Hz with the
//!     crystals above, and every reference uses them as the auto-detect
//!     anchors (§14.2). A guest may legally produce 263, 280, or a
//!     variable count per frame. \[1\]\[2\]\[3\]\[10\] (consensus)
//! 74. **PAL-60 and SECAM-60 are display formats, not consoles:** a PAL
//!     or SECAM cartridge image run at 262 lines, and NTSC-colour
//!     variants at 312 lines, occur in the catalogs (Stella `FrameLayout`
//!     enumerates ntsc/pal/pal60/ntsc50 \[1\]; Gopher2600 likewise lists
//!     PAL60/PAL-M specs \[2\]). They change presentation (palette + line
//!     anchors), never the crystal of the emulated console. The console
//!     standard and the cartridge display format are separate catalog
//!     facts (plan D5 \[10\]).
//!
//! ### 13.2 Colour-clock / CPU-cycle arithmetic per frame
//!
//! 75. Per nominal frame: NTSC 262 lines × 228 cc = **59,736 colour
//!     clocks** = 19,912 CPU cycles. PAL/SECAM 312 × 228 = **71,136 cc**
//!     = 23,712 CPU cycles. One CPU cycle is always exactly 3 colour
//!     clocks on every standard. \[1\]\[2\] (consensus; Stella computes
//!     nominal cycles/sec as lines × 76 × rate in
//!     `EmulationTiming.cxx:157-168` \[1\])
//!
//! ### 13.3 Fit with the project timebase (plan D2)
//!
//! 76. **NTSC exact, PAL approximate (plan D2 scheduling approximation):**
//!     the NTSC TIA clock is exactly 1/15 of the MD NTSC master clock
//!     (53,693,175 / 15 = 3,579,545), so one colour clock is exactly
//!     45 Md ticks and one CPU cycle 135 ticks. For PAL, 45 ticks/cc is
//!     the D2 *scheduling approximation*: the tabulated PAL TIA clock
//!     (3,546,894 Hz) is 53,203,424 / 15 = 3,546,894.93… rounded down by
//!     <1 Hz, so the approximation drifts by ≈0.84 Md ticks per nominal
//!     frame against the tabulated clock (≈1 ms/hour) — accepted by D2
//!     as exact for scheduling. \[10\] (plan decision D2; arithmetic
//!     verified for this specification)
//! 77. **SECAM has its own Md rate.** Its 3,562,500 Hz TIA clock
//!     divides neither Sega master (about 45.215 NTSC or 44.803 PAL
//!     ticks per colour clock). ADR-0020 resolves U-1450 with a local
//!     160,312,500 Hz Md epoch. At 45 ticks per colour clock and 135
//!     per CPU cycle this gives exactly 1,187,500 CPU cycles/s. Keep
//!     the Md tag and use this rate throughout the board and host.
//!     \[1\]\[2\]\[10\] (consensus on frequencies, project timing policy)
//!
//! ## 14. VSYNC, frame cutting and the visible window
//!
//! The 2600 has no vertical counter: the frame is whatever the guest
//! programs. The TIA exposes a VSYNC line the guest toggles; everything
//! below is *presentation policy* for turning that stream into host
//! frames (plan D4 \[10\]). This cut fixes the facts the policy must
//! respect and records each reference's convention.
//!
//! ### 14.1 VSYNC conventions in the references
//!
//! 78. **Qualifying width (floor) and cut edge — Stella.** A VSYNC
//!     rising edge is *pending*; it is promoted to real only when it has
//!     survived **2 line-boundary callbacks** (`onNextLine` increments a
//!     pending counter; at ≥2 the pulse qualifies) — units are whole
//!     scanlines counted at line boundaries, not colour clocks
//!     (`FrameManager.cxx:52-65` \[1\]). The **cut** (frame complete +
//!     frame start notification) happens at the **falling edge** of a
//!     qualified pulse, so the frame origin is the end of VSYNC, in
//!     whatever part of a line the guest drops it. A pulse falling
//!     before promotion is discarded. **Fallback ceiling:** while
//!     waiting (before or during VSYNC), a counter increments only
//!     *conditionally* — in `waitForVsyncStart` when the frame already
//!     exceeds `frameLines-3` (or at startup) and VBLANK is on or the
//!     frame exceeds 624 lines; in `waitForVsyncEnd` when VBLANK is on
//!     or the frame exceeds 624 lines — and a cut is forced when that
//!     counter **exceeds 50** (`FrameManager.cxx:68-96` \[1\]). The
//!     earliest possible cut is therefore a qualified pulse's falling
//!     edge — never earlier than 2 line boundaries after the rising
//!     edge. \[1\] (single-source (Stella))
//! 79. **MAME instead reconfigures the screen when the counted frame
//!     height is within ±3 lines of 262/312/328/342**
//!     (`a2600.cpp:122,460-470` \[3\]) — a tolerance-window convention, with
//!     no minimum-pulse rule. \[3\] (single-source (MAME))
//! 80. **Gopher2600 validates at deassertion and cuts at the next line
//!     boundary — its frame origin is the end of VSYNC, not the rising
//!     edge.** When VSYNC goes inactive, the pulse is accepted iff its
//!     whole-scanline count (`activeScanlineCount`) is ≥ the
//!     configurable minimum (default **2 scanlines**,
//!     `preferences/television.go:96` \[2\]); the frame cut then fires
//!     at the next scanline boundary (clock wrap at 228) with
//!     `fromVSYNC` set (`television.go:623-633,655-695` \[2\]). Without
//!     a validated VSYNC it falls back to **natural flyback**: at
//!     ≥350 lines (`AbsoluteMaxScanlines`) if the previous frame was
//!     synced, or past `min(349, TotalScanlines)` in continuing
//!     unsynced state. \[2\] (single-source (Gopher2600))
//!     80a. **Project contract (ADR-0020).** A pulse of one whole line,
//!     228 colour clocks, qualifies at any phase. Cut on its fall even
//!     mid-line, unless it comes before the 20th horizontal wrap
//!     after a qualified one (retrace). Independently force a marked
//!     cut at 675 wraps since the previous cut, counting every wrap
//!     regardless of VBLANK or acquisition state. A coincident qualified
//!     fall wins. Only presentation uses the selected visible window.
//!
//! 81. **Nominal anatomy inside one validated frame** (the Programmer's
//!     Guide pattern quoted by Gopher2600 \[2\]): NTSC ≈ 3 VSYNC lines +
//!     37 VBLANK lines + 192 visible + 30 overscan = 262; PAL/SECAM ≈
//!     3 + 45 + 228 + 36 = 312. These are *recommended guest layouts*,
//!     not hardware guarantees — many games use other counts, and some
//!     never blank part of the picture. \[2\] (official guide figures as
//!     quoted; consensus as conventions)
//!
//! ### 14.2 Auto-detection of the standard / layout
//!
//! 82. **Stella auto-detects at startup only, then locks.** A startup
//!     frame-layout detector counts lines between VSYNC pulses, scores
//!     NTSC (262) vs PAL (312) over the first frames (skipping an initial
//!     "garbage" count), optionally overrides with a per-hue pixel
//!     histogram, and simulates input to get past title screens;
//!     control then passes to the fixed-layout frame manager, which
//!     never re-detects. The detected layout can still be forced by the
//!     user/catalog. (`FrameLayoutDetector.hxx:20-100` \[1\])
//!     \[1\] (single-source (Stella))
//! 83. **Gopher2600 AUTO detection is startup-only.** When the requested
//!     spec is AUTO (and only then), during the startup stability window
//!     (`1 < stableFrames < 6`, `television.go:34-38,806-826` \[2\]) it
//!     flips NTSC→PAL when the counted frame exceeds **302** lines
//!     (strict `> PALTrigger`, `specifications.go:253` \[2\]) and
//!     PAL→NTSC at ≤302. Once stable, AUTO never flips again; its
//!     resizer then adapts the window (§14.3). \[2\] (single-source
//!     (Gopher2600))
//! 84. **MAME never auto-detects the console standard** — NTSC and PAL
//!     are separate drivers with separate crystals/screens
//!     (`a2600.cpp:189-242,606-662` \[3\]); only the screen height
//!     re-derives from the counted frame (item 79). \[3\]
//!     (single-source (MAME))
//! 85. **Contract for this project (plan D4/D5):** the console standard
//!     comes from the catalog/user (never from line counting alone),
//!     while the *visible window* may auto-detect from the validated
//!     frame stream with locking and hysteresis, and the user may
//!     override both. The references agree that line counting is a
//!     usable signal; they disagree on whether the window then stays
//!     fixed (Stella/MAME) or keeps adapting (Gopher2600).
//!     \[1\]\[2\]\[3\]\[10\] (divergence recorded; plan D4 is the contract,
//!     U-1457 for the algorithm)
//!
//! ### 14.3 Visible-window conventions (first line, height)
//!
//! Line numbers use each reference's own origin: Stella counts lines
//! from the falling edge of the validated VSYNC pulse (item 78);
//! Gopher2600 counts from the first line boundary after VSYNC
//! deassertion (item 80) — both are therefore ≈VSYNC-end origins,
//! differing by less than one line; MAME counts screen lines from its
//! generated frame top. "First visible line" is where that reference's
//! output window starts; heights are in scanlines.
//!
//! 86. **Stella (fixed per layout):** first visible line **23** (NTSC) /
//!     **32** (PAL) lines after the validated VSYNC pulse *ends*, window
//!     height **228** (NTSC) / **274** (PAL), regardless of the guest's
//!     actual VBLANK timing; user vsize/vcenter adjustments scale/shift
//!     this fixed window. (`FrameManager.hxx:38-51`,
//!     `FrameManager.cxx:150-195,287-320` \[1\]) The window is anchored
//!     to VSYNC, not to the guest's VBLANK edges.
//!     \[1\] (single-source (Stella))
//! 87. **Gopher2600 (adaptive, "Atari-safe" anchors):** safe window
//!     NTSC lines **40–232** (192 high: 3 VSYNC + 37 VBLANK above, 30
//!     overscan below) and PAL/SECAM **48–276** (228 high: 3 + 45 above,
//!     36 below); its *ideal* NTSC window expands to **29–242** (213
//!     high) for a 4:3 picture, and the resizer may extend between
//!     **23–250** (NTSC) / **30–305** (PAL) / **30–299** (SECAM) following
//!     the guest's actual non-blank extent. Candidate collection
//!     (`examine`) ignores non-VSYNC frames and resets pending state on
//!     them, but the **commit counter itself has no VSYNC gate** — the
//!     synced check in `commit()` is commented out (`resizer.go:224-253`
//!     \[2\]): a changed candidate arms a **3-frame pending counter**
//!     (`framesUntilResize = 3`) that decrements once per frame and
//!     commits at zero if the candidate still differs.
//!     (`specifications.go:282-400`, `resizer.go:132-290` \[2\])
//!     \[2\] (single-source (Gopher2600))
//! 88. **MAME (fixed screen geometry per driver):** NTSC visible starts
//!     at screen line **24**, height **223** (192 + 31); PAL starts at
//!     line **32**, height **259** (228 + 31), on a 228-colour-clock line
//!     (`a2600.cpp:616,649` \[3\]).
//!     \[3\] (single-source (MAME))
//! 89. **Horizontal extent is not in dispute:** all references use 160
//!     visible colour clocks per 228-clock line (68 clocks of horizontal
//!     blanking), from the Programmer's Guide. \[1\]\[2\]\[3\] (consensus)
//! 90. **Stability requirements any of these conventions must meet**
//!     (the reason the numbers differ is that hardware settles none of
//!     them): the window must not jump frame-to-frame on a constant
//!     guest (lock + hysteresis, plan D4 \[10\]); it must ignore frames
//!     the guest produced without a valid VSYNC; and it must tolerate
//!     guests that never drive VBLANK (Gopher2600 falls back to the
//!     extent of non-black pixels \[2\]; Stella/MAME simply show their
//!     fixed window). A catalogued window (plan D5) outranks auto-
//!     detection. \[1\]\[2\]\[3\]\[10\] (consensus on the requirements;
//!     ADR-0020 fixes the window policy recorded in U-1457)
//!
//! ## 15. XG-1 light gun (either jack)
//!
//! The XG-1 came with the XEGS and also works on the 7800. Its optical model
//! is [`crate::gun`], specified in the 7800 I/O header \[14\] §4. This section
//! holds what the 2600 board adds.
//!
//! 91. **Pins.** Pin 1 carries the trigger: 0 at rest and 1 while pulled.
//!     Pin 6 carries the sensor: low while it sees light. Pins 2–4, 5 and 9
//!     are open. Sentinel, the one 2600 cartridge sold for the gun, fires when
//!     the left jack's pin 1 *rises*. That agrees with the 7800 emulators in
//!     \[14\] and disagrees with Stella, which pulls pin 1 low while the button
//!     is down \[15\]. The game's own use decides. Medium (U-6600).
//! 92. **The sensor follows the TIA beam.** It sees the TIA's own pixel at
//!     its colour clock and its scan line, through the 28-clock delay of
//!     \[14\] item 12. Both blanks and colour code `$00` are dark. Columns
//!     count from the end of horizontal blank (clock 68), and lines count
//!     from the line wrap after the VSYNC fall, as the picture's raster does.
//!     A short, long or torn field therefore moves the light with the
//!     picture. Inferred from \[14\], low.
//! 93. **Pin 6 is published per colour clock.** INPT4/5 capture a light pulse
//!     while VBLANK D6 is set, even when it ends before the next read (§3.4
//!     item 21). Sentinel does not use the latch: it polls INPT4 11 times per
//!     line, 15 colour clocks apart, for 190 lines. Medium (read from the
//!     cartridge with SHA-1 `fcf5f8a7d6e59a339c2002e3d4084d87deb670fe`).
//! 94. **No aim offset.** Stella shifts the aim per title: 24 columns left and
//!     5 lines up for Sentinel, and then reports light from 5 lines below
//!     the aim to the end of the frame \[15\]. Here the position follows from
//!     the model alone, which puts Sentinel's first hit about 3 columns and
//!     9 lines from Stella's (U-6600). A title's offset is the calibration of
//!     a host, not hardware. A change of the shared model cannot remove the
//!     difference: Sentinel expects the first light about 4 lines below the
//!     point it marks, and the 7800 gun games expect it 2 to 18 lines above.
//!
//! # Known unknowns
//!
//! - [U-1450] — Decided by ADR-0020. See §13.3 for the SECAM Md epoch.
//! - [U-1451] — Paddle RC constants (1.8 kΩ, 68 nF, 50 Ω dump, 379-line
//!   trip point) and the INPT4/5 latch power-on state rest on Stella
//!   alone; no hardware measurement in the references confirms them.
//! - [U-1452] — Keypad settle: the guide's ≈400 µs guest delay vs
//!   Stella's ≈156 µs idle-column rise (4.7 kΩ) and ≈43 µs key-to-high-row
//!   rise: is the RC explanation the whole story on silicon, and does any
//!   guest read columns inside the settle window?
//! - [U-1453] — SaveKey/AtariVox I²C on simultaneous SDA+SCL SWCHA
//!   writes: Stella samples on the SCL falling edge with same-cycle
//!   pairing, Gopher2600 on the rising edge; which edges do real
//!   bit-bang drivers (and the 24LC256) actually require?
//! - [U-1454] — Atari/Amiga mouse quadrature tables and the Amiga pin-9
//!   right button on real hardware vs the Stella tables adopted here;
//!   which encoding do homebrew games that claim mouse support decode?
//! - [U-1455] — Mega Drive pad variants (six-button, third-party mux
//!   chips) on a 2600: which stop working, and does C remain readable
//!   when the guest dumps the paddle ports every frame?
//! - [U-1456] — `MindLink`: no-wrap transfer and reload event are defined
//!   in §10; the sensor range/power-on word rest on Stella/z26, bit 15 is
//!   explicitly host-added there, and the real trigger mechanism is
//!   unmeasured.
//! - [U-1457] — ADR-0020 decides the frame and crop policies. Physical
//!   receiver lock thresholds remain open under U-1411.
//! - [U-1458] — Whether the four-switch/Jr. board consolidation changed
//!   anything electrically observable at the jacks (drive strength,
//!   switch settling); adopted contract is "no observable difference".
//! - [U-6600] — The level of the XG-1 trigger wire on a 2600, and where the
//!   first lit read of a game lands compared with the aim (§15).
//!
//! # References
//!
//! 1. Stella contributors, [Stella emulator](https://github.com/stella-emu/stella)
//!    at commit `d3b63f66` (pinned 2026-12-17). Paths relative to
//!    `src/emucore/`. Key evidence: `Control.hxx:43-53` (jack pin map);
//!    `ConsoleTiming.hxx:26-28` and `CartARM.cxx:62-63`,
//!    `EmulationTiming.cxx:157-168` (clocks);
//!    `tia/AnalogReadout.hxx:63,156-167` and `tia/AnalogReadout.cxx:41-95`
//!    (paddle RC, dump, trip point); `tia/LatchedInput.cxx:28-37` (INPT4/5
//!    latch); `Joystick.cxx:97-101`, `Paddles.cxx:197,365`,
//!    `Driving.cxx:80-85`, `Keyboard.cxx:59-117` and `Keyboard.hxx:83`,
//!    `Booster.cxx:49-56`, `Genesis.cxx:21-27,40-45` and `Genesis.hxx:25-28`,
//!    `Joy2BPlus.cxx:49-56`, `TrakBall.hxx:46-55`, `AtariMouse.hxx:46-55`,
//!    `AmigaMouse.hxx:46-55`, `PointingDevice.cxx:53-105`,
//!    `MindLink.hxx:112-114` and `MindLink.cxx:35-67`,
//!    `CompuMate.cxx:63-143` and `CartCM.hxx:46-77`
//!    (controllers); `SaveKey.cxx:43-68`, `AtariVox.cxx:69-115`,
//!    `AtariVox.hxx:151-153`, `MT24LC256.hxx:24-29`,
//!    `MicroChip24LC.hxx:446-465,552-558,623-640,732-740` (EEPROM/SpeakJet);
//!    `Switches.hxx:100-120` and `Switches.cxx:28-118,119-141` (SWCHB,
//!    incl. momentary replay);
//!    `tia/frame-manager/FrameManager.hxx:38-51`,
//!    `FrameManager.cxx:60-96,287-320`,
//!    `FrameLayoutDetector.hxx:20-100` (VSYNC/visible window).
//! 2. `JetSetIlly` and contributors, [Gopher2600](https://github.com/JetSetIlly/Gopher2600)
//!    at commit `ad4c8d52` (pinned 2026-12-17). Paths relative to
//!    `hardware/`. Key evidence: `clocks/clocks.go:31-42` (CPU/TIA clocks,
//!    Woodgrain Wizard source); `peripherals/controllers/paddle.go:37-38,
//!    267-303`, `stick.go`, `gamepad.go:29-37,76-96`, `keypad.go:225-250`;
//!    `peripherals/savekey/savekey.go:181,254-378`,
//!    `peripherals/savekey/eeprom.go:31-34,113-122` (and its doc.go `AtariVox`
//!    Guide/datasheet links); `peripherals/atarivox/atarivox.go:260-265`;
//!    `television/specification/specifications.go:253,282-400`,
//!    `television/resizer.go:132-220`, `television/vsync.go` (standards,
//!    PAL trigger, adaptive window).
//! 3. MAME contributors, [MAME](https://github.com/mamedev/mame) at commit
//!    `c94e98df` (pinned 2026-12-17). Paths: `src/mame/atari/a2600.cpp:122,
//!    189-242,460-470,515-545,606-666` (crystals, screen geometry, SWB
//!    switches, height tolerance) and `src/devices/bus/vcs_ctrl/`
//!    (`ctrl.h` port pin documentation, `joystick.cpp`, `paddles.cpp`,
//!    `wheel.cpp:74-76`, `keypad.cpp:82-100` and `keypad.h:32-34`,
//!    `joybooster.cpp:37-43`, `trakball.cpp:136-148`). MAME has no SECAM
//!    2600 driver.
//! 4. Woodgrain Wizard, [2600 clock speeds survey](http://www.taswegian.com/WoodgrainWizard/tiki-index.php?page=Clock-Speeds)
//!    (the source cited by Gopher2600 `clocks.go` for NTSC/PAL/SECAM CPU
//!    rates). Confidence: medium (secondary survey, corroborated by
//!    \[1\]\[2\]\[3\]).
//! 5. Alex Herbert, `AtariVox` Programmer's Guide (16 Nov 2004), as linked
//!    from Gopher2600 `savekey/doc.go`:
//!    [AtariVox for the 7800 wiki](https://7800.8bitdev.org/index.php/AtariVox_for_the_7800).
//!    Protocol summary as implemented in \[1\]\[2\]; confidence medium.
//! 6. Microchip, [24AA256/24LC256/24FC256 256K I2C Serial EEPROM data sheet DS20001203](https://ww1.microchip.com/downloads/aemDocuments/documents/MPD/ProductDocuments/DataSheets/24AA256-24LC256-24FC256-256K-I2C-Serial-EEPROM-DS20001203.pdf):
//!    Table 1-2 AC characteristics (400 kHz max, 600 ns min SCL high,
//!    1,300 ns min SCL low, 100 ns min data setup at 2.5–5.5 V, TWC 5 ms
//!    max), §4–5 device addressing (don't-care top address bit), §6 page
//!    write wrap, §8 sequential-read roll-over. (The SPI 25LC family
//!    datasheet previously linked here was the wrong part.) Confidence:
//!    official for the values quoted.
//! 7. Martin Korth, [Atari 2600 specifications](https://problemkaputt.de/2k6specs.htm):
//!    SECAM consoles omit the colour switch (SWCHB bit 3 grounded); Game
//!    Reset/Select and the colour switch are software-visible only, Power
//!    and channel select are hardware. Confidence: medium.
//! 8. `ConsoleMods` Wiki, [Atari 2600 model differences](https://consolemods.org/wiki/Atari_2600:Atari_2600_Model_Differences):
//!    heavy/light sixer, four-switch and Jr. construction and switch
//!    placement. Confidence: medium (secondary survey).
//! 9. VOGONS forum, [Using Genesis/Mega Drive controllers on an Atari?](https://www.vogons.org/viewtopic.php?t=98403)
//!    and `AllPinouts`, [Sega Genesis joystick controller pinout](https://allpinouts.org/pinouts/connectors/videogame/sega-genesis-joystick-controller):
//!    pin-7 select held high on a 2600 leaves only directions + B + C
//!    reachable; six-button/third-party pads unreliable. Confidence:
//!    medium for the pin-7 argument, low for per-variant breakage.
//! 10. Tower of Power, [M-A26 Atari 2600 plan](https://plans.paulo.dev/p/m-a26-atari-2600-bb8cffbe)
//!     (decisions D2 timebase, D4 frame cutting/visible window,
//!     D5 catalog, D9 controllers, D10 power-on state), fetched
//!     2026-12-17.
//! 11. Tower of Power, RIOT specification (`crates/top-riot/src/lib.rs` in
//!     this repository): $280–$283 port register map and the resolved
//!     presented-level/read-back rule for port A (behaviour 3).
//! 12. Commodore-Amiga, [Amiga Hardware Reference Manual](http://amiga.serveftp.net/Datasheets/Amiga_Hardware_Reference_Manual.pdf),
//!     ch. 8 (Controller Port Interface, Table 8-1 and Mouse Buttons):
//!     Amiga mouse quadrature pin pairs (H/HQ on pins 2/4, V/VQ on pins
//!     1/3) and the right button on pin 9. Confidence: official.
//! 13. Board reconstruction of PAL/SECAM 2600 oscillator arrangement
//!     (`AtariAge`, [I feel sorry for the French too... but](https://forums.atariage.com/topic/298695-i-feel-sorry-for-the-french-too-but)):
//!     separate PAL video oscillator 4.433618 MHz and SECAM 4.453125 MHz
//!     in 5:4 ratio to the TIA clocks 3.546894 / 3.5625 MHz. Confidence:
//!     medium (secondary reconstruction; arithmetic corroborates the
//!     tabulated rates).
//! 14. `TopEmu`, Atari 7800 I/O specification (`crates/top-a7800/src/io.rs` in
//!     this repository) §4, items 12–19: the XG-1 trigger, latency, window
//!     and luminance, with the A7800 and js7800 evidence.
//! 15. Stella contributors \[1\], `Lightgun.cxx:27-118` at the same commit:
//!     trigger on pin 1, light on pin 6, and the offsets of each title.
//!     Confidence: low for the offsets, which were tuned by eye.
//!
//! Direct pinned-commit links for the most-cited Stella evidence
//! (commit `d3b63f664e7a9ea77f19bd7d568ac2fef88d0137`): [Genesis startup wiring](https://github.com/stella-emu/stella/blob/d3b63f664e7a9ea77f19bd7d568ac2fef88d0137/src/emucore/Genesis.cxx#L21-L27),
//! [Genesis C button](https://github.com/stella-emu/stella/blob/d3b63f664e7a9ea77f19bd7d568ac2fef88d0137/src/emucore/Genesis.cxx#L40-L45),
//! [Switches momentary replay](https://github.com/stella-emu/stella/blob/d3b63f664e7a9ea77f19bd7d568ac2fef88d0137/src/emucore/Switches.cxx#L119-L141),
//! [analog RC update](https://github.com/stella-emu/stella/blob/d3b63f664e7a9ea77f19bd7d568ac2fef88d0137/src/emucore/tia/AnalogReadout.cxx#L29-L124),
//! [frame-manager promotion/timeout](https://github.com/stella-emu/stella/blob/d3b63f664e7a9ea77f19bd7d568ac2fef88d0137/src/emucore/tia/frame-manager/FrameManager.cxx#L52-L96).
//!
//! [U-1450]: archived source
//! [U-1451]: archived source
//! [U-1452]: archived source
//! [U-1453]: archived source
//! [U-1454]: archived source
//! [U-1455]: archived source
//! [U-1456]: archived source
//! [U-1457]: archived source
//! [U-1458]: archived source
//!
//! [U-6600]: https://github.com/Tower-of-Power/topemu/blob/main/docs/unknowns/U-6600-a2600-xg1-trigger-and-offset.md

use top_state::Pod;

use crate::cart::tape::TapeKey;
use top_bus::av::VideoStandard;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
#[repr(u8)]
pub enum ConsoleSwitch {
    /// True while the momentary switch is pressed.
    Reset = 0,
    /// True while the momentary switch is pressed.
    Select = 1,
    /// True for colour.
    Colour = 3,
    /// True for difficulty A.
    LeftDifficulty = 6,
    /// True for difficulty A.
    RightDifficulty = 7,
}

pub const fn set_switch(pins: u8, switch: ConsoleSwitch, active: bool) -> u8 {
    let high = active ^ matches!(switch, ConsoleSwitch::Reset | ConsoleSwitch::Select);
    let mask = 1 << (switch as u8);
    (pins & !mask) | if high { mask } else { 0 }
}

/// Device wired to a controller jack. `Config::controllers` names the
/// power-on device of each jack and part of the identity; an
/// [`Input::Attach`] event changes the live device at its tick.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Controller {
    /// Open jack.
    Disconnected = 0,
    /// Four directions and a pin-6 trigger.
    Joystick = 1,
    /// Two potentiometers and two fire buttons.
    Paddles = 2,
    /// CX50 Gray-code encoder and trigger.
    Driving = 3,
    /// Four-row, three-column keypad matrix.
    Keypad = 4,
    /// Joystick with two active-high analog buttons.
    BoosterGrip = 5,
    /// Mega Drive pad with B and active-low C.
    SegaPad = 6,
    /// Joystick with two active-low analog buttons.
    Joy2BPlus = 7,
    /// Right-jack 24LC256 EEPROM.
    SaveKey = 8,
    /// Right-jack 24LC256 with speech READY held high.
    AtariVox = 9,
    /// CX22/CX80 Trak-Ball in trackball mode.
    Trackball = 10,
    /// Homebrew Atari mouse: Gray-code quadrature on pins 1 to 4.
    AtariMouse = 11,
    /// Homebrew Amiga mouse: X on pins 4 and 2, Y on pins 3 and 1.
    AmigaMouse = 12,
    /// `SpectraVideo` `CompuMate` keyboard. It occupies both jacks at once.
    CompuMate = 13,
    /// Unreleased `MindLink` head controller.
    MindLink = 14,
    /// XG-1 light gun (§15). A [`Jack`] never stores it: the board keeps the
    /// gun beside an open jack.
    LightGun = 15,
}

// The Atari 7800 saves this jack too, so the description of a stored device
// stays byte for byte the one of the first fifteen. The gun has its own chunk
// on the 2600 and its own field on the 7800.
impl Pod for Controller {
    const WIRE: u8 = 13;
    const WIRE_LEN: usize = 1;

    fn put<W: top_state::Put>(&self, w: &mut W) {
        debug_assert!(*self != Self::LightGun, "a jack stores the gun as open");
        self.code().put(w);
    }

    fn get<R: top_state::Get>(&mut self, r: &mut R) -> Result<(), top_state::StateError> {
        let mut code = 0u8;
        code.get(r)?;
        *self = Self::from_code(code)
            .filter(|&device| device != Self::LightGun)
            .ok_or(top_state::StateError::InvalidScalar)?;
        Ok(())
    }

    fn describe<W: top_state::Put>(w: &mut W) {
        w.put(b"enum(");
        u8::describe(w);
        for code in 0..=Self::MindLink.code() {
            code.put(w);
        }
        w.put(b")");
    }
}

impl Controller {
    pub const fn has_eeprom(self) -> bool {
        matches!(self, Self::SaveKey | Self::AtariVox)
    }

    const fn is_pointer(self) -> bool {
        matches!(self, Self::Trackball | Self::AtariMouse | Self::AmigaMouse)
    }

    /// Stable one-byte device code, as carried by host events and movies.
    #[must_use]
    pub const fn code(self) -> u8 {
        self as u8
    }

    /// The device with this stable code, if any.
    #[must_use]
    pub const fn from_code(code: u8) -> Option<Self> {
        Some(match code {
            0 => Self::Disconnected,
            1 => Self::Joystick,
            2 => Self::Paddles,
            3 => Self::Driving,
            4 => Self::Keypad,
            5 => Self::BoosterGrip,
            6 => Self::SegaPad,
            7 => Self::Joy2BPlus,
            8 => Self::SaveKey,
            9 => Self::AtariVox,
            10 => Self::Trackball,
            11 => Self::AtariMouse,
            12 => Self::AmigaMouse,
            13 => Self::CompuMate,
            14 => Self::MindLink,
            15 => Self::LightGun,
            _ => return None,
        })
    }
}

/// The devices in the two jacks after plugging `device` into `port`. The
/// `CompuMate` keyboard spans both jacks: plugging it in takes both, and
/// replacing it frees the other jack as well.
pub fn plug(mut devices: [Controller; 2], port: usize, device: Controller) -> [Controller; 2] {
    if device == Controller::CompuMate {
        return [Controller::CompuMate; 2];
    }
    if devices[port] == Controller::CompuMate {
        devices = [Controller::Disconnected; 2];
    }
    devices[port] = device;
    devices
}

/// A complete controller sample, with port 0 on the left and port 1 on the
/// right. Analog values and wheel direction are already mapped by the host.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Input {
    Joypad {
        port: u8,
        directions: u8,
        fire: bool,
        extra: [bool; 2],
    },
    Paddles {
        port: u8,
        resistance: [u16; 2],
        fire: [bool; 2],
    },
    Driving {
        port: u8,
        steps: i16,
        fire: bool,
    },
    Keypad {
        port: u8,
        rows: [u8; 4],
    },
    /// Relative motion since the previous sample, in encoder counts: positive
    /// `dx` is right and positive `dy` is down. Applies to the Trak-Ball and
    /// both mouse types. The host timestamps each count where it happened.
    Pointer {
        port: u8,
        dx: i16,
        dy: i16,
        fire: bool,
    },
    /// Reload the whole 16-bit `MindLink` sensor word.
    MindLink {
        port: u8,
        word: u16,
    },
    /// Aim and trigger of an XG-1. `x` is a column of the 160-wide picture and
    /// `y` a line of the beam's raster. Both are zero while `offscreen`.
    Gun {
        port: u8,
        x: u16,
        y: u16,
        offscreen: bool,
        trigger: bool,
    },
    /// One key of the `CompuMate` matrix goes down or up. Columns 0 to 9 run
    /// left to right and rows 0 to 3 top to bottom.
    CompuMateKey {
        column: u8,
        row: u8,
        down: bool,
    },
    /// Both `CompuMate` modifier keys at once.
    CompuMateModifiers {
        function: bool,
        shift: bool,
    },
    Switches {
        reset: bool,
        select: bool,
        colour: bool,
        difficulty_a: [bool; 2],
    },
    /// Plug `controller` into `port` at the event tick. The new device starts
    /// released: send a sample for it after the attach.
    Attach {
        port: u8,
        controller: Controller,
    },
    PowerOn,
    /// A key of the Supercharger's cassette deck. Carried as a console switch
    /// with a code past the five switches, so the input queue keeps its layout.
    Tape(TapeKey),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
#[repr(u8)]
pub enum InputKind {
    Switch = 0,
    Switches = 1,
    Joypad = 2,
    Paddles = 3,
    Driving = 4,
    Keypad = 5,
    Power = 6,
    Attach = 7,
    Pointer = 8,
    MindLink = 9,
    Key = 10,
    Modifiers = 11,
    Gun = 12,
}

#[derive(Clone, Copy, Pod)]
pub struct A2600InputChange {
    #[id(1)]
    pub at: Option<u64>,
    #[id(2)]
    pub kind: InputKind,
    #[id(3)]
    pub port: u8,
    #[id(4)]
    pub data: [u8; 5],
}

impl A2600InputChange {
    pub const VACANT: Self = Self::new(InputKind::Switch, 0, [0; 5]);

    pub const fn new(kind: InputKind, port: u8, data: [u8; 5]) -> Self {
        Self {
            at: None,
            kind,
            port,
            data,
        }
    }

    pub const fn from_input(input: Input) -> Self {
        use InputKind as K;
        match input {
            Input::Joypad {
                port,
                directions,
                fire,
                extra: [a, b],
            } => Self::new(
                K::Joypad,
                port,
                [directions, fire as u8, a as u8, b as u8, 0],
            ),
            Input::Paddles {
                port,
                resistance: [a, b],
                fire: [fa, fb],
            } => {
                let [al, ah] = a.to_le_bytes();
                let [bl, bh] = b.to_le_bytes();
                Self::new(
                    K::Paddles,
                    port,
                    [al, ah, bl, bh, fa as u8 | ((fb as u8) << 1)],
                )
            }
            Input::Driving { port, steps, fire } => {
                let [lo, hi] = steps.to_le_bytes();
                Self::new(K::Driving, port, [lo, hi, fire as u8, 0, 0])
            }
            Input::Keypad {
                port,
                rows: [a, b, c, d],
            } => Self::new(K::Keypad, port, [a, b, c, d, 0]),
            Input::Switches {
                reset,
                select,
                colour,
                difficulty_a: [left, right],
            } => Self::new(
                K::Switches,
                0,
                [
                    reset as u8,
                    select as u8,
                    colour as u8,
                    left as u8,
                    right as u8,
                ],
            ),
            Input::Attach { port, controller } => {
                Self::new(K::Attach, port, [controller.code(), 0, 0, 0, 0])
            }
            Input::Pointer { port, dx, dy, fire } => {
                let [xl, xh] = dx.to_le_bytes();
                let [yl, yh] = dy.to_le_bytes();
                Self::new(K::Pointer, port, [xl, xh, yl, yh, fire as u8])
            }
            Input::MindLink { port, word } => {
                let [low, high] = word.to_le_bytes();
                Self::new(K::MindLink, port, [low, high, 0, 0, 0])
            }
            Input::Gun {
                port,
                x,
                y,
                offscreen,
                trigger,
            } => {
                let [xl, xh] = x.to_le_bytes();
                let [yl, yh] = y.to_le_bytes();
                Self::new(
                    K::Gun,
                    port,
                    [xl, xh, yl, yh, trigger as u8 | ((offscreen as u8) << 1)],
                )
            }
            Input::CompuMateKey { column, row, down } => {
                Self::new(K::Key, 0, [column, row, down as u8, 0, 0])
            }
            Input::CompuMateModifiers { function, shift } => {
                Self::new(K::Modifiers, 0, [function as u8, shift as u8, 0, 0, 0])
            }
            Input::PowerOn => Self::new(K::Power, 0, [0; 5]),
            Input::Tape(key) => Self::new(K::Switch, 0, [key.code(), 0, key.operand(), 0, 0]),
        }
    }

    /// Whether the event is admissible when `controllers` are plugged in
    /// at its tick. `eeprom_slot` says whether the right jack has an image
    /// block to host a `SaveKey` or `AtariVox`.
    pub fn valid(self, controllers: [Controller; 2], eeprom_slot: bool) -> bool {
        let data = self.data;
        let device = controllers.as_slice().get(usize::from(self.port)).copied();
        match self.kind {
            InputKind::Switch => {
                self.port == 0
                    && match data[0] {
                        0 | 1 | 3 | 6 | 7 => data[1] <= 1 && [data[2], data[3], data[4]] == [0; 3],
                        // The deck keys of a cassette board: the operand is
                        // the load of a cue.
                        code => {
                            data[1] == 0
                                && data[3..] == [0; 2]
                                && TapeKey::from_code(code, data[2]).is_some()
                        }
                    }
            }
            InputKind::Switches => self.port == 0 && self.data.iter().all(|&bit| bit <= 1),
            InputKind::Joypad => {
                matches!(
                    device,
                    Some(
                        Controller::Joystick
                            | Controller::BoosterGrip
                            | Controller::SegaPad
                            | Controller::Joy2BPlus
                    )
                ) && data[0] <= 15
                    && data[1] <= 1
                    && data[2] <= 1
                    && data[3] <= 1
                    && data[4] == 0
            }
            InputKind::Paddles => device == Some(Controller::Paddles) && data[4] <= 3,
            InputKind::Driving => {
                device == Some(Controller::Driving) && data[2] <= 1 && [data[3], data[4]] == [0; 2]
            }
            InputKind::Keypad => {
                device == Some(Controller::Keypad)
                    && [data[0], data[1], data[2], data[3]]
                        .iter()
                        .all(|&row| row <= 7)
                    && data[4] == 0
            }
            InputKind::Pointer => device.is_some_and(Controller::is_pointer) && data[4] <= 1,
            InputKind::MindLink => {
                device == Some(Controller::MindLink) && [data[2], data[3], data[4]] == [0; 3]
            }
            InputKind::Gun => {
                device == Some(Controller::LightGun)
                    && data[4] <= 3
                    && (data[4] & 2 == 0 || data[..4] == [0; 4])
            }
            InputKind::Key => {
                self.port == 0
                    && controllers == [Controller::CompuMate; 2]
                    && data[0] < 10
                    && data[1] < 4
                    && data[2] <= 1
                    && [data[3], data[4]] == [0; 2]
            }
            InputKind::Modifiers => {
                self.port == 0
                    && controllers == [Controller::CompuMate; 2]
                    && data[0] <= 1
                    && data[1] <= 1
                    && data[2..] == [0; 3]
            }
            InputKind::Power => self.port == 0 && self.data == [0; 5],
            InputKind::Attach => Controller::from_code(data[0]).is_some_and(|controller| {
                (self.port == 1 || (self.port == 0 && !controller.has_eeprom()))
                    && (!controller.has_eeprom() || eeprom_slot)
                    && data[1..] == [0; 4]
            }),
        }
    }

    /// Check an ordered queue against the devices plugged in before its
    /// first event. An attach changes what later samples must match.
    pub fn queue_valid(
        mut controllers: [Controller; 2],
        eeprom_slot: bool,
        events: impl IntoIterator<Item = Self>,
    ) -> bool {
        for event in events {
            if !event.valid(controllers, eeprom_slot) {
                return false;
            }
            if event.kind == InputKind::Attach {
                let controller = Controller::from_code(event.data[0]).expect("validated device");
                controllers = plug(controllers, usize::from(event.port), controller);
            }
        }
        true
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
#[repr(u8)]
enum Source {
    Floating = 0,
    Ground = 1,
    Supply = 2,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
struct Connection {
    #[id(1)]
    source: Source,
    #[id(2)]
    ohms: u32,
}

impl Connection {
    const FLOATING: Self = Self {
        source: Source::Floating,
        ohms: 0,
    };
    const GROUND: Self = Self {
        source: Source::Ground,
        ohms: 1_800,
    };
    const SUPPLY: Self = Self::pot(0);
    const DUMP: Self = Self {
        source: Source::Ground,
        ohms: 50,
    };

    const fn pot(ohms: u32) -> Self {
        Self {
            source: Source::Supply,
            ohms: 1_800 + ohms,
        }
    }

    const fn active_low(pressed: bool) -> Self {
        if pressed { Self::GROUND } else { Self::SUPPLY }
    }
}

// Q48 unit voltage. Range-reduce the exponent to <=1/8, evaluate its
// alternating series, then square back. Keeping the time and voltage at
// the last physical edge makes guest reads independent of poll frequency.
const ONE: u64 = 1 << 48;
const fn multiply(a: u64, b: u64) -> u64 {
    #[allow(
        clippy::cast_possible_truncation,
        reason = "Q48 product shifted back into range"
    )]
    let result = ((a as u128 * b as u128 + (ONE / 2) as u128) >> 48) as u64;
    result
}

const fn decay(elapsed: u64, ohms: u32, ticks_per_second: u64) -> u64 {
    let numerator = elapsed as u128 * 1_000_000_000;
    let denominator = ohms as u128 * 68 * ticks_per_second as u128;
    if numerator >= 40 * denominator {
        return 0;
    }
    let quotient = numerator * ONE as u128 / denominator;
    #[allow(clippy::cast_possible_truncation, reason = "exponent bounded above")]
    let mut x = quotient as u64;
    let mut squarings = 0;
    while x > ONE / 8 {
        x = x.div_ceil(2);
        squarings += 1;
    }
    let mut sum = ONE;
    let mut term = ONE;
    let mut n = 1;
    while n <= 10 {
        term = multiply(term, x) / n;
        if n % 2 == 0 {
            sum += term;
        } else {
            sum -= term;
        }
        n += 1;
    }
    while squarings != 0 {
        sum = multiply(sum, sum);
        squarings -= 1;
    }
    sum
}

const NOMINAL_NTSC: u64 = 60 * 228 * 262 * super::COLOUR_TICKS;
const NOMINAL_50HZ: u64 = 50 * 228 * 312 * super::COLOUR_TICKS;
const POT_MAX: u32 = 1_000_000;
const CALIBRATION: u64 = 379 * super::LINE_TICKS;
const NTSC_TRIP: u64 = ONE - decay(CALIBRATION, POT_MAX + 1_800, NOMINAL_NTSC);
const PAL_TRIP: u64 = ONE - decay(CALIBRATION, POT_MAX + 1_800, NOMINAL_50HZ);

#[derive(Clone, Copy, Pod)]
struct Capacitor {
    #[id(1)]
    at: u64,
    #[id(2)]
    voltage: u64,
    #[id(3)]
    connection: Connection,
}

impl Capacitor {
    const COLD: Self = Self {
        at: 0,
        voltage: 0,
        connection: Connection::FLOATING,
    };

    fn voltage(self, at: u64, rate: u64) -> u64 {
        match self.connection.source {
            Source::Floating => self.voltage,
            Source::Ground => multiply(
                self.voltage,
                decay(at - self.at, self.connection.ohms, rate),
            ),
            Source::Supply => {
                ONE - multiply(
                    ONE - self.voltage,
                    decay(at - self.at, self.connection.ohms, rate),
                )
            }
        }
    }

    fn connect(&mut self, at: u64, rate: u64, connection: Connection) {
        if connection != self.connection {
            self.voltage = self.voltage(at, rate);
            self.at = at;
            self.connection = connection;
        }
    }
}

/// What the shared `CompuMate` keyboard presents on one jack. The board
/// resolves it from both jacks, because the matrix, the column counter and
/// the modifier keys live in different jacks' chunks.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Mate {
    /// 0 for the left jack, 1 for the right jack.
    side: u8,
    /// Pins 1 to 4 in bits 0 to 3, 0 while a pressed key pulls the line low.
    pins: u8,
    /// Pin 6, high while released.
    trigger: bool,
    /// Pins 5 and 9.
    analog: [Connection; 2],
}

impl Mate {
    const fn open(side: u8) -> Self {
        Self {
            side,
            pins: 15,
            trigger: true,
            analog: [Connection::FLOATING; 2],
        }
    }
}

/// The keyboard's presentation on both jacks at the current column.
pub fn mates(jacks: &[Jack; 2]) -> [Mate; 2] {
    let mut mates = [Mate::open(0), Mate::open(1)];
    if jacks[0].device != Controller::CompuMate || jacks[1].device != Controller::CompuMate {
        return mates;
    }
    let column = usize::from(jacks[0].gray).min(9);
    let pressed = (jacks[0].sample[column / 2] >> ((column % 2) * 4)) & 15;
    let modifiers = jacks[1].sample[0];
    let [left, right] = &mut mates;
    left.trigger = pressed & 1 == 0;
    left.analog = [
        if modifiers & 1 != 0 {
            Connection::SUPPLY
        } else {
            Connection::GROUND
        },
        Connection::SUPPLY,
    ];
    // Row 1 pulls pin 3 (bit 2) low and row 3 pulls pin 4 (bit 3) low.
    right.pins = 15 & !(((pressed & 0b0010) << 1) | (pressed & 0b1000));
    right.trigger = pressed & 4 == 0;
    right.analog = [
        Connection::SUPPLY,
        if modifiers & 2 != 0 {
            Connection::SUPPLY
        } else {
            Connection::GROUND
        },
    ];
    mates
}

/// Gray sequence of one encoder line pair as (high pin, low pin) values.
const ATARI_MOUSE: [u8; 4] = [0, 1, 3, 2];
const AMIGA_MOUSE: [u8; 4] = [0, 2, 3, 1];
/// Power-on word of the `MindLink` sensor.
const MINDLINK_WORD: [u8; 5] = [0x00, 0x2a, 0, 0, 0];
/// `MindLink` encoder byte: bits 0 to 4 count the bits presented so far
/// (saturating at 16), bits 5 and 6 are set while pin 3 and pin 4 are low.
const MINDLINK_POSITION: u8 = 0x1f;
const MINDLINK_PIN3_LOW: u8 = 0x20;
const MINDLINK_PIN4_LOW: u8 = 0x40;

#[derive(Clone, Copy, Pod)]
pub struct Jack {
    /// The latest host sample. A pointer keeps only its fire level here, a
    /// `MindLink` its sensor word, and the `CompuMate` keyboard its key matrix
    /// (one nibble per column, rows in bits 0 to 3) in the left jack and its
    /// modifier bits in the right jack.
    #[id(1)]
    sample: [u8; 5],
    /// Encoder state: the driving Gray step; a pointer's X and Y counts in
    /// bits 0 to 1 and 2 to 3 and, for the Trak-Ball, its last X and Y
    /// directions (left, down) in bits 4 and 5; the `MindLink` shift state; the
    /// `CompuMate` column counter in the left jack.
    #[id(2)]
    gray: u8,
    #[id(3)]
    capacitors: [Capacitor; 2],
    /// The device plugged in now. Power-on takes it from the configuration.
    #[id(4)]
    pub device: Controller,
}

impl Jack {
    /// What the jack stores for `device`. An XG-1 uses none of the circuits
    /// here, so its jack stays open and the board adds the gun's own pins.
    const fn stored(device: Controller) -> Controller {
        match device {
            Controller::LightGun => Controller::Disconnected,
            device => device,
        }
    }

    pub const fn cold(device: Controller) -> Self {
        let device = Self::stored(device);
        Self {
            sample: Self::released(device),
            gray: 0,
            capacitors: [Capacitor::COLD; 2],
            device,
        }
    }

    const fn released(device: Controller) -> [u8; 5] {
        if matches!(device, Controller::MindLink) {
            MINDLINK_WORD
        } else {
            [0; 5]
        }
    }

    /// Unplug the current device and plug in `device`, released and with its
    /// encoder at the origin. The capacitors keep their charge and are
    /// re-anchored by the following [`Jack::publish`].
    pub fn attach(&mut self, device: Controller) {
        let device = Self::stored(device);
        if self.device != device {
            self.device = device;
            self.sample = Self::released(device);
            self.gray = 0;
        }
    }

    /// Apply a sample at its tick. `outputs` is the resolved level of this
    /// jack's four port-A pins (pin 1 in bit 0).
    pub fn sample(&mut self, change: A2600InputChange, outputs: u8) {
        let data = change.data;
        match change.kind {
            InputKind::Driving => {
                // The low two bits of a two's-complement delta encode modulo four.
                self.gray = (self.gray + (data[0] & 3)) & 3;
            }
            InputKind::Pointer => {
                let dx = i16::from_le_bytes([data[0], data[1]]);
                let dy = i16::from_le_bytes([data[2], data[3]]);
                self.point(dx, dy);
                self.sample = [0, 0, 0, 0, data[4]];
                return;
            }
            InputKind::MindLink => {
                self.sample = data;
                self.gray = 0;
                self.mindlink_step(outputs);
                return;
            }
            InputKind::Key => {
                let (index, shift) = (usize::from(data[0] / 2), (data[0] % 2) * 4 + data[1]);
                if data[2] != 0 {
                    self.sample[index] |= 1 << shift;
                } else {
                    self.sample[index] &= !(1 << shift);
                }
                return;
            }
            InputKind::Modifiers => {
                self.sample = [data[0] | (data[1] << 1), 0, 0, 0, 0];
                return;
            }
            _ => {}
        }
        self.sample = data;
    }

    pub fn power(&mut self) {
        self.gray = 0;
        self.capacitors = [Capacitor::COLD; 2];
    }

    fn point(&mut self, dx: i16, dy: i16) {
        // The remainder modulo four of a two's-complement delta.
        let quarter = |delta: i16| u8::try_from(delta.rem_euclid(4)).expect("below four");
        let x = (self.gray + quarter(dx)) & 3;
        let y = ((self.gray >> 2) + quarter(dy)) & 3;
        let mut state = x | (y << 2) | (self.gray & 0x30);
        if self.device == Controller::Trackball {
            // The direction level is a latch of the last step direction.
            if dx != 0 {
                state = (state & !0x10) | (u8::from(dx < 0) << 4);
            }
            if dy != 0 {
                state = (state & !0x20) | (u8::from(dy > 0) << 5);
            }
        }
        self.gray = state;
    }

    /// One `MindLink` present-step: while pin 1 is effectively high, pin 3
    /// drops and pin 4 takes the next sensor bit. The word never wraps.
    fn mindlink_step(&mut self, outputs: u8) {
        if outputs & 1 == 0 {
            return;
        }
        let position = self.gray & MINDLINK_POSITION;
        let word = u16::from_le_bytes([self.sample[0], self.sample[1]]);
        let bit = position < 16 && (word >> position) & 1 != 0;
        self.gray =
            (position + 1).min(16) | MINDLINK_PIN3_LOW | if bit { 0 } else { MINDLINK_PIN4_LOW };
    }

    /// The `MindLink` clocks on a write to SWCHA.
    pub fn swcha_written(&mut self, outputs: u8) {
        if self.device == Controller::MindLink {
            self.mindlink_step(outputs);
        }
    }

    /// The `CompuMate` column counter sees the resolved levels of the left
    /// jack around a port-A change: D5 high resets it and holds it there, and
    /// a rising edge on D6 advances it one column.
    pub fn clock_column(&mut self, before: u8, after: u8) {
        if self.device != Controller::CompuMate {
            return;
        }
        if after & 2 != 0 {
            self.gray = 0;
        } else if before & 4 == 0 && after & 4 != 0 {
            self.gray = (self.gray + 1) % 10;
        }
    }

    const fn directions(self) -> u8 {
        self.sample[0]
    }

    const fn extra_buttons(self) -> [bool; 2] {
        [self.sample[2] != 0, self.sample[3] != 0]
    }

    const fn paddle_resistance(self) -> [u16; 2] {
        let [a_low, a_high, b_low, b_high, _] = self.sample;
        [
            u16::from_le_bytes([a_low, a_high]),
            u16::from_le_bytes([b_low, b_high]),
        ]
    }

    /// The resistance and the button of each paddle in the last sample, while
    /// the jack holds a pair.
    #[must_use]
    pub fn paddles(self) -> Option<[(u16, bool); 2]> {
        let ([first, second], [fire_first, fire_second]) =
            (self.paddle_resistance(), self.paddle_buttons());
        (self.device == Controller::Paddles).then_some([(first, fire_first), (second, fire_second)])
    }

    const fn paddle_buttons(self) -> [bool; 2] {
        [self.sample[4] & 1 != 0, self.sample[4] & 2 != 0]
    }

    const fn keypad_rows(self) -> [u8; 4] {
        let [row1, row2, row3, row4, _] = self.sample;
        [row1, row2, row3, row4]
    }

    /// Pins 1 to 4 in bits 0 to 3, low while driven or pressed.
    const fn pointer_pins(self) -> u8 {
        let (x, y) = (self.gray & 3, (self.gray >> 2) & 3);
        match self.device {
            Controller::Trackball => {
                // Pin 1 and pin 3 carry the direction, pins 2 and 4 the phase.
                ((self.gray >> 4) & 1)
                    | ((x & 1) << 1)
                    | ((((self.gray >> 5) & 1) ^ 1) << 2)
                    | ((y & 1) << 3)
            }
            Controller::AtariMouse => ATARI_MOUSE[x as usize] | (ATARI_MOUSE[y as usize] << 2),
            _ => {
                let (x, y) = (AMIGA_MOUSE[x as usize], AMIGA_MOUSE[y as usize]);
                ((x & 1) << 1) | ((x >> 1) << 3) | (y & 1) | ((y >> 1) << 2)
            }
        }
    }

    pub const fn pins(self, mate: Mate) -> u8 {
        match self.device {
            Controller::Joystick
            | Controller::BoosterGrip
            | Controller::SegaPad
            | Controller::Joy2BPlus => !self.directions() & 15,
            Controller::Paddles => {
                let [a, b] = self.paddle_buttons();
                15 ^ ((a as u8) << 3) ^ ((b as u8) << 2)
            }
            Controller::Driving => 0x0c | [3, 1, 0, 2][self.gray as usize],
            Controller::Trackball | Controller::AtariMouse | Controller::AmigaMouse => {
                self.pointer_pins()
            }
            Controller::MindLink => {
                3 | (((self.gray & MINDLINK_PIN3_LOW == 0) as u8) << 2)
                    | (((self.gray & MINDLINK_PIN4_LOW == 0) as u8) << 3)
            }
            Controller::CompuMate => mate.pins,
            _ => 15,
        }
    }

    pub fn trigger_high(self, outputs: u8, mate: Mate) -> bool {
        match self.device {
            Controller::Joystick
            | Controller::BoosterGrip
            | Controller::SegaPad
            | Controller::Joy2BPlus => self.sample[1] == 0,
            Controller::Driving => self.sample[2] == 0,
            Controller::Trackball | Controller::AtariMouse | Controller::AmigaMouse => {
                self.sample[4] == 0
            }
            Controller::Keypad => self.column(outputs, 4) != Connection::GROUND,
            Controller::CompuMate => mate.trigger,
            _ => true,
        }
    }

    fn column(self, outputs: u8, mask: u8) -> Connection {
        let mut connection = Connection::pot(4_700);
        for (row, keys) in self.keypad_rows().iter().enumerate() {
            if keys & mask != 0 {
                if outputs & (1 << row) == 0 {
                    return Connection::GROUND;
                }
                connection = Connection::SUPPLY;
            }
        }
        connection
    }

    fn connections(self, outputs: u8, dumped: bool, mate: Mate) -> [Connection; 2] {
        if dumped {
            return [Connection::DUMP; 2];
        }
        let [pin5, pin9] = self.extra_buttons();
        match self.device {
            Controller::Paddles => self.paddle_resistance().map(|r| {
                let ohms = u64::from(r) * u64::from(POT_MAX) / u64::from(u16::MAX);
                Connection::pot(u32::try_from(ohms).expect("one megohm pot"))
            }),
            Controller::Keypad => [self.column(outputs, 1), self.column(outputs, 2)],
            Controller::BoosterGrip => [pin5, pin9].map(|button| {
                if button {
                    Connection::SUPPLY
                } else {
                    Connection::FLOATING
                }
            }),
            Controller::SegaPad => [Connection::SUPPLY, Connection::active_low(pin9)],
            Controller::Joy2BPlus => [Connection::active_low(pin5), Connection::active_low(pin9)],
            Controller::CompuMate => mate.analog,
            _ => [Connection::FLOATING; 2],
        }
    }

    pub fn publish(
        &mut self,
        outputs: u8,
        dumped: bool,
        at: u64,
        standard: VideoStandard,
        mate: Mate,
    ) {
        let rate = if standard == VideoStandard::Ntsc {
            NOMINAL_NTSC
        } else {
            NOMINAL_50HZ
        };
        let connections = self.connections(outputs, dumped, mate);
        for (cap, connection) in self.capacitors.iter_mut().zip(connections) {
            cap.connect(at, rate, connection);
        }
    }

    pub fn analog(self, index: usize, at: u64, standard: VideoStandard) -> bool {
        let (rate, trip) = if standard == VideoStandard::Ntsc {
            (NOMINAL_NTSC, NTSC_TRIP)
        } else {
            (NOMINAL_50HZ, PAL_TRIP)
        };
        let cap = self.capacitors[index];
        cap.connection != Connection::DUMP && cap.voltage(at, rate) > trip
    }

    /// Whether the stored sample and encoder byte are reachable by the host
    /// and guest, given the device plugged in.
    fn state_valid(self, mate: Mate) -> bool {
        let controller = self.device;
        let kind = match controller {
            Controller::Joystick
            | Controller::BoosterGrip
            | Controller::SegaPad
            | Controller::Joy2BPlus => Some(InputKind::Joypad),
            Controller::Paddles => Some(InputKind::Paddles),
            Controller::Driving => Some(InputKind::Driving),
            Controller::Keypad => Some(InputKind::Keypad),
            _ => None,
        };
        let sample = self.sample;
        let (sample_valid, gray_valid) = match controller {
            Controller::CompuMate if mate.side == 0 => (true, self.gray < 10),
            Controller::CompuMate => (sample[0] <= 3 && sample[1..] == [0; 4], self.gray == 0),
            Controller::Driving => (
                A2600InputChange::new(InputKind::Driving, 0, sample).valid([controller; 2], false),
                self.gray < 4,
            ),
            Controller::Trackball => (
                sample[..4] == [0; 4]
                    && A2600InputChange::new(InputKind::Pointer, 0, sample)
                        .valid([controller; 2], false),
                self.gray < 64,
            ),
            Controller::AtariMouse | Controller::AmigaMouse => (
                sample[..4] == [0; 4]
                    && A2600InputChange::new(InputKind::Pointer, 0, sample)
                        .valid([controller; 2], false),
                self.gray < 16,
            ),
            Controller::MindLink => {
                let position = self.gray & MINDLINK_POSITION;
                (
                    A2600InputChange::new(InputKind::MindLink, 0, sample)
                        .valid([controller; 2], false),
                    self.gray & 0x80 == 0 && position <= 16 && (position != 0 || self.gray == 0),
                )
            }
            _ => (
                kind.map_or(sample == [0; 5], |kind| {
                    A2600InputChange::new(kind, 0, sample).valid([controller; 2], false)
                }),
                self.gray == 0,
            ),
        };
        sample_valid && gray_valid
    }

    pub fn valid(self, outputs: u8, dumped: bool, at: u64, mate: Mate) -> bool {
        self.state_valid(mate)
            && self
                .capacitors
                .iter()
                .zip(self.connections(outputs, dumped, mate))
                .all(|(cap, connection)| {
                    cap.at <= at && cap.voltage <= ONE && cap.connection == connection
                })
    }
}
