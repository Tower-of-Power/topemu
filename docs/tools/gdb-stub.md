# Read-only GDB stub (`top-run --gdb`)

`top-run --gdb` serves a single GDB Remote Serial Protocol (RSP) client
over a loopback TCP listener. It is a read-only debugging stub for the
Mega Drive 68000: it can inspect registers and memory, set instruction
breakpoints, continue and single-step, but it never writes guest state on
the client's behalf.

## Running

```sh
top-run --gdb ADDR IMAGE [--pal] [--strict] [--tmss] [--bios-dir DIR]
```

`ADDR` is a loopback socket address such as `127.0.0.1:2345`. The port
may be `0`, in which case the operating system picks a free port and the
stub prints `gdb: listening on <bound_addr>` with the real address.
Non-loopback addresses are refused. If the first argument is only an
image, the address defaults to `127.0.0.1:2345`.

The stub serves one client session and exits cleanly when the client
detaches (`D`), is killed (`k`), or disconnects. Every breakpoint rule
the stub installed is cleared before it goes away.

## Connecting GDB

With a host GDB built for the 68k target (for example
`m68k-elf-gdb`):

```gdb
(gdb) set architecture m68k
(gdb) target remote 127.0.0.1:2345
(gdb) info registers
(gdb) break *0x206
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
- Registers: `g` and `p <reg>` (8 big-endian hex digits per register;
  `ps` is the zero-extended status register). Register numbers at or
  above 18 are refused with `E22`.
- Memory: `m addr,len` for up to 4096 bytes. A read that is only
  partially available returns the contiguous readable prefix; a read
  with no readable byte returns `E14`.
- Breakpoints: `Z0`/`Z1` and `z0`/`z1` install or remove non-intrusive
  68000 instruction rules. Addresses above `0x00ffffff` or odd addresses
  are refused with `E22`. Re-inserting an existing breakpoint is
  idempotent (`OK`); removing one that does not exist returns `E01`.
- Execution: `?`, `c`, `s`, `vCont?`, `vCont;c`, `vCont;s` (including
  `:thread` qualified forms), `D` detach and `k` kill. Ctrl-C stops the
  target with a `T02` reply; a breakpoint stop is `T05` with a
  `swbreak:`/`hwbreak:` property; device errors stop with `T0b`.

## Limitations of this MVP

- No writes of any kind. `G`, `P`, `M` and `X` packets are refused with
  `E30`, as are `c <addr>` and `s <addr>` with an explicit resume
  address: the address is never silently ignored. Writes await a later
  milestone.
- Watchpoints (`Z2`/`Z3`/`Z4` and their removals) return the empty
  (unsupported) reply until they are wired up.
- Only the 68000, one thread, and one client session are supported.
- At cut 0, before the first instruction boundary, the session reports
  no program counter. The stub encodes `pc` as `xxxxxxxx` (the standard
  RSP unavailable-register encoding) in `g` and `p11` rather than
  inventing a value; stepping or continuing from reset makes it
  available.
