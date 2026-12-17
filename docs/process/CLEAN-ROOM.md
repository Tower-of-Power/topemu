# Knowledge policy: learn from everyone, copy from no one

Tower of Power's code is written by us. Other emulators, FPGA cores and
documents are **evidence about hardware behaviour**, not a code source.

## The two-stage pipeline

1. **Research → spec.** A research agent reads references (manuals, die-shot
   analyses, test ROMs, emulator source, FPGA HDL, forum threads) and writes a
   **behaviour spec**. For new hardware documentation, use the device's
   source comments as described below. A spec describes what the hardware
   does — registers, timings, edge cases, ordering — in prose, tables and
   pseudo-code. Every claim carries a citation and a confidence level (below).
2. **Spec → code.** An implementation agent writes code from the spec and the
   tests, **without the reference source open**. If the spec is insufficient,
   the implementer files a question against the spec; it does not go read
   another emulator's code to fill the gap.

The same agent may not do stage 1 and stage 2 for the same component in the
same session.

## Writing hardware documentation

Start the device crate's main source file with a rustdoc module header
(`//!`), following the [Sega PSG pilot](../../crates/top-psg/src/lib.rs).
Use the following section order.

1. A title line with the chip name and part numbers.
2. **Used in** with systems and board revisions.
3. **Overview** with chip function, clock source and divider, and outputs.
4. **Register / port map** with a compact ASCII table of reads, writes and bit fields.
5. **Behaviour and quirks** with numbered notes, numbered citations such
   as `[3][5]`, and the evidence's confidence level when it is not official.
6. **Known unknowns** with one line per `U-NNNN` entry.
7. **References** with numbered titles, authors or publishers, URLs and
   pinned commits where applicable.

Put details specific to a function, type or constant in its `///` comment,
using the same citation numbers. Escape the opening bracket of numeric
citations in Rust comments (for example `\[3]\[5]`) so rustdoc displays
them as text. Put board routing and mixing evidence in the corresponding
audio source file. Git records research and review provenance.
Existing standalone specs can still use the [Markdown template](../specs/TEMPLATE.md).

## What a spec may and may not contain

- ✅ Behaviour, timings, register maps, state machines, truth tables,
  constants that are hardware facts (clock dividers, cycle counts, table values
  measured from silicon).
- ✅ Citations: `ref: <emulator>@<commit>:<path>:<lines>` / manual + page /
  test ROM + result / forum URL.
- ✅ Divergences: "ares does X, BlastEm does Y, the manual says Z".
- ❌ Pasted source code, or pseudo-code that is a line-by-line transliteration
  of someone's implementation.
- ❌ Copied comments or identifiers that only exist in one emulator's code.

## Existing emulators are the baseline (owner, 2026-12-09)

Decades of emulator work are the starting point, not something to rediscover.
When manuals are silent or incomplete:

- If accurate emulators agree, the spec adopts that behaviour as the
  contract (`consensus`) and implementation proceeds.
- If they differ, the spec adopts the **reference emulator** for that system
  (table below) as the contract (`single-source (<name>)`). It records the
  divergence and implementation proceeds.
- An `unknowns/` entry records only what no reference settles, or a choice
  that a hardware test should confirm later. It never blocks implementation
  when an emulator already models the behaviour.

Reference emulators (owner, 2026-12-09; Neo Geo CD row added by the orchestrator under the owner's delegation, 2026-12-11; Neo Geo Pocket and NES / Famicom / Famicom Disk System rows added the same way, 2026-12-17; Atari 2600 row added the same way, 2026-12-17):

| Scope | Reference | Then compare with |
|---|---|---|
| Mega Drive / Genesis | BlastEm | Genesis Plus GX, Exodus, ares |
| 32X | ares | PicoDrive, Ymir (SH-2), Genesis Plus GX fork |
| Mega CD / Sega CD | Genesis Plus GX | ares, BlastEm, MAME |
| 8-bit: SMS, GG, SG-1000, SC-3000 | Cega (https://gitlab.com/jgemu/cega) | Genesis Plus GX, MAME, Emulicious (black box) |
| Neo Geo CD / CDZ (and the shared Neo Geo chips: LSPC2, YM2610) | Geolith (https://github.com/libretro/geolith-libretro) | neocd_libretro, MAME (`neocd`/`neocdz`), FBNeo |
| Neo Geo Pocket / Pocket Color (TLCS-900/H, K1GE/K2GE, T6W28) | ares (https://github.com/ares-emulator/ares) | Mednafen (`ngp`), MAME (`ngp`/`ngpc`), RACE |
| NES / Famicom / Famicom Disk System | [Mesen2](https://github.com/SourMesen/Mesen2) ([`b9fa69ddc6d0a331fb103fdb5eef6904305703c2`](https://github.com/SourMesen/Mesen2/commit/b9fa69ddc6d0a331fb103fdb5eef6904305703c2)) | puNES, Nestopia UE, ares, MAME |
| Atari 2600 (6507, TIA, RIOT and cartridge schemes) | Stella (https://github.com/stella-emu/stella) | Gopher2600, MAME (`a2600`). CPU vectors: SingleStepTests `6502` (NMOS, decimal mode). Supercharger with its real BIOS and tape signal: MAME and hardware documentation, because Stella loads Supercharger images at a high level. |
| Cross-system composition (the "tower": MD + CD + 32X together) | ares | the per-system references above |

The per-system reference decides behaviour inside one system. ares decides how
the systems connect. A spec then lists where the reference differs from the
others and what our own research should check.

Afterwards, our own research looks for defects and missing behaviour in
that baseline: hardware measurements, test ROMs, owner reports. Code is
still ours. The two-stage pipeline above, with no pasted or transliterated
code, still applies.

## Original vendor source (owner, 2026-12-11)

Original source from the era — for example the Catapult XBAND source that has
circulated publicly for years — is evidence like any other reference: we learn
from it and never use it. The two-stage pipeline applies with these extra
rules:

- Only a research agent opens it. The spec cites it as
  `ref: <archive name> <path inside the archive>` with confidence
  `official (vendor source)` for what the vendor's own code does; whether the
  hardware behaves that way still follows the normal levels.
- Nothing from it enters the repository, issues or pull requests:
  no source text, comments, identifiers, file excerpts, tables, binaries or
  data files (ROMs, patches, resources). Specs describe behaviour in our own
  words, like every other spec.
- An agent that has read it never implements the component it read about.
  Record the exposure in the spec's provenance note.
- Data the vendor shipped to users (for example XBAND game patches) is user
  content: the emulator may load it from the user's own files at run time,
  never bundled.

## Confidence levels

| level | meaning |
|---|---|
| `hw-measured` | measured on real hardware (test ROM result, logic-analyser capture, die analysis) with a source |
| `official` | stated in Sega/Hitachi/Yamaha/Sanyo/Ricoh documentation |
| `consensus` | ≥ 2 independent, accuracy-focused implementations agree and nothing contradicts them |
| `single-source` | one implementation or one forum post; treat as a lead |
| `unknown` | nobody knows yet → also add to `docs/unknowns/` |

A test ROM's built-in expectations are `hw-measured` only when a run log on
named hardware is published (or archived by us) for those exact values.
Otherwise they are the author's claim: `single-source` (orchestrator rule,
2026-11-30, applied first to mcd-verificator).

When a die-derived model (fx68k, Nuked-*) and an emulator-generated vector
set disagree, the core follows the die-derived model by default, the
affected vectors become per-corpus exception entries naming the divergence,
and an unknown tracks silicon confirmation (orchestrator rule, 2026-11-30,
applied first to 68000 address-error frames).

Code may implement `single-source` behaviour, but the test that covers it is
tagged as such, so we know which green tests are only "agrees with X".

## Licences of references

Reading is fine for every reference. Licences of references are informational
only: we use their knowledge, never their code, and every line is rewritten by
us (owner, 2026-11-29).

## Where knowledge goes

Record specs, divergence notes and hardware measurements in this repository.
Keep ROMs, BIOS files, disc images, extracted assets and dumps out of the project.
