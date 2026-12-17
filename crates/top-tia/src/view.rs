// SPDX-License-Identifier: MPL-2.0
//! Read-only snapshots of the TIA's live state, for the debugger.
//!
//! A view copies registers and counters exactly as the sequencers hold them
//! at the current cut. Taking one reads nothing through the bus, strobes
//! nothing and changes no state. Registers the chip keeps in a decoded form
//! (the colours, NUSIZ, the motion nibbles) come back in the register's own
//! encoding, so that a value matches what the program wrote.

/// An object's position counter and the motion it still owes.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ObjectView {
    /// The position counter, 0..=159. It runs once per picture colour clock
    /// and also takes the extra clocks of an HMOVE in blank.
    pub counter: u8,
    /// A copy is being drawn, or its start has been decoded and has not
    /// finished.
    pub drawing: bool,
    /// HMOVE motion for this object has not finished: the strobe was
    /// accepted and the compare against the object's HM value has not
    /// matched yet.
    pub moving: bool,
    /// The HM register's high nibble, bits 7:4 of the last write. Zero to
    /// seven move the object left by that many clocks, eight to fifteen move
    /// it right by sixteen minus that number.
    pub motion: u8,
    /// Counter ticks until the counter next reaches a count that starts a
    /// copy under the object's current NUSIZ. Zero means the next tick
    /// starts one.
    pub to_decode: u8,
}

/// A player: graphics registers, copies and size, and the serializer.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct PlayerView {
    pub object: ObjectView,
    /// NUSIZ bits 2:0, selecting the copies and the size.
    pub pattern: u8,
    /// The size now in effect, 1, 2 or 4 colour clocks per graphics bit. It
    /// follows `pattern` after a delay, so it can differ right after a write.
    pub scale: u8,
    /// The serializer's next graphics bit, 0..=7, while a copy is drawing.
    pub bit: u8,
    /// `GRPx` as the object draws it when `VDELPx` is clear.
    pub graphics: u8,
    /// The delayed copy of the graphics, the one `VDELPx` selects.
    pub delayed_graphics: u8,
    /// `VDELPx`, bit 0.
    pub delayed: bool,
    /// `REFPx`, bit 3.
    pub reflect: bool,
}

/// A missile.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct MissileView {
    pub object: ObjectView,
    /// The width in colour clocks, 1, 2, 4 or 8, from NUSIZ bits 5:4.
    pub width: u8,
    /// `ENAMx`, bit 1.
    pub enabled: bool,
    /// `RESMPx`, bit 1: the missile follows its player and does not draw.
    pub locked: bool,
}

/// The ball.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct BallView {
    pub object: ObjectView,
    /// The width in colour clocks, 1, 2, 4 or 8, from CTRLPF bits 5:4.
    pub width: u8,
    /// ENABL, bit 1.
    pub enabled: bool,
    /// The delayed copy of ENABL, the one VDELBL selects.
    pub delayed_enabled: bool,
    /// VDELBL, bit 0.
    pub delayed: bool,
}

/// A register write still in flight between the bus and the object it
/// changes.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct QueuedWrite {
    /// The write address, 0..=0x3f.
    pub register: u8,
    pub data: u8,
    /// Colour clocks until it takes effect, counted from one.
    pub clocks: u8,
}

/// The TIA's video, collision and motion state.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct TiaView {
    pub players: [PlayerView; 2],
    pub missiles: [MissileView; 2],
    pub ball: BallView,
    /// NUSIZ0 and NUSIZ1 as written: bits 5:4 the missile width, bits 2:0 the
    /// player pattern.
    pub nusiz: [u8; 2],
    /// COLUP0, COLUP1, COLUPF and COLUBK as written, bit 0 clear.
    pub colours: [u8; 4],
    /// CTRLPF as written.
    pub control: u8,
    /// PF0, PF1 and PF2 as written.
    pub playfield: [u8; 3],
    /// What reads of CXM0P to CXPPMM return in bits 7:6, in register order.
    pub collisions: [u8; 8],
    /// Where an HMOVE in progress stands: the number of motion compares done,
    /// 0..=16. The compare for HM value `n` matches at step `n ^ 8`.
    pub hmove_step: u8,
    /// An HMOVE has been accepted since this line began. One that lands in
    /// horizontal blank extends the blank by eight clocks.
    pub hmove_on_line: bool,
    /// Writes still in flight, oldest first.
    pub queued: [Option<QueuedWrite>; 2],
}

/// One audio channel's registers and shift sections.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ChannelView {
    /// `AUDCx`, bits 3:0: the waveform.
    pub control: u8,
    /// `AUDFx`, bits 4:0: the divider's terminal count.
    pub frequency: u8,
    /// `AUDVx`, bits 3:0.
    pub volume: u8,
    /// The divider's count, 0..=31. It enables a shift when it equals
    /// `frequency`, then restarts.
    pub divider: u8,
    /// The four-stage section. Bit 0 is the output.
    pub shift4: u8,
    /// The five-stage section.
    pub shift5: u8,
    /// The divider matched at its last phase, so the next output phase shifts.
    pub armed: bool,
    /// The output is high, so the channel presents its volume.
    pub output: bool,
}

/// Both channels and the averaging stage between them and the mixer.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct SoundView {
    pub channels: [ChannelView; 2],
    /// The next colour clock's phase in the 228-clock audio period.
    pub phase: u8,
    /// Each channel's truncated average amplitude at the last closure.
    pub stems: [u8; 2],
}
