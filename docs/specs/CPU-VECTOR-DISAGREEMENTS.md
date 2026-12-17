# TLCS-900/H vector disagreement ledger

Copy this entry for a reproducible difference. Use one issue or anchored
entry for each underlying difference and list affected vectors there. Pin
both suites by manifest SHA-256 and preserve their original results.

| Field | Record |
|---|---|
| ID and status | Stable identifier and open, accepted, or resolved. |
| Stimulus | Vector IDs, instruction bytes, identity of matching initial registers and RAM, and prefetch and interrupt context. |
| Producer A | Suite, vector ID, pinned revision and options, file SHA-256, observed value. |
| Producer B | Suite, vector ID, pinned revision and options, file SHA-256, observed value. |
| First difference | Snapshot field, data access, or bus event index and cycle if available. |
| Reproduction | Commands, repeat count, capture scopes, and any minimized stimulus. Reference external firmware by hash. |
| Evidence | Toshiba manual section and page, hardware observation, or other reference with confidence. Cite producer build and path for implementation evidence. |
| Disposition | State the expected comparison result and why. If relying on one producer, give its name, affected vectors and exact fields. Include any mask, exclusion or linked follow-up. |
| Resolution | Link the spec change, producer fix, or hardware test if applicable. Give the revision that resolves the entry. |

The project uses the NGP clean-room reference policy for unresolved behavior
differences. Include an unknown when the needed hardware behavior remains
unsettled. Apparent differences caused by mismatched stimulus, capture
coverage or clock definitions belong in the ledger with that disposition.
See the [clean-room policy](../process/CLEAN-ROOM.md) and
[unknowns process](../unknowns/README.md).

## CPU1 seed dispositions (#328)

Both entries refer to the unchanged [manifest](../../corpus/oracles/tlcs900h.sha256).
MAME NGPC v1 is 0.289 (mame0289-dirty), SHA-256
`02a1d6a82391ae214326652750f43d99e97cf5233199290d04a390e94a61951e`.
Toshiba manual v1 is CPU900H Appendix B, 2001-03-16, SHA-256
`858500adc223f619599e5f5a13e99ef3de0344c5055d4da7167ae0a43fd30719`.
Use the recorded seed-v1 options and exact initial register/RAM blocks
for each ID. Both suites start cold and have no interrupt script or bus
clock. With the corpus mounted, reproduce all three modes with
`top-cargo test -p top-vectors --test tlcs900 pinned_seeds -- --nocapture`.
Each run compares one retirement. MAME supplies byte taps on narrow RAM.
The six manual vectors supply no ordered trace.

### T9-001 — Separate normal stack pointer (accepted)

All 256 MAME IDs and all six manual IDs (`nop-00`, `jr-z-00`, `jr-z-01`,
`ld-a-imm-02`, `push-a-06`, `pop-a-07`) have `xnsp = 0x5208` in both
snapshots. The manual fixture format retains the producer field for
identical stimulus. The first representational difference is already in
`initial.xnsp`. The system-mode CPU has one XSP, per the
[CPU register map and §1](../../crates/top-tlcs900/src/lib.rs) (official,
CPU900H pp. 4–13). Parse the field as u32 and exclude only `xnsp` from
both snapshots. Load and compare `xssp` and every stack access. This
implements the ADR-0019 CPU1 row. No hardware question remains.

### T9-002 — Reserved SR bit on bank wrap (accepted)

The following MAME vectors each execute one byte at 004100h. The first
difference is `final.sr`. The independent bank is correct and there is no
data access. The manual suite has no overlapping wrap case.

| ID | Byte | Initial SR | MAME final SR | CPU1 final SR | Bank |
|---|---|---|---|---|---|
| decf-00 | 0D | F800 | FF00 | FB00 | 3 |
| decf-04 | 0D | F814 | FF14 | FB14 | 3 |
| decf-08 | 0D | F880 | FF80 | FB80 | 3 |
| decf-12 | 0D | F894 | FF94 | FB94 | 3 |
| incf-03 | 0C | FB57 | FC57 | F857 | 0 |
| incf-07 | 0C | FBD3 | FCD3 | F8D3 | 0 |
| incf-11 | 0C | FBC7 | FCC7 | F8C7 | 0 |
| incf-15 | 0C | FB53 | FC53 | F853 | 0 |

Follow CPU900H pp. 6–10 and the [CPU header §1](../../crates/top-tlcs900/src/lib.rs)
(official). RFP wraps modulo four and SR bit 10 is fixed low. The MAME
observation is single-source. For these eight pinned IDs require that
the producer supplies the set bit and that the core differs by exactly
0400h. Compare all flags and the bank independently. A producer change
requires a new manifest and reconsideration of this entry.

### T9-003 — Cold instruction lookahead (accepted for CPU2, #329)

All 256 MAME seed IDs above, suffixes 00–15, start at 004100h. The same
manifest, invocation and three modes apply. Every ordered MAME trace
reads the instruction and **three more sequential bytes** before any data
taps. The manual suite has no bus trace. CPU2 follows the bounded refill
windows in [CPU §§7–8](../../crates/top-tlcs900/src/lib.rs) and
[ADR-0019](../adr/0019-neo-geo-pocket-family.md), provisional under
[U-1300](../unknowns/U-1300-ngp-cpu-prefetch.md). The first differing
zero-based tap is the CPU2 sequential length below.

| ID stem | MAME sequential bytes | CPU2 sequential bytes | CPU2 next event |
|---|---:|---:|---|
| nop, rcf, ex-f-alt, incf, decf | 4 | 2 | end |
| push-a, push-sr | 4 | 1 | stack write |
| pop-a, pop-sr | 4 | 2 | stack read |
| ld-a-imm, add-a-a, ldf | 5 | 2 | end |
| inc-xix-mem | 5 | 2 | data read |
| jr-z | 5 | 2 | read 004108h if taken, otherwise end |
| ld-wa-imm | 6 | 3 | end |
| ld-xbc-imm | 8 | 5 | end |

Require exact agreement on common bytes and ordered data. Check each
producer-only read against its initial RAM and its position before data.
Check the model-only target against initial RAM. Reject missing bytes,
extra events, changed regions or any other reordering. The rig also checks
the model's elapsed states and final sample against hand-expanded cold
rows. Neither suite supplies timestamps. This disposition gives no
hardware confidence to the MAME lookahead.
