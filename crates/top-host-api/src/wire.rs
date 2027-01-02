// SPDX-License-Identifier: MPL-2.0
//! Stable bytes of a [`HostEvent`] and of the active-entry list, for movies and
//! netplay (ADR-0003 §10, ADR-0042 §2.4).
//!
//! ```text
//! event  := at kind
//! at     := 0 | 1 domain:u16 edge:u64
//! kind   := tag:u16 field*
//! ```
//!
//! Integers are big-endian, a boolean is one byte (0 or 1), text is a `u64`
//! length and UTF-8, and an array is its items without a count. A nested enum
//! is a `u16` tag and its fields. Fields follow in the order of the tables
//! below, which need not be the order of the Rust type.
//!
//! ## Adding an event
//!
//! A new [`HostEventKind`] variant needs a row in the table of this module,
//! or the crate does not compile, and a golden row in the tests.
//!
//! - Ask the architecture guardian for its tag (ADR-0065 §3). A tag is never
//!   reused or renumbered.
//! - The fields of a tag never change once it is on `main`. A variant that
//!   gains a field gets a new tag, and the old tag keeps decoding.
//! - A payload type owned by another module is written out field by field
//!   here. Do not call another encoder: its layout may move without this one.
//!
//! An older build answers [`WireError::UnknownTag`] to an event it does not
//! know. It never skips one, because a replay without it is another run.
//!
//! Some sessions keep a private encoding of their own events inside their
//! savestates and movies. Those bytes are separate from these.
//!
//! ## The active-entry list
//!
//! ```text
//! entries := count:u64 entry*
//! entry   := id:text kind:u8 class:u8 value:text default:bool
//!            count:u64 digest:32*
//! ```
//!
//! The list is written sorted by `(class, kind, id)`. Entries that share all
//! three keep the order they were given in.
//!
//! | byte | kind | class |
//! |---|---|---|
//! | 1 | option | content |
//! | 2 | hack | configuration |
//! | 3 | cheat | machine-altering |
//! | 4 | content patch | final presentation |
//! | 5 | pack | informed presentation |
//! | 6 | firmware alternative | |
//!
//! These bytes follow the rules of an event tag: never reused, never
//! renumbered. An older build answers [`WireError::UnknownTag`] to one it does
//! not know, because a list with a row missing describes another run.

use alloc::{boxed::Box, string::String, vec::Vec};

use crate::{
    DeviceInput, DevicePath, DomainId, EnhancementClass, GunInput, HostEvent, HostEventKind,
    KeySet, ResetKind, TapeKey, Time, TrackballInput, a8, a5200,
    clock::{CivilTime, ClockAct},
    gb::{BarcodeDigits, ServiceAnswer, ServiceData, ServiceEvent, SonarSamples},
    neogeo::{CabinetAct, CabinetSwitch},
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WireError {
    /// The bytes end inside the event or the list.
    Truncated,
    /// An event, a kind or a class, or a value inside one, that this build
    /// does not know.
    UnknownTag(u16),
    /// A value outside its type's range.
    Malformed,
}

/// Append one event to `out`.
pub fn encode_event(event: &HostEvent, out: &mut Vec<u8>) {
    match event.at {
        None => false.put(out),
        Some(at) => {
            true.put(out);
            at.domain.put(out);
            at.edge.put(out);
        }
    }
    event.kind.put(out);
}

/// Read one event from the front of `bytes` and advance past it.
///
/// # Errors
/// Refuses truncated bytes, unknown tags and values out of range. `bytes` is
/// then left at an unspecified place inside the event.
pub fn decode_event(bytes: &mut &[u8]) -> Result<HostEvent, WireError> {
    let at = if bool::get(bytes)? {
        Some(Time {
            domain: Wire::get(bytes)?,
            edge: Wire::get(bytes)?,
        })
    } else {
        None
    };
    Ok(HostEvent {
        at,
        kind: Wire::get(bytes)?,
    })
}

/// One row of the active-entry list: a setting, workaround, cheat, patch or
/// pack that is part of what a session runs or shows.
///
/// [`entry_list`](crate::entry_list) builds the list of a session.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Entry {
    /// Stable id: an option key, a hack's registry key, `cheat:<n>`,
    /// `patch:<n>` or a pack's id. Never a label.
    pub id: String,
    pub kind: EntryKind,
    pub class: EnhancementClass,
    /// The chosen value key, a cheat's code or a pack's parameters.
    pub value: String,
    /// Whether the entry is at its schema or registry default.
    pub default: bool,
    /// Asset or patch digests in order, empty for a plain option.
    pub digests: Vec<[u8; 32]>,
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
#[repr(u8)]
pub enum EntryKind {
    Option = 1,
    Hack = 2,
    Cheat = 3,
    ContentPatch = 4,
    Pack = 5,
    FirmwareAlternative = 6,
}

/// Append a list to `out`, sorted by `(class, kind, id)`.
pub fn encode_entries(entries: &[Entry], out: &mut Vec<u8>) {
    let mut sorted: Vec<&Entry> = entries.iter().collect();
    sorted.sort_by(|a, b| entry_order(a, b));
    (sorted.len() as u64).put(out);
    for entry in sorted {
        entry.put(out);
    }
}

/// Read a list from the front of `bytes` and advance past it. The entries keep
/// the order of the bytes.
///
/// # Errors
/// Refuses truncated bytes, unknown kinds and classes, and values out of
/// range. `bytes` is then left at an unspecified place inside the list.
pub fn decode_entries(bytes: &mut &[u8]) -> Result<Vec<Entry>, WireError> {
    list(bytes)
}

/// The order of the list: by `(class, kind, id)`.
#[must_use]
pub fn entry_order(a: &Entry, b: &Entry) -> core::cmp::Ordering {
    (class_byte(a.class), a.kind, &a.id).cmp(&(class_byte(b.class), b.kind, &b.id))
}

/// Read a `u64` count and that many items. A count larger than the bytes left
/// runs into their end, so nothing is reserved from it.
fn list<T: Wire>(from: &mut &[u8]) -> Result<Vec<T>, WireError> {
    let count = u64::get(from)?;
    let mut items = Vec::new();
    for _ in 0..count {
        items.push(T::get(from)?);
    }
    Ok(items)
}

const fn class_byte(class: EnhancementClass) -> u8 {
    match class {
        EnhancementClass::Content => 1,
        EnhancementClass::Configuration => 2,
        EnhancementClass::MachineAltering => 3,
        EnhancementClass::FinalPresentation => 4,
        EnhancementClass::InformedPresentation => 5,
    }
}

trait Wire: Sized {
    fn put(&self, out: &mut Vec<u8>);
    fn get(from: &mut &[u8]) -> Result<Self, WireError>;
}

fn take<const N: usize>(from: &mut &[u8]) -> Result<[u8; N], WireError> {
    let (head, rest) = from.split_first_chunk().ok_or(WireError::Truncated)?;
    *from = rest;
    Ok(*head)
}

macro_rules! integers {
    ($($type:ty)*) => {$(
        impl Wire for $type {
            fn put(&self, out: &mut Vec<u8>) {
                out.extend(self.to_be_bytes());
            }

            fn get(from: &mut &[u8]) -> Result<Self, WireError> {
                take(from).map(Self::from_be_bytes)
            }
        }
    )*};
}

integers!(u8 u16 u32 u64 i16 i32);

impl Wire for bool {
    fn put(&self, out: &mut Vec<u8>) {
        out.push(u8::from(*self));
    }

    fn get(from: &mut &[u8]) -> Result<Self, WireError> {
        match u8::get(from)? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(WireError::Malformed),
        }
    }
}

impl<T: Wire + Copy + Default, const N: usize> Wire for [T; N] {
    fn put(&self, out: &mut Vec<u8>) {
        for item in self {
            item.put(out);
        }
    }

    fn get(from: &mut &[u8]) -> Result<Self, WireError> {
        let mut items = [T::default(); N];
        for item in &mut items {
            *item = T::get(from)?;
        }
        Ok(items)
    }
}

impl Wire for KeySet {
    fn put(&self, out: &mut Vec<u8>) {
        self.0.put(out);
    }

    fn get(from: &mut &[u8]) -> Result<Self, WireError> {
        Wire::get(from).map(Self)
    }
}

/// Seconds since 1970-01-01 00:00:00 on the wall of the machine.
impl Wire for CivilTime {
    fn put(&self, out: &mut Vec<u8>) {
        self.seconds().put(out);
    }

    fn get(from: &mut &[u8]) -> Result<Self, WireError> {
        Self::new(u64::get(from)?).ok_or(WireError::Malformed)
    }
}

/// The digits in ASCII, without a count.
impl Wire for BarcodeDigits {
    fn put(&self, out: &mut Vec<u8>) {
        out.extend(self.ascii());
    }

    fn get(from: &mut &[u8]) -> Result<Self, WireError> {
        Self::new(&take::<{ BarcodeDigits::LEN }>(from)?).ok_or(WireError::Malformed)
    }
}

/// A `u64` count and the samples.
impl Wire for SonarSamples {
    fn put(&self, out: &mut Vec<u8>) {
        (self.as_slice().len() as u64).put(out);
        out.extend(self.as_slice());
    }

    fn get(from: &mut &[u8]) -> Result<Self, WireError> {
        Self::new(counted(from, Self::MAX)?).ok_or(WireError::Malformed)
    }
}

/// Read a `u64` count of at most `max` and that many bytes.
fn counted<'a>(from: &mut &'a [u8], max: usize) -> Result<&'a [u8], WireError> {
    let count = usize::try_from(u64::get(from)?)
        .ok()
        .filter(|&count| count <= max)
        .ok_or(WireError::Malformed)?;
    let (bytes, rest) = from.split_at_checked(count).ok_or(WireError::Truncated)?;
    *from = rest;
    Ok(bytes)
}

/// A `u64` count and the bytes.
impl Wire for ServiceData {
    fn put(&self, out: &mut Vec<u8>) {
        (self.as_slice().len() as u64).put(out);
        out.extend(self.as_slice());
    }

    fn get(from: &mut &[u8]) -> Result<Self, WireError> {
        Self::new(counted(from, Self::MAX)?).ok_or(WireError::Malformed)
    }
}

/// A `u16` tag and its fields. The list is closed: another tag is damage, not
/// something of a later build. A new event of the service gets a new event tag.
impl Wire for ServiceEvent {
    fn put(&self, out: &mut Vec<u8>) {
        match self {
            Self::Ringing => 1u16.put(out),
            Self::LineLost => 2u16.put(out),
            Self::Answer { ticket, answer } => {
                3u16.put(out);
                ticket.put(out);
                answer.put(out);
            }
        }
    }

    fn get(from: &mut &[u8]) -> Result<Self, WireError> {
        Ok(match u16::get(from)? {
            1 => Self::Ringing,
            2 => Self::LineLost,
            3 => Self::Answer {
                ticket: Wire::get(from)?,
                answer: Wire::get(from)?,
            },
            _ => return Err(WireError::Malformed),
        })
    }
}

/// Closed like [`ServiceEvent`].
impl Wire for ServiceAnswer {
    fn put(&self, out: &mut Vec<u8>) {
        match self {
            Self::Connected => 1u16.put(out),
            Self::Busy => 2u16.put(out),
            Self::Failed => 3u16.put(out),
            Self::LoggedIn { address, dns } => {
                4u16.put(out);
                address.put(out);
                dns.put(out);
            }
            Self::Address(address) => {
                5u16.put(out);
                address.put(out);
            }
            Self::Data(data) => {
                6u16.put(out);
                data.put(out);
            }
            Self::Closed => 7u16.put(out),
        }
    }

    fn get(from: &mut &[u8]) -> Result<Self, WireError> {
        Ok(match u16::get(from)? {
            1 => Self::Connected,
            2 => Self::Busy,
            3 => Self::Failed,
            4 => Self::LoggedIn {
                address: Wire::get(from)?,
                dns: Wire::get(from)?,
            },
            5 => Self::Address(Wire::get(from)?),
            6 => Self::Data(Wire::get(from)?),
            7 => Self::Closed,
            _ => return Err(WireError::Malformed),
        })
    }
}

impl<const N: usize> Wire for Box<[u8; N]> {
    fn put(&self, out: &mut Vec<u8>) {
        out.extend(self.as_slice());
    }

    fn get(from: &mut &[u8]) -> Result<Self, WireError> {
        take(from).map(Self::new)
    }
}

impl Wire for String {
    fn put(&self, out: &mut Vec<u8>) {
        (self.len() as u64).put(out);
        out.extend(self.as_bytes());
    }

    fn get(from: &mut &[u8]) -> Result<Self, WireError> {
        let len = usize::try_from(u64::get(from)?).map_err(|_| WireError::Truncated)?;
        let (head, rest) = from.split_at_checked(len).ok_or(WireError::Truncated)?;
        *from = rest;
        core::str::from_utf8(head)
            .map(Self::from)
            .map_err(|_| WireError::Malformed)
    }
}

impl Wire for Vec<String> {
    fn put(&self, out: &mut Vec<u8>) {
        (self.len() as u64).put(out);
        for text in self {
            text.put(out);
        }
    }

    fn get(from: &mut &[u8]) -> Result<Self, WireError> {
        // No capacity from the count: it is not checked yet.
        let mut texts = Self::new();
        for _ in 0..u64::get(from)? {
            texts.push(String::get(from)?);
        }
        Ok(texts)
    }
}

impl Wire for EnhancementClass {
    fn put(&self, out: &mut Vec<u8>) {
        out.push(class_byte(*self));
    }

    fn get(from: &mut &[u8]) -> Result<Self, WireError> {
        match u8::get(from)? {
            1 => Ok(Self::Content),
            2 => Ok(Self::Configuration),
            3 => Ok(Self::MachineAltering),
            4 => Ok(Self::FinalPresentation),
            5 => Ok(Self::InformedPresentation),
            unknown => Err(WireError::UnknownTag(unknown.into())),
        }
    }
}

impl Wire for EntryKind {
    fn put(&self, out: &mut Vec<u8>) {
        out.push(*self as u8);
    }

    fn get(from: &mut &[u8]) -> Result<Self, WireError> {
        match u8::get(from)? {
            1 => Ok(Self::Option),
            2 => Ok(Self::Hack),
            3 => Ok(Self::Cheat),
            4 => Ok(Self::ContentPatch),
            5 => Ok(Self::Pack),
            6 => Ok(Self::FirmwareAlternative),
            unknown => Err(WireError::UnknownTag(unknown.into())),
        }
    }
}

impl Wire for Entry {
    fn put(&self, out: &mut Vec<u8>) {
        let Self {
            id,
            kind,
            class,
            value,
            default,
            digests,
        } = self;
        id.put(out);
        kind.put(out);
        class.put(out);
        value.put(out);
        default.put(out);
        (digests.len() as u64).put(out);
        for digest in digests {
            digest.put(out);
        }
    }

    fn get(from: &mut &[u8]) -> Result<Self, WireError> {
        Ok(Self {
            id: Wire::get(from)?,
            kind: Wire::get(from)?,
            class: Wire::get(from)?,
            value: Wire::get(from)?,
            default: Wire::get(from)?,
            digests: list(from)?,
        })
    }
}

impl Wire for a8::MatrixContact {
    fn put(&self, out: &mut Vec<u8>) {
        self.scan_code().put(out);
    }

    fn get(from: &mut &[u8]) -> Result<Self, WireError> {
        Self::from_scan_code(u8::get(from)?).ok_or(WireError::Malformed)
    }
}

/// Structs, as their fields in the listed order.
macro_rules! records {
    ($($type:ty { $($field:ident),* })*) => {$(
        impl Wire for $type {
            fn put(&self, out: &mut Vec<u8>) {
                let Self { $($field),* } = self;
                $($field.put(out);)*
            }

            fn get(from: &mut &[u8]) -> Result<Self, WireError> {
                $(let $field = Wire::get(from)?;)*
                Ok(Self { $($field),* })
            }
        }
    )*};
}

/// Enums, as a tag and the fields in the listed order. The match in `put` has
/// no wildcard, so a variant without a row does not compile.
macro_rules! tagged {
    ($type:ty {
        $($tag:literal $name:ident $(($($item:ident),*))? $({ $($field:ident),* })?;)*
    }) => {
        impl Wire for $type {
            fn put(&self, out: &mut Vec<u8>) {
                match self {
                    $(Self::$name $(($($item),*))? $({ $($field),* })? => {
                        u16::put(&$tag, out);
                        $($($item.put(out);)*)?
                        $($($field.put(out);)*)?
                    })*
                }
            }

            fn get(from: &mut &[u8]) -> Result<Self, WireError> {
                match u16::get(from)? {
                    $($tag => {
                        $($(let $item = Wire::get(from)?;)*)?
                        $($(let $field = Wire::get(from)?;)*)?
                        Ok(Self::$name $(($($item),*))? $({ $($field),* })?)
                    })*
                    unknown => Err(WireError::UnknownTag(unknown)),
                }
            }
        }
    };
}

tagged!(HostEventKind {
    1 Pad { port, buttons };
    2 Ps2Byte { port, byte };
    3 TenKey { port, rows };
    4 TapPad { ea, port, socket, buttons };
    5 Gun { port, secondary, input };
    6 Mouse { port, dx, dy, buttons };
    7 SaturnKey { port, code, down };
    8 XbandKey { port, scan };
    9 SaturnLeds { port, locks };
    10 Paddle { port, position, fire };
    11 Trackball { port, input };
    12 ScKeyboard { rows, reset };
    13 AtariSwitches { reset, select, color, difficulty_a };
    14 AtariPaddles { port, resistance, fire };
    15 AtariDriving { port, steps, fire };
    16 AtariKeypad { port, rows };
    17 AtariJoypadExtra { port, directions, fire, extra };
    18 AtariCompuMateKey { column, row, down };
    19 AtariCompuMateModifiers { function, shift };
    20 AtariAttach { port, device };
    21 NeoGeoMahjong { rows };
    22 AtariMindLink { port, word };
    23 AtariTape(key);
    24 GbRtcStart { seat, epoch_seconds };
    25 GbRtcAdvance { seat, elapsed_seconds, anchor_seconds };
    26 GbTilt { seat, x, y };
    27 GbaSensors { seat, solar, gyro_z, tilt_x, tilt_y };
    28 GbCameraFrame { seat, pixels };
    29 Reset(kind);
    30 DiscEjected(ejected);
    31 DiscIndex(index);
    32 Option { key, value };
    33 Atari5200(input);
    34 Atari8Bit(input);
    35 AtariPause { pressed };
    36 JagAttach { port, device };
    37 JagTapSocket { port, socket, connected };
    38 JagTapKeypad { port, socket, rows };
    39 Activator { port, sensors };
    40 PortDevice { port, device };
    41 Cheats { codes };
    42 Device { path, input };
    43 Attach { path, device };
    44 Keys { path, down };
    45 Clock { path, act };
    46 Insert { path, device, medium, image, protected, away };
    47 GbBarcodeSwipe { seat, digits };
    48 GbSonarProfile { seat, samples };
    49 GbMobileService { seat, event };
    50 NeoGeoCabinet(act);
    51 GbaCardSwipe { seat, len, sha256 };
});

tagged!(CabinetAct {
    1 Press(switch);
    2 CardIn { image, write_protected };
    3 CardOut;
    4 CardProtect(on);
});

tagged!(CabinetSwitch {
    1 Coin1;
    2 Coin2;
    3 Coin3;
    4 Coin4;
    5 Service;
    6 Test;
    7 NextGame;
    8 PreviousGame;
});

tagged!(TapeKey {
    1 Play;
    2 Stop;
    3 Rewind;
    4 Cue(load);
});

tagged!(ClockAct {
    1 Set(date);
    2 Advance(seconds);
});

tagged!(ResetKind {
    1 Soft;
    2 PowerOn;
});

tagged!(a8::Input {
    1 Key { key, pressed };
    2 Console { key, pressed };
    3 KeyboardConnected(connected);
    4 Paddles(input);
    5 Joystick(input);
    6 Attach { port, device };
    7 LightGun(input);
});

tagged!(a8::Controller {
    1 Empty;
    2 Joystick;
    3 Paddles;
    4 LightGun;
});

tagged!(a8::Key {
    1 Matrix(contact);
    2 Control;
    3 Shift;
    4 Break;
});

tagged!(a8::ConsoleKey {
    1 Start;
    2 Select;
    3 Option;
});

// The values of `DomainId` are already append-only wire tags.
tagged!(DomainId {
    0 Md;
    1 Cd;
    2 Drive;
    3 Ngcd;
    4 Ngp;
    5 NgMvs;
    6 NgAes;
    7 Gb;
    8 Tdo;
    9 Lynx;
    10 SnesMaster;
    11 SnesApu;
    12 Nes;
    13 Pce;
    14 Gba;
    15 Jag;
    16 Pcfx;
    17 A7800;
    18 Odyssey2;
    19 Gamecom;
    20 Psx;
    21 Cdi;
    22 Saturn;
    23 Dc;
    24 Cd32;
    25 N64;
    26 Pippin;
    27 Marty;
    28 Arcade;
    29 HyperScan;
    30 Zeebo;
    31 Ngage;
});

records! {
    DevicePath { port, sockets }
    DeviceInput { actions, axes }
    GunInput { x, y, offscreen, buttons }
    TrackballInput { delta, buttons }
    a5200::ControllerInput { port, axes, keys, lower_fire, upper_fire }
    a8::PaddleInput { port, positions, buttons }
    a8::LightGunInput { port, x, y, offscreen, trigger }
    a8::JoystickInput { port, up, down, left, right, trigger }
}

#[cfg(test)]
mod tests;
