# U-1735 — PC-FX CD TOC and audio

**Question**

Which raw lead-in/sub-Q fields and boundary behaviors does the retail drive report for mixed-mode, indexed and multisession audio?

**Why it matters**

The BIOS CD player and disc identification depend on track, control and current-position replies.

**What the references say**

NEC describes TOC A0 disc type, B0 session records, audio status and mode controls. Mednafen synthesizes lead-in positions, zeroes B0 and catalog/ISRC, and approximates index selection, scan speed and play completion timing. See the numbered evidence and confidence in the [KING specification](../../crates/top-huc6272/src/lib.rs).

**How it could be settled**

Use authored multi-index and multisession discs, capture 42/43/DD/DE for each mode and record PCM and status across pause, seek, loop, index and scan changes.

**Current implementation choice**

Use the header's deterministic reply layouts for available TOC and Q. Report unsupported metadata as in the reference until the medium API and hardware captures establish it.
