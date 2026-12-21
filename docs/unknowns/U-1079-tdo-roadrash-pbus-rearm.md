<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1079 — Road Rash PBUS DMA rearm across a vertical field

- **Question** — How does Green MADAM handle writes to the channel 8 receive,
  source, and length words while a PBUS packet is still shifting? Which
  edges start a new serial `Load` or signal completion when the guest writes
  a fresh count once per NTSC field?
- **Why it matters** — *Road Rash (USA)* reaches the title and scrolling
  credits after the [U-1039] fix. The game programs channel 8 each field in
  the trace below. The emulated link keeps the previously latched neutral
  packet despite held controller buttons. The bounded run did not reach
  the race menus or gameplay required by Milestone D (#715).
- **What the references say** — The [MADAM spec] note 13 assigns PBUS DMA and
  completion to MADAM and records the vendor's statement that completion may
  precede the final serial word by four scanlines. The exact timing of
  reprogramming a live descriptor remains open. The trace below measures
  behavior epoch 14 of TopEmu. It provides emulator evidence only.
- **How it could be settled** — Measure X25M-relative `Load`, serial clock,
  DMA stores, and `INT1[0]` on Green FZ-1 across the guest's repeated
  descriptor writes. Establish what the active transfer samples from
  `0x0330_0570`–`0x0330_0578`, the units and inclusive endpoint of the
  count, and whether reprogramming an active transfer changes the wire
  phase or queues the next transfer. Include the receive words for a
  held non-neutral standard pad. A vendor timing reference or a synthetic
  ARM program replaying the two consecutive field schedules can establish
  a Stage 2 contract.
- **Current implementation choice** — Retain the existing PBUS timing and
  descriptor behavior while those details are open.

## TopEmu trace

Stock FZ-1 USA BIOS SHA-1 `34bf189111295f74d7b7dfc1f304d98b8d36325a` with
*Road Rash (USA)* normalized disc SHA-256
`17dc1b9e05d6fc454b5581c318901a1b7f0ce898b680d59f5c782f9645468df7`.
The title was visible after 10,380 fields. The boot run used a neutral pad
through field 1,079, then held a button for 20 fields every 120 fields, starting at field
1,080 and alternating `A` and Play/Pause. Field counts in this
description count completed fields from cold boot. The raster stamps in
the tables are zero-based, on the `264600000000` Hz stock timebase.

From the checkpoint after 11,160 fields (tick `49264815600000`), hold
RetroPad mask `0x0d0f` in slot 0. At this cut the drive is Ready at disc
frame 57,105. `MCTL=0xffef_ffff`, `MSYSBits=0x29`, and the VDL head is
`0x002f_de80`. `CSTATBITS`, MADAM `ABORT` and `PRIV`, and CLIO
`BADBITS` are clear. CLIO `INT0=0x0001_0089`,
`INT0_ENABLE=0xe000_0a06`, `INT1=0`, and `INT1_ENABLE=0x0000_0101`.
The live pad bytes are `81 fc`; the latched bytes stay at neutral `80 00`.

The guest writes `0x0000_00c4` to MADAM `0x0330_0574` from instruction PC
`0x0002_5af8`. The two successive CPU bus effects return `CycleStatus::Ok`.
The pipeline PC is `0x0002_5b04` with `CPSR=0x4000_00d1` at each cut in
the following table. The receive and source words at the two strobes are
`0x001f_d7a0` and `0x001f_d6d0`, respectively.

| Raster field:line:dot | Exclusive cut | Tick | Channel 8 length |
| --- | --- | --- | --- |
| 11160:7:477 | `t-1` | `49264943602895` | `0x20` |
| 11160:7:477 | `t` | `49264943602896` | `0x20` |
| 11160:7:477 | `t+1` | `49264943602897` | `0xc4` |
| 11161:6:664 | `t-1` | `49269353638175` | `0x20` |
| 11161:6:664 | `t` | `49269353638176` | `0x20` |
| 11161:6:664 | `t+1` | `49269353638177` | `0xc4` |

The current inclusive count requests 50 words at each rewrite. The trace
contains 41 PBUS DMA stores in each of these two fields. Each stores
`0xffff_ffff`. The length returns to `0x28` at each sampled field boundary,
and the next descriptor write raises it again before the count reaches
zero. `INT1[0]` is clear at the sampled cuts, and the latched packet stays
neutral across both fields.

From the same field-11,160 checkpoint, advance 60 fields with the selected
pad state and capture the following field. At tick `49534103018400`, both
input runs yield `VID2=d0f576ab4c387f76` (154,043 visible dots) and
`AUD1=3e3c050c8491b1cb` (803 non-silent samples). Uninterrupted, split, and
mid-field File-restored execution agree for each pad state. The File
digests are `04dcbc4fecf2768b` (neutral) and `a6eaa7d1d4c7d6ed` (held).
The pending host pad packet reflects the held buttons while the latched
packet stays neutral. The NVRAM digest is `f99743097774fc4d` in both runs.

At the end of the 12,000-field budget (tick `52972920000000`, 200.2
emulated seconds), the credits are still scrolling. The closing field
has `VID2=fcc7c44657d1c7d2`, `AUD1=1a36925057fb5d75` (799 non-silent
samples), and `File=5a397771ca4c8f35`. The drive is Ready at disc frame
44,423, and NVRAM still hashes to `f99743097774fc4d`.

[U-1039]: U-1039-madam-sport.md
[MADAM spec]: ../../crates/top-madam/src/lib.rs
