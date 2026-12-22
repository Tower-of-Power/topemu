---
system: tdo
component: "Tray and media state"
question: "When do door, media, spindle and FIFO/interrupt indications change on each mechanism?"
impact: high
impact_note: empty boot and disc swaps
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1064 — door, spindle and media-change transitions

- **Question** — In what order and with which latch lifetimes do door, media presence, spindle readiness, TOC availability, CD audio stop and media-change notifications occur?
- **Why it matters** — Empty boot, eject during read, disc replacement, and subsequent mounting must not expose stale sectors or lose the notification the firmware awaits.
- **What the references say** — Panasonic documents independent validity and media-change signals (official). Portfolio distinguishes drawer and clamshell behavior on LCCD (official, vendor source). Opera replies immediately to software eject/close, with different presence handling in its underlying media refresh. MAME uses load/unload events and leaves drawer commands unimplemented (single-source for each). See drive notes 8 and 9.
- **How it could be settled** — Blocked on hardware. Record door/cover, media, status and data edges for cold boot empty, close empty, insert, open while reading, and replacement. Include tray and lid models and repeat with the same disc.
- **Current implementation choice** — Track physical door and underlying media separately, invalidate old transfer state on open/replacement, keep `POLL` bit 6 (`XBUS_POLL_WRIT_VALID`) clear on read-only MEI drives, latch `MDAFF` (`POLL` bit 7) at power-on and on `EXPRST`/`WR_POL` bit 3 release, and route media change to the stock BIOS (Stage 2 contract settled in `drive.rs` notes 2 and 9; see `U-1078`).
