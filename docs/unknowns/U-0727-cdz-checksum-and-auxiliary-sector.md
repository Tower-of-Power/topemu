---
system: ngcd
component: "CDZ boot check"
question: "What are the CDZ checksum spans, record layouts, ECC bypass sequence and auxiliary-sector rule?"
impact: medium
impact_note: "CDZ boot check"
filed_from: "Neo Geo CD drive and media spec (the NGCD drive spec (`crates/top-core/src/ngcd/drive.rs`), crates/top-core/src/ngcd/drive.rs) on 2026-12-11"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0727 — cdz checksum and auxiliary sector

- **Question** — What are the exact checksum spans and record layouts, the bypass/ECC register sequence, the auxiliary sector address rule and the status of each firmware flag?
- **Why it matters** — A CPY result can accept or reject a disc, and the optional sector/callback can affect later game behaviour.
- **What the references say** — [Copy protection](https://wiki.neogeodev.org/index.php?title=Copy_protection&oldid=5847) describes TOP-SPD checks but leaves the auxiliary sector selector unclear (single-source (NeoGeoDev)). `ref: geolith@b165a0d:src/geo_lc8951.c:61-118` substitutes a single payload byte in a matching read (single-source (Geolith)).
- **How it could be settled** — Trace genuine and corrected sector reads with varied authored checksum, marker, flags and region records on a CDZ. Log only firmware/disc hashes and behaviour summaries.
- **Current implementation choice** — Let the guest run its check against mounted evidence under On. Under Off on stock TOP-SPD, resolve the first sector of root `CPY.TXT` on each mounted ISO 9660 data track and match its full 2,048-byte payload against the known record digest. Use the resulting LBA and digest for the registered one-shot read overlay. Prior recognition, exact CTRL0 `$A7` and the expected source byte qualify the decoder read. Raw track hashes and fixed extents identify past traces only.

**Real Bout Fatal Fury (World).** On stock TOP-SPD at Native speed with the USA strap, the Redump track-1 SHA-1 `53c6f85b735af36b24b20eb25358748872e812a8` triggers the recognition probe and reads its `CPY.TXT` record at LBA 2475 with decoder CTRL0 `$A7`. The user-payload digest matches the Art of Fighting 3 overlay record. The previous pressing-specific rule fires at field 711 with the scripted Start at field 700. The Off trial reaches active fighting by field 3699. The On control reports missing physical recognition evidence and stays in the CD player through field 1399. Single-source (Tower of Power headless trace and field captures).

**The King of Fighters '98 (Japan).** Single-source (Tower of Power headless
trace at `d699e9b2`, stock TOP-SPD, Japan, Native, Protection Off). CHD
SHA-1 `bf832b546404b448b99c8c9c9ed358a4f7eb5786` has Redump track-1 SHA-1
`be8300e69c6400b0dd84ee9d5a8bd8deb3fbba6e`. With P1 Start + A for ten
fields at 180, 350 and 550, report 7 receives the compatibility response
at field 193. At field 275 the decoder publishes the single-sector
`CPY.TXT` extent at LBA 4025 with CTRL0 `$A7`. Its full 2,048-byte SHA-256
`0e9168bd31cccbd1bd8f211d769b8303fd514d5c53bb81cbec311a24076dc594`
matches the two existing records. Recognition and position substitutions
alone leave the BIOS in the player through field 1699.

With the [HACK-0026](../hacks/HACK-0026-ngcd-protection-bypass.md)
one-shot rule for that pressing and extent (behaviour epoch 10), TOP-SPD
reads the IPL at field 378, enters USER at 905 and displays the title menu
by 1099. Protection On reports missing physical recognition evidence and
stays in the player. These emulator observations leave physical sector
anomalies and the game's later index checks unverified.

**ISO root discovery (behaviour epoch 11).** Both CHDs above declare a
2,048-byte `CPY.TXT` in the primary volume's root directory, at LBA 2475
for Real Bout and LBA 4025 for KOF '98. The volume-descriptor copyright
file identifier does not identify `CPY.TXT` on either disc. The root
entry supplies the extent independently of the volume-descriptor field.
On stock TOP-SPD with default Native speed, Japan strap and Protection
Off, each overlay fired once with CTRL0 `$A7`.

| Disc | P1 input, ten fields per press | Overlay field | USER field | Title visible by field |
|---|---|---:|---:|---:|
| Real Bout Fatal Fury (World) | Start at 700 | 711 | 1686 | 1800 |
| The King of Fighters '98 (Japan) | Start + A at 910 and 1050 | 926 | 1602 | 1650 |

Real Bout also fired the overlay with Start + A at field 700, then
returned to the player. Single-source (Tower of Power ISO probe,
headless traces and field captures). Fields are zero-based.

The shared payload is documented for these two pressings and for
Art of Fighting 3 (World).
The [Redump DAT](http://redump.org/datfile/ngcd/) catalogs track hashes.
The CHD corpus inventory (`crates/top-core/src/ngcd/board.rs`)
lists 113 entries. Corpus-wide coverage of the payload digest remains unknown.

## Test design

Status: queued in the [hardware lab queue](HARDWARE-LAB-QUEUE.md#neo-geo-cd-ngcd). Batch it with
[U-0723](U-0723-disc-recognition-queries.md): same console, discs and capture
session.

**Signals.** Add the decoder register bus (address, data, chip select, read and
write strobes), its interrupt and its transfer-request pins to the U-0723 probe
set. Sample from the recognition reply until the program loads or the firmware
returns to the CD player.

**Original pressings.** Log every decoder register write around the protection
record read, the requested sector address, the status bytes, and whether a
second (auxiliary) sector is requested. Compare the delivered bytes with a raw
read of the same sector.

**Authored discs.** Write CD-Rs with a synthetic root record and vary one field
per disc: checksum, marker, flags, region, and the last payload byte that the
overlay replaces. Add one disc with correct user bytes and damaged parity. Note
accept or reject for each. If no CD-R passes recognition, record that and apply
the variations to an emulated drive on the serial bus.

**Decision.** The capture must explain why an original passes with the payload
that the images carry. If the delivered byte already differs on an original, the
images lost it and the overlay of [HACK-0026](../hacks/HACK-0026-ngcd-protection-bypass.md) becomes media evidence. If it does not
differ, correct the check or decoder model and retire the overlay. Record only
hashes, register sequences and behaviour summaries.

See the NGCD drive spec (`crates/top-core/src/ngcd/drive.rs`) for the behaviour contract and pinned references.
