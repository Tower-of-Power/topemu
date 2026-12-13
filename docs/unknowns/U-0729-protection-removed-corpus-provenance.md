<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0729 — protection removed corpus provenance

- **Question** — Which entries in the owner’s Protection Removed corpus are modified and which checks differ from a corresponding original pressing?
- **Why it matters** — A prepatched image can pass On and make a protection test appear to succeed without exercising the console check.
- **What the references say** — [Strider](https://neogeocdworld.info/html/aide/protections.htm) and the [patch catalogue](https://github.com/d4NY0H/neo-geo-cd-copy-protection-patches#readme) describe independent CDZ boot and program patch classes (single-source per report).
- **How it could be settled** — When entries are visible, inventory names only, then authorize one-at-a-time hash and behaviour comparisons of matched editions if still needed.
- **Current implementation choice** — Infer no patch class from a filename. Treat already patched bytes as supplied media and use synthetic cases plus original-hash qualification for Protection On.

See the NGCD drive spec (`crates/top-core/src/ngcd/drive.rs`) for the behaviour contract and pinned references.
