<!-- SPDX-License-Identifier: MPL-2.0 -->
# 68EC020 vector harness (`T-1`, #3614)

Self-contained, zero-dependency vector runner for `top-m68020`. Run it with:

```sh
cargo test -p top-m68020 --test vectors
```

## Generator licence decision

Per [`docs/research/cd32/README.md`](../../../../docs/research/cd32/README.md)
(ticket R-9) and [`docs/process/CLEAN-ROOM.md`](../../../../docs/process/CLEAN-ROOM.md):

| External suite | Licence | Run locally | Commit vectors here |
| --- | --- | --- | --- |
| WinUAE `cputester` | GPL-2.0 (part of WinUAE) | Yes | **No** (do not commit generated output here) |
| `SingleStepTests/680x0` | Not stated; 68000 only | Yes | **No** |

All `.vec` files under this directory are project-authored synthetic vectors
licensed under MPL-2.0. External suites may be inspected or run locally as
evidence; their data files are never committed.

## Format (`.vec`)

Plain UTF-8, line-oriented, deterministic. Blank lines or `---` separate
cases. Lines starting with `#` are comments. Keys and values are separated by
whitespace (`key value`). Hex numbers may use a `0x` or `$` prefix and `_`
separators; `code`, `mem`, and `out.mem` use packed hexadecimal byte pairs.

| Key | Description |
| --- | --- |
| `case <name>` | Unique case name (required) |
| `group <slug>` | Group tag (required; see table below) |
| `confidence <level>` | `official`, `consensus`, `single-source`, or `synthetic` (default) |
| `note <text>` | Optional provenance note |
| `port <8\|16\|32>` | Bus port width answered by the test bus (default `32`) |
| `code <hex bytes>` | Bytes loaded at `in.pc` (default `0`) |
| `mem <addr>:<hex bytes>` | Initial memory bytes (repeatable; 24-bit masked) |
| `in.<reg> <hex>` | Initial register (`d0..d7`, `a0..a7`, `usp`, `isp`, `msp`, `pc`, `sr`, `vbr`, `sfc`, `dfc`, `cacr`, `caar`, `stopped`) |
| `out.<reg> <hex>` | Expected register value after execution |
| `sr_mask <hex>` | Mask of `SR` bits compared (default `0xF71F`) |
| `out.mem <addr>:<hex bytes>` | Expected memory bytes after execution (repeatable) |
| `expect_vector <dec>` | Expected exception vector number |
| `expect_clocks <dec>` | Optional exact clock count |
| `expect_mnemonic <name>` | Expected `decode::Mnemonic` variant name (`decode` group) |
| `ea_mode <hex>` | 6-bit EA mode field (`ea` group) |
| `ea_size <b\|w\|l>` | Operand size (`ea` group) |
| `expect_ea <kind>:<hex>` | `dn`, `an`, `imm`, or `mem` (`ea` group) |
| `action <spec>` | `reset`, `exception:short:<vec>:<saved_pc>`, `exception:instr:<vec>:<saved_pc>:<ia>`, or `rte:<ia>` (`exception` group) |
| `kernel <name> <args...>` | Pure kernel call (`muldiv-w`, `muldiv-l`, `bcd`, `bit-bf` groups) |

## Groups

| Slug | Ticket | Current status |
| --- | --- | --- |
| `decode` | C-2 | Runs through `top_m68020::decode::decode` |
| `ea` | C-3, C-4 | Runs through `Cpu::start_effective_address` and `TestBus` |
| `muldiv-w` | C-8 | Kernel exercised via `kernel::muldiv`; CPU wiring in #3497 |
| `muldiv-l` | C-9 | Kernel exercised via `kernel::muldiv`; CPU wiring in #3501 |
| `bit-bf` | C-10 | Kernel exercised via `kernel::bitfield`; CPU wiring in part 2 |
| `bcd` | C-11 | Kernel exercised via `kernel::bcd`; CPU wiring in part 2 |
| `exception` | C-16 | Runs `begin_reset`, `take_exception`, `begin_rte` through `Cpu` |
| `data-move` | C-5 | Format ready; populated in #3278 |
| `arith` | C-6 | Format ready; populated in #3285 |
| `logic-shift` | C-7 | Format ready; populated in #3495 |
| `control` | C-12 | Runs `control.vec` end-to-end through `Cpu` and `TestBus` |
| `cas-chk` | C-13 | Format ready; populated in part 2 |
| `system` | C-14 | Format ready; populated in part 2 |
| `callm-rtm` | C-15 | Format ready; populated in part 2 |
| `interrupt` | C-18 | Format ready; populated in part 2 |
| `cache` | C-19 | Format ready; populated in part 2 |

When an instruction execution entry lands in `Cpu`, new `.vec` files can be
added beside `core.vec` and dispatched through `runner::apply_init`,
`runner::run_until_settled`, and `runner::assert_expected`.
