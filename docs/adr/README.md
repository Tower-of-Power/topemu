<!-- SPDX-License-Identifier: MPL-2.0 -->
# Architecture decision records

An ADR records one architecture decision, the reasons for it and what it
costs. Start from [TEMPLATE.md](TEMPLATE.md).

## When one is needed

Write an ADR for a decision that other code will depend on and that is
expensive to reverse:

- a contract shared by several crates or families, such as timebase, state,
  scheduling, presentation or the frontend boundary
- a new system family (its domain, crates, composition and scope)
- a new physical composition or connection between machines
- a technology choice for the product, such as a toolkit or a file format

A bug fix, a refactor inside one crate, or a hardware rule does not need one.
Hardware rules go in the module header of the source that implements them,
unanswered hardware questions in [the unknowns ledger](../unknowns/README.md),
and workarounds in [the hack registry](../process/HACKS.md).

## Rules

1. **Numbering.** The file is `NNNN-<slug>.md`. Take the next free number
   after checking `main` and the open pull requests. The number is yours when
   the pull request merges. If another ADR merges with it first, rename your
   file and update its references. Never reuse a number. ADR-0001 predates
   this repository and is not published here, although other ADRs cite it.
   A number in the [reserved table](#reserved-numbers) is taken: skip it.
2. **Status.** The status line says one of:
   - `Proposed`: open for review. Nothing may rely on it yet.
   - `Accepted`: the decision binds. It does not mean the code exists.
   - `Superseded by ADR-NNNN`: another ADR replaced it. The text stays.

   Add the date and who decided. A decision with separate parts can give each
   part its own state, as [ADR-0009](0009-start-rule.md) does.
3. **Acceptance.** The owner accepts an ADR, or whoever holds the owner's
   delegation, after one independent review.
4. **Amendments.** Do not rewrite an accepted decision. A change of decision
   goes in a new ADR that names the sections it amends, and the old ADR's
   status line gains a link to it. A small clarification, a retirement or a
   scope change may go in place as a dated note beside the original text, or
   as a dated `Amendment` section near the top. The original text stays
   readable, and the status line mentions the note.
5. **Evidence.** Cite code by repository path, and hardware claims with a
   [confidence level](../process/CLEAN-ROOM.md). Mark what was not built, run
   or checked as **UNVERIFIED**.


## Reserved numbers

Several families are being planned at once. Each one's family ADR has its
number here before it is written, so that two pull requests cannot pick the
same one. A row leaves the table when its ADR merges. The slug is the one in
`docs/research/<slug>/` and in the family's lock file `schemas/<slug>.lock`.

| Number | Reserved for | Slug |
| --- | --- | --- |
| 0045 | ColecoVision family | `coleco` |
| 0046 | Virtual Boy family | `vb` |
| 0047 | Magnavox Odyssey family | `odyssey` |
| 0048 | Odyssey² and Videopac family | `odyssey2` |
| 0049 | Fairchild Channel F family | `channelf` |
| 0050 | Intellivision family | `intv` |
| 0051 | WonderSwan family | `wswan` |
| 0052 | Game.com family | `gamecom` |
| 0053 | PlayStation family | `psx` |
| 0054 | CD-i family | `cdi` |
| 0055 | FM Towns Marty family | `marty` |
| 0056 | Saturn family | `saturn` |
| 0057 | Amiga CD32 family | `cd32` |
| 0058 | Pippin family | `pippin` |
| 0059 | Nintendo 64 family | `n64` |
| 0060 | Dreamcast family | `dc` |
| 0061 | N-Gage family | `ngage` |
| 0062 | Zeebo family | `zeebo` |

A family ADR fixes, for its family: the time domain (an existing
`DomainId` when the master clock lies on a grid that already has one, a new
one otherwise), the machine tag, the lock file, the crates and their layers,
what the first milestone composes, and what is out of scope. The next free
number for any other ADR is 0063.
