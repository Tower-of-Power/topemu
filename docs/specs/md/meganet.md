# Tec Toy Mega Net — cartridge UART and host modem

Status: implemented. Spec for `Mapper::MegaNet` in `top-cart` and
the host modem in `top-runtime::meganet`.

## Source

Cartridge behaviour comes from one document, cited as **MN1**:

> archived project notes, *Tec Toy Mega Net (Brazil, 1995): cartridge, modem and online
> protocol*, `knowledge/topics/meganet-tectoy-protocol.md` (2026-12). Our own
> recursive-descent disassembly of the cartridge program. It cites a ROM address
> for every routine. No emulator source was read.

MN1 reads the program, not the board. A claim about what the program *does*
(addresses it touches, bytes it sends, what it waits for) is `single-source`
(code reading). A claim about the hardware behind those addresses is weaker, and
each one is marked. Open points are in [U-0590](../../unknowns/U-0590-md-meganet-uart-decode.md),
[U-0591](../../unknowns/U-0591-md-meganet-uart-reset.md) and
[U-0592](../../unknowns/U-0592-md-meganet-modem-line-timing.md).

The cartridge program speaks the host login, link framing and `#…#` session
protocol described in MN1 §3–§7. The runtime can answer login and link frames
locally and relay session bytes to the service, or relay the entire modem
stream to the reference Python server.

## 1. Identification

| item | value | citation |
|---|---|---|
| image | `Mega Net (Brazil) (Program)`, 262144 bytes | MN1 Source |
| SHA-1 | `7969FE1B43D29B65A1E24E118F4A6FEA27437E9C` | MN1 Source |
| CRC32 | `FAB33CC2` | computed |
| header | `SEGA MEGA DRIVE`, title `MEGA NET`, serial `GM 00000000-00`, no `RA` | MN1 Source |

Selection is by hash only: one `role=exception` row in
[board-profiles.csv](board-profiles.csv) with `mapper=MegaNet` (source key
`MN1`). The header carries nothing that identifies the modem, so a header rule
would be a guess. Without the row the image loads as plain linear and the
program waits forever at "Inicializa MODEM", which is what the owner saw.

## 2. Address map

| range | behaviour | confidence |
|---|---|---|
| `$000000–$1FFFFF` | ROM, linear. The 256 KiB image is not mirrored; reads past it are undriven, as on a plain linear board. | `single-source` (MN1 Source: code only in the image) |
| `$200001–$20000F`, odd bytes | UART registers, index = (address − `$200000`) / 2 | `single-source` (MN1 §1: every UART access) |
| even bytes of `$200000–$20000F` | undriven | `unknown` (U-0590) |
| `$200010–$3FFFFF` | undriven | `unknown` (U-0590) |

`device_window` is `$200000–$3FFFFF`, so the ROM keeps the linear fast path.
A word access drives only the low (odd) lane. A debugger peek of a register is
refused (`debug_port`), because an RBR read consumes a byte.

## 3. UART register model

An 8250/16450-class part, polled, no FIFO, no interrupts (MN1 §1: FCR never
written, IER always 0, IRQ2/IRQ4 vectors are `nop; rte`). The part number and
its clock are not visible in the code (MN1 open question 3).

| index | address | read | write |
|---|---|---|---|
| 0 | `$200001` | DLAB=1: DLL. Else RBR: the receive-queue head, or the last byte read when the queue is empty | DLAB=1: DLL. Else THR: append to the transmit queue |
| 1 | `$200003` | DLAB=1: DLM. Else IER (low 4 bits) | DLM / IER |
| 2 | `$200005` | IIR = `$01` (no interrupt pending) | ignored (no FCR on a 16450) |
| 3 | `$200007` | LCR | LCR; bit 7 is DLAB |
| 4 | `$200009` | MCR (low 5 bits) | MCR, stored only: DTR/RTS drive nothing |
| 5 | `$20000B` | LSR: bit 0 DR = receive queue not empty; bits 5–6 THRE/TEMT = transmit queue not full | ignored |
| 6 | `$20000D` | MSR: bit 7 DCD from the host modem; other bits 0 | ignored |
| 7 | `$20000F` | SCR | SCR |

- **Read effect.** A CPU read of RBR (DLAB=0) pops the queue head into the RBR
  latch. The pure bus sample (`read_driven`) never consumes; the effect edge
  (`apply`) does. A DMA sample does not consume.
- **Drain.** The program's UART init makes 256 RBR reads in a row to drop stale
  bytes (MN1 §1, `$97C8`). Each read pops, so the queue empties, as the program
  expects.
- **DLAB.** The program writes LCR=`$83`, DLL=`$30`, DLM=0, LCR=`$03`
  (MN1 §1). With DLAB set, index 0 and 1 reach the divisor latch and nothing is
  transmitted.
- **DTR ignored.** MCR is always 0 (MN1 §1: "DTR is never raised"). The modem
  must behave as `&D0`, so MCR drives nothing.
- **Power-on.** Every register reads 0 except IIR (`$01`) and LSR (`$60`). The
  program initialises every register it uses before use. Console reset leaves
  the UART and both queues unchanged (U-0591).

## 4. Queues, timing and determinism

Both queues (1024 bytes each) and every register live in one volatile
cartridge `MemBlock` (key 7), so snapshots, rewind and run-ahead carry them.
The CART scalar layout and `schema.lock` do not change.

- **No line-rate pacing.** The program checks LSR.DR before every receive and
  LSR.TEMT before every send (MN1 §1.1), so it does not need 2400 bit/s
  cadence. Bytes move only at field boundaries. A full transmit queue clears
  THRE/TEMT, so the program's own 20 s transmit wait applies back-pressure. The
  differences this makes are in U-0592.
- **Host boundary.** `top-core` has no clock, thread or socket for this device.
  After each completed field the runtime calls
  `NativeSession<Md>::meganet_exchange`, which drains the transmit queue, sets
  DCD and appends received bytes. Nothing changes inside a field.
- **Outside input.** Received bytes come from the network, so the session counts
  each exchange that delivers bytes as an outside write
  (`EnhancementClass::MachineAltering` in the integrity report), the same rule as
  a memory import. The exchange is refused while the integrity gate is closed.
  Replays and netplay do not carry modem traffic.

## 5. Host modem (high-level emulation)

`top-runtime::meganet::Hayes` answers what the program waits for and nothing
else (MN1 §2, §10). It is not a modem model.

| state | guest byte | result |
|---|---|---|
| command | any | echoed, CR included, never an LF (MN1 §2.1, `$9830`: every byte is compared) |
| command | CR ending a line that starts with `AT` | `0\r` (`V0` OK) for every configuration command (MN1 §2.2) |
| command | CR ending `AT…D…` | dial: probe the Worker or connect to the configured TCP server, then send `1\r` (CONNECT) before any server byte or `3\r` (NO CARRIER) on failure (MN1 §2.1, §2.3, §10) |
| command | CR ending `ATH` / `ATH0` | `0\r`, close the connection. `ATH1` takes the line off hook and only answers `0\r` (MN1 §2.2) |
| command | CR ending `ATA` | `3\r`: answering is not supported (fax and the factory jig only, MN1 §8, §9) |
| command | CR ending a line that is not `AT…` | no result (`+++\r` and empty lines from the reset loop, MN1 §2.4) |
| dialling | any | ignored; the program sends nothing while it waits for the digit |
| online | any | to the gateway or TCP stream, no echo. `+++` immediately followed by CR returns to command mode and queues `0\r`, with no guard time (MN1 §2.4). This closes the gateway call and leaves a TCP socket open until hang-up or redial. |
| dropped (server closed) | any | discarded, no echo, until `+++\r`. Nothing is sent to the guest: the program never looks for NO CARRIER in data mode and leaves by its own timeouts (MN1 §10) |

The dialled number is logged and otherwise ignored: every dial goes to the
configured server. The dial command the program sends is `ATX3DT<number>` or
`ATX3DP,<number>` (MN1 §2.3), so `D` is found by walking the AT command line,
not by a `ATD` prefix. `CONNECT` is answered as `1`, the only code the program
accepts besides `10` (MN1 §2.1, `$7F3A`).

TCP connect runs on its own thread (10 s timeout per resolved address). The
gateway checks `GET /v1/health` on a worker thread with a 10 s timeout before
reporting CONNECT. The desktop notice and log show the reason for a dial
failure. Gateway login, link and network I/O also run on worker threads. The
field pump exchanges queued bytes without blocking on the network.

### Configuration

The server is resolved in this order:

1. environment variable `TOP_MEGANET_SERVER`;
2. desktop configuration, global `[options]` key `meganet_server`;
3. default `https://meganet.topemu.org`.

Use an `https://` base URL for the Worker gateway and `tcp://host:port` for the
raw Python server or other TCP debugging. Bare `host:port` continues to use
raw TCP. Plain HTTP is accepted only at the loopback addresses `127.0.0.1`
and `[::1]` for local Worker testing. URL schemes are case-insensitive.

The desktop enables the `meganet-gateway` runtime feature. Command-line and
benchmark tools omit it and can still use an explicit TCP address.
Mega Net online is exclusive to the desktop app. The libretro core intentionally
has no Mega Net modem.

The runtime attaches the modem only when the loaded board is `MegaNet`. It logs
to standard error with the prefix `topemu: meganet:`: the server address at
attach, every command line (`AT> …`), dial, connect, hang-up and connection end.

### HTTPS gateway

After CONNECT, the gateway sends the Mega Net banner and login prompt. It
accepts the cartridge's fixed host credentials and ACKs `MAURICIO` and the
first DLE or NUL training byte once each. These steps happen locally (MN1 §3,
single-source).

The gateway accepts frames of up to 127 bytes. The checksum is the 16-bit sum
of length, sequence and all payload bytes. The cartridge sends it low byte
first and the gateway sends it high byte first. The gateway ACKs valid frames
and duplicates, delivering each payload only once. Valid empty cartridge frames
are ACKed and dropped without starting an exchange. The gateway NAKs bad frames and ends
the call after ten bad frames without accepting a new one. Server frames are
nonempty and use stop-and-wait, with ten attempts and ten seconds per ACK. One reader
recognizes ACK and NAK bytes outside frames and can ACK incoming frames while
an HTTP request is pending (MN1 §4 and the reference bridge, single-source).

The gateway posts to `/v1/exchange` with User-Agent `TowerOfPower-MegaNet/1`.
It starts with `{"v":1,"state":null,"acked":null,"data":""}` and relays the
Worker's welcome. Responses contain a signed `state` string, an integer
`response` ID, base64 `data` and boolean `hangup`. For each subsequent request,
the gateway combines queued cartridge payloads, passes the previous state
and supplies the ID of the latest nonempty response whose frames were all
ACKed. Empty responses leave that ID unchanged. There is one request in flight
at a time. Each exchange has a 30 s timeout, matching the reference bridge.
Network errors and HTTP 5xx responses permit three retries with backoff. The
cartridge may time out before all retries finish. A retry after an ambiguous
failure can repeat a side effect such as a mail upload. Exhausted retries or a
Worker hang-up end the call, and input is
discarded until Hayes escape. See the [Worker API contract][worker] and
[reference bridge][bridge].

[worker]: https://github.com/Tower-of-Power/meganet-server/blob/feat/https-worker/worker/README.md#api-v1
[bridge]: https://github.com/Tower-of-Power/meganet-server/blob/feat/https-worker/meganet_server/bridge.py

## 6. Tests

- `crates/top-cart/tests/meganet.rs`: register map, DLAB, LSR with and without
  data, RBR pop and last-byte read, 256-read drain, transmit back-pressure, odd
  lane only, no ROM mirror, carrier bit, snapshot round trip.
- `crates/top-cart/src/profiles.rs`: the hash selects `Mapper::MegaNet`.
- `crates/top-runtime/src/meganet/tests.rs`: every command of MN1 §2.2–§2.4,
  tone and pulse dial, CONNECT before server bytes, NO CARRIER, escape and
  hang-up, server close; a modem against a local TCP listener.
- Gateway tests cover login, checksum byte order, corrupt and duplicate
  frames, retransmission, concurrent receive during HTTP, batching and response IDs.
- `crates/top-runtime/tests/meganet_server.rs`: a cartridge-side driver written
  from MN1 (each step cites its routine) runs a full session through the real
  UART registers and modem. The raw TCP scenarios need
  `TOP_MEGANET_TEST_SERVER`. The local Worker scenario needs Wrangler, fresh
  local D1 migrations and `TOP_MEGANET_TEST_WORKER`. It covers account creation,
  welcome, news, mail to self, an unknown-address bounce, the suggestion reply
  and acknowledgement of downloaded mail. These server tests are opt-in.

Real program, headless (2026-12-10): `top --headless --script` boots the image
with the modem attached and reaches the main menu and the "1ª VEZ" registration
form. It did not get as far as dialling. The program refuses to connect until
user, password and phone are filled (MN1 §5.3), those fields live only in work
RAM, and the form is typed on an on-screen keyboard whose pointer moves only
while a direction is held. A script cannot write work RAM, and scripting the
pointer for the 16 mandatory fields was not practical. The dial path is
therefore checked by the UART-level session above and by the owner on the
desktop build.
