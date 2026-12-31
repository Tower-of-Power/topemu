// SPDX-License-Identifier: MPL-2.0
//! SNES / Super Famicom cartridge content — `LoROM` (mode $20), `HiROM` ($21),
//! `ExHiROM` ($25), board identity and enhancement parts.
//!
//! # Used in
//!
//! Super Nintendo and Super Famicom cartridge identification, library scanning
//! and launch. BS-X memory packs and Sufami Turbo slot cartridges are inputs to
//! named compositions. Runtime address decoding and the MSU-1 revision 2 ABI
//! live in `top-snes/src/cart.rs`. The header resolves plain ROM and SRAM
//! boards and the enhancement boards of notes 4, 10 and 11. Slot media need a named
//! composition (note 7).
//!
//! # Overview
//!
//! Resolve the file representation before considering board wiring. The resulting
//! immutable launch description contains the ordered ROM bytes, exact board
//! decode, persistent memory geometry, and any verified device inputs. PCB
//! identity, ROM speed grade, market metadata and save identity are separate
//! facts. A filename aids routing and display. Decisions D6 and D8 govern
//! resolution and firmware binding \[1].
//!
//! # Register / port map
//!
//! Internal header offsets are relative to the 21-byte title at normalized
//! offset $007FC0 (`LoROM`), $00FFC0 (`HiROM`), or $40FFC0 (`ExHiROM`).
//! The extended header occupies the preceding 16 bytes. All words are LE.
//! Confidence: consensus \[2]\[3]\[4]\[5].
//!
//! ```text
//! Offset     Width   Meaning
//! -$10       2       Maker code
//! -$0E       4       Game code
//! -$0A       6       Reserved in the common extended header
//! -$04       1       Expansion flash size exponent, when defined
//! -$03       1       Expansion RAM size exponent
//! -$02       1       Special version
//! -$01       1       Cartridge subtype
//! +$00       21      Internal title, fixed length
//! +$15       1       Map/speed byte (bit 4 indicates FastROM capability)
//! +$16       1       Cartridge type (hardware and memory flags)
//! +$17       1       ROM size indication, 2^n KiB
//! +$18       1       SRAM size indication, 0 absent, otherwise 2^n KiB
//! +$19       1       Destination/market
//! +$1A       1       Old licensee code ($33 signals the extended header)
//! +$1B       1       Mask-ROM revision
//! +$1C       2       Checksum complement
//! +$1E       2       Checksum
//! +$20..3F   32      Native and emulation vector area (reset at +$3C)
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **Representation admission.** `.sfc`, `.smc`, `.swc` and `.fig`
//!    are cartridge import suffixes. The resolver accepts an explicit named
//!    layout or a source-hash-bound layout declaration first. Otherwise, apply
//!    the signatures below. Linear raw candidates start at byte 0 and have a
//!    positive multiple of 32 KiB. A bare 512-byte prefix is recognized only
//!    when all 512 bytes are zero, the remainder is a positive multiple of
//!    32 KiB and there is a valid board identification on that remainder.
//!    Size residue alone gives `AmbiguousLayout`. A nonstandard length can
//!    be admitted by explicit layout or verified source metadata with exact
//!    extent. For an inferred layout require one admissible interpretation
//!    (by the rules below and board evidence), or return `AmbiguousLayout`
//!    with the remaining candidates and why each passed or failed. Check
//!    bounds before reading and use checked arithmetic throughout.
//!    These are `TopEmu` D8 rules \[1]. Mesen2 considers both prefix lengths in
//!    its scoring and allows ties. ares and bsnes strip on length residue.
//!    MAME also uses a matching size field alone (single-source comparisons
//!    \[2]\[4]\[5]\[6]).
//!
//! 2. **Signed and structured 512-byte prefixes.** Apply these rules to
//!    single-file dumps. A recognized descriptor with invalid lengths,
//!    a multipart flag or conflicting map evidence requires a typed
//!    layout diagnostic. Discard the prefix only after identification.
//!    These descriptor fields are single-source (uCON64 format notes) except
//!    the FFE ID (consensus \[6]\[7]).
//!
//!    - Super Wild Card / Super Magicom (FFE): bytes 8–10 are `AA BB 04`,
//!      byte 2 bit 6 is clear, and LE bytes 0–1 times 8192 equals the
//!      nonzero payload length. Bit 4 declares the copier's low/high ROM
//!      mapping. The payload is linear. Other FFE file types are ineligible.
//!    - Super Pro Fighter (FIG): byte 2 is zero, LE bytes 0–1 times 8192
//!      equals the nonzero payload length, and bytes 6–511 are zero for
//!      automatic recognition. Byte 3 is $00 with a byte-4/5 pair from
//!      `77 83, 00 80, 00 00, 47 83, 11 02`, or $80 with a pair from
//!      `77 83, DD 82, DD 02, F7 83, FD 82`. Since FIG has no magic,
//!      require independent matching low/high map evidence on the linear
//!      payload and a unique representation. Other FIG descriptors, such
//!      as ones with ancillary metadata, need explicit verified layout.
//!    - Game Doctor and Super UFO: recognize `GAME DOCTOR SF 3` at byte 0
//!      or `SUPERUFO` at byte 8 as copier envelopes. For automatic
//!      deinterleave require a positive integral number of 64 KiB banks
//!      and uniquely valid HiROM/ExHiROM after a supported permutation.
//!      Also consider linear order for these envelopes. A putative raw
//!      or copier interpretation with conflicting strong evidence is
//!      ambiguous. No copier descriptor sets durable SRAM geometry.
//!
//! 3. **Interleave permutations.** A block below is 32 KiB, and order refers
//!    to the payload after the declared prefix. Single-source (uCON64
//!    \[7]) for transforms, D8 \[1] for admission.
//!
//!    - Split halves (ordinary Game Doctor/Super UFO HiROM): for N 64 KiB
//!      banks, the file has N upper blocks then N lower blocks. Canonical
//!      bank i is file block N+i followed by block i. Supports whole-bank
//!      lengths. For an automatically detected Game Doctor 24 Mbit image,
//!      evaluate the next layout as well.
//!    - Game Doctor 24 Mbit: apply split halves independently to the
//!      first 2 MiB and the last 1 MiB. Require exactly 3 MiB.
//!    - Game Doctor extended: file stores the interleaved upper ROM part
//!      first and the interleaved first 4 MiB last. Require more than
//!      4 MiB and complete 64 KiB banks in both parts. Restore the first
//!      4 MiB followed by the excess, undoing split halves within each.
//!      Consider this layout for Game Doctor payloads larger than 4 MiB.
//!    - Super FX type 2: swap the two pairs of block-index bits [4:3]
//!      and [2:1], preserving all other index bits. This is its own
//!      inverse. Require whole 64 KiB banks and an in-bounds permutation
//!      of every block. Admit only by explicit layout or a verified
//!      source-hash declaration. The same declaration requirement
//!      applies to interleaved data with no recognized copier envelope.
//!    - Every inferred permutation must have an independently valid
//!      canonical board match or a unique positive header result with
//!      compatible map byte and valid nonzero checksum/complement pair.
//!      A map byte in a pre-transform position is insufficient. Support
//!      for alternate copier markers or splitting/reassembling file sets
//!      awaits evidence (U-1570, U-1571).
//!
//! 4. **Internal header fallback.** After layout is fixed, inspect each
//!    candidate whose full title, metadata and vector area fit. Read the
//!    reset word at +$3C. Disqualify values below $8000 and a target outside
//!    the image. Fetch the first opcode at the reset target as mapped in
//!    bank $00 by the candidate (file origins $000000, $008000, $408000
//!    for target $8000). Also score an `ExLoROM` diagnostic candidate at
//!    $407FC0 with origin $400000 whenever its extended header fits.
//!    Score from zero. Add 1 for matching mode ($20/$22
//!    low, $21/$25 high after clearing bit 4), 1 each for type <$08, ROM
//!    exponent <$10, SRAM exponent <$08, and 8 for nonzero checksum and
//!    complement summing to $FFFF. Add 8 for opcode $18, $78, $4C, $5C,
//!    $20, $22 or $9C, 4 for $C2, $E2, $A9, $A2 or $A0, and subtract 8
//!    for $00, $FF or $CC. Clamp the signed sum to zero. This uses Mesen2
//!    evidence with a signed penalty (single-source Mesen2 weighting
//!    \[2], consensus on plausibility criteria \[3]\[4]\[5]\[6]).
//!    D8 requires a unique positive winner with a consistent map and
//!    supported geometry, else `AmbiguousBoard`. Plain fallback profiles
//!    accept modes $20/$21/$25 (and their bit-4 forms), with $25 requiring
//!    the extended header location and payload larger than 4 MiB. A
//!    plain `LoROM` or `HiROM` fallback is limited to 4 MiB. $22
//!    and a plausible header at $407FC0 are evidence of possible `ExLoROM`
//!    and return an unsupported mapper diagnostic if that is the winning
//!    interpretation. The type point is also given to the type bytes of
//!    the chips a header identifies (notes 10, 11), at the map mode of their
//!    board. A chip without such a rule is refused by its name and needs
//!    a stronger source. For standard type $00/$01/$02, treat
//!    $00 as ROM, $01 as ROM with volatile RAM, and $02 as ROM with
//!    battery RAM. Reject inconsistent RAM presence/geometry in fallback.
//!    Take actual ROM extent from canonical bytes. An exponent is evidence
//!    about capacity, and it does not truncate or extend those bytes.
//!
//! 5. **Hash catalogue and precedence.** The versioned board record uses
//!    whole canonical PRG SHA-256 and exact length, with an optional
//!    algorithm-tagged source hash for cross-checking published media facts.
//!    A verified SHA-1 may index MAME facts when the member spans the
//!    complete PRG. Split-member digests never match a joined stream.
//!
//!    ```text
//!    canonical digest + byte count | board profile / PCB | mapper / selects
//!    ROM extents / speed | SRAM bytes / decode / persistence | chip / RTC
//!    allowed firmware roles / formats / sizes / verified digests | provenance
//!    ```
//!
//!    Provenance names the fact source, pinned revision and member or
//!    physical board evidence, plus the reviewed `TopEmu` wiring recipe.
//!    Seed permitted media facts from MAME's CC0 software list. Compare
//!    ares/bsnes preservation inventories and PCB surveys as evidence,
//!    with bulk data of unstated licence kept local \[4]\[5]\[8]\[9]\[10].
//!    Resolve wiring in order: explicit board, verified manifest, verified
//!    canonical hash, header fallback. An invalid higher-priority choice
//!    is a diagnostic. Check digest and byte count before honoring a
//!    manifest or hash row. Conflicting rows at the winning tier produce
//!    `AmbiguousBoard`, unless they agree on the complete applicable
//!    profile. A modified final image gets its own hash lookup. A verified
//!    manifest can explicitly retain the base board for a patch. An
//!    independent and short-lived library scan result converges at launch
//!    on the same resolver and carries its provisional status \[1].
//!
//! 6. **Patch representation and identities.** Each ordered IPS, BPS, or
//!    UPS step declares the exact input representation and resulting
//!    representation (raw canonical, original copier-prefixed, or a
//!    named interleave with its original prefix if present). The manifest
//!    or explicit choice binds the representation. Apply offsets, sizes
//!    and format integrity checks to those exact bytes. BPS verifies
//!    source/target sizes and CRCs, plus patch CRC. UPS verifies both
//!    endpoints and patch CRC, with direction declared. IPS lacks source
//!    identity, so bind the authorized input before even a fitting write.
//!    A representation conflict is `PatchRepresentationMismatch`,
//!    with zero automatic $200 offset changes, prefix insertion/removal
//!    or retry of other layouts. Normalize at explicit boundaries and
//!    check the transformed representation before the next step.
//!    Source digest covers import bytes, base digest covers unpatched
//!    canonical PRG, patch-chain digest covers a versioned encoding of
//!    ordered patch hashes, formats, directions and representations, and
//!    final digest covers patched canonical PRG. Runtime identity also
//!    binds composition and firmware/MSU media. Battery-save key is a
//!    separate namespace qualified by durable device/layout, with sharing
//!    only through a compatible explicit save association. A failed
//!    step publishes neither a launch result nor a save change \[1]\[11].
//!
//! 7. **Slot media.** `.bs` requests a BS-X composition with an explicitly
//!    selected host cartridge/BIOS and a memory pack. `.st` requests the
//!    Sufami Turbo adapter and its ordered A/B slots (including explicit
//!    empty slots). Resolve the media role and identity of each member,
//!    including the required user-supplied adapter/host firmware. A bare
//!    slot file returns `CompositionRequired` with its role. These launch
//!    rules are project policy \[1]. Reference recognition is consensus
//!    \[2]\[4]\[5].
//!
//! 8. **Enhancement inventory.** PCB examples identify wiring families;
//!    they do not prove the silicon revision of every specimen. Counts
//!    are deduplicated retail titles from MAME 0.289 parent/clone groups,
//!    checked against the ares inventory and board survey. Regional
//!    aliases and revisions count once per part, but a title with
//!    multiple confirmed parts can count in each. Competition carts,
//!    prototypes, later digital releases and unlicensed hacks are
//!    excluded. DSP-1 family counts are documented lower bounds
//!    (U-1575). Firmware sizes below describe canonical, unpadded byte
//!    roles (P = program, D = data). All others have zero user firmware
//!    roles. Game program and external game data are separate media
//!    from internal firmware \[1]\[2]\[4]\[8]\[9]\[12].
//!
//!    ```text
//!    Part         Retail  Example PCB families             Host attachment / clock                 P / D bytes
//!    SA-1             34  1L0N3S, 1L3B, 1L5B              $2200–23FF, IRAM/BW-RAM, ROM MMC          —
//!                                                           Console master / 2
//!    MARIO CHIP 1      1  1C0N, 1C0N5S (Star Fox/Starwing) $3000–32FF class, shared ROM/RAM         —
//!                                                           Nominal 21.477 MHz input / 2
//!    GSU-1             4  1CA0N5S/6S, 1CA6B               Same bus class, 21.477 MHz input         —
//!    GSU-2             3  1CB0N7S, 1CB5B, 1CB7B           Same bus class, 21.477 MHz input         —
//!    DSP-1           ≥10  1B0N, 1K0N, 1K1B, 2B3B          Lo/Hi data/status pair, 7.6 MHz           $1800 / $0800
//!    DSP-1A           ≥5  1K0N, 1K1B, 1B3B                Same bus class, 7.6 MHz                  $1800 / $0800
//!    DSP-1B           ≥6  1B0N, 1K1X, 2K3X, 2K0N          Same bus class, 7.6 MHz                  $1800 / $0800
//!    DSP-2             1  1B5B-02                         Lo data/status pair, 7.6 MHz            $1800 / $0800
//!    DSP-3             1  1B3B-01                         Lo data/status pair, 7.6 MHz            $1800 / $0800
//!    DSP-4             1  1B0N-03                         Lo data/status pair, 7.6 MHz            $1800 / $0800
//!    ST010             1  1DS0B-01/-20                    $60/$E0:0000 pair + shared RAM, 11 MHz  $C000 / $1000
//!    ST011             1  1DS0B-10                        Same bus class, Mesen2 22 MHz           $C000 / $1000
//!    ST018             1  1DE3B-01                        $3800/$3802/$3804 mailbox, ARM6 class    $20000 / $8000
//!                                                           Mesen2 master, PCB oscillator 21.44 MHz
//!    Cx4               2  1DC0N-01, 2DC0N-01              $6000–7FFF RAM/register area, 20 MHz    — / $0C00
//!    S-DD1             2  1N0N, LN3B                      $4800–4807 MMC + DMA data path          —
//!                                                           Master-clock input / bus paced
//!    SPC7110       3 (1)  BDH3D-01, LDH3C-01 (+RTC)        $4800–483F and data banks, master input  —
//!    RTC-4513          1  LDH3C-01                        $4840–4842 via SPC7110, 32.768 kHz      —
//!    OBC1              1  2E3M-01                         $6000–7FFF object-RAM window, bus paced —
//!    S-RTC             1  LJ3R-01                         $2800/$2801, nominal 32.768 kHz         —
//!                                                           calendar seconds at 1 Hz
//!    ```
//!
//!    Host registers in unqualified CPU banks are in $00–3F/$80–BF; the
//!    chip-specific cuts own narrower selects and arbitration. Super FX
//!    divides its source in low-speed mode and the GSU revisions can
//!    select full speed. Shared ROM/RAM windows and bus ownership
//!    differ from plain `LoROM`. DSP Lo windows include $30–3F/$B0–BF:
//!    $8000–FFFF (A14 selects port), and boards with the $60–6F/$E0–EF:
//!    $0000–7FFF variant. Hi DSP boards use $00–1F/$80–9F:$6000–7FFF
//!    (A12 selects port). SA-1 uses $3000–37FF IRAM, $6000–7FFF banked
//!    BW-RAM, $40–4F linear CPU BW-RAM, and selectable ROM windows.
//!    SPC7110 has separate game program/data extents at board-defined
//!    offsets and $50/$58 data paths, plus mapped data in upper banks.
//!    `ST01x` uses $68–6F/$E8–EF shared RAM. RTC attachment is a separate
//!    option. There is no host wall-clock input inside the core.
//!    Bus inventory is consensus where Mesen2 and ares agree
//!    \[2]\[4]. Clock disagreements and exceptions follow below.
//!
//! 9. **Clocks and firmware divergences.** The primary baseline is
//!    single-source (Mesen2) when it differs \[2]. ST011 runs at 22 MHz
//!    there, while ares selects 15 MHz. Physical `ST01x` boards have
//!    separately reported oscillator markings (U-1576).
//!    ST018 uses console time in Mesen2, while ares and the PCB survey
//!    use 21.44 MHz. For Super FX, Mesen2 uses master-time gating and a
//!    software-selectable 1:2 cadence without distinguishing all PCB
//!    silicon revisions. Nominal oscillator/clock survey values and
//!    hardware ceilings are separate from that baseline (U-1577).
//!    SPC7110 and S-DD1 bus-visible operation timing comes from #915,
//!    with board-level clock evidence from \[12]. Mesen2 identifies
//!    S-RTC cartridges in its resolver, and ares supplies the device map.
//!    The S-RTC 32.768 kHz oscillator is a provisional board-survey
//!    identification (U-1578) \[12]. Use a user-supplied RTC seed as
//!    required by the RTC spec. Firmware bindings obey D6 even where Mesen2
//!    accepts embedded firmware by length or supplies Cx4 constants
//!    internally. Verify role, canonical size, digest and silicon
//!    compatibility before constructing the device. The board, not the
//!    firmware that is installed, chooses the DSP: a header gives it by
//!    the rule of note 11, and an explicit board, manifest or hash row
//!    wins over that rule. Combined or padded
//!    files need an explicit, verified segmentation/encoding recipe,
//!    including verification of each extracted role. Report missing,
//!    mismatched or ambiguous roles with typed diagnostics. No silent
//!    HLE. DSP-1A needs the same separate-role sizes as the rest of the
//!    DSP-1 family, with its own verified identities (U-1574).
//!
//! 10. **Super FX and Cx4 from the header.** Both sit on `LoROM` boards of map
//!     mode $20.
//!
//!     - Super FX: type $13, $14, $15 or $1A (consensus \[2]\[5]\[6]). Type
//!       $15 has a battery (consensus \[2]\[5]), and so has $1A
//!       (single-source Mesen2 \[2]). The RAM size is the
//!       expansion RAM exponent at -$03, and the ordinary exponent at +$18
//!       does not count (consensus). Mesen2 reads values 1–7 whether the
//!       extended header is present or not (single-source Mesen2). bsnes
//!       requires the old licensee code $33 first. With no size declared,
//!       Mesen2 gives 64 KiB and bsnes 32 KiB. `TopEmu` follows Mesen2,
//!       except for type $13: Star Fox has no extended header and its
//!       1C0N board carries 32 KiB \[4]\[9].
//!     - The header does not name the Super FX package. A ROM above 1 MiB
//!       needs the GSU-2 (its board has the address lines). At or below
//!       1 MiB, type $13 with 32 KiB is the MARIO CHIP 1 and everything else a
//!       GSU-1 (single-source MAME \[6]). GSU-1A and GSU-2-SP1 behave as
//!       GSU-1 and GSU-2 here, so only the MARIO CHIP 1 choice changes what
//!       a program sees (U-3029).
//!     - Cx4: type $F3 with subtype $10 at -$01 (consensus \[2]\[5]). The
//!       1.5 MiB image is the two-ROM board 2DC0N and any other size the
//!       single-ROM board 1DC0N (boards \[4]\[9]). The chip's 3 KiB of RAM
//!       is internal and volatile, so the board has no save. Its data ROM
//!       is a firmware role that the player supplies (note 9).
//!
//! 11. **NEC DSP from the header.** Type $03, $04 or $05 says that a DSP-n is
//!     present, and type $F6 with subtype $01 at -$01 an `ST01x` (consensus
//!     \[2]\[5]\[6]). No field says which part, so the title does. It is
//!     compared whole, without its trailing spaces.
//!
//!     ```text
//!     Title                                   Part     Evidence
//!     PILOTWINGS                              DSP-1    consensus [2][5]
//!     DUNGEON MASTER                          DSP-2    consensus [2][5]
//!     SD Gundam GX (half-width katakana)      DSP-3    consensus [2][5]
//!     PLANETS CHAMP TG3000, TOP GEAR 3000     DSP-4    consensus [2][5]
//!     Any other, type $03-$05                 DSP-1B   consensus [2][5]
//!     2DAN MORITA SHOUGI, type $F6            ST011    consensus [2][5]
//!     Any other, type $F6                     ST010    consensus [2][5]
//!     ```
//!
//!     - Many cartridges of the DSP-1B row left the factory with a DSP-1 or
//!       a DSP-1A (note 8). The two references take the later part for them
//!       and the first one for Pilotwings. The usual reason is that the
//!       demonstration flight of that game goes wrong with the results of
//!       the DSP-1B. That is a common report, not measured here (U-3075).
//!       MAME gives DSP-1 to all of them and separates DSP-2, 3 and 4 by
//!       the map mode and the licensee (single-source \[6]).
//!     - A `HiROM` board of mode $21 has the ports at $6000 and $7000. A
//!       `LoROM` board of mode $20 above 1 MiB has them at $60-6F, because
//!       its ROM fills the upper banks (single-source MAME \[6], board 2B3B
//!       \[4]). At or below 1 MiB they are at $30-3F, and at $20-3F on a board
//!       with RAM (1B3B and 1B5B \[4], `nec_dsp.rs` note 1). The header does
//!       not name the board (U-3075).
//!     - The RAM size field decides whether a DSP-n board has RAM (single-source
//!       bsnes \[5]). Type $05 has a battery (consensus \[2]\[5]).
//!       An `ST01x` board has no RAM of its own, and its battery keeps the
//!       4 KiB inside the chip.
//!     - The player supplies the program and the data of the part (note 9).
//!       A cartridge asks for its own part. The images of another DSP-1
//!       revision do not replace it.
//!
//! # Known unknowns
//!
//! - U-1570 — copier metadata and split-file variants beyond the admitted subset.
//! - U-1571 — headerless interleave provenance and collision corpus.
//! - U-1574 — DSP-1A canonical split-role identities.
//! - U-1575 — completeness of part-specific retail PCB attribution.
//! - U-1576 — ST011 and ST018 clock measurements.
//! - U-1577 — Super FX clock selection by silicon and region.
//! - U-1578 — Sharp S-RTC oscillator identification.
//! - U-3029 — Super FX package and RAM size when the header does not declare them.
//! - U-3075 — DSP-1 revision and `LoROM` port window of a cartridge known by its header only.
//!
//! # References
//!
//! 1. `TopEmu` M-SNES decisions and Stage 1 brief,
//!    <https://github.com/Tower-of-Power/topemu/issues/651> (D1–D12),
//!    <https://github.com/Tower-of-Power/topemu/issues/859>.
//! 2. `SourMesen`, Mesen2 `20ba206cef5ba207c21203176d02cb9f43dda9fb`,
//!    <https://github.com/SourMesen/Mesen2/tree/20ba206cef5ba207c21203176d02cb9f43dda9fb>.
//!    `Core/SNES/CartTypes.h:5–27`, `Core/SNES/BaseCartridge.cpp:60–99,125–340,450–525`
//!    (header rules of notes 10 and 11 at 230–334),
//!    `Core/Shared/FirmwareHelper.h:130–149`. Under `Core/SNES/Coprocessors/`:
//!    `DSP/NecDsp.cpp:26–68,98–114`, `SA1/Sa1.cpp:40–69,576–582,675–708`,
//!    `GSU/Gsu.cpp:45–91,310–330,570`, `ST018/St018.cpp:13–46,58–85`,
//!    `ST018/St018.h:16–17`, `CX4/Cx4.cpp:17–50`, `CX4/Cx4.Instructions.cpp:550–555,652–653`,
//!    `SDD1/Sdd1.cpp:20–39,56–74`, `SPC7110/Spc7110.cpp:27–54,98–121,299–313`,
//!    `SPC7110/Rtc4513.cpp:138–188`, `OBC1/Obc1.cpp:7–55`.
//! 3. `SNESdev`, [ROM header](https://snes.nesdev.org/wiki/ROM_header).
//! 4. ares `f14ca4059b788e1f8e57ccafa98d70b0bdfcb558`,
//!    <https://github.com/ares-emulator/ares/tree/f14ca4059b788e1f8e57ccafa98d70b0bdfcb558>.
//!    `mia/medium/super-famicom.cpp:220–245,305–421,552–586,763–917`,
//!    `mia/Database/Super Famicom Boards.bml:115–272,283–399,440–470,532–565,604–969`.
//! 5. Near, bsnes v115 `8e80d2f8a43e34a82931e25143b279e5fbcfaedc`,
//!    <https://github.com/bsnes-emu/bsnes/tree/v115>.
//!    `bsnes/heuristics/super-famicom.cpp:38–58,243–310,497–571`,
//!    `bsnes/target-bsnes/program/game.cpp:121–143,208–288`.
//! 6. MAME 0.289, `src/devices/bus/snes/snes_slot.cpp:364–394,398–640,925–951,1268–1279`,
//!    <https://github.com/mamedev/mame/blob/mame0289/src/devices/bus/snes/snes_slot.cpp>.
//!    The local `mame-for-ai` checkout `38d342ae00aeed50494d00697b8ca14d56c7bdc1`
//!    is automation. Its installed MAME reports 0.289. Source comparisons use the upstream tag.
//! 7. uCON64 format documentation and interoperability evidence,
//!    [FAQ](https://ucon64.sourceforge.io/ucon64/faq.html),
//!    [FFE](https://sourceforge.net/p/ucon64/svn/HEAD/tree/trunk/ucon64/src/backup/ffe.h) `ffe.h:30–66`,
//!    [FIG](https://sourceforge.net/p/ucon64/svn/HEAD/tree/trunk/ucon64/src/backup/fig.h) `fig.h:34–74`,
//!    [SNES](https://sourceforge.net/p/ucon64/svn/HEAD/tree/trunk/ucon64/src/console/snes.c)
//!    `snes.c:1347–1442,3858–3936,4385–4413`.
//! 8. MAME 0.289 CC0 [SNES software list](https://github.com/mamedev/mame/blob/mame0289/hash/snes.xml)
//!    `hash/snes.xml:1–361,3154–3611,11236–11247,13254–13279,15351–15407,18370–18384,19480–19510,25055–25810,29018–29045,30810–30837,35016–35037,36135–36154,62600–62607,63412–63422`.
//! 9. Snes Central [PCB survey](https://snescentral.com/pcblisting.php),
//!    [DSP packages](https://snescentral.com/chips.php?chiptype=DSPx),
//!    [Super FX packages](https://snescentral.com/chips.php?chiptype=SuperFX).
//! 10. ares preservation database at revision in \[4],
//!     `mia/Database/Super Famicom.bml:1–53` (schema and prototype separation).
//! 11. `TopEmu` `crates/top-content/src/patch.rs:26–79`, patch format descriptions.
//! 12. nocash, [board oscillator survey](https://forums.nesdev.org/viewtopic.php?p=120320),
//!     Fabien Sanglard, [Inside the Super Nintendo cartridges](https://fabiensanglard.net/snes_carts/),
//!     qwertymodo, [S-RTC oscillator identification](https://forums.nesdev.org/viewtopic.php?p=120364),
//!     Epson, [RTC-4513 product catalogue](https://download.epson-europe.com/pub/electronics-de/quartz/crystalmaster.pdf#page=17).
//!
//! Stage 1 author: gpt-6.2-sol. Source inspection only, using the published
//! accuracy models and stock clocks, with no runtime options changed or
//! runtime traces collected. snes9x was reserved for black-box comparison;
//! no authorized observation was available in this pass. No vendor source
//! or firmware bytes were opened. The Stage 1 author may also implement
//! #932 and the corresponding cartridge loader cuts.
//!
//! ## Fixture list
//!
//! - Encode one project-authored `LoROM` in linear `.sfc` and `.smc`, zero-prefix
//!   `.smc`, signed FFE `.swc`/`.smc`, and FIG `LoROM`. Normalize to the
//!   same PRG bytes. Copier forms retain different source digests.
//! - Encode synthetic `HiROM` with a FIG `HiROM` prefix and with Game Doctor
//!   and Super UFO envelopes. Recover the exact bank order in linear,
//!   split-halves and Game Doctor 24 Mbit inputs. Use distinct bytes in
//!   every block and check the whole payload, including split boundaries.
//! - Encode synthetic `ExHiROM` in Game Doctor extended order. Recover its
//!   first 4 MiB followed by the upper part, with header at $40FFC0.
//! - Admit the declared Super FX permutation and declared headerless
//!   split halves. Check block pairs, full payload, and that removing
//!   the declaration from the synthetic ambiguous case blocks admission.
//! - A 512-byte residue without recognized metadata, indistinguishable
//!   layout candidates, a multipart FIG, a tied board score and an
//!   `ExLoROM` candidate each give their specified typed diagnostic.
//! - With raw and prefix-retained IPS, BPS and UPS fixtures, reject the
//!   crossed declarations before writes. An IPS record whose offset fits
//!   both representations still requires the declared input. A corrupted
//!   BPS/UPS endpoint or patch CRC fails without publishing a result.
//! - Compose mock board candidates at all four tiers. Remove each higher
//!   tier in turn and observe the next board. Same PRG with two valid
//!   DSP revisions takes the one its board names. Removing its data role fails
//!   before construction. Bare `.bs` and `.st` require the named host.

mod bsx;
mod cx4;
mod msu1;
mod nec;
mod resolve;
mod sgb;
mod st018;
mod sufami_turbo;
mod xband;
#[cfg(any(feature = "board-exceptions", feature = "identify"))]
pub use bsx::verify_bsx_base_rom;
pub use bsx::{
    BSX_BASE_JP_REV1, BSX_BASE_JP_REV1_ROLE_ID, BSX_BASE_ROM_BYTES, BSX_FLASH_BLOCK_BYTES,
    BSX_FLASH_BYTES, BSX_PSRAM_BYTES, BSX_REQ_DRAGON_QUEST, BSX_REQ_EXCITEBIKE,
    BSX_REQ_FIRE_EMBLEM, BSX_REQ_FZERO_GP, BSX_REQ_FZERO_GP2, BSX_REQ_MARIO_COLLECTION,
    BSX_REQ_MARIO_USA, BSX_REQ_MARVELOUS, BSX_REQ_WAIWAI_DE_Q, BSX_REQ_ZELDA_AST,
    BSX_REQ_ZELDA_MAPS, BSX_TOWN_SRAM_BYTES, BsxBaseRomError, BsxBaseRomInput, BsxBaseRomSpec,
    BsxBootProfile, BsxBroadcastRequirement, BsxBroadcastStatus, BsxCatalogEntry, BsxDirectEntry,
    BsxDurableFlash, BsxExecutionTarget, BsxPackHeader, BsxPackInput, BsxPackKind, BsxPackMapMode,
    STOCK_BROADCAST_TITLES, VerifiedBsxBaseRom, classify_bsx_broadcast, parse_bsx_pack_header,
    verify_bsx_base_rom_with_hasher,
};
#[cfg(any(feature = "board-exceptions", feature = "identify"))]
pub use cx4::verify_cx4_firmware;
pub use cx4::{
    CANONICAL_CX4_DATA, CX4_DATA_ROM_BYTES, CX4_DATA_ROM_WORDS, CX4_DUAL_ROM_BYTES, CX4_PRAM_BYTES,
    CX4_RAM_BYTES, CX4_SINGLE_ROM_MAX_BYTES, Cx4BoardSpec, Cx4FirmwareError, Cx4FirmwareInput,
    Cx4FirmwareSpec, VerifiedCx4Firmware, pack_data_rom_word, unpack_data_rom_word,
    verify_cx4_firmware_with_hasher,
};
pub use msu1::{
    MSU1_BYTES_PER_FRAME, MSU1_EMPTY_SHA256, MSU1_MAX_DATA_LEN, MSU1_PCM_HEADER_LEN,
    MSU1_PCM_MAGIC, MSU1_REVISION, MSU1_SAMPLE_RATE, MSU1_SIGNATURE, Msu1DataDescriptor,
    Msu1Manifest, Msu1ManifestError, Msu1PcmError, Msu1PcmHeader, Msu1ReadError, Msu1Source,
    Msu1TrackDescriptor, ResidentMsu1Source, msu1_compatible_mapper, msu1_compatible_nec,
    parse_msu1_pcm_header,
};
#[cfg(any(feature = "board-exceptions", feature = "identify"))]
pub use nec::verify_nec_firmware;
pub use nec::{
    CANONICAL_NEC_PAIRS, NecBoardSpec, NecBusMap, NecBusTarget, NecChip, NecContainerEncoding,
    NecDataEncoding, NecFirmwareError, NecFirmwareInput, NecFirmwarePair, NecPart,
    NecProgramEncoding, NecRoleExpectation, NecRoleKind, PAIR_DSP1, PAIR_DSP1B, PAIR_DSP2,
    PAIR_DSP3, PAIR_DSP4, PAIR_ST010, PAIR_ST011, UPD7725_DATA_BYTES, UPD7725_PADDED_PROG_BYTES,
    UPD7725_PROG_BYTES, UPD7725_RAM_BYTES, UPD96050_DATA_BYTES, UPD96050_PADDED_PROG_BYTES,
    UPD96050_PROG_BYTES, UPD96050_RAM_BYTES, VerifiedNecFirmware, container_split_bytes,
    normalize_data, normalize_program, resolve_nec_revision, verify_nec_firmware_with_hasher,
};
pub use resolve::{
    BANK_64K, BLOCK_32K, BoardProfile, BoardTier, COPIER_HEADER_LEN, CopierHeaderKind,
    ExplicitLayout, HashBoardEntry, HeaderLocation, Interleave, InternalHeader,
    LayoutCandidateDiagnostic, MAX_EXHIROM, MAX_PLAIN_ROM, ManifestBoard, NormalizedLayout,
    SlotMediaRole, SnesResolveError, SramKind, deinterleave, inspect_copier_prefix,
    normalize_layout, resolve_board, resolve_header_fallback, score_headers, slot_media_role,
};
pub use sgb::{
    SGB1_BIOS_BYTES, SGB1_BIOS_V10, SGB1_BIOS_V11, SGB1_BIOS_V12, SGB1_V10_ROLE_ID,
    SGB1_V11_ROLE_ID, SGB1_V12_ROLE_ID, SGB2_BIOS_BYTES, SGB2_BIOS_V10, SGB2_V10_ROLE_ID,
    STOCK_SGB_BIOSES, SgbBiosError, SgbBiosInput, SgbBiosSpec, SgbModel, VerifiedSgbBios,
    stock_sgb_bios_spec, verify_sgb_bios_with_hasher, verify_stock_sgb_bios_with_hasher,
};
#[cfg(any(feature = "board-exceptions", feature = "identify"))]
pub use sgb::{verify_sgb_bios, verify_stock_sgb_bios};
#[cfg(any(feature = "board-exceptions", feature = "identify"))]
pub use st018::verify_st018_firmware;
pub use st018::{
    CANONICAL_ST018_FIRMWARE, ST018_CART_ROM_BYTES, ST018_COMBINED_ROM_BYTES, ST018_DATA_ROM_BYTES,
    ST018_PROGRAM_ROM_BYTES, ST018_SRAM_BYTES, St018BoardSpec, St018FirmwareError,
    St018FirmwareInput, St018FirmwareRole, St018FirmwareSpec, St018RomDigests,
    VerifiedSt018Firmware, verify_st018_firmware_with_hasher,
};
#[cfg(any(feature = "board-exceptions", feature = "identify"))]
pub use sufami_turbo::verify_sufami_bios;
pub use sufami_turbo::{
    SUFAMI_BIOS_BYTES, SUFAMI_BIOS_JP, SUFAMI_BIOS_JP_ROLE_ID, SUFAMI_HEADER_SRAM_UNITS_OFFSET,
    SUFAMI_MINI_HEADER_LEN, SUFAMI_ROM_PAGE_BYTES, SUFAMI_SLOT_MAX_ROM_BYTES,
    SUFAMI_SLOT_MAX_SRAM_BYTES, SUFAMI_SLOT_SRAM_UNIT_BYTES, SufamiBiosError, SufamiBiosInput,
    SufamiBiosSpec, SufamiSlotError, SufamiSlotHeader, SufamiSlotId, SufamiSlotInput,
    SufamiSlotSave, SufamiSramPolicy, ValidatedSufamiSlot, VerifiedSufamiBios,
    is_valid_sufami_rom_len, is_valid_sufami_sram_len, parse_sufami_slot_header,
    validate_sufami_slot, verify_sufami_bios_with_hasher,
};
pub use xband::{
    VerifiedXbandFirmware, XBAND_JP, XBAND_JP_BYTES, XBAND_JP_ROLE_ID, XBAND_SRAM_BYTES,
    XBAND_US_V101, XBAND_US_V101_BYTES, XBAND_US_V101_ROLE_ID, XbandFirmwareError,
    XbandFirmwareInput, XbandFirmwareProfile, XbandFirmwareSpec, identify_snes_xband_sha256,
    snes_xband_header_fingerprint, verify_stock_xband_firmware_with_hasher,
    verify_xband_firmware_with_hasher, xband_compatible_game_mapper, xband_compatible_nec,
};
#[cfg(any(feature = "board-exceptions", feature = "identify"))]
pub use xband::{verify_stock_xband_firmware, verify_xband_firmware};

/// Super FX package selected by the resolved cartridge profile (Super FX §8).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GsuRevision {
    MarioChip1,
    Gsu1,
    Gsu1A,
    Gsu2,
    Gsu2Sp1,
}

impl GsuRevision {
    /// The observed version byte, with the Stage 1 provisional values where
    /// individual packages have no measurement (U-3020).
    #[must_use]
    pub const fn version(self) -> u8 {
        match self {
            Self::MarioChip1 => 1,
            Self::Gsu1 | Self::Gsu1A | Self::Gsu2 | Self::Gsu2Sp1 => 4,
        }
    }

    /// Whether the board admits the CFGR fast multiplier bit.
    #[must_use]
    pub const fn fast_multiplier(self) -> bool {
        !matches!(self, Self::MarioChip1)
    }

    const fn tag(self) -> u8 {
        match self {
            Self::MarioChip1 => 0,
            Self::Gsu1 => 1,
            Self::Gsu1A => 2,
            Self::Gsu2 => 3,
            Self::Gsu2Sp1 => 4,
        }
    }
}
/// Cartridge wiring resolved before construction of the SNES board.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Mapper {
    /// `LoROM` with explicitly selected lower ROM mirrors and SRAM aperture.
    LoRom {
        lower_rom: bool,
        full_sram: bool,
    },
    HiRom,
    ExHiRom,
    /// SA-1 Super MMC wiring. A battery with no BW-RAM backs the 2 KiB I-RAM.
    Sa1 {
        battery: bool,
    },
    /// S-DD1 MMC and DMA decompressor, with optional 8 KiB battery SRAM.
    Sdd1,
    /// SPC7110 and its optional Epson RTC-4513.
    Spc7110 {
        rtc: bool,
    },
    /// OBC1 sprite staging ASIC. The SHVC-2E3M-01 board decodes additional mirrors.
    Obc1 {
        mirrors: bool,
    },
    /// `ExHiROM` with the Sharp S-RTC serial clock.
    SharpRtc,
    /// Explicit or verified Super FX board with shared Game Pak RAM.
    SuperFx {
        revision: GsuRevision,
        battery: bool,
    },
    /// Capcom Cx4 (`HG51B169`) board (`SHVC-1DC0N-01` single-ROM or `SHVC-2DC0N-01` two-ROM).
    Cx4 {
        two_rom: bool,
    },
    /// Seta ST018 on the battery-backed SHVC-1DE3B-01 board.
    St018,
    /// Satellaview (BS-X) MCC cartridge composition (offline profile).
    Bsx {
        receiver: bool,
        direct: bool,
    },
    /// Bandai Sufami Turbo (`PT-923`) adapter with ordered Slot A / Slot B sockets.
    SufamiTurbo {
        slot_a: bool,
        slot_b: bool,
    },
    /// Super Game Boy / Super Game Boy 2 (`SGB-N-10`/`SGB-R-10` or `SHVC-SGB2-01`) adapter.
    Sgb {
        sgb2: bool,
    },
}

impl Mapper {
    /// Extents accepted by the board wiring. This accepts normalized bytes only.
    #[must_use]
    pub const fn accepts(self, rom: usize, sram: usize) -> bool {
        if let Self::Bsx { .. } = self {
            return rom > 0 && rom <= 0x10_0000 && rom % 0x8000 == 0 && sram == 0x8000;
        }
        if let Self::SufamiTurbo { .. } = self {
            return rom > 0 && rom <= SUFAMI_BIOS_BYTES && rom % 0x8000 == 0 && sram == 0;
        }
        if let Self::Sgb { sgb2 } = self {
            let max_rom = if sgb2 {
                SGB2_BIOS_BYTES
            } else {
                SGB1_BIOS_BYTES
            };
            return rom > 0 && rom <= max_rom && rom % 0x8000 == 0 && sram == 0;
        }
        if let Self::SuperFx { revision, battery } = self {
            return rom > 0
                && match revision {
                    GsuRevision::MarioChip1 => !battery && rom <= 0x10_0000 && sram == 0x8000,
                    GsuRevision::Gsu1 | GsuRevision::Gsu1A => {
                        rom <= 0x10_0000 && matches!(sram, 0x8000 | 0x1_0000)
                    }
                    GsuRevision::Gsu2 | GsuRevision::Gsu2Sp1 => {
                        rom <= 0x20_0000 && matches!(sram, 0x8000 | 0x1_0000 | 0x2_0000)
                    }
                };
        }
        if let Self::Cx4 { .. } = self {
            return rom > 0 && rom <= 0x20_0000 && sram == 0;
        }
        let rom_ok = match self {
            Self::St018 => return rom == ST018_CART_ROM_BYTES && sram == ST018_SRAM_BYTES,
            Self::Sdd1 => return rom > 0 && rom <= 0x80_0000 && matches!(sram, 0 | 0x2000),
            Self::Spc7110 { .. } => {
                return matches!(rom, 0x20_0000 | 0x30_0000 | 0x50_0000) && sram == 0x2000;
            }
            Self::Obc1 { .. } => return rom > 0 && rom <= 0x40_0000 && sram == 0x2000,
            Self::SharpRtc | Self::ExHiRom => rom > 0x40_0000 && rom <= 0x80_0000,
            Self::LoRom { .. } | Self::HiRom => rom > 0 && rom <= 0x40_0000,
            Self::Sa1 { .. } => rom > 0 && rom <= 0x80_0000,
            Self::SuperFx { .. }
            | Self::Cx4 { .. }
            | Self::Bsx { .. }
            | Self::SufamiTurbo { .. }
            | Self::Sgb { .. } => false,
        };
        let maximum_sram = match self {
            Self::LoRom {
                full_sram: true, ..
            } => 0x10_0000,
            Self::LoRom { .. } | Self::ExHiRom | Self::SharpRtc => 0x8_0000,
            Self::HiRom | Self::Sa1 { .. } => 0x4_0000,
            Self::SuperFx { .. }
            | Self::Cx4 { .. }
            | Self::Bsx { .. }
            | Self::St018
            | Self::SufamiTurbo { .. }
            | Self::Sgb { .. }
            | Self::Sdd1
            | Self::Spc7110 { .. }
            | Self::Obc1 { .. } => 0,
        };
        rom_ok && (sram == 0 || sram.is_power_of_two() && sram <= maximum_sram)
    }

    /// Decode Cx4 wiring identifiers (`0x30` single-ROM, `0x31` two-ROM).
    #[must_use]
    pub const fn from_cx4_identity(tag: u8) -> Option<Self> {
        match tag {
            0x30 => Some(Self::Cx4 { two_rom: false }),
            0x31 => Some(Self::Cx4 { two_rom: true }),
            _ => None,
        }
    }

    /// Decode the ST018 board identity.
    #[must_use]
    pub const fn from_st018_identity(tag: u8) -> Option<Self> {
        if tag == 0x78 { Some(Self::St018) } else { None }
    }

    /// Decode BS-X wiring identifiers (`0x60..=0x63`) used by movie and state identities.
    #[must_use]
    pub const fn from_bsx_identity(tag: u8) -> Option<Self> {
        match tag {
            0x60..=0x63 => Some(Self::Bsx {
                receiver: (tag & 1) != 0,
                direct: (tag & 2) != 0,
            }),
            _ => None,
        }
    }

    /// Decode Sufami Turbo wiring identifiers (`0x70..=0x73`) used by movie and state identities.
    #[must_use]
    pub const fn from_sufami_turbo_identity(tag: u8) -> Option<Self> {
        match tag {
            0x70..=0x73 => Some(Self::SufamiTurbo {
                slot_a: (tag & 1) != 0,
                slot_b: (tag & 2) != 0,
            }),
            _ => None,
        }
    }

    /// Decode Super Game Boy wiring identifiers (`0x80` SGB1, `0x81` SGB2).
    #[must_use]
    pub const fn from_sgb_identity(tag: u8) -> Option<Self> {
        match tag {
            0x80 => Some(Self::Sgb { sgb2: false }),
            0x81 => Some(Self::Sgb { sgb2: true }),
            _ => None,
        }
    }

    /// Decode Super FX wiring identifiers used by movie and state identities.
    #[must_use]
    pub const fn from_super_fx_identity(tag: u8) -> Option<Self> {
        let revision = match tag {
            0x40 => GsuRevision::MarioChip1,
            0x42 | 0x43 => GsuRevision::Gsu1,
            0x44 | 0x45 => GsuRevision::Gsu1A,
            0x46 | 0x47 => GsuRevision::Gsu2,
            0x48 | 0x49 => GsuRevision::Gsu2Sp1,
            _ => return None,
        };
        Some(Self::SuperFx {
            revision,
            battery: tag & 1 != 0,
        })
    }

    /// Whether normalization uses the `HiROM` header and interleave family.
    #[must_use]
    pub const fn hirom_family(self) -> bool {
        matches!(
            self,
            Self::HiRom | Self::ExHiRom | Self::Spc7110 { .. } | Self::SharpRtc
        )
    }

    /// Stable wiring descriptor for machine identity.
    #[must_use]
    pub const fn identity(self) -> u8 {
        match self {
            Self::LoRom {
                lower_rom,
                full_sram,
            } => match (lower_rom, full_sram) {
                (false, false) => 0,
                (true, false) => 1,
                (false, true) => 2,
                (true, true) => 3,
            },
            Self::HiRom => 4,
            Self::ExHiRom => 5,
            Self::Sa1 { battery: false } => 0x20,
            Self::Sa1 { battery: true } => 0x21,
            Self::Cx4 { two_rom: false } => 0x30,
            Self::Cx4 { two_rom: true } => 0x31,
            Self::St018 => 0x78,
            Self::Sdd1 => 0x50,
            Self::Spc7110 { rtc: false } => 0x51,
            Self::Spc7110 { rtc: true } => 0x52,
            Self::Obc1 { mirrors: false } => 0x53,
            Self::Obc1 { mirrors: true } => 0x54,
            Self::SharpRtc => 0x55,
            Self::SuperFx { revision, battery } => {
                0x40 + 2 * revision.tag() + if battery { 1 } else { 0 }
            }
            Self::Bsx { receiver, direct } => {
                0x60 + if receiver { 1 } else { 0 } + if direct { 2 } else { 0 }
            }
            Self::SufamiTurbo { slot_a, slot_b } => {
                0x70 + if slot_a { 1 } else { 0 } + if slot_b { 2 } else { 0 }
            }
            Self::Sgb { sgb2: false } => 0x80,
            Self::Sgb { sgb2: true } => 0x81,
        }
    }
}
