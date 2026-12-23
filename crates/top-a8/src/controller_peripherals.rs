// SPDX-License-Identifier: MPL-2.0
//! Atari 8-bit computer controller peripherals
//!
//! **Used in** — Atari 400/800, XL, XE and XEGS controller jacks. ADR-0039
//! §3 assigns the jack and its kernel-free attachments to this crate.
//!
//! ## Overview and port map
//!
//! Values below are electrical readback levels (1 = high). For a zero-based
//! jack index `j`, pins 1–4 are the low-to-high bits of its four-bit PIA
//! nibble, pin 6 reaches GTIA `TRIGj`, pin 9 reaches POT(2j) (A), and pin 5
//! reaches POT(2j+1) (B). Pins 7 and 8 supply +5 V and ground. An unused
//! digital contact reads high, and an unused POT contact is open. Timed
//! counts below refer to nominal slow POT scans after POTGO, with chip
//! integration and readback owned by POKEY. [1][2]
//!
//! Motion vectors use positive X right and positive Y down. A tick in a
//! motion or pulse interval is one Atari CPU cycle (two color clocks).
//! The synthetic motion scale is expressed in encoder steps, so host
//! sensitivity and physical resolution do not enter a replay vector.
//!
//! ## Behaviour and quirks
//!
//! ### 1. Atari CX22/CX80 Trak-Ball
//!
//! - **Modes (official for CX22; single-source for CX80 revisions).**
//!   Early CX22 units offer joystick mode only. Dual-mode CX22 and early
//!   CX80 units offer joystick and native trackball modes. A reported
//!   later CX80 variant substitutes ST-compatible quadrature for native
//!   trackball mode. Use the existing digital joystick interface for JS
//!   readback and the ST profile below for ST-compatible readback. The
//!   native profile here represents the common CX22-style TB mode.
//!   The hardware's JS mode gates active-low direction outputs with
//!   motion; its speed-dependent pulse shaping is open (U-3375).
//!   [3][4]
//! - **Native pins and direction (consensus).** Pin 1 is X direction
//!   (high right, low left), pin 2 is X clock, pin 3 is Y direction
//!   (high down, low up), pin 4 is Y clock. The two fire buttons share
//!   pin 6 and either pulls it low. Pins 5 and 9 are unused.
//!   The clock alternates on each step in either direction. A direction
//!   changes with that axis's first step after reversal. At rest both
//!   clock and direction retain their last values. The native interface
//!   exports clock and direction from its optical encoder, whereas the
//!   mouse profiles export both quadrature phases. [4][5][6][7]
//! - **Scale and deadlines (single-source, Altirra).** Start with PIA
//!   nibble `F` and TRIG high. The first update falls 32 cycles after
//!   attachment; subsequent updates are 7 cycles apart even while
//!   stopped. Each update drains at most one pending encoder step per
//!   axis, together if both are pending. One full unit of reference
//!   normalized impulse adds 32 steps; fractions accumulate. Physical
//!   step distance and speed limit are open (U-3375). Atari800 instead
//!   spreads a packet over scanline intervals based on its size. [7][8]
//! - **Vectors.** From attach at cycle 0, queue X=+2 and Y=−2 before
//!   cycle 32. Nibbles at cycles 31/32/39/46 are `F/1/B/B`.
//!   Queue X=−1 and Y=+1 before cycle 53. Expect `4` at 53, held
//!   at 60. Compare a continuous run with restore at 35, preserving the
//!   next deadline, pending displacement and last output levels.
//!
//! ### 2. Atari ST mouse
//!
//! - **Pins (single-source, Altirra for phase labels; corroborated for
//!   button contacts).** Pins 1/2/3/4 carry XB/XA/YA/YB.
//!   Pin 6 is the left button (low pressed, high released). The right
//!   button grounds pin 9 when pressed, which lacks the charge path
//!   needed for physical 8-bit POT button readback. Pin 5 is unused on
//!   the standard two-button mouse. The Altirra compatibility profile
//!   exposes the right button via POT A at nominal pressed/released
//!   counts 1/228. Unchanged buttons on attachment leave the POT open.
//!   [1, pp. 161–162][5][7][9]
//! - **Phase order and settling (single-source, Altirra).** Reset to
//!   nibble `F`. +X reads `F D C E F`, +Y reads `F 7 3 B F` with
//!   the other axis at reset. −X reads `F E C D F`, −Y reads
//!   `F B 3 7 F`. These are successive contact levels, so idle
//!   holds the last phase. For motion on both axes, combine their
//!   disjoint pairs. The manual's phase illustrations describe the
//!   quadrature relationship; these vectors use Altirra's actual PIA
//!   readback, including the output inversion. [1, p. 161][7]
//! - **Scale and timing (single-source, Altirra; also used by Amiga).**
//!   A four-edge cycle covers four encoder steps; one full reference
//!   normalized impulse advances the target by 32 steps. Each axis
//!   has its own pending edge deadline and fractional target. For
//!   whole-step fixtures with a nonzero remaining distance `d`, the
//!   next edge is due in `clamp(floor(256 / abs(d)), 1, 256)` cycles.
//!   Each deadline advances one step toward the target, then the
//!   rate is recalculated from the remaining distance. New motion
//!   leaves an already scheduled deadline in place. The reference
//!   measures the distance in Q16, tests the high word of the signed
//!   current-minus-target difference for scheduling, and selects the
//!   step from the target's integer floor. Thus substep offsets can
//!   cause no-op deadlines. Atari800 uses scanline-spaced updates.
//!   Mechanical scale and speed limits are open (U-3375). [7][8]
//! - **Vectors.** From reset, queue X=+4 and Y=−1 at cycle 0.
//!   X edges occur at 64, 149, 277, 533. Y steps at 256. At those
//!   times in chronological order the nibbles are `D C 8 A B`.
//!   Restore at cycle 150 and compare through 534. For a fast packet
//!   X=+300 from reset, the first two edges fall at cycles 1 and 2.
//!
//! ### 3. Commodore Amiga mouse
//!
//! - **Pins and buttons (single-source, Altirra for compatibility;
//!   corroborated for contacts).** Pins 1/2/3/4 carry YA/XA/YB/XB.
//!   Left pulls pin 6 low. Right pulls pin 9 low. A middle button, on
//!   hardware fitted with one, pulls pin 5 low. Physical A8 POT
//!   inputs cannot charge from these button closures. Use the same
//!   exposed right-button POT A compatibility signal as the ST mouse.
//!   Altirra has no third-button POT B override; Atari800 models one
//!   with a low count. [1, pp. 161–162][5][7][8][9]
//! - **Idle, scale and rate (single-source, Altirra).** The ST
//!   scheduling and scale rules apply, with Amiga pin placement.
//!   Starting at `F`, +X reads `F D 5 7 F`, +Y reads
//!   `F E A B F`, −X reads `F 7 5 D F`, and −Y reads
//!   `F B A E F`. A stopped axis holds both phases. [7]
//! - **Vectors.** With the same X=+4 and Y=−1 packet and deadlines
//!   as the ST vector, expect `D 5 1 3 B` in chronological order.
//!   Toggle left during motion and verify TRIG changes independently
//!   of the PIA nibble. Restore after the Y edge and compare the
//!   remaining X edges.
//!
//! ### 4. Atari CX85 numerical keypad
//!
//! - **Contacts (official).** Pins 1–4 carry code bits 0–3 in
//!   electrical readback order. Pin 5 (POT B) carries the extension
//!   bit, driven high for short count and low for timeout. Pin 6 is
//!   active-low data ready. Pin 9 is unused. PIA and POT data persist
//!   after release. Atari documents up to 150 µs between ready and
//!   valid BPOT readback due to the computer's RC circuit. Software
//!   obtains the extension bit by inverting the channel's ALLPOT bit
//!   after settling. The compatibility profile changes the drive
//!   with data ready and leaves conversion timing to POKEY.
//!   \[1, pp. 165–166]\[10, pp. 3–5]
//! - **Codes (official; consensus for the nominal POT values).**
//!   The hex column is the five-bit software code, using bit 4 = 1
//!   for a short POT B count. The low digit is the raw PIA nibble.
//!   A set extension bit gives count 1; a clear bit gives 228.
//!
//!   | Key | Code | Key | Code | Key | Code |
//!   |---|---:|---|---:|---|---:|
//!   | 0 | 1C | 1 | 19 | 2 | 1A |
//!   | 3 | 1B | 4 | 11 | 5 | 12 |
//!   | 6 | 13 | 7 | 15 | 8 | 16 |
//!   | 9 | 17 | . | 1D | − | 1F |
//!   | +/Enter | 1E | F1 Escape | 0C | F2 No | 14 |
//!   | F3 Delete | 10 | F4 Yes | 18 | | |
//!
//!   [1, pp. 165–166][7][8][10][11]
//! - **Idle and rollover.** The Altirra contract at attach is nibble
//!   `F`, POT B open, ready high. Each press replaces the presented
//!   code and asserts ready. Any release deasserts ready and leaves
//!   both data outputs holding the most recent code. Atari's encoder
//!   has first-key priority and drops ready between the first release
//!   and reacquisition of a still-held key. The manual reports that
//!   reacquisition is not always observed. Adopt Altirra's event
//!   behavior for compatibility; characterize physical debounce and
//!   rollover at U-3376. (Single-source for adopted behavior; official
//!   for encoder priority.) [1, pp. 165–166][7][9][10]
//! - **Vectors.** Press 0: nibble `C`, POT B 1, ready low. Release:
//!   same data and ready high. Press Escape: `C/228/low`.
//!   While holding Escape, press Yes: `8/1/low`. Release Escape:
//!   `8/1/high` under the compatibility profile. Scan POT afresh
//!   after each change before comparing its latched readback.
//!
//! ### 5. Koala Technologies `KoalaPad`
//!
//! - **Contacts (single-source, Atari `KoalaPad` book and emulator
//!   corroboration for the physical axes and two tablet buttons).**
//!   X is pin 9/POT A; Y is pin 5/POT B. Left and right tablet buttons
//!   pull pins 3 and 4 low independently. Surface contact is detected
//!   by the POT pair. A passive stylus or a finger produces the same
//!   position signals. Altirra shares a tablet model with the CX77
//!   and also accepts an optional active-low stylus button on pin 1;
//!   the physical `KoalaPad` described in the book has two buttons.
//!   Keep surface contact and button changes independent. [2][7][8][12]
//! - **Transfer and pen up.** In the physical book's convention,
//!   counts are high toward the top and left, near zero toward the
//!   bottom and right, and in the mid-220s or higher with no touch.
//!   Altirra and Atari800 instead increase X to the right and Y
//!   downward for their mapped positive axes. The Altirra compatibility
//!   profile uses a linear calibrated count `round(228 × u)`, where
//!   `u` is the normalized reference axis clamped to 0..1, with ties
//!   rounded upward. The reference adds half a count before truncating,
//!   so a normalized axis input of 1/8 gives 29.
//!   Pen-up requests the minimum drive on both POT inputs (slow
//!   readback 1). The reference retains the last raw coordinates.
//!   An update compares the requested count to the calibrated count
//!   of the previous raw coordinate on that axis, and publishes only
//!   when they differ. Consequently touching again at the same
//!   coordinates leaves the pen-up POT drive in place until the
//!   calibrated count changes on that axis. The physical transfer,
//!   pen-up voltage and revision differences are tracked by U-3377.
//!   (Single-source for Altirra calibration and no-touch drive.)
//!   \[7]\[9]\[12]\[13]
//!
//! - **Vectors.** Once touched, normalized X/Y at (0,1), (½,½),
//!   and (1,0) give nominal slow readback (1,228), (114,114), and
//!   (228,1). At center, lifting and touching again at the same point both give
//!   (1,1). Move to (¼,¾) while touching to get (57,171) on a fresh
//!   scan. Pressing left, right, and both
//!   gives `B`, `7`, and `3` on PIA. TRIG stays high.
//!
//! ### 6. Atari XG-1 light gun
//!
//! - **Contacts (consensus).** Pin 1 is the mechanical trigger
//!   (low released, high pressed). Pin 6 is optical detection
//!   (high idle, low pulse), which also reaches GTIA TRIG. The
//!   trigger switch and optical sensing are independent. Unused
//!   pins 2–5 and 9 retain their open levels. [1, p. 162][5][7][14]
//! - **Reference detection window (single-source, Altirra normal
//!   non-immediate mode).** Aim uses a GTIA color-clock X and
//!   physical scanline Y, measured in the full raster. For normalized signed inputs `u,v`, the reference maps aim to
//!   `floor(128.5 + 94u)`, `floor(128.5 + 188v)`, with X input
//!   clamped to ±1 and Y input to ±(41831/65536). The center is
//!   (128,128). The
//!   three sampled hires pixels per row are centered on hires
//!   pixel `2X`, with three rows centered on `Y+3`. Clip to
//!   rendered video (hires X ≥ 68 and < 444 in the normal renderer).
//!   An explicit off-screen aim disables
//!   sensing. The rendered color contributes squared brightness,
//!   using its low nibble plus 2 if the hue nibble is nonzero.
//!   The separable weights across both dimensions are 1,2,1. Scale
//!   the weighted sum by 289. The provisional threshold is 104/289
//!   on that scale (U-3379). Accumulate
//!   down the window until the first qualifying row, at most once
//!   per field. A pure black window stays idle. [7][13][15]
//! - **Pulse and latch.** Altirra detects at the qualifying line's
//!   end, asserts pin 6 from that callback for 17 CPU cycles, and
//!   substitutes the calibrated X (aim X + 43 color clocks) and
//!   qualifying line Y for the capture when close to that line.
//!   Normalize X across 228-clock lines and wrap Y within the field.
//!   This observable coordinate model and pulse width are
//!   single-source; the width comes from CX75 measurements. For the
//!   TopEmu edge-based integration, qualify the window as its last
//!   relevant pixel on each row arrives and schedule the pulse at that
//!   row's calibrated beam coordinate. The extra clocks allow that
//!   scheduling without backdating the edge. This adopts the same
//!   target capture point and width with an earlier pin-6 onset than
//!   Altirra's line-end callback for most aim points. The exact
//!   physical onset, aperture, threshold and width remain open
//!   (U-3378). [1, pp. 162–164][7][15]
//! - **Board routing and capture (hw-measured for the light-pen
//!   mechanism).** Route the active-low optical signal to ANTIC LP
//!   on jack 4 only for the 400, any fitted jack for 800 and XL/XE,
//!   including XEGS. Use the routed LP assertion edge and the
//!   existing ANTIC contract (top-antic §9–10): capture `2c+phase`
//!   in PENH and `floor(y/2)` in PENV, including blanking; no NMI.
//!   Preserve both registers through release, a held low line and
//!   vertical blank until a new qualified assertion. GTIA's trigger
//!   latch is independent of the ANTIC edge. [1, p. 162][16]
//! - **Vectors.** Aim at (128,128). With the entire aperture black,
//!   pulling the mechanical trigger changes nibble `E → F` and
//!   leaves TRIG and PENH/PENV alone. Make only the center pixel on
//!   line 131 white. Assert pin 6 at color clock 171 of line 131,
//!   giving PENH/PENV = `AB/41` on a routed port. At clock 204
//!   TRIG is still low, at 205 it is high with GTIA trigger
//!   latching disabled. Restore at 180 and compare the release and
//!   retained capture. On 400, move the same gun to jack 1 and
//!   verify TRIG still pulses with no ANTIC capture. Test coordinate
//!   rollover independently: aim X=200 and qualifying line 131
//!   give latch clock 15 on line 132 and PENH/PENV = `0F/42`.
//!
//! ## Known unknowns
//!
//! - U-3375 — Mechanical encoder scale, power-on phase and Trak-Ball JS timing.
//! - U-3376 — CX85 power-on data, rollover timing and held-key selection.
//! - U-3377 — Physical `KoalaPad` transfer and pen-up drive.
//! - U-3378 — Physical XG-1 optical response and pulse timing.
//! - U-3379 — XG-1 compatibility threshold units.
//!
//! ## References
//!
//! 1. Avery Lee, [Altirra Hardware Reference Manual, 2026-01-02](https://virtualdub.org/downloads/Altirra%20Hardware%20Reference%20Manual.pdf), §§7.1–7.5, 7.7.
//! 2. TopEmu ADR-0039 §3 and board controller note, `crates/top-machine-a8/src/lib.rs`.
//! 3. Atari, [CX22 Trakball Service Manual, Rev. 01](https://atari8bit.net/db/?b=y&d=cd&f=service-manual-cx22-trakball&g=Games), introduction and circuit theory.
//! 4. Martin Korth, [Atari 2600 specifications](https://problemkaputt.de/2k6spec.htm), Trak-Ball schematic and variants.
//! 5. Jindroush, [Joystick ports](https://www.atarimax.com/jindroush.atari.org/atjoy.html), light gun, Trackball CX-22, ST Mouse and Amiga Mouse.
//! 6. [Atari CX80](https://wiki.retrotechcollection.com/Atari_CX80), operating modes and native pinout.
//! 7. [Altirra 4.40 source release](https://virtualdub.org/downloads/Altirra-4.40-src.7z), `src/Altirra/source/inputcontroller.cpp:46–150,184–195,213–533,707–804,1324–1350,1376–1585,1619–1696`.
//! 8. [Atari800 c85992c782f0ba04133e437e7d676b9f409c9936](https://github.com/atari800/atari800/blob/c85992c782f0ba04133e437e7d676b9f409c9936/src/input.c#L663), `src/input.c:663–755,795–854,965–985`.
//! 9. Altirra 4.40, `src/Altirra/source/portmanager.cpp:87,204–225`.
//! 10. Atari, [CX85 Numerical Keypad Technical Reference Notes](https://www.atarimania.com/documents/Atari_CX85_Numerical_Keypad_Technical_Reference_Notes.pdf), hardware and software notes.
//! 11. Atari, [CX85 Numeric Keypad Field Service Manual](https://atariwiki.org/wiki/attach/AtariCX85/atari_cx85_field_service_manual_screen.pdf#page=9), Figure 2.
//! 12. [The KoalaPad Book](https://www.atarimania.com/documents/The_KoalaPad_Book.pdf), pp. 99–103, Atari Logo and PILOT.
//! 13. Altirra 4.40, `src/Altirra/source/inputmanager.cpp:751–767,1480–1498` and `src/Altirra/source/uiinput.cpp:442–465,493–513`.
//! 14. Matthew Ratcliff, [First Look Inside the XE Game System](https://www.atarimagazines.com/v7n4/firstlook.html), Antic, August 1988, XG-1 measurements and wiring.
//! 15. Altirra 4.40, `src/Altirra/source/gtia.cpp:2229–2230,3268–3296,3911–3941` and `src/Altirra/source/gtiarenderer.cpp:259–287`.
//! 16. TopEmu `crates/top-antic/src/lib.rs:589–596,612–619,1277–1283`.
//!
//! Provenance: Stage 1 research consulted Altirra and Atari800 source
//! and published hardware references.

pub mod amiga_mouse;
pub mod cx85;
pub mod koalapad;
pub mod st_mouse;
pub mod trackball;
pub mod xg1;

mod mouse_motion;

use crate::controller::PotDrive;

const STEP: i64 = 1 << 16;

const fn nominal_pot(count: u32) -> PotDrive {
    PotDrive::Position(count << 16)
}

const fn button_pot(pressed: bool) -> PotDrive {
    nominal_pot(if pressed { 1 } else { 228 })
}

#[cfg(test)]
mod tests;
