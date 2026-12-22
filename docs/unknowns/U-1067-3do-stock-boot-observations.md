---
system: tdo
component: "Stock disc boot"
question: "Which documented boot builds and successful handoff observations correspond to retail BIOS hashes?"
impact: high
impact_note: stock boot compatibility
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1067 — observed boot stages by stock BIOS identity

- **Question** — Which documented DIPIR and Portfolio build families correspond to known retail BIOS hashes, and which boot stages are observable on a successful, ordinary stock boot for each family?
- **Why it matters** — LLE boot and support diagnostics need the actual device probes, firmware handoff and shell behavior for the selected stock ROM.
- **What the references say** — The [archived Portfolio DIPIR sources](https://github.com/trapexit/portfolio_os/tree/bee7b0c8e4287083c73cb5497b658880c9e7af8e/src/dipir) establish the stock verification design and build-specific paths (official, vendor source). Pinned MAME inventories distinct FZ-1, FZ-10, GoldStar, TRY and Anvil BIOSes without identifying their individual source builds (single-source). See drive note 11.
- **How it could be settled** — Compare period build/release documentation and firmware catalogue hashes with normal, unmodified boot traces. On hardware, compare transfer and handoff milestones for the same known-good, already authenticated software on each firmware profile. Hardware verification is blocked.
- **Current implementation choice** — Execute the unmodified stock ROM and preserve the original disc-sector stream. Treat host media identification and firmware diagnostics as independent of the actual boot decision. For stock FZ-1 USA BIOS cold-boot handoff contracts (`ExpCtl`, `MDAFF`, DIPIR reset, `0x8D`), see `U-1078`.
