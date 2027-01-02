---
system: a7800
component: "MARIA palette calibration"
question: "What are the useful colour phase and luminance measurements across PAL revisions and across calibrated NTSC units?"
impact: low
impact_note: "Presentation colours vary even with an identical digital raster."
filed_from: "[MARIA specification](../../crates/top-maria/src/lib.rs) (issue #572)"
---
# U-1818 — MARIA palette calibration

**Question** — What are the useful colour phase and luminance measurements across PAL revisions and across calibrated NTSC units?

**Why it matters** — Presentation colours vary even with an identical digital raster.

**What the references say** — Numbered references are in the [MARIA specification](../../crates/top-maria/src/lib.rs). A7800 provides warm, cool and hot lookup tables in both regions \[3]. The published NTSC diagnostic capture and continued calibration work show a temperature-dependent phase shift \[10].

The chip specification \[13] describes NTSC only: 15 equal delay steps of the subcarrier, trimmed by a DEL voltage, and hue 0 without chroma.

**What the region pairs show** — 47 games were run in their NTSC and PAL releases, and the 8-bit colour codes of equal scenes were paired by position. No emulator palette takes part in this.

Method: both releases run with the same palette option, so that each screen colour maps back to one code. After 400 fields, a picture is taken every 60 fields, 14 times, and 14 times more after the Reset switch. The vertical offset between the regions is found for each game. Two pictures are the same scene when less than 3 % of them differs in shape. Two colours are a pair when they share at least 40 pixels and at least 90 % of the area of each. Codes of hue 0 are left out. Hue angles are compared on the circle, each game has one vote, and pairs with an unchanged code do not vote. The spread is the 10 % to 90 % range of a bootstrap over the games.


- 36 games change hue codes, 5 keep every code (Donkey Kong Junior, F-18 Hornet, Mat Mania Challenge, Ms. Pac-Man, Planet Smashers) and 6 gave no equal scene (Alien Brigade, Ballblazer, Jinks, Karateka, Ninja Golf, Pole Position II).
- The luminance codes of the pairs stay the same. This says how the artists used the codes. The response of a PAL console was not measured.
- Where a hue changes, one code later is the most common step, then two. With a cap of 60° on a wrong pair, the mean error is 37° when the PAL hues equal the NTSC hues, 17° when they come one step later and 23° for two steps. A free fit puts PAL hue 1 at 22° before NTSC hue 1 (spread 19° to 25°) with a step of 24.4° (spread 24° to 26°). It gains less than 1° over the one-step rule, which has 26.7° for both. The implementation takes the one-step rule.
- Low hues (1 to 4) move by one or two codes and high hues (8, A, D, F) as often by two, so the PAL step may be slightly smaller than the NTSC step.
- Some pairs do not follow the rule. Artists could choose another colour, and a third of the paired codes inside the 36 games do not change. Ace of Aces uses A8 and C8 for the same area, while its other hues move by one.
- PAL hue 1 is a visible colour: the sand of Crossbow is EA and EB in the NTSC release and 1A and 1B in the PAL release. This pair shows that row 1 has chroma, but it is an exception to the one-step rule: the exact match of NTSC hue E is PAL hue F, and PAL hue 1 is 13.8° away from it.

**What the diagnostic cartridge shows** — The Atari 7800 diagnostic test (NTSC) asks the technician to turn the colour trimmer until a bar of hues 1 and 15 looks solid. That sets hue 15 on hue 1, a step of 360°/14 = 25.7°. The implementation keeps 26.7°, the warm calibration of \[10], which puts hue 15 at 13.8° past hue 1 (14 × 26.7° = 373.8°), and the rendered bar shows stripes. Which of the two a warm console of the time had is open.

**How it could be settled** — Capture the full colour ramp with known board part, trim setting, signal chain, temperature and PAL phase. Compare repeated cold and warm captures.

**Current implementation choice** — Keep raw hue/luminance in the raster. Presentation uses the warm NTSC calibration, and the same hues one code later for PAL.
