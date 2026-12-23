// SPDX-License-Identifier: MPL-2.0
//! Atari XEGS controller peripherals
//!
//! **Used in** — Atari XEGS controller jacks. ADR-0039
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
//!   readback. The native profile here represents the common CX22-style
//!   TB mode. ST-compatible quadrature is outside the XEGS scope.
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
//! ### 2. Atari XG-1 light gun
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
//!   on either XEGS jack. Use the routed LP assertion edge and the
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
//!   retained capture. Test coordinate
//!   rollover independently: aim X=200 and qualifying line 131
//!   give latch clock 15 on line 132 and PENH/PENV = `0F/42`.
//!
//! ## Known unknowns
//!
//! - U-3375 — Mechanical encoder scale, power-on phase and Trak-Ball JS timing.
//! - U-3378 — Physical XG-1 optical response and pulse timing.
//! - U-3379 — XG-1 compatibility threshold units.
//!
//! ## References
//!
//! 1. Avery Lee, [Altirra Hardware Reference Manual, 2026-01-02](https://virtualdub.org/downloads/Altirra%20Hardware%20Reference%20Manual.pdf), §§7.1–7.5, 7.7.
//! 2. TopEmu ADR-0039 §3 and board controller note, `crates/top-machine-a8/src/lib.rs`.
//! 3. Atari, [CX22 Trakball Service Manual, Rev. 01](https://atari8bit.net/db/?b=y&d=cd&f=service-manual-cx22-trakball&g=Games), introduction and circuit theory.
//! 4. Martin Korth, [Atari 2600 specifications](https://problemkaputt.de/2k6spec.htm), Trak-Ball schematic and variants.
//! 5. Jindroush, [Joystick ports](https://www.atarimax.com/jindroush.atari.org/atjoy.html), light gun and CX22 trackball pinout.
//! 6. [Atari CX80](https://wiki.retrotechcollection.com/Atari_CX80), operating modes and native pinout.
//! 7. [Altirra 4.40 source release](https://virtualdub.org/downloads/Altirra-4.40-src.7z), `src/Altirra/source/inputcontroller.cpp:46–150,184–195,213–533,707–804,1324–1350,1376–1585,1619–1696`.
//! 8. [Atari800 c85992c782f0ba04133e437e7d676b9f409c9936](https://github.com/atari800/atari800/blob/c85992c782f0ba04133e437e7d676b9f409c9936/src/input.c#L663), `src/input.c:663–755,795–854,965–985`.
//! 9. Altirra 4.40, `src/Altirra/source/portmanager.cpp:87,204–225`.
//! 13. Altirra 4.40, `src/Altirra/source/inputmanager.cpp:751–767,1480–1498` and `src/Altirra/source/uiinput.cpp:442–465,493–513`.
//! 14. Matthew Ratcliff, [First Look Inside the XE Game System](https://www.atarimagazines.com/v7n4/firstlook.html), Antic, August 1988, XG-1 measurements and wiring.
//! 15. Altirra 4.40, `src/Altirra/source/gtia.cpp:2229–2230,3268–3296,3911–3941` and `src/Altirra/source/gtiarenderer.cpp:259–287`.
//! 16. TopEmu `crates/top-antic/src/lib.rs:589–596,612–619,1277–1283`.
//!
//! Provenance: Stage 1 research consulted Altirra and Atari800 source
//! and published hardware references.

pub mod trackball;
pub mod xg1;

const STEP: i64 = 1 << 16;

#[cfg(test)]
mod tests;
