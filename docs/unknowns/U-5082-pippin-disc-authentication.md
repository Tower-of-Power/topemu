---
system: pippin
component: "Pippin ROM"
question: "Which ROM images check the disc at startup, how does the dongle disable the check, and which exact MDB bytes are cleansed?"
impact: low
impact_note: "explaining a refused disc"
filed_from: "[Pippin research note](../research/pippin/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5082 — Disc authentication

- **Question** — (a) Does any distinct ROM 1.2 image of American consoles skip the disc check? (b) How does the ROM detect the dongle that disables the check? (c) Is the `CleanseVCB` 178-byte range (`1016..1194`) and restored field list identical across ROM 1.0 and 1.2, and does the RSA message digest cover the signature-length byte (`0x00..header[0]` inclusive or exclusive)?
- **Why it matters** — The emulator should be able to report accurately why a disc is refused. The check itself runs as guest code in the ROM and needs no bypass from the emulator.
- **What the references say** — The authentication file layout, MDB trailer offsets (`0x1F8` block offset, `0x1FC` byte length), RSA-360 (`e = 65537`) + MD5 DigestInfo algorithm, and chunk sampling are summarized in [disc-layout.md](../research/pippin/disc-layout.md) (`single-source`).
  - (a) Analysis of ROM 1.0 and 1.2 finds `'rvpr'` resource ID 0 active in both (<https://blitter.net/blog/2019/02/17/exploring-the-pippin-roms-part-6-back-in-the-rvpr/>, read 2026-12-25). The community wiki claims only Japanese 1.2 checks; only one 1.2 SHA-1 is catalogued, so the wiki claim is unconfirmed.
  - (b) Only the community wiki mentions a check-disabling dongle.
  - (c) In the author's reply on part 6, `CleanseVCB` zeroes 178 bytes starting at volume offset `1016` (8 bytes before MDB `1024`) and restores MDB `+0x02` (`drCrDate`, 4 B), `+0x0C` (`drNmFls`, 2 B), `+0x0E` (`drVBMSt`, 2 B), `+0x12` (`drNmAlBlks`, 2 B), `+0x1E` (`drNxtCNID`, 4 B), `+0x22` (`drFreeBks`, 2 B), and `+0x24` (`drVN`, 28 B). Note the trailing auth pointers at MDB `0x1F8..0x1FF` lie outside that 178-byte window. Part 6 also notes the logical MDB as 161 bytes vs. 162 bytes in standard HFS (`drCTExtRec` ends at `0xA1`).
- **How it could be settled** — Boot each ROM image against unsigned and boundary-perturbed HFS images, and verify `'rvpr'` 0 `CleanseVCB` / `VerifySignature` bounds across ROM 1.0 and 1.2.
- **Current implementation choice** — None needed in emulation: the ROM executes its own authentication code. `S-8` disc identification in `top-disc` will only report whether non-zero trailer fields exist within volume bounds, without checking or bypassing signatures.
