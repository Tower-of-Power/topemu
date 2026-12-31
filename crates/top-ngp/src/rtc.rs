// SPDX-License-Identifier: MPL-2.0
//! Pocket battery calendar and alarm. See MCU §§20–21 and ADR-0019 RTC lifecycle.
//! Live registers and a free-running divider are single-source (ares).
//! Calendar carries and control readback are provisional (U-1321). The alarm
//! comparator is provisional (U-1322).
//! The composition that owns the calendar lives in `top-core::ngp` (ADR-0019).
//!
//! This module holds the device and the session inputs that seed it. It never
//! reads a clock: the session turns the host date and the time since the last
//! save into [`Inputs`] (ADR-0019 D6), and [`start`] resolves them into the
//! calendar the machine begins with.
//!
//! The alarm bytes `$98–9B` select day, hour, minute and weekday. Clearing
//! `$90.1` disarms the alarm, lowers the line and forgets the selection.
//! Each running minute carry compares the selected fields with the live
//! calendar after rollover. A match while armed raises [`Rtc::line`] until the
//! next disarm. `top-core::ngp` routes that line to INT0.
//!
//! Each guest write to `$91–97` counts in [`Rtc::date_writes`], whatever its
//! value. The session compares the count to see that the guest set its date
//! (ADR-0069 K3). The guest cannot read it.
use crate::TICKS_PER_SECOND;
use top_state::{MemBlock, Pod, StateError, Stateful};
use top_time::civil::{CivilTime, ClockAct};

/// The calendar of `date` in `$91–97` layout: BCD year, month, day, hour,
/// minute and second, then the leap counter over the weekday. The console keeps
/// two digits of the year. A date before 2000 gives [`FIXED`].
#[must_use]
pub fn calendar(date: CivilTime) -> [u8; 7] {
    let date = date.max(CivilTime::Y2000).civil();
    // Below 100.
    let year = u8::try_from(date.year % 100).unwrap_or(0);
    [
        to_bcd(year),
        to_bcd(date.month),
        to_bcd(date.day),
        to_bcd(date.hour),
        to_bcd(date.minute),
        to_bcd(date.second),
        ((year % 4) << 4) | date.weekday,
    ]
}

const DAY: u64 = 86_400;
/// The calendar repeats after 100 years of two digits, 25 of them leap years.
/// With the weekday it repeats after seven times as long.
const CYCLE: u64 = 7 * 36_525 * DAY;

/// The BOOTIO1 fixed seed is Saturday, 2000-01-01. No host clock in the board.
pub const FIXED: [u8; 7] = [0, 1, 1, 0, 0, 0, 6];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct Rtc {
    #[id(1)]
    control: u8,
    #[id(2)]
    fields: [u8; 7],
    // Relative to the machine cut this encodes both the 375-tick crystal
    // phase and the 32768-edge divider, even in STOP and with run clear.
    #[id(3)]
    pub next: u64,
    /// Alarm day, hour, minute and weekday bytes as the guest wrote them.
    #[id(4)]
    alarm: [u8; 4],
    /// Bit `i` is set once the guest wrote alarm byte `i` since the last disarm.
    #[id(5)]
    selected: u8,
    /// The INT0 level held by a latched match (U-1322).
    #[id(6)]
    line: bool,
    /// Guest writes to the calendar bytes since power-on.
    #[id(7)]
    date_writes: u64,
}

/// `NRTC` v2, before the count of date writes. Files only.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct RtcV2 {
    #[id(1)]
    control: u8,
    #[id(2)]
    fields: [u8; 7],
    #[id(3)]
    next: u64,
    #[id(4)]
    alarm: [u8; 4],
    #[id(5)]
    selected: u8,
    #[id(6)]
    line: bool,
}

impl From<Rtc> for RtcV2 {
    fn from(rtc: Rtc) -> Self {
        Self {
            control: rtc.control,
            fields: rtc.fields,
            next: rtc.next,
            alarm: rtc.alarm,
            selected: rtc.selected,
            line: rtc.line,
        }
    }
}

impl From<RtcV2> for Rtc {
    fn from(old: RtcV2) -> Self {
        Self {
            control: old.control,
            fields: old.fields,
            next: old.next,
            alarm: old.alarm,
            selected: old.selected,
            line: old.line,
            date_writes: 0,
        }
    }
}

impl Rtc {
    #[must_use]
    pub fn new(fields: [u8; 7]) -> Self {
        Self {
            control: 1,
            fields,
            next: TICKS_PER_SECOND,
            alarm: [0; 4],
            selected: 0,
            line: false,
            date_writes: 0,
        }
    }
    /// Rebuild the device from battery contents. The deadline counts from cut zero.
    #[must_use]
    pub fn restore(backup: &Backup) -> Self {
        Self {
            control: backup.control,
            fields: backup.fields,
            next: TICKS_PER_SECOND
                .saturating_sub(u64::from(backup.phase))
                .max(1),
            alarm: backup.alarm,
            selected: backup.selected,
            line: backup.line,
            date_writes: 0,
        }
    }
    /// The battery contents at the exclusive cut: everything the profile
    /// keeps, with the time already spent inside the current second.
    #[must_use]
    pub fn backup(&self, cut: u64) -> Backup {
        let mut rtc = *self;
        if rtc.next <= cut {
            // A second due at the exclusive cut belongs to the profile: the
            // machine would apply it first thing after the cut.
            rtc.second();
        }
        let left = rtc.next.saturating_sub(cut).clamp(1, TICKS_PER_SECOND);
        Backup {
            control: rtc.control,
            fields: rtc.fields,
            alarm: rtc.alarm,
            selected: rtc.selected,
            line: rtc.line,
            // `left` is in `1..=TICKS_PER_SECOND`, so the phase fits in `u32`.
            phase: u32::try_from(TICKS_PER_SECOND - left).unwrap_or(0),
        }
    }
    /// The INT0 level of the alarm.
    #[must_use]
    pub const fn line(&self) -> bool {
        self.line
    }
    /// `$90.1`: the alarm compares on minute carries.
    #[must_use]
    pub const fn armed(&self) -> bool {
        self.control & 2 != 0
    }
    /// The alarm bytes `$98–9B` as the guest wrote them (day, hour, minute, weekday), and a
    /// mask with bit `i` set once alarm byte `i` was written since the last disarm. Read
    /// only: the registers themselves read back zero.
    #[must_use]
    pub const fn alarm(&self) -> ([u8; 4], u8) {
        (self.alarm, self.selected)
    }
    /// The seven calendar bytes `$91–97`.
    #[must_use]
    pub const fn calendar(&self) -> [u8; 7] {
        self.fields
    }
    /// How many times the guest wrote a calendar byte since power-on.
    #[must_use]
    pub const fn date_writes(&self) -> u64 {
        self.date_writes
    }
    #[must_use]
    pub fn read(self, addr: u8) -> u8 {
        match addr {
            0x90 => self.control,
            0x91..=0x97 => self.fields[usize::from(addr - 0x91)],
            // `$98–9B` are write-only in the references (MCU §21).
            _ => 0,
        }
    }
    pub fn write(&mut self, addr: u8, value: u8) {
        match addr {
            0x90 => {
                self.control = value;
                if value & 2 == 0 {
                    // Disarm: release INT0 and forget the field selection (U-1322).
                    self.selected = 0;
                    self.line = false;
                }
            }
            0x91..=0x97 => {
                self.fields[usize::from(addr - 0x91)] = value;
                self.date_writes = self.date_writes.wrapping_add(1);
            }
            0x98..=0x9b => {
                let field = usize::from(addr - 0x98);
                self.alarm[field] = value;
                self.selected |= 1 << field;
            }
            _ => {}
        }
    }
    /// One second of the divider: move the deadline and, when running, the calendar.
    pub fn second(&mut self) {
        self.next = self.next.saturating_add(TICKS_PER_SECOND);
        self.tick();
    }
    /// Advance only the calendar by `seconds` whole seconds, as if the divider
    /// had run while the machine was off. The run gate, the carries and the
    /// alarm comparison are the ones of [`Self::second`]. The deadline stays.
    pub fn elapse(&mut self, mut seconds: u64) {
        if seconds >= 3 * CYCLE {
            // The first cycle takes any raw guest bytes into the calendar, and
            // the second one passes every date at which the alarm can match.
            seconds = seconds % CYCLE + 2 * CYCLE;
        }
        while seconds > 0 && self.control & 1 != 0 {
            if seconds >= DAY && self.quiet_day() {
                self.day();
                seconds -= DAY;
                continue;
            }
            let Some(value) = bcd(self.fields[5]).filter(|&v| v < 60) else {
                // A raw guest byte: take the carries one second at a time.
                self.tick();
                seconds -= 1;
                continue;
            };
            let to_edge = u64::from(60 - value);
            if seconds < to_edge {
                // `seconds < to_edge <= 60`, so neither step can overflow.
                let now = value + u8::try_from(seconds).unwrap_or(0);
                self.fields[5] = to_bcd(now);
                return;
            }
            self.fields[5] = 0;
            seconds -= to_edge;
            self.minute();
        }
    }
    /// Change the calendar at `cut`, as the player asked for it. The control
    /// and the alarm stay. A second set begins now.
    pub fn change(&mut self, act: ClockAct, cut: u64) {
        match act {
            ClockAct::Set(date) => {
                self.fields = calendar(date);
                self.next = cut.saturating_add(TICKS_PER_SECOND);
                self.date_writes = self.date_writes.wrapping_add(1);
            }
            ClockAct::Advance(seconds) => self.elapse(seconds),
        }
    }
    fn tick(&mut self) {
        if self.control & 1 != 0 && carry(&mut self.fields[5], 0x59, 0) {
            self.minute();
        }
    }
    // The seconds field has just rolled over to zero.
    fn minute(&mut self) {
        let [_, _, _, hour, minute, _, _] = &mut self.fields;
        if carry(minute, 0x59, 0) && carry(hour, 0x23, 0) {
            self.day();
        }
        self.compare();
    }
    // The hour has just rolled over to zero, or a whole day has passed.
    fn day(&mut self) {
        let [year, month, day, _, _, _, phase] = &mut self.fields;
        *phase = (*phase & 0xf0) | (((*phase & 15) + 1) % 7);
        let last = month_end(*month, *phase);
        if carry(day, last, 1) && carry(month, 0x12, 1) {
            carry(year, 0x99, 0);
            // Bits 7..6 are not part of the leap counter. Keep them (U-1321).
            *phase = (*phase & 0xcf) | (phase.wrapping_add(16) & 0x30);
        }
    }
    // Whether the next 24 hours change the date alone: the time of day comes
    // back to itself and the alarm cannot match on the way.
    fn quiet_day(&self) -> bool {
        let within = |byte, last| bcd(byte).is_some() && byte <= last;
        let [_, _, day, hour, minute, second, phase] = self.fields;
        if !(within(hour, 0x23) && within(minute, 0x59) && within(second, 0x59)) {
            return false;
        }
        let selected = |i: usize| (self.selected >> i) & 1 != 0;
        if !self.armed()
            || self.line
            || (selected(1) && !within(self.alarm[1], 0x23))
            || (selected(2) && !within(self.alarm[2], 0x59))
        {
            return true;
        }
        let due = |day, phase| {
            (!selected(0) || self.alarm[0] == day) && (!selected(3) || self.alarm[3] == phase & 15)
        };
        let mut next = *self;
        next.day();
        !due(day, phase) && !due(next.fields[2], next.fields[6])
    }
    // Every selected field must equal the live one. An empty selection always
    // matches and a raw $FF is data (U-1322).
    fn compare(&mut self) {
        if !self.armed() {
            return;
        }
        let [_, _, day, hour, minute, _, phase] = self.fields;
        let live = [day, hour, minute, phase & 15];
        let hit = (0..4).all(|i| (self.selected >> i) & 1 == 0 || self.alarm[i] == live[i]);
        self.line |= hit;
    }
}

/// The battery-backed contents of the profile (SYS §9, MCU §§20–21): the
/// guest-visible calendar, control and alarm state and the time already spent
/// inside the current second. The session persists these bytes with the work
/// RAM and never stores a host clock inside them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Backup {
    pub control: u8,
    pub fields: [u8; 7],
    pub alarm: [u8; 4],
    pub selected: u8,
    pub line: bool,
    /// Ticks since the last whole second, in `0..TICKS_PER_SECOND`.
    pub phase: u32,
}

impl Backup {
    /// Size of the canonical encoding.
    pub const LEN: usize = 18;
    /// Control, calendar, alarm bytes, selection, line and big-endian phase.
    #[must_use]
    pub fn to_bytes(&self) -> [u8; Self::LEN] {
        let mut out = [0; Self::LEN];
        out[0] = self.control;
        out[1..8].copy_from_slice(&self.fields);
        out[8..12].copy_from_slice(&self.alarm);
        out[12] = self.selected;
        out[13] = u8::from(self.line);
        out[14..].copy_from_slice(&self.phase.to_be_bytes());
        out
    }
    /// Decode and check one encoding.
    #[must_use]
    pub fn from_bytes(bytes: &[u8; Self::LEN]) -> Option<Self> {
        let mut fields = [0; 7];
        fields.copy_from_slice(&bytes[1..8]);
        let mut alarm = [0; 4];
        alarm.copy_from_slice(&bytes[8..12]);
        let line = match bytes[13] {
            0 => false,
            1 => true,
            _ => return None,
        };
        let phase = u32::from_be_bytes([bytes[14], bytes[15], bytes[16], bytes[17]]);
        let backup = Self {
            control: bytes[0],
            fields,
            alarm,
            selected: bytes[12],
            line,
            phase,
        };
        backup.valid().then_some(backup)
    }
    /// A held line needs an armed alarm, and the phase stays inside the second.
    #[must_use]
    pub fn valid(&self) -> bool {
        self.selected < 16
            && u64::from(self.phase) < TICKS_PER_SECOND
            && (!self.line || self.control & 2 != 0)
    }
}

/// How the start calendar is chosen (ADR-0019 RTC lifecycle).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Policy {
    /// The session samples the host once at cold open. A retained profile
    /// keeps its own calendar and advances by the whole seconds spent off.
    Host = 0,
    /// The configured calendar is applied at every cold boot.
    Fixed = 1,
}

/// The session's RTC inputs for one boot. The machine never samples a clock:
/// everything that depends on the host date arrives here and is recorded in
/// the state identity, movie and replay headers (ADR-0019 D6).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Inputs {
    pub policy: Policy,
    /// Calendar for a virgin profile, or the fixed calendar, in `$91–97` layout.
    pub seed: [u8; 7],
    /// Whole seconds spent off since the profile was saved. Host policy only.
    pub off_seconds: u64,
}

impl Inputs {
    /// The BOOTIO1 fixed calendar, no elapsed time.
    pub const FIXED: Self = Self {
        policy: Policy::Fixed,
        seed: FIXED,
        off_seconds: 0,
    };
    #[must_use]
    pub const fn fixed(seed: [u8; 7]) -> Self {
        Self {
            policy: Policy::Fixed,
            seed,
            off_seconds: 0,
        }
    }
    #[must_use]
    pub const fn host(seed: [u8; 7], off_seconds: u64) -> Self {
        Self {
            policy: Policy::Host,
            seed,
            off_seconds,
        }
    }
    /// The canonical encoding that identity and replay headers record.
    #[must_use]
    pub fn to_bytes(&self) -> [u8; 16] {
        let mut out = [0; 16];
        out[0] = self.policy as u8;
        out[1..8].copy_from_slice(&self.seed);
        out[8..].copy_from_slice(&self.off_seconds.to_be_bytes());
        out
    }
    /// Decode one encoding. A boot checks the values.
    #[must_use]
    pub fn from_bytes(bytes: &[u8; 16]) -> Option<Self> {
        let policy = match bytes[0] {
            0 => Policy::Host,
            1 => Policy::Fixed,
            _ => return None,
        };
        let (mut seed, mut off_seconds) = ([0; 7], [0; 8]);
        seed.copy_from_slice(&bytes[1..8]);
        off_seconds.copy_from_slice(&bytes[8..]);
        Some(Self {
            policy,
            seed,
            off_seconds: u64::from_be_bytes(off_seconds),
        })
    }
}

/// Why [`start`] refused its inputs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// The seed is not a valid calendar.
    Seed,
    /// Elapsed seconds need a retained profile under the host policy.
    OffSeconds,
    /// The retained battery contents are inconsistent.
    Backup,
}

/// The calendar a boot starts from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Started {
    pub rtc: Rtc,
    /// Ticks already spent in the first second.
    pub phase: u32,
    /// The resolved start calendar, after any elapsed time.
    pub calendar: [u8; 7],
}

/// Resolve the session inputs and the retained battery contents, if any.
///
/// A virgin profile starts from the seed with phase zero. A retained profile
/// under the host policy keeps its own calendar, phase, control and alarm
/// and advances by `off_seconds`, so a BIOS-set time is never overwritten.
/// Under the fixed policy it takes the seed and phase zero and keeps the
/// control and alarm state. Setting a calendar alone never fires a match.
///
/// # Errors
/// Refuses an invalid seed, an invalid backup, or elapsed time that has
/// nothing to advance (a virgin profile or the fixed policy).
pub fn start(inputs: &Inputs, backup: Option<&Backup>) -> Result<Started, Refusal> {
    if !valid_seed(inputs.seed) {
        return Err(Refusal::Seed);
    }
    if inputs.off_seconds != 0 && (backup.is_none() || inputs.policy == Policy::Fixed) {
        return Err(Refusal::OffSeconds);
    }
    let rtc = match (backup, inputs.policy) {
        (None, _) => Rtc::new(inputs.seed),
        (Some(backup), _) if !backup.valid() => return Err(Refusal::Backup),
        (Some(backup), Policy::Fixed) => Rtc::restore(&Backup {
            fields: inputs.seed,
            phase: 0,
            ..*backup
        }),
        (Some(backup), Policy::Host) => {
            let mut rtc = Rtc::restore(backup);
            rtc.elapse(inputs.off_seconds);
            rtc
        }
    };
    let phase = u32::try_from(TICKS_PER_SECOND - rtc.next).unwrap_or(0);
    Ok(Started {
        calendar: rtc.calendar(),
        phase,
        rtc,
    })
}

fn bcd(byte: u8) -> Option<u8> {
    (byte >> 4 <= 9 && byte & 15 <= 9).then(|| (byte >> 4) * 10 + (byte & 15))
}

fn to_bcd(value: u8) -> u8 {
    ((value / 10) << 4) | (value % 10)
}

// Validate the host input only. Guest code can write fields individually,
// including temporarily invalid dates, and state must preserve those bytes.
#[must_use]
pub fn valid_seed(fields: [u8; 7]) -> bool {
    let [year, month, day, hour, minute, second, phase] = fields;
    fields[..6].iter().all(|b| b & 15 <= 9)
        && year <= 0x99
        && (1..=0x12).contains(&month)
        && (1..=month_end(month, phase)).contains(&day)
        && hour <= 0x23
        && minute <= 0x59
        && second <= 0x59
        && phase >> 4 < 4
        && phase & 15 < 7
}

fn month_end(month: u8, phase: u8) -> u8 {
    match month {
        2 if (phase >> 4).trailing_zeros() >= 2 => 0x29,
        2 => 0x28,
        4 | 6 | 9 | 0x11 => 0x30,
        _ => 0x31,
    }
}

fn carry(field: &mut u8, last: u8, first: u8) -> bool {
    if *field == last {
        *field = first;
        true
    } else {
        *field = field.wrapping_add(if *field & 15 == 9 { 7 } else { 1 });
        false
    }
}

impl Stateful for Rtc {
    type Scalars = Self;
    type Config = ();
    const CHUNK: [u8; 4] = *b"NRTC";
    const VERSION: u16 = 3;
    fn config(&self) -> &() {
        &()
    }
    fn save_scalars(&self, out: &mut Self) {
        *out = *self;
    }
    fn load_scalars(&mut self, src: &Self) {
        *self = *src;
    }
    fn validate(s: &Self, (): &()) -> Result<(), StateError> {
        if s.next == 0 || s.selected > 15 || (s.line && s.control & 2 == 0) {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }
    fn blocks<F: FnMut(&MemBlock)>(&self, _: F) {}
    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, _: F) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_calendar_is_bcd_with_the_leap_counter_over_the_weekday() {
        let at = |seconds| calendar(CivilTime::new(seconds).unwrap());
        // Saturday 2026-12-19 08:05:09: 26 % 4 = 2, weekday 6.
        assert_eq!(
            at(1_797_667_509),
            [0x26, 0x12, 0x19, 0x08, 0x05, 0x09, 0x26]
        );
        // Thursday 2024-02-29 23:59:59: a leap year has counter zero.
        assert_eq!(
            at(1_709_251_199),
            [0x24, 0x02, 0x29, 0x23, 0x59, 0x59, 0x04]
        );
        assert_eq!(calendar(CivilTime::Y2000), FIXED);
        // The console cannot say a year before 2000, and says 2100 as 00.
        assert_eq!(calendar(CivilTime::MIN), FIXED);
        assert_eq!(at(4_102_444_800), [0, 1, 1, 0, 0, 0, 5]);
        for date in [CivilTime::MIN, CivilTime::MAX] {
            assert!(valid_seed(calendar(date)));
        }
    }

    #[test]
    fn only_a_guest_write_of_the_calendar_counts() {
        let mut rtc = Rtc::new(FIXED);
        for addr in [0x90, 0x98, 0x9b] {
            rtc.write(addr, 3);
        }
        rtc.second();
        rtc.elapse(100_000);
        assert_eq!(rtc.date_writes(), 0);
        // The same value again is a write too.
        let year = rtc.read(0x91);
        rtc.write(0x91, year);
        rtc.write(0x97, 0);
        assert_eq!(rtc.date_writes(), 2);
        assert_eq!(Rtc::restore(&rtc.backup(0)).date_writes(), 0);
    }

    #[test]
    fn seed_validation_checks_each_field() {
        let leap = [0x12, 2, 0x29, 0x23, 0x59, 0x59, 3];
        assert!(valid_seed(FIXED));
        assert!(valid_seed(leap));
        // Each case changes one field of a valid leap-day seed. A leap counter
        // of 1 makes 29 February invalid, which is why field 6 fails.
        for (field, invalid) in [
            (0, 0x1a),
            (1, 0x13),
            (2, 0x30),
            (3, 0x24),
            (4, 0x60),
            (5, 0x5c),
            (6, 0x13),
        ] {
            let mut bad = leap;
            bad[field] = invalid;
            assert!(!valid_seed(bad), "field {field}");
        }
    }

    #[test]
    fn new_calendar_is_running_and_due_after_one_second() {
        let rtc = Rtc::new(FIXED);
        assert_eq!(rtc.next, TICKS_PER_SECOND);
        assert_eq!(rtc.read(0x90), 1);
        assert_eq!(rtc.read(0x97), 6);
    }

    #[test]
    fn second_advances_the_deadline_and_the_bcd_seconds() {
        let mut rtc = Rtc::new(FIXED);
        rtc.second();
        assert_eq!(rtc.next, 2 * TICKS_PER_SECOND);
        assert_eq!(rtc.read(0x96), 1);
        rtc.write(0x96, 9);
        rtc.second();
        assert_eq!(rtc.read(0x96), 0x10);
    }

    #[test]
    fn leap_day_rolls_into_march_and_advances_the_weekday() {
        let mut rtc = Rtc::new([0x12, 2, 0x29, 0x23, 0x59, 0x59, 3]);
        rtc.second();
        assert_eq!((rtc.read(0x92), rtc.read(0x93), rtc.read(0x97)), (3, 1, 4));
    }

    #[test]
    fn year_end_carries_and_the_leap_counter_advances() {
        let mut rtc = Rtc::new(FIXED);
        for (addr, value) in [0x90, 0x91, 0x92, 0x93, 0x94, 0x95, 0x96, 0x97]
            .into_iter()
            .zip([1, 0x99, 0x12, 0x31, 0x23, 0x59, 0x59, 0x36])
        {
            rtc.write(addr, value);
        }
        rtc.second();
        let fields = [0x91, 0x92, 0x93, 0x94, 0x95, 0x96, 0x97].map(|a| rtc.read(a));
        assert_eq!(fields, [0, 1, 1, 0, 0, 0, 0]);
    }

    #[test]
    fn a_clear_run_bit_holds_the_fields_but_keeps_the_divider_running() {
        let mut rtc = Rtc::new(FIXED);
        rtc.write(0x90, 0);
        rtc.second();
        assert_eq!(rtc.read(0x96), 0);
        assert_eq!(rtc.next, 2 * TICKS_PER_SECOND);
    }

    #[test]
    fn state_validation_rejects_a_zero_deadline() {
        let mut rtc = Rtc::new(FIXED);
        assert_eq!(Rtc::validate(&rtc, &()), Ok(()));
        rtc.next = 0;
        assert_eq!(Rtc::validate(&rtc, &()), Err(StateError::InvalidScalar));
    }

    fn arm(rtc: &mut Rtc, fields: &[(u8, u8)]) {
        rtc.write(0x90, 1);
        for &(addr, value) in fields {
            rtc.write(addr, value);
        }
        rtc.write(0x90, 3);
    }

    fn at_minute_end() -> Rtc {
        // 2024-06-15 10:29:59, weekday 3.
        let mut rtc = Rtc::new([0x24, 6, 0x15, 0x10, 0x29, 0x59, 3]);
        rtc.next = 5;
        rtc
    }

    #[test]
    fn alarm_matches_the_selected_fields_after_the_minute_carry() {
        let mut rtc = at_minute_end();
        arm(&mut rtc, &[(0x98, 0x15), (0x99, 0x10), (0x9a, 0x30)]);
        assert!(!rtc.line());
        rtc.second();
        assert_eq!(rtc.read(0x95), 0x30);
        assert!(
            rtc.line(),
            "day, hour and minute match; weekday is unconstrained"
        );
        // Further matches keep the level and a second never lowers it.
        rtc.second();
        assert!(rtc.line());
    }

    #[test]
    fn a_mismatch_or_a_literal_ff_does_not_match() {
        let mut rtc = at_minute_end();
        arm(&mut rtc, &[(0x98, 0x15), (0x99, 0x10), (0x9a, 0x31)]);
        rtc.second();
        assert!(!rtc.line());
        let mut rtc = at_minute_end();
        arm(&mut rtc, &[(0x99, 0xff)]);
        rtc.second();
        assert!(!rtc.line(), "$FF is data, not a wildcard");
        let mut rtc = at_minute_end();
        arm(&mut rtc, &[(0x9b, 4)]);
        rtc.second();
        assert!(!rtc.line(), "weekday is 3");
        let mut rtc = at_minute_end();
        arm(&mut rtc, &[(0x9b, 3)]);
        rtc.second();
        assert!(rtc.line());
    }

    #[test]
    fn an_empty_selection_matches_every_minute_and_disarm_releases() {
        let mut rtc = at_minute_end();
        arm(&mut rtc, &[]);
        rtc.second();
        assert!(rtc.line());
        // Clearing $90.1 lowers the line and forgets the selection.
        rtc.write(0x90, 1);
        assert!(!rtc.line());
        rtc.write(0x90, 3);
        rtc.fields[5] = 0x59;
        rtc.second();
        assert!(rtc.line(), "no stale selection survives the disarm");
    }

    #[test]
    fn writing_the_calendar_or_arming_never_compares() {
        let mut rtc = Rtc::new(FIXED);
        arm(&mut rtc, &[]);
        assert!(!rtc.line());
        rtc.write(0x95, 0x30);
        assert!(!rtc.line());
        // Only a running minute carry compares.
        rtc.write(0x90, 2);
        rtc.fields[5] = 0x59;
        rtc.second();
        assert!(
            !rtc.line(),
            "a clear run bit suppresses carries and matches"
        );
    }

    #[test]
    fn disarm_clears_a_held_line_but_keeps_written_bytes() {
        let mut rtc = at_minute_end();
        arm(&mut rtc, &[(0x98, 0x15)]);
        rtc.second();
        assert!(rtc.line());
        rtc.write(0x90, 0);
        assert!(!rtc.line());
        assert_eq!(rtc.read(0x90), 0);
        assert_eq!(rtc.read(0x98), 0, "alarm bytes are write only");
    }

    #[test]
    fn year_carry_keeps_the_top_phase_bits_and_leap_counter_ignores_them() {
        let mut rtc = Rtc::new(FIXED);
        for (addr, value) in [0x91, 0x92, 0x93, 0x94, 0x95, 0x96, 0x97]
            .into_iter()
            .zip([0x99, 0x12, 0x31, 0x23, 0x59, 0x59, 0x76])
        {
            rtc.write(addr, value);
        }
        rtc.second();
        assert_eq!(rtc.read(0x97), 0x40);
        // 28 February with the leap counter at zero is followed by the 29th,
        // whatever bits 7..6 hold.
        let mut rtc = Rtc::new([0x24, 2, 0x28, 0x23, 0x59, 0x59, 0x42]);
        rtc.second();
        assert_eq!((rtc.read(0x92), rtc.read(0x93)), (2, 0x29));
    }

    #[test]
    fn elapse_matches_repeated_seconds() {
        let starts = [
            [0x99, 0x12, 0x31, 0x23, 0x55, 0x40, 0x16],
            [0x23, 2, 0x28, 0x23, 0x58, 0x00, 0x25],
            [0x24, 6, 0x15, 0x10, 0x29, 0x59, 3],
            [0x24, 6, 0x15, 0x10, 0x29, 0x5a, 3],
            FIXED,
        ];
        for fields in starts {
            for count in [0, 1, 19, 20, 21, 59, 60, 61, 119, 3_600, 90_061, 400_000] {
                let mut fast = Rtc::new(fields);
                arm(&mut fast, &[(0x99, 0x10), (0x9a, 0x30)]);
                let mut slow = fast;
                fast.elapse(count);
                for _ in 0..count {
                    slow.tick();
                }
                assert_eq!(fast, slow, "{fields:x?} + {count}");
            }
        }
        let mut stopped = Rtc::new(FIXED);
        stopped.write(0x90, 0);
        stopped.elapse(1_000);
        assert_eq!(stopped.calendar(), FIXED);
    }

    #[test]
    fn whole_days_and_cycles_match_the_count_by_minutes() {
        let starts = [
            FIXED,
            [0x99, 0x12, 0x30, 0x23, 0x59, 0x59, 0x16],
            [0x24, 2, 0x27, 0x10, 0x31, 0x07, 0x42],
            // Raw guest bytes.
            [0x9a, 0x1f, 0x3c, 0x2b, 0x6a, 0x30, 0xff],
        ];
        let alarms: [&[(u8, u8)]; 7] = [
            &[],
            &[(0x99, 0x10), (0x9a, 0x30)],
            &[(0x98, 0x29), (0x99, 0x10), (0x9a, 0x30)],
            &[(0x98, 0x13), (0x9b, 5), (0x9a, 0x59)],
            &[(0x98, 0x32)],
            &[(0x99, 0x24)],
            &[(0x9a, 0xff), (0x9b, 1)],
        ];
        for fields in starts {
            for alarm in alarms {
                let mut start = Rtc::new(fields);
                arm(&mut start, alarm);
                let (mut slow, mut minutes) = (start, 0);
                for days in [1, 2, 31, 800] {
                    // Seven minutes past each whole day.
                    while minutes < days * 1_440 + 7 {
                        slow.minute();
                        minutes += 1;
                    }
                    let mut fast = start;
                    fast.elapse(minutes * 60);
                    assert_eq!(fast, slow, "{fields:x?} {alarm:x?} {days}");
                }
                // Two parts are too short to be reduced.
                let mut parts = start;
                parts.elapse(2 * CYCLE);
                parts.elapse(2 * CYCLE + 12_345_678);
                let mut whole = start;
                whole.elapse(4 * CYCLE + 12_345_678);
                assert_eq!(whole, parts, "{fields:x?} {alarm:x?}");
                whole.elapse(u64::MAX);
            }
        }
    }

    #[test]
    fn elapsed_time_latches_an_alarm_for_firmware() {
        let mut rtc = Rtc::new([0x24, 6, 0x15, 0x10, 0x00, 0x00, 3]);
        arm(&mut rtc, &[(0x99, 0x10), (0x9a, 0x30)]);
        rtc.elapse(30 * 60);
        assert!(rtc.line());
        assert_eq!(rtc.read(0x95), 0x30);
    }

    #[test]
    fn backup_round_trips_the_phase_and_the_alarm() {
        let mut rtc = at_minute_end();
        arm(&mut rtc, &[(0x98, 0x15), (0x9a, 0x30)]);
        rtc.second();
        let backup = rtc.backup(rtc.next - 1_000);
        assert_eq!(backup.phase, 12_288_000 - 1_000);
        assert!(backup.line && backup.valid());
        assert_eq!(Backup::from_bytes(&backup.to_bytes()), Some(backup));
        let restored = Rtc::restore(&backup);
        assert_eq!(restored.next, 1_000);
        assert_eq!(restored.backup(0), backup);
        let mut bytes = backup.to_bytes();
        bytes[13] = 2;
        assert_eq!(Backup::from_bytes(&bytes), None);
        let mut bytes = backup.to_bytes();
        bytes[14..].copy_from_slice(&u32::MAX.to_be_bytes());
        assert_eq!(Backup::from_bytes(&bytes), None);
        let mut held = backup;
        held.control = 1;
        assert!(!held.valid());
    }

    #[test]
    fn start_resolves_the_two_policies() {
        let seed = [0x25, 1, 2, 3, 4, 5, 2];
        let virgin = start(&Inputs::host(seed, 0), None).unwrap();
        assert_eq!((virgin.calendar, virgin.phase), (seed, 0));
        assert_eq!(virgin.rtc.next, TICKS_PER_SECOND);

        let mut rtc = Rtc::new([0x24, 6, 0x15, 0x10, 0x29, 0x30, 3]);
        arm(&mut rtc, &[(0x9a, 0x30)]);
        let backup = rtc.backup(rtc.next - 100);

        // Host: keep the guest calendar, advance by the whole off seconds.
        let host = start(&Inputs::host(seed, 45), Some(&backup)).unwrap();
        assert_eq!(host.calendar, [0x24, 6, 0x15, 0x10, 0x30, 0x15, 3]);
        assert!(host.rtc.line(), "the minute carry matched while off");
        assert_eq!(host.phase, backup.phase);
        let same = start(&Inputs::host(seed, 0), Some(&backup)).unwrap();
        assert_eq!(same.calendar, rtc.calendar());

        // Fixed: the seed and phase zero, with the control and alarm retained.
        let fixed = start(&Inputs::fixed(seed), Some(&backup)).unwrap();
        assert_eq!((fixed.calendar, fixed.phase), (seed, 0));
        assert_eq!(fixed.rtc.backup(TICKS_PER_SECOND).control, 3);
        assert!(!fixed.rtc.line());

        // Refusals.
        let mut bad = seed;
        bad[2] = 0x32;
        assert_eq!(start(&Inputs::fixed(bad), None), Err(Refusal::Seed));
        assert_eq!(
            start(&Inputs::host(seed, 1), None),
            Err(Refusal::OffSeconds)
        );
        let mut inputs = Inputs::fixed(seed);
        inputs.off_seconds = 1;
        assert_eq!(start(&inputs, Some(&backup)), Err(Refusal::OffSeconds));
        let mut broken = backup;
        broken.selected = 16;
        assert_eq!(
            start(&Inputs::host(seed, 0), Some(&broken)),
            Err(Refusal::Backup)
        );
        assert_ne!(
            Inputs::fixed(seed).to_bytes(),
            Inputs::host(seed, 1).to_bytes()
        );
        for inputs in [Inputs::fixed(seed), Inputs::host(seed, 0x0102_0304_0506)] {
            assert_eq!(Inputs::from_bytes(&inputs.to_bytes()), Some(inputs));
        }
        let mut unknown = Inputs::fixed(seed).to_bytes();
        unknown[0] = 2;
        assert_eq!(Inputs::from_bytes(&unknown), None);
    }

    #[test]
    fn state_validation_checks_the_alarm_fields() {
        let mut rtc = at_minute_end();
        arm(&mut rtc, &[]);
        rtc.second();
        assert_eq!(Rtc::validate(&rtc, &()), Ok(()));
        let mut bad = rtc;
        bad.selected = 16;
        assert_eq!(Rtc::validate(&bad, &()), Err(StateError::InvalidScalar));
        let mut bad = rtc;
        bad.control = 1;
        assert_eq!(Rtc::validate(&bad, &()), Err(StateError::InvalidScalar));
    }

    #[test]
    fn the_player_sets_the_date_or_advances_over_the_alarm() {
        let mut rtc = Rtc::new(FIXED);
        // Every day at 00:01.
        rtc.write(0x99, 0);
        rtc.write(0x9a, 1);
        rtc.write(0x90, 3);
        let date = CivilTime::new(1_709_251_199).unwrap();
        rtc.change(ClockAct::Set(date), 1_000);
        assert_eq!(
            (rtc.calendar(), rtc.next, rtc.date_writes()),
            (calendar(date), 1_000 + TICKS_PER_SECOND, 1)
        );
        assert_eq!((rtc.armed(), rtc.line()), (true, false));
        rtc.change(ClockAct::Advance(61), 1_000);
        assert_eq!(rtc.calendar(), [0x24, 0x03, 0x01, 0, 0x01, 0, 0x05]);
        assert_eq!((rtc.line(), rtc.date_writes()), (true, 1));
        // A stopped calendar stands.
        rtc.write(0x90, 0);
        let stopped = rtc;
        rtc.change(ClockAct::Advance(100), 1_000);
        assert_eq!(rtc, stopped);
    }
}
