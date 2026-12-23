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
//! The adapter opens calls, logs in to an internet provider, and carries TCP
//! and UDP data. Mail and web protocols are the game's work (consensus
//! \[1]\[3]).
//!
//! [`Packets`] is the serial side. [`MobileAdapter`] adds the session, the
//! telephone, the internet commands and the configuration memory. What is
//! beyond the phone connector is a [`Phone`]. Two of its values need nothing
//! from outside. With [`Phone::Service`] the owner reads requests from the
//! state and delivers the answers as timed events.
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
//!
//! Command  Name                Data from the console            Data in the reply
//! $0F      Empty               none                             no reply
//! $10      Begin session       NINTENDO in ASCII                the same 8 bytes
//! $11      End session         none                             none
//! $12      Dial                call type, number in ASCII       none
//! $13      Hang up             none                             none
//! $14      Wait for a call     none                             none
//! $15      Transfer data       connection, 0-254 bytes          connection, bytes received
//! $16      Reset               none                             none
//! $17      Telephone status    none                             state, adapter value, extra value
//! $18      32-bit mode         1 on, 0 off                      none
//! $19      Read memory         offset, length                   offset, data
//! $1A      Write memory        offset, data                     offset
//! $21      Log in              length and name, length and      own IP address, two DNS
//!                              password, two DNS addresses      addresses
//! $22      Log out             none                             none
//! $23/$25  Open TCP / UDP      IP address, port high byte first connection
//! $24/$26  Close TCP / UDP     connection                       connection
//! $28      DNS query           host name in ASCII               IP address
//! $3F      Firmware version    none                             no reply (note 17)
//!
//! A successful reply has the command with bit 7 set. A failure is $EE with
//! two bytes: the command without bit 7, and an error code.
//!
//! Command   Error codes that this implementation returns
//! $10       1 session already open, 2 wrong data
//! $12       0 number busy, 1 already in a call, 2 wrong call type,
//!           3 no phone, or the call failed
//! $13       1 no call
//! $14       0 no incoming call or no phone, 1 already in a call,
//!           3 the answer failed
//! $15       0 bad connection, or it failed, 1 no call
//! $18       2 value not 0 or 1
//! $19 $1A   2 outside the memory, or more than 128 bytes
//! $21       1 not in a call, 2 login refused or malformed (U-3784)
//! $22       0 not logged in, 1 no call
//! $23 $25   0 no free connection, 1 not logged in, 3 connection failed
//! $24 $26   0 connection not open, 1 not logged in
//! $28       1 not logged in, 2 bad name, or not found
//! $3F       1 in a call
//!
//! Offset  Size  Content of the configuration memory (note 14)
//! $00     2     MA in ASCII
//! $02     1     $01 while the setup program registers, $81 when done
//! $03     1     Not documented
//! $04     4+4   Two DNS addresses
//! $0C     32    Login name
//! $2C     30    Mail address
//! $4A     44    SMTP server name (20 bytes), then POP server name
//! $76     24x3  Providers: 8 bytes of telephone number, 16 bytes of name
//! $BE     2     16-bit sum of $00-$BD, high byte first
//! $C0     64    Not used by known software
//! ```
//!
//! Command numbers and request data are consensus \[1]\[3], except `$0F` and
//! `$3F`. Reply data, limits and error codes are single-source \[1]\[2]. The
//! memory fields that \[3] uses are consensus. The table names only the codes
//! that this crate returns. \[1] marks others as doubtful (U-3784).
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
//! 12. **Session.** Before `$10` the adapter listens to no other command, and
//!     drops their headers (single-source \[1], U-3781). `$11` and sleep close
//!     the connections, hang up and end the session. `$16` does the same and
//!     then opens a session again. `$13` closes the connections and hangs up.
//!     `$22` closes the connections and keeps the call. The red adapter also
//!     accepts a `$10` with more data after the 8 bytes, and echoes only
//!     those 8 (single-source \[2]).
//!
//! 13. **Telephone.** Byte 0 of `$17` is `$FF` with no phone, 0 idle, 1 while
//!     a call rings, 4 in a call that this side dialled and 5 in one that it
//!     answered (consensus \[1]\[3]). Bit 2 means that the line is in use, and
//!     bit 0 that the call is an incoming one. Byte 1 is `$4D` for blue and `$48` for the
//!     others, byte 2 is 0 (single-source, U-3783). The call type of `$12` is
//!     0 or 16 for blue, 1 for green, 1 or 9 for red, and anything for yellow
//!     (U-3783). With no incoming call `$14` fails at once (U-3788). A dial
//!     while a call rings fails with error 1 (U-3788). A telephone number has
//!     at most 32 characters. Only `0`-`9`, `#` and `*` count (single-source).
//!     The engine gives the service the bytes as the console sent them.
//!
//! 14. **Configuration memory.** One command reads or writes at most 128
//!     bytes. An access that crosses the end has no partial effect. The
//!     adapter never checks or repairs the content (single-source \[1]\[2]). A
//!     new adapter has 256 zero bytes here (U-3787). An access of 0 bytes
//!     succeeds. A stored telephone number has one digit in each nibble, high
//!     nibble first: 0-9, `$A` is `#`, `$B` is `*`, `$F` ends it.
//!     The vendor's setup program fills only provider 1, with `#9677` for blue
//!     and yellow and `0077487751` for the others. Software that finds a wrong
//!     `MA` or a wrong checksum does not connect.
//!
//! 15. **Transfers.** After a login byte 0 of `$15` selects the connection. In
//!     a call between phones it is ignored and returned. A TCP transfer with
//!     no data to send waits up to 1 s for data. If the server closed the
//!     connection and all data was read, the reply is `$9F` with no data, and
//!     the number is free again (single-source \[1]\[2], U-3784).
//!
//! 16. **Internet.** Name and password have at most 32 bytes each. The login
//!     reply gives a DNS address only where the console sent `0.0.0.0`. Two
//!     connections, 0 and 1, serve TCP and UDP. `$28` converts a dotted IPv4
//!     address without a query, and a zero byte ends the name (single-source
//!     \[1]\[2]).
//!
//! 17. **`$3F`.** The adapter sends its version on the phone side only. Then it
//!     listens to nothing except `$16`, and for the blue adapter `$11`
//!     (single-source \[1], U-3785). It fails with error 1 while the phone
//!     rings or is in a call.
//!
//! 18. **32-bit mode.** `$18` is accepted and answered. The transfers of 32
//!     bits that follow it on a Game Boy Advance are not implemented. A Game
//!     Boy Color cannot make them. The width changes after the reply to
//!     `$18` ends, which can take 100 ms (single-source). Each transfer then
//!     has 4 bytes, the first in the highest bits. Zeros fill the data to a
//!     multiple of 4, and neither the length nor the checksum counts them.
//!     Each acknowledge has two more zero bytes.
//!
//! 19. **Reply time.** Every command that the adapter answers by itself takes
//!     [`LOCAL_REPLY_TICKS`]. No measurement exists (U-3782).
//!
//! 20. **Two adapters.** [`Exchange`] joins two phones without a service. Its
//!     rules are in the header of `call.rs` (U-3870).
//!
//! # Known unknowns
//!
//! - U-3780: Bytes returned while the adapter wakes up, the exact sleep limit
//!   and the power supply.
//! - U-3781: Commands without a session, long packets, wrong device byte.
//! - U-3782: Time to prepare a reply, smallest byte gap, causes of `$F2`.
//! - U-3783: Meaning of the call type and of the last two status bytes.
//! - U-3784: Length of some replies, and several error codes.
//! - U-3785: What `$3F` does on the serial side.
//! - U-3787: Content of a new adapter's memory.
//! - U-3788: Time limits of calls and connections.
//! - U-3786: Incomplete bytes, the slow clock and exact clock edges.
//! - U-3870: Delay and set-up of a call between two phones.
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

extern crate alloc;

mod call;
mod packet;
mod session;

pub use call::{Exchange, Handset, LINE_LATENCY_TICKS, RING_TICKS};
pub use packet::{MAX_DATA, Packets, SLEEP_TICKS};
pub use session::{
    Connection, EMPTY_TRANSFER_TICKS, Fitting, LOCAL_REPLY_TICKS, Line, MEMORY_BYTES, Mark,
    MobileAdapter, Phone, Refused, ServiceAnswer, ServiceEvent, ServiceRequest, Signal,
};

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
