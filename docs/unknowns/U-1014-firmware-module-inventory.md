---
system: tdo
component: "Resident Portfolio modules by firmware digest"
question: "Which ROM modules start on each retail BIOS, and when does an authenticated application disc supply a replacement?"
impact: high
impact_note: "separates a successful ROM menu boot from verified disc boot and allows firmware-specific diagnostics"
filed_from: "[board spec](../../crates/top-machine-tdo/src/board.rs) for #433"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1014 — Resident Portfolio modules by firmware digest

- **Question** — Which ROM modules start on each retail BIOS, and when does an authenticated application disc supply a replacement?
- **Why it matters** — Separates a successful ROM menu boot from verified disc boot and allows firmware-specific diagnostics.
- **What the references say** — The SDK documents a ROM Red Book player, disc LaunchMe and filesystem startup (official). The public ROM catalogue reports module version strings, including five named FZ-10E modules, and compatibility notes report selection of newer OS from disc (single-source). A period FAQ describes disc OS loading without this distinction. Pinned citations are in the [board spec](../../crates/top-machine-tdo/src/board.rs).
- **How it could be settled** — Inspect authorized local firmware and licensed disc metadata or a normal retail boot trace for each row. Record only content hash/length, module names and versions, load origin, and the handoffs seen on boot. Correlate reports against the period SDK.
- **Current implementation choice** — The board module is a documentation stub. Specify the common boot sequence and catalogue-confirmed metadata. Leave unverified module ownership and the exact version selection rule open.
