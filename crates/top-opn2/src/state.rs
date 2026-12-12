// SPDX-License-Identifier: MPL-2.0
use top_state::{pod_enum, pod_struct};

/// Raw ADSR state in the order used by the diagnostic trace.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum EnvelopeStage {
    Attack = 0,
    Decay = 1,
    Sustain = 2,
    Release = 3,
}

pod_enum!(EnvelopeStage: u8 { Attack = 0, Decay = 1, Sustain = 2, Release = 3 });

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[allow(clippy::struct_excessive_bools)] // Independent hardware latches.
pub struct Operator {
    pub phase: u32,
    pub increment: u32,
    pub result: i16,
    pub modulation: i16,
    pub level: u16,
    pub attenuation: u16,
    pub stage: EnvelopeStage,
    pub manual: bool,
    pub key: bool,
    pub sampled_key: bool,
    pub csm: bool,
    pub phase_reset: bool,
    pub ssg_restart: bool,
    pub ssg_repeat: bool,
    pub ssg_direction: bool,
    pub ssg_invert: bool,
    pub ssg_hold: bool,
    pub dt_mul: u8,
    pub tl: u8,
    pub ks_ar: u8,
    pub am_dr: u8,
    pub sr: u8,
    pub sl_rr: u8,
    pub ssg: u8,
    pub ssg_enabled: bool,
}

impl Operator {
    pub const RESET: Self = Self {
        phase: 0,
        increment: 0,
        result: 0,
        modulation: 0,
        level: 1023,
        attenuation: 1023,
        stage: EnvelopeStage::Release,
        manual: false,
        key: false,
        sampled_key: false,
        csm: false,
        phase_reset: false,
        ssg_restart: false,
        ssg_repeat: false,
        ssg_direction: false,
        ssg_invert: false,
        ssg_hold: false,
        dt_mul: 0,
        tl: 0,
        ks_ar: 0,
        am_dr: 0,
        sr: 0,
        sl_rr: 0,
        ssg: 0,
        ssg_enabled: false,
    };
}

pod_struct!(Operator {
    1 => phase: u32,
    2 => increment: u32,
    3 => result: i16,
    4 => modulation: i16,
    5 => level: u16,
    6 => attenuation: u16,
    7 => stage: EnvelopeStage,
    8 => manual: bool,
    9 => key: bool,
    10 => sampled_key: bool,
    11 => csm: bool,
    12 => phase_reset: bool,
    13 => ssg_restart: bool,
    14 => ssg_repeat: bool,
    15 => ssg_direction: bool,
    16 => ssg_invert: bool,
    17 => ssg_hold: bool,
    18 => dt_mul: u8,
    19 => tl: u8,
    20 => ks_ar: u8,
    21 => am_dr: u8,
    22 => sr: u8,
    23 => sl_rr: u8,
    24 => ssg: u8,
    25 => ssg_enabled: bool,
});

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Channel {
    pub pitch: u16,
    pub special_pitch: u16,
    pub algorithm: u8,
    pub feedback: u8,
    pub pan: u8,
    pub ams: u8,
    pub pms: u8,
    pub feedback_history: [i16; 2],
    pub saved_o2: i16,
    pub accumulator: i16,
    pub published: i16,
}

impl Channel {
    pub const RESET: Self = Self {
        pitch: 0,
        special_pitch: 0,
        algorithm: 0,
        feedback: 0,
        pan: 3,
        ams: 0,
        pms: 0,
        feedback_history: [0; 2],
        saved_o2: 0,
        accumulator: 0,
        published: 0,
    };
}

pod_struct!(Channel {
    1 => pitch: u16,
    2 => special_pitch: u16,
    3 => algorithm: u8,
    4 => feedback: u8,
    5 => pan: u8,
    6 => ams: u8,
    7 => pms: u8,
    8 => feedback_history: [i16; 2],
    9 => saved_o2: i16,
    10 => accumulator: i16,
    11 => published: i16,
});

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[allow(clippy::struct_excessive_bools)] // Independent hardware latches.
pub struct Host {
    pub input: u16,
    pub address_strobe: bool,
    pub data_strobe: bool,
    pub address_high: bool,
    pub data_high: bool,
    pub selected: u16,
    pub armed: bool,
    pub pending: bool,
    pub payload: u8,
    pub status: u8,
    pub retention: u32,
    pub busy: bool,
    pub busy_latch: bool,
    pub busy_count: u8,
}

impl Host {
    pub const RESET: Self = Self {
        input: 0,
        address_strobe: false,
        data_strobe: false,
        address_high: false,
        data_high: false,
        selected: 0,
        armed: false,
        pending: false,
        payload: 0,
        status: 0,
        retention: 0,
        busy: false,
        busy_latch: false,
        busy_count: 0,
    };
}

pod_struct!(Host {
    1 => input: u16,
    2 => address_strobe: bool,
    3 => data_strobe: bool,
    4 => address_high: bool,
    5 => data_high: bool,
    6 => selected: u16,
    7 => armed: bool,
    8 => pending: bool,
    9 => payload: u8,
    10 => status: u8,
    11 => retention: u32,
    12 => busy: bool,
    13 => busy_latch: bool,
    14 => busy_count: u8,
});

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[allow(clippy::struct_excessive_bools)] // Independent hardware latches.
pub struct Timer {
    pub count: u16,
    pub preload: u16,
    pub running: bool,
    pub carry: bool,
    pub reload: bool,
    pub flag: bool,
}

impl Timer {
    pub const RESET: Self = Self {
        count: 0,
        preload: 0,
        running: false,
        carry: false,
        reload: false,
        flag: false,
    };
}

pod_struct!(Timer {
    1 => count: u16,
    2 => preload: u16,
    3 => running: bool,
    4 => carry: bool,
    5 => reload: bool,
    6 => flag: bool,
});

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct EnvelopeClock {
    pub timer: u16,
    pub carry: bool,
    pub quotient: u8,
    pub scan: u8,
    pub first: u8,
    pub rate_shift: u8,
    pub pattern: u8,
    pub base: u8,
    pub rate: u8,
    pub exponent: u8,
    pub instant: bool,
    pub tl: [u8; 2],
    pub sl: [u8; 2],
    pub am: u16,
    pub increment_indicator: bool,
}

impl EnvelopeClock {
    pub const RESET: Self = Self {
        timer: 0,
        carry: false,
        quotient: 0,
        scan: 0,
        first: 0,
        rate_shift: 0,
        pattern: 0,
        base: 0,
        rate: 0,
        exponent: 0,
        instant: false,
        tl: [0; 2],
        sl: [0; 2],
        am: 0,
        increment_indicator: false,
    };
}

pod_struct!(EnvelopeClock {
    1 => timer: u16,
    2 => carry: bool,
    3 => quotient: u8 => 0..3,
    4 => scan: u8,
    5 => first: u8,
    6 => rate_shift: u8,
    7 => pattern: u8 => 0..4,
    8 => base: u8,
    9 => rate: u8,
    10 => exponent: u8 => 0..5,
    11 => instant: bool,
    12 => tl: [u8; 2],
    13 => sl: [u8; 2],
    14 => am: u16,
    15 => increment_indicator: bool,
});

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Opn2State {
    pub slot: u8,
    pub remainder: u8,
    pub operators: [Operator; 24],
    pub channels: [Channel; 6],
    pub host: Host,
    pub timer_a: Timer,
    pub timer_b: Timer,
    pub eg: EnvelopeClock,
    pub test21: u8,
    pub test2c: u8,
    pub test_input: bool,
    pub lfo_reg: u8,
    pub q: u8,
    pub divider: u8,
    pub pm: u8,
    pub am: u8,
    pub timer_control: u8,
    pub b_divider: u8,
    pub csm_pulse: bool,
    pub key_write: u8,
    pub pitch_high: u8,
    pub special_high: u8,
    pub latched_pitch: u16,
    pub dac: u16,
    pub dac_enabled: bool,
    pub held: i16,
    pub pan: u8,
    pub diagnostic_channel: i16,
    pub phase_serial: u32,
    pub eg_serial: u16,
}

impl Opn2State {
    pub const RESET: Self = Self {
        slot: 0,
        remainder: 0,
        operators: [Operator::RESET; 24],
        channels: [Channel::RESET; 6],
        host: Host::RESET,
        timer_a: Timer::RESET,
        timer_b: Timer::RESET,
        eg: EnvelopeClock::RESET,
        test21: 0,
        test2c: 0,
        test_input: false,
        lfo_reg: 0,
        q: 0,
        divider: 0,
        pm: 0,
        am: 0,
        timer_control: 0,
        b_divider: 0,
        csm_pulse: false,
        key_write: 7,
        pitch_high: 0,
        special_high: 0,
        latched_pitch: 0,
        dac: 0,
        dac_enabled: false,
        held: 0,
        pan: 0,
        diagnostic_channel: 0,
        phase_serial: 0,
        eg_serial: 0,
    };
}

pod_struct!(Opn2State {
    1 => slot: u8 => 0..24,
    2 => remainder: u8 => 0..126,
    3 => operators: [Operator; 24],
    4 => channels: [Channel; 6],
    5 => host: Host,
    6 => timer_a: Timer,
    7 => timer_b: Timer,
    8 => eg: EnvelopeClock,
    9 => test21: u8,
    10 => test2c: u8,
    11 => test_input: bool,
    12 => lfo_reg: u8,
    13 => q: u8,
    14 => divider: u8,
    15 => pm: u8,
    16 => am: u8,
    17 => timer_control: u8,
    18 => b_divider: u8,
    19 => csm_pulse: bool,
    20 => key_write: u8,
    21 => pitch_high: u8,
    22 => special_high: u8,
    23 => latched_pitch: u16,
    24 => dac: u16,
    25 => dac_enabled: bool,
    26 => held: i16,
    27 => pan: u8,
    28 => diagnostic_channel: i16,
    29 => phase_serial: u32,
    30 => eg_serial: u16,
});

impl Opn2State {
    pub(crate) fn valid(&self) -> bool {
        self.slot < 24
            && u32::from(self.remainder) < crate::SLOT_TICKS
            && self.host.busy_count < 32
            && self.timer_a.count < 1024
            && self.timer_a.preload < 1024
            && self.timer_b.count < 256
            && self.timer_b.preload < 256
            && self.b_divider < 16
            && self.eg.timer < 4096
            && self.eg.quotient < 3
            && self.eg.scan < 13
            && self.eg.first <= 12
            && self.eg.rate_shift <= 12
            && self.eg.pattern < 4
            && self.eg.base <= 31
            && self.eg.rate < 64
            && self.eg.exponent <= 4
            && self.eg.am <= 126
            && self.eg.tl.iter().all(|&level| level <= 127)
            && self.eg.sl.iter().all(|&level| level <= 31)
            && self.latched_pitch < 0x4000
            && self.pitch_high < 64
            && self.special_high < 64
            && self.q < 128
            && self.am <= 126
            && self.pm < 32
            && self.dac < 512
            && (-256..256).contains(&self.held)
            && self.channels.iter().all(|ch| {
                ch.pitch < 0x4000
                    && ch.special_pitch < 0x4000
                    && ch.algorithm < 8
                    && ch.feedback < 8
                    && ch.ams < 4
                    && ch.pms < 8
                    && (-256..256).contains(&ch.accumulator)
                    && (-256..256).contains(&ch.published)
                    && ch
                        .feedback_history
                        .iter()
                        .all(|v| (-8192..8192).contains(v))
                    && (-8192..8192).contains(&ch.saved_o2)
            })
            && self.operators.iter().all(|op| {
                op.phase < 1 << 20
                    && op.increment < 1 << 20
                    && op.level <= 1023
                    && op.attenuation <= 1023
                    && op.sr <= 31
                    && op.tl <= 127
                    && (-8192..8192).contains(&op.result)
            })
    }
}
