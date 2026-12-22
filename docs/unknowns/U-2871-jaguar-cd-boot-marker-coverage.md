---
system: jaguar
component: "Boot-marker coverage"
question: "Which verified pressings or dump variants fall outside the bounded marker probe?"
impact: low
impact_note: "explicit Jaguar CD selection remains available"
---
# U-2871 — Coverage of the Jaguar CD boot-marker probe

## Question

Which unusual masters and damaged images place the complete boot-track marker
outside the resolver's bounded window or omit it?

## Why it matters

Those images can require explicit Jaguar CD selection even when the resolved
timeline is valid.

## What the references say

The [Atari mastering guide](https://asterick.github.io/jag-docs/cdrom/data-format.html)
locates the header at the start of the boot track. The
[pinned Virtual Jaguar notes](https://github.com/libretro/virtualjaguar-libretro/blob/128e158ea460cdf0ff76b1341b7ff12f1bc6c78e/docs/cd-known-issues.md#L142-L159)
report truncated or absent markers in some CDI rips.

## How it could be settled

Measure marker offsets and representations in verified pressings and compare
against known-good boot captures. Report when the full marker is present, when
it is lost in the dump, and when it falls beyond the probe window.

## Current implementation choice

Keep the probe bounded and offer explicit board selection.
See the [family resolver spec](../../crates/top-content/src/disc/family.rs).
