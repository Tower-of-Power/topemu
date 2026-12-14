// SPDX-License-Identifier: MPL-2.0
//! Genesis XBAND keyboard — Catapult controller-port-2 keyboard protocol.
//!
//! # Used in
//!
//! Mega Drive / Genesis controller port 2, with Catapult's Genesis
//! client. The Dih Shin and `QTronix` Genesis firmware revisions in the
//! archive for this protocol; no reviewed build was identified as a
//! Brazilian Mega Net 2 keyboard or client (see the XBAND cartridge in
//! `crates/top-cart/src/xband.rs`).
//!
//! # Overview
//!
//! The client uses controller port 2. The console drives TH (D6, select)
//! and TR (D5, request), and the keyboard drives TL (D4, acknowledge).
//! D0–D3 carry four bits at a time and change direction during a command
//! write. Sega's port-2 data and direction bytes are at `$A10005` and
//! `$A1000B`. The client clears the port-2 serial control byte at
//! `$A10019` before transacting (`official (vendor source)` \[1]\[2]).
//! After the initial TH edge, the console advances each nibble by toggling
//! TR. The peripheral changes TL to match TR when the data is ready.
//! Raising TH ends the exchange and the keyboard returns to its idle
//! signature.
//!
//! # Register / port map
//!
//! ```text
//! Step  Console drives             Keyboard drives
//! 1     TH high, TR high           C on D0-D3, TL high
//! 2     TH low, TR high (poll)     3 on D0-D3, TL unchanged (no TL edge)
//! 3     TR low                     6 on D0-D3, TL low
//! 4     TR high                    9 on D0-D3, TL high; a discovery-only
//!                                  transaction raises TH after this nibble
//! ```
//!
//! The canonical raw nibble sequence is **C, 3, 6, 9** for the Dih Shin
//! and `QTronix` Genesis firmware revisions. See behaviour note 1.
//!
//! # Behaviour and quirks
//!
//! 1. **Identification and polling.** While TH and TR are high, the
//!    keyboard drives `C` and TL high; the console lowers TH, keeps TR
//!    high and polls for `3` (no TL edge); lowers TR, and the keyboard
//!    presents `6` and lowers TL; raises TR, and for a read the keyboard
//!    presents `9` and raises TL. A discovery-only transaction raises TH
//!    after this nibble. The vendor protocol description and both archived
//!    Genesis keyboard firmwares agree on that sequence, and earlier Dih
//!    Shin and Samsung development sources use the same ordering
//!    (`official (vendor source)` for firmware behavior \[1]\[3]\[4]\[5]).
//!    This agrees with the project's single-source `BlastEm` baseline \[6].
//!    The host compares the four samples against an ID taken from its
//!    loaded keymap, one nibble per byte. The archived OS also defines a
//!    value of `$030C0609`, consistent with the older `SpritesMind`
//!    observation \[7]; that value does not establish which keymap a
//!    specific retail ROM loads. Actual retail client compatibility
//!    remains U-0594. The vendor protocol describes settling on the order
//!    of a few microseconds; this model allows about 2 µs per TR
//!    acknowledgment (`ACK_TICKS`, pending measurements of production
//!    units, U-0594). The client inserts short instruction delays and
//!    bounds its waits with 100 poll iterations. The archived client
//!    schedules reads every four video fields and periodically redetects
//!    the keyboard, about every two seconds at 60 fields per second.
//!    Those figures describe the software. Minimum pulse widths,
//!    production-device acknowledgment delays and the effects of polling
//!    with other controllers remain hardware questions (`official (vendor
//!    source)` \[1]\[2]).
//! 2. **Reads.** After the four-nibble ID, the next TR falling edge
//!    requests a count nibble from 0 to 15. Zero means no bytes and
//!    therefore no type byte. For nonzero lengths, the count includes a
//!    type byte. Each byte travels high nibble first, with TR high for the
//!    high nibble and low for the low nibble. The client queues type `00`
//!    bytes as key codes and other types as status. The reviewed firmware
//!    builds emit type `00`. They preserve staged key data for
//!    discovery-only reads and clear the staged packet after transferring
//!    it or aborting during the byte-transfer loop. The data-phase
//!    behavior does not establish the response of unexamined retail
//!    revisions or host queue overflow (`official (vendor source)`
//!    \[3]\[4]\[2]). This model buffers 16 complete Set 2 transitions
//!    (`KEY_SLOTS`), preserving transition boundaries when forming read
//!    packets; discovery and count-only reads retain staged data, and
//!    raising TH once the guest requests the first payload nibble drops
//!    the staged packet and preserves later events (U-0594). See
//!    `stage_read` and `consume_staged`.
//! 3. **Payload encoding.** The payload carries PC/AT Set 2-style make and
//!    break codes. A press of A produces `1C`. Release adds the `F0`
//!    prefix. Extended events may use `E0`, including `E0 F0` for an
//!    extended release. The OS uses a keymap to turn codes into text and
//!    updates modifiers from the scan stream. The firmware also has repeat
//!    and matrix-specific behavior. These findings describe the wire
//!    encoding (`official (vendor source)` \[3]\[4]\[2]); the individual
//!    key mappings and regional variants need separate verification.
//! 4. **Writes and lock LED.** After receiving the third ID nibble the
//!    console takes over D0–D3 and presents zero for the next TR rising
//!    edge. The keyboard samples the bus as input and uses the zero to
//!    select write mode, acknowledging that slot with TL high. The console
//!    puts the byte-count nibble on the following falling edge. The
//!    Genesis client sends count `2`, type `00` and one command byte per
//!    transaction, high nibble first. The reviewed firmware consumes the
//!    type field and queues the command bytes. On completion the console
//!    releases D0–D3 and restores TH/TR high (`official (vendor source)`
//!    \[1]\[3]\[2]). See `command`.
//! 5. **Command bytes.** The client queues `FF` as a reset command. In the
//!    reviewed firmware it is consumed without a reset action or an
//!    AT-style acknowledgment byte. The client sends `ED` followed by a
//!    separate argument transaction; the firmware waits for the argument
//!    and uses D2 to control the Caps Lock LED. The client supplies three
//!    lock bits, but these firmware builds only apply the Caps Lock bit.
//!    The Dih Shin build also handles `E1` with an argument for break-code
//!    reporting, `E5` for repeat delay and `EA` for repeat interval; the
//!    Genesis client path reviewed here sends reset and LED commands.
//!    These command effects have confidence `official (vendor source)`
//!    \[3]\[4]\[2]. This model decodes each following byte as a new
//!    command, so an `ED` argument following one of those unsupported
//!    commands would arm the LED write (U-0594).
//!
//! # Known unknowns
//!
//! - [U-0594] — Which devices and client revisions use each discovery ID
//!   order (`C,3,6,9` vs `$030C0609`); retail acknowledgment timing, queue
//!   limits and partial-transfer behaviour; unsupported command arguments.
//!
//! # References
//!
//! 1. Catapult, *Genesis Keyboard Protocol* and client, in
//!    `MiscCatapult.zip` (`official (vendor source)`).
//! 2. Catapult Genesis client `controls.c`, in `catapult.tar.gz`
//!    (`Catapult/Box-16bit-Feb96/Box/Genesis/Hardware/controls.c`), and
//!    `DBConstants.h` (`official (vendor source)`).
//! 3. Dih Shin Genesis keyboard firmware `catakybd.SRC.CES.1.0` in
//!    `MiscCatapult.zip`, and `Keyboard.zip` `GenesisDihShin/catakybd.SRC`
//!    (`official (vendor source)`).
//! 4. `QTronix` Genesis keyboard firmware `catakybd.SRC` in `Keyboard.zip`
//!    (`official (vendor source)`).
//! 5. Samsung development keyboard firmware `catakybd.SRC.V1` in
//!    `MiscCatapult.zip` (`official (vendor source)`).
//! 6. `BlastEm` baseline at `b9db24172309d3d56456bc649d1e25cfbce1ff95`,
//!    `io.c` (single-source): [BlastEm `io.c#l1722`](https://www.retrodev.com/repos/blastem/file/b9db24172309d3d56456bc649d1e25cfbce1ff95/io.c#l1722).
//! 7. [SpritesMind discussion](https://gendev.spritesmind.net/forum/viewtopic.php?start=15&t=2556)
//!    (single-source); public compilation at
//!    `bd4caa16fb400c129fc82a6ede5b106f8c9ad82c`,
//!    [Cinghialotto/xband](https://github.com/Cinghialotto/xband/tree/bd4caa16fb400c129fc82a6ede5b106f8c9ad82c).
//!
//! [U-0594]: archived source
use top_state::{pod_enum, pod_struct};

use crate::{NEVER, TH, TL, TR, deadline, nibble::Pins};

// The protocol describes a few microseconds of settling. Use approximately
// 2 µs in MD reference ticks (three per master clock) pending measurements of production units (U-0594).
pub(crate) const ACK_TICKS: u32 = 324;
pub(crate) const KEY_SLOTS: usize = 16;
const DATA: u8 = 0x0f;
const HOST_DRIVES_DATA: u8 = 0x10;
const COUNT_SLOT: u8 = 3;
const FIRST_BYTE_SLOT: u8 = 4;
const FIRST_BODY_SLOT: u8 = 6;

#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
enum Mode {
    Idle = 0,
    Read = 1,
    Write = 2,
}

pod_enum!(Mode: u8 { Idle = 0, Read = 1, Write = 2 });

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct XbandKeyboard {
    keys: [[u8; 8]; KEY_SLOTS],
    queued: u8,
    mode: Mode,
    slot: u8,
    tl: bool,
    data: u8,
    request: u8,
    next: u64,
    count: u8,
    staged_keys: u8,
    high: u8,
    led_argument: bool,
    caps_led: bool,
}

pod_struct!(XbandKeyboard {
    1 => keys: [[u8; 8]; KEY_SLOTS], 2 => queued: u8 => 0..17, 3 => mode: Mode,
    4 => slot: u8 => 0..34, 5 => tl: bool, 6 => data: u8 => 0..16, 7 => request: u8 => 0..32,
    8 => next: u64, 10 => count: u8 => 0..16,
    11 => staged_keys: u8 => 0..17, 12 => high: u8 => 0..16, 13 => led_argument: bool,
    14 => caps_led: bool,
});

impl XbandKeyboard {
    pub(crate) const fn power() -> Self {
        Self {
            keys: [[0; 8]; KEY_SLOTS],
            queued: 0,
            mode: Mode::Idle,
            slot: 0,
            tl: true,
            data: 0xc,
            request: 0,
            next: NEVER,
            count: 0,
            staged_keys: 0,
            high: 0,
            led_argument: false,
            caps_led: false,
        }
    }

    pub(crate) const fn next(&self) -> u64 {
        self.next
    }

    pub(crate) const fn capacity(&self) -> usize {
        KEY_SLOTS - self.queued as usize
    }

    pub(crate) fn key(&mut self, scan: [u8; 8]) -> bool {
        if scan[0] == 0 || !valid_scan(scan) {
            return false;
        }
        let Some(slot) = self.keys.get_mut(usize::from(self.queued)) else {
            return false;
        };
        *slot = scan;
        self.queued += 1;
        true
    }

    pub(crate) fn drive(&mut self, old: u8, new: u8, console: Pins, at: u64) {
        if new & TH != 0 {
            if self.mode != Mode::Idle {
                let transferring =
                    self.slot >= FIRST_BYTE_SLOT || self.slot == COUNT_SLOT && self.next != NEVER;
                if self.mode == Mode::Read && transferring {
                    self.consume_staged();
                }
                *self = Self {
                    keys: self.keys,
                    queued: self.queued,
                    led_argument: self.led_argument,
                    caps_led: self.caps_led,
                    ..Self::power()
                };
            }
            return;
        }
        let tr = new & TR != 0;
        if old & TH != 0 && tr {
            self.mode = Mode::Read;
            self.data = 3;
            return;
        }
        if self.mode == Mode::Idle || (old ^ new) & TR == 0 {
            return;
        }
        if tr == self.tl {
            self.next = NEVER;
            self.request = 0;
            return;
        }
        if self.slot < COUNT_SLOT + self.count * 2 {
            self.request = console.high & DATA;
            if console.mask & DATA == DATA {
                self.request |= HOST_DRIVES_DATA;
            }
            self.next = deadline(at, ACK_TICKS);
        }
    }

    pub(crate) fn tick(&mut self, at: u64) {
        if self.next != at {
            return;
        }
        self.next = NEVER;
        self.slot += 1;
        self.tl = !self.tl;
        let request = core::mem::take(&mut self.request);
        let nibble = request & DATA;
        self.data = match self.slot {
            1 => 6,
            2 => {
                if request == HOST_DRIVES_DATA {
                    self.mode = Mode::Write;
                }
                9
            }
            COUNT_SLOT if self.mode == Mode::Write => {
                self.count = nibble;
                0
            }
            COUNT_SLOT => {
                self.stage_read();
                self.count
            }
            _ if self.mode == Mode::Write => {
                if self.tl {
                    self.high = nibble;
                } else if self.slot > FIRST_BODY_SLOT {
                    self.command(self.high << 4 | nibble);
                }
                0
            }
            _ => {
                let byte = self.read_byte();
                if self.slot == COUNT_SLOT + self.count * 2 {
                    self.consume_staged();
                }
                if self.tl { byte >> 4 } else { byte & DATA }
            }
        };
    }

    pub(crate) fn pins(&self, console: Pins) -> Pins {
        let takes_bus = self.mode == Mode::Read && self.slot == 1 && console.mask & DATA == DATA;
        let mask = if self.mode == Mode::Write || takes_bus {
            TL
        } else {
            TL | DATA
        };
        Pins::new(mask, if self.tl { TL } else { 0 } | self.data)
    }

    /// Stage whole Set 2 transitions into one packet: a count nibble
    /// (type byte `00` plus complete transitions, at most 14 payload
    /// bytes), preserving transition boundaries. Staged keys survive
    /// discovery-only and count-only reads; see `consume_staged`.
    fn stage_read(&mut self) {
        let mut bytes = 0;
        for scan in &self.keys[..usize::from(self.queued)] {
            let len = scan_len(scan);
            if bytes + len > 14 {
                break;
            }
            self.staged_keys += 1;
            bytes += len;
        }
        if bytes != 0 {
            self.count = 1 + u8::try_from(bytes).expect("XBAND packet fits in a nibble");
        }
    }

    fn read_byte(&self) -> u8 {
        if self.slot < FIRST_BODY_SLOT {
            return 0; // Type 00 carries scan codes.
        }
        let offset = usize::from((self.slot - FIRST_BODY_SLOT) / 2);
        self.keys[..usize::from(self.staged_keys)]
            .iter()
            .flat_map(|scan| &scan[..scan_len(scan)])
            .copied()
            .nth(offset)
            .unwrap_or_default()
    }

    fn consume_staged(&mut self) {
        let old_len = usize::from(self.queued);
        self.keys
            .copy_within(usize::from(self.staged_keys)..old_len, 0);
        self.queued -= self.staged_keys;
        self.keys[usize::from(self.queued)..old_len].fill([0; 8]);
        self.staged_keys = 0;
    }

    /// Write-mode command byte. `ED` arms the lock-LED argument (D2 is
    /// Caps Lock; the other two client lock bits are ignored by the
    /// reviewed firmware). `FF` is consumed without a reset action or an
    /// AT-style acknowledgment. The Dih Shin `E1`/`E5`/`EA` commands and
    /// their arguments are outside the reviewed Genesis client path; each
    /// following byte is decoded as a new command here, so an argument to
    /// one of them would arm the LED write (behaviour note 5, U-0594).
    fn command(&mut self, byte: u8) {
        if self.led_argument {
            self.caps_led = byte & 4 != 0;
            self.led_argument = false;
        } else if byte == 0xed {
            self.led_argument = true;
        }
        // FF is consumed without a reset action or an AT response.
    }

    pub(crate) const fn caps_led(&self) -> bool {
        self.caps_led
    }

    pub(crate) fn valid(&self) -> bool {
        let used = usize::from(self.queued);
        let end = COUNT_SLOT + self.count * 2;
        self.staged_keys <= self.queued
            && self.keys[..used]
                .iter()
                .all(|scan| scan[0] != 0 && valid_scan(*scan))
            && self.keys[used..].iter().all(|&scan| scan == [0; 8])
            && if self.mode == Mode::Idle {
                *self
                    == Self {
                        keys: self.keys,
                        queued: self.queued,
                        led_argument: self.led_argument,
                        caps_led: self.caps_led,
                        ..Self::power()
                    }
            } else {
                self.slot <= end
                    && self.tl == (self.slot & 1 == 0)
                    && (self.slot >= COUNT_SLOT || self.count == 0)
                    && match self.mode {
                        Mode::Write => self.slot >= 2 && self.staged_keys == 0,
                        Mode::Read if (COUNT_SLOT..end).contains(&self.slot) => {
                            let bytes: usize = self.keys[..usize::from(self.staged_keys)]
                                .iter()
                                .map(|scan| scan_len(scan))
                                .sum();
                            bytes != 0 && usize::from(self.count) == 1 + bytes
                        }
                        // The last nibble consumes the staged keys, but leaves count latched.
                        _ => self.staged_keys == 0 && self.count != 1,
                    }
            }
    }
}

fn scan_len(scan: &[u8]) -> usize {
    scan.iter()
        .position(|&byte| byte == 0)
        .unwrap_or(scan.len())
}

pub(crate) fn valid_scan(scan: [u8; 8]) -> bool {
    scan[scan_len(&scan)..].iter().all(|&byte| byte == 0)
}

#[cfg(test)]
#[test]
fn read_state_requires_staged_keys_to_match_the_active_packet() {
    let mut keyboard = XbandKeyboard::power();
    assert!(keyboard.key([0xf0, 0x1c, 0, 0, 0, 0, 0, 0]));
    keyboard.mode = Mode::Read;
    assert!(keyboard.valid());
    keyboard.staged_keys = 1;
    assert!(!keyboard.valid());
    keyboard.staged_keys = 0;
    keyboard.slot = COUNT_SLOT;
    keyboard.tl = false;
    keyboard.stage_read();
    assert!(keyboard.valid());
    keyboard.count += 1;
    assert!(!keyboard.valid());
    keyboard.count -= 1;
    keyboard.slot = COUNT_SLOT + keyboard.count * 2;
    assert!(!keyboard.valid());
    keyboard.consume_staged();
    assert!(keyboard.valid());
}
