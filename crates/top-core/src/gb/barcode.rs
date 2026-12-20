// SPDX-License-Identifier: MPL-2.0
//! Barcode Boy — Sofel scanner, Namcot release T4907892052024 (set 1).
//!
//! ## Used in
//!
//! The Japanese Barcode Boy mounts on the DMG-01 and uses its link port.
//! Battle Space and Monster Maker: Barcode Saga require it. Kattobi Road,
//! Family Jockey 2 and Famista 3 use it for optional content. The scanner
//! takes two AA batteries and has a power switch. A swipe triggers the scan
//! without a separate scan button. The supplied cable carries link pin 1.
//! Baxter reports a working connection via the MGB-004 adapter and a failed
//! connection via the MGB-010 universal cable. Model-wide electrical
//! compatibility remains open (single-source, \[1]\[2]\[6]).
//!
//! ## Overview
//!
//! The Game Boy provides the serial clock for discovery. The reader provides
//! it for card delivery. The handheld uses the normal serial shift register
//! and interrupt throughout. No card means no reader-generated edges. A
//! disconnected console-clocked transfer sees the link pull-up, normally
//! yielding `$FF`, while an externally armed transfer stays pending without
//! edges (hw-measured packet observations, \[1], and GB bus rules, \[3]\[8]).
//!
//! ## Register / port map
//!
//! ```text
//! CPU port  Access  Meaning
//! FF01 SB   R/W     Outgoing bit 7 first, incoming bits shift into bit 0
//! FF02 SC   R/W     Bit 7 arms transfer, bit 0 selects clock (1 local, 0 external)
//!                   Bit 1 selects local fast serial only in native CGB mode
//! FF0F IF   R/W     Serial completion requests bit 3 on the eighth shift
//! ```
//!
//! There are no additional addressable reader registers in the known
//! protocol. `$81` and `$80` are SC write values for the DMG phases below.
//! SC readback and mid-transfer SB accesses follow the console serial spec
//! (\[2]\[3]\[8]).
//!
//! ## Behaviour and quirks
//!
//! 1. **Discovery.** Each column below is one simultaneous exchange. Games
//!    examined by Baxter check the last two *reply* bytes. That observation
//!    leaves reader-side validation of the first two *request* bytes open.
//!    The monochrome console clocks nominally 8,192 bit/s (512 base
//!    T-cycles, or 2,048 GB ticks, per bit), with byte starts and gaps set by
//!    the guest. The usual eight-bit clock budget is about 0.977 ms per
//!    byte. Use the existing divider phase and SC handling for the actual
//!    edges (hw-measured reply, \[1]\[2], and GB timing, \[3]\[8]\[10]).
//!
//!    ```text
//!    Transfer              1   2   3   4
//!    Console clocks out   10  07  10  07
//!    Reader returns       FF  FF  10  07
//!    ```
//!
//!    For the initial compatibility profile, accept any outgoing value
//!    in positions 1 and 2, then require `$10` and `$07` in positions 3 and
//!    4 respectively. Present each reply MSB first, with the reply selected
//!    by the current position before that byte shifts. If position 3 or 4
//!    fails validation, return to position 1 once that exchange completes.
//!    GBE+ substitutes `$00` at completion for the failing exchange. Its
//!    substitution is a byte-level shortcut. The reply on those malformed
//!    exchanges is provisional here (single-source GBE+ and inferred
//!    bit-level adaptation, \[4]\[8], U-2019).
//!
//! 2. **Ready, send, then rediscover.** After discovery, additional
//!    console-clocked polling reads `$FF`. A successful swipe during this
//!    phase starts one reader-clocked send. The guest arms external mode
//!    and rearms it for each byte. The reader ignores guest data during the
//!    send in the compatibility profile. The second ETX ends the send and
//!    enters post-send idle. In that state, a console-clocked `$10` or
//!    `$07` counts as exchange 1 of a new discovery. Every other
//!    console-clocked byte receives `$FF` and leaves the reader idle.
//!    Power-on discovery starts at position 1 and accepts any first byte
//!    (single-source, \[2]\[4]).
//!
//! 3. **Record framing.** The payload is the original thirteen ASCII digits
//!    in scan order, including leading zeroes and the final digit. Put one
//!    copy in each STX/ETX frame, with no length byte, separate checksum or
//!    terminator. The two frames total 30 serial bytes. These are decoded
//!    EAN/JAN-13 digits. JAN prefixes are examples of card data, and the
//!    reader has been reported with other prefixes as well (hw-measured
//!    framing, \[1]\[2]).
//!
//!    ```text
//!    Byte offset (decimal)   0   1..13  14  15  16..28  29
//!    Reader byte(s)         02   digits  03  02  digits  03
//!    ```
//!
//!    The GS1 check digit makes the weighted sum a multiple of ten. Starting
//!    just to its left and moving leftward, use weights 3, 1, 3, 1, and so
//!    on. This describes the printed EAN/JAN number. Host UI may validate
//!    it. The recorded decoded-digit event preserves all 13 supplied ASCII
//!    digits verbatim, allowing deterministic negative fixtures, since the
//!    reader's rejection behaviour is unresolved. Reject non-digits and
//!    lengths other than 13 at event admission. Support for EAN/JAN-8, UPC
//!    and their on-wire representation is unconfirmed. Keep an unset or
//!    missed swipe silent. Reported scanning errors and an occasional
//!    `$90 $07` discovery tail supply no basis for a synthetic error packet
//!    (official GS1, \[5], single-source device observations, \[2]\[4]\[7],
//!    U-2019 and U-2020).
//!
//! 4. **Reader clock fallback.** The published capture identifies clock
//!    ownership but gives no waveform or spacing. GBE+ uses the normal
//!    DMG serial period and waits for SC.7 between bytes, then fills SB at
//!    completion. For the bit-level compatibility profile, start a byte
//!    when both a send is pending and external SC is armed. Schedule the
//!    first bit one period later and deliver eight edges 2,048 GB ticks
//!    apart, independent of DIV and CGB CPU speed. After the eighth edge,
//!    start the next byte once external SC is armed again. This gives
//!    16,384 GB ticks from byte launch to its last bit, plus any rearm
//!    delay before the next launch. If the guest disarms or selects internal
//!    clock mid-byte, the reader still advances its eight scheduled edges.
//!    The existing console serial logic decides which edges it accepts.
//!    Preserve ordinary SC/IF behaviour, including partial SB reads, by
//!    delivering the data and edge through the serial boundary
//!    (single-source GBE+ cadence and inferred spacing policy,
//!    \[1]\[4]\[8]\[10], U-2018).
//!
//! 5. **Recorded host input.** One future swipe event carries a target
//!    endpoint and exactly 13 ASCII digits. The session resolves its GB
//!    timestamp once, using the current cut when the host omits it, and
//!    records the resolved timestamp, payload and order in the movie. Use
//!    timestamp order, then acceptance order for ties. Reject wrong domain,
//!    topology, past time, invalid payload or capacity exhaustion atomically.
//!    Consume a valid event when due. It starts a send only if the reader
//!    is ready at that tick, otherwise it has no wire effect. A second
//!    swipe during a send leaves the active digits untouched. Camera
//!    decoding, keyboard mapping and file I/O belong to the host. Replay
//!    supplies the owned bytes and never revisits the live source. Use a
//!    stable movie tag and payload storage whose lifetime includes rewind
//!    and restore. The existing `GbHostEvent.value` is one byte
//!    (TopEmu contract, inferred from \[4]\[9]\[10]).
//!
//! 6. **Endpoint and scheduler.** Attach the reader as an explicit serial
//!    endpoint, including a standalone seat and a selected seat if exposed
//!    in `GbPair`. The chosen port has one wired endpoint. Model discovery
//!    as a bit responder to the console's existing internal shifts. For
//!    scans, add the reader's next edge to the exclusive-cut scheduler,
//!    after due host input and at the wire-delivery phase before the CPU
//!    strobe. Use the same external bit seam used by pair link and raise
//!    IF.3 on its reported completion. Preserve the existing peer, printer,
//!    unplugged and IR routes, including their delivery ordering. A reader
//!    deadline must run even when the CPU has no instruction due at that
//!    tick. A cutoff at the deadline leaves the edge pending
//!    (TopEmu contract, inferred, \[8]\[10]).
//!
//! 7. **Reset and future state.** A powered attachment begins at discovery
//!    position 1, with idle high input, no swipe and no deadline. For
//!    compatibility, a console reset also aborts the active send and clears
//!    protocol progress while preserving future accepted events in their
//!    original order. Unplugging or explicitly powering off, if exposed,
//!    cancels the send and releases the wires. Physical reset interactions
//!    of the independently powered reader need a capture. Future append-only
//!    state (`GBBC` or an equivalent versioned chunk) must retain the
//!    attached seat/power identity, phase, discovery byte and bit position,
//!    partial request/reply, active digits, frame and bit positions, driven
//!    level, next deadline or wait-for-rearm state, and pending event
//!    payloads and order. The existing serial chunk owns guest SB, SC and
//!    partial shifts. Restore both together so resuming at any bit or byte
//!    boundary gives the same suffix and interrupt ticks. States for
//!    topologies without this device retain their existing layouts and
//!    serial behaviour (TopEmu contract, inferred from \[4]\[8]\[9]\[10]).
//!
//! ### Reference differences
//!
//! ```text
//! Source            Discovery / frame              Timing or missing coverage
//! Baxter [1,2]      DMG capture; 4 replies,        Ownership changes after
//!                  2 framed 13-digit copies       discovery; no measured spacing
//! GBE+ [4]          Same author; accepts any      DMG serial cadence; waits for
//!                  first 2 requests; bad         rearm; whole-byte SB delivery
//!                  last request yields 00        and raw 13-byte file input
//! SameBoy [11]      Generic serial callbacks      No Barcode Boy protocol in
//!                                                  the inspected serial path
//! Pan Docs [3]      Generic SB/SC protocol        Console divider and timeout
//!                                                  semantics; no reader clock rate
//! ```
//!
//! ## Known unknowns
//!
//! - U-2018 — Reader bit rate, byte gaps, clock contention and rearm timing.
//! - U-2019 — Malformed discovery, error/idle bytes, power and cable behaviour.
//! - U-2020 — Short symbologies, failed decodes and check-digit enforcement.
//!
//! ## References
//!
//! 1. D. S. Baxter, [Edge of Emulation: Barcode Boy](https://shonumi.github.io/articles/art7.html),
//!    `shonumi.github.io@490595c3b8506d3f155aa6be9d7a5cd7d0fa9a5b:articles/art7.html:64–95`.
//! 2. D. S. Baxter, [Barcode Boy Technical Documentation 0.5](https://github.com/shonumi/gbe-plus/blob/4db249feade51e827d9690b28106b1273f2feebe/src/docs/technical/Barcode_Boy.txt#L12-L116),
//!    `src/docs/technical/Barcode_Boy.txt:12–116,123–234`.
//! 3. gbdev contributors, [Pan Docs: Serial Data Transfer](https://github.com/gbdev/pandocs/blob/728441ad545534989550d3f6c39782af43800b3b/src/Serial_Data_Transfer_%28Link_Cable%29.md),
//!    `src/Serial_Data_Transfer_(Link_Cable).md:12–111`.
//! 4. D. S. Baxter and contributors, [GBE+](https://github.com/shonumi/gbe-plus/tree/4db249feade51e827d9690b28106b1273f2feebe),
//!    `src/dmg/sio.cpp:241–245,407–412,1717–1866`,
//!    `src/dmg/core.cpp:483–554,1199–1208`, `src/dmg/mmu.cpp:1358–1378`.
//! 5. GS1 Romania, [GTIN check digit calculation](https://gs1.ro/en/check-digit-calculator).
//! 6. Game Boy Museum, [Namcot Barcode Boy 1](https://www.gameboymuseum.com/game-boy-hardware-guide/accessories/t4907892052024/namcot-barcode-boy-1).
//! 7. Pocket Gamer GB, [Battle Space](https://gb.pocketgamer.info/gameguide/battle_space/),
//!    and loociano, [Battle Space reading-error report](https://www.reddit.com/r/Gameboy/comments/nkzgcp/does_anyone_have_a_barcode_boy_im_attempting_to/).
//! 8. TopEmu at `160d404e`, `crates/top-core/src/gb/serial.rs:12–74,156–257`.
//! 9. TopEmu at `160d404e`, `crates/top-host-api/src/lib.rs:222–227,306–311`,
//!    `crates/top-core/src/gb/board.rs:1910–1937` and
//!    `crates/top-core/src/gb/mod.rs:704–732,1853–1906`.
//! 10. TopEmu at `160d404e`, `crates/top-core/src/gb/pair.rs:821–840,1653–1687,1699–1828,1989–2023`
//!     and `crates/top-time/src/lib.rs:829–853`.
//! 11. Lior Halphon and contributors, [SameBoy](https://github.com/LIJI32/SameBoy/blob/ea667ad79aa28409f034b1fd6da7304e1844750d/Core/timing.c#L238-L280),
//!     `Core/timing.c:238–280`.
