<!-- SPDX-License-Identifier: MPL-2.0 -->
Existing standalone specs use this template. For new hardware documentation,
see [Writing hardware documentation](../process/CLEAN-ROOM.md#writing-hardware-documentation).

# Spec — <system>/<chip>: <short title>

Behaviour spec written under the clean-room policy
(`docs/process/CLEAN-ROOM.md`): this document describes what the hardware
does, with evidence. It contains no pasted source code and no line-by-line
transliteration of another implementation. Implementation works from this
spec and its tests; the reference sources cited here may be read, never copied.

- System / chip: <e.g. `md` / `top-md-vdp`>
- Status: draft | reviewed | implemented

## Behaviour

<Registers, timings, state machines, edge cases and ordering, in prose,
tables and pseudo-code. Constants that are hardware facts (clock dividers,
cycle counts, measured table values) belong here.>

## Claims, citations and confidence

Every hardware claim carries a citation and one confidence level:

| # | Claim | Citation | Confidence |
|---|-------|----------|------------|
| 1 | <one falsifiable claim> | <see format below> | `official` |

Citation format (one of):

- `ref: <emulator>@<commit>:<path>:<lines>` — e.g. `ref: ares@0123abc:ares/md/vdp/vdp.cpp:120-140`
- `<manual> + page/section` — e.g. `Hitachi SH7604 Hardware Manual, §8.5.3`
- `<test ROM> + result` — name/hash only, never the ROM itself
- forum/documentation URL

Confidence levels (from `docs/process/CLEAN-ROOM.md`):

| level | meaning |
|---|---|
| `hw-measured` | measured on real hardware (test ROM result, logic-analyser capture, die analysis) with a source |
| `official` | stated in Sega/Hitachi/Yamaha/Sanyo/Ricoh documentation |
| `consensus` | ≥ 2 independent, accuracy-focused implementations agree and nothing contradicts them |
| `single-source` | one implementation or one forum post; treat as a lead |
| `unknown` | nobody knows yet → also add an entry under `docs/unknowns/` and link it here |

Code may implement `single-source` behaviour, but its test is tagged as
such. A claim tagged `unknown` must link its `docs/unknowns/U-NNNN-*.md`
entry instead of guessing.

## Divergences

<Where references disagree: "ares does X, BlastEm does Y, the manual says
Z", each with its citation and confidence. Unresolved divergences go to
`docs/unknowns/`, not to a coin flip.>

## Open questions

- <Question> → `docs/unknowns/U-NNNN-<slug>.md`

## Test expectations

<Which single-step vectors, test ROMs or lockstep properties would prove or
refute this spec, and the confidence tag each test inherits.>
