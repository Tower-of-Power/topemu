# Unknowns ledger

"I don't know" beats a confident guess. When evidence for a behaviour is
missing or contradictory, record it here instead of picking an answer.

## Filing an unknown

Add one new file, `docs/unknowns/U-NNNN-<slug>.md`, and nothing else. **Do not edit or regenerate
[INDEX.md](INDEX.md)**: it is a snapshot generated from these files, which the maintainer refreshes
periodically.

1. Take a free number from your plan's range in [RANGES.md](RANGES.md), inside the sub-range of your
   component. `python3 tools/unknowns_index.py --free` lists the free ones. Look at the open pull
   requests of your plan too: they may already use a number that is not merged yet.
2. Start the file with this header, on the first line:

   ```markdown
   ---
   system: md / 32x
   component: VDP status
   question: "What does the status register return while DMA runs?"
   impact: high
   impact_note: "boot-critical poll loops"
   filed_from: "[VDP specification](../../crates/top-vdp/src/lib.rs) (issue #123)"
   ---
   <!-- SPDX-License-Identifier: MPL-2.0 -->
   # U-NNNN — Short title
   ```

3. Run `python3 tools/unknowns_index.py --check`. `tools/arch_lint.py` runs the same check. If
   another pull request merged your number first, rename your file and update its references.

| Field | Content |
|---|---|
| `system` | Platform tags from the Systems column of your range, separated by `/` or `,`. `all` = the question spans every system composition (arbiter ties, reset phase); it fits only a range whose Systems column is `any`. |
| `component` | The chip, board or feature. |
| `question` | One line that states what is not known. |
| `impact` | `high` = blocks or misleads a whole subsystem or the priority homebrew workloads; `medium` = wrong behaviour in a bounded feature; `low` = edge case, single title, or diagnostic only; `resolved` = answered, only a console check remains; `unrated` = no level assigned (older entries; rate new ones). |
| `impact_note` | Optional: what depends on it, in a few words. |
| `filed_from` | Optional: the specification or issue that raised it. Links are relative to this folder. |

Each value is one line. Put it in double quotes, with `\"` and `\\` for a quote and a backslash;
only simple words can go without quotes. When an unknown is settled or changes, edit its own file,
header included.

A new plan reserves its range once, by adding one row to [RANGES.md](RANGES.md).

## File content

After the header, each file has

- **Question** — what exactly is not known.
- **Why it matters** — which titles / homebrew / features depend on it.
- **What the references say** — each source and what it claims, with its
  confidence level (see `docs/process/CLEAN-ROOM.md`).
- **How it could be settled** — test ROM design, document to look for, or a
  real-hardware measurement (queued for when the hardware lab exists).
- **Current implementation choice** — what the code does meanwhile, and the
  hack id if it is a hack.

`HARDWARE-LAB-QUEUE.md` (created when the first entry exists) collects
measurements to run once the real-hardware rig is available.

Where sources conflict (notably the SH-2 SCI wiring and the load-use rule), the file records the
conflict instead of picking a side. Duplicate questions are merged into one file that names every
source that raised them. Owner decisions (stack, licence, scope) are not unknowns and do not belong
here.

## Citations of `docs/research/`

Many files here cite reports under `docs/research/`, such as `docs/research/docs-census.md`. Only a
few reports are published in that folder. A citation of any other report there refers to
unpublished research notes, so its missing path is not a link to repair. The confidence level beside
the citation still applies.

## Refreshing the index (maintainer only)

```sh
python3 tools/unknowns_index.py --write docs/unknowns/INDEX.md
```

Do it in its own pull request. `--write -` prints the index for local reading. The lint never
requires the snapshot to be fresh.
