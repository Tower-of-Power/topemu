<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1003 — Unclaimed addresses and physical aliases

- **Question** — Where do mirrors end, and what data, wait and abort behavior follows unclaimed accesses or SPORT holes?
- **Why it matters** — Important for probe loops, exception vectors, and ensuring a peripheral address does not accidentally select another device.
- **What the references say** — The vendor map gives major decode windows (official). Opera dispatches broad ASIC and SPORT windows and returns a sentinel for many unclaimed reads. MAME uses narrower maps, a different SlowBus model and an UNCLE aperture (single-source per model). Pinned citations are in the [board spec](../../crates/top-core/src/tdo/board.rs).
- **How it could be settled** — Query pages around fitted RAM and each decode boundary, alternating previous bus data. Capture chip selects, CPU wait and abort with and without expansion fitted.
- **Current implementation choice** — The board module is a documentation stub. Use the pinned Opera fallback for reference comparison. Leave the observed electrical behavior open.
