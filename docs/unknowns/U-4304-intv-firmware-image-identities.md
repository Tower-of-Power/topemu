---
system: intv
component: "Firmware"
question: "What are the SHA-1 identities of the Executive ROM, the GROM, the Intellivision II and Sears Executive variants, the ECS ROM and the Intellivoice resident ROM?"
impact: high
impact_note: "firmware gating at launch"
filed_from: "[hardware research](../research/intv/hardware.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4304 — Firmware: firmware image identities

- **Question** — What are the SHA-1 identities of the Executive ROM, the GROM, the Intellivision II and Sears Executive variants, the ECS ROM and the Intellivoice resident ROM?
- **Why it matters** — Firmware gating at launch.
- **What the references say** — Two emulator projects publish the same SHA-1 values for the Executive ROM and the GROM (consensus). One of them also publishes values for the Sears Executive, the Intellivision II image (Executive and extension in one file), the three ECS segments and the Intellivoice ROM (single source).
- **How it could be settled** — Hash the images in the project's private firmware pool once the owner supplies them and compare with the published values and a preservation datfile.
- **Current implementation choice** — The machine refuses to start without an identified Executive and GROM. The table in `crates/top-intv/src/profile.rs` holds all eight published values with their confidence and byte order. Five of the six firmware sets have been verified against the private pool by SHA-1: Master Component Executive (`5a65b922b562cb1f57dab51b73151283f0e20c7a`), GROM (`f9608bb4ad1cfe3640d02844c7ad8e0bcd974917`), Sears Executive (`834339de056d42a35571cae7fd5b04d1344001e9`), Intellivoice resident ROM (`618563e512ff5665183664f52270fa9606c9d289`), and the three ECS ROM segments (`083a3e74...`, `eda44a84...`, `b3c14955...`, which concatenate in that order to the 24 KiB image `b7ccb38b881d7f8426cd6f1f8a7aabbd31784fc5`). Narrowed: only the Intellivision II combined Executive+extension image (`fb821a643b7714ed4c812553cd3f668766fd44ab`) remains unverified against a local pool file.
