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
//!    host trigger, with no RC timing. For the TopEmu trigger model, accept
//!    timestamped released, half and full positions. Arm on release and
//!    assert at an armed half pull. Leaving half starts a clear deadline
//!    at 100 emulated ms, rounded up to a domain tick. Full pull disarms
//!    until release. A new armed half pull replaces a pending clear. For
//!    a binary host binding, down supplies half and up supplies release.
//!    An input reporting a direct released-to-full pull supplies the
//!    half-pull assertion and starts its release deadline on that tick.
//!    Reads and strobes leave the latch and deadline alone.
//!    \[4]\[5]\[7]\[8]\[9] (documented polarity, consensus for the
//!    Boolean reference approximation, TopEmu policy for the position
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
//!    (TopEmu policy).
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
//!    acquisition. Keep the optical deadline independent of D4. NESdev
//!    reports about 19, 24 and 26 scanlines for dark gray, light gray and
//!    white. The anchor voltages and pulse policy are modelling choices.
//!    Mesen2 uses a fixed lookback of up to 20 lines and default-palette
//!    RGB sum at least 85 (the brightness lookup masks off emphasis).
//!    ares counts bright pixels over a 17×17 neighbourhood with a window
//!    under 18 lines, using a distinct brightness test. Neither models
//!    luminance-dependent persistence. \[5]\[7]\[8]\[9]\[10]\[11]
//!    (published test observations, TopEmu optical approximation, U-1170).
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
//!    2P behavior and approximate turbo cadence, TopEmu phase policy,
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
//!    (documented routes, TopEmu attachment policy).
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
//!    have no mic. The default TopEmu host input is push-to-talk, silent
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
//!    TopEmu host policy).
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
//!    single-source (Mesen2) clamp and mapping, TopEmu consumption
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
//!     \[1]\[2]\[3]\[4]\[6]\[12]\[20] (documented wiring and TopEmu policy).
//!
//!     Accept a live topology request only for a valid exposed
//!     connector and a fully compatible route. Queue it for the first
//!     exclusive frame cut that has not been executed. At that cut
//!     (VBlank line 241 dot 1 for NTSC/PAL, 291 dot 1 for Dendy), the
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
//!     \[1]\[2] (TopEmu cut and attachment policy).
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
//! \[1] TopEmu, S-NES-SYS, `crates/top-core/src/nes/mod.rs:103-152`
//! (controller wiring, masks and hot-plug), `crates/top-core/src/nes/mod.rs:154-163`
//! (arbiter), `crates/top-core/src/nes/mod.rs:215-282` (DMA read effects).
//!
//! \[2] TopEmu, ADR-0029, `docs/adr/0029-nes-family.md:47-60` (profiles),
//! `docs/adr/0029-nes-family.md:206-213` (tie order),
//! `docs/adr/0029-nes-family.md:232` (cut), and
//! `docs/adr/0029-nes-family.md:357` (host-event recording).
//!
//! \[3] NESdev, [Controller Reading](https://www.nesdev.org/wiki/Controller_Reading)
//! and [Input devices](https://www.nesdev.org/wiki/Input_devices).
//!
//! \[4] NESdev, [Controller port pinout](https://www.nesdev.org/wiki/Controller_port_pinout),
//! [7-pin jack numbering](https://www.nesdev.org/wiki/FamicomBox#Joypad_port_2_(FP-3)),
//! and [Expansion port](https://www.nesdev.org/wiki/Expansion_port).
//!
//! \[5] NESdev, [Zapper](https://www.nesdev.org/wiki/Zapper) and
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
//! \[8] NESdev, [Zapper test ROMs](https://forums.nesdev.org/viewtopic.php?t=13021)
//! and [NTSC video, terminated measurements](https://www.nesdev.org/wiki/NTSC_video#Terminated_measurement).
//!
//! \[9] ares at `f14ca4059b788e1f8e57ccafa98d70b0bdfcb558`,
//! `ares/fc/controller/controller.cpp:4-8`,
//! `ares/fc/controller/zapper/zapper.cpp:17-80`,
//! `ares/fc/cpu/memory.cpp:30-55`, `ares/fc/system/controls.cpp:1-8`.
//! The pinned FC controller module has gamepad and Zapper for comparison.
//!
//! \[10] TopEmu, `crates/top-io/src/gun.rs:235-272` and
//! `crates/top-io/src/gun.rs:307-357` (aim, raster acquisition and deadlines),
//! `crates/top-ppu/src/lib.rs:446-478` (canonical driven pixels and blanking),
//! `docs/adr/0029-nes-family.md:238-245` (palette and emphasis tokens).
//!
//! \[11] NESdev, [Colour emphasis](https://www.nesdev.org/wiki/Colour_emphasis)
//! and [Emulator tests, input tests](https://www.nesdev.org/wiki/Emulator_tests#Input_Tests)
//! (Zap Ruder, allpads, Vaus and DMA test descriptions).
//!
//! \[12] NESdev, [Four player adapters](https://www.nesdev.org/wiki/Four_player_adapters)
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
//! \[15] NESdev, [Nestech, Paddles](https://www.nesdev.org/wiki/Nestech.txt#Paddles),
//! [Vaus adjustment and teardown](https://forums.nesdev.org/viewtopic.php?t=14032),
//! [Vaus Test](https://forums.nesdev.org/viewtopic.php?t=10662) and
//! [Arkanoid controller range discussion](https://www.nesdev.org/wiki/Talk:Arkanoid_controller).
//!
//! \[16] NESdev, [Power Pad and Family Trainer Mat](https://www.nesdev.org/wiki/Power_Pad).
//!
//! \[17] Mesen2 at the revision in \[6], `Core/NES/Input/PowerPad.h:21-49`,
//! `Core/NES/Input/PowerPad.h:58-82`, and `Core/NES/Input/FamilyMatTrainer.h:18-45`.
//!
//! \[18] Mesen2 at the revision in \[6], `Core/NES/Input/NesController.h:56-58`,
//! `Core/NES/Input/NesController.h:82-86` and `Core/NES/Input/NesController.h:102-120`.
//!
//! \[19] NESdev, [Famicom microphone test](https://forums.nesdev.org/viewtopic.php?t=18314)
//! and [Famicom microphone threshold and strobe discussion](https://forums.nesdev.org/viewtopic.php?t=19943).
//!
//! \[20] NESdev, [Super NES Mouse](https://www.nesdev.org/wiki/Super_NES_Mouse)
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
//! SNES Mouse adapter. Zero vendor-source exposure. Hand off this
//! specification and its unknowns to an independent Stage 2 implementer.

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
}

pod_enum!(NesPortDevice: u8 { Unplugged = 0, StandardPad = 1, Zapper = 2 });

impl NesPortDevice {
    /// Decode a wire discriminant into a port device.
    #[must_use]
    pub const fn from_u8(raw: u8) -> Option<Self> {
        match raw {
            0 => Some(Self::Unplugged),
            1 => Some(Self::StandardPad),
            2 => Some(Self::Zapper),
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
}

pod_enum!(NesExpansionDevice: u8 { Unplugged = 0, Zapper = 1 });

impl NesExpansionDevice {
    /// Decode a wire discriminant into an expansion device.
    #[must_use]
    pub const fn from_u8(raw: u8) -> Option<Self> {
        match raw {
            0 => Some(Self::Unplugged),
            1 => Some(Self::Zapper),
            _ => None,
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
    (((num as u128) + denom - 1) / denom) as u64
}

const fn zapper_deadline(at: u64, delta: u64) -> u64 {
    let end = at.saturating_add(delta);
    if end >= NEVER { NEVER - 1 } else { end }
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
}
