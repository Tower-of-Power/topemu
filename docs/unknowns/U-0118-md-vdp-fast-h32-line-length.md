---
system: md
component: "MD VDP horizontal timing"
question: "Is a fast H32 line 2736 or 2795 master clocks?"
impact: medium
impact_note: "register $0C = $80"
filed_from: "MD specs and ADR-0002 on 2026-11-29"
---
# U-0118 — Fast H32 line length: 2736 or 2795 master clocks

- System: `md`
- Component: MD VDP horizontal timing
- Impact: **medium** — one line length, for register $0C = $80
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

With register `$0C` bit 7 set and bit 0 clear (H32 selected, and the "fast" / EDCLK-related bit set), is one scanline 2736 master clocks or 2795?

## Why it matters

2736 is 342 pixels × 8, a plain H32 line with no border stretch. 2795 is what Exodus's EDCLK-input converter totals for that mode. On a Mega Drive the EDCLK pin is generated outside the VDP from HSYNC and that circuit does not see the other horizontal bit, which favours 2795 on a real board. A bare VDP with a fixed pixel clock can be 2736. No core schedules the line at either length except that Exodus converter. Carrying both means a test cannot yet pick a winner.

## What the references say

- **crates/top-vdp/src/lib.rs, fast H32** — Kabuto measured `$0C` = `$80` as 2736 master clocks and wrote that, as far as he knew, this mode does not stretch in the borders the way normal H40 does. He marked the no-stretch claim as uncertain. Confidence: `hw-measured`, one author, for 2736, with his own uncertainty on the stretch.
- **Same paragraph** — Exodus's clock converter for RS0 set and RS1 clear totals 2795 master clocks: sync subtotal 253, front-porch subtotal 206, `mclkTicksPerLine = 2795` (`exodus@08f388f77040:Devices/315-5313/S315-5313_Timing.cpp:1772`). Confidence: `single-source` for 2795. Which length a Mega Drive produces is `unknown`.
- **docs/research/reviews/spec-vdp-review-muse.md, as applied** — "fast-H32 → split Kabuto 2736 / Exodus 2795." The spec kept both and did not adopt 2736 as the line length.

## How it could be settled

Self-measuring ROM: `$0C` = `$80`, count master clocks (or 68000 clocks, which are master clocks divided by 7) across one line, into save RAM. 2736 versus 2795. One MD1 and one later board. A bare-VDP fixture is a different question and is not required to close the console case.

## Current implementation choice

`top-vdp` (prior discussion): fast H32 (`$0C` = `$80`) has no pixel clock; the field driver returns `RenderError::UnknownClock` before emitting a dot.

Spec interim (`crates/top-vdp/src/lib.rs`, fast H32): carry both lengths. Do not schedule the line as 2736 and do not schedule it as 2795 until the count lands.
