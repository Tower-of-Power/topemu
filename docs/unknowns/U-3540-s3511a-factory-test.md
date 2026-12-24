---
system: "gba / wswan"
component: "S-3511A RTC"
question: "Which directions and access conditions start or end the factory test, and what changes besides TEST?"
impact: low
impact_note: "only software that attempts a factory command or sees one after line noise"
filed_from: "[top-s3511a](../../crates/top-s3511a/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3540 — S-3511A factory test commands

**Question** — Which directions and access conditions start or end the factory test, and what changes besides TEST?

**What the references say** — The Seiko Instruments [datasheet](https://abcelectronique.org/composants/telechargement_datasheet.php?id=836836&part-number=S-3511ASeries), pp. 5–6, 9 and 14, reserves commands 110 and 111 for IC tests. It documents the resulting TEST flag and its clearing by test end or reset.

**How it could be settled** — Send both commands with each R/W bit on a cartridge wired for SIO and INT observation. Read TEST, compare calendar rate and measure INT before, during and after the test.

**Current implementation choice** — Model entry and exit on write commands and expose the documented flag. Factory test functions beyond the flag are unmodelled.
