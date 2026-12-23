---
system: mcd, ngcd, pce, pcfx, 3do
component: "Disc overlays, file placement"
question: "How common is reading disc files by a fixed sector number instead of through the directory, and can it be detected for one game without knowing the game?"
impact: medium
impact_note: "decides when a moved file in a `files` overlay silently has no effect"
filed_from: "[ADR-0043](../adr/0043-graphics-packs-and-content-overlays.md) §4.3"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3801 — Games that read disc files by fixed sector number

## Question

A file-replacement overlay that makes a file longer than its original extent
has to move it to free blocks and rewrite its directory record (placement
rule `iso-place-v1`, ADR-0043 §4.3). A game that looks the file up in the
directory at run time then reads the new data. A game whose program holds
the file's sector number, fixed when the disc was mastered, keeps reading the
old extent and never sees the replacement.

1. How common is the second kind on each disc system the project emulates?
2. Can TopEmu tell which kind one game is, from the disc alone or from
   observing a run, without knowledge of that title?

## Why it matters

The failure is silent: the overlay loads, the identity changes, and the game
shows the old text. An author cannot tell a wrong path from a game that
ignores the directory. ADR-0043 answers with an author-side switch
(`place = "in-place"`) and a warning in the compile report, which is correct
but puts the diagnosis on the author.

## What the references say

- General knowledge of disc-era development says that fixed sector tables
  were a common way to avoid directory seeks. No survey is recorded in this
  repository and none was made for ADR-0043. Confidence: `unknown`.
- ISO 9660 (ECMA-119) does not require software to use the directory; a
  conforming disc may be read by block number.
- Several disc systems boot from, or keep data in, areas outside any
  filesystem. Those are out of reach of the `files` form by construction and
  use the `sectors` form.

## How it could be settled

1. A drive observer that records, per run, each data sector delivered to the
   guest. Comparing the sectors read against the extents in the directory,
   and against whether the directory blocks themselves were read first, says
   whether a game consulted the directory before reading a file.
2. With that observer, the overlay's details could show, after one play
   session, "this game did not read the directory before reading
   `TEXT/STORY.BIN`": a hint for the author, derived from the run and not
   from a list of titles.
3. A survey over the owner's corpus with the same observer would answer the
   first question per system. No title is named in the repository; results
   are counts.

## Current implementation choice

None: no overlay code exists. ADR-0043 §4.3 leaves the old extent of a moved
file untouched, so such a game keeps working with the original data, and
tells the author in the compile report why a change may not show up and how
to force an in-place replacement.
