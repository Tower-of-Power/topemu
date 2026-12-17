# TLCS-900/H single-instruction vectors v1

These vectors record initial state and one instruction's observable effects.
They use UTF-8 JSON Lines. [TPOT v1](ORACLE-TRACE-FORMAT.md) covers PSG and
OPN2 traces and has its own versioning.

## File header

The first line is an object. Each subsequent line is one complete vector.
Consumers require all documented fields except those marked optional. A
change to a field's meaning requires a new version.

| Field | Value |
|---|---|
| `format` | `"tlcs900h-single-step"` |
| `version` | `1` |
| `suite` | Stable suite name matching the file's basename without `.jsonl`. |
| `entry` | `"cold"`. The producer starts the instruction with an empty or invalidated instruction prefetch state. |
| `boundary` | `"one-instruction"`. The final snapshot is at retirement, before a successor instruction executes. |
| `bus_clock` | `null` if individual bus events have no usable cycle stamps. For a clocked trace, an object with positive integer `hz` and `phase` of `"start"` or `"end"`, describing which edge of each transfer is stamped. |
| `provenance` | Object with `producer`, pinned `revision`, `confidence`, runtime/input `options` object, and `generation_command` argument array. When the exact producer build matters, include `binary_sha256`. Include any required external firmware identity in `options`. |

Use the [clean-room confidence levels](../process/CLEAN-ROOM.md). An
emulator suite retains its producer's name in `confidence`, for example
`"single-source (MAME)"`. Generation commands run from the project root.
Machine-specific input paths belong in environment variables documented with
the generator.

## Vector record

Integers are unsigned JSON numbers. Strings of bytes use pairs of lowercase
hex digits in increasing address order. Addresses are 24-bit byte addresses.

| Field | Value |
|---|---|
| `id` | Unique string within the suite. |
| `instruction` | Hex bytes of the instruction at `initial.pc`, also present in `memory_initial`. |
| `initial`, `final` | Complete register snapshots as specified below. |
| `memory_initial` | Ordered nonoverlapping blocks of `{"address": integer, "bytes": string}`. Empty bytes are invalid. |
| `memory_final` | Ordered nonoverlapping blocks in the same representation. Every known changed byte must be included. A consumer compares the listed bytes. |
| `data_accesses` | Unique data-access objects `{"kind": "read" or "write", "address": integer, "value": byte}`, sorted by address, kind, then value. Include all distinct observed values at an address. `null` means unavailable. `[]` asserts no data access. |
| `bus_events` | Ordered byte events with `kind`, `address`, and `value` as above, plus `region` and `cycle`. Repeated accesses stay in the array. `null` means no trace is available. |
| `reference` | Optional citation within the pinned source for a manually derived vector. |

Populate initial memory for every byte the fixture depends on, including
bytes the producer may prefetch. A missing initial byte is unspecified.
When the capture scope cannot guarantee a complete data-access set, use
`null` for `data_accesses` and describe the scope in provenance. A read's
value is the returned byte. A write's value is the driven byte, including
writes that leave memory unchanged.

A bus event's `region` is `"instruction-stream"` (including operand
fetches and lookahead), `"data"`, or `"unclassified"` if the producer
doesn't distinguish these. For a traced multi-byte transfer, list participating
bytes in increasing address order at its position in the trace and give them
the same cycle stamp. This records byte order without implying separate
physical transfers. Use a distinct future format for pin-level transfer
details. With a declared clock, `cycle` is a nondecreasing integer relative
to the start of the instruction window, with array order breaking ties.
When there is no event-level clock, use `null` for every `cycle`.

On a byte-wide producer, each observed byte tap is its own transfer and keeps its observed order; the increasing-address rule above applies only to a producer that reports one multi-byte transfer.

Consumers ignore fields they do not recognise. Adding an optional field keeps version 1; changing the meaning of an existing field requires a new version.
Instruction totals, scheduler timestamps, and array indices cannot substitute
for event-level cycle stamps.

### Register snapshot

| Field | Representation |
|---|---|
| `pc` | 24-bit program counter. |
| `sr` | 16-bit raw status register, including the primary flags in the low byte. |
| `f_alt` | 8-bit alternate flags. |
| `bank` | Active register bank, 0 through 3. Record the observed selector when the producer exposes it independently of SR. |
| `banks` | Four objects in bank-number order, each with 32-bit `xwa`, `xbc`, `xde`, `xhl`. |
| `xix`, `xiy`, `xiz`, `xnsp`, `xssp` | 32-bit index and separate normal and system stack pointers. `xnsp` is producer-specific (MAME models a separate normal stack pointer); a core that models the single TLCS-900/H XSP masks it through a ledger entry. |
| `dma` | Four objects in channel order with `source` (32-bit), `destination` (32-bit), `count` (16-bit), `mode` (8-bit). |

Compare raw producer values within a suite. When comparing two suites, first
verify that their initial states, capture scopes, and boundary semantics
match. Record differing reserved or undefined bits and the evidence for any
comparison mask in the [disagreement ledger](CPU-VECTOR-DISAGREEMENTS.md).

## Seed suites and reproduction

The MAME NGPC seed suite uses the program-space taps of the TMP95C061 on
byte-wide synthetic RAM, and has no cartridge. The code and data windows are
disjoint by construction, so their addresses classify the tap events for this
suite. The timestamps available in its Lua interface did not resolve
individual transfers. Its ordered tap results describe MAME's accesses and
prefetch behavior. They provide no silicon timing evidence.

The Toshiba suite derives its expectations from the manual's instruction
lists. Its overlapping cases check the final registers, synthetic RAM and
data accesses independently of the MAME capture. Each vector names the
relevant entry in the [Toshiba TLCS-900/H manual, Appendix B](https://toshiba.semicon-storage.com/info/docget.jsp?did=7765&prodName=TMP95C061BDFG).

The [producer pin](../tools/MAME-NGPC-PRODUCER.md) names the MAME build
(an unpatched distribution package), how to fetch it again and what the header
records about it.

Run the [generator](../../tools/generate_tlcs900h_vectors.py) with Python 3.11
or later. Point `MAME_BIN` at the pinned executable itself and `NGPC_BIOS`
at the raw reference BIOS. The generator verifies both digests and that `mame -version` matches the pin. Set
`TOP_CORPUS_DIR` to the external corpus root. Optionally set
`TLCS900H_SCRATCH_DIR` to an existing scratch directory. The generator
cleans up its temporary MAME session, including its BIOS copy.

```sh
python3 tools/generate_tlcs900h_vectors.py
(
    cd "$TOP_CORPUS_DIR/oracles/tlcs900h"
    sha256sum --check "$OLDPWD/corpus/oracles/tlcs900h.sha256"
)
```

The generator writes the two JSON Lines files under
`$TOP_CORPUS_DIR/oracles/tlcs900h/` and prints manifest lines to stdout.
The [committed manifest](../../corpus/oracles/tlcs900h.sha256) identifies exact
file bytes using SHA-256. It contains paths relative to that corpus directory.
