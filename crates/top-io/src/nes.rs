// SPDX-License-Identifier: MPL-2.0
//! NES and Famicom peripheral interfaces.
//!
//! # Used in
//!
//! Retail NES and Famicom console profiles and declared Dendy board wiring.
//! See the attachment matrix in note 10. Family BASIC keyboard, data recorder
//! and Famicom 3D System are specified by [S-NES-FAMIBASIC (#862)](https://github.com/Tower-of-Power/topemu/issues/862).
//! The serial Vs. System gun belongs to #315. \[1]\[2]\[5]
//!
//! # Overview
//!
//! The CPU writes the shared OUT pins and selects one of two input buffers.
//! Serial devices react to the physical select and release edges. Parallel
//! devices supply the level present when the buffer samples. The Zapper also
//! observes the PPU beam on the same emulated timebase. Inputs and connection
//! changes enter through timestamped host events. \[1]\[2]\[3]
//!
//! # Register / port map
//!
//! All Dn values below are **CPU-visible** values. The physical data inputs are
//! inverted by the console. The NES and Famicom examples use port 2 where
//! applicable. On a fully wired NES jack, moving a jack-relative device to
//! port 1 changes its read address to `$4016`. \[1]\[3]\[4]\[5]
//!
//! ```text
//! Access     Signal      Meaning
//! $4016 W    D0..D2      OUT0..OUT2, applied at get-to-put boundary
//! $4016 R    /OE1       Select port 1 data buffer / clock
//! $4017 R    /OE2       Select port 2 data buffer / clock
//! $4017 W    D6..D7      APU frame control (no peripheral strobe)
//!
//! Device                $4016 R           $4017 R              OUT pins
//! Zapper                -                 D3 light, D4 trigger -
//! Four Score            D0 serial         D0 serial            OUT0
//! Hori 4 Players        D1 serial         D1 serial            OUT0
//! Vaus (NES jack)       -                 D3 fire, D4 serial   OUT0
//! Vaus (DA-15)          D1 fire           D1 serial            OUT0
//! Power Pad             -                 D3/D4 serial         OUT0
//! Family Trainer        -                 D1..D4 columns       OUT0..2
//! RF Famicom mic        D2 immediate      -                    -
//! SNES Mouse            D0 serial*        D0 serial*           OUT0
//! * Address follows jack. DA-15 mouse adapter uses D1 instead.
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **Clocking and open bus.** Apply OUT changes at the get-to-put boundary.
//!    The falling edge of the selected /OE captures data. Its rising edge
//!    clocks the selected stream once. Standard pad reports encode A, B,
//!    Select, Start, Up, Down, Left, Right at bit positions 0 through 7
//!    (LSB first). Compose the read from the previous CPU bus byte on the
//!    profile's open-bus mask and routed device levels on its complement.
//!    An unconnected buffered line reads zero. AV Famicom `$4016` D2 reads
//!    zero. NES-101 `$4016` D2 comes from the previous byte. Two devices on
//!    separate lanes are read in parallel. The reference combines effective
//!    inputs by OR on shared bits. Reject attachments that require pushing
//!    conflicting electrical levels onto one wire. See S-NES-SYS §§1–3,
//!    including §3 for DMA arbitration, and ADR-0029 §§1.2 and 4.
//!    \[1]\[2]\[3]\[6] (documented wiring, single-source (Mesen2) for
//!    shared-bit composition and AV D2).
//!
//! 2. **Zapper trigger and pins.** The NES gun typically uses jack 2, with
//!    GND on pin 1, +5V on 5, light on 6 (D3), and trigger on 7 (D4).
//!    The Famicom gun uses DA-15 pins 1 (GND), 15 (+5V), 5 (light), and
//!    4 (trigger), always on the `$4017` buffer. Both are parallel
//!    sensors independent of OUT and clock pulses. D4 is zero at rest,
//!    becomes one at half pull, and returns to zero after the switch leaves
//!    half pull at full pull or release. The RC release tail is of order
//!    100 ms. The full-pull mechanism must return to the released position
//!    before it can fire again. Mesen2 and ares directly reflect a Boolean
//!    host trigger, with no RC timing. For the `TopEmu` trigger model, accept
//!    timestamped released, half and full positions. Arm on release and
//!    assert at an armed half pull. Leaving half starts a clear deadline
//!    at 100 emulated ms, rounded up to a domain tick. Full pull disarms
//!    until release. A new armed half pull replaces a pending clear. For
//!    a binary host binding, down supplies half and up supplies release.
//!    An input reporting a direct released-to-full pull supplies the
//!    half-pull assertion and starts its release deadline on that tick.
//!    Reads and strobes leave the latch and deadline alone.
//!    \[4]\[5]\[7]\[8]\[9] (documented polarity, consensus for the
//!    Boolean reference approximation, `TopEmu` policy for the position
//!    latch and nominal deadline, U-1170 for measured timing).
//!
//! 3. **Zapper light and decay.** D3 reads zero while light is detected and
//!    one in darkness. Use the visible canonical PPU sample emitted at the
//!    aimed dot, with its post-grayscale palette code and logical emphasis.
//!    This follows `gun.rs` in separating timestamped aim and button input
//!    from raster acquisition and scheduling light as a finite pulse.
//!    Use the 256×240 aperture, zero-radius default, and find the dot from
//!    the PPU's raster mapping. Timed blanking contributes no light. A
//!    driven backdrop inside the aperture participates. Host palette,
//!    overlays, display shaders and presentation cadence have no input to
//!    this path. Same-tick aim changes precede beam emission, which precedes
//!    the CPU read effect at the same tick. \[2]\[7]\[8]\[9]\[10]
//!    (`TopEmu` policy).
//!
//!    Model persistence as a luminance-dependent deadline that represents
//!    the time at which the combined CRT and sensor response falls below
//!    threshold. Use the mean over a carrier period for the resolved NES
//!    colour and emphasis, with the terminated NTSC voltage levels as a
//!    fixed optical transfer approximation for all profiles. The table
//!    gives low/high DAC levels by palette value field, in mV.
//!
//!    ```text
//!    Value field              0         1         2          3
//!    Normal low/high       228/616   312/840   552/1100   880/1100
//!    Attenuated low/high   192/500   256/676   448/896    712/896
//!    ```
//!
//!    Hue 0 holds the high level, D holds the low level, and E/F hold
//!    312 mV without attenuation. For hues 1 through C, the high half
//!    is the six carrier phases for which phase plus hue modulo 12 is
//!    less than six. Logical R, G and B use the high halves of phases
//!    C, 4 and 8 respectively to select attenuation. Use the attenuated
//!    level if any enabled emphasis selects it. Average all 12
//!    phases, round down to whole mV and clip the mean minus 312 mV
//!    at zero. For luminance in mV above black, use
//!    the following anchors for the duration in nominal 341-dot lines.
//!    Interpolate linearly between anchors, rounding down to an integer
//!    dot count, treating luminance at or below 128 mV as dark and
//!    saturating past the last anchor.
//!
//!    ```text
//!    Luminance above black     128     304     528     788
//!    Persistence in lines        0      19      24      26
//!    ```
//!
//!    Convert dots to ticks using the profile's dot period. A qualifying
//!    beam sample at tick `t` extends the existing deadline to the
//!    later of that deadline and `t + duration`. D3 is low from detection
//!    through the tick before expiry. It decays during blanking and over
//!    cuts without any read needed. Off-screen aim is always dark and
//!    clears the previous optical pulse. Other aim changes affect future
//!    acquisition. Keep the optical deadline independent of D4. `NESdev`
//!    reports about 19, 24 and 26 scanlines for dark gray, light gray and
//!    white. The anchor voltages and pulse policy are modelling choices.
//!    Mesen2 uses a fixed lookback of up to 20 lines and default-palette
//!    RGB sum at least 85 (the brightness lookup masks off emphasis).
//!    ares counts bright pixels over a 17×17 neighbourhood with a window
//!    under 18 lines, using a distinct brightness test. Neither models
//!    luminance-dependent persistence. \[5]\[7]\[8]\[9]\[10]\[11]
//!    (published test observations, `TopEmu` optical approximation, U-1170).
//!
//! 4. **Four Score.** The console side occupies both 7-pin jacks. In 4P
//!    mode OUT0 high resets both report positions and loads the pads.
//!    OUT0 low allows each /OE to advance its own stream. Clocking one
//!    does not advance the other. The 24 bits are shown in note 5. Once
//!    read 24 finishes, further reads return one. The signature names
//!    `$10` and `$20` refer to collecting eight bits MSB first. If stored
//!    in increasing bit positions like a pad byte they are `$08` and
//!    `$04`. In 2P mode, adapter sockets 1 and 2 supply their own D0
//!    streams and sockets 3 and 4 are disabled. The adapter passes D0
//!    only. Standard pads in 2P mode return ones after their eight bits,
//!    except for the periodic turbo masking below.
//!
//!    Each A/B turbo switch affects that button on every attached pad
//!    in both modes. Model a common free-running gate that alternates
//!    enabled and suppressed every two nominal NTSC frames (178,684 PPU
//!    dots at NTSC rate, converted by the domain clock and rounded up).
//!    Start enabled on attachment and keep its phase across strobes and
//!    mode changes. Suppression forces the corresponding report bit to
//!    zero at the read edge. In 2P it also applies at positions 0 and 1
//!    modulo 32 after the strobe, including in the trailing stream.
//!    For both multitaps, accept mode changes at the configuration cut
//!    and select the new mode at the next high OUT0, resetting both
//!    report positions there. A high level already present at the cut
//!    permits the change immediately.
//!    \[12]\[13] (single-source (Mesen2) for the 4P baseline, documented
//!    2P behavior and approximate turbo cadence, `TopEmu` phase policy,
//!    U-1171).
//!
//! 5. **Hori 4 Players Adapter.** The DA-15 uses OUT0 pin 12 for all four
//!    inputs and separate clocks on pins 14 (/OE1) and 9 (/OE2).
//!    Its serial returns are pins 13 (`$4016` D1) and 7 (`$4017` D1).
//!    Hori sockets 1 and 2 are the first D1 streams (logical P3/P4 when
//!    paired with two standard console pads on D0). Its sockets 3 and 4
//!    are the second D1 streams in 4P mode. Both report positions reset
//!    under the common high strobe. The two read clocks advance
//!    independently with OUT0 low. In 2P mode sockets 1 and 2 operate as
//!    a simple expansion adapter, with no second report or signature,
//!    and sockets 3 and 4 are disabled. Standard pads return ones after
//!    their eight bits. Console D0 remains separately readable.
//!    \[4]\[12]\[13] (documented wiring and mode switch, single-source
//!    (Mesen2) for the 4P baseline).
//!
//!    ```text
//!    4P mode      CPU lane   Reads 1-8   9-16       17-24 bits   25+
//!    Four Score   $4016 D0   socket 1    socket 3   00010000     1
//!    Four Score   $4017 D0   socket 2    socket 4   00100000     1
//!    Hori         $4016 D1   socket 1    socket 3   00100000     1
//!    Hori         $4017 D1   socket 2    socket 4   00010000     1
//!    ```
//!
//! 6. **Arkanoid Vaus.** For NES jack 2, pin 2 supplies /OE2, 3 supplies
//!    OUT0, pin 6 carries fire (D3), and 7 carries position (D4).
//!    DA-15 uses pin 9 for /OE2, 12 for OUT0, 13 for fire (`$4016` D1)
//!    and 7 for position (`$4017` D1). Fire reads one while pressed,
//!    independent of strobe and shifts. Sample the calibrated position
//!    on the OUT0 high-to-low transition and restart the 8-bit report.
//!    The first read gives the complemented bit 7 and the eighth gives
//!    the complemented bit 0. Only /OE for the serial address shifts
//!    position, including if read during the next high phase before
//!    its falling edge. Subsequent reads return ones. The reference
//!    clamps the decoded count to `$54..=$F4`. `$62..=$F2` spans the
//!    first game's visible paddle travel and is a reported physical
//!    sample range, not a universal electrical limit. The trim dial
//!    changes calibration on real units. A production NES teardown
//!    shows a conversion started on OUT0 rise, an automatic load when
//!    conversion ends and an extra low-order bit repeated after the
//!    first eight reads. Use the reference's immediate eight-bit
//!    contract pending U-1172. \[4]\[6]\[14]\[15] (single-source
//!    (Mesen2) reference, published teardown and independent range report).
//!
//!    DA-15 Vaus and a port 2 D0 device can coexist on AV Famicom, sharing
//!    OUT0 and /OE2 with independent data lanes. An NES Vaus plugged
//!    directly into AV jack 2 has no D3/D4 path, so a second Vaus there
//!    contributes no bits. On an explicitly wired adapter or board
//!    exposing both sets of lanes, the same clocks advance both serial
//!    positions, with each fire bit on its own lane. There is no
//!    topology that attaches both native Vaus plugs on a stock profile
//!    with both fully wired. \[1]\[2]\[3]\[4]\[6]
//!    (documented routes, `TopEmu` attachment policy).
//!
//! 7. **Power Pad.** Two parallel 8-bit reports share OUT0 and one
//!    read clock. OUT0 high loads the contact levels and keeps the
//!    output at the first pair. OUT0 falling leaves the pair latched.
//!    Each /OE release with OUT0 low advances both lanes. A contact
//!    reads one when pressed. The table numbers positions row by row
//!    from the viewer's top left on each face. Side B uses its printed
//!    numbers. Side A reverses each row, and its unmarked positions
//!    are still sensed. \[16]\[17] (documented with Mesen2 comparison).
//!
//!    ```text
//!    Read index       1   2   3   4   5   6   7   8   9+
//!    Side B D3        2   1   5   9   6  10  11   7   1 (fill)
//!    Side B D4        4   3  12   8   -   -   -   -   1 (fill)
//!    Side A D3        3   4   8  12   7  11  10   6   1 (fill)
//!    Side A D4        1   2   9   5   -   -   -   -   1 (fill)
//!    - means a constant one. Numbered entries are physical positions.
//!    ```
//!
//! 8. **Family Trainer.** On the DA-15, OUT2/OUT1/OUT0 (pins 10/11/12)
//!    select the top, middle and bottom rows when low. A pressed contact
//!    in any selected row pulls its CPU-visible column to zero. A column
//!    with no selected press reads one, so ignoring all rows yields
//!    `$1E` on D1–D4. Those columns use DA-15 pins 7, 6, 5 and 4,
//!    respectively. Reads sample the current matrix without shifting.
//!    Positions are numbered as in note 7. Side A mirrors the columns
//!    across the vertical centre line while preserving the row selects.
//!    \[4]\[16]\[17] (documented, single-source (Mesen2) for immediate
//!    settling and multi-row readback).
//!
//!    ```text
//!    Row select     Side B positions at D4 D3 D2 D1   Side A at D4 D3 D2 D1
//!    OUT2 = 0                            1  2  3  4              4  3  2  1
//!    OUT1 = 0                            5  6  7  8              8  7  6  5
//!    OUT0 = 0                            9 10 11 12             12 11 10  9
//!    ```
//!
//!    Publish the digital row change at the regular OUT commit. Physical
//!    scans may need around 1 ms of settling before switching rows.
//!    U-1173 tracks that delay across real mats and write patterns.
//!    \[1]\[16]\[17] (single-source (Mesen2) baseline, reported hardware
//!    capacitance).
//!
//! 9. **Microphone and mouse.** The RF Famicom pad 2 microphone drives
//!    an immediate threshold bit at `$4016` D2. Its analogue input also
//!    feeds the RF Famicom audio path. Pad 2 has no Select or Start.
//!    Stock AV Famicom, NES-001, NES-101, PAL NES and timing-only Dendy
//!    have no mic. The default `TopEmu` host input is push-to-talk, silent
//!    when released and pulsed while held. Use frame ordinal modulo 3,
//!    high at zero, following Mesen2's cadence. This yields a pulse
//!    with one high frame and two low frames, independent of strobe
//!    and read count. A host capture frontend can instead threshold
//!    samples externally and submit recorded, timestamped levels for
//!    digital readback. Core reads use those levels directly. The
//!    host OS clock and live device callbacks have no role inside
//!    `top-core`. The reference synthesizes a digital bit. ares
//!    supplies a random bit for a held input and omits the mic binding
//!    in its Dendy model. Use recorded input phase, while leaving any
//!    analog monitor mix to the audio path. \[1]\[2]\[9]\[18]\[19]
//!    (documented hardware input, single-source (Mesen2) cadence,
//!    `TopEmu` host policy).
//!
//!    A passive SNES Mouse adapter connects SNES pins 7→NES 1 (GND),
//!    1→5 (+5V), 2→2 (clock), 3→3 (latch) and 4→4 (data). NES 6/7
//!    and SNES 5/6 are unused. Use D0 at the selected 7-pin jack. For
//!    a DA-15 adapter use GND 1, +5V 15, OUT0 12 and either /OE1 14
//!    with D1 pin 13 or /OE2 9 with D1 pin 7.
//!
//!    ```text
//!    Byte 1    $00
//!    Byte 2    D7 right, D6 left, D5..D4 sensitivity, D3..D0 = $1
//!    Byte 3    Y, D7 selects up, D6..D0 magnitude
//!    Byte 4    X, D7 selects left, D6..D0 magnitude
//!    ```
//!
//!    All bytes are MSB first. Begin at sensitivity 0. Every selected
//!    clock while OUT0 is high advances 0→1→2→0, leaving the data
//!    at the first bit (zero). The falling strobe builds the report
//!    with the new sensitivity. Each clock while low advances the
//!    report and after 32 bits the line reads one. Report the integer
//!    displacement accumulated since the previous report latch and
//!    consume it once at the falling strobe, even if a read is later
//!    interrupted. Saturate each magnitude at 127, discarding the
//!    excess with no overflow flag. Preserve the previous direction
//!    when an axis is zero. At sensitivities 1 and 2, cap the magnitude
//!    index at seven and map indices 0 through 7 as follows.
//!
//!    ```text
//!    Sensitivity 1   0  1  2  3   8  10  12  21
//!    Sensitivity 2   0  1  4  9  12  20  24  28
//!    ```
//!
//!    Original mice can vary in power-up state and motion response.
//!    The Hyper Click clone has different clock, tail and sensitivity
//!    behavior. \[4]\[20]\[21] (documented report and adapter,
//!    single-source (Mesen2) clamp and mapping, `TopEmu` consumption
//!    rule, U-1174 for hardware timing and saturation).
//!
//! 10. **Attachments and cuts.** Matrix entries are native connector
//!     routes for the named device or the explicit passive mouse
//!     route in note 9. J2 is the usual jack for the NES Zapper, Vaus
//!     and Power Pad. J1 is also electrically usable for those devices
//!     on a fully wired NES where software reads that jack.
//!
//!     ```text
//!     Profile    Exposed       Zapper/Vaus  Four Score  Hori   Power Pad  Trainer  Mic    Mouse        Open bus
//!     Nes001     J1,J2,48-pin  J2 or J1     J1+J2       -      J2 or J1   -        -      J1/J2        $E0/$E0
//!     Nes101     J1,J2         J2 or J1     J1+J2       -      J2 or J1   -        -      J1/J2        $E4/$E0
//!     FamicomRf  DA-15         DA-15        -           DA-15  -          DA-15    pad 2  DA-15        $F8/$E0
//!     AvFamicom  J1,J2,DA-15   DA-15        J1+J2       DA-15  -          DA-15    -      J1/J2,DA-15  $F8/$E0
//!     PalNes     J1,J2,48-pin  J2 or J1     J1+J2       -      J2 or J1   -        -      J1/J2        $E0/$E0
//!     Dendy      board         board        board       board  board      board    board  board        board
//!     ```
//!
//!     Timing-only Dendy uses detachable NES-equivalent lanes, no mic
//!     or assumed expansion connector, and `$E0/$E0`, with connection
//!     admissibility based on signal routes. Named boards declare lanes,
//!     connectors, mask and mic independently (U-1103). The NES 48-pin
//!     connector is exposed for a declared adapter route, with no
//!     implicit DA-15 mapping. PAL jacks with protection diodes require
//!     compatible wiring. AV Famicom's J1/J2 expose D0 only, sufficient
//!     for Four Score and the mouse. NES and Famicom do not change
//!     their open-bus masks when a device is attached.
//!     \[1]\[2]\[3]\[4]\[6]\[12]\[20] (documented wiring and `TopEmu` policy).
//!
//!     Accept a live topology request only for a valid exposed
//!     connector and a fully compatible route. Queue it for the first
//!     exclusive frame cut that has not been executed. At that cut
//!     (`VBlank` line 241 dot 1 for NTSC/PAL, 291 dot 1 for Dendy), the
//!     stopped snapshot still has the old attachment and the pending
//!     event. On resume consume the event at phase 0 before PPU or
//!     CPU effects at the cut tick. Apply queued events in recorded
//!     acceptance order. Apply both ends of a Four Score attachment
//!     atomically. Remove the old device's drive and pending state,
//!     initialise the new device against the current OUT and /OE
//!     levels without synthesizing edges, and preserve the console
//!     and other devices. If /OE was already low, preserve its sampled
//!     byte through that pulse and start the new device on the next
//!     complete selection. Both RF Famicom pads remain attached.
//!     The console keeps running with the same game and tick origin.
//!     Record the target tick and order for replay, and persist the
//!     mode, edge and deadline state across cuts and savestates.
//!     \[1]\[2] (`TopEmu` cut and attachment policy).
//!
//! 11. **DPCM interaction.** Use the actual /OE transitions produced by
//!     the S-NES-SYS §§3–5 DMA rules. A normal colliding read can delete
//!     a serial bit on NES-001/101 and AV Famicom when a fetch splits
//!     the contiguous selection. RF Famicom can produce more clocks
//!     with its per-cycle /OE, and timing-only Dendy uses the 2A03
//!     baseline. Ordinary PAL operand reads avoid the repeated strobes
//!     due to the RP2A07 halt qualifier. An extra clock advances a
//!     selected serial stream, including both Power Pad lanes, and can
//!     advance mouse sensitivity with OUT0 high. Zapper, Vaus fire,
//!     mic and Trainer columns have no read-triggered shift. Repeated
//!     reads sample their current levels. Split-decode contention can
//!     still affect the bus value including those parallel inputs.
//!     \[1]\[2]\[3]\[20] (hardware clock observations and reference DMA rule).
//!
//! # Known unknowns
//!
//! - [U-1170](../../../docs/unknowns/U-1170-nes-zapper-optical-and-trigger-timing.md) — Zapper optical decay and trigger timing by revision.
//! - [U-1171](../../../docs/unknowns/U-1171-nes-four-score-hori-switch-timing.md) — Turbo oscillator phase and live adapter switch transitions.
//! - [U-1172](../../../docs/unknowns/U-1172-nes-vaus-conversion-and-calibration.md) — Vaus conversion timing, ninth bit and trim endpoints.
//! - [U-1173](../../../docs/unknowns/U-1173-nes-family-trainer-matrix-settling.md) — Family Trainer row settling and transition readback.
//! - [U-1174](../../../docs/unknowns/U-1174-nes-snes-mouse-accumulator-timing.md) — SNES Mouse motion consumption and saturation by revision.
//!
//! # References
//!
//! \[1] `TopEmu`, S-NES-SYS, `crates/top-core/src/nes/mod.rs:103-152`
//! (controller wiring, masks and hot-plug), `crates/top-core/src/nes/mod.rs:154-163`
//! (arbiter), `crates/top-core/src/nes/mod.rs:215-282` (DMA read effects).
//!
//! \[2] `TopEmu`, ADR-0029, `docs/adr/0029-nes-family.md:47-60` (profiles),
//! `docs/adr/0029-nes-family.md:206-213` (tie order),
//! `docs/adr/0029-nes-family.md:232` (cut), and
//! `docs/adr/0029-nes-family.md:357` (host-event recording).
//!
//! \[3] `NESdev`, [Controller Reading](https://www.nesdev.org/wiki/Controller_Reading)
//! and [Input devices](https://www.nesdev.org/wiki/Input_devices).
//!
//! \[4] `NESdev`, [Controller port pinout](https://www.nesdev.org/wiki/Controller_port_pinout),
//! [7-pin jack numbering](https://www.nesdev.org/wiki/FamicomBox#Joypad_port_2_(FP-3)),
//! and [Expansion port](https://www.nesdev.org/wiki/Expansion_port).
//!
//! \[5] `NESdev`, [Zapper](https://www.nesdev.org/wiki/Zapper) and
//! [Understanding how the Zapper works](https://forums.nesdev.org/viewtopic.php?t=23570).
//!
//! \[6] Mesen2 at `b9fa69ddc6d0a331fb103fdb5eef6904305703c2`,
//! `Core/NES/NesControlManager.cpp:196-212` and
//! `Core/NES/NesControlManager.cpp:238-272` (masks, read aggregation and OUT dispatch),
//! `Core/Shared/BaseControlDevice.cpp:53-68` (strobe helpers).
//!
//! \[7] Mesen2 at the revision in \[6], `Core/NES/Input/Zapper.h:28-40`,
//! `Core/NES/Input/Zapper.h:54-95`, `Core/Shared/SettingTypes.h:613`,
//! `Core/NES/NesPpu.cpp:1514-1519` and `Core/NES/NesDefaultVideoFilter.cpp:106-110`.
//!
//! \[8] `NESdev`, [Zapper test ROMs](https://forums.nesdev.org/viewtopic.php?t=13021)
//! and [NTSC video, terminated measurements](https://www.nesdev.org/wiki/NTSC_video#Terminated_measurement).
//!
//! \[9] ares at `f14ca4059b788e1f8e57ccafa98d70b0bdfcb558`,
//! `ares/fc/controller/controller.cpp:4-8`,
//! `ares/fc/controller/zapper/zapper.cpp:17-80`,
//! `ares/fc/cpu/memory.cpp:30-55`, `ares/fc/system/controls.cpp:1-8`.
//! The pinned FC controller module has gamepad and Zapper for comparison.
//!
//! \[10] `TopEmu`, `crates/top-io/src/gun.rs:235-272` and
//! `crates/top-io/src/gun.rs:307-357` (aim, raster acquisition and deadlines),
//! `crates/top-ppu/src/lib.rs:446-478` (canonical driven pixels and blanking),
//! `docs/adr/0029-nes-family.md:238-245` (palette and emphasis tokens).
//!
//! \[11] `NESdev`, [Colour emphasis](https://www.nesdev.org/wiki/Colour_emphasis)
//! and [Emulator tests, input tests](https://www.nesdev.org/wiki/Emulator_tests#Input_Tests)
//! (Zap Ruder, allpads, Vaus and DMA test descriptions).
//!
//! \[12] `NESdev`, [Four player adapters](https://www.nesdev.org/wiki/Four_player_adapters)
//! and [Controller detection](https://www.nesdev.org/wiki/Controller_detection).
//!
//! \[13] Mesen2 at the revision in \[6], `Core/NES/Input/FourScore.h:20-76`,
//! `Core/NES/Input/TwoPlayerAdapter.h:13-29`,
//! `Core/NES/NesControlManager.cpp:124-142` and
//! `Core/Shared/ControllerHub.h:91-99`.
//!
//! \[14] Mesen2 at the revision in \[6], `Core/NES/Input/ArkanoidController.h:37-50`
//! and `Core/NES/Input/ArkanoidController.h:57-86`.
//!
//! \[15] `NESdev`, [Nestech, Paddles](https://www.nesdev.org/wiki/Nestech.txt#Paddles),
//! [Vaus adjustment and teardown](https://forums.nesdev.org/viewtopic.php?t=14032),
//! [Vaus Test](https://forums.nesdev.org/viewtopic.php?t=10662) and
//! [Arkanoid controller range discussion](https://www.nesdev.org/wiki/Talk:Arkanoid_controller).
//!
//! \[16] `NESdev`, [Power Pad and Family Trainer Mat](https://www.nesdev.org/wiki/Power_Pad).
//!
//! \[17] Mesen2 at the revision in \[6], `Core/NES/Input/PowerPad.h:21-49`,
//! `Core/NES/Input/PowerPad.h:58-82`, and `Core/NES/Input/FamilyMatTrainer.h:18-45`.
//!
//! \[18] Mesen2 at the revision in \[6], `Core/NES/Input/NesController.h:56-58`,
//! `Core/NES/Input/NesController.h:82-86` and `Core/NES/Input/NesController.h:102-120`.
//!
//! \[19] `NESdev`, [Famicom microphone test](https://forums.nesdev.org/viewtopic.php?t=18314)
//! and [Famicom microphone threshold and strobe discussion](https://forums.nesdev.org/viewtopic.php?t=19943).
//!
//! \[20] `NESdev`, [Super NES Mouse](https://www.nesdev.org/wiki/Super_NES_Mouse)
//! and [Controller reading, DPCM conflict](https://www.nesdev.org/wiki/Controller_Reading#DPCM_conflict).
//!
//! \[21] Mesen2 at the revision in \[6], `Core/NES/NesControlManager.cpp:89-109`,
//! `Core/SNES/Input/SnesMouse.h:14-19` and `Core/SNES/Input/SnesMouse.h:56-106`.
//!
//! # Provenance
//!
//! Stage 1 researcher gpt-6.2-sol, issue #849, M-NES epic #353.
//! Scope includes controller attachments, Zapper, Four Score and Hori,
//! Vaus, Power Pad and Family Trainer, the RF Famicom mic and the
//! SNES Mouse adapter. Zero vendor-source exposure. Stage 2 implements
//! from this specification and its unknowns; no reference code is copied.

use top_bus::av::PixelCode;
use top_state::{StateError, pod_enum, pod_struct};
use top_time::{NesTimebase, NesTimingProfile};

use crate::NEVER;

/// Active horizontal aperture of the NES / Famicom PPU in pixels (`S-NES-IO` note 3).
pub const ZAPPER_APERTURE_WIDTH: u16 = 256;
/// Active vertical aperture of the NES / Famicom PPU in scanlines (`S-NES-IO` note 3).
pub const ZAPPER_APERTURE_HEIGHT: u16 = 240;
/// Nominal PPU dots per scanline used for persistence anchor scaling (`S-NES-IO` note 3).
pub const ZAPPER_DOTS_PER_LINE: u32 = 341;
/// Luminance threshold in whole mV above black at or below which a dot is dark (`S-NES-IO` note 3).
pub const ZAPPER_DARK_THRESHOLD_MV: u32 = 128;

/// Minimum clamped Arkanoid Vaus calibrated paddle position (`S-NES-IO` note 6).
pub const VAUS_MIN_POS: u8 = 0x54;
/// Maximum clamped Arkanoid Vaus calibrated paddle position (`S-NES-IO` note 6).
pub const VAUS_MAX_POS: u8 = 0xf4;
/// Centered Arkanoid Vaus paddle position (`S-NES-IO` note 6).
pub const VAUS_CENTER_POS: u8 = 0xa4;
/// Nominal two-NTSC-frame Four Score turbo half-period in NTSC PPU dots (`S-NES-IO` note 4).
pub const FOUR_SCORE_TURBO_NTSC_DOTS: u32 = 178_684;

/// Physical device attached to a 7-pin NES / Famicom controller jack (`S-NES-IO` note 10).
///
/// Deliberately does NOT implement `Default` (ADR-0007 C6).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum NesPortDevice {
    /// No controller connected; buffered data lines read zero.
    Unplugged = 0,
    /// Standard 8-button NES / Famicom serial gamepad on `D0`.
    StandardPad = 1,
    /// NES Zapper optical light gun on `D3` (light, active-low) and `D4` (trigger, active-high).
    Zapper = 2,
    /// NES Four Score 4-player adapter occupying both `J1` and `J2` atomically (`D0` serial).
    FourScore = 3,
    /// NES Arkanoid Vaus paddle controller on `D3` (fire, parallel) and `D4` (serial position).
    Vaus = 4,
    /// NES Power Pad on `D3`/`D4` serial lanes, Side B (printed 1–12).
    PowerPadSideB = 5,
    /// NES Power Pad on `D3`/`D4` serial lanes, Side A (mirrored rows).
    PowerPadSideA = 6,
    /// SNES Mouse connected via passive 7-pin adapter (`D0` serial).
    SnesMouse = 7,
}

pod_enum!(NesPortDevice: u8 {
    Unplugged = 0,
    StandardPad = 1,
    Zapper = 2,
    FourScore = 3,
    Vaus = 4,
    PowerPadSideB = 5,
    PowerPadSideA = 6,
    SnesMouse = 7,
});

impl NesPortDevice {
    /// Decode a wire discriminant into a port device.
    #[must_use]
    pub const fn from_u8(raw: u8) -> Option<Self> {
        match raw {
            0 => Some(Self::Unplugged),
            1 => Some(Self::StandardPad),
            2 => Some(Self::Zapper),
            3 => Some(Self::FourScore),
            4 => Some(Self::Vaus),
            5 => Some(Self::PowerPadSideB),
            6 => Some(Self::PowerPadSideA),
            7 => Some(Self::SnesMouse),
            _ => None,
        }
    }

    /// Power Pad mat face if this device is a Power Pad.
    #[must_use]
    pub const fn power_pad_side(self) -> Option<MatSide> {
        match self {
            Self::PowerPadSideB => Some(MatSide::SideB),
            Self::PowerPadSideA => Some(MatSide::SideA),
            _ => None,
        }
    }
}

/// Physical peripheral attached to the Famicom DA-15 expansion connector (`S-NES-IO` note 10).
///
/// Deliberately does NOT implement `Default` (ADR-0007 C6).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum NesExpansionDevice {
    /// No expansion peripheral connected.
    Unplugged = 0,
    /// Famicom light gun wired to DA-15 pins 5 (`$4017` D3) and 4 (`$4017` D4).
    Zapper = 1,
    /// Hori 4 Players Adapter wired to DA-15 `$4016` D1 and `$4017` D1.
    Hori4Players = 2,
    /// Famicom Arkanoid Vaus wired to DA-15 `$4016` D1 (fire) and `$4017` D1 (serial position).
    Vaus = 3,
    /// Famicom Family Trainer mat wired to DA-15 `$4017` D1–D4, Side B (printed 1–12).
    FamilyTrainerSideB = 4,
    /// Famicom Family Trainer mat wired to DA-15 `$4017` D1–D4, Side A (mirrored columns).
    FamilyTrainerSideA = 5,
    /// SNES Mouse via DA-15 adapter on `/OE1` and `$4016` D1.
    SnesMousePort1 = 6,
    /// SNES Mouse via DA-15 adapter on `/OE2` and `$4017` D1.
    SnesMousePort2 = 7,
}

pod_enum!(NesExpansionDevice: u8 {
    Unplugged = 0,
    Zapper = 1,
    Hori4Players = 2,
    Vaus = 3,
    FamilyTrainerSideB = 4,
    FamilyTrainerSideA = 5,
    SnesMousePort1 = 6,
    SnesMousePort2 = 7,
});

impl NesExpansionDevice {
    /// Decode a wire discriminant into an expansion device.
    #[must_use]
    pub const fn from_u8(raw: u8) -> Option<Self> {
        match raw {
            0 => Some(Self::Unplugged),
            1 => Some(Self::Zapper),
            2 => Some(Self::Hori4Players),
            3 => Some(Self::Vaus),
            4 => Some(Self::FamilyTrainerSideB),
            5 => Some(Self::FamilyTrainerSideA),
            6 => Some(Self::SnesMousePort1),
            7 => Some(Self::SnesMousePort2),
            _ => None,
        }
    }

    /// Family Trainer mat face if this expansion device is a Family Trainer.
    #[must_use]
    pub const fn family_trainer_side(self) -> Option<MatSide> {
        match self {
            Self::FamilyTrainerSideB => Some(MatSide::SideB),
            Self::FamilyTrainerSideA => Some(MatSide::SideA),
            _ => None,
        }
    }
}

/// Operating mode switch of a Four Score or Hori 4 Players adapter (`S-NES-IO` notes 4–5).
///
/// Deliberately does NOT implement `Default` (ADR-0007 C6).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum MultitapMode {
    /// 4-player mode (24-bit serial stream with signature byte).
    FourPlayer = 0,
    /// 2-player mode (sockets 1 and 2 only; sockets 3 and 4 disabled).
    TwoPlayer = 1,
}

pod_enum!(MultitapMode: u8 { FourPlayer = 0, TwoPlayer = 1 });

impl MultitapMode {
    /// Decode a wire discriminant into a multitap mode.
    #[must_use]
    pub const fn from_u8(raw: u8) -> Option<Self> {
        match raw {
            0 => Some(Self::FourPlayer),
            1 => Some(Self::TwoPlayer),
            _ => None,
        }
    }
}

/// Active face of a Power Pad or Family Trainer mat (`S-NES-IO` notes 7–8).
///
/// Deliberately does NOT implement `Default` (ADR-0007 C6).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum MatSide {
    /// Printed 1–12 face.
    SideB = 0,
    /// Horizontally mirrored face (unmarked positions remain sensed).
    SideA = 1,
}

pod_enum!(MatSide: u8 { SideB = 0, SideA = 1 });

impl MatSide {
    /// Decode a wire discriminant into a mat side.
    #[must_use]
    pub const fn from_u8(raw: u8) -> Option<Self> {
        match raw {
            0 => Some(Self::SideB),
            1 => Some(Self::SideA),
            _ => None,
        }
    }
}

/// RF Famicom controller 2 microphone digital input mode (`S-NES-IO` note 9).
///
/// Deliberately does NOT implement `Default` (ADR-0007 C6).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum MicInputMode {
    /// Silent (`$4016` D2 reads `0`).
    Silent = 0,
    /// Push-to-talk held: pulses high on `frame_ordinal % 3 == 0` (1 high, 2 low).
    PushToTalk = 1,
    /// Direct recorded/timestamped digital threshold high (`$4016` D2 reads `1`).
    DirectHigh = 2,
}

pod_enum!(MicInputMode: u8 { Silent = 0, PushToTalk = 1, DirectHigh = 2 });

impl MicInputMode {
    /// Decode a wire discriminant into a microphone mode.
    #[must_use]
    pub const fn from_u8(raw: u8) -> Option<Self> {
        match raw {
            0 => Some(Self::Silent),
            1 => Some(Self::PushToTalk),
            2 => Some(Self::DirectHigh),
            _ => None,
        }
    }

    /// Digital threshold level visible on RF Famicom `$4016` D2 at `frame_ordinal`.
    #[must_use]
    pub const fn active(self, frame_ordinal: u64) -> bool {
        match self {
            Self::Silent => false,
            Self::PushToTalk => frame_ordinal % 3 == 0,
            Self::DirectHigh => true,
        }
    }
}

/// Physical Zapper trigger switch position (`S-NES-IO` note 2).
///
/// Deliberately does NOT implement `Default` (ADR-0007 C6).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum ZapperTrigger {
    /// Trigger at rest (arms the next half pull).
    Released = 0,
    /// Switch closed at the half-pull point (asserts `D4` when armed).
    Half = 1,
    /// Trigger pulled past the switch to full travel (starts 100 ms RC release tail and disarms until release).
    Full = 2,
}

pod_enum!(ZapperTrigger: u8 { Released = 0, Half = 1, Full = 2 });

impl ZapperTrigger {
    /// Decode a wire discriminant into a trigger switch position.
    #[must_use]
    pub const fn from_u8(raw: u8) -> Option<Self> {
        match raw {
            0 => Some(Self::Released),
            1 => Some(Self::Half),
            2 => Some(Self::Full),
            _ => None,
        }
    }
}

/// Mean luminance above black (in whole mV, rounded down and clipped at 0)
/// over one 12-phase carrier period for a resolved 6-bit post-grayscale NES
/// colour code and 3-bit logical `(R, G, B)` emphasis mask (`S-NES-IO` note 3).
///
/// `emphasis_rgb` encodes logical Red in bit 0, Green in bit 1, and Blue in bit 2.
#[must_use]
pub const fn zapper_luminance_mv(color6: u8, emphasis_rgb: u8) -> u32 {
    let hue = color6 & 0x0f;
    if hue >= 0x0e {
        // Hues E and F hold 312 mV without attenuation -> 0 mV above black.
        return 0;
    }
    let (normal, attenuated_pair) = match (color6 >> 4) & 0x03 {
        0 => ((228u32, 616u32), (192u32, 500u32)),
        1 => ((312, 840), (256, 676)),
        2 => ((552, 1100), (448, 896)),
        _ => ((880, 1100), (712, 896)),
    };
    let emph_r = (emphasis_rgb & 0x01) != 0;
    let emph_g = (emphasis_rgb & 0x02) != 0;
    let emph_b = (emphasis_rgb & 0x04) != 0;

    let mut sum = 0u32;
    let mut phase = 0u8;
    while phase < 12 {
        let high = match hue {
            0x00 => true,
            0x0d => false,
            _ => (phase + hue) % 12 < 6,
        };
        let attenuated = (emph_r && (phase + 12) % 12 < 6)
            || (emph_g && (phase + 4) % 12 < 6)
            || (emph_b && (phase + 8) % 12 < 6);
        let pair = if attenuated { attenuated_pair } else { normal };
        sum += if high { pair.1 } else { pair.0 };
        phase += 1;
    }
    let mean_mv = sum / 12;
    mean_mv.saturating_sub(312)
}

/// Optical persistence duration in PPU dots for a pixel luminance above black
/// in whole mV (`S-NES-IO` note 3).
///
/// Linearly interpolates the nominal 341-dot scanline anchors
/// `(128 mV -> 0, 304 mV -> 19, 528 mV -> 24, 788 mV -> 26)`, rounding down
/// to an integer dot count, treating `<= 128 mV` as dark and saturating past
/// `788 mV`.
#[must_use]
pub const fn zapper_persistence_dots(luma_mv: u32) -> u32 {
    const L0: u32 = ZAPPER_DARK_THRESHOLD_MV;
    const L1: u32 = 304;
    const L2: u32 = 528;
    const L3: u32 = 788;
    const D1: u32 = 19 * ZAPPER_DOTS_PER_LINE;
    const D2: u32 = 24 * ZAPPER_DOTS_PER_LINE;
    const D3: u32 = 26 * ZAPPER_DOTS_PER_LINE;

    if luma_mv <= L0 {
        0
    } else if luma_mv <= L1 {
        (luma_mv - L0) * D1 / (L1 - L0)
    } else if luma_mv <= L2 {
        D1 + (luma_mv - L1) * (D2 - D1) / (L2 - L1)
    } else if luma_mv < L3 {
        D2 + (luma_mv - L2) * (D3 - D2) / (L3 - L2)
    } else {
        D3
    }
}

/// Optical persistence duration in `DomainId::Nes` half-master ticks for a
/// canonical `SourceId::NesPpu` dot sample (`S-NES-IO` note 3).
///
/// Timed blanking (`PixelCode::SOURCE_BLANK`) always contributes zero light.
#[must_use]
#[allow(
    clippy::cast_lossless,
    clippy::cast_possible_truncation,
    reason = "const fn masks to 6-bit colour and 3-bit emphasis and widens u32 to u64"
)]
pub const fn zapper_pixel_persistence_ticks(code: PixelCode, timing: NesTimingProfile) -> u64 {
    let raw = code.0;
    if (raw & PixelCode::SOURCE_BLANK) != 0 {
        return 0;
    }
    let color6 = (raw & 0x3f) as u8;
    let emphasis_rgb = ((raw >> 6) & 0x07) as u8;
    let luma = zapper_luminance_mv(color6, emphasis_rgb);
    let dots = zapper_persistence_dots(luma);
    if dots == 0 {
        return 0;
    }
    (dots as u64) * NesTimebase::new(timing).ppu_dot_ticks()
}

/// Nominal 100 emulated ms Zapper trigger RC release tail rounded up to a
/// whole `DomainId::Nes` half-master tick (`S-NES-IO` note 2).
#[must_use]
#[allow(
    clippy::cast_lossless,
    clippy::cast_possible_truncation,
    reason = "100 ms in NES half-master ticks is ~4.3M–5.3M, well below u64::MAX"
)]
pub const fn zapper_trigger_release_ticks(timing: NesTimingProfile) -> u64 {
    let (num, den) = NesTimebase::new(timing).ticks_per_second_ratio();
    let denom = (den as u128) * 10;
    (num as u128).div_ceil(denom) as u64
}

const fn zapper_deadline(at: u64, delta: u64) -> u64 {
    let end = at.saturating_add(delta);
    if end == NEVER { NEVER - 1 } else { end }
}

/// Serializable deterministic state of one NES / Famicom Zapper (`S-NES-IO` notes 2–3).
///
/// Deliberately does NOT implement `Default` (ADR-0007 C6).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ZapperState {
    /// Aimed X pixel in the `256×240` PPU aperture (`0..=255`; `0` when off-screen).
    pub aim_x: u8,
    /// Aimed Y scanline in the `256×240` PPU aperture (`0..=239`; `0` when off-screen).
    pub aim_y: u8,
    /// Whether the Zapper is aimed off-screen (always dark; clears optical pulse).
    pub offscreen: bool,
    /// Exclusive `DomainId::Nes` tick at which the active optical pulse expires (`0` when dark).
    pub light_until: u64,
    /// Most recent physical trigger switch position.
    pub trigger_pos: ZapperTrigger,
    /// Whether the trigger mechanism is armed (re-armed upon returning to `Released`).
    pub trigger_armed: bool,
    /// Whether `D4` (trigger) is currently asserted.
    pub trigger_asserted: bool,
    /// Exclusive `DomainId::Nes` tick at which the RC release tail clears `D4`
    /// (`u64::MAX` when no release deadline is pending).
    pub trigger_clear_at: u64,
}

pod_struct!(ZapperState {
    1 => aim_x: u8,
    2 => aim_y: u8,
    3 => offscreen: bool,
    4 => light_until: u64,
    5 => trigger_pos: ZapperTrigger,
    6 => trigger_armed: bool,
    7 => trigger_asserted: bool,
    8 => trigger_clear_at: u64,
});

impl ZapperState {
    /// Deterministic cold-attached Zapper state: off-screen, dark, trigger released and armed.
    #[must_use]
    pub const fn cold() -> Self {
        Self {
            aim_x: 0,
            aim_y: 0,
            offscreen: true,
            light_until: 0,
            trigger_pos: ZapperTrigger::Released,
            trigger_armed: true,
            trigger_asserted: false,
            trigger_clear_at: NEVER,
        }
    }

    /// Validate structural Zapper invariants.
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] on out-of-range coordinates or inconsistent latches.
    pub fn validate(&self) -> Result<(), StateError> {
        if u16::from(self.aim_y) >= ZAPPER_APERTURE_HEIGHT || self.light_until == NEVER {
            return Err(StateError::InvalidScalar);
        }
        if self.offscreen && (self.light_until != 0 || self.aim_x != 0 || self.aim_y != 0) {
            return Err(StateError::InvalidScalar);
        }
        if !self.trigger_asserted && self.trigger_clear_at != NEVER {
            return Err(StateError::InvalidScalar);
        }
        if self.trigger_pos == ZapperTrigger::Half
            && self.trigger_armed
            && (!self.trigger_asserted || self.trigger_clear_at != NEVER)
        {
            return Err(StateError::InvalidScalar);
        }
        if self.trigger_pos == ZapperTrigger::Full && self.trigger_armed {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    /// Validate Zapper invariants and pending deadlines against an exclusive cut tick.
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] on invalid scalars or un-expired past deadlines.
    pub fn validate_cut(&self, cut: u64) -> Result<(), StateError> {
        self.validate()?;
        if self.light_until != 0 && self.light_until <= cut {
            return Err(StateError::InvalidScalar);
        }
        if self.trigger_clear_at != NEVER && self.trigger_clear_at <= cut {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    /// Expire any optical or trigger RC deadlines whose exclusive tick has been reached.
    pub fn expire(&mut self, at: u64) {
        if self.light_until != 0 && self.light_until <= at {
            self.light_until = 0;
        }
        if self.trigger_clear_at <= at {
            self.trigger_asserted = false;
            self.trigger_clear_at = NEVER;
        }
    }

    /// Update the Zapper aim coordinate inside the `256×240` PPU aperture (`S-NES-IO` note 3).
    ///
    /// Aiming off-screen (or outside `0..240` vertically) immediately clears any active
    /// optical pulse. On-screen aim changes leave an existing pulse intact and affect
    /// subsequent beam acquisition.
    pub fn set_aim(&mut self, x: u8, y: u8, offscreen: bool) {
        if offscreen || u16::from(y) >= ZAPPER_APERTURE_HEIGHT {
            self.aim_x = 0;
            self.aim_y = 0;
            self.offscreen = true;
            self.light_until = 0;
        } else {
            self.aim_x = x;
            self.aim_y = y;
            self.offscreen = false;
        }
    }

    /// Apply a timestamped trigger switch position (`S-NES-IO` note 2).
    pub fn set_trigger(&mut self, pos: ZapperTrigger, at: u64, timing: NesTimingProfile) {
        self.expire(at);
        if pos == self.trigger_pos {
            return;
        }
        let prev = self.trigger_pos;
        let release_ticks = zapper_trigger_release_ticks(timing);
        match pos {
            ZapperTrigger::Released => {
                if prev == ZapperTrigger::Half && self.trigger_armed {
                    self.trigger_clear_at = zapper_deadline(at, release_ticks);
                }
                self.trigger_armed = true;
            }
            ZapperTrigger::Half => {
                if self.trigger_armed {
                    self.trigger_asserted = true;
                    self.trigger_clear_at = NEVER;
                }
            }
            ZapperTrigger::Full => {
                if prev == ZapperTrigger::Half && self.trigger_armed {
                    self.trigger_clear_at = zapper_deadline(at, release_ticks);
                } else if prev == ZapperTrigger::Released && self.trigger_armed {
                    self.trigger_asserted = true;
                    self.trigger_clear_at = zapper_deadline(at, release_ticks);
                }
                self.trigger_armed = false;
            }
        }
        self.trigger_pos = pos;
    }

    /// Observe one canonical PPU dot emitted at aperture pixel `(x, y)` and tick `at`
    /// (`S-NES-IO` note 3).
    pub fn observe_pixel(
        &mut self,
        x: u8,
        y: u8,
        code: PixelCode,
        at: u64,
        timing: NesTimingProfile,
    ) {
        if self.offscreen || self.aim_x != x || self.aim_y != y {
            return;
        }
        let duration = zapper_pixel_persistence_ticks(code, timing);
        if duration == 0 {
            return;
        }
        let end = zapper_deadline(at, duration);
        if end > self.light_until {
            self.light_until = end;
        }
    }

    /// Whether optical light is currently detected (`D3 == 0`).
    #[must_use]
    pub const fn light_detected(&self) -> bool {
        self.light_until != 0
    }

    /// Whether the trigger sensor output (`D4`) is currently asserted (`1`).
    #[must_use]
    pub const fn trigger_asserted(&self) -> bool {
        self.trigger_asserted
    }

    /// CPU-visible `D3` (light, active-low) and `D4` (trigger, active-high) bits.
    #[must_use]
    pub const fn d3_d4_bits(&self) -> u8 {
        let d3 = if self.light_until == 0 { 0x08 } else { 0x00 };
        let d4 = if self.trigger_asserted { 0x10 } else { 0x00 };
        d3 | d4
    }
}

/// Four Score free-running turbo gate half-period (`178,684` NTSC PPU dots)
/// converted to `DomainId::Nes` half-master ticks and rounded up (`S-NES-IO` note 4).
#[must_use]
#[allow(
    clippy::cast_lossless,
    clippy::cast_possible_truncation,
    reason = "exact rational conversion in u128 fits well below u64::MAX"
)]
pub const fn four_score_turbo_half_period_ticks(timing: NesTimingProfile) -> u64 {
    const NTSC_PPU_HZ_NUM: u128 = 59_062_500;
    const NTSC_PPU_HZ_DEN: u128 = 11;
    let (tps_num, tps_den) = NesTimebase::new(timing).ticks_per_second_ratio();
    let num = (FOUR_SCORE_TURBO_NTSC_DOTS as u128) * NTSC_PPU_HZ_DEN * (tps_num as u128);
    let den = NTSC_PPU_HZ_NUM * (tps_den as u128);
    num.div_ceil(den) as u64
}

/// Serializable deterministic state of an NES Four Score multitap (`S-NES-IO` notes 4–5).
///
/// Deliberately does NOT implement `Default` (ADR-0007 C6).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FourScoreState {
    /// Live 8-button masks for sockets 1..=4 (indices 0..=3).
    pub pads_live: [u8; 4],
    /// Strobe-latched 8-button masks for sockets 1..=4 (indices 0..=3).
    pub pads_latched: [u8; 4],
    /// Independent serial read positions for `$4016` D0 (`pos[0]`) and `$4017` D0 (`pos[1]`).
    /// In 4P mode: `0..=24`. In 2P mode: `0..=39` (`8..=39` preserves modulo-32 turbo phase).
    pub pos: [u8; 2],
    /// Active operating mode (`4P` or `2P`).
    pub mode: MultitapMode,
    /// Pending operating mode latched on the next high `OUT0`.
    pub pending_mode: MultitapMode,
    /// Common A turbo switch (`true` = enabled).
    pub turbo_a: bool,
    /// Common B turbo switch (`true` = enabled).
    pub turbo_b: bool,
    /// `DomainId::Nes` tick at attachment (turbo gate starts enabled here).
    pub turbo_origin: u64,
}

pod_struct!(FourScoreState {
    1 => pads_live: [u8; 4],
    2 => pads_latched: [u8; 4],
    3 => pos: [u8; 2],
    4 => mode: MultitapMode,
    5 => pending_mode: MultitapMode,
    6 => turbo_a: bool,
    7 => turbo_b: bool,
    8 => turbo_origin: u64,
});

impl FourScoreState {
    /// Cold-detached Four Score state.
    #[must_use]
    pub const fn cold() -> Self {
        Self::cold_at(0)
    }

    /// Cold-attached Four Score state whose free-running turbo gate starts enabled at `at`.
    #[must_use]
    pub const fn cold_at(at: u64) -> Self {
        Self {
            pads_live: [0; 4],
            pads_latched: [0; 4],
            pos: [0; 2],
            mode: MultitapMode::FourPlayer,
            pending_mode: MultitapMode::FourPlayer,
            turbo_a: false,
            turbo_b: false,
            turbo_origin: at,
        }
    }

    /// Validate structural invariants.
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] on out-of-range serial read positions.
    pub const fn validate(&self) -> Result<(), StateError> {
        let max_pos = match self.mode {
            MultitapMode::FourPlayer => 24,
            MultitapMode::TwoPlayer => 39,
        };
        if self.pos[0] > max_pos || self.pos[1] > max_pos {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    /// Validate invariants against an exclusive cut tick.
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] if `turbo_origin` lies in the future.
    pub const fn validate_cut(&self, cut: u64) -> Result<(), StateError> {
        if let Err(err) = self.validate() {
            return Err(err);
        }
        if self.turbo_origin > cut {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    /// Update live 8-button state for adapter socket `0..4` (physical sockets 1..=4).
    pub fn set_pad(&mut self, socket: usize, buttons: u8) {
        if socket < 4 {
            self.pads_live[socket] = buttons;
        }
    }

    /// Update mode and turbo switch settings at the configuration cut (`S-NES-IO` note 4).
    ///
    /// Mode changes latch immediately if `out0_high` is already true, or on the next high `OUT0`.
    pub fn configure(&mut self, mode: MultitapMode, turbo_a: bool, turbo_b: bool, out0_high: bool) {
        self.pending_mode = mode;
        self.turbo_a = turbo_a;
        self.turbo_b = turbo_b;
        if out0_high && self.mode != self.pending_mode {
            self.on_out0_high();
        }
    }

    /// Latch pending mode, reset both report positions, and reload pad bytes on high `OUT0`.
    pub fn on_out0_high(&mut self) {
        self.mode = self.pending_mode;
        self.pads_latched = self.pads_live;
        self.pos = [0; 2];
    }

    /// Whether the common free-running turbo gate is currently in its suppressed half-period.
    #[must_use]
    pub const fn turbo_suppressed(&self, at: u64, timing: NesTimingProfile) -> bool {
        let half_period = four_score_turbo_half_period_ticks(timing);
        let elapsed = at.saturating_sub(self.turbo_origin);
        ((elapsed / half_period) & 1) != 0
    }

    /// Side-effect-free `D0` bit for controller port `0` (`$4016`) or `1` (`$4017`) at tick `at`.
    #[must_use]
    pub const fn peek_bit(
        &self,
        port: usize,
        out0_high: bool,
        at: u64,
        timing: NesTimingProfile,
    ) -> u8 {
        if port >= 2 {
            return 0;
        }
        let pos = if out0_high { 0 } else { self.pos[port] };
        let raw_bit = if out0_high {
            self.pads_live[port] & 0x01
        } else {
            match self.mode {
                MultitapMode::FourPlayer => {
                    if pos < 8 {
                        (self.pads_latched[port] >> pos) & 0x01
                    } else if pos < 16 {
                        (self.pads_latched[port + 2] >> (pos - 8)) & 0x01
                    } else if pos < 24 {
                        // $4016: 00010000 MSB-first (pos 19 == 1); $4017: 00100000 (pos 18 == 1).
                        let sig: u8 = if port == 0 { 0x10 } else { 0x20 };
                        (sig >> (23 - pos)) & 0x01
                    } else {
                        1
                    }
                }
                MultitapMode::TwoPlayer => {
                    if pos < 8 {
                        (self.pads_latched[port] >> pos) & 0x01
                    } else {
                        1
                    }
                }
            }
        };
        let suppressed = self.turbo_suppressed(at, timing);
        if !suppressed {
            return raw_bit;
        }
        let suppress_bit = match self.mode {
            MultitapMode::FourPlayer => {
                (self.turbo_a && (pos == 0 || pos == 8)) || (self.turbo_b && (pos == 1 || pos == 9))
            }
            MultitapMode::TwoPlayer => {
                let mod32 = pos & 31;
                (self.turbo_a && mod32 == 0) || (self.turbo_b && mod32 == 1)
            }
        };
        if suppress_bit { 0 } else { raw_bit }
    }

    /// Advance the serial stream for `port` on `/OE` release while `OUT0` is low.
    pub fn clock(&mut self, port: usize) {
        if port >= 2 {
            return;
        }
        match self.mode {
            MultitapMode::FourPlayer => {
                if self.pos[port] < 24 {
                    self.pos[port] += 1;
                }
            }
            MultitapMode::TwoPlayer => {
                if self.pos[port] < 8 {
                    self.pos[port] += 1;
                } else {
                    self.pos[port] = 8 + ((self.pos[port] - 8 + 1) & 31);
                }
            }
        }
    }
}

/// Serializable deterministic state of a Famicom Hori 4 Players Adapter (`S-NES-IO` note 5).
///
/// Deliberately does NOT implement `Default` (ADR-0007 C6).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hori4PlayersState {
    /// Live 8-button masks for Hori sockets 1..=4 (indices 0..=3).
    pub pads_live: [u8; 4],
    /// Strobe-latched 8-button masks for Hori sockets 1..=4 (indices 0..=3).
    pub pads_latched: [u8; 4],
    /// Independent serial read positions for `$4016` D1 (`pos[0]`) and `$4017` D1 (`pos[1]`).
    /// In 4P mode: `0..=24`. In 2P mode: `0..=8`.
    pub pos: [u8; 2],
    /// Active operating mode (`4P` or `2P`).
    pub mode: MultitapMode,
    /// Pending operating mode latched on the next high `OUT0`.
    pub pending_mode: MultitapMode,
}

pod_struct!(Hori4PlayersState {
    1 => pads_live: [u8; 4],
    2 => pads_latched: [u8; 4],
    3 => pos: [u8; 2],
    4 => mode: MultitapMode,
    5 => pending_mode: MultitapMode,
});

impl Hori4PlayersState {
    /// Cold-attached Hori 4 Players Adapter state (4P mode, all buttons released).
    #[must_use]
    pub const fn cold() -> Self {
        Self {
            pads_live: [0; 4],
            pads_latched: [0; 4],
            pos: [0; 2],
            mode: MultitapMode::FourPlayer,
            pending_mode: MultitapMode::FourPlayer,
        }
    }

    /// Validate structural invariants.
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] on out-of-range serial positions.
    pub const fn validate(&self) -> Result<(), StateError> {
        let max_pos = match self.mode {
            MultitapMode::FourPlayer => 24,
            MultitapMode::TwoPlayer => 8,
        };
        if self.pos[0] > max_pos || self.pos[1] > max_pos {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    /// Update live 8-button state for Hori socket `0..4` (physical sockets 1..=4).
    pub fn set_pad(&mut self, socket: usize, buttons: u8) {
        if socket < 4 {
            self.pads_live[socket] = buttons;
        }
    }

    /// Queue a mode switch at the configuration cut, applying immediately if `out0_high`.
    pub fn set_mode(&mut self, mode: MultitapMode, out0_high: bool) {
        self.pending_mode = mode;
        if out0_high && self.mode != self.pending_mode {
            self.on_out0_high();
        }
    }

    /// Latch pending mode, reset both report positions, and reload pad bytes on high `OUT0`.
    pub fn on_out0_high(&mut self) {
        self.mode = self.pending_mode;
        self.pads_latched = self.pads_live;
        self.pos = [0; 2];
    }

    /// Side-effect-free serial bit for `$4016` D1 (`port == 0`) or `$4017` D1 (`port == 1`).
    #[must_use]
    pub const fn peek_bit(&self, port: usize, out0_high: bool) -> u8 {
        if port >= 2 {
            return 0;
        }
        if out0_high {
            return self.pads_live[port] & 0x01;
        }
        let pos = self.pos[port];
        match self.mode {
            MultitapMode::FourPlayer => {
                if pos < 8 {
                    (self.pads_latched[port] >> pos) & 0x01
                } else if pos < 16 {
                    (self.pads_latched[port + 2] >> (pos - 8)) & 0x01
                } else if pos < 24 {
                    // $4016 D1: 00100000 MSB-first (pos 18 == 1); $4017 D1: 00010000 (pos 19 == 1).
                    let sig: u8 = if port == 0 { 0x20 } else { 0x10 };
                    (sig >> (23 - pos)) & 0x01
                } else {
                    1
                }
            }
            MultitapMode::TwoPlayer => {
                if pos < 8 {
                    (self.pads_latched[port] >> pos) & 0x01
                } else {
                    1
                }
            }
        }
    }

    /// Advance the serial stream for `port` on `/OE` release while `OUT0` is low.
    pub fn clock(&mut self, port: usize) {
        if port >= 2 {
            return;
        }
        let max_pos = match self.mode {
            MultitapMode::FourPlayer => 24,
            MultitapMode::TwoPlayer => 8,
        };
        if self.pos[port] < max_pos {
            self.pos[port] += 1;
        }
    }
}

/// Serializable deterministic state of an Arkanoid Vaus paddle controller (`S-NES-IO` note 6).
///
/// Deliberately does NOT implement `Default` (ADR-0007 C6).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VausState {
    /// Live calibrated paddle position clamped to `$54..=$F4`.
    pub position: u8,
    /// Live parallel fire button (`true` reads `1`, independent of strobe and shifts).
    pub fire: bool,
    /// Latched 8-bit MSB-first complemented serial position register.
    pub shift: u8,
    /// Number of serial shifts completed since the last `OUT0` falling edge (`0..=8`).
    pub shifts_done: u8,
}

pod_struct!(VausState {
    1 => position: u8,
    2 => fire: bool,
    3 => shift: u8,
    4 => shifts_done: u8,
});

impl VausState {
    /// Cold-attached Arkanoid Vaus state (centered at `$A4`, fire released, idle serial).
    #[must_use]
    pub const fn cold() -> Self {
        Self {
            position: VAUS_CENTER_POS,
            fire: false,
            shift: 0xff,
            shifts_done: 8,
        }
    }

    /// Validate structural invariants.
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] if `position` is outside `$54..=$F4` or `shifts_done > 8`.
    pub const fn validate(&self) -> Result<(), StateError> {
        if self.position < VAUS_MIN_POS || self.position > VAUS_MAX_POS || self.shifts_done > 8 {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    /// Update live calibrated paddle position (clamped to `$54..=$F4`) and fire button.
    pub fn set_input(&mut self, position: u8, fire: bool) {
        self.position = position.clamp(VAUS_MIN_POS, VAUS_MAX_POS);
        self.fire = fire;
    }

    /// Sample and complement the calibrated position on the `OUT0` high-to-low edge.
    pub fn latch_on_out0_fall(&mut self) {
        let clamped = self.position.clamp(VAUS_MIN_POS, VAUS_MAX_POS);
        self.shift = !clamped;
        self.shifts_done = 0;
    }

    /// Current MSB-first serial position bit (`1` after 8 shifts).
    #[must_use]
    pub const fn serial_bit(&self) -> u8 {
        if self.shifts_done >= 8 {
            1
        } else {
            (self.shift >> 7) & 0x01
        }
    }

    /// Shift the serial position register on `/OE` release (even while `OUT0` is high).
    pub fn clock(&mut self) {
        if self.shifts_done < 8 {
            self.shift = (self.shift << 1) | 0x01;
            self.shifts_done += 1;
        }
    }
}

const POWER_PAD_SIDE_B_D3: [u8; 8] = [1, 0, 4, 8, 5, 9, 10, 6];
const POWER_PAD_SIDE_B_D4: [u8; 4] = [3, 2, 11, 7];
const POWER_PAD_SIDE_A_D3: [u8; 8] = [2, 3, 7, 11, 6, 10, 9, 5];
const POWER_PAD_SIDE_A_D4: [u8; 4] = [0, 1, 8, 4];

const fn pack_power_pad_lanes(contacts: u16, side: MatSide) -> (u8, u8) {
    let (d3_map, d4_map) = match side {
        MatSide::SideB => (&POWER_PAD_SIDE_B_D3, &POWER_PAD_SIDE_B_D4),
        MatSide::SideA => (&POWER_PAD_SIDE_A_D3, &POWER_PAD_SIDE_A_D4),
    };
    let mut d3 = 0u8;
    let mut i = 0usize;
    while i < 8 {
        if ((contacts >> d3_map[i]) & 1) != 0 {
            d3 |= 1u8 << i;
        }
        i += 1;
    }
    let mut d4 = 0xf0u8;
    let mut j = 0usize;
    while j < 4 {
        if ((contacts >> d4_map[j]) & 1) != 0 {
            d4 |= 1u8 << j;
        }
        j += 1;
    }
    (d3, d4)
}

/// Serializable deterministic state of an NES Power Pad (`S-NES-IO` note 7).
///
/// Deliberately does NOT implement `Default` (ADR-0007 C6).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PowerPadState {
    /// Live 12-contact bitmask (bit 0 = physical position 1 .. bit 11 = position 12).
    pub contacts: u16,
    /// Latched 8-bit `D3` serial stream (LSB = read 1).
    pub shift_d3: u8,
    /// Latched 8-bit `D4` serial stream (LSB = read 1; reads 5–8 are constant `1`).
    pub shift_d4: u8,
    /// Number of `/OE` shifts completed since `OUT0` went low (`0..=8`).
    pub shifts_done: u8,
}

pod_struct!(PowerPadState {
    1 => contacts: u16,
    2 => shift_d3: u8,
    3 => shift_d4: u8,
    4 => shifts_done: u8,
});

impl PowerPadState {
    /// Cold-attached Power Pad state (all contacts released, idle fill).
    #[must_use]
    pub const fn cold() -> Self {
        Self {
            contacts: 0,
            shift_d3: 0xff,
            shift_d4: 0xff,
            shifts_done: 8,
        }
    }

    /// Validate structural invariants.
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] if upper contact bits are set or `shifts_done > 8`.
    pub const fn validate(&self) -> Result<(), StateError> {
        if (self.contacts & !0x0fff) != 0 || self.shifts_done > 8 {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    /// Update the 12-contact live bitmask (bits 0..=11 correspond to positions 1..=12).
    pub fn set_contacts(&mut self, contacts: u16) {
        self.contacts = contacts & 0x0fff;
    }

    /// Reload both `D3` and `D4` serial lanes on high `OUT0`.
    pub fn reload(&mut self, side: MatSide) {
        let (d3, d4) = pack_power_pad_lanes(self.contacts, side);
        self.shift_d3 = d3;
        self.shift_d4 = d4;
        self.shifts_done = 0;
    }

    /// Side-effect-free CPU-visible `D3` (`0x08`) and `D4` (`0x10`) bits.
    #[must_use]
    pub const fn peek_d3_d4(&self, out0_high: bool, side: MatSide) -> u8 {
        let (b3, b4) = if out0_high {
            let (d3, d4) = pack_power_pad_lanes(self.contacts, side);
            (d3 & 0x01, d4 & 0x01)
        } else if self.shifts_done >= 8 {
            (1, 1)
        } else {
            (self.shift_d3 & 0x01, self.shift_d4 & 0x01)
        };
        (b3 << 3) | (b4 << 4)
    }

    /// Advance both `D3` and `D4` serial lanes on `/OE` release while `OUT0` is low.
    pub fn clock(&mut self) {
        self.shift_d3 = (self.shift_d3 >> 1) | 0x80;
        self.shift_d4 = (self.shift_d4 >> 1) | 0x80;
        if self.shifts_done < 8 {
            self.shifts_done += 1;
        }
    }
}

/// Serializable deterministic state of a Famicom Family Trainer mat (`S-NES-IO` note 8).
///
/// Deliberately does NOT implement `Default` (ADR-0007 C6).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FamilyTrainerState {
    /// Live 12-contact bitmask (bit 0 = physical position 1 .. bit 11 = position 12).
    pub contacts: u16,
}

pod_struct!(FamilyTrainerState {
    1 => contacts: u16,
});

impl FamilyTrainerState {
    /// Cold-attached Family Trainer state (all contacts released).
    #[must_use]
    pub const fn cold() -> Self {
        Self { contacts: 0 }
    }

    /// Validate structural invariants.
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] if reserved bits above bit 11 are set.
    pub const fn validate(&self) -> Result<(), StateError> {
        if (self.contacts & !0x0fff) != 0 {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    /// Update the 12-contact live bitmask (bits 0..=11 correspond to positions 1..=12).
    pub fn set_contacts(&mut self, contacts: u16) {
        self.contacts = contacts & 0x0fff;
    }

    /// Immediate parallel `$4017` `D1..D4` column readback for committed `out_latched` and `side`.
    ///
    /// Active-low row selects: `OUT2 == 0` top (1–4), `OUT1 == 0` middle (5–8), `OUT0 == 0` bottom (9–12).
    /// Pressed contacts pull their column bit to `0`; unselected/unpressed columns read `1` (`$1E` idle).
    #[must_use]
    #[allow(
        clippy::cast_possible_truncation,
        reason = "masked to low 4 bits before truncating u16 to u8"
    )]
    pub const fn read_bits(&self, out_latched: u8, side: MatSide) -> u8 {
        let mut active_cols = 0u8;
        if (out_latched & 0x04) == 0 {
            active_cols |= (self.contacts & 0x000f) as u8;
        }
        if (out_latched & 0x02) == 0 {
            active_cols |= ((self.contacts >> 4) & 0x000f) as u8;
        }
        if (out_latched & 0x01) == 0 {
            active_cols |= ((self.contacts >> 8) & 0x000f) as u8;
        }
        let mut pulled = 0u8;
        match side {
            MatSide::SideB => {
                if (active_cols & 0x01) != 0 {
                    pulled |= 0x10;
                }
                if (active_cols & 0x02) != 0 {
                    pulled |= 0x08;
                }
                if (active_cols & 0x04) != 0 {
                    pulled |= 0x04;
                }
                if (active_cols & 0x08) != 0 {
                    pulled |= 0x02;
                }
            }
            MatSide::SideA => {
                if (active_cols & 0x08) != 0 {
                    pulled |= 0x10;
                }
                if (active_cols & 0x04) != 0 {
                    pulled |= 0x08;
                }
                if (active_cols & 0x02) != 0 {
                    pulled |= 0x04;
                }
                if (active_cols & 0x01) != 0 {
                    pulled |= 0x02;
                }
            }
        }
        0x1e & !pulled
    }
}

/// Map a signed accumulated SNES Mouse displacement to its 7-bit magnitude
/// under `sensitivity` (`0`, `1`, or `2`; `S-NES-IO` note 9).
#[must_use]
#[allow(
    clippy::cast_possible_truncation,
    reason = "clamped to <= 7 or <= 127 before converting to usize / u8"
)]
pub const fn snes_mouse_magnitude(delta: i16, sensitivity: u8) -> u8 {
    const SENS1: [u8; 8] = [0, 1, 2, 3, 8, 10, 12, 21];
    const SENS2: [u8; 8] = [0, 1, 4, 9, 12, 20, 24, 28];
    let mag = delta.unsigned_abs();
    match sensitivity {
        1 => {
            let idx = if mag > 7 { 7 } else { mag as usize };
            SENS1[idx]
        }
        2 => {
            let idx = if mag > 7 { 7 } else { mag as usize };
            SENS2[idx]
        }
        _ => {
            if mag > 127 {
                127
            } else {
                mag as u8
            }
        }
    }
}

/// Serializable deterministic state of an SNES Mouse connected via passive adapter (`S-NES-IO` note 9).
///
/// Deliberately does NOT implement `Default` (ADR-0007 C6).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SnesMouseState {
    /// Accumulated horizontal integer displacement (`+X` right, `-X` left).
    pub accum_x: i16,
    /// Accumulated vertical integer displacement (`+Y` down, `-Y` up).
    pub accum_y: i16,
    /// Live mouse button mask: bit 0 = left (`Byte 2 D6`), bit 1 = right (`Byte 2 D7`).
    pub buttons: u8,
    /// Current sensitivity (`0..=2`, starts at `0`, cycles `0 -> 1 -> 2 -> 0` on `/OE` while `OUT0` high).
    pub sensitivity: u8,
    /// Retained direction bits: bit 0 = X left (`dx < 0`), bit 1 = Y up (`dy < 0`).
    pub dir_flags: u8,
    /// 32-bit MSB-first report shift register.
    pub shift: u32,
    /// Number of bits shifted out since the last `OUT0` falling edge (`0..=32`).
    pub shifts_done: u8,
}

pod_struct!(SnesMouseState {
    1 => accum_x: i16,
    2 => accum_y: i16,
    3 => buttons: u8,
    4 => sensitivity: u8,
    5 => dir_flags: u8,
    6 => shift: u32,
    7 => shifts_done: u8,
});

impl SnesMouseState {
    /// Cold-attached SNES Mouse state (sensitivity 0, no motion, idle fill).
    #[must_use]
    pub const fn cold() -> Self {
        Self {
            accum_x: 0,
            accum_y: 0,
            buttons: 0,
            sensitivity: 0,
            dir_flags: 0,
            shift: u32::MAX,
            shifts_done: 32,
        }
    }

    /// Validate structural invariants.
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] on out-of-range sensitivity, flags, or shift count.
    pub const fn validate(&self) -> Result<(), StateError> {
        if (self.buttons & !0x03) != 0
            || self.sensitivity > 2
            || (self.dir_flags & !0x03) != 0
            || self.shifts_done > 32
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    /// Accumulate signed motion (`+dx` right, `+dy` down) and update button levels.
    pub fn add_input(&mut self, dx: i8, dy: i8, buttons: u8) {
        self.accum_x = self.accum_x.saturating_add(i16::from(dx));
        self.accum_y = self.accum_y.saturating_add(i16::from(dy));
        self.buttons = buttons & 0x03;
    }

    /// Latch a 32-bit MSB-first report on the `OUT0` falling edge and consume accumulated motion.
    pub fn latch_report(&mut self) {
        if self.accum_x != 0 {
            if self.accum_x < 0 {
                self.dir_flags |= 0x01;
            } else {
                self.dir_flags &= !0x01;
            }
        }
        if self.accum_y != 0 {
            if self.accum_y < 0 {
                self.dir_flags |= 0x02;
            } else {
                self.dir_flags &= !0x02;
            }
        }
        let mag_x = snes_mouse_magnitude(self.accum_x, self.sensitivity);
        let mag_y = snes_mouse_magnitude(self.accum_y, self.sensitivity);
        self.accum_x = 0;
        self.accum_y = 0;
        let left_bit = (self.dir_flags & 0x01) << 7;
        let up_bit = ((self.dir_flags >> 1) & 0x01) << 7;
        let byte2 = ((self.buttons & 0x03) << 6) | ((self.sensitivity & 0x03) << 4) | 0x01;
        let byte3 = up_bit | (mag_y & 0x7f);
        let byte4 = left_bit | (mag_x & 0x7f);
        self.shift = u32::from_be_bytes([0x00, byte2, byte3, byte4]);
        self.shifts_done = 0;
    }

    /// Current MSB-first serial bit (`0` while `OUT0` is high; `1` after 32 bits when low).
    #[must_use]
    #[allow(
        clippy::cast_possible_truncation,
        reason = "shifted down to 1-bit value before truncating u32 to u8"
    )]
    pub const fn read_bit(&self, out0_high: bool) -> u8 {
        if out0_high {
            0
        } else if self.shifts_done >= 32 {
            1
        } else {
            ((self.shift >> 31) & 0x01) as u8
        }
    }

    /// Handle one selected `/OE` release: cycles sensitivity `0 -> 1 -> 2 -> 0` while `OUT0`
    /// is high, or shifts the 32-bit report while `OUT0` is low.
    pub fn clock(&mut self, out0_high: bool) {
        if out0_high {
            self.sensitivity = if self.sensitivity >= 2 {
                0
            } else {
                self.sensitivity + 1
            };
        } else if self.shifts_done < 32 {
            self.shift = (self.shift << 1) | 0x01;
            self.shifts_done += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use top_bus::av::SourceId;
    use top_state::{Pod, Put};

    fn nes_pixel(color6: u8, emphasis_rgb: u8, blank: bool) -> PixelCode {
        let base = SourceId::NesPpu.pixel_tag();
        if blank {
            PixelCode(base | PixelCode::SOURCE_BLANK)
        } else {
            PixelCode(base | (u32::from(emphasis_rgb & 0x07) << 6) | u32::from(color6 & 0x3f))
        }
    }

    #[test]
    fn zapper_luminance_matches_terminated_ntsc_voltage_anchors() {
        // Hue E/F and black ($0F, $1D, $0D) clip to 0 mV above black.
        assert_eq!(zapper_luminance_mv(0x0f, 0), 0);
        assert_eq!(zapper_luminance_mv(0x1f, 0b111), 0);
        assert_eq!(zapper_luminance_mv(0x0e, 0b101), 0);
        assert_eq!(zapper_luminance_mv(0x1d, 0), 0);
        assert_eq!(zapper_luminance_mv(0x0d, 0), 0);

        // Dark gray ($00), light gray ($10), and white ($20 / $30) hit exact anchors.
        assert_eq!(zapper_luminance_mv(0x00, 0), 304);
        assert_eq!(zapper_luminance_mv(0x10, 0), 528);
        assert_eq!(zapper_luminance_mv(0x20, 0), 788);
        assert_eq!(zapper_luminance_mv(0x30, 0), 788);

        // Dark chromatic row ($01..=$0C) averages (228 + 616) / 2 = 422 -> 110 mV <= 128 mV (dark).
        for hue in 0x01..=0x0c {
            assert_eq!(zapper_luminance_mv(hue, 0), 110);
            assert_eq!(zapper_persistence_dots(zapper_luminance_mv(hue, 0)), 0);
        }

        // Emphasis attenuates 6/12 phases for a single bit, 12/12 for all three bits.
        assert_eq!(zapper_luminance_mv(0x00, 0b001), 246);
        assert_eq!(zapper_luminance_mv(0x00, 0b010), 246);
        assert_eq!(zapper_luminance_mv(0x00, 0b100), 246);
        assert_eq!(zapper_luminance_mv(0x00, 0b111), 188);
        // White ($30) with full emphasis: 896 - 312 = 584 mV (< 788 mV).
        assert_eq!(zapper_luminance_mv(0x30, 0b111), 584);
    }

    #[test]
    fn zapper_persistence_anchors_interpolation_and_profile_scaling() {
        assert_eq!(zapper_persistence_dots(0), 0);
        assert_eq!(zapper_persistence_dots(128), 0);
        assert_eq!(zapper_persistence_dots(304), 19 * 341);
        assert_eq!(zapper_persistence_dots(528), 24 * 341);
        assert_eq!(zapper_persistence_dots(788), 26 * 341);
        assert_eq!(zapper_persistence_dots(1000), 26 * 341);

        // Midpoint between 128 and 304 is 216 -> floor(88 * 6479 / 176) = 3239 dots.
        assert_eq!(zapper_persistence_dots(216), 3239);
        // White $30 scales by dot period (8 NTSC, 10 PAL/Dendy).
        let white = nes_pixel(0x30, 0, false);
        assert_eq!(
            zapper_pixel_persistence_ticks(white, NesTimingProfile::Ntsc),
            26 * 341 * 8
        );
        assert_eq!(
            zapper_pixel_persistence_ticks(white, NesTimingProfile::Pal),
            26 * 341 * 10
        );
        assert_eq!(
            zapper_pixel_persistence_ticks(white, NesTimingProfile::Dendy),
            26 * 341 * 10
        );
        // Timed blanking always returns 0.
        assert_eq!(
            zapper_pixel_persistence_ticks(nes_pixel(0x30, 0, true), NesTimingProfile::Ntsc),
            0
        );
    }

    #[test]
    fn zapper_trigger_release_ticks_rounds_up_100ms() {
        // NTSC: ceil(472_500_000 / 110) = 4_295_455.
        assert_eq!(
            zapper_trigger_release_ticks(NesTimingProfile::Ntsc),
            4_295_455
        );
        // PAL & Dendy: ceil(53_203_425 / 10) = 5_320_343.
        assert_eq!(
            zapper_trigger_release_ticks(NesTimingProfile::Pal),
            5_320_343
        );
        assert_eq!(
            zapper_trigger_release_ticks(NesTimingProfile::Dendy),
            5_320_343
        );
    }

    #[test]
    fn zapper_trigger_half_full_disarm_rearm_and_direct_full() {
        let timing = NesTimingProfile::Ntsc;
        let tail = zapper_trigger_release_ticks(timing);
        let mut z = ZapperState::cold();
        assert_eq!(z.d3_d4_bits(), 0x08); // dark, trigger released

        // Half pull while armed asserts D4 indefinitely.
        z.set_trigger(ZapperTrigger::Half, 1000, timing);
        assert!(z.trigger_asserted());
        assert_eq!(z.trigger_clear_at, NEVER);
        assert_eq!(z.d3_d4_bits(), 0x18);

        // Full pull starts 100 ms RC release tail and disarms until Released.
        z.set_trigger(ZapperTrigger::Full, 2000, timing);
        assert!(z.trigger_asserted());
        assert_eq!(z.trigger_clear_at, 2000 + tail);
        z.expire(2000 + tail - 1);
        assert!(z.trigger_asserted());
        z.expire(2000 + tail);
        assert!(!z.trigger_asserted());
        assert_eq!(z.trigger_clear_at, NEVER);

        // Returning from Full -> Half while disarmed must NOT re-assert.
        z.set_trigger(ZapperTrigger::Half, 2000 + tail + 10, timing);
        assert!(!z.trigger_asserted());

        // Returning to Released re-arms; next Half asserts again.
        z.set_trigger(ZapperTrigger::Released, 2000 + tail + 20, timing);
        assert!(!z.trigger_asserted());
        z.set_trigger(ZapperTrigger::Half, 2000 + tail + 30, timing);
        assert!(z.trigger_asserted());

        // Binary host release starts tail, and a new armed Half replaces the pending clear.
        z.set_trigger(ZapperTrigger::Released, 2000 + tail + 40, timing);
        assert_eq!(z.trigger_clear_at, 2000 + tail + 40 + tail);
        z.set_trigger(ZapperTrigger::Half, 2000 + tail + 50, timing);
        assert!(z.trigger_asserted());
        assert_eq!(z.trigger_clear_at, NEVER);

        // Direct Released -> Full asserts and starts release deadline on the same tick.
        let mut direct = ZapperState::cold();
        direct.set_trigger(ZapperTrigger::Full, 500, timing);
        assert!(direct.trigger_asserted());
        assert_eq!(direct.trigger_clear_at, 500 + tail);
        assert!(!direct.trigger_armed);
        direct.expire(500 + tail);
        assert!(!direct.trigger_asserted());
    }

    #[test]
    fn zapper_optical_pulse_extension_expiry_and_offscreen_clear() {
        let timing = NesTimingProfile::Ntsc;
        let mut z = ZapperState::cold();
        z.set_aim(100, 50, false);

        // Bright pixel at aimed coordinate starts optical pulse.
        z.observe_pixel(100, 50, nes_pixel(0x30, 0, false), 1000, timing);
        let expected_end = 1000 + 26 * 341 * 8;
        assert_eq!(z.light_until, expected_end);
        assert!(z.light_detected());
        assert_eq!(z.d3_d4_bits(), 0x00);

        // Moving aim on-screen preserves existing pulse; off-screen clears it immediately.
        z.set_aim(120, 60, false);
        assert_eq!(z.light_until, expected_end);
        z.expire(expected_end - 1);
        assert!(z.light_detected());
        z.set_aim(0, 0, true);
        assert!(!z.light_detected());
        assert_eq!(z.light_until, 0);
        assert_eq!(z.d3_d4_bits(), 0x08);
    }

    #[test]
    fn zapper_state_pod_round_trip_and_validation() {
        struct Buf([u8; 64], usize);
        impl Put for Buf {
            fn put(&mut self, bytes: &[u8]) {
                self.0[self.1..self.1 + bytes.len()].copy_from_slice(bytes);
                self.1 += bytes.len();
            }
        }
        let mut z = ZapperState::cold();
        z.set_aim(80, 120, false);
        z.observe_pixel(
            80,
            120,
            nes_pixel(0x10, 0, false),
            500,
            NesTimingProfile::Ntsc,
        );
        z.set_trigger(ZapperTrigger::Full, 600, NesTimingProfile::Ntsc);
        z.validate_cut(600).unwrap();

        let mut buf = Buf([0; 64], 0);
        z.put(&mut buf);
        let mut reader = &buf.0[..buf.1];
        let mut decoded = ZapperState::cold();
        decoded.get(&mut reader).unwrap();
        assert!(reader.is_empty());
        assert_eq!(decoded, z);

        // Expired deadline at cut is rejected.
        assert_eq!(
            z.validate_cut(z.light_until),
            Err(StateError::InvalidScalar)
        );
    }

    fn pod_round_trip<T: Pod + Eq + core::fmt::Debug>(value: T, mut decoded: T) {
        struct Buf([u8; 128], usize);
        impl Put for Buf {
            fn put(&mut self, bytes: &[u8]) {
                self.0[self.1..self.1 + bytes.len()].copy_from_slice(bytes);
                self.1 += bytes.len();
            }
        }
        let mut buf = Buf([0; 128], 0);
        value.put(&mut buf);
        let mut reader = &buf.0[..buf.1];
        decoded.get(&mut reader).unwrap();
        assert!(reader.is_empty());
        assert_eq!(decoded, value);
    }

    #[test]
    fn four_score_4p_2p_signatures_mode_latch_and_turbo_gate() {
        let ntsc = NesTimingProfile::Ntsc;
        let pal = NesTimingProfile::Pal;
        let half_ntsc = four_score_turbo_half_period_ticks(ntsc);
        // 178,684 NTSC PPU dots * 8 ticks/dot = 1,429,472 ticks.
        assert_eq!(half_ntsc, 178_684 * 8);
        assert!(four_score_turbo_half_period_ticks(pal) > half_ntsc);

        let mut fs = FourScoreState::cold_at(1_000);
        fs.set_pad(0, 0b1010_0101); // socket 1
        fs.set_pad(1, 0b0101_1010); // socket 2
        fs.set_pad(2, 0b1100_0011); // socket 3
        fs.set_pad(3, 0b0011_1100); // socket 4
        fs.on_out0_high();

        // 4P stream: 8 bits socket 1/2, 8 bits socket 3/4, 8-bit signature, then 1s.
        let read_26 = |state: &mut FourScoreState, port: usize, at: u64| {
            let mut bits = [0u8; 26];
            for slot in &mut bits {
                *slot = state.peek_bit(port, false, at, ntsc);
                state.clock(port);
            }
            bits
        };
        let p0 = read_26(&mut fs, 0, 1_000);
        let p1 = read_26(&mut fs, 1, 1_000);
        // $4016 signature 00010000 MSB-first -> bit 19 == 1.
        assert_eq!(&p0[16..24], &[0, 0, 0, 1, 0, 0, 0, 0]);
        assert_eq!(&p0[24..26], &[1, 1]);
        // $4017 signature 00100000 MSB-first -> bit 18 == 1.
        assert_eq!(&p1[16..24], &[0, 0, 1, 0, 0, 0, 0, 0]);
        assert_eq!(&p1[24..26], &[1, 1]);
        // Socket 1 & 3 bits LSB-first.
        for bit in 0..8usize {
            assert_eq!(p0[bit], (0b1010_0101 >> bit) & 1);
            assert_eq!(p0[8 + bit], (0b1100_0011 >> bit) & 1);
            assert_eq!(p1[bit], (0b0101_1010 >> bit) & 1);
            assert_eq!(p1[8 + bit], (0b0011_1100 >> bit) & 1);
        }

        // Turbo A/B suppression toggles every half-period and preserves phase across mode switch.
        fs.set_pad(0, 0x03); // A + B
        fs.set_pad(2, 0x03);
        fs.configure(MultitapMode::TwoPlayer, true, true, false);
        // Mode switch is pending until next OUT0 high.
        assert_eq!(fs.mode, MultitapMode::FourPlayer);
        fs.on_out0_high();
        assert_eq!(fs.mode, MultitapMode::TwoPlayer);
        assert_eq!(fs.pos, [0, 0]);

        // Enabled half-period: A/B read 1. Suppressed half-period: pos 0/1 & pos 32/33 read 0.
        let suppressed_at = 1_000 + half_ntsc;
        assert!(!fs.turbo_suppressed(1_000 + half_ntsc - 1, ntsc));
        assert!(fs.turbo_suppressed(suppressed_at, ntsc));
        assert!(!fs.turbo_suppressed(1_000 + 2 * half_ntsc, ntsc));
        for read_idx in 0..36usize {
            let bit = fs.peek_bit(0, false, suppressed_at, ntsc);
            let expected = match read_idx {
                0..=7 | 32 | 33 => 0,
                _ => 1,
            };
            assert_eq!(bit, expected, "2P suppressed read_idx={read_idx}");
            fs.clock(0);
        }

        // Mode change while OUT0 already high latches immediately.
        fs.configure(MultitapMode::FourPlayer, false, true, true);
        assert_eq!(fs.mode, MultitapMode::FourPlayer);
        assert_eq!(fs.pos, [0, 0]);
        fs.validate_cut(suppressed_at).unwrap();
        pod_round_trip(fs, FourScoreState::cold());
    }

    #[test]
    fn hori_4_players_signatures_2p_mode_and_pod() {
        let mut hori = Hori4PlayersState::cold();
        hori.set_pad(0, 0x91);
        hori.set_pad(1, 0x62);
        hori.set_pad(2, 0x3c);
        hori.set_pad(3, 0xc3);
        hori.on_out0_high();

        let mut s0 = [0u8; 25];
        let mut s1 = [0u8; 25];
        for i in 0..25usize {
            s0[i] = hori.peek_bit(0, false);
            hori.clock(0);
            s1[i] = hori.peek_bit(1, false);
            hori.clock(1);
        }
        // Hori swaps Four Score's signatures: $4016 D1 = 00100000, $4017 D1 = 00010000.
        assert_eq!(&s0[16..24], &[0, 0, 1, 0, 0, 0, 0, 0]);
        assert_eq!(&s1[16..24], &[0, 0, 0, 1, 0, 0, 0, 0]);
        assert_eq!(s0[24], 1);
        assert_eq!(s1[24], 1);

        hori.set_mode(MultitapMode::TwoPlayer, true);
        assert_eq!(hori.mode, MultitapMode::TwoPlayer);
        for i in 0..10usize {
            let expected = if i < 8 { (0x91 >> i) & 1 } else { 1 };
            assert_eq!(hori.peek_bit(0, false), expected);
            hori.clock(0);
        }
        hori.validate().unwrap();
        pod_round_trip(hori, Hori4PlayersState::cold());
    }

    #[test]
    fn vaus_clamping_complemented_serial_shift_and_pod() {
        let mut vaus = VausState::cold();
        vaus.set_input(0x10, true);
        assert_eq!(vaus.position, VAUS_MIN_POS);
        assert!(vaus.fire);
        vaus.set_input(0xff, false);
        assert_eq!(vaus.position, VAUS_MAX_POS);

        vaus.set_input(0xa5, true);
        vaus.latch_on_out0_fall();
        let expected = !0xa5u8; // 0x5A MSB-first
        let mut got = 0u8;
        for _ in 0..8 {
            got = (got << 1) | vaus.serial_bit();
            vaus.clock();
        }
        assert_eq!(got, expected);
        // Reads 9+ return 1.
        assert_eq!(vaus.serial_bit(), 1);
        vaus.clock();
        assert_eq!(vaus.serial_bit(), 1);
        vaus.validate().unwrap();
        pod_round_trip(vaus, VausState::cold());
    }

    #[test]
    fn power_pad_side_b_and_side_a_exact_tables_and_pod() {
        // Side B tables: D3=[2,1,5,9,6,10,11,7], D4=[4,3,12,8,-,-,-,-] (1-based positions).
        let side_b_d3 = [2u16, 1, 5, 9, 6, 10, 11, 7];
        let side_b_d4 = [4u16, 3, 12, 8];
        for pos in 1..=12u16 {
            let mut pad = PowerPadState::cold();
            pad.set_contacts(1u16 << (pos - 1));
            pad.reload(MatSide::SideB);
            for read in 0..10usize {
                let bits = pad.peek_d3_d4(false, MatSide::SideB);
                let exp_d3 = u8::from(read >= 8 || side_b_d3[read] == pos);
                let exp_d4 = u8::from(read >= 4 || side_b_d4[read] == pos);
                assert_eq!(
                    bits,
                    (exp_d3 << 3) | (exp_d4 << 4),
                    "Side B pos={pos} read={read}"
                );
                pad.clock();
            }
        }

        // Side A tables: D3=[3,4,8,12,7,11,10,6], D4=[1,2,9,5,-,-,-,-].
        let mat_a_d3 = [3u16, 4, 8, 12, 7, 11, 10, 6];
        let mat_a_d4 = [1u16, 2, 9, 5];
        for pos in 1..=12u16 {
            let mut pad = PowerPadState::cold();
            pad.set_contacts(1u16 << (pos - 1));
            pad.reload(MatSide::SideA);
            for read in 0..10usize {
                let bits = pad.peek_d3_d4(false, MatSide::SideA);
                let exp_d3 = u8::from(read >= 8 || mat_a_d3[read] == pos);
                let exp_d4 = u8::from(read >= 4 || mat_a_d4[read] == pos);
                assert_eq!(
                    bits,
                    (exp_d3 << 3) | (exp_d4 << 4),
                    "Side A pos={pos} read={read}"
                );
                pad.clock();
            }
        }

        let mut pad = PowerPadState::cold();
        pad.set_contacts(0x05a5);
        pad.reload(MatSide::SideB);
        pad.validate().unwrap();
        pod_round_trip(pad, PowerPadState::cold());
    }

    #[test]
    fn family_trainer_side_b_and_side_a_exact_tables_and_pod() {
        let mut trainer = FamilyTrainerState::cold();
        // No row selected (OUT2=OUT1=OUT0=1 -> 0x07) yields $1E.
        trainer.set_contacts(0x0fff);
        assert_eq!(trainer.read_bits(0x07, MatSide::SideB), 0x1e);
        assert_eq!(trainer.read_bits(0x07, MatSide::SideA), 0x1e);

        let row_out = [0x03u8, 0x05u8, 0x06u8]; // OUT2=0, OUT1=0, OUT0=0
        let side_b_cols = [0x10u8, 0x08, 0x04, 0x02];
        let flipped_cols = [0x02u8, 0x04, 0x08, 0x10];
        for (row, &out_bits) in row_out.iter().enumerate() {
            for col in 0..4usize {
                let bit = row * 4 + col;
                trainer.set_contacts(1u16 << bit);
                assert_eq!(
                    trainer.read_bits(out_bits, MatSide::SideB),
                    0x1e & !side_b_cols[col]
                );
                assert_eq!(
                    trainer.read_bits(out_bits, MatSide::SideA),
                    0x1e & !flipped_cols[col]
                );
            }
        }
        // Multiple selected rows OR their pulled columns together.
        trainer.set_contacts((1 << 0) | (1 << 7)); // pos 1 (top col 0) + pos 8 (mid col 3)
        assert_eq!(
            trainer.read_bits(0x01, MatSide::SideB),
            0x1e & !(0x10 | 0x02)
        );
        trainer.validate().unwrap();
        pod_round_trip(trainer, FamilyTrainerState::cold());
    }

    #[test]
    fn mic_input_mode_cadence_and_direct_threshold() {
        assert!(!MicInputMode::Silent.active(0));
        assert!(!MicInputMode::Silent.active(3));
        for frame in 0..9u64 {
            assert_eq!(MicInputMode::PushToTalk.active(frame), frame % 3 == 0);
            assert!(MicInputMode::DirectHigh.active(frame));
        }
    }

    #[test]
    fn snes_mouse_report_sensitivity_tables_saturation_and_pod() {
        assert_eq!(snes_mouse_magnitude(0, 0), 0);
        assert_eq!(snes_mouse_magnitude(-200, 0), 127);
        let exp1 = [0u8, 1, 2, 3, 8, 10, 12, 21, 21];
        let exp2 = [0u8, 1, 4, 9, 12, 20, 24, 28, 28];
        for d in 0..=8u8 {
            assert_eq!(snes_mouse_magnitude(i16::from(d), 1), exp1[usize::from(d)]);
            assert_eq!(snes_mouse_magnitude(-i16::from(d), 2), exp2[usize::from(d)]);
        }

        let mut mouse = SnesMouseState::cold();
        assert_eq!(mouse.sensitivity, 0);
        // Clock while OUT0 high cycles sensitivity 0 -> 1 -> 2 -> 0 while line stays 0.
        assert_eq!(mouse.read_bit(true), 0);
        mouse.clock(true);
        assert_eq!(mouse.sensitivity, 1);
        mouse.clock(true);
        assert_eq!(mouse.sensitivity, 2);
        mouse.clock(true);
        assert_eq!(mouse.sensitivity, 0);
        mouse.clock(true);
        assert_eq!(mouse.sensitivity, 1);

        // Accumulate motion: dx = -5 (left, sens 1 -> 10), dy = -4 (up, sens 1 -> 8), right+left buttons.
        mouse.add_input(-3, -2, 0x03);
        mouse.add_input(-2, -2, 0x03);
        mouse.latch_report();
        assert_eq!((mouse.accum_x, mouse.accum_y), (0, 0));

        let read_u32 = |m: &mut SnesMouseState| {
            let mut word = 0u32;
            for _ in 0..32 {
                word = (word << 1) | u32::from(m.read_bit(false));
                m.clock(false);
            }
            word
        };
        let word = read_u32(&mut mouse);
        assert_eq!(
            word.to_be_bytes(),
            [0x00, 0b1101_0001, 0x80 | 0x08, 0x80 | 0x0a]
        );
        // After 32 bits, line reads 1.
        assert_eq!(mouse.read_bit(false), 1);

        // Next latch with zero motion preserves previous direction flags (left=1, up=1).
        mouse.latch_report();
        assert_eq!(
            read_u32(&mut mouse).to_be_bytes(),
            [0x00, 0b1101_0001, 0x80, 0x80]
        );

        mouse.validate().unwrap();
        pod_round_trip(mouse, SnesMouseState::cold());
    }
}
