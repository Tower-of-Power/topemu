// SPDX-License-Identifier: MPL-2.0
//! Connected EXT pins and UARTs, ADR-0015 and SMS system §5.3 (U-0444).
//!
//! Linked GG cable/UART model revision 1 (system §5.3). Citations refer to the numbered references in `crates/top-core/src/sms/mod.rs`.
//!
//! #### 5.3 Linked GG
//!
//! Number PCs in local register bit order. Wire A bits 0 through 6 to B bits
//! **2, 3, 0, 1, 5, 4, 6**, respectively. The same permutation applies in
//! reverse. PC4 TX thus reaches peer PC5 RX and PC6 is a shared wire. Only
//! pins cross the cable. Each console derives its own /NMI. Cable pinout and
//! 8N1 framing are single-source. Register directions, baud selectors and
//! the two-latch interrupt circuit are official. All latency, collision and
//! sampling rules below, including unverified flag and interrupt ties, have
//! unknown hardware confidence. They define deterministic
//! linked-model revision 1 under U-0444.
//! [Gear-to-Gear cable, Pinouts and Hardware](https://www.smspower.org/Development/GearToGearCable),
//! system §5.2 (Sega system control p. 13 and supplement B) in `crates/top-core/src/sms/io.rs`,
//! [U-0444]
//!
//! 1. At t, apply accepted pad inputs in order within each seat and pair events at their accepted cuts. Deliver the batch of
//!    cable levels scheduled for t. Both endpoints see that snapshot for
//!    input reads, falling-edge detection and any UART samples due at t.
//!    Preserve the existing local VDP/PSG ties. A CPU read samples the old
//!    UART registers before same-tick completions. A debugger peek has no
//!    read-to-clear effects.
//! 2. Collect both CPU strobes and UART deadlines. Apply each seat's register
//!    effects, then its due receive completion (a new byte survives a
//!    simultaneous read). On each wire resolve both *final* drivers together:
//!    undriven is high, any driven low wins, equal drives agree. Batch each
//!    changed resolved level for delivery at `t + GG_LINK_DELAY_MD_TICKS`.
//!    Initialize delivered and resolved levels high at cold boot. Revision 1
//!    sets `GG_LINK_DELAY_MD_TICKS = 1`. This delay is a scheduling
//!    convention. Swapping the internal traversal order cannot change a read.
//! 3. In parallel mode $02 selects input/output and $01 reads the delivered
//!    input or the local output latch. Use the same PC readback for the
//!    $DC/$DD aliases in §5.2. Serial TX overrides PC4 with its driven
//!    level (idle high), serial RX releases PC5 and reads the delivered
//!    pin. Preserve the underlying parallel latches across mode switches.
//! 4. Each endpoint frames and samples independently. Use a low start bit,
//!    eight data bits LSB first and one high stop. For a selected nominal
//!    baud b, use one revisioned table of nominal dividers and sample phases for all four selectors. Schedule half-bit n at origin + ceil(n × `ticks_per_second` /
//!    (2b)), using integer arithmetic. Start RX on a delivered falling edge,
//!    validate low at half-bit 1, sample data at 3,5,…,17 and stop at 19.
//!    A false start returns to idle. TX changes on whole-bit boundaries.
//!    Latch baud for a frame. Carry phase across contiguous TX frames at
//!    the same rate. Disabling TX aborts transmission and clears its queue.
//!    Disabling RX aborts the partial frame. Re-enabling RX waits for the
//!    next fall.
//! 5. Keep a TX holding byte and separate shifter. A $03 write always updates
//!    register readback. With TX enabled and a free holding slot it also queues
//!    that byte. Ignore enqueue while full. An idle enabled shifter takes a
//!    queued byte at the same tick after the strobe, clearing full and starting
//!    the frame. Disabled writes only affect readback. At stop-bit sample,
//!    replace the RX byte (including on overrun), set ready, and set error to
//!    the sampled stop-bit failure. Initialize RX readback to $FF. A consuming
//!    $04 read returns the latched byte and clears ready, error and the
//!    serial request. Every implementation inspected that models GG reception
//!    clears error on this read (`consensus`, not a hardware measurement):
//!    `ref: mame@f8e4e45:src/devices/machine/sega_md_ioport.cpp:440-456`,
//!    `ref: mister-sms@bb77fbd:rtl/io.vhd:345-349`,
//!    `ref: gearsystem@090621c:src/GameGearIOPorts.cpp:553-562`. The FC1004
//!    model of the related Mega Drive UART does the same for `RxData`
//!    (`crates/top-io/src/uart.rs`). Sega documents only the request release.
//!    A debugger peek clears nothing. The rule replaced `HACK-0014`
//!    (`docs/hacks/HACK-0014-gg-rx-error-clear.md`) and applies in strict
//!    execution too. $05 reads controls plus error/ready/full in bits 2/1/0.
//! 6. Apply Sega's inverted OR once per seat after all clears and sets.
//!    Disabling parallel NMI via $02.D7 resets its request (NINT). A
//!    disable→enable transition arms PC6 after the next complete Z80
//!    instruction following the enabling instruction. Accept a delivered
//!    high→low on a previously armed input, consume the arm, and hold the
//!    request until reset. A coincident disable takes precedence there.
//!    A receive completion with committed $05.D3 set asserts the serial
//!    request even on a simultaneous $04 read. Clearing D3 masks future
//!    sets; $04 releases the held request. Compare old and settled /NMI:
//!    only high→low advances the local edge ID. A held source masks a second
//!    edge, including a handoff between sources at the same tick. The CPU
//!    samples only edges committed *before* its sample tick (`ADR-0002 §3.6` (`docs/adr/0002-timebase-and-scheduling.md`)).
//!    Native Start retains its polled behaviour.
//!
//! [U-0444]: archived source

use super::TICK_RATE;
use top_bus::{HackId, Received};
use top_state::{pod_enum, pod_struct};

/// Connected cable and UART model revision, for the pair manifest.
pub const GG_LINK_MODEL_REVISION: u16 = 1;
/// Propagation in Md ticks for cable model revision 1.
pub const GG_LINK_DELAY_MD_TICKS: u64 = 1;

const PINS: u8 = 0x7f;
const PC6: u8 = 0x40;
const RX: u8 = 0x20;
const TX: u8 = 0x10;
const SERIAL_NMI: u8 = 0x08;
const PARALLEL_NINT: u8 = 0x80;
const SERIAL_CONTROL: u8 = 0xf8;

const TIMING: UartTiming = UartTiming {
    half_bits_per_second: [9_600, 4_800, 2_400, 600],
    rx_samples: [1, 3, 5, 7, 9, 11, 13, 15, 17, 19],
    tx_half_bits_per_step: 2,
    tx_stop: 9,
};

struct UartTiming {
    half_bits_per_second: [u16; 4],
    rx_samples: [u8; 10],
    tx_half_bits_per_step: u64,
    tx_stop: u8,
}

fn divider(rate: u8) -> u64 {
    u64::from(TIMING.half_bits_per_second[usize::from(rate)])
}

/// Policies for a consuming RX data read with framing error set. The clear is
/// the documented rule (system §5.3 rule 5), so no policy is a hypothesis.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum GgRxErrorClear {
    /// Clear the flag with ready and the serial request.
    Clear,
    /// Comparison policy, never a default: keep the flag until another frame
    /// completes or the board resets.
    Retain,
    /// Reserved serialized value. Acts as `Clear`.
    Strict,
}
pod_enum!(GgRxErrorClear: u8 { Clear = 0, Retain = 1, Strict = 2 });

/// Provisional EXT behavior selected for the pair.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GgLinkOptions {
    /// Enable the revision 1 hypothesis for both seats. Strict mode
    /// stops at the first connected EXT access that uses it.
    pub cable_model: bool,
    /// Framing error policy of a consuming $04 read. It never stops strict
    /// execution.
    pub rx_error_clear: GgRxErrorClear,
}
pod_struct!(GgLinkOptions { 1 => cable_model: bool, 2 => rx_error_clear: GgRxErrorClear });

impl GgLinkOptions {
    pub const DEFAULT: Self = Self {
        cable_model: true,
        rx_error_clear: GgRxErrorClear::Clear,
    };
    pub const STRICT: Self = Self {
        cable_model: false,
        rx_error_clear: GgRxErrorClear::Strict,
    };
}

// B pins in local order from A pins in local order, and vice versa.
fn cross(pins: u8) -> u8 {
    (pins & 0x03) << 2 | (pins & 0x0c) >> 2 | (pins & TX) << 1 | (pins & RX) >> 1 | (pins & PC6)
}

// The exact next TX boundary is floor + fraction / divider. Scheduling at
// ceil preserves the phase through arbitrarily many contiguous frames.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct TxFrame {
    floor: u64,
    fraction: u16,
    rate: u8,
    bit: u8,
    byte: u8,
}
pod_struct!(TxFrame {
    1 => floor: u64, 2 => fraction: u16, 3 => rate: u8 => 0..4,
    4 => bit: u8 => 0..10, 5 => byte: u8,
});

impl TxFrame {
    fn deadline(self) -> u64 {
        self.floor.saturating_add(u64::from(self.fraction != 0))
    }

    fn advance(&mut self) {
        let sum = TIMING.tx_half_bits_per_step * TICK_RATE + u64::from(self.fraction);
        let divisor = divider(self.rate);
        self.floor = self.floor.saturating_add(sum / divisor);
        self.fraction = u16::try_from(sum % divisor).expect("UART divisor fits u16");
    }

    fn high(self) -> bool {
        match self.bit {
            0 => false,
            stop if stop == TIMING.tx_stop => true,
            bit => self.byte & (1 << (bit - 1)) != 0,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct RxFrame {
    origin: u64,
    rate: u8,
    sample: u8,
    byte: u8,
}
pod_struct!(RxFrame {
    1 => origin: u64, 2 => rate: u8 => 0..4, 3 => sample: u8 => 0..10, 4 => byte: u8,
});

impl RxFrame {
    fn deadline(self) -> u64 {
        let half_bit = u64::from(TIMING.rx_samples[usize::from(self.sample)]);
        self.origin
            .saturating_add((half_bit * TICK_RATE).div_ceil(divider(self.rate)))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
enum Arm {
    Disarmed,
    EnablingInstruction,
    FollowingInstruction,
    Armed,
}
pod_enum!(Arm: u8 {
    Disarmed = 0, EnablingInstruction = 1, FollowingInstruction = 2, Armed = 3,
});

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools)] // Independent status, request and reporting latches.
pub struct Endpoint {
    parallel: u8,
    direction: u8,
    tx_data: u8,
    control: u8,
    holding: Option<u8>,
    tx: Option<TxFrame>,
    rx: Option<RxFrame>,
    rx_data: u8,
    ready: bool,
    error: bool,
    arm: Arm,
    arm_at: Option<u64>,
    parallel_request: bool,
    serial_request: bool,
    // Received uses logical assertion (1 for physical /NMI low).
    pub nmi: Received,
    used_model: bool,
    // Retained so existing states keep their bytes. Not a hypothesis report.
    used_error_clear: bool,
}
pod_struct!(Endpoint {
    1 => parallel: u8 => 0..128, 2 => direction: u8, 3 => tx_data: u8, 4 => control: u8,
    5 => holding: Option<u8>, 6 => tx: Option<TxFrame>, 7 => rx: Option<RxFrame>,
    8 => rx_data: u8, 9 => ready: bool, 10 => error: bool, 11 => arm: Arm,
    12 => parallel_request: bool, 13 => serial_request: bool, 14 => nmi: Received,
    15 => used_model: bool, 16 => used_error_clear: bool, 17 => arm_at: Option<u64>,
});

impl Endpoint {
    const fn new() -> Self {
        Self {
            parallel: PINS,
            direction: 0xff,
            tx_data: 0,
            control: 0,
            holding: None,
            tx: None,
            rx: None,
            rx_data: 0xff,
            ready: false,
            error: false,
            arm: Arm::Disarmed,
            arm_at: None,
            parallel_request: false,
            serial_request: false,
            nmi: Received {
                level: 0,
                since: 0,
                edge_id: 0,
            },
            used_model: false,
            used_error_clear: false,
        }
    }

    fn rate(&self) -> u8 {
        self.control >> 6
    }

    fn tx_high(&self) -> bool {
        self.tx.is_none_or(TxFrame::high)
    }

    fn inputs(&self) -> u8 {
        ((self.direction | (self.control & RX)) & !(self.control & TX)) & PINS
    }

    fn outputs(&self) -> u8 {
        if self.control & TX != 0 {
            (self.parallel & !TX) | (u8::from(self.tx_high()) << 4)
        } else {
            self.parallel
        }
    }

    fn pins(&self, delivered: u8) -> u8 {
        let inputs = self.inputs();
        (delivered & inputs) | (self.outputs() & !inputs)
    }

    fn released_or_high(&self) -> u8 {
        self.inputs() | self.outputs()
    }

    /// # Panics
    /// Panics if `port` is not in `1..=5`.
    #[must_use]
    pub fn peek(&self, port: u8, delivered: u8) -> u8 {
        match port {
            1 => self.pins(delivered),
            2 => self.direction,
            3 => self.tx_data,
            4 => self.rx_data,
            5 => {
                self.control
                    | (u8::from(self.error) << 2)
                    | (u8::from(self.ready) << 1)
                    | u8::from(self.holding.is_some())
            }
            _ => unreachable!("linked EXT port"),
        }
    }

    #[must_use]
    pub fn pad(&self, odd: bool, local: u8, delivered: u8) -> u8 {
        let pins = self.pins(delivered);
        if odd {
            0x70 | (pins & PC6) << 1 | (pins & 0x3c) >> 2
        } else {
            (local & 0x3f) | (pins & 3) << 6
        }
    }

    /// Apply the side effects of a CPU read of port $04.
    pub fn consume_rx(&mut self, policy: GgRxErrorClear) {
        self.ready = false;
        self.serial_request = false;
        if self.error && policy != GgRxErrorClear::Retain {
            self.error = false;
            self.used_error_clear = true;
        }
    }

    pub fn activate_model(&mut self) -> bool {
        !core::mem::replace(&mut self.used_model, true)
    }

    #[must_use]
    pub fn hack_used(&self, id: HackId) -> bool {
        match id {
            HackId::GgLinkModel => self.used_model,
            _ => false,
        }
    }

    pub fn write(&mut self, port: u8, value: u8) {
        match port {
            1 => self.parallel = value & PINS,
            2 => {
                if value & PARALLEL_NINT != 0 {
                    self.parallel_request = false;
                    self.arm = Arm::Disarmed;
                    self.arm_at = None;
                } else if self.direction & PARALLEL_NINT != 0 {
                    self.arm = Arm::EnablingInstruction;
                }
                self.direction = value;
            }
            3 => {
                self.tx_data = value;
                if self.control & TX != 0 && self.holding.is_none() {
                    self.holding = Some(value);
                }
            }
            5 => {
                self.control = value & SERIAL_CONTROL;
                if value & TX == 0 {
                    self.tx = None;
                    self.holding = None;
                }
                if value & RX == 0 {
                    self.rx = None;
                }
            }
            _ => (), // RX buffer is read-only.
        }
    }

    pub fn instruction_retired(&mut self, at: u64) {
        match self.arm {
            Arm::EnablingInstruction => self.arm = Arm::FollowingInstruction,
            // Some Z80 instructions commit before the boundary they announce.
            Arm::FollowingInstruction if self.arm_at.is_none() => self.arm_at = Some(at),
            _ => (),
        }
    }

    fn deadline(&self) -> u64 {
        self.tx
            .map_or(u64::MAX, TxFrame::deadline)
            .min(self.rx.map_or(u64::MAX, RxFrame::deadline))
            .min(self.arm_at.unwrap_or(u64::MAX))
    }

    fn on_delivery(&mut self, falling: u8, at: u64) -> bool {
        if falling & RX != 0 && self.control & RX != 0 && self.rx.is_none() {
            self.rx = Some(RxFrame {
                origin: at,
                rate: self.rate(),
                ..RxFrame::default()
            });
        }
        falling & PC6 != 0 && self.direction & PC6 != 0 && self.arm == Arm::Armed
    }

    fn finish_tick(&mut self, at: u64, delivered: u8, pc6_fell_armed: bool) {
        if pc6_fell_armed && self.direction & PARALLEL_NINT == 0 {
            self.arm = Arm::Disarmed;
            self.parallel_request = true;
        }
        if self.arm_at == Some(at) {
            self.arm = Arm::Armed;
            self.arm_at = None;
        }
        self.advance_tx(at);
        self.sample_rx(at, delivered);
        let level = u8::from(self.parallel_request || self.serial_request);
        if level != self.nmi.level {
            self.nmi.level = level;
            self.nmi.since = at;
            self.nmi.edge_id = self.nmi.edge_id.saturating_add(u64::from(level));
        }
    }

    fn advance_tx(&mut self, at: u64) {
        let previous = self.tx;
        if let Some(frame) = &mut self.tx {
            if frame.deadline() != at {
                return;
            }
            if frame.bit < TIMING.tx_stop {
                frame.bit += 1;
                frame.advance();
                return;
            }
            self.tx = None;
        }
        if let Some(byte) = self.holding.take() {
            let rate = self.rate();
            let mut frame = previous
                .filter(|frame| frame.rate == rate)
                .unwrap_or(TxFrame {
                    floor: at,
                    rate,
                    ..TxFrame::default()
                });
            frame.bit = 0;
            frame.byte = byte;
            frame.advance();
            self.tx = Some(frame);
        }
    }

    fn sample_rx(&mut self, at: u64, delivered: u8) {
        let Some(frame) = &mut self.rx else { return };
        if frame.deadline() != at {
            return;
        }
        let high = delivered & RX != 0;
        match frame.sample {
            0 if high => self.rx = None,
            stop if usize::from(stop) == TIMING.rx_samples.len() - 1 => {
                self.rx_data = frame.byte;
                self.ready = true;
                self.error = !high;
                if self.control & SERIAL_NMI != 0 {
                    self.serial_request = true;
                }
                self.rx = None;
            }
            sample => {
                if sample != 0 && high {
                    frame.byte |= 1 << (sample - 1);
                }
                frame.sample += 1;
            }
        }
    }

    fn valid(&self, origin: u64) -> bool {
        self.control == (self.control & SERIAL_CONTROL)
            && self.nmi.level == u8::from(self.parallel_request || self.serial_request)
            && (self.nmi.level == 0 || self.nmi.edge_id != 0)
            && (self.nmi.edge_id == 0 || self.nmi.since >= origin)
            && (self.direction & PARALLEL_NINT == 0
                || (self.arm == Arm::Disarmed && !self.parallel_request))
            && (!self.parallel_request || self.arm == Arm::Disarmed)
            && self
                .arm_at
                .is_none_or(|at| self.arm == Arm::FollowingInstruction && at >= origin)
            && self.tx.is_none_or(|frame| {
                self.control & TX != 0
                    && frame.floor >= origin
                    && u64::from(frame.fraction) < divider(frame.rate)
            })
            && (self.holding.is_none() || self.tx.is_some())
            && self
                .rx
                .is_none_or(|frame| self.control & RX != 0 && frame.origin >= origin)
    }
}

const _: () = assert!(GG_LINK_DELAY_MD_TICKS == 1);

/// A single pending batch suffices with the one-tick propagation of v1.
/// Both cable level masks use seat A's wire numbering.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cable {
    pub endpoints: [Endpoint; 2],
    pub options: GgLinkOptions,
    resolved: u8,
    delivered: u8,
    delivery_at: Option<u64>,
}
pod_struct!(Cable {
    1 => endpoints: [Endpoint; 2], 2 => options: GgLinkOptions,
    3 => resolved: u8 => 0..128, 4 => delivered: u8 => 0..128, 5 => delivery_at: Option<u64>,
});

impl Cable {
    #[must_use]
    pub const fn new(options: GgLinkOptions) -> Self {
        Self {
            endpoints: [Endpoint::new(); 2],
            options,
            resolved: PINS,
            delivered: PINS,
            delivery_at: None,
        }
    }

    #[must_use]
    pub fn deadline(&self) -> u64 {
        self.delivery_at
            .unwrap_or(u64::MAX)
            .min(self.endpoints[0].deadline())
            .min(self.endpoints[1].deadline())
    }

    #[must_use]
    pub fn levels(&self) -> [u8; 2] {
        [self.delivered, cross(self.delivered)]
    }

    pub fn deliver(&mut self, at: u64) -> [bool; 2] {
        if self.delivery_at != Some(at) {
            return [false; 2];
        }
        self.delivery_at = None;
        let falling = self.delivered & !self.resolved;
        self.delivered = self.resolved;
        [
            self.endpoints[0].on_delivery(falling, at),
            self.endpoints[1].on_delivery(cross(falling), at),
        ]
    }

    pub fn finish_tick(&mut self, at: u64, levels: [u8; 2], pc6_fell: [bool; 2]) {
        for ((endpoint, delivered), fell) in self.endpoints.iter_mut().zip(levels).zip(pc6_fell) {
            endpoint.finish_tick(at, delivered, fell);
        }
        let resolved = self.resolve();
        if resolved != self.resolved {
            debug_assert!(self.delivery_at.is_none());
            self.resolved = resolved;
            self.delivery_at = Some(at.saturating_add(GG_LINK_DELAY_MD_TICKS));
        }
    }

    fn resolve(&self) -> u8 {
        self.endpoints[0].released_or_high() & cross(self.endpoints[1].released_or_high())
    }

    #[must_use]
    pub fn valid(&self, options: GgLinkOptions, origin: u64) -> bool {
        self.options == options
            && self
                .endpoints
                .into_iter()
                .all(|endpoint| endpoint.valid(origin))
            && self.resolved == self.resolve()
            && (self.delivery_at.is_some() == (self.resolved != self.delivered))
            && self.delivery_at.is_none_or(|at| at > origin)
    }

    #[must_use]
    pub fn valid_at_cut(&self, cut: u64) -> bool {
        self.deadline() >= cut
            // A transition from a processed tick can only be one tick ahead.
            && self.delivery_at.is_none_or(|at| at == cut)
            && self
                .endpoints
                .iter()
                .all(|endpoint| endpoint.nmi.edge_id == 0 || endpoint.nmi.since < cut)
    }
}

#[cfg(test)]
mod tests;
