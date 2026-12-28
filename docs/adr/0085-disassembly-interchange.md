<!-- SPDX-License-Identifier: MPL-2.0 -->
# ADR-0085 — Disassembly interchange

- Status: Accepted
- Date: 2026-12-28
- Deciders: Architecture Guardian under the owner's delegation, decision B,
  with independent cross-family review on 2026-12-28
- Inputs: [#4945](https://github.com/Tower-of-Power/topemu/issues/4945) (RE-CORE-04),
  [#4946](https://github.com/Tower-of-Power/topemu/issues/4946),
  [#4947](https://github.com/Tower-of-Power/topemu/issues/4947),
  [ADR-0084](0084-physical-debug-evidence.md) and the [MCP tools](../tools/mcp.md)

## Context

Two CPUs can execute the same physical bytes through different windows.
They may even have the same ISA. The v1 log records flags per byte and
`owner` in `crates/top-mcp/src/coverage.rs` chooses one processor. Its
`stop` saves maps and source before disabling logging, but `labels` queries
the probe at export. If the user changes banks and reloads symbols between
stop and export, the graph can name yesterday's execution with today's
symbols. An importer needs a reproducible answer even after the log is gone.

## Decision

1. **Opt in explicitly.** In `top-mcp`, absent `version` keeps the exact v1
   defaults, arguments, flags, output and file bytes. `version=2` selects
   [topemu.cdl/2](../tools/cdl-v2.schema.json) for `cdl.get` and `cdl.export`,
   or [topemu.disassembly/2](../tools/disassembly-v2.schema.json) for
   `disasm.export` in JSON. Reject unsupported versions, incompatible v1
   arguments and unavailable v2 evidence. Never silently downgrade. These
   are closed JSON Schema 2020-12 contracts. Load both locally by `$id`
   to resolve the sibling reference. A change to accepted fields, meanings
   or ordering needs a new version. Mesen `CDLv2` is a separately versioned
   external projection with its own loss report.

2. **Freeze at one cut.** The session owns collection and ADR-0084 retained
   replay. `top-host-api` lends evidence at the cut. In the same stopped
   probe operation, `top-mcp` must copy the accepted prefix, dictionaries,
   event mappings, stop map and revision, selected storage occurrences and
   required bytes, resolved symbols and revision, completeness and losses
   **before** `set_cdl_logging(None)` drops the log. Keep bounded owned data
   or immutable pinned images. Publish atomically on success. If a consistent
   freeze fails, report it and publish no partial replacement. Refuse v2
   reads without a frozen cut. An unsupported v2 freeze cannot prevent v1
   stop. Repeated stop is idempotent.

   Bind `snapshot.id` to that history and cut within the session. A new
   capture, clear, history reset or session replacement invalidates it and
   its cursors. Later stepping, edits, remaps or symbol changes cannot
   rewrite it. `top-probe` may derive facts only from frozen inputs under
   fixed analysis settings. Each graph carries an `analysis_revision`
   unique to one analysis within the snapshot. Start at zero for the
   original graph. Advance without wrapping on every new analysis, even
   with identical settings, and invalidate old graph cursors. The CDL
   snapshot stays the same.
   Neither export nor pagination calls the live probe or runs the machine.

3. **Qualify each location.** Keep ADR-0084 producer and store dictionaries
   and supported planes, even when empty or filtered. Only CPUs have an
   ISA and every CPU has one. Preserve the 64 UTF-8 byte name and ISA bound.
   Each store has positive byte length. `selected` lists whole frozen
   images keyed by (store, generation). A generation identifies an occurrence
   within that store and history. An optional lowercase SHA-256 of the entire
   image identifies content. Repeated content can have distinct occurrences.
   Resolve each location against both a declared plane and a selected image.

   Physical intervals are nonempty half-open **byte** ranges
   `0 <= start < end <= byte_len`. Split at discontinuities, including
   bank, generation, store or producer changes. When present, `logical.index`
   counts producer units in its declared space and `lane < bytes_per_unit`.
   For example, index 3 with two bytes per word and lane 1 denotes byte 7
   on that bus. Only sampled mapping determines physical backing. Preserve
   its revision even if the stop revision differs. Omit an unavailable
   logical alias and report the loss. Never attach an unresolved physical
   observation to a guessed range.

4. **Encode integers exactly.** JSON numbers are bounded small integers
   (dictionary IDs, debugger sources, spaces, domains, lanes and unit sizes).
   Every offset, length, count, region ID, revision, generation and clock
   edge is an unsigned decimal string from `"0"` to `"18446744073709551615"`.
   Reject signs, leading zeroes, fractions, exponents, whitespace and
   overflow. Check arithmetic before narrowing. Compare these values
   numerically. A cut pairs an edge with its clock domain under ADR-0084.
   A domain tag supplies no chronological ordering.

5. **Keep facts separate.** A CDL range asserts one observed access kind
   over every byte. Preserve overlapping roles and producers. Optional
   positive `hits` counts observations per byte, constant across the run.
   Gaps assert nothing. The graph contains regions and directed xrefs.
   Split regions at reference sites and targets. Each endpoint names a
   region start and must repeat that region's generation. Check both ends
   independently, including transfers between different images. Optional
   xref hits count actual traversals and require observed evidence.
   A label names the region start at the frozen symbol revision. Text is
   display only. Neither implies execution.

   | Evidence | Claim |
   | --- | --- |
   | `observed` | Retained execution, access or recorded transition. A fetch alone proves no execution. |
   | `static_reachable` | A decoder followed a possible path from a seed. |
   | `table_candidate` | A potential table or target inferred from its layout. |
   | `callback_candidate` | A potential callback inferred from installation or dispatch. |
   | `user` | An explicit user assertion. |
   | `unknown` | Insufficient evidence to classify. |

   Preserve competing claims separately. A visited target alone cannot
   establish an observed edge. Omit unresolved references with a loss.

6. **Order before filtering.** Sort ascending, numbers by value and strings
   by UTF-8 bytes, missing optional keys first. Dictionaries sort by ID,
   planes by (producer, store), selections by (store, generation). Keys are
   unique. Sort ranges and regions by (producer, store, generation, start,
   end, logical mapping revision, index, lane, kind, evidence), then by
   label and text for regions. Combine identical claims, aggregating known
   hits with checked arithmetic. Assign zero-based region IDs in that order
   before filtering. Sort unique xrefs by (from ID, to ID, kind, evidence).
   Emit regions before xrefs. Object member order has no meaning.

7. **Select, then page.** Echo the effective `filter`. Empty selects all.
   Combine exact producer, store, generation and evidence conditions by
   intersection. Generation and a paired byte window (`start`, `end`) each
   require a store. Validate the window against that store. Reject unknown
   IDs and unsupported plane pairs. An explicit generation must name
   a selected image. Without a generation, a declared store or supported
   plane with no selected image returns empty with any losses preserved.
   Keep whole overlapping rows. Keep an xref
   only if both endpoints survive and its own evidence matches. Preserve IDs.

   Use one zero-based row offset across the ordered result. `page.total`
   counts filtered rows before paging, including xrefs. For a positive row
   limit, return a contiguous slice within the response budget. When more
   remain, `next` equals offset plus rows returned and must advance. Omit
   it at the end. Reject offsets past total and rows that cannot fit.
   To resume, require the same snapshot ID, schema, filter and, for
   disassembly, `analysis_revision`.
   Repeat header and losses unchanged. A full file starts at zero and
   contains every filtered row. Validate each page's shape, then join all
   contiguous pages before checking graph references. Never accept a
   partial graph as a complete import.

8. **Report loss.** `snapshot.losses` covers capture and freeze, and
   `snapshot.complete` is true exactly when that list is empty. Top-level
   `losses` covers analysis and projection of the requested result. In
   each list combine by (reason, unit) and sort by that key. Give the
   positive decimal count when exact. Omit it for unknown or saturated
   totals. Report drops, missing mappings, unavailable images, unsupported
   facts, ambiguous conversions and exhausted budgets even when no rows
   survive. Intentional filtering and paging are never loss. A lossless
   result needs both lists empty and all pages. This says nothing about
   execution outside the capture.

## Consequences

The formats preserve shared storage, aliases and repeated RAM images.
Freezing costs bounded memory and sorting costs time on export. Emulation
speed and determinism are unchanged by this contract. Savestate identity
changes are none. No debug history enters File, Slot, rewind images,
hashes or movies.

## Alternatives considered

- Changing v1 in place would break flag readers and existing golden files.
- Reconstructing from the live bus after stop loses event-time mappings
  and can mix symbol revisions.
- JSON numbers for wide counters lose precision in common readers above
  2^53. Display names or content hashes alone collapse distinct instances.
- Dropping edges at page boundaries makes results depend on page size.

## Acceptance tests

Use synthetic examples in `crates/top-mcp/src/tests/interchange.rs` for two
same-ISA CPUs, a shared image, word units and integers above 2^53. Reject
orphan endpoints, generation mismatches, bad intervals and unknown producers.
Keep v1 golden exports unchanged. For RE-CORE-05, compare full files with
joined pages, test stale cursors and empty planes, and require identical
exports before and after a remap, memory edit and symbol reload.

## Unverified and open questions

**UNVERIFIED** until RE-CORE-05 are production freeze costs, tool negotiation
and page replay. Family capture, RAM history allocation, analysis and external
importers are separate work. This decision makes no hardware claims.
