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
