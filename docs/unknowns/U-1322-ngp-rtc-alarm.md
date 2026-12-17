<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1322 · Alarm comparator and release

**Question.** When does alarm matching assert INT0, which fields qualify it and what
releases it?

**Why it matters.** High — scheduled wake.

**What the references say.** Numbers refer to the [MCU
specification](../../crates/top-core/src/ngp/mcu.rs#L437).
[4] FF1742–17BD, FF2856–2897 and FF2AC5–2B24 establish writes and handler actions
only. [3] names INT0. [2] has no comparator. [5] and [6] report service success
without establishing timing. [7] describes the API.

**How it could be settled.** Set the RTC one second before rollover. Vary day and
weekday separately, leave one stale field, arm mid-minute and test RUN and STOP. Log
INT0 in edge and level modes before and after $90.1 clear, acknowledgement and rearm.

**Current implementation choice.** Spec only. Record the firmware-visible fields and
arm transitions. Keep alarm pending and INT0 pending separate per [8]. No comparator
timing or wildcard rule is assumed.
