# GDB stub (`top-run --gdb` and `topemu --gdb`)

TopEmu exposes a single-client GDB Remote Serial Protocol (RSP) stub
over a loopback TCP listener for the Mega Drive 68000, both standalone
(`top-run --gdb`) and attached to a live desktop session (`topemu --gdb`).
It supports register and memory inspection, instruction breakpoints,
data watchpoints, and admitted register/memory writes (subject to the
A0-mut admission contract in `docs/debug-mutation.md`). Pass
`--read-only` (or `--gdb-read-only` on desktop) to refuse all mutating
packets and explicit resume addresses with `E30`.

## Running

### Standalone (`top-run --gdb`)

```sh
top-run --gdb ADDR IMAGE [--read-only] [--pal] [--strict] [--tmss] [--bios-dir DIR]
```

`ADDR` is a loopback socket address such as `127.0.0.1:2345`. The port
may be `0`, in which case the operating system picks a free port and the
stub prints `gdb: listening on <bound_addr>` with the real address.
Non-loopback addresses are refused. If the first argument is only an
image, the address defaults to `127.0.0.1:2345`.

With `--read-only`, the stub refuses `G`, `P`, `M`, `X`, and explicit
resume addresses (`c<addr>`, `s<addr>`, `C<sig>;<addr>`, `S<sig>;<addr>`)
with `E30` without invoking any mutation API.

The stub serves one client session and exits cleanly when the client
detaches (`D`), is killed (`k`), or disconnects. Every GDB-owned
breakpoint and watchpoint rule is cleared before it goes away, while
session locks and the mutation transcript persist for the session.

### Live desktop attach (`topemu --gdb`)

```sh
topemu [ROM] [--gdb [ADDR]] [--gdb-read-only]
```

Starts the desktop emulator with a non-blocking loopback GDB listener
once a Mega Drive session is running (defaulting to `127.0.0.1:2345`
when `ADDR` is omitted). Passing `0` as the port lets the OS choose a
free loopback port and prints `gdb: listening on <bound_addr>`. Pass
`--gdb-read-only` to enforce read-only mode (`E30` on mutating packets).
Non-loopback addresses, non-Mega Drive / Power Base Converter sessions,
and `--headless*` modes are refused.

- **Attach:** connecting a GDB client pauses a running desktop session
  at the current canonical cut so `?`, `g`, `m`, `Z`, `M`, `P`, `G`,
  and `X` inspect or mutate the live paused session.
- **Continue / step / Ctrl-C:** `c`, `s`, `C`, `S`, and `vCont` resume
  the live desktop driver (producing live video and audio as normal).
  Breakpoints (`swbreak:` / `hwbreak:`), watchpoints (`watch:` /
  `rwatch:` / `awatch:`), single-steps, device faults (`T0b`), and raw
  `0x03` Ctrl-C interrupts (`T02`) pause the desktop session and return
  the stop reply to GDB.
- **Detach (`D`) / disconnect:** clears every GDB-owned step,
  breakpoint, and watchpoint rule (preserving session freezes, palette
  locks, and the mutation transcript), resumes the session if GDB paused
  it, and keeps the loopback listener open for a subsequent client
  reconnect until the session closes.
- **Kill (`k`):** replies `OK`, clears every GDB-owned rule, drops the
  client connection, and leaves the live desktop session paused under
  user control without quitting or crashing the application. The
  listener remains open for reconnection.

## Connecting GDB

With a host GDB built for the 68k target (for example
`m68k-elf-gdb`):

```gdb
(gdb) set architecture m68k
(gdb) target remote 127.0.0.1:2345
(gdb) info registers
(gdb) break *0x206
(gdb) watch *(short *)0xff0000
(gdb) continue
```

GDB reads the register list from the stub's `target.xml` (eighteen
32-bit registers: `d0`..`d7`, `a0`..`a5`, `fp`, `sp`, `ps`, `pc`).

## Supported packets

- Transport: `$payload#cc` framing with checksum validation, `+`/`-`
  acknowledgements and resend on NAK, `QStartNoAckMode`, `0x7d`
  escaping, raw `0x03` Ctrl-C interrupt while running, and a 16 KiB
  maximum packet size.
- Queries: `qSupported`, `qAttached` (`1`), `qC` (`QC1`),
  `qfThreadInfo`/`qsThreadInfo` (thread `1`), `Hg`/`Hc`, `qSymbol::`,
  and `qXfer:features:read:target.xml:offset,length` with `m`/`l`
  chunking. Unknown `q`/`v` packets get the empty reply.
- Registers:
  - `g` and `p <reg>` (8 big-endian hex digits per register; `ps` is the
    zero-extended status register). Register numbers at or above 18 are
    refused with `E22`.
  - `G <hex>` and `P <reg>=<val>` admit architectural 68000 register
    pokes atomically through the session's A0-mut pipeline (`SR` values
    above `0xffff` and odd or >24-bit `PC` values return `E22`;
    inadmissible CPU positions or unreadable `PC` prefetch windows
    return `E14`; read-only or integrity mode returns `E30`). In `G`,
    only changed registers are submitted (plus `sp` whenever `SR.S`
    toggles) so unchanged `PC` does not spuriously fail when the CPU is
    stopped (`STOP`).
- Memory:
  - `m addr,len` for up to 4096 bytes. A read that is only partially
    available returns the contiguous readable prefix; a read with no
    readable byte returns `E14`.
  - `M addr,len:hex` and `X addr,len:binary` (including the `X0,0:`
    probe) apply atomically as a single `MutationOrigin::GdbWrite`
    transaction at the current canonical cut (`len <= 4096`, 24-bit
    address range). Any refused byte (ROM, MMIO, integrity mode) fails
    the whole packet atomically with `E30` (`E14` for unmapped/open bus,
    `E22` for malformed/oversized/out-of-range packets).
- Breakpoints and watchpoints:
  - `Z0`/`Z1` and `z0`/`z1` install or remove non-intrusive 68000
    instruction rules. Addresses above `0x00ffffff` or odd addresses
    are refused with `E22`.
  - `Z2` (write), `Z3` (read), `Z4` (read/write access) and
    `z2`/`z3`/`z4` install or remove post-access watchpoint rules over
    `1..=4096` bytes within the 24-bit 68000 logical address space
    (work RAM `$E00000..$FFFFFF` and supported native MMIO windows;
    unsupported ranges return `E22`).
  - Re-inserting an existing breakpoint or watchpoint is idempotent
    (`OK`); removing one that does not exist returns `E01`.
- Execution: `?`, `c`, `s`, `C<sig>`, `S<sig>`, `vCont?`, `vCont;c`,
  `vCont;s` (including `:thread` qualified forms), explicit resume
  addresses (`c<addr>`, `s<addr>`, `C<sig>;<addr>`, `S<sig>;<addr>`,
  which poke `PC` atomically before resuming and do not resume on
  error), `D` detach and `k` kill. Ctrl-C stops the target with a `T02`
  reply; breakpoints stop with `T05` and `swbreak:`/`hwbreak:`;
  watchpoints stop with `T05` and `watch:<addr>;`, `rwatch:<addr>;`, or
  `awatch:<addr>;`; device errors stop with `T0b`.

## Limitations

- Only the 68000, one thread, and one client session are supported.
- Memory writes through the logical 68000 space target writable RAM
  backing only (ROM and memory-mapped I/O ports are refused per A0-mut
  §3.2).
- Register writes follow the A0-mut §4.1 admissibility table: the 68000
  must stand at an instruction `Boundary` cut (`Boundary × Running` for
  all registers including `PC`, or `Boundary × Stopped/Halted` for
  non-`PC` registers). Mid-instruction cuts and `InReset` return `E14`.
- At cut 0, before the first instruction boundary, the session reports
  no program counter. The stub encodes `pc` as `xxxxxxxx` (the standard
  RSP unavailable-register encoding) in `g` and `p11` rather than
  inventing a value; stepping or continuing from reset makes it
  available.
