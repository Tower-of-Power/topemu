<!-- SPDX-License-Identifier: MPL-2.0 -->
# Apple Pippin: library by disc hash and peripheral needs (R-LIB, #2878)

- **Date:** 2026-12-25
- **Issue:** #2878 (plan ticket `R-LIB`, input for `P-10` compatibility page)
- **Unknown:** [U-5090](../../unknowns/U-5090-pippin-library-list.md)
- **Source of hashes and serials:** `mamedev/mame` `hash/pippin.xml` at pinned
  commit `43299ee947b34307404b8c726a19cefd1357d1ad` (`CC0-1.0`) \[R1]. No disc
  image was fetched or opened.
- **Policy compliance:** Pursuant to #2878 and
  [CLEAN-ROOM.md](../../process/CLEAN-ROOM.md) (third-party data rules), this
  document contains **no commercial title names**, **no MAME emulation-status
  flags**, and **no MAME set identifiers** (which embed title text). Each
  disc is identified solely by its CHD SHA-1 hash and catalogue serial code.

> **Hash type note.** `hash/pippin.xml` stores the SHA-1 digest of the **CHD
> container** (`diskarea/disk/@sha1`), **not** the raw Mode 1 ISO/BIN track
> SHA-1. Cross-matching against raw-track databases (such as Redump) requires
> comparing local dumps or serial codes; see
> [U-5090](../../unknowns/U-5090-pippin-library-list.md).

## 1. Released library counts

Published total counts disagree depending on whether regional revisions,
bundled utility discs, educational discs, and magazine hybrid discs are
counted (`secondary`):

| Source | Count | Notes | Confidence |
|---|---:|---|---|
| MAME `hash/pippin.xml` (`43299ee947b3`) \[R1] | **88 entries / 90 discs** | 7 alternate/revision entries; 2 two-disc entries (`BDE-10004-1/2`, `BDS-20023`); 83 discs dated 1996, 7 dated 1997; 17 distinct publishers | `consensus` (media hash catalogue, CC0-1.0) |
| Secondary console library summaries \[R2] | ~100–110 discs | Estimate of ~50–60 games plus ~50 non-game/educational/utility discs worldwide | `secondary` (unverified against complete hash list: U-5090) |

Breakdown of the **90 catalogued discs** in \[R1] by catalogue serial prefix
(prefix meanings from \[R3], `secondary`):

| Serial prefix | Category | Disc count | Meaning |
|---|---|---:|---|
| `BDB-` | `bundle/system` | 19 | Console-bundled system, utility, network, and online-service discs |
| `BDE-` | `first-party` | 30 | Bandai / Bandai Digital Entertainment direct releases |
| `BDS-` | `third-party` | 24 | Licensed third-party releases |
| `MUJ-` | `magazine-hybrid` | 3 | Magazine-bundled Macintosh/Pippin hybrid demo discs |
| `PEASE` | `dev/utility` | 2 | Development / utility discs |
| other numeric | `other-code` | 7 | Alternate / non-standard catalogue codes |
| none / `?` / `NC` / `NF` | `unspecified` | 5 | Missing or placeholder serial metadata |
| **Total** | | **90** | All 90 carry unique 40-hex CHD SHA-1 digests |

## 2. Peripheral baseline and requirement summary

Hardware context (`secondary` \[R2]\[R3]\[R4]):

- **Pointer (base):** Every retail Pippin shipped with an **AppleJack**
  controller containing an integrated relative **trackball**. Titles and the
  system software treat the trackball as a standard Macintosh mouse pointer.
  External ADB mice/trackballs and the drawing-tablet stylus integrated into
  the official keyboard were optional accessories.
- **Keyboard (optional accessory):** Official clamshell keyboards with
  integrated stylus tablet were sold separately (`PA-82003` for Atmark,
  `PW-10003` for @WORLD). Standard ADB keyboards work through an adapter.
- **Modem (standard bundle / GeoPort serial):** Retail bundles typically
  included a dial-up modem (14.4 kbit/s initially, later 33.6 kbit/s) on the
  GeoPort serial interface for browser, email, and online-service discs.

Per-disc peripheral requirements in the table below (**confidence:** `secondary`
for the 19 `BDB-*` bundle discs \[R3]\[R4]; `unknown` for the remaining 71
discs — tracked in [U-5090](../../unknowns/U-5090-pippin-library-list.md)):

| Requirement | Yes / required | Recommended | Optional | No | Unknown | Total |
|---|---:|---:|---:|---:|---:|---:|
| **Modem** | 11 | — | 4 | 4 | 71 | 90 |
| **Keyboard** | 0 verified | 12 | 3 | 4 | 71 | 90 |
| **Pointer (AppleJack trackball)** | 90 (base console hardware) | — | — | — | — | 90 |

*(Note: "recommended" for keyboard on `BDB-*` productivity, browser, and online
client discs reflects text-entry use; whether a given disc offers an on-screen
keyboard fallback or strictly blocks input without hardware keyboard is not
verified here: U-5090.)*

## 3. Disc inventory by CHD SHA-1 hash

| # | CHD SHA-1 | Serial | Year | Disc | Category | Keyboard | Pointer | Modem | Notes |
|---:|---|---|---|---|---|---|---|---|---|
| 1 | `3017223b57681b060fe2983274abeecb6d068b11` | `BDB-001 (Disk 6 vol.1)` | 1996 | 1/1 | bundle/system | no | base (AppleJack) | no | bundle launcher/navigator disc |
| 2 | `864e1df2e6f5dd2d71600477687e6b5abd831b16` | `BDB-002 (Disk 6 vol.1)` | 1996 | 1/1 | bundle/system | optional | base (AppleJack) | yes (network) | bundle network setup disc |
| 3 | `353d4c82e29fed3cab1ea8ce93107f6aa58bf6a0` | `BDB-003 (Disk 6 vol.1)` | 1996 | 1/1 | bundle/system | recommended | base (AppleJack) | optional (mail) | bundle text/paint/mail suite |
| 4 | `387977e2643a255ead93536a63ed2748c35b263b` | `BDB-004 (Disk 6 vol.1)` | 1996 | 1/1 | bundle/system | recommended | base (AppleJack) | yes (dial-up) | bundle internet/browser kit |
| 5 | `37e770e8824e5a990cb71143eb17cc55bbc97fb7` | `BDB-005 (Disk 6 vol.1)` | 1996 | 1/1 | bundle/system | recommended | base (AppleJack) | yes (online) | bundle online service client |
| 6 | `f9273af774fedf209e1eac0ceb6ec601fc1e3886` | `BDB-005 (Disk 6 vol.1.1)` | 1996 | 1/1 | bundle/system | recommended | base (AppleJack) | yes (online) | alt/revision; bundle online service client |
| 7 | `fbac6fcf5d43c68acbe1ba30288228f83268652b` | `BDB-006 (Disk 6 vol.1)` | 1996 | 1/1 | bundle/system | recommended | base (AppleJack) | yes (online) | bundle online service client |
| 8 | `dbdb2947b30369e06b49276e678ba10fc54607f9` | `BDB-006 (Disk 6 vol.1.1)` | 1996 | 1/1 | bundle/system | recommended | base (AppleJack) | yes (online) | alt/revision; bundle online service client |
| 9 | `5d831463dc423bf119de14857cd5f06f6bf146a4` | `BDB-007` | 1996 | 1/1 | bundle/system | no | base (AppleJack) | no | bundle catalog disc |
| 10 | `5154396aca522c0216236a0949da2e2bc10c3bb5` | `BDB-007 (Disk 4 vol.1)` | 1996 | 1/1 | bundle/system | no | base (AppleJack) | no | alt/revision; bundle catalog disc |
| 11 | `d6e34bf571ac7c008a3b372e2fa26323cbdec99b` | `BDB-008 (Disk 4 vol.1)` | 1996 | 1/1 | bundle/system | no | base (AppleJack) | no | bundle launcher/navigator disc |
| 12 | `a6fdba7bec60e7ceb3b29b3e4900ba0100a3da09` | `BDB-009 (Disk 4 vol.1)` | 1996 | 1/1 | bundle/system | recommended | base (AppleJack) | optional (mail) | bundle text/paint/mail suite |
| 13 | `ac7f93fd1b9cec9c7e06227b415e0c99c31b0cd5` | `BDB-011 (Disk 4 vol.1)` | 1996 | 1/1 | bundle/system | optional | base (AppleJack) | yes (network) | bundle network setup disc |
| 14 | `9fdd2082459450fa11f55e430affb059a1494b5b` | `BDB-012 (Disk 6 vol.1.1)` | 1996 | 1/1 | bundle/system | recommended | base (AppleJack) | yes (dial-up) | bundle internet/browser kit |
| 15 | `d56fa2c12d74c5ae053a750ffa14625b61aa5656` | `BDB-013 (Disk 6 vol.1.1)` | 1996 | 1/1 | bundle/system | recommended | base (AppleJack) | optional (mail) | bundle text/paint/mail suite |
| 16 | `68dddea21c109fccad615255a37c45aadb8f0dac` | `BDB-014 (Disk 6 vol.1.1)` | 1996 | 1/1 | bundle/system | optional | base (AppleJack) | yes (network) | bundle network setup disc |
| 17 | `cde8f993e4c8d99a34f3c54429b8ec4cebc65103` | `BDB-020` | 1996 | 1/1 | bundle/system | recommended | base (AppleJack) | optional (mail) | bundle text/paint/mail suite |
| 18 | `7e0909d1be9d27684aa45241f9fc00b1a8c59101` | `BDB-022` | 1996 | 1/1 | bundle/system | recommended | base (AppleJack) | yes (online) | bundle online service client |
| 19 | `e4164d3e13ad93f2a604fb97dc2061b077fa256f` | `BDB-026` | 1996 | 1/1 | bundle/system | recommended | base (AppleJack) | yes (dial-up) | bundle web viewer disc |
| 20 | `a340819b3602c6688f764af1f276f54a61f20f6e` | `PEASE 2001` | 1996 | 1/1 | dev/utility | unknown | base (AppleJack) | unknown | — |
| 21 | `d4d2dda44abcda23c8affd09f7067d948efa7f56` | `PEASE002` | 1996 | 1/1 | dev/utility | unknown | base (AppleJack) | unknown | — |
| 22 | `d9ba61dc93d168da603ef66a581d2e8bad239c98` | `BDE-10003` | 1996 | 1/1 | first-party | unknown | base (AppleJack) | unknown | — |
| 23 | `07e48a9f50be90f1243f917e5f1491a33aedb32d` | `BDE-10004-1,BDE-10004-2` | 1996 | 1/2 | first-party | unknown | base (AppleJack) | unknown | — |
| 24 | `bff02e88df613b39aba35258e8e6012807a8c081` | `BDE-10004-1,BDE-10004-2` | 1996 | 2/2 | first-party | unknown | base (AppleJack) | unknown | — |
| 25 | `54585da0ce3774e621a50b47b2723ea529e889d5` | `BDE-10005` | 1996 | 1/1 | first-party | unknown | base (AppleJack) | unknown | — |
| 26 | `fa3e0fb2bd5a1c75f4c50d9e67c6cab5ad02b892` | `BDE-10006` | 1996 | 1/1 | first-party | unknown | base (AppleJack) | unknown | — |
| 27 | `0c1a34b194179a2c993ab211f4b3f420eebe5563` | `BDE-10007` | 1996 | 1/1 | first-party | unknown | base (AppleJack) | unknown | — |
| 28 | `11a2b1e31f373bd7c683fcb32bd46927c0ca4458` | `BDE-10008` | 1996 | 1/1 | first-party | unknown | base (AppleJack) | unknown | — |
| 29 | `6495e1f9bb17099b21c83dfd5d28b2d47a1de097` | `BDE-10008` | 1996 | 1/1 | first-party | unknown | base (AppleJack) | unknown | alt/revision |
| 30 | `0ee04adbe9279fa1703f7e0d7f1e35635a118805` | `BDE-10009` | 1996 | 1/1 | first-party | unknown | base (AppleJack) | unknown | — |
| 31 | `11762569031abff107d947af89f56776037b2d9b` | `BDE-10010` | 1996 | 1/1 | first-party | unknown | base (AppleJack) | unknown | — |
| 32 | `208a6f3fc77fab7cd81733e3cf68c9847b6080e3` | `BDE-10015` | 1996 | 1/1 | first-party | unknown | base (AppleJack) | unknown | — |
| 33 | `386027d308faef30da461486b138dd8dae616c94` | `BDE-10017` | 1996 | 1/1 | first-party | unknown | base (AppleJack) | unknown | — |
| 34 | `cf680e743e4efde824b150d1564ac57bbfcffa98` | `BDE-10019` | 1996 | 1/1 | first-party | unknown | base (AppleJack) | unknown | — |
| 35 | `1db32f1fc16d3c639ddecd2e39a070b8e5783383` | `BDE-10021` | 1996 | 1/1 | first-party | unknown | base (AppleJack) | unknown | — |
| 36 | `59189f06f8e82eab1f7c01705bb0c3c780483e00` | `BDE-10023` | 1996 | 1/1 | first-party | unknown | base (AppleJack) | unknown | — |
| 37 | `72115d95908c778ba60c7cb7dd5cbc03779a8559` | `BDE-10028` | 1996 | 1/1 | first-party | unknown | base (AppleJack) | unknown | — |
| 38 | `98e03fa882108200fd211269288e682d2a8a6e0a` | `BDE-10029` | 1996 | 1/1 | first-party | unknown | base (AppleJack) | unknown | — |
| 39 | `207af452e557386909f68756d5cf2c35a8185c39` | `BDE-10030` | 1996 | 1/1 | first-party | unknown | base (AppleJack) | unknown | — |
| 40 | `0c4ea52dc8fbcbf523203eec0f6d14e525032baf` | `BDE-10031` | 1996 | 1/1 | first-party | unknown | base (AppleJack) | unknown | — |
| 41 | `2a541850909403f4ce30a798079e66b2a68364c0` | `BDE-10032` | 1996 | 1/1 | first-party | unknown | base (AppleJack) | unknown | — |
| 42 | `3cc169f56144262b345a5fce3dfdded1f44bd5d7` | `BDE-10033` | 1997 | 1/1 | first-party | unknown | base (AppleJack) | unknown | release=19970808? |
| 43 | `85510c817c27619464bbaba64a842459328e2e40` | `BDE-10034` | 1997 | 1/1 | first-party | unknown | base (AppleJack) | unknown | — |
| 44 | `c6705c416af0ac59a802a86e68fffaf973564435` | `BDE-10038` | 1996 | 1/1 | first-party | unknown | base (AppleJack) | unknown | — |
| 45 | `06895708d6538f595a28db46e2ca36e559a6caa3` | `BDE-20008` | 1996 | 1/1 | first-party | unknown | base (AppleJack) | unknown | — |
| 46 | `4e0b449d2e534a3ea5f1f1a7b33be086a64ee1b7` | `BDE-70002` | 1996 | 1/1 | first-party | unknown | base (AppleJack) | unknown | alt/revision |
| 47 | `a47f7953f2cbeb9e0106aebf67cda9f6e25b18dd` | `BDE-70002` | 1996 | 1/1 | first-party | unknown | base (AppleJack) | unknown | — |
| 48 | `e2a0694f0c46628fc17d95b487eaf2da7231fba0` | `BDE-70016` | 1996 | 1/1 | first-party | unknown | base (AppleJack) | unknown | — |
| 49 | `039f8e9a149686a9901ee36366896ee3ad762e30` | `BDE-70018` | 1996 | 1/1 | first-party | unknown | base (AppleJack) | unknown | — |
| 50 | `d611d2faabdf654a84737b501dbbb95e4c8804a4` | `BDE-70020` | 1996 | 1/1 | first-party | unknown | base (AppleJack) | unknown | — |
| 51 | `6b99e021257a4a784d1238d3f6a0e5386b955157` | `BDE-70024` | 1996 | 1/1 | first-party | unknown | base (AppleJack) | unknown | — |
| 52 | `f5fee76b5586064da06eb396ccfd931534133b46` | `MUJ-9701` | 1997 | 1/1 | magazine-hybrid | unknown | base (AppleJack) | unknown | — |
| 53 | `36255caf7922598a193bfaa2a8264bbcdc103890` | `MUJ-9703-1` | 1997 | 1/1 | magazine-hybrid | unknown | base (AppleJack) | unknown | — |
| 54 | `bdbd0aa161dd38bd141da7ece319df94ef1f1ca6` | `MUJ-9703-2` | 1997 | 1/1 | magazine-hybrid | unknown | base (AppleJack) | unknown | — |
| 55 | `33ac653d8d28929694c00d50837fd6141c1fcad7` | `01338C` | 1996 | 1/1 | other-code | unknown | base (AppleJack) | unknown | — |
| 56 | `7eb631487f4ee521d157c2e5b5280af9346cd6a7` | `41018F` | 1996 | 1/1 | other-code | unknown | base (AppleJack) | unknown | — |
| 57 | `f9833a88b0b0ea094be099df3357652dc06d7243` | `41028C` | 1996 | 1/1 | other-code | unknown | base (AppleJack) | unknown | — |
| 58 | `e8c909b179210f3bf92f518a3d31b518a84e07de` | `41458` | 1997 | 1/1 | other-code | unknown | base (AppleJack) | unknown | — |
| 59 | `9968e26ec29e99a778c516758217883a88ed01af` | `41588` | 1997 | 1/1 | other-code | unknown | base (AppleJack) | unknown | — |
| 60 | `e4c4dd7128fb98818c37d48951d539edba911ed0` | `61528` | 1996 | 1/1 | other-code | unknown | base (AppleJack) | unknown | — |
| 61 | `d30c34a1f32761e8dc0a8b8e01051099e1255d02` | `71278C` | 1996 | 1/1 | other-code | unknown | base (AppleJack) | unknown | — |
| 62 | `0a88a47018b6d7e5750b916e74e22bd35ac007a6` | `BDS-20001` | 1996 | 1/1 | third-party | unknown | base (AppleJack) | unknown | — |
| 63 | `bdeacbbadfc8acba80e3778ed33a757416dd1767` | `BDS-20002` | 1996 | 1/1 | third-party | unknown | base (AppleJack) | unknown | — |
| 64 | `2b60fa2ac195c323f23f5f743a5eb911903d112d` | `BDS-20003` | 1996 | 1/1 | third-party | unknown | base (AppleJack) | unknown | — |
| 65 | `d83d9883ad6a64d30a92d966efe24db26a1d4cb6` | `BDS-20005` | 1996 | 1/1 | third-party | unknown | base (AppleJack) | unknown | — |
| 66 | `445690344db76dcd35365be47c6a61b10c23f0ca` | `BDS-20007` | 1996 | 1/1 | third-party | unknown | base (AppleJack) | unknown | — |
| 67 | `9c929f38229a17d6bd65ed68d4d396dc06239d39` | `BDS-20011` | 1996 | 1/1 | third-party | unknown | base (AppleJack) | unknown | — |
| 68 | `0acb92329d2e0a632d2e51d0a182e2d5efd14e35` | `BDS-20012` | 1996 | 1/1 | third-party | unknown | base (AppleJack) | unknown | — |
| 69 | `a4f0cec5f084720f07684c3b326547d1a19cfe55` | `BDS-20014` | 1996 | 1/1 | third-party | unknown | base (AppleJack) | unknown | — |
| 70 | `e27663ada1a6b982ac1283220cd6f8a8eaedf203` | `BDS-20015` | 1996 | 1/1 | third-party | unknown | base (AppleJack) | unknown | — |
| 71 | `1e9b79b0bfd6ef11b9b44e0bd90c34d7da32617c` | `BDS-20017` | 1996 | 1/1 | third-party | unknown | base (AppleJack) | unknown | — |
| 72 | `9edbbb48a197ddaf386db7cf5902adc766f65b27` | `BDS-20018` | 1996 | 1/1 | third-party | unknown | base (AppleJack) | unknown | — |
| 73 | `0f9229cfc7db40339c949ff264be80f10cfe7545` | `BDS-20019` | 1996 | 1/1 | third-party | unknown | base (AppleJack) | unknown | — |
| 74 | `ac9f59cca09608e034c695a560aa7948d8e649b5` | `BDS-20022` | 1996 | 1/1 | third-party | unknown | base (AppleJack) | unknown | — |
| 75 | `84d6f55c14a3f72c3c324ebf7b60a462ea914a2f` | `BDS-20023` | 1996 | 1/2 | third-party | unknown | base (AppleJack) | unknown | — |
| 76 | `b707ada43a3ecee8fefb41d112919021001a05df` | `BDS-20023` | 1996 | 2/2 | third-party | unknown | base (AppleJack) | unknown | — |
| 77 | `8aae6a286ac6a04632378f7bf8b912cf3597cd94` | `BDS-20024` | 1996 | 1/1 | third-party | unknown | base (AppleJack) | unknown | — |
| 78 | `302c04fc7a0a660f3e8849a9f3ed190188f2b6de` | `BDS-20026` | 1996 | 1/1 | third-party | unknown | base (AppleJack) | unknown | — |
| 79 | `b6b55459da9c46ef4f43183772581e4c35cdd2a3` | `BDS-20027` | 1996 | 1/1 | third-party | unknown | base (AppleJack) | unknown | — |
| 80 | `84993f48ad434ea941331fbbdaa30bf67169cc15` | `BDS-20028` | 1996 | 1/1 | third-party | unknown | base (AppleJack) | unknown | — |
| 81 | `5902202f84c0632a912c95f758ad531ff2d9aa0f` | `BDS-20029` | 1996 | 1/1 | third-party | unknown | base (AppleJack) | unknown | — |
| 82 | `d5b68846455e3dbe33d33c932c4fe02778c16a12` | `BDS-20030` | 1996 | 1/1 | third-party | unknown | base (AppleJack) | unknown | — |
| 83 | `826b2ad9c271126e13e898dddf29d40d60ba1754` | `BDS-20031` | 1996 | 1/1 | third-party | unknown | base (AppleJack) | unknown | — |
| 84 | `00c04dcfcfc8ec9bf4878f8c2a5f7b8fe4c9d4ab` | `BDS-20032` | 1996 | 1/1 | third-party | unknown | base (AppleJack) | unknown | — |
| 85 | `e9e7996b6f767c887e1ac9cd053bf28084a59ccf` | `BDS-20033` | 1996 | 1/1 | third-party | unknown | base (AppleJack) | unknown | — |
| 86 | `c4632cb71506d280da41893cb244b9c628c256f3` | `?` | 1996 | 1/1 | unspecified | unknown | base (AppleJack) | unknown | — |
| 87 | `1086c44370fea88e0bc9d81154ac61204f06190e` | `—` | 1996 | 1/1 | unspecified | unknown | base (AppleJack) | unknown | — |
| 88 | `278be8ad232a83d9fa6a7c4fb0f28337b37d3b0f` | `—` | 1996 | 1/1 | unspecified | unknown | base (AppleJack) | unknown | — |
| 89 | `3457739631d3d1dc7b94699c55404fa78c9ad36c` | `—` | 1996 | 1/1 | unspecified | unknown | base (AppleJack) | unknown | alt/revision |
| 90 | `e47575203af896d1525b3fa5f0c9bd1630a30a72` | `—` | 1996 | 1/1 | unspecified | unknown | base (AppleJack) | unknown | alt/revision |

## References

- \[R1] `mamedev/mame`, commit `43299ee947b34307404b8c726a19cefd1357d1ad`,
  `hash/pippin.xml` (`CC0-1.0`),
  <https://github.com/mamedev/mame/blob/43299ee947b34307404b8c726a19cefd1357d1ad/hash/pippin.xml>.
- \[R2] "Apple Pippin", Wikipedia, <https://en.wikipedia.org/wiki/Apple_Pippin>,
  and Video Game Console Library Pippin overview
  (<https://www.videogameconsolelibrary.com/>, secondary summaries).
- \[R3] Pippin @World & Atmark Wiki (<https://pippin.fandom.com/>): serial
  prefix meanings (`BDB-`, `BDE-`, `BDS-`, `MUJ-`), keyboard part numbers
  (`PA-82003`, `PW-10003`), modem notes.
- \[R4] Redump Bandai Pippin catalogue entries (serial-to-role cross-check for
  `BDB-*` bundle discs; no disc images fetched and no titles reproduced),
  <http://redump.org/>.
