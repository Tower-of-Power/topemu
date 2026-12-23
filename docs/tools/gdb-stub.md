# GDB stub (`top-run --gdb` and `topemu --gdb`)

TopEmu exposes a single-client GDB Remote Serial Protocol (RSP) stub
over a loopback TCP listener. The desktop listener (`topemu --gdb`)
supports the Mega Drive and Neo Geo family 68000, the
[32X SH-2s](#32x-sh-2), [PC-FX V810](#pc-fx-v810),
and [PC Engine HuC6280](#pc-engine-huc6280). The standalone listener
(`top-run --gdb`) supports the Mega Drive.
It supports register and memory inspection, instruction breakpoints,
data watchpoints, and admitted register/memory writes (subject to the
A0-mut admission contract in `docs/debug-mutation.md`). Pass
`--read-only` (or `--gdb-read-only` on desktop) to refuse all mutating
packets and explicit resume addresses with `E30`.

## Reverse execution

Both transports query the selected master separately for `ReverseStep+`
and `ReverseContinue+`. The shipped targets have field rewind or no
history. They advertise neither capability and reply empty to `bs` and
`bc`. Only the synthetic ARM test target currently exercises navigation.
A production implementation (#605) needs instruction checkpoints and
matching debugger metadata. It must coordinate with the live driver to
exclude concurrent playback and user rewind. Session and UI wrappers
must forward both `Probe::supports_reverse` and `Probe::reverse` or they inherit
the forward-only defaults.

At a stopped prompt, `bs` restores the previous instruction boundary and
`bc` searches backward under the current stop rules. Both are allowed
in read-only mode. Step reports a trap and continue reports the matching
stop. If no match exists, continue moves to the oldest retained cut.
Stepping back at that cut leaves it unchanged. Both cases return
`T05thread:1;replaylog:begin;` per the
[GDB stop reply specification](https://sourceware.org/gdb/current/onlinedocs/gdb.html/Stop-Reply-Packets.html).

Refusal returns `E30`, an invalid master returns `E22`, and other failures
return `E01`. Capabilities must stay stable even when history runs out.
A late `Unsupported` violates that contract. The stub replies empty and
GDB may disable that packet for the rest of the connection.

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
topemu [ROM] [--gdb [ADDR]] [--gdb-read-only | --gdb-write]
```

Starts the desktop emulator with a non-blocking loopback GDB listener
once a Mega Drive session is running (defaulting to `127.0.0.1:2345`
when `ADDR` is omitted). Passing `0` as the port lets the OS choose a
free loopback port and prints `gdb: listening on <bound_addr>`. Pass
`--gdb-read-only` to enforce read-only mode (`E30` on mutating packets).
Non-loopback addresses, sessions with no GDB target (Power Base Converter
included), and `--headless*` modes are refused. PC-FX and PC Engine family
sessions attach through this path too. PC Engine defaults to read-only and
accepts `--gdb-write` to opt in to mutations.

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

## Neo Geo family

The Neo Geo CD (`System<Ngcd>`) is served by the same packet handler as the
Mega Drive. The handler is written against the probe contract (`GdbTarget`
in `crates/top-runtime/src/gdb/target.rs`), so every operation goes through
the session gate that the desktop debugger uses: an active integrity claim
(Hardcore, Ranked or Verify) makes every packet that touches the machine fail
instead of reaching it, and entering a claim drops the GDB-owned rules.

- **Registers.** The family's 68000 is the Mega Drive's, so `target.xml` and
  the register numbers are identical (`d0`..`d7`, `a0`..`a5`, `fp`, `sp`,
  `ps`, `pc`).
- **Memory map.** The stub offers `qXfer:memory-map:read` (annex empty) with
  the windows of the 68000 map where a read answers storage. `ram` means a
  write is admitted, `rom` means every write answers `E30`. Every address
  outside a window is a device port or open bus and answers `E14` to `m`: a
  debugger read is a side-effect-free peek and never strobes a latch.

  | Window | Size | Type | Banked or mirrored |
  |--------|------|------|--------------------|
  | `$000000` program RAM | 2 MiB | `ram` | first 128 bytes read system ROM or RAM (vector overlay) |
  | `$400000` palette RAM | 4 MiB | `rom` | the selected 8 KiB bank, mirrored |
  | `$800000` memory card | 4 MiB | `rom` | odd bytes of the 8 KiB card, mirrored |
  | `$C00000` system ROM | 1 MiB | `rom` | 512 KiB, mirrored |
  | `$D00000` backup RAM | 1 MiB | `rom` | 64 KiB, mirrored; reads only |
  | `$E00000` upload window | 1 MiB | `rom` | decodes only while a target is selected |

  A read that crosses a window edge returns the readable prefix, as on the
  Mega Drive.
- **Breakpoints and watchpoints.** `Z0`/`Z1` install instruction rules and
  `Z2`/`Z3`/`Z4` access rules in the 68000's logical map (ADR-0013 stop
  machinery). Unlike the Mega Drive's work-RAM restriction, any 24-bit range
  of the map is accepted, because a watch is a rule on the bus and not a
  storage mirror.
- **Mutation.** `M` and `X` are `GdbWrite` entries and `P`/`G` register
  pokes are `RegisterPoke` entries in the family's mutation transcript. Only
  program RAM takes a write; a write to any other 68000 address (a port,
  ROM, a device window) answers `E30`, not `E14`. A register poke needs an
  instruction boundary, so one at the reset cut answers `E14`.
- **Not served.** The Z80 sound CPU is not exposed; the stub is one thread.
  The cartridge board (`System<NeoGeo>`) plugs in by filling
  `NeoBoard::MAIN_MAP` and implementing `GdbTarget` for its session.
  `top-run --gdb` still loads a Mega Drive cartridge only; the Neo Geo CD
  attaches through the desktop (`topemu --gdb` with a disc).

## 32X SH-2

A 32X cartridge attaches through `topemu --gdb` with the descriptor in
`crates/top-runtime/src/gdb/sh2.rs`. The master SH-2 is thread 1 and the
slave is thread 2. `top-run --gdb` and the 32X CD do not offer this target.

No client was run for this record. The claims come from reading GNU GDB 16.3
(tag `gdb-16.3-release`).

| Claim | Source | Confidence |
|-------|--------|------------|
| Register numbers: `r0`..`r15` are 0..15, `pc` 16, `pr` 17, `gbr` 18, `vbr` 19, `mach` 20, `macl` 21, `sr` 22 | `gdb/sh-tdep.h` | high (source) |
| The SH target reads no register list from a target description, so ours names only the architecture | `gdb/sh-tdep.c` | high (source) |
| The architecture is called `sh2` | `bfd/cpu-sh.c` | high (source) |
| A software breakpoint has kind `2` | `gdb/sh-tdep.c` | high (source) |
| Values are big-endian | The 32X runs its SH-2s in big-endian mode | high |

- **Registers.** Read only. `P` and `G` answer `E30`.
- **Memory.** Reads are side-effect-free and see the selected processor's
  cache. `M`/`X` write SDRAM and the frame buffer page being drawn, and
  update any cached copy in both processors. Other addresses answer `E30`.
- **Breakpoints.** `Z0`/`Z1` with kind `2` at an even address.
- **Watchpoints.** `Z2`/`Z3`/`Z4` match each byte that the selected processor
  transfers on its bus. DMA is not reported. **A read that hits the on-chip
  cache makes no bus transfer, so `Z3` and `Z4` do not report it.** The first
  resume after such a watch prints this limit on the GDB console. To see every
  read of a variable, use its uncached address (`0x20000000` added) in the
  program. A cached read that misses fills a 16-byte line and can stop on a
  neighbouring address.
- **Steps.** A step retires one instruction of the selected processor. The
  other processors keep running.
- **Claims.** An integrity claim disables the stub and drops its rules.

```text
topemu GAME.32x --gdb 127.0.0.1:2345
sh-elf-gdb program.elf
(gdb) set endian big
(gdb) target remote 127.0.0.1:2345
(gdb) info threads
```

## PC-FX V810

`System<Pcfx>` attaches through `topemu --gdb`. It uses the shared packet
handler with the V810 descriptor in `crates/top-runtime/src/gdb/v810.rs`.
`top-run --gdb` does not load PC-FX media.

### Client qualification

No build or run of any client was done for this record; every claim below
comes from reading sources. Pinned versions:

- **L**: SupernaviX `v810-llvm` (an LLVM fork with a V810 LLDB),
  commit `3e96e97e6bdb2dedbfcd0f212cf44d4310c6bd60`, release
  `llvm-v810-2026-11-30`:
  `lldb/source/Plugins/ABI/V810/ABIV810.cpp`,
  `lldb/source/Plugins/Process/gdb-remote/ProcessGDBRemote.cpp`,
  `lldb/source/Target/Platform.cpp`, `lldb/source/Utility/ArchSpec.cpp`.
- **G**: GNU GDB 16.3, `gdb/v850-tdep.c` and `bfd/cpu-v850.c`.
- **T**: `jbrandwood/v810-gcc`, commit
  `7d37f0ed46d862c81e309136b441994f18a0af25` (binutils and GCC patches;
  no GDB patch).

| Claim | Source | Confidence |
|-------|--------|------------|
| LLDB knows the `v810` architecture: little-endian, 4-byte addresses, 2-byte minimum instruction | L `ArchSpec.cpp` | high (source) |
| Register order: `r0`..`r31`, `eipc`, `eipsw`, `fepc`, `fepsw`, `ecr`, `psw`, `pir`, `tkcw`, `chcw`, `adtre`, `sr29`, `sr30`, `sr31`, `pc` (numbers 0..45) | L `ABIV810.cpp` | high (source) |
| Every register is 4 bytes; `r2` is the frame pointer, `r3` the stack pointer, `r31` the link register | L `ABIV810.cpp` | high (source) |
| `g`/`G`/`p`/`P` values are little-endian, the target byte order | L `ArchSpec.cpp`, RSP rule | high |
| LLDB reads `target.xml` and takes the register list from it | L `ProcessGDBRemote.cpp` | medium (needs XML support in the build) |
| LLDB has no V810 trap opcode, so `Z0` carries kind `0` | L `Platform.cpp` | medium (inferred, not observed) |
| Public GDB has no V810 target; its v850 targets use 66 registers with `pc` at 64 and `sr6`..`sr31` after `psw` | G, T | high for G, medium for "no other patched GDB" |

A stock v850 GDB is **not** supported: only its first 38 registers
(`r0`..`r31`, `eipc`..`psw`) line up, so it would misread `pc`
(`U-1723`).

### Behaviour

- **Registers.** `PC`, `PSW`, `EIPC`, `EIPSW`, `FEPC`, `FEPSW`, the GPRs,
  `ADTRE` and `CHCW` (only its `ICE` bit) are writable. `ECR`, `PIR` and
  `TKCW` are read-only; `sr29`..`sr31` read as `xxxxxxxx`; writes to any of
  these answer `E30`. An odd `PC` answers `E22`. The core drops the low bit
  of `EIPC`/`FEPC`/`ADTRE` and reserved `PSW` bits. A write away from an
  instruction boundary answers `E14`. A `G` packet submits only changed
  registers, as one transaction.
- **Memory.** One 32-bit address space: the V810 memory space. I/O space is
  not reachable. Reads are side-effect-free peeks. `M`/`X` write main RAM
  and backup memory only, atomically; ROM, ports, open bus and ranges that
  cross a storage edge answer `E30`. A written backup store stops
  persisting for the session.
- **Breakpoints.** `Z0`/`Z1` with kind `0` or `2` at an even address.
- **Watchpoints.** `Z2`/`Z3`/`Z4` match CPU accesses by start address; the
  stub widens a range to its first word and filters byte lanes. A range
  that crosses a word boundary takes every lane, so it can also stop on a
  neighbouring byte of the first word.
- **Claims.** An integrity claim disables the stub and drops its rules.
- **Reverse execution** is not offered.

### Connecting

With the V810 LLDB, and an ELF of the program for symbols:

```text
topemu GAME.cue --gdb 127.0.0.1:2345
lldb program.elf
(lldb) gdb-remote 127.0.0.1:2345
(lldb) register read
(lldb) breakpoint set --address 0x8000
(lldb) watchpoint set expression -w write -s 2 -- 0x1000
(lldb) continue
(lldb) thread step-inst
(lldb) memory read --size 4 --count 4 0x1000
```

## Limitations

The list below describes the 68000 targets.

- Only the 68000, one thread, and one client session are supported (the Neo
  Geo family's Z80 is not exposed).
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

## PC Engine HuC6280

`topemu --gdb` exposes the HuC6280 in PC Engine, TurboGrafx-16, SuperGrafx
and native CD sessions. The listener binds to loopback. Attaching pauses a
running session at its current cut. Detach or disconnect removes rules that
belong to the remote connection. Integrity mode refuses a new attachment
and closes an active listener.

### Client qualification

The [LLVM-MOS DWARF overview](https://www.llvm-mos.org/wiki/DWARF_overview)
documents LLDB attaching to a 6502 GDB stub. Its
[MOS DWARF specification](https://www.llvm-mos.org/wiki/DWARF_specification)
defines debug-info register numbers. The
[GDB target description format](https://sourceware.org/gdb/current/onlinedocs/gdb.html/Target-Description-Format.html)
and [LLDB remote debugging manual](https://lldb.llvm.org/use/remote.html)
describe the protocol used for transport and target negotiation. These
sources establish the 6502 workflow and RSP format with high confidence.
HuC6280 register and banked-code interoperability remains unverified
([U-1611](../unknowns/U-1611-huc6280-gdb-client.md)). No client was installed,
built, or run for this qualification.

### Wire layout and address semantics

`qXfer:features:read:target.xml` advertises `huc6280` and
`org.topemu.huc6280.core`. The table gives decimal register numbers.
RSP packet fields use hexadecimal numbering, so speed is `pe` and the
program counter is `p5`. The `g` and `G` packets carry 16 bytes in order.

| Numbers | Registers | Width |
|---------|-----------|-------|
| 0–4 | A, X, Y, S, P | 8 bits each |
| 5 | PC | 16 bits, little-endian |
| 6–13 | MPR0–MPR7 | 8 bits each |
| 14 | Speed (0 low, 1 high) | 8 bits, read-only |

S is the raw stack register. Status writes follow the native probe's
normalization of the break bit. A bulk write may echo the current speed
byte unchanged. A request that changes speed refuses the entire register batch.

Memory and rule addresses are logical CPU addresses in `0000`–`ffff`.
Each access uses the current MPR for its 8 KiB page. A breakpoint follows
the logical address across remaps. The stub accepts `Z0` and `Z1` with
kind 0 or 1. `Z2`–`Z4` match CPU accesses to logical bytes. Single
stepping uses the CPU's native instruction-step rule. There is no cached
memory-map document because MPRs and mapper windows can change.

Reads use side-effect-free peeks. With writes enabled, the probe resolves
every byte to writable backing storage before committing an `M` or `X`
packet. A range that includes a ROM, device or unmapped byte is refused
in full. `P`, `G` and explicit resume addresses obey the probe's
register and instruction-boundary restrictions.

## Atari 7800 SALLY

The desktop loopback listener exposes SALLY's little-endian `A`, `X`, `Y`, `S`,
`P` and `PC` registers as a `mos6502` target. Reads and breakpoint addresses
use the current 16-bit CPU mapping. Watchpoints report completed SALLY read
and write strobes. MARIA DMA has its own debugger stream.

The listener defaults to read-only for Atari 7800. Start with `--gdb-write` to
admit register pokes and writes to contiguous writable storage through the
debugger's mutation journal. The probe checks the cut and mapping before
applying a packet. Register writes require a safe opcode boundary. Client
architecture negotiation has yet to be verified with a native GDB client.
