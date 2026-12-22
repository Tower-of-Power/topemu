---
system: pcfx
component: "HuC6261"
question: "What happens with equal priorities, with every priority 0 after reset, with front cellophane over a dot that has no plane, and with coefficients 9 to 15?"
impact: low
impact_note: unusual register values
filed_from: "[HuC6271 specification](../../crates/top-huc6271/src/lib.rs) and the [HuC6261 specification](../../crates/top-core/src/pcfx/huc6261.rs) (issue #660) on 2026-12-21"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1742 — HuC6261 mixer corner cases

- **Question** — What happens with equal priorities, with every priority 0 after reset, with front cellophane over a dot that has no plane, and with coefficients 9 to 15?
- **Why it matters** — Homebrew that leaves registers at reset values or uses these combinations would look different.
- **What the references say** — The manual forbids equal priorities, gives HuC6270 over HuC6272 over HuC6271 after reset, shows the fixed colour itself over an empty dot under front cellophane, and calls coefficients 9 to 15 unsupported (official). The reference orders ties with RAINBOW in front of the VDC and KING, applies both front coefficients to an empty dot and wraps the invalid products (ref). Pinned citations are in the [HuC6261 specification](../../crates/top-core/src/pcfx/huc6261.rs).
- **How it could be settled** — A console test with each combination.
- **Current implementation choice** — Follow the reference.
