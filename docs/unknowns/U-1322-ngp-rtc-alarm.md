---
system: ngp
component: "Alarm comparator and release"
question: "When does alarm matching assert INT0, which fields qualify it and what releases it?"
impact: high
impact_note: scheduled wake
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1322 · Alarm comparator and release

**Question.** When does alarm matching assert INT0, which fields qualify it and what
releases it?

**Why it matters.** High — scheduled wake.

**What the references say.** Numbers refer to the [MCU
specification](../../crates/top-core/src/ngp/mcu.rs#L497).
[4] FF1742–17BD, FF2856–2897 and FF2AC5–2B24 establish writes and handler actions
only. [3] names INT0. [2] has no comparator. [5] and [6] report service success
without establishing timing. SNK [9] and the [system spec](../../crates/top-core/src/ngp/mod.rs)
item 8 define $FF as a BIOS wildcard. The firmware skips the corresponding
write. No source establishes how the hardware excludes stale fields.

**How it could be settled.** Set the RTC one second before rollover. Vary day and
weekday separately, leave one stale field, arm mid-minute and test RUN and STOP. Log
INT0 in edge and level modes before and after $90.1 clear, acknowledgement and rearm.

**Current implementation choice.** Spec only, provisional (unknown). Clearing
$90.1 disarms, releases INT0 and resets the selection. Writes to $98–9B select
day, hour, minute and weekday respectively. With $90.0 and $90.1 set, compare
all selected fields for exact equality after each minute rollover. An empty
selection always matches. A raw $FF is literal. On match hold INT0 high until
disarm, independently of acknowledgement and the port mux. Save the selected
fields and alarm state separately from INT0 pending.

See also [U-1332](U-1332-ngp-poweroff-retention-and-handshake.md) and [U-1333](U-1333-ngp-rtc-crystal-and-off-domain.md).

**RTC1 update (2026-12-17).** The provisional rule above is implemented in
`top_ngp::rtc::Rtc` and wired in `top-core::ngp`: the alarm line is INT0 itself,
driven on every `$90–9B` write and after each calendar second. A match during
elapsed off time latches the line, so a retained alarm holds INT0 high from
power-on and across a reset. With `IIMC` at its reset value (level mode) that
sets no pending request, and the firmware sees the level. A rising edge in
edge mode requests as usual. Whether the pin is a level or a rise at power-on
is part of the open question. The tie row "RTC disarm against matching minute carry" holds
through the real write path: a write after the carry at the same tick leaves
INT0 pending and the line low.
