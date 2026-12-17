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
//! - **Driven lines** (SaveKey/AtariVox I²C, keypad rows, CompuMate
//!   columns): the RIOT drives SWCHA pins as outputs and the peripheral
//!   answers on the same pins or on INPT lines (§5, §9, §11).
//!
//! This module is a research specification for M-A26 (epic #317, plan
//! decisions D2, D4 and D9 \[10\]). It contains no implementation. Where the
//! reference emulator Stella \[1\] and the comparators Gopher2600 \[2\] and
//! MAME \[3\] disagree, Stella is the contract and the divergence is named.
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
//! ## SWCHA (RIOT port A, $0281/$0283 mirrors per the RIOT cut)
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
//! Unpressed digital inputs read 1 (the RIOT pull-up wins over a
//! disconnected pin); a closed switch to ground reads 0. As outputs, the
//! same bits drive the pins, which is how keypad rows, CompuMate columns
//! and I²C are produced (§5, §9, §11) \[1\]\[2\]\[3\] (consensus).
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
//! Only D7 of each INPT read is driven by the TIA (plan decision D10);
//! D6–D0 follow the open-bus rule of the TIA cut. \[1\]\[10\]
//!
//! ## SWCHB (RIOT port B, console switches)
//!
//! ```text
//! Bit   Meaning                Active    Reading
//! D0    Game Reset             low       0 while pressed, else 1
//! D1    Game Select            low       0 while pressed, else 1
//! D2    (no console switch)    —         1 as an input (see §12.3)
//! D3    TV type                high=col. 1 = Color, 0 = B&W; SECAM: always 0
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
//! 1. **Pins 1–4 are bidirectional through the RIOT.** In input mode the
//!    RIOT pulls the pin lightly up, so a peripheral must pull it firmly to
//!    ground to read 0. In output mode the RIOT drives the level the guest
//!    wrote. A peripheral that answers on a pin (SaveKey SDA, §11) is read
//!    while the guest configures that pin as an input for the ACK/read
//!    phases. \[1\]\[2\] (consensus)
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
//!    Peripherals that use both jacks at once exist (CompuMate, §9), so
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
//!     voltage when disconnected. \[1\] (single-source (Stella) for the
//!     circuit values; the dump-then-time protocol itself is consensus
//!     \[1\]\[2\])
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
//! 13. **Stella's circuit constants** (single-source (Stella),
//!     `AnalogReadout.hxx:156-167`): series resistor R0 = 1.8 kΩ, timing
//!     capacitor C = 68 nF, dump resistor 50 Ω, supply 5 V, maximum pot
//!     resistance 1 MΩ. The comparator trip voltage is defined as the
//!     voltage the capacitor reaches after **379 scanlines at maximum
//!     resistance**, which makes the trip point standard-dependent in
//!     volts but standard-independent in colour clocks (below).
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
//!     (pin low) at any moment while enabled is captured and INPT keeps
//!     reading 0 until a VBLANK write with D6 = 0 clears the latch, after
//!     which INPT follows the pin again. This exists so games can poll
//!     fire buttons once per frame without missing short presses during
//!     paddle charge timing. \[1\]\[2\] (consensus as implemented in
//!     Stella `LatchedInput.cxx:28-37`; the TIA cut owns the latch circuit
//!     itself, this note only fixes the pin-6 consequence)
//! 21. **Latch initialisation quirk:** in Stella's model the held value
//!     starts at 0 and only becomes 0x80 when a D6 = 0 write occurs, so
//!     enabling the latch before any clearing write reads "pressed".
//!     Games normally write VBLANK with both bits controlled each frame in
//!     the order dump-on/latch-off first. The implementer must reproduce
//!     the Stella power-on/reset state or accept a first-frame difference;
//!     see the TIA cut. \[1\] (single-source (Stella), U-1451)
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
//! 23. **Gray sequence on (pin2, pin1)**, one step per detent, in
//!     clockwise order: `11 → 10 → 00 → 01 → 11 …` (Stella's table
//!     {0x03, 0x01, 0x00, 0x02} on pins 1/2, `Driving.cxx:80-85` \[1\]).
//!     Counter-clockwise rotation walks the same cycle backwards. Each
//!     step changes exactly one pin, which is what lets games decode
//!     direction by sampling SWCHA twice per frame (or oftener). MAME's
//!     lookup walks the same cycle in the opposite labelling direction
//!     (`wheel.cpp:74` \[3\]); the cycle, not the direction name, is the
//!     contract. \[1\]\[3\] (consensus on the cycle)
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
//! wired with rows on the SWCHA pins and columns on pin 9 (INPT1/3), pin 5
//! (INPT0/2) and pin 6 (INPT4/5), in column order: pin 5 = column 1,
//! pin 9 = column 2, pin 6 = column 3. Rows are the four SWCHA pins driven
//! by the guest in turn. \[1\]\[2\]\[3\] (consensus)
//!
//! ```text
//!        Column 1      Column 2      Column 3
//! Row    (pin 5)       (pin 9)       (pin 6)
//! 1 *    1             2             3        \| rows driven low in turn
//! 2 *    4             5             6        |
//! 3 *    7             8             9        v
//! 4 *    *             0             #
//! ```
//!
//! \* Row order on the four SWCHA pins is: the guest drives **one row pin
//! low at a time** and reads the three columns; the row order itself is a
//! guest convention (every known driver scans all four and reports the
//! key, so the core needs no fixed row numbering). \[1\]\[2\]\[3\]
//!
//! 26. **Row drive:** the guest sets the row pins as SWCHA outputs. The
//!     inactive rows are held high (or left high-impedance via SWACNT);
//!     the scanned row is pulled low. A pressed key connects its column to
//!     its row. \[1\]\[2\]\[3\] (consensus)
//! 27. **Column reading is through the RC/latch circuits, literally:**
//!     - a column whose pressed key ties it to a row held **low** reads 0
//!       (capacitor discharged through the key);
//!     - a column tied to a row held **high** reads 1 after the capacitor
//!       charges through the internal resistance (§5.2);
//!     - the pin-6 column reads directly (with the §3.4 latch applied if
//!       the guest enabled it — keypad drivers normally keep D6 = 0 while
//!       scanning). \[1\]\[2\]\[3\] (consensus on the wiring; the RC
//!       consequence is single-source (Stella))
//! 28. **Settle time:** the Stella Programmer's Guide requires a delay of
//!     about 400 µs between driving a row and reading the columns
//!     (quoted in Gopher2600 `keypad.go:225` \[2\], which does not emulate
//!     the delay). In the RC model the delay is not a special rule: it is
//!     the time for the column capacitor to cross the trip point through
//!     the key + internal resistance. The core must therefore *not* latch
//!     column values at row-write time; the guest-visible settle falls out
//!     of §3's circuit. U-1452 records the silicon question. \[1\]\[2\]
//!     (single-source (Stella) for the mechanism)
//!
//! ### 5.2 Idle-column resistance (Stella detail)
//!
//! 29. With no key pressed in a column, Stella presents the pin-5/pin-9
//!     columns as VCC through an internal 4.7 kΩ resistance
//!     (`Keyboard.hxx:83`, `Keyboard.cxx:77-88` \[1\]), so an idle column
//!     charges to 1 in ≈ (4700+1800) Ω terms — roughly 560 colour clocks
//!     (≈2.5 lines) — and a column tied to a low row discharges through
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
//! ## 7. Sega Mega Drive / Genesis pad (and the Joy2B+ pattern)
//!
//! 32. **What works on a stock 2600:** directions on pins 1–4, **B button
//!     as pin-6 fire**, and **C button on pin 9** (INPT1 left / INPT3
//!     right), active low against a held-high idle: unpressed C presents
//!     VCC (INPT reads 1 after charging), pressed C presents ground (INPT
//!     reads 0). Pin 5 (INPT0/2) is held at VCC by the pad, which games
//!     use as a works-like-a-Mega-Drive-pad presence flag after a dump.
//!     \[1\]\[2\]\[8\]\[9\] (consensus Stella + Gopher2600; pinout detail
//!     single-source \[8\], confidence medium)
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
//! 36. **Joy2B+ (two-extra-button joystick)** follows the Booster pin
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
//! 37. **Atari CX22/CX80 Trak-Ball:** each axis presents a direction line
//!     and a phase line. Horizontally: pin 1 = last X direction (left =
//!     high), pin 2 = X phase (toggles every count); vertically: pin 3 =
//!     last Y direction (down = high), pin 4 = Y phase. Decoding counts
//!     phase edges gated by direction. MAME's CX22 model
//!     (`trakball.cpp:136-148` \[3\]) and Stella's table
//!     (`TrakBall.hxx:46-55` \[1\]) agree on this structure.
//!     \[1\]\[3\] (consensus)
//! 38. **Atari mouse (homebrew):** true Gray-code quadrature per axis —
//!     horizontal pins 1/2 cycle `00 → 01 → 11 → 10` and vertical pins
//!     3/4 cycle `00 → 01 → 11 → 10` (in pin order), independent of
//!     direction; reversing direction reverses the walk.
//!     (`AtariMouse.hxx:46-55` \[1\]) \[1\] (single-source (Stella),
//!     U-1454)
//! 39. **Amiga mouse (homebrew):** also Gray-style, but the two axes are
//!     interleaved onto different pin pairs in Stella's table: horizontal
//!     uses pins 1/4 (`00 → 10 → 11 → 01` on (pin4,pin1) reading) and
//!     vertical uses pins 2/3. (`AmigaMouse.hxx:46-55` \[1\]) This difference from item 38 is exactly why the device type must be chosen
//!     per port: a game written for one encoding misreads the other.
//!     \[1\] (single-source (Stella), U-1454)
//! 40. **Fire** is pin 6 in all three, with the §3.4 latch. Mouse buttons
//!     beyond the single fire (e.g. an Amiga mouse's right button wired
//!     to pin 1 on real Amiga hardware) are not part of the 2600 contract
//!     modelled by any reference read here. \[1\]\[2\] (single-source
//!     (Stella) for the single-button model)
//! 41. **Motion spreading is a host problem:** a real encoder changes
//!     lines as the ball/hand moves, at times unrelated to frames. The
//!     core contract is only that each SWCHA read returns the encoder
//!     state at that cycle (§1 item 6, §4 item 25). Stella spaces
//!     host mouse motion evenly across the cycles of a frame; the core
//!     must accept timestamped quadrature transitions from the host
//!     instead. \[1\]\[10\] (single-source (Stella) for the spreading,
//!     plan D9 for the timestamped contract)
//!
//! ## 9. CompuMate keyboard (SpectraVideo)
//!
//! The CompuMate is not a one-jack device: its keyboard occupies **both
//! jacks at once** and its column selection is driven by the cartridge
//! (the CM scheme, owned by the cartridge cut), not by the RIOT alone.
//! What the I/O layer must provide is this pin contract:
//! \[1\] (single-source (Stella))
//!
//! 42. **Ten columns selected by the cartridge** (a 4017 decade counter
//!     clocked by SWCHA D6 rising edges from the cart side, reset by
//!     SWCHA D5 low; `CartCM.hxx:46-77` \[1\]). The I/O core registers the
//!     column clock/reset handshake with the carriage driver; pin-level
//!     timing is the cart cut's business.
//! 43. **Four key lines per column, all active low:** left pin 6
//!     (INPT4), right pin 3 (SWCHA D2), right pin 6 (INPT5) and right
//!     pin 4 (SWCHA D3). A pressed key in the selected column pulls its
//!     line low; the other twelve lines of the column group stay high.
//!     \[1\] (single-source (Stella), `CompuMate.cxx:100-143`)
//! 44. **Two modifier lines on RC pins:** Func/Shift raise left pin 5
//!     (INPT0) and right pin 9 (INPT3) respectively (VCC when active,
//!     ground otherwise), i.e. read like keypad columns, not like paddle
//!     pots. \[1\] (single-source (Stella))
//! 45. The remaining analog pins (left pin 9, right pin 5) are held at
//!     fixed states by the device so that dump-and-poll probing reads a
//!     consistent "CompuMate present" signature; their exact idle states
//!     follow Stella's defaults in `CompuMate.hxx` CMControl constructor
//!     and `CompuMate.cxx:63-75`. \[1\] (single-source (Stella))
//! 46. **Both-ports consequence for the host model:** selecting a
//!     CompuMate on one jack must consume the other jack too. The
//!     host event model needs a two-port device kind (plan D9 level B
//!     \[10\]).
//!
//! ## 10. MindLink (unreleased head controller)
//!
//! MindLink (1984, unreleased) sends a 16-bit sensor word to the guest one
//! bit per SWCHA write. \[1\] (single-source (Stella), via z26)
//!
//! 47. **Transfer:** the guest writes SWCHA (any write to the port). If
//!     digital pin 1 currently reads high, the device presents the next bit
//!     on pin 4 (high = 1), pulls pins 3 and 4 low first, and advances;
//!     pin 1 is the "ready/next" handshake line held high by the device.
//!     Bits go **least-significant first**, sixteen per word, then repeat
//!     from bit 0 on subsequent writes. (`MindLink.cxx:35-67` \[1\])
//! 48. **Word format (Stella/z26 convention):** bits 14–0 are a position
//!     value clamped to `0x0B00..0x6500` in the reference host mapping;
//!     bit 15 (`0x8000`) is a trigger the reference adds from a host
//!     button, which real hardware produced from a muscle-tension
//!     sensor threshold. Power-on word in the reference is `0x2A00`.
//!     (`MindLink.hxx:112-114` \[1\]) The clamp and trigger thresholds are
//!     host-mapping choices, not measured silicon values (U-1456).
//!     \[1\] (single-source (Stella))
//! 49. Pins 5, 9, 6 carry no MindLink signal: the RC nodes are
//!     disconnected and pin 6 reads high. \[1\] (single-source (Stella))
//!
//! ## 11. SaveKey and AtariVox (right jack, 24LC256 EEPROM)
//!
//! 50. **One device, two products.** The SaveKey is a bare 32 KiB
//!     24LC256 I²C EEPROM in a DE-9 shell; the AtariVox is the same EEPROM
//!     plus a SpeakJet speech chip. Both plug into the **right jack**
//!     (plan D9; homebrew drivers assume right-port wiring). Electrically
//!     Stella also allows the left jack — same pins, other SWCHA nibble —
//!     but games are written for the right, so the core contract is
//!     right-jack-only. \[1\]\[2\]\[5\]\[10\] (consensus for the right jack;
//!     single-source (Stella) for left-jack tolerance)
//! 51. **Pin assignment (right jack):** pin 3 (SWCHA D2) = **SDA**, pin 4
//!     (SWCHA D3) = **SCL**. Pins 1 and 2 are unused by the SaveKey; on
//!     the AtariVox pin 1 = SpeakJet DATA and pin 2 = SpeakJet READY
//!     (§11.3). Pins 5, 6, 9 are unused (pin 6 reads high). \[1\]\[2\]
//!     (consensus)
//!
//! ### 11.1 I²C protocol over SWCHA
//!
//! 52. **Bit-banged, level-based I²C.** START = SDA falls while SCL is
//!     high; STOP = SDA rises while SCL is high; data is stable while SCL
//!     is high and changes while SCL is low. The guest produces both lines
//!     with SWCHA writes (both pins are outputs), and reads SDA back with
//!     SWCHA reads after switching pin 3 to an input for ACK/data phases.
//!     A single SWCHA write changes SDA and SCL **simultaneously**; the
//!     core must process a simultaneous double change as one update
//!     (Stella queues the two pin writes and applies clock-then-data when
//!     they land in the same cycle, `MicroChip24LC.hxx:446-465` \[1\]).
//!     Processing them as two sequential writes in the wrong order turns
//!     a legal STOP/START into a spurious bit. \[1\] (single-source
//!     (Stella), U-1453)
//! 53. **Device address byte** is `1010_000w` (`0xA0` write, `0xA1` read):
//!     A2/A1/A0 are strapped 000, followed by the R/W bit. Any other first
//!     byte aborts the transaction (no ACK). ACK = slave pulls SDA low for
//!     the ninth clock; the guest samples it while SCL is high.
//!     \[1\]\[2\]\[6\] (consensus)
//! 54. **Write transaction:** START, `0xA0`, ACK, address-high, ACK,
//!     address-low, ACK, then a data byte + ACK per byte, then STOP.
//!     **Page size is 64 bytes** (24LC256 geometry; 32 KiB / 64 = 512
//!     pages, `MT24LC256.hxx:29` \[1\]\[2\] \[6\]). A write that crosses
//!     the end of its 64-byte page **wraps to the start of that page**
//!     and overwrites earlier bytes in the same transaction — it does not
//!     continue into the next page (24LC256 datasheet behaviour quoted in
//!     Gopher2600 `eeprom.go:113-122` \[2\]\[6\]). Stella truncates at the
//!     page end instead of wrapping (`MicroChip24LC.hxx:552-558` \[1\]);
//!     this is a recorded divergence — the datasheet (hardware) behaviour
//!     is the contract, and conforming drivers never cross a page in one
//!     transaction, so the difference is observable only to broken guests.
//!     \[1\]\[2\]\[6\] (official datasheet vs single-source (Stella);
//!     datasheet wins as hardware truth)
//! 55. **Write cycle (busy) time:** after a committing STOP the chip is
//!     busy for its internal write cycle, **5 ms** (Stella
//!     `TIMER_CYCLES` = 5 ms × CPU clock, `MicroChip24LC.hxx:732-740`
//!     \[1\]; 24LC256 datasheet tWR \[6\]). During the busy window the chip
//!     does not ACK a new device-address byte (ACK-skipping is how real
//!     drivers poll for readiness). 5 ms ≈ 5,966 CPU cycles NTSC
//!     (1.193182 MHz × 0.005) / 5,911 PAL / 5,938 SECAM — the core should
//!     compute it from the active CPU clock, not hardcode the NTSC count.
//!     \[1\]\[6\] (consensus)
//! 56. **Read transaction:** START, `0xA1`, ACK, then data bytes out,
//!     MSB first, the guest ACKing (SDA low) after each byte except the
//!     last (SDA high) before STOP. The internal address counter
//!     auto-increments per byte and rolls over from `0x7FFF` to `0x0000`
//!     on reads. \[1\]\[2\]\[6\] (consensus)
//! 57. **Timing the guest must respect** (and the core may assume): SDA
//!     stable while SCL high; SCL high/low setup of the order of a few
//!     CPU cycles (real drivers insert ≈10–30 cycle delays per phase);
//!     the simultaneous-update rule of item 52. The core must not impose
//!     a minimum SCL period of its own: Stella's model is purely
//!     edge-driven (bits sampled on the SCL falling edge) with no clock-
//!     frequency check, and the 24LC256's 400 kHz maximum is never
//!     approached by a 6507 bit-bang loop. Gopher2600 samples on the SCL
//!     rising edge instead (`savekey.go:254-378` \[2\]) — equivalent for
//!     compliant guests, different for guests that change SDA exactly on
//!     the SCL edge in the same SWCHA write. **Contract: Stella**
//!     (falling-edge sampling + simultaneous-update pairing), recorded as
//!     `single-source (Stella)` / U-1453. \[1\]\[2\]\[6\]
//! 58. **Random read** (the usual driver pattern) is: write `0xA0`, ACK,
//!     address hi/lo, ACKs, repeated START, `0xA1`, ACK, read. A repeated
//!     START (SDA falling while SCL high without an intervening STOP) is
//!     legal and must not commit a page write. \[1\]\[2\]\[6\] (consensus)
//! 59. **Busy/abort edges:** a STOP after a partial byte discards the
//!     transaction; only a STOP after a complete address-plus-data
//!     sequence commits and arms the 5 ms timer. A START during the busy
//!     window is ignored (no ACK). \[1\] (single-source (Stella))
//!
//! ### 11.2 Persistence contract
//!
//! 60. **Image:** exactly **32 KiB (32,768 bytes)**, initialised to `0xFF`
//!     when no image exists. Erased state is `0xFF`, not `0x00`.
//!     \[1\]\[2\] (consensus)
//! 61. **One shared image per profile** for SaveKey and AtariVox
//!     (Stella merges legacy separate files into one; Gopher2600 uses one
//!     `savekey` file). The core/session layer owns the file; this
//!     specification only fixes size, initial value and commit semantics:
//!     bytes become durable on the committing STOP (item 59), not on a
//!     later flush. Plan D9/Phase-6 rules (no commit from speculative
//!     frames, per-profile storage) are session policy, referenced here
//!     but owned there. \[1\]\[2\]\[10\] (consensus for size/init;
//!     single-source (Stella) for the shared-file merge)
//! 62. **Savestate identity:** the EEPROM *contents* are external media
//!     (item 61), but the in-flight I²C transaction state (partial byte,
//!     page buffer, busy-timer start cycle, line levels) is machine state
//!     and must be saved/restored, or a state loaded mid-byte continues
//!     with a corrupted transaction. \[1\] (single-source (Stella))
//!
//! ### 11.3 AtariVox SpeakJet line (speech ignored)
//!
//! 63. **Serial line on pin 1, READY on pin 2.** The guest bit-bangs an
//!     asynchronous serial stream on pin 1 (idle high) at **19,200 baud**
//!     to the SpeakJet; pin 2 reads high when the chip can accept data.
//!     As measured by Stella: a falling edge on the idle-high line starts
//!     a byte (no start-bit validation), bits are sampled every
//!     **62 CPU cycles** starting 25 cycles after the edge, LSB first,
//!     eight data bits, no stop-bit check (`AtariVox.hxx:151-153` \[1\];
//!     Gopher2600 uses the same 62-cycle baud count, `atarivox.go:265`
//!     \[2\]). \[1\]\[2\] (consensus)
//! 64. **This core ignores speech** (plan D9, out of scope \[10\]): the
//!     contract is only that (a) pin 2 READY must behave plausibly
//!     (high when idle) so guest drivers that poll it do not hang, and
//!     (b) pin-1 traffic must not disturb the EEPROM lines — the
//!     driver's I²C writes pulse pin 1 low as a side effect, and a real
//!     SpeakJet would hear those as garbage bytes. Emitting or dropping
//!     those bytes is presentation policy, not machine state. A
//!     receiver-state savestate is only needed if speech is ever added.
//!     \[1\]\[10\] (single-source (Stella) for the side-effect detail)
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
//!     the read's window position, `Switches.cxx:100-118` \[1\]).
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
//!     SWCHB D3 is **grounded and always reads 0 (B&W)** \[7\]
//!     (confidence medium; `problemkaputt` hardware notes, corroborated by
//!     the plan D9 decision \[10\]). SECAM software is written against
//!     this: it reads the B&W luma tables and the SECAM encoder colours
//!     them (§13). The core must therefore force D3 = 0 on SECAM
//!     regardless of the host's colour/B&W setting, while still allowing
//!     the presentation layer to show colour. Forcing D3 = 1 on SECAM is
//!     a machine-visible error (games that misuse D3 as pause, e.g.
//!     James Bond 007, behave differently). \[7\]\[10\] (consensus for
//!     "fixed", medium confidence for the grounded value; contract: 0)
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
//! ### 13.1 Crystal and derived clocks (exact values)
//!
//! One crystal per console family drives everything: the colour clock is
//! the crystal frequency, the CPU clock is crystal ÷ 3, and one scanline
//! is 228 colour clocks = 76 CPU cycles. \[1\]\[2\]\[3\] (consensus)
//!
//! | Standard | Crystal (colour clk) | CPU clk (÷3) | Nominal lines | Hz/frame at nominal lines |
//! |---|---|---|---|---|
//! | NTSC | 3,579,545 Hz | 1,193,181.67 Hz → 1,193,182 Hz (rounded) | 262 | 59.92 Hz (≈60) |
//! | PAL | 3,546,894 Hz | 1,182,298 Hz | 312 | 49.86 Hz (≈50) |
//! | SECAM | 3,562,500 Hz | 1,187,500 Hz | 312 | 50.08 Hz (≈50) |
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
//! 76. **NTSC and PAL fit the shared Md time domain exactly (plan D2):**
//!     the NTSC colour clock is exactly 1/15 of the MD NTSC master clock
//!     (53,693,175 / 15 = 3,579,545), so one colour clock is 45 Md ticks
//!     and one CPU cycle is 135 ticks. PAL is 53,203,424 / 15 =
//!     3,546,894.93… — the PAL crystal (3,546,894) is that value rounded
//!     down by <1 Hz (≈3×10⁻⁷ relative), so 45 ticks/cc holds to under
//!     one tick of drift per nominal frame (≈1 ms/hour against the true
//!     crystal) — exact for scheduling purposes \[10\].
//!     \[10\] (plan decision D2; arithmetic verified for this
//!     specification)
//! 77. **SECAM does not fit:** 3,562,500 Hz is not an integer submultiple
//!     of either MD master (53,693,175 / 3,562,500 = 15.0717… → 45.215
//!     ticks/cc; 53,203,424 / 3,562,500 = 14.9343… → 44.803 ticks/cc).
//!     SECAM therefore needs a rational/accumulated tick ratio in the
//!     scheduler, or a domain decision of its own. This is U-1450; the
//!     contract meanwhile is: **never run SECAM at the PAL CPU rate**
//!     (1.187500 MHz ≠ 1.182298 MHz — a 0.44 % speed error would rescale
//!     every timed effect). \[1\]\[2\]\[10\] (consensus on the frequencies;
//!     scheduler choice open)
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
//! 78. **A frame exists only around a validated VSYNC pulse.** Stella's
//!     frame manager treats a VSYNC rising edge as pending and only
//!     promotes it once it has stayed high for **≥2 scanlines**; a pulse
//!     shorter than that is discarded. A pulse held beyond 50 lines
//!     abandons the current wait (`FrameManager.cxx:60,73-82` \[1\]).
//!     This is the concrete form of plan D4's minimum-pulse rule
//!     \[10\]. \[1\] (single-source (Stella))
//! 79. **MAME instead reconfigures the screen when the counted frame
//!     height is within ±3 lines of 262/312/328/342**
//!     (`a2600.cpp:122,460-470` \[3\]) — a tolerance-window convention, with
//!     no minimum-pulse rule. \[3\] (single-source (MAME))
//! 80. **Gopher2600** decides frames ("from VSYNC") from its own sync
//!     tracker and treats non-VSYNC frames as unreliable for resizing
//!     (§14.3). \[2\] (single-source (Gopher2600))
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
//! 83. **Gopher2600 flips NTSC↔PAL by counted lines at a 302-line
//!     threshold** (`PALTrigger = 302`, `specifications.go:253` \[2\])
//!     and otherwise keeps the requested spec; its resizer then adapts
//!     the window continuously (§14.3). \[2\] (single-source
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
//! Line numbers use each reference's own origin, which differ by the
//! VSYNC pulse (≈3 lines nominal): Stella counts lines from the falling
//! edge of the validated VSYNC pulse, Gopher2600 counts from the frame
//! top (VSYNC start), and MAME counts screen lines from its generated
//! frame top. "First visible line" is where that reference's output
//! window starts; heights are in scanlines.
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
//!     the guest's actual non-blank extent, committing changes only
//!     after several consistent frames and never on non-VSYNC frames.
//!     (`specifications.go:282-400`, `resizer.go:132-` \[2\])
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
//!     algorithm open, U-1457)
//!
//! # Known unknowns
//!
//! - [U-1450] — SECAM colour clock (3,562,500 Hz) is not an integer
//!   submultiple of the Md master clock; how the scheduler represents
//!   44.803/45.215 ticks per colour clock (or whether SECAM gets its own
//!   domain) is undecided (plan D2).
//! - [U-1451] — Paddle RC constants (1.8 kΩ, 68 nF, 50 Ω dump, 379-line
//!   trip point) and the INPT4/5 latch power-on state rest on Stella
//!   alone; no hardware measurement in the references confirms them.
//! - [U-1452] — Keypad column settle time (the guide's ≈400 µs) and the
//!   4.7 kΩ idle-column resistance: is the RC explanation the whole
//!   story on silicon, and does any guest read columns inside the settle
//!   window?
//! - [U-1453] — SaveKey/AtariVox I²C on simultaneous SDA+SCL SWCHA
//!   writes: Stella samples on the SCL falling edge with same-cycle
//!   pairing, Gopher2600 on the rising edge; which edges do real
//!   bit-bang drivers (and the 24LC256) actually require?
//! - [U-1454] — Atari/Amiga mouse quadrature tables on real modded/ported
//!   hardware vs the Stella tables adopted here; which encoding do
//!   homebrew games that claim mouse support actually decode?
//! - [U-1455] — Mega Drive pad variants (six-button, third-party mux
//!   chips) on a 2600: which stop working, and does C remain readable
//!   when the guest dumps the paddle ports every frame?
//! - [U-1456] — MindLink sensor word range, trigger bit and handshake
//!   details rest on the Stella/z26 convention, not on surviving-hardware
//!   measurements.
//! - [U-1457] — Visible-window auto-detection algorithm (lock/hysteresis
//!   frame counts, black-extent fallback) for plan D4: the references
//!   diverge (fixed vs adaptive), so the session cut must pick and
//!   justify one.
//! - [U-1458] — Whether the four-switch/Jr. board consolidation changed
//!   anything electrically observable at the jacks (drive strength,
//!   switch settling); adopted contract is "no observable difference".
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
//!    `Booster.cxx:49-56`, `Genesis.cxx:40-45` and `Genesis.hxx:25-28`,
//!    `Joy2BPlus.cxx:49-56`, `TrakBall.hxx:46-55`, `AtariMouse.hxx:46-55`,
//!    `AmigaMouse.hxx:46-55`, `PointingDevice.cxx:53-105`,
//!    `MindLink.hxx:112-114` and `MindLink.cxx:35-67`,
//!    `CompuMate.cxx:63-143` and `CartCM.hxx:46-77`
//!    (controllers); `SaveKey.cxx:43-68`, `AtariVox.cxx:69-115`,
//!    `AtariVox.hxx:151-153`, `MT24LC256.hxx:24-29`,
//!    `MicroChip24LC.hxx:446-465,552-558,623-640,732-740` (EEPROM/SpeakJet);
//!    `Switches.hxx:100-120` and `Switches.cxx:28-118` (SWCHB);
//!    `tia/frame-manager/FrameManager.hxx:38-51`,
//!    `FrameManager.cxx:60-96,287-320`,
//!    `FrameLayoutDetector.hxx:20-100` (VSYNC/visible window).
//! 2. JetSetIlly and contributors, [Gopher2600](https://github.com/JetSetIlly/Gopher2600)
//!    at commit `ad4c8d52` (pinned 2026-12-17). Paths relative to
//!    `hardware/`. Key evidence: `clocks/clocks.go:31-42` (CPU/TIA clocks,
//!    Woodgrain Wizard source); `peripherals/controllers/paddle.go:37-38,
//!    267-303`, `stick.go`, `gamepad.go:29-37,76-96`, `keypad.go:225-250`;
//!    `peripherals/savekey/savekey.go:181,254-378`,
//!    `peripherals/savekey/eeprom.go:31-34,113-122` (and its doc.go AtariVox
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
//! 5. Alex Herbert, AtariVox Programmer's Guide (16 Nov 2004), as linked
//!    from Gopher2600 `savekey/doc.go`:
//!    [AtariVox for the 7800 wiki](https://7800.8bitdev.org/index.php/AtariVox_for_the_7800).
//!    Protocol summary as implemented in \[1\]\[2\]; confidence medium.
//! 6. Microchip, [24LC256 datasheet](https://ww1.microchip.com/downloads/aemDocuments/documents/MPD/ProductDocuments/DataSheets/25LCXXXX-8K-256K-SPI-Serial-EEPROM-High-Temp-Family-Data-Sheet-DS20002131.pdf)
//!    (via Gopher2600 `savekey/doc.go`): page-wrap on page-boundary write,
//!    read-address roll-over, write-cycle time. Confidence: official for
//!    the values quoted.
//! 7. Martin Korth, [Atari 2600 specifications](https://problemkaputt.de/2k6specs.htm):
//!    SECAM consoles omit the colour switch (SWCHB bit 3 grounded); Game
//!    Reset/Select and the colour switch are software-visible only, Power
//!    and channel select are hardware. Confidence: medium.
//! 8. ConsoleMods Wiki, [Atari 2600 model differences](https://consolemods.org/wiki/Atari_2600:Atari_2600_Model_Differences):
//!    heavy/light sixer, four-switch and Jr. construction and switch
//!    placement. Confidence: medium (secondary survey).
//! 9. VOGONS forum, [Using Genesis/Mega Drive controllers on an Atari?](https://www.vogons.org/viewtopic.php?t=98403)
//!    and AllPinouts, [Sega Genesis joystick controller pinout](https://allpinouts.org/pinouts/connectors/videogame/sega-genesis-joystick-controller):
//!    pin-7 select held high on a 2600 leaves only directions + B + C
//!    reachable; six-button/third-party pads unreliable. Confidence:
//!    medium for the pin-7 argument, low for per-variant breakage.
//! 10. Tower of Power, [M-A26 Atari 2600 plan](https://plans.paulo.dev/p/m-a26-atari-2600-bb8cffbe)
//!    (decisions D2 timebase, D4 frame cutting/visible window,
//!    D5 catalog, D9 controllers, D10 power-on state), fetched
//!    2026-12-17.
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
