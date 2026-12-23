<!-- SPDX-License-Identifier: MPL-2.0 -->
This spec is a staging document for #842. It moves into the header of the module that implements the
device, in the same pull request, and this file is then removed.

# Spec — gb/link port: Mobile Adapter GB (`CGB-005`)

Behaviour spec written under the two-stage clean-room pipeline
([CLEAN-ROOM.md](../../process/CLEAN-ROOM.md)). It describes the device as the console sees it through
the serial port.

- System / chip: `gb` / link port accessory
- Status: draft
- Scope: the Game Boy Color side. The 32-bit mode of the Game Boy Advance is described only as far as
  it changes the packet. The phone connector and the services behind it are out of scope.
- Provenance: the author read the public protocol text \[1\], an open implementation of the adapter
  \[2\], a decompilation of the vendor's client library for the Game Boy Advance \[3\], a test program
  with its notes \[4\], and a disassembled Game Boy Color driver that \[4\] lists among its sources.
  Whoever implements the device works from this spec and not from those sources.

**How far the sources are independent.** People who wrote \[2\] and \[3\] also contributed to
\[1\]. Where \[1\] and \[2\] agree, that is one voice: `single-source`. `consensus` below means that the
vendor's own client code \[3\] agrees too. \[3\] proves what a console sends and accepts. It does not
prove what the adapter does.

## Behaviour

### 1. Overview

The adapter connects a mobile phone to the link port. The console is always the clock master. The
adapter answers with one byte for each byte it receives, and never starts a transfer. Commands and
replies are packets in the same format. The adapter opens calls, logs in to an internet provider,
and carries TCP and UDP data; mail and web protocols are the game's work (claims 1 and 2).

| Device byte | Sent on the wire | Device |
|---|---|---|
| `$00` | `$80` | Game Boy Color |
| `$01` | `$81` | Game Boy Advance |
| `$08` | `$88` | Blue adapter, PDC phones |
| `$09` | `$89` | Yellow adapter, cdmaOne phones |
| `$0A` | `$8A` | Green adapter, PHS phones. Never sold |
| `$0B` | `$8B` | Red adapter, DDI Pocket phones |

### 2. Serial timing

A Game Boy Color uses its internal clock with the fast rate: `SC = $83`. Known drivers write `$03`
first and `$83` after it (claim 3). Times in 2^24 Hz ticks:

| CPU speed | Bit rate | Ticks per bit | Ticks per byte |
|---|---|---|---|
| Normal | 262,144 Hz | 64 | 512 |
| Double | 524,288 Hz | 32 | 256 |

The 64 KB/s in \[1\] is the double-speed figure. Bits go most significant first, as in every transfer
of this port. How the adapter recovers from an incomplete byte, and whether it takes the slow clock,
is open ([U-3786](../../unknowns/U-3786-gb-mobile-adapter-bit-level.md)).

The protocol states no gap between bytes. The vendor library spaces its bytes 0.2 ms apart, and 0.4 ms
for the blue adapter (claim 4). Whether an adapter fails with a shorter gap is part of
[U-3782](../../unknowns/U-3782-gb-mobile-adapter-latency.md).

| Interval | Value | Ticks | Claim |
|---|---|---|---|
| Wait after the wake-up byte | About 100 ms. The vendor library waits 120 ms | 1,677,722 | 5 |
| No byte received → sleep | 3 s | 50,331,648 | 6 |
| Change between 8-bit and 32-bit mode | Allow 100 ms | 1,677,722 | 14 |

### 3. Sleep, wake-up and idle

- After power-on, and after 3 s without a byte, the adapter sleeps. Going to sleep cancels the
  command in progress, closes every connection, hangs up and ends the session (claim 6).
- The first byte that the console sends wakes the adapter. The byte returned during it is garbage, and
  bytes sent in the next 100 ms can be garbage too (claim 5,
  [U-3780](../../unknowns/U-3780-gb-mobile-adapter-wake.md)). The vendor library sends `$4B` as this
  byte.
- An awake adapter that has nothing to say returns **`$D2`**. A console that has nothing to say sends
  **`$4B`** (claim 7).
- With no adapter fitted the console reads `$FF`, because the input is pulled high. The vendor library
  reports "no adapter" when both acknowledge bytes are `$FF` (claim 7).

### 4. Packet

| Field | Bytes | Content |
|---|---|---|
| Magic | 2 | `$99 $66` |
| Command | 1 | Section 7. A reply has bit 7 set |
| Unused | 1 | `$00` |
| Length | 2 | Length of the data, high byte first. The high byte must be 0 |
| Data | 0–255 | Command data |
| Checksum | 2 | High byte first |
| Acknowledge | 2 | Section 5 |

- The checksum is the 16-bit sum of the four header bytes and all data bytes. It does not include the
  magic (claim 8).
- Game Boy Color software sends at most 254 data bytes. \[1\] says that the adapter discards packets
  above 255. What it does after such a header is open
  ([U-3781](../../unknowns/U-3781-gb-mobile-adapter-malformed.md)).
- The receiver searches for `$99` followed by `$66`. Other bytes are ignored. In \[2\], `$99 $99 $66`
  also starts a packet (claim 9).

### 5. One exchange, byte by byte

In this table both columns are the **same** transfer. This is the order that a console sees.

| Step | Console sends | Adapter returns |
|---|---|---|
| Request | Magic, header, data, checksum | `$D2` for every byte |
| Request acknowledge 1 | Its device byte, `$80` | The device byte of the adapter, for example `$88` |
| Request acknowledge 2 | `$00` | Command with bit 7 inverted, or a transport error |
| Start | `$4B` | `$D2` |
| Wait | `$4B`, repeated | `$D2` until the reply is ready |
| Reply | `$4B` for every byte | Magic, header, data, checksum |
| Reply acknowledge 1 | Its device byte, `$80` | The device byte of the adapter |
| Reply acknowledge 2 | Acknowledge, or a transport error | `$00` |
| Idle | `$4B`, or a new packet | `$D2` |

Rules (claims 10 to 13):

1. **Transport errors**, in the second acknowledge byte: `$F0` unknown command, `$F1` wrong checksum,
   `$F2` internal error. After one of them the adapter sends no reply and searches for a new packet.
   When a packet has both an unknown command and a wrong checksum, \[2\] reports `$F1`.
2. `$F2` has two known causes: the transfer buffer is full, or the command was cancelled because the
   console was silent for more than about 2 s but less than the 3 s of the sleep timer. Both come from a
   comment in \[2\]; no code there raises this error (U-3782).
3. The sender repeats the whole packet after a transport error. The number of attempts and the pause
   are the console's choice; the sources give different numbers.
4. The byte after acknowledge 2 must be `$4B`. If it is not, the adapter drops the command, sends no
   reply, and searches for a new packet. That byte can already be the `$99` of the next packet.
5. Command `$0F` is acknowledged with `$8F` and has no reply.
6. For the reply, the console sends as acknowledge 2 either the plain command (\[1\], and the Game Boy
   Color driver) or the command with bit 7 still set (\[3\]). The adapter must accept any value except
   `$F0`, `$F1` and `$F2`. After one of those three it returns one `$D2` and then sends the same
   reply again from the magic.
7. In \[2\], adapters other than the blue one check that acknowledge 1 of a request is `$80` or
   `$81`. If it is not, they return to the search. What they put on the wire then is part of U-3781.

**Trap.** \[2\] returns the byte for the *next* transfer, not for the current one. Descriptions that
were derived from its code place both acknowledge bytes one transfer too early. \[4\] has such a table
and calls the difference a delay of its emulator setup. The table above is the order in \[3\], and it
is the order that \[2\] gives when its return value is sent in the next transfer.

### 6. Session and telephone states

The adapter has a session flag, a line state, two connections and a serial mode.

```text
             $10                    $12 to a provider            $21
 no session ------> session, idle ----------------------> call ------> logged in
     ^                 |   ^  |                             |  <------
     | $11, 3 s        |   |  | $12 to a phone, $14         |    $22
     +-----------------+   |  v                             |
       from any state      | call with another phone        |
                           +--------------------------------+
                             $13 from any call or logged-in state
```

| State | `$17` byte 0 | Data transfer (`$15`) |
|---|---|---|
| No phone connected to the adapter | `$FF` | Error 1 |
| Idle | `$00` | Error 1 |
| Incoming call, still ringing | `$01` | Error 1 |
| Call that this side dialled, also when logged in | `$04` | To the other phone, or to a connection when logged in |
| Call that this side answered | `$05` | To the other phone |

- Bit 2 means that the line is in use, bit 0 that the call is an incoming one (claim 15). One known
  program refuses to work with the value 5.
- **Before `$10` the adapter answers no other command**, according to \[1\]. Section 9 gives the
  difference with \[2\]; see U-3781.
- `$11` ends the session: it closes the connections, hangs up and returns to 8-bit mode.
- `$16` has the effect of `$11` and then `$10`. The session stays open.
- `$13` closes the connections and hangs up. `$22` closes the connections and keeps the call.
- "Line busy" has two forms. Bit 2 of `$17` says that the adapter's own line is in use. Error 0 of
  `$12` says that the number called is busy.

### 7. Commands

A successful reply has the command with bit 7 set. A failed command has the reply `$EE` (`$6E` with
bit 7 set) with two data bytes: the failed command, without bit 7, and an error code.

| Command | Data from the console | Data in the reply |
|---|---|---|
| `$0F` Empty | none | No reply |
| `$10` Begin session | The 8 ASCII bytes `NINTENDO` | The same 8 bytes |
| `$11` End session | none | none |
| `$12` Dial | 1 byte for the call type, then the number in ASCII | none |
| `$13` Hang up | none | none |
| `$14` Wait for a call | none | none |
| `$15` Transfer data | Connection number, then 0–254 bytes | Connection number, then the bytes received |
| `$16` Reset | none | none |
| `$17` Telephone status | none | 3 bytes: state, adapter value, extra value |
| `$18` 32-bit mode | 1 byte: 1 on, 0 off | none |
| `$19` Read configuration | Offset, length | Offset, then the data |
| `$1A` Write configuration | Offset, then the data | Offset (see section 9) |
| `$21` Log in | Length and login name, length and password, two DNS addresses | Own IP address, two DNS addresses |
| `$22` Log out | none | none |
| `$23` Open TCP | IP address, port (high byte first) | Connection number |
| `$24` Close TCP | Connection number | Connection number |
| `$25` Open UDP | IP address, port (high byte first) | Connection number |
| `$26` Close UDP | Connection number | Connection number |
| `$28` DNS query | Host name in ASCII | IP address |
| `$3F` Firmware version | none | No reply; section 7.5 |

IP and DNS addresses are 4 bytes, first octet first.

#### 7.1 Telephone

- **Call type** of `$12`. Games send 0 to the blue adapter, 1 to the green and red ones and 2 to the
  yellow one. \[1\] adds that blue also accepts 16, red also accepts 9, and yellow does not check.
  The meaning is not known ([U-3783](../../unknowns/U-3783-gb-mobile-adapter-status-values.md)).
- The number has at most 32 characters. Only `0`–`9`, `#` and `*` count, and others are skipped.
- `$14` answers a call that is ringing. If there is none, it fails with error 0. \[1\] says that it
  fails at once; \[2\] first waits 1 s
  ([U-3788](../../unknowns/U-3788-gb-mobile-adapter-call-timing.md)).
- `$17` byte 1 is `$4D` for blue and `$48` for yellow and red. Byte 2 is normally 0. One known game
  removes its daily time limit when byte 2 is `$F0` (claim 15).

#### 7.2 Transfer data

- After a login, byte 0 selects the connection. In a call between phones it is ignored, and consoles
  send `$FF`.
- The reply carries what has arrived so far, at most 254 bytes. The console repeats the command, with
  or without data, to read more.
- If a TCP request has no data to send and nothing has arrived, the adapter waits up to 1 s before it
  replies with no data.
- **Remote close.** When the server has closed a TCP connection and all data was read, the reply is
  `$9F` instead of `$95`. The connection number is free again.
- In a call between phones a lost call is not reported here. The console finds it with `$17`.
- The vendor library puts a length byte in front of its data in phone calls. That is its own
  convention and passes through the adapter like other data.

#### 7.3 Configuration memory access

One command reads or writes at most 128 bytes. An access that crosses the end of the 256 bytes fails
with error 2 and has no partial effect. A read or write of length 0 succeeds in \[2\].

#### 7.4 Internet

- Login name and password have at most 32 bytes each. A DNS address of `0.0.0.0` in the request asks
  the adapter to choose one, and the reply then has it. For an address that the console gave, the
  reply has `0.0.0.0`.
- There are two connections, numbered 0 and 1 in \[2\]. TCP and UDP share them.
- `$28` also accepts a dotted IPv4 address and converts it without a query. A zero byte ends the name.

#### 7.5 Firmware version

`$3F` makes the adapter send its version on the phone side and enter a test state. There it ignores
all commands except `$16`, and for the blue adapter also `$11`. No game is known to use it
([U-3785](../../unknowns/U-3785-gb-mobile-adapter-test-mode.md)).

#### 7.6 Error codes

| Command | 0 | 1 | 2 | 3 | 4 |
|---|---|---|---|---|---|
| `$10` | | Session already open | Wrong data | | |
| `$11` | | | Could not disconnect (?) | | |
| `$12` | Number busy | Already in a call | Wrong call type | No phone, or the call failed | Call not made, redial |
| `$13` | | No call | | | |
| `$14` | No incoming call, or no phone | Already in a call | | Rings, but the answer failed | |
| `$15` | Bad connection, or it failed | No call | | | |
| `$16` | Could not disconnect (?) | | | | |
| `$18` | | | Value not 0 or 1 | | |
| `$19` | Memory failed | | Outside the memory, or more than 128 | | |
| `$1A` | Memory failed | | Outside the memory, or more than 128 | | |
| `$21` | | Not in a call | Not known, maybe a timeout | Not known, maybe internal | |
| `$22` | Not logged in | No call | Not known, maybe a timeout | | |
| `$23`, `$25` | No free connection | Not logged in | | Connection failed | |
| `$24`, `$26` | Connection not open | Not logged in | Not known | | |
| `$28` | | Not logged in | Bad name, or not found | | |

Codes that the sources mark as doubtful, or on which they differ, are in
[U-3784](../../unknowns/U-3784-gb-mobile-adapter-replies.md).

#### 7.7 32-bit mode

Only Game Boy Advance software uses it. The mode changes after the reply to `$18` ends. Every transfer
then has 4 bytes, first byte in the highest bits. Data is padded with zeros to a multiple of 4; the
length and the checksum do not count the padding. Each acknowledge has two more zero bytes, so it
is one transfer: the console sends its two bytes while it receives the adapter's (claim 14). A Game Boy
Color cannot do these transfers, but the command itself works in 8-bit mode and must be accepted.

### 8. Configuration memory

256 bytes, kept without power. Software uses the first 192 (claim 16).

| Offset | Size | Content |
|---|---|---|
| `$00` | 2 | ASCII `MA` |
| `$02` | 1 | `$01` while the setup program registers, `$81` when done |
| `$03` | 1 | Not documented |
| `$04` | 4 | First DNS address |
| `$08` | 4 | Second DNS address |
| `$0C` | 32 | Login name. The setup program fills 10 characters |
| `$2C` | 30 | Mail address |
| `$4A` | 44 | Mail servers: SMTP name at `$4A` (20 bytes), POP name at `$5E` |
| `$76` | 24 | Provider 1: 8 bytes of telephone number, 16 bytes of name |
| `$8E` | 24 | Provider 2, same format |
| `$A6` | 24 | Provider 3, same format |
| `$BE` | 2 | Checksum: 16-bit sum of `$00`–`$BD`, high byte first |
| `$C0` | 64 | Not used by known software |

- A telephone number has one digit per nibble, high nibble first: 0–9, `$A` is `#`, `$B` is `*`, `$F`
  ends the number.
- The setup program writes `#9677` for blue and yellow adapters and `0077487751` for the others, and
  fills only provider 1.
- Software that finds a wrong `MA` or a wrong checksum refuses to connect. **The adapter does not
  check or repair the content**: the console computes the checksum.
- The content of a new adapter is not known
  ([U-3787](../../unknowns/U-3787-gb-mobile-adapter-factory-memory.md)).

### 9. Differences between the sources

| Topic | \[1\] | \[2\] | Contract |
|---|---|---|---|
| Magic | `$99 $66` in the format table, `$96 $66` in the flow table | `$99 $66`, also in \[3\] | `$99 $66`. The other is a misprint |
| Command before `$10` | No answer | The code means to ignore it, but a later step overrides that and the command is answered | \[1\] (U-3781) |
| Length high byte not 0 | Packet discarded | Same: the check is overridden, and the low byte is used as the length | \[1\]: return to the search after the header (U-3781) |
| First byte after sleep | Garbage | `$D2` | `$D2`; garbage is not modelled (U-3780) |
| Data of the `$1A` reply | Offset | Offset and number of bytes written | \[1\] (U-3784) |
| Data of the `$9F` reply | none | Connection number | \[1\] (U-3784) |
| `$22` when not logged in | Error 0; error 1 when not in a call | Error 1 for both | \[1\] (U-3784) |
| `$16` that cannot disconnect | Error 0 | Never fails; a comment says 2 | Cannot occur offline (U-3784) |
| `$14` with no call | Fails at once | Fails after 1 s | \[1\] (U-3788) |
| Call type 16 on blue | Accepted | Error 2 | \[1\] (U-3783) |
| `$10` with other data | Error 2 | Red accepts more than 8 bytes that begin with `NINTENDO` and echoes 8. All accept a second, 32-byte phrase | Error 2 except the red case. The phrase is not needed: \[1\] documents only `NINTENDO`, and \[3\] sends only that (`ma_bios.c` 201–208) |
| `$17` without a phone | `$FF` | Never returned | \[1\] |
| `$25`, `$26` | Described | Not implemented | \[1\] |
| `$3F` | Test state | Error 1 | \[1\] (U-3785) |
| Attempts after a transport error | 4 | The console decides. \[3\]: 1 s pause after `$F0` or `$F1`, a few attempts | Not the adapter's behaviour |

## 10. Attachment in TopEmu

State on `main` at `26162cf19`.

- **Console side**: `crates/top-gb/src/serial.rs`. `incoming_line` gives the level that the next shift
  samples. No change is needed there: the console is the master, so `clock_external_bit` is not used.
- **Reservation**: `crates/top-core/src/gb/pair.rs` names this device as a future extension in its header.
  `SerialTopology` in `crates/top-gb/src/link.rs` has no value for it.
- **Model**: the printer of #818, `crates/top-gb/src/printer.rs`. It offers `reply()` for the next bit
  that the console samples, `shift()` for each clock edge, `advance()` and `deadline()` for its
  timers, and `valid()` for loaded state. The pair machine calls `advance()` and `reply()` in
  `step`, `shift()` in `deliver`, `deadline()` when it schedules, and `valid()` when it validates a cut.
  This device fits the same five operations.

The reply byte of the next transfer depends on the byte just completed, so it must be ready when that
byte ends. The clock edge reaches the device one tick later than the console, and the next bit comes at
least 32 ticks later. The printer already works with this margin.

### What the serial contract must change

1. **A topology value** for the adapter on one seat, with the next free number in the pair fingerprint.
   Existing numbers do not change.
2. **Savestate identity.** The pair snapshot is positional and always contains the printer. A second
   device in it changes the layout of every pair, so the pair chunk version and the file header must
   move, with a new row in the schema lock.
3. **One console is enough for this device, but a pair always runs two.** The printer accepts that cost.
   The architecture guardian should choose before cut 3: the pair (as the printer), the single machine,
   or a cable end of the bench ([ADR-0040](../../adr/0040-multi-machine-bench.md), rule C9). The
   device interface is the same for all three. If the single machine is chosen, the device state must
   be in the snapshot. The Barcode Boy is not, and must not be the model for that.
4. **Durable memory that belongs to an accessory.** The 256 bytes are not cartridge save RAM. They need
   their own save slot for each adapter, written only from confirmed frames.
5. **Two adapters at once** are needed for a call between two seats. One value that names a single seat
   cannot express that. This matters only for cut 6.

### Rules for the implementation

- All timers count emulated ticks. A reply never depends on host time.
- The offline backend is part of the machine state. The same input gives the same bytes.
- Anything from outside is a recorded event with its emulated time, and a replay feeds the record
  (ADR-0040, rule C9). Anything sent outside is a confirmed effect, as a printed page is. Run-ahead,
  rewind and replay never send twice.
- After loading a state, a real connection cannot continue. The device reports it as lost.

### Cuts

| # | Cut | Contents | Tests |
|---|---|---|---|
| 1 | Packet engine in `top-gb` | Search, header, checksum, both acknowledges, transport errors, resend, sleep timer, adapter type | Vectors of section 11, every packet cut at every bit |
| 2 | Session and offline backend | `$0F`–`$1A`, configuration memory, `$17`. Two fixed situations: no phone fitted, and phone fitted with no service (each dial fails with error 3) | Each command in each state; each error that offline use can reach |
| 3 | Attachment | Topology, snapshot, identity, reset. Needs decision 3 above | Split against unbroken runs; load in the middle of a byte; existing pairs give the same digests |
| 4 | Save slot and desktop | Memory saved per adapter, adapter colour, fitting it in the interface | Save and reload; no write from run-ahead |
| 5 | Scripted service, tests only | Call, login, DNS, TCP, UDP and remote close from a fixed table with fixed delays, inside the test code | Full session with synthetic data, `$9F`, third connection refused |
| 6 | Local call between two seats | Two adapters in one session, no network | Data in both directions; hang-up seen with `$17` |
| 7 | **Needs the owner.** Network backend | Recorded events, confirmed effects, host sockets | — |

Cuts 1 to 6 need no network. The Game Boy Advance can reuse cuts 1 and 2; the 32-bit mode would be a
separate cut there.

**Outside the scope of #842 until the owner decides:** any connection to a public server, a project
server (including reuse of the Mega Net service), a relay for calls between users, and any default
address in the product.

## 11. Test expectations

Written as console byte / adapter byte in the same transfer. Blue adapter, awake. The data is synthetic.

1. Begin session:
   `99/D2 66/D2 10/D2 00/D2 00/D2 08/D2`, the 8 data bytes with `D2`, `02/D2 77/D2 80/88 00/90`. Then
   `4B` until the reply `99 66 90 00 00 08`, the same 8 bytes, `02 F7`. Then `80/88 10/00`.
2. Status when idle: request `99 66 17 00 00 00 00 17`; reply `99 66 97 00 00 03 00 4D 00 00 E7`.
3. A second `$10`: reply `99 66 EE 00 00 02 10 01 01 01`.
4. Checksum one too high: the second acknowledge is `F1`, and no reply follows.
5. Command `$30`: the second acknowledge is `F0`, and no reply follows.
6. Command `$0F`: `80/88 00/8F`, and no reply follows.
7. Any byte except `4B` after the acknowledge: no reply. If it is `99`, the next packet is accepted.
8. `F1` as the console's acknowledge of a reply: the same reply comes again.
9. Write 3 bytes at `$10`, read them back, then read 2 bytes at `$FF`: the reply is
   `99 66 EE 00 00 02 19 02 01 0B`, and the memory does not change.
10. 3 s without a byte during a session: a new `$10` succeeds. One tick less: it fails with error 1.
11. No adapter: every byte is `FF`.
12. Save and load at every bit of vector 1, during the wait, and one tick before the sleep limit.

Vectors 1 to 6 and the reply of vector 9 were taken from a run of \[2\] in a small program that sends
its result in the next transfer. They are tagged `single-source`. Test code must not contain
material from \[2\], \[3\] or \[4\].

## Claims, citations and confidence

"Run" is the program described in section 11. Line numbers of \[1\] refer to the HTML file.

| # | Claim | Citation | Confidence |
|---|-------|----------|------------|
| 1 | Console is the master, adapter answers byte by byte | \[1\] 9317; \[3\] `ma_bios.c` 1683–1750 | `consensus` |
| 2 | Adapter types and device bytes | \[1\] 9194–9198, 9301–9311; \[3\] `libma.h` 43–46, `ma_var.h` 80–82 | `consensus`; colours and "never sold" from \[1\] |
| 3 | Fast internal clock; two writes to `SC` | \[1\] 9244; \[4\] notes, sections "Serial clock" and "SC_REG" | `single-source` |
| 4 | Byte spacing 0.2 ms, twice that for blue | \[3\] `ma_bios.c` 100, 121–133, 301–313 | `official (vendor source)` for the library, not a limit of the adapter |
| 5 | Garbage and wait after wake-up | \[1\] 9355; \[3\] `ma_bios.c` 656–690, 1683–1692 | Wake-up byte and wait `consensus`; garbage `single-source` |
| 6 | Sleep after 3 s | \[1\] 9355; \[2\] `mobile.c` 170–176, whose comment says it was verified on hardware | `single-source`; no measurement log is published |
| 7 | Idle bytes `$D2` and `$4B`; `$FF` with nothing fitted | \[1\] 9319–9330; \[2\] `mobile.h` 27; \[3\] `ma_bios.c` 23–24, 2226–2233 | `consensus` |
| 8 | Magic, header, checksum | \[1\] 9246–9295; \[2\] `mobile.c` 60–76; \[3\] `ma_bios.c` 1525–1545; run | `consensus` |
| 9 | Search for the magic | \[2\] `serial.c` 27–42 | `single-source` |
| 10 | Position of both acknowledges | \[1\] 9297; \[3\] `ma_bios.c` 2208–2226; \[2\] `mobile.h` 509–534; run | `consensus` |
| 11 | Transport errors | \[1\] 9299; \[2\] `serial.h` 37–47; \[3\] `ma_bios.c` 30–34 | Codes `consensus`; causes of `$F2` `single-source` |
| 12 | `$4B` starts the command; `$0F` has no reply | \[2\] `serial.c` 157–177; \[1\] 9360–9363; run | `single-source` |
| 13 | Reply acknowledge and resend | \[2\] `serial.c` 240–269; \[3\] `ma_bios.c` 2478–2513; \[4\] notes, "Response-ACK phase" | Resend after `$F1` `consensus`; the rest `single-source` |
| 14 | 32-bit mode | \[1\] 9421–9429; \[2\] `serial.c` 275–306; \[3\] `ma_bios.c` 1557–1599 | `consensus`; the 100 ms `single-source` |
| 15 | Status bytes | \[1\] 9411–9419; \[2\] `commands.c` 670–704; \[3\] `ma_bios.c` 1858–1905 | Byte 0 `consensus`; bytes 1 and 2 `single-source` |
| 16 | Configuration memory | \[1\] 9559–9586; \[3\] `ma_var.h` `EEPROM_*`, `ma_api.c` 836–862, `ma_sub.c` 397–440 | Fields used by \[3\], number format and checksum `consensus`; the rest `single-source` |
| 17 | Commands and their data, section 7 | \[1\] 9360–9491; \[2\] `commands.c`; \[3\] `ma_bios.c` 624–1495 | Numbers and request data `consensus` except `$0F` and `$3F`; reply data and limits `single-source` |
| 18 | Error codes | \[1\] 9493–9554; \[2\] `commands.c`, comment above each command | `single-source` |

## Open questions

- Wake-up, garbage, power and sleep → [U-3780](../../unknowns/U-3780-gb-mobile-adapter-wake.md)
- Commands without a session, long packets, wrong device byte →
  [U-3781](../../unknowns/U-3781-gb-mobile-adapter-malformed.md)
- Reply latency and smallest byte gap → [U-3782](../../unknowns/U-3782-gb-mobile-adapter-latency.md)
- Call type and status values → [U-3783](../../unknowns/U-3783-gb-mobile-adapter-status-values.md)
- Reply data and error codes → [U-3784](../../unknowns/U-3784-gb-mobile-adapter-replies.md)
- Test state → [U-3785](../../unknowns/U-3785-gb-mobile-adapter-test-mode.md)
- Bit level → [U-3786](../../unknowns/U-3786-gb-mobile-adapter-bit-level.md)
- Factory memory → [U-3787](../../unknowns/U-3787-gb-mobile-adapter-factory-memory.md)
- Call timing → [U-3788](../../unknowns/U-3788-gb-mobile-adapter-call-timing.md)

## References

\[1\] D. S. Baxter and contributors, [Dan Docs, "Mobile Adapter GB"](https://shonumi.github.io/dandocs.html#magb).
`ref: shonumi/shonumi.github.io@490595c3b8506d3f155aa6be9d7a5cd7d0fa9a5b:dandocs.html:9170-9591`.
The page places its content in the public domain.

\[2\] REON team, [libmobile](https://github.com/REONTeam/libmobile).
`ref: REONTeam/libmobile@0704f56902f23b7ebf05c82c222e0e145e3140b6`

\[3\] mid-kid, [libma](https://github.com/mid-kid/libma), a decompilation of the vendor's client library.
`ref: mid-kid/libma4f5360e1625e75660a7e166c1c01b8cc400c42c2@`

\[4\] zenaror, [MAGB-TestSuite](https://github.com/zenaror/MAGB-TestSuite).
`ref: zenaror/MAGB-TestSuite@8a32cf4cdcc2b57ac66060f26cd21f14b832810f:gbdk/docs/protocol-notes.md`
