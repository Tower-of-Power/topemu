---
system: 32x
component: "32X VDP / framebuffer"
question: "What are the 32X VDP's internal timings: framebuffer access cost per mode, line-table handling, autofill duration and FEN assertion time, and conte..."
impact: high
impact_note: "frame pacing for every 32X renderer"
---
# U-0055 — 32X VDP internals: framebuffer timing, line fill, DMA contention, autofill

- System: `32x`
- Component: 32X VDP / framebuffer
- Impact: **high** — frame pacing for every 32X renderer
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

What are the 32X VDP's internal timings: framebuffer access cost per mode, line-table handling, autofill duration and FEN assertion time, and contention with SH-2 rendering and DMA?

## Why it matters

There is no Nemesis-class suite for the 32X VDP. Autofill timing is known only to a measurement floor (MAME completes below 16 FRT units, so exact FEN duration is unmeasured), and framebuffer/DMA contention with dual-SH-2 rendering is the daily budget question for homebrew 3D.

## What the references say

- **docs/research/test-rom-census.md, §6 gap 2 and §2.6** — no frame-buffer timing/line-fill/contention suite; Mars Check (161 tests, Sega SDK, hash-only) is coarse and unredistributable (`unknown` for fine timing).
- **docs/research/known-bugs.md, rows 32X-015/32X-016/32X-018** — autofill timing adjustments, framebuffer aliasing, MAME autofill below the probe floor with FEN duration unqualified (`single-source`).
- **docs/research/docs-census.md, §12 (32X row)** — 32X VDP (custom) internals `partial`.

## How it could be settled

Self-measuring framebuffer ROM (E1.7): FRT-timed fills, copies and autofill triggers per mode (packed/direct/RLE) with swept line-table patterns, with and without concurrent slave-SH-2 rendering and DREQ DMA; durations stored in save RAM. Designed to stay below the old probe's measurement floor by timing with the SH-2 FRT at full rate (subject to the FRT-on-32X unknown) with HV-counter fallback.

For the page end, show a packed, a direct and an RLE row whose pointer is $FFF0,
with distinct words at $FFF0–$FFFF, at $0000 onward and at the start of the
other page, each with SFT off and on. The captured row tells the wrap apart from
a linear read, a repeat and a blank tail.

## Current implementation choice

The serial 32X model keeps the fill command and destination page until the
provisional completion time of 7 + 3 × word count SH clocks. It publishes the
completed words together at the normal deadline. A DATA re-trigger first
commits only the elapsed prefix of the old fill (7 S setup, then 3 S per
completed word) before starting the new one. An intervening software START
write takes precedence over the old fill cursor, including when software
rewrites the same address. Inspect reports U-0055 when DATA starts a fill.
Reads during fill cannot establish individual word effect times. SH draw writes
enter a four-word queue. Its provisional service interval is five SH clocks
per word, using the sustained-access figure in the system spec. The grant,
buffer admission and memory update are distinct. A queued word retains its
page across handoff. Inspect reports the timing assumption and a premature
handoff. FS requests during active display commit at nominal VBlank. A switch
in blank is modeled at the request effect and reports U-0055.

An FS exchange with a pending fill or buffered words emits U-0055 at the
swap edge, both at VBlank and when the latched bitmap mode becomes blank.
Strict mode selects SH writes overlapping a fill or a requested
page switch. Inspect retains the full timing record.

An active row that reaches word $FFFF of the display page continues at word
$0000 of the same page, in packed, direct and RLE modes, and always yields 320
pixels. This is the `consensus` behaviour of ares, jgenesis and the S32X_MiSTer
core; the rule and its citations are under "Page end" in the
[32X VDP spec](../../crates/top-core/src/x32/video.rs). The row is delivered as
an ordinary one and reports nothing. Not verified on hardware: the wrap itself
in each mode, the shifted extra pixel across the boundary, and any effect of
the crossing on fetch timing. The shift in direct and RLE modes is U-0335.

A fill retains its original destination across FS. When that page becomes visible before fill completion, native capture flushes the preceding dots before the completed words become visible together.
