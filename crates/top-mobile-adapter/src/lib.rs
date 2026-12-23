// SPDX-License-Identifier: MPL-2.0
//! Mobile Adapter GB (`CGB-005`), a link port accessory.
//!
//! # Used in
//!
//! Game Boy Color, and Game Boy Advance in its 8-bit and 32-bit serial modes.
//! The adapter exists in one version for each Japanese phone system of its
//! time (see the device byte table).
//!
//! # Overview
//!
//! The adapter connects a mobile phone to the link port. The console is
//! always the clock master. The adapter answers with one byte for each byte
//! it receives, and never starts a transfer. Commands and replies are packets
//! in one format (consensus \[1]\[3]).
//!
//! This crate holds the packet engine ([`Packets`]). The commands behind the
//! packets follow in the next cut of #842. Until then their specification is
//! `docs/specs/gb/mobile-adapter.md`.
//!
//! All times are ticks of 2^24 Hz, the clock that both console families use.
//! The interface has no type of either family.
//!
//! # Register / port map
//!
//! ```text
//! Device byte  On the wire  Device
//! $00          $80          Game Boy Color
//! $01          $81          Game Boy Advance
//! $08          $88          Blue adapter, PDC phones
//! $09          $89          Yellow adapter, cdmaOne phones
//! $0A          $8A          Green adapter, PHS phones, never sold
//! $0B          $8B          Red adapter, DDI Pocket phones
//!
//! Packet field  Bytes  Content
//! Magic         2      $99 $66
//! Command       1      A reply has bit 7 set
//! Unused        1      $00
//! Length        2      Length of the data, high byte first. High byte is 0
//! Data          0-255  Command data
//! Checksum      2      High byte first
//! Acknowledge   2      See note 3
//! ```
//!
//! The device bytes are consensus \[1]\[3]. Colours and "never sold" come
//! from \[1] alone.
//!
//! # Behaviour and quirks
//!
//! 1. **Serial timing.** A Game Boy Color uses its internal clock at the fast
//!    rate: 64 ticks for each bit at normal CPU speed and 32 at double speed
//!    (single-source \[1]\[4]). Bits go most significant first. The protocol
//!    states no gap between bytes. The vendor library leaves 0.2 ms, and
//!    0.4 ms for the blue adapter \[3]. The engine counts clock edges, so it
//!    accepts any rate and any gap (U-3782, U-3786).
//!
//! 2. **Sleep and idle.** After power-on, and after 3 s without a byte, the
//!    adapter sleeps. Going to sleep cancels everything in progress
//!    (single-source \[1]\[2]). The first byte from the console wakes it. The
//!    bytes returned in the next 100 ms can be garbage on hardware. The engine
//!    returns `$D2` at once (U-3780). An awake adapter with nothing to say
//!    returns `$D2`, and a console with nothing to say sends `$4B`
//!    (consensus \[1]\[2]\[3]). The engine restarts the 3 s at each clock edge,
//!    so a byte that begins just before the limit is not cut (U-3786).
//!
//! 3. **One exchange.** Both columns are the same transfer. The order of the
//!    acknowledges is consensus \[1]\[2]\[3].
//!
//!    ```text
//!    Step                 Console sends                  Adapter returns
//!    Request              Magic to checksum              $D2 for every byte
//!    Request acknowledge  Its device byte, $80           Its device byte, e.g. $88
//!                         $00                            Command with bit 7 inverted,
//!                                                        or a transport error
//!    Start                $4B                            $D2
//!    Wait                 $4B, repeated                  $D2 until the reply is ready
//!    Reply                $4B for every byte             Magic to checksum
//!    Reply acknowledge    Its device byte, $80           Its device byte
//!                         Acknowledge or error           $00
//!    Idle                 $4B, or a new packet           $D2
//!    ```
//!
//! 4. **Checksum.** 16-bit sum of the four header bytes and all data bytes,
//!    without the magic (consensus \[1]\[2]\[3]).
//!
//! 5. **Search.** The receiver looks for `$99` followed by `$66` and ignores
//!    other bytes. `$99 $99 $66` also starts a packet (single-source \[2]).
//!
//! 6. **Headers that are dropped.** After a header with a length above 255, or
//!    with a command that the current state does not listen to, the engine goes
//!    back to the search. A length of exactly 255 is accepted (single-source
//!    \[1], U-3781).
//!
//! 7. **Transport errors.** `$F0` unknown command, `$F1` wrong checksum, `$F2`
//!    internal error (codes are consensus \[1]\[2]\[3]). With both faults the
//!    answer is `$F1`. After an error there is no reply. The engine never
//!    reports `$F2`, because its causes are not certain (U-3782).
//!
//! 8. **Start byte.** If the byte after the second acknowledge is not `$4B`,
//!    the command is dropped. That byte can already be the `$99` of a new
//!    packet (single-source \[2]).
//!
//! 9. **`$0F`.** Acknowledged with `$8F`, never answered (single-source
//!    \[1]\[2]).
//!
//! 10. **Reply acknowledge.** Any second byte except `$F0`, `$F1` and `$F2`
//!     ends the exchange. After one of those three the adapter returns one
//!     `$D2` and sends the same reply again. The repeat after `$F1` is
//!     consensus, the rest single-source \[2]\[3].
//!
//! 11. **Device byte of the console.** Adapters other than the blue one return
//!     to the search if the first acknowledge of a request is not `$80` or
//!     `$81` (single-source \[2]). The engine then returns `$D2` (U-3781).
//!
//! # Known unknowns
//!
//! - U-3780: Bytes returned while the adapter wakes up, the exact sleep limit
//!   and the power supply.
//! - U-3781: Commands without a session, long packets, wrong device byte.
//! - U-3782: Time to prepare a reply, smallest byte gap, causes of `$F2`.
//! - U-3786: Incomplete bytes, the slow clock and exact clock edges.
//!
//! # References
//!
//! The specification was written from these sources by another author. The
//! code here was written from that specification only.
//!
//! 1. D. S. Baxter and contributors, [Dan Docs, "Mobile Adapter GB"](https://shonumi.github.io/dandocs.html#magb),
//!    `shonumi/shonumi.github.io@490595c3b8506d3f155aa6be9d7a5cd7d0fa9a5b:dandocs.html:9170-9591`.
//! 2. REON team, [libmobile](https://github.com/REONTeam/libmobile) at
//!    `0704f56902f23b7ebf05c82c222e0e145e3140b6`, `mobile.c`, `mobile.h`,
//!    `serial.c`, `serial.h`, `commands.c`. Contributors of \[2] and \[3] also
//!    wrote parts of \[1], so agreement of \[1] and \[2] is one voice.
//! 3. mid-kid, [libma](https://github.com/mid-kid/libma), a decompilation of
//!    the vendor's client library, at `4f5360e1625e75660a7e166c1c01b8cc400c42c2`,
//!    `ma_bios.c`. It proves what a console sends and accepts.
//! 4. zenaror, [MAGB-TestSuite](https://github.com/zenaror/MAGB-TestSuite) at
//!    `8a32cf4cdcc2b57ac66060f26cd21f14b832810f`, `gbdk/docs/protocol-notes.md`.

#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

mod packet;

pub use packet::{MAX_DATA, Packets, SLEEP_TICKS};

/// Clock of every time in this crate.
pub const TICKS_PER_SECOND: u64 = 1 << 24;

/// The four versions of the adapter. The value is the device byte.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[repr(u8)]
pub enum Adapter {
    #[default]
    Blue = 0x08,
    Yellow = 0x09,
    Green = 0x0a,
    Red = 0x0b,
}

impl Adapter {
    pub const ALL: [Self; 4] = [Self::Blue, Self::Yellow, Self::Green, Self::Red];

    /// The device byte as an acknowledge carries it.
    #[must_use]
    pub const fn wire_byte(self) -> u8 {
        self as u8 | 0x80
    }
}
