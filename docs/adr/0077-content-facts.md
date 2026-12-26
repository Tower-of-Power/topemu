<!-- SPDX-License-Identifier: MPL-2.0 -->
# ADR-0077 — Hardware facts by content hash

- Status: Accepted, 2026-12-26, by the architecture guardian under the owner's delegation
- Date: 2026-12-26
- Deciders: the architecture guardian under the owner's delegation
- Inputs: #3379, #3062, [ADR-0042](0042-movie-container.md) §2.4,
  [ADR-0066](0066-content-identity-and-media-list.md) §2.3, §2.6 and §2.14,
  [ADR-0069](0069-session-clock.md), [ADR-0070](0070-save-media.md),
  Nintendo 64 plan D12 and G7, PlayStation
  plan D10 and KG8, Odyssey² plan gap 3

## Context

A Nintendo 64 cartridge can have a clock even when its header says nothing
about one. A player's correction to the clock must preserve the evidence
for the save chip. On PlayStation the second disc can require subchannel
data even when the first needs none. A single answer for the playlist
loses that distinction.

The Nintendo 64 already has a PCB inventory in
`crates/top-n64/src/save_table.rs`. The start reads the homebrew header
before consulting it (`crates/top-runtime/src/launch/n64.rs`). Other
families have their own resolvers, including the Atari 5200 in
`crates/top-cart/src/a5200/facts.rs`. Each uses its own evidence rules.

## Decision

1. **One format for reviewed facts and user overrides.** The host reads
   each file once with `top_content::facts::Table::load`. A `Catalogue`
   keeps the two tables separate. Missing files use empty tables.
   The host chooses their locations. A machine receives only the resulting
   hardware and media. It never opens a file or consults the catalogue.

   Version 1 is UTF-8 TOML, limited to 4 MiB per file. This example uses
   synthetic hashes.

   ```toml
   version = 1

   [[n64]]
   hash = "1111111111111111111111111111111111111111"
   source = "Synthetic board survey, revision 1"
   confidence = "single-source"
   facts = { clock = true, expansion = "optional", accessories = ["rumble-pak"] }

   [[psx]]
   hash = "2222222222222222222222222222222222222222"
   source = "Synthetic release notes, revision 2"
   confidence = "single-source"
   facts = { subchannel = true, disc_set = { id = "pair", number = 2, count = 2 }, pad = "analog" }
   ```

2. **One row per system and hash in each file.** The section fixes the hash
   scheme. Hex is case insensitive. Reject the entire file for a duplicate,
   an unsupported version, an unknown field, a bad value, an empty source or
   a row without facts. Each row cites its evidence, including the revision
   for published data. Use the [clean-room levels](../process/CLEAN-ROOM.md)
   `hw-measured`, `official`, `consensus` or `single-source`. Omit unknown
   fields. Never include media, code, patches or subchannel bytes.

3. **Resolve each field independently.** An explicit launch option wins,
   then the user's row, evidence read from the cartridge, the family's
   verified inventory, the reviewed row and finally the family's default.
   The winning field keeps its provenance. Confidence describes evidence
   and never sorts competing rows. A list or a set membership is one field.
   Omitting a field inherits it. Explicit `false`, `"none"` and `[]` replace
   a value. Removing the user's row restores automatic selection.

4. **Nintendo 64.** Use the SHA-1 of all the resulting cartridge bytes in
   console order, as the PCB table does. Keep the existing SHA-256 of the
   original file for the settings and save keys. The `ED` header declares
   save memory (`crates/top-cart/src/n64.rs`). The boot code can identify
   the CIC (`crates/top-n64/src/cic.rs`). Preserve the existing refusal for
   an unidentified CIC [U-5163](../unknowns/U-5163-n64-unknown-boot-codes.md).

   | Field | Values |
   | --- | --- |
   | `save` | `none`, `eeprom-4k`, `eeprom-16k`, `sram`, `sram-banked`, `flash` (family default model), or a specific flash chip as below |
   | `cic` | Integer 6101, 6102, 7102, 6103, 6105 or 6106. The family also accepts 7101, 7103, 7105 and 7106 as equivalents of 6102, 6103, 6105 and 6106. |
   | `clock` | Boolean, presence of the cartridge clock. Its start time follows ADR-0069. |
   | `expansion` | `required`, `optional`, `unused` or `incompatible`. Automatic selection keeps the host default (expansion fitted) unless incompatible. |
   | `accessories` | A list without repeats drawn from `controller-pak`, `rumble-pak`, `transfer-pak`, `mouse` and `voice`. Support alone never attaches a device. |

   The existing `n64.expansion_pak` setting offers on and off. A host that
   adds automatic selection passes no explicit value for that choice.

5. **PlayStation.** Use `ResidentDisc::data_track_raw_sha1()`, the SHA-1
   of the 2,352 main-channel bytes of each program sector of data track 1
   from INDEX 01 in order (`crates/top-content/src/disc/stream.rs:163-192`).
   This covers the full Mode 2 payload. A CUE/BIN with or without an SBI
   or LSD sidecar and a CHD with the same track and embedded subcode
   share one row. The importer already computes this hash. Where it has
   no raw track hash, including a cooked image or a replaced data track,
   return unknown. A fact specific to another track or to the subcode
   cannot be asserted for releases sharing the same raw data track.

   For a `sony.psx` content list count only the `disc` roles, starting at
   zero. Require scheme 2 and the selected imported disc's full fingerprint
   at that position before consulting its raw track hash. The full
   fingerprint can change with subcode. Keep it in the content list.
   The raw hash alone cannot identify the mounted medium for replay.

   | Field | Values |
   | --- | --- |
   | `subchannel` | Boolean, whether the title needs real subchannel data. The importer remains responsible for reading it. |
   | `disc_set` | A non-blank `id`, a one-based `number` and a `count` with 1 ≤ number ≤ count ≤ 255. Use `"none"` for a standalone release. The mounted order always comes from the actual set. |
   | `pad` | `digital`, `analog` or `dual-shock`. The requirement neither supplies a device nor changes a controller setting. |

6. **Bind what was fitted.** A fact that changes the machine must resolve
   before opening saves and constructing the launch. State identity binds
   the resulting machine. The movie must carry the same resolved values in
   the console boot record, media or port settings and refuse a mismatch
   before replay. Never hash a table, row, source, confidence or file path
   into the media, settings or save keys.

   The Nintendo 64 projection in `crates/top-content/src/facts/n64.rs`
   supplies the launch fields already bound by
   `crates/top-machine-n64/src/state.rs:89-117` and the ADR-0042 boot pair
   `n64.hardware`. Its five bytes are save kind, flash model, CIC, clock
   fitted and expansion fitted. Booleans are 0 or 1. Tags start at zero
   in the order below and are append-only.

   | Byte | Tags in order |
   | --- | --- |
   | Save | none, EEPROM 4K, EEPROM 16K, SRAM, banked SRAM, flash |
   | Flash | `mx29l0000`, `mx29l0001`, `mx29l1100`, `mx29l1101a`, `mx29l1101b`, `mx29l1101c`, `mn63f8mpn`. Zero for other save kinds. |
   | CIC | 6101, 6102, 7102, 6103, 6105, 6106 |

   PlayStation requirements are advisory. Actual subchannel content,
   mounted media and connected devices bind through the family's normal
   state and movie rules. A disc set label has no such effect.

7. **Names remain presentation data.** ADR-0066 §2.14 already gives the
   published games database a sourced list of names per digest.
   `apps/top-app/src/family/odyssey2.rs` chooses the order of regions for
   the selected model. `crates/top-ui/src/game_list/names.rs` picks the
   first available name. A hardware file cannot override a title.

## Consequences

Host lookup costs one indexed lookup per table plus any uncached hashing at
load. Execution and restore do no lookup. Existing resolvers, state layouts,
movie versions, settings and saves stay unchanged. A different fitted chip
can make a previous state or recording incompatible, as a manual choice can.

## Alternatives considered

- A whole-row override loses unrelated facts when the user corrects one.
- A full disc fingerprint as a catalogue key loses the subchannel requirement
  precisely when the supplied subcode differs from the catalogued copy.
- A new inventory of every board duplicates the family's verified data.
- Selecting hardware from the published names database would let a library
  refresh change a machine and its compatibility with saved states.

## Acceptance tests

`crates/top-content/tests/facts.rs` checks invalid files, overrides,
header and PCB precedence, cartridge byte order, actual machine identity,
movie boot bytes and disc selection by profile, role, scheme and index.
One synthetic Mode 2 program gives the same facts with bare CUE/BIN, SBI,
LSD and embedded CHD subcode while retaining different media identities.
The existing `the_name_shown_follows_the_regions_of_the_game` test in
`crates/top-ui/src/game_list.rs` covers the regional names and search.

## Unverified and open questions

**UNVERIFIED** with retail media. The shared API adds no new inventory.
Choosing a file location, using the API in desktop launches and recording
full Nintendo 64 and PlayStation movies belong to their host integrations.
