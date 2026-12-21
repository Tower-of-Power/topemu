<!-- SPDX-License-Identifier: MPL-2.0 -->
# PC-FX mailbox fixture

The [build script](build.sh) produces an original, synthetic 1 MiB PC-FX boot
ROM and its ELF sidecar with the [pinned GNU V810 tools](../../docs/tools/V810-GCC.md).

```sh
V810_GCC=/path/to/install testroms/pcfx/build.sh /path/to/output
```

Supply `mailbox.bin` as the boot ROM with byte zero at `0xfff0_0000`.
The reset vector at `0xffff_fff0` jumps to `_start` at `0xfff0_0000`.
The fixture needs only CPU instruction fetch and main RAM. It adds 19 and 23,
publishes the observed sum and outcome, then branches to itself at
`fixture_done`. A runner can stop on the final status write or at
`fixture_done`, with a step or cycle limit to catch failure to reach either.

## Result mailbox

The mailbox begins at PC-FX main RAM address `0x0000_1000`. Access each
field as a little-endian 32-bit word.

| Offset | Field | Value |
| --- | --- | --- |
| `0x00` | Magic | `0x58464350` (bytes `PCFX`) |
| `0x04` | Status | 0 while running, 1 pass, 2 fail |
| `0x08` | Result | Observed sum, 42 on pass |

The program clears status before writing the magic or result and writes
the final status last. Start from reset and require both the magic and
a final status before consuming the result.

## Consumers

- **#637 (oracle)** supplies `mailbox.bin` as the synthetic boot ROM or writes
  the bytes from `v810::mailbox_image()` to its own scratch file. Stop on the
  final store and report the three mailbox words.
- **#676 (V810 CPU)** includes [v810.rs](v810.rs) as a test-only module. For an
  integration test directly under `crates/top-v810/tests/`, use
  `#[path = "../../../testroms/pcfx/v810.rs"] mod v810;`. Use
  `Asm::new()`, `op16(opcode, low, high)`, `op32(opcode, reg1, reg2, tail)`,
  `halfword(bits)`, `branch(condition, displacement)`,
  `jump_relative(displacement, link)`, `offset()` and `finish()`.
  For a smoke vector, load `mailbox_program()` at `BOOT_BASE` and start the CPU
  at that address.
- **#680 (PC-FX board)** uses the same include from
  `crates/top-core/tests/`. Pass `mailbox_image()` to the board's boot ROM
  input and reset normally. Wrap custom `Asm::finish()` payloads with
  `boot_image(&payload)` for wait/restore tests. Place the payload at
  `BOOT_BASE` and observe `MAILBOX_ADDR` through the board's RAM interface.
- **#765 (debugger)** loads the generated `mailbox.elf` alongside `mailbox.bin`.
  Use `_reset`, `_start`, `fixture_done` and the executable lines in
  [mailbox.s](mailbox.s) for symbol, source-line and breakpoint assertions.
  The ELF stores full CPU addresses. The Rust encoder emits raw bytes.

The two build paths describe the same program and reset trampoline. The
final pass should compare their flat images byte for byte and verify the
ELF and the mailbox outcome before pinning a digest.
