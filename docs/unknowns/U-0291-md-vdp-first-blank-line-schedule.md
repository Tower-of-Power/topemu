---
system: md
component: "MD VDP slots"
question: "Where does the last active row switch schedules?"
impact: resolved
impact_note: "by die analysis; console check U-0303"
---
# U-0291 — First blank line schedule

Resolved in VDP-Q by die analysis. The last active row switches to the inactive schedule four slots into its sprite burst. See the VDP specification (`crates/top-vdp/src/slots.rs`) and the [console confirmation queue](U-0303-md-vdp-die-model-console-confirmation.md).
