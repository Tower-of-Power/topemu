---
system: tdo
component: "XBUS drive variants"
question: "Which drive IDs, protocol families and enumeration behaviors apply per board revision?"
impact: high
impact_note: selects the guest driver
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1061 — per-board drive identification and XBUS enumeration

- **Question** — Which retail board revisions carry each mechanism and protocol, and what IDs, optional tags, selection timing and absent-slot behavior occur during enumeration?
- **Why it matters** — The guest dispatches different MEI, CR-563-compatible and LCCD paths, and incorrect identification can select the wrong transfer or media-change behavior.
- **What the references say** — The [3DO expansion-bus patent](https://patents.google.com/patent/WO1994016382A1/en) describes chain assignment (official). Portfolio recognizes several device identities and paths (official, vendor source). Opera supplies the native MEI response and a controller slot, and MAME reuses its CR-560B model across retail registrations (single-source for each). See drive notes 1 and 8.
- **How it could be settled** — Blocked on hardware. Record device and board markings, BIOS hash and the complete read-ID/selection exchange on FZ-1, FZ-10, GoldStar, TRY, and Anvil boards, including an empty device position and a known external peripheral if available.
- **Current implementation choice** — Spec only. Use Opera for the native MEI baseline, with distinct documented LCCD commands. Model-to-protocol assignments beyond the evidence remain unqualified.
