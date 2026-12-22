---
system: gg
component: "LCD sampling"
question: "Which source rows and colour channels contribute to each visible LCD pixel in SMS mode, and where does the native 224-line crop begin?"
impact: medium
impact_note: scaled display
filed_from: "SMS specs"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0405 — GG LCD source-row selection in SMS mode

**Question.** Which source rows and colour channels contribute to each visible LCD pixel in SMS mode, and where does the native 224-line crop begin?

**Why it matters.** A scaler can match the overall picture size and still lose one-pixel strokes or blur the wrong lines.

**What the references say.** The SMS Power! LCD page describes a 218-to-146-row operation. The SMS Test Suite discussion reports a visible 216-to-144 aperture in 192-line mode. The scaling discussion contains differing inferred row weights and duplicate-line explanations (single-source for each). No per-revision row impulse response was found. [GG LCD](https://www.smspower.org/Development/GGLCD), [Visible aperture](https://www.smspower.org/forums/17116-SMSTestSuite?start=200), [Scaling measurements](https://www.smspower.org/forums/9562-GameGearSMSModeVideoScaling).

The LCD wiki maps the red/green of A and blue of B to the first output, red of B and green/blue of C to the second. An isolated white B produces separate blue and red pixels. MacDonald §14 instead describes a magenta fringe at one phase (`single-source` for each). No calibrated channel capture for the three source phases was found. [MacDonald §14](https://github.com/franckverrot/EmulationResources/blob/master/consoles/sms-gg/Sega%20Master%20System%20VDP%20documentation.txt).

**How to settle it.** Display single bright rows on black, advancing by one source line per held image. Capture panel data and optical output for consecutive frames, including borders, with row labels and panel/ASIC identification. Also establish crop origin at native 224. Advance isolated white and primary-colour columns through each of the three source phases and record the digital panel channels.

**Current implementation choice.** For native GG at 224 lines use a centred Y=40…183 crop. For SMS mode take horizontal channels from the LCD wiki and the first and third source rows of each group of three. Centre the resulting 128 rows for a 192-line source. For 224 lines use the central 216 rows to fill 144 LCD rows. These scaler phases and weights are provisional. `VDP specification` (`crates/top-vdp/src/sms/mod.rs`).
