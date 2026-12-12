// SPDX-License-Identifier: MPL-2.0
//! Mega Drive parallel I/O, UART and controller port devices.
//!
//! Behavior source: docs/specs/md/io.md, with bus lane handling from bus.md.
//! Composition owns event acceptance/replay, VDP beam generation, /HL
//! reception and CPU interrupt presentation. All times here are MD ticks.
#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

mod gun;
mod keyboard;
mod nibble;
mod pad;
mod peripheral;
mod port;
mod uart;
mod xband;

mod event;
pub use event::InputRecord;
pub use pad::buttons;
pub use peripheral::{sms_pad_pins, sms_paddle_pins};

use nibble::{Pins, TapSlot};
use peripheral::PeripheralV1;
use port::{History, Port};
use top_bus::{CycleKind, CycleReq, CycleStatus, Device, LineId, LineSink, Response, Size, Target};
use top_state::{MemBlock, StateError, Stateful, file, pod_enum, pod_struct};
use top_time::{DomainId, Time};

const TH: u8 = 0x40;
const TR: u8 = 0x20;
const TL: u8 = 0x10;
const NEVER: u64 = u64::MAX;

fn deadline(at: u64, after: u32) -> u64 {
    at.saturating_add(u64::from(after))
}

/// Board identity straps. Disk detect is a separate line initialized here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Identity {
    pub overseas: bool,
    pub pal: bool,
    pub revision: u8,
    pub disk_present: bool,
}

impl Identity {
    #[must_use]
    pub const fn version(self, disk_present: bool) -> u8 {
        (self.overseas as u8) << 7
            | (self.pal as u8) << 6
            | (!disk_present as u8) << 5
            | self.revision & 15
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TimeoutOrigin {
    FirstRise,
    EveryRise,
    EveryEdge,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PadTiming {
    pub origin: TimeoutOrigin,
    pub timeout: u32,
    pub mux: u32,
    /// Additional delay for a low TH released to an input, as seen by a pad.
    pub released_th: u32,
    /// Whether a floating TH rise clocks the six-button counter and timeout.
    pub count_released_th: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GunTiming {
    pub transport: u32,
    pub width: u32,
    pub short_reset: u32,
    pub long_reset: u32,
    /// Number of scanlines before the pointer that can stimulate the Menacer.
    pub menacer_lead: u16,
}

/// io.md mouse timing comparator: the `BlastEm` delays for the eight TR
/// requests, in MD ticks (`single-source`).
pub const MOUSE_ACK_BLASTEM: [u32; 8] = [2352, 2520, 2016, 2772, 2184, 2016, 2352, 2016];

/// All delays are MD ticks. Board and accessory timing choices belong in
/// the composition's deterministic identity (ADR-0002 §8).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Config {
    pub identity: Identity,
    pub hl: LineId,
    /// Optional seven-bit resolved port line sets, including UART TL/TR.
    pub port_lines: [Option<LineId>; 3],
    /// Floating low-to-high propagation for each port and each pin (D0–TH).
    pub pullup: [[u32; 7]; 3],
    pub pad: PadTiming,
    pub gun: GunTiming,
    /// Mouse TL acknowledgment delay for each of the eight TR requests after
    /// selection. A provenance-tagged profile ([`MOUSE_ACK_BLASTEM`]); the
    /// hardware first acknowledgment is much slower (io.md, U-0013).
    pub mouse_ack: [u32; 8],
    pub tap_start: u32,
    pub tap_ack: u32,
    pub tap_end: u32,
    pub nibble_ready: u32,
    pub keyboard_ack: u32,
    pub ps2_half: u32,
    /// Origin of the free-running transmit bit clocks.
    pub uart_phase: u64,
    /// Board-provided grant-to-strobe-release delay for the Target adapter.
    pub effect_ticks: u32,
}

macro_rules! accessories {
    ($($kind:ident = $id:literal),+ $(,)?) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        #[repr(u8)]
        pub enum Accessory {
            $($kind = $id,)+
            XbandKeyboard = 13,
        }

        pod_enum!(Accessory: u8 { $($kind = $id,)+ XbandKeyboard = 13 });

        #[derive(Clone, Copy)]
        #[repr(u8)]
        pub(crate) enum AccessoryV1 {
            $($kind = $id,)+
        }

        pod_enum!(AccessoryV1: u8 { $($kind = $id,)+ });

        impl From<AccessoryV1> for Accessory {
            fn from(kind: AccessoryV1) -> Self {
                match kind {
                    $(AccessoryV1::$kind => Self::$kind,)+
                }
            }
        }
    };
}

accessories! {
    Empty = 0, Pad3 = 1, Pad6 = 2, SmsPad = 3, SegaMouse = 4, MegaMouse = 5,
    TeamPlayer = 6, SaturnKeyboard = 7, Ps2Low = 8, Ps2High = 9, TenKey = 10,
    Menacer = 11, Justifier = 12,
}

impl Accessory {
    #[must_use]
    pub const fn is_pad(self) -> bool {
        matches!(self, Self::Pad3 | Self::Pad6 | Self::SmsPad)
    }

    /// Whether this accessory is supported on the specified MD socket.
    #[must_use]
    pub const fn supports_port(self, port: PortId) -> bool {
        !matches!(self, Self::XbandKeyboard) || matches!(port, PortId::Two)
    }

    /// Ready-to-accept units in a freshly attached keyboard.
    #[must_use]
    pub const fn initial_keyboard_capacity(self) -> usize {
        match self {
            Self::SaturnKeyboard | Self::Ps2Low | Self::Ps2High => 16,
            Self::XbandKeyboard => xband::KEY_SLOTS,
            _ => 0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Socket {
    Empty = 0,
    Pad3 = 1,
    Pad6 = 2,
    SegaMouse = 3,
    MegaMouse = 4,
}

pod_enum!(Socket: u8 { Empty = 0, Pad3 = 1, Pad6 = 2, SegaMouse = 3, MegaMouse = 4 });

impl Socket {
    const fn is_pad(self) -> bool {
        matches!(self, Self::Pad3 | Self::Pad6)
    }

    const fn is_mouse(self) -> bool {
        matches!(self, Self::SegaMouse | Self::MegaMouse)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Attachment {
    pub kind: Accessory,
    /// Inputs present during port power-on, including wired pad Mode.
    pub held: u16,
    /// Team Player socket attachments and their power-on pad inputs.
    pub sockets: [Socket; 4],
    pub socket_held: [u16; 4],
}

impl Attachment {
    #[must_use]
    pub const fn single(kind: Accessory, held: u16) -> Self {
        Self {
            kind,
            held,
            sockets: [Socket::Empty; 4],
            socket_held: [0; 4],
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum PortId {
    #[default]
    One,
    Two,
    Ext,
}

pod_enum!(PortId: u8 { One = 0, Two = 1, Ext = 2 });

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GunInput {
    pub x: u16,
    pub y: u16,
    pub offscreen: bool,
    /// Menacer low nibble: Start/C/A/B. Justifier low two bits:
    /// Start/trigger. In both cases a set host bit means pressed.
    pub buttons: u8,
}

/// Payloads delivered at their accepted ADR-0002 event time. The
/// composition records accepted events, including attachment and line
/// changes, through its ADR-0005 gate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    Attach(Attachment),
    ExternalLines {
        mask: u8,
        high: u8,
    },
    /// A decoded UART receive completion. Wire sampling is a separate
    /// concern until U-0171 resolves the receive clock and framing behavior.
    Receive {
        data: u8,
        error: bool,
    },
    /// Pressed buttons as [`buttons`] bits. On a Master System pad
    /// `buttons::B` is button 1 (D4) and `buttons::C` button 2 (D5).
    Pad(u16),
    TapPad {
        socket: u8,
        pressed: u16,
    },
    /// Relative motion, +X right and +Y up (io.md). `buttons` bits 0–3 are
    /// left, right, middle, Start; the Sega Mouse keeps only left and right.
    Mouse {
        socket: u8,
        dx: i32,
        dy: i32,
        buttons: u8,
    },
    SaturnKey {
        code: u8,
        down: bool,
    },
    /// LED state, 1 = on: bit 2 Caps Lock, bit 1 Num Lock, bit 0 Scroll Lock.
    SaturnLeds(u8),
    Ps2Byte(u8),
    /// A complete AT Set 2 make or break sequence, padded with zero bytes.
    XbandKey([u8; 8]),
    TenKey([u8; 10]),
    EaAttach {
        sockets: Option<[Socket; 4]>,
        held: [u16; 4],
    },
    EaPad {
        socket: u8,
        pressed: u16,
    },
    DiskDetect(bool),
    /// A converter-mounted Pause switch, consumed by the MD/PBC host.
    ConverterPause(bool),
    Gun {
        secondary: bool,
        input: GunInput,
    },
}

#[derive(Clone, Copy)]
struct EaTap {
    enabled: bool,
    slots: [TapSlot; 4],
    th: bool,
}

pod_struct!(EaTap { 1 => enabled: bool, 2 => slots: [TapSlot; 4], 3 => th: bool });

impl EaTap {
    fn power(enabled: bool, sockets: [Socket; 4], held: [u16; 4]) -> Self {
        Self {
            enabled,
            slots: core::array::from_fn(|i| TapSlot::power(sockets[i], held[i])),
            th: true,
        }
    }

    fn advance_th(&mut self, high: bool, floating: bool, at: u64, timing: PadTiming) {
        if self.th != high {
            self.th = high;
            for slot in &mut self.slots {
                slot.pad.th(high, floating, at, timing);
            }
        }
    }

    fn pins(&self, selector: Pins) -> Pins {
        if selector.mask != 0x7f {
            return Pins::OPEN;
        }
        match selector.high {
            0x0c | 0x1c | 0x2c | 0x3c => {
                let slot = self.slots[usize::from(selector.high >> 4)];
                if slot.kind.is_pad() {
                    Pins::new(0x3f, slot.pad.parallel())
                } else {
                    Pins::OPEN
                }
            }
            0x7c => Pins::new(0x3f, 0x3c),
            _ => Pins::OPEN,
        }
    }
}

macro_rules! io_payload {
    ($visibility:vis $name:ident, $port:ty) => {
        #[derive(Clone, Copy)]
        $visibility struct $name {
            reached: u64,
            ports: [$port; 3],
            ea: EaTap,
            disk_present: bool,
            hl: bool,
            registers: [History; 16],
        }

        pod_struct!($name {
            1 => reached: u64, 2 => ports: [$port; 3], 3 => ea: EaTap,
            4 => disk_present: bool, 5 => hl: bool, 6 => registers: [History; 16],
        });
    };
}

io_payload!(pub IoState, Port);
io_payload!(IoStateV1, Port<PeripheralV1>);

/// Passive MD device. Advance exclusively to an edge before sampling or
/// delivering changes at that edge. The MD composition routes /HL to the
/// VDP as an active-low line, with no direct CPU interrupt side effect.
pub struct Io {
    cfg: Config,
    state: IoState,
}

impl Io {
    /// Matrix baseline: CM's observed pre-TMSS register reset values.
    #[must_use]
    pub fn power_on(cfg: Config, at: u64) -> Self {
        let at = at.min(NEVER - 1);
        let mut state = IoState {
            reached: at,
            ports: core::array::from_fn(|_| Port::power(at, &cfg)),
            ea: EaTap::power(false, [Socket::Empty; 4], [0; 4]),
            disk_present: cfg.identity.disk_present,
            hl: true,
            registers: [History::new(0, at); 16],
        };
        state.registers = state.values(&cfg).map(|value| History::new(value, at));
        Self { cfg, state }
    }

    #[must_use]
    pub const fn snapshot(&self) -> IoState {
        self.state
    }

    /// Emulator reset policy for the unresolved lock reset behavior (U-0172).
    pub fn reset_keyboard_locks(&mut self) {
        for port in &mut self.state.ports {
            port.peripheral.saturn.reset_locks();
        }
    }

    /// Free make/break slots on a directly attached Saturn or XBAND keyboard,
    /// or free bytes on a PS/2 adapter.
    #[must_use]
    pub fn keyboard_capacity(&self, port: PortId) -> usize {
        let device = &self.state.ports[port as usize].peripheral;
        if device.kind == Accessory::SaturnKeyboard {
            device.saturn.capacity()
        } else if matches!(device.kind, Accessory::Ps2Low | Accessory::Ps2High) {
            device.ps2.capacity()
        } else if device.kind == Accessory::XbandKeyboard {
            device.xband.capacity()
        } else {
            0
        }
    }

    /// Guest-controlled Caps Lock indicator on the XBAND keyboard.
    #[must_use]
    pub fn xband_caps_led(&self) -> Option<bool> {
        let device = &self.state.ports[PortId::Two as usize].peripheral;
        (device.kind == Accessory::XbandKeyboard).then(|| device.xband.caps_led())
    }

    /// Buttons held on the directly attached pad, without advancing I/O.
    #[must_use]
    pub fn pad_buttons(&self, port: PortId) -> Option<u16> {
        let peripheral = &self.state.ports[port as usize].peripheral;
        peripheral.kind.is_pad().then_some(peripheral.pad.pressed)
    }

    /// Deliver a host event already accepted by the composition. Returns
    /// false for a past event, an incompatible attachment, or a full queue.
    /// A full Saturn FIFO drops only the packet event: current held keys and
    /// lock levels still follow the input, independently of packet retention.
    pub fn event(
        &mut self,
        port: PortId,
        event: Event,
        at: u64,
        out: &mut (impl LineSink + ?Sized),
    ) -> bool {
        if !self.reach(at, out) {
            return false;
        }
        let accepted = match event {
            Event::Attach(a) if !a.kind.supports_port(port) => false,
            Event::EaAttach { sockets, held } => {
                self.state.ea = EaTap::power(
                    sockets.is_some(),
                    sockets.unwrap_or([Socket::Empty; 4]),
                    held,
                );
                true
            }
            Event::EaPad { socket, pressed } => {
                let ea = &mut self.state.ea;
                let Some(slot) = ea.slots.get_mut(usize::from(socket)) else {
                    return false;
                };
                if !ea.enabled || !slot.kind.is_pad() {
                    return false;
                }
                slot.pad.pressed = pressed;
                true
            }
            Event::DiskDetect(present) => {
                self.state.disk_present = present;
                true
            }
            _ => self.state.ports[port as usize].event(event, at, &self.cfg),
        };
        if accepted {
            self.sync(at, out, false);
        }
        accepted
    }

    /// Sample the fitted PBC sockets in SMS pad-group order (ADR-0015).
    #[must_use]
    pub fn pbc_pad_group(&self, odd: bool) -> u8 {
        let [a, b, _] = &self.state.ports;
        let a = a.pbc_pins();
        let b = b.pbc_pins();
        if odd {
            // CONT is wired low on MD and there is no SMS Reset switch.
            (b & TH) << 1 | (a & TH) | 0x10 | (b >> 2) & 0x0f
        } else {
            (b & 3) << 6 | a & 0x3f
        }
    }

    /// Drive both PBC sockets at the same strobe. Returns whether TH rose.
    pub fn write_pbc_control(
        &mut self,
        value: u8,
        at: u64,
        out: &mut (impl LineSink + ?Sized),
    ) -> bool {
        if !self.reach(at, out) {
            return false;
        }
        let before = self.pbc_pad_group(true);
        self.state.ports[0].pbc_control(value);
        self.state.ports[1].pbc_control(value >> 2);
        self.sync(at, out, false);
        self.pbc_pad_group(true) & !before & 0xc0 != 0
    }

    #[must_use]
    pub const fn ea_connected(&self) -> bool {
        self.state.ea.enabled
    }

    /// The accessory physically attached to a port.
    #[must_use]
    pub fn accessory(&self, port: PortId) -> Accessory {
        self.state.ports[port as usize].peripheral.kind
    }

    /// Whether any port has an optical accessory attached.
    #[must_use]
    pub fn has_light_gun(&self) -> bool {
        self.state
            .ports
            .iter()
            .any(|p| matches!(p.peripheral.kind, Accessory::Menacer | Accessory::Justifier))
    }

    /// Eligible horizontal coordinates on this raster line, one per receptive gun.
    /// Re-query after host input, console commands or an optical detection.
    pub fn gun_targets(&self, y: u16) -> impl Iterator<Item = u16> + '_ {
        self.state
            .ports
            .iter()
            .filter_map(move |p| p.peripheral.gun_target(y, self.cfg.gun))
    }

    /// Deliver an active raster dot at its MD tick.
    pub fn beam(&mut self, x: u16, y: u16, at: u64, out: &mut (impl LineSink + ?Sized)) {
        if self.reach(at, out) {
            for port in &mut self.state.ports {
                port.peripheral.beam(x, y, at, &self.cfg);
            }
        }
    }

    /// Apply a bus effect with the composition's concrete line sink.
    pub fn change_with_lines(
        &mut self,
        req: &CycleReq,
        effect: Time,
        out: &mut (impl LineSink + ?Sized),
    ) {
        let Some(index) = register(req) else { return };
        if effect.domain != DomainId::Md || !self.reach(effect.edge, out) {
            return;
        }
        let at = effect.edge;
        if req.kind.is_write() {
            if !req.strobes().1 {
                return;
            }
            let [byte, ..] = req.data.to_le_bytes();
            match index {
                1..=3 => self.state.ports[index - 1].data = byte,
                4..=6 => self.state.ports[index - 4].control = byte,
                7..=15 => {
                    let uart = &mut self.state.ports[(index - 7) / 3].uart;
                    match (index - 7) % 3 {
                        0 => uart.write(byte, at, self.cfg.identity.pal, self.cfg.uart_phase),
                        1 => return,
                        _ => uart.configure(byte, at, self.cfg.identity.pal, self.cfg.uart_phase),
                    }
                }
                _ => return,
            }
        } else if matches!(index, 8 | 11 | 14) {
            self.state.ports[(index - 8) / 3].uart.read_effect();
        } else {
            return;
        }
        self.sync(at, out, false);
    }

    /// Advance scheduled I/O edges with the same statically selected sink.
    pub fn advance_with_lines(&mut self, to: Time, out: &mut (impl LineSink + ?Sized)) {
        if to.domain != DomainId::Md || to.edge < self.state.reached {
            return;
        }
        let mut at = self.state.next();
        while at < to.edge {
            for port in &mut self.state.ports {
                port.tick(at, &self.cfg);
            }
            for slot in &mut self.state.ea.slots {
                slot.pad.tick(at);
            }
            self.sync(at, out, true);
            at = self.state.next();
        }
        self.state.reached = to.edge.min(NEVER - 1);
    }

    fn reach(&mut self, at: u64, out: &mut (impl LineSink + ?Sized)) -> bool {
        if at < self.state.reached || at == NEVER {
            return false;
        }
        self.advance_with_lines(Time::md(at), out);
        true
    }

    fn sync(&mut self, at: u64, out: &mut (impl LineSink + ?Sized), apply_due: bool) {
        let ea = &mut self.state.ea;
        let [one, two, ext] = &mut self.state.ports;
        for port in [&mut *one, &mut *two, &mut *ext] {
            port.command(at, &self.cfg, apply_due);
        }
        if ea.enabled {
            ea.advance_th(one.command_th(), one.th_floating(), at, self.cfg.pad);
        }
        let ea_pins = ea.enabled.then(|| ea.pins(two.console()));
        for (port, override_pins, pullup) in [
            (one, ea_pins, self.cfg.pullup[0]),
            (two, ea.enabled.then_some(Pins::OPEN), self.cfg.pullup[1]),
            (ext, None, self.cfg.pullup[2]),
        ] {
            port.resolve(override_pins, pullup, at);
        }
        let hl = !self.state.ports.iter().any(Port::interrupt);
        if hl != self.state.hl {
            self.state.hl = hl;
            out.drive(self.cfg.hl, u8::from(hl), Time::md(at));
        }
        let values = self.state.values(&self.cfg);
        for (idx, line) in self.cfg.port_lines.into_iter().enumerate() {
            let index = idx + 1;
            let level = values[index] & 0x7f;
            if let Some(line) = line {
                if level != self.state.registers[index].current & 0x7f {
                    out.drive(line, level, Time::md(at));
                }
            }
        }
        for (history, value) in self.state.registers.iter_mut().zip(values) {
            history.set(value, at);
        }
    }
}

impl IoState {
    fn values(&self, cfg: &Config) -> [u8; 16] {
        let [a, b, c] = &self.ports;
        [
            cfg.identity.version(self.disk_present),
            a.data_read(),
            b.data_read(),
            c.data_read(),
            a.control,
            b.control,
            c.control,
            a.uart.tx,
            a.uart.rx,
            a.uart.status(),
            b.uart.tx,
            b.uart.rx,
            b.uart.status(),
            c.uart.tx,
            c.uart.rx,
            c.uart.status(),
        ]
    }

    /// The next edge at which an output changes, and the edge the device
    /// has reached. A composition checks both against its cut.
    #[must_use]
    pub fn times(&self) -> (u64, u64) {
        (self.next(), self.reached)
    }

    fn next(&self) -> u64 {
        let ports = self.ports.iter().map(Port::next).min().unwrap_or(NEVER);
        let ea = self
            .ea
            .slots
            .iter()
            .map(|slot| slot.pad.next())
            .min()
            .unwrap_or(NEVER);
        ports.min(ea)
    }
}

fn register(req: &CycleReq) -> Option<usize> {
    if matches!(req.kind, CycleKind::Pin | CycleKind::Iack) {
        return None;
    }
    if !matches!(req.size, Size::Byte) && (req.size == Size::Long || req.addr & 1 != 0) {
        return None;
    }
    if (0xa1_0000..=0xa1_001f).contains(&req.addr) {
        Some(((req.addr & 31) >> 1) as usize)
    } else {
        None
    }
}

impl Target for Io {
    fn respond(&self, _: &CycleReq, grant: Time) -> Response {
        if grant.domain != DomainId::Md {
            return Response::Open;
        }
        let effect = Time::md(deadline(grant.edge, self.cfg.effect_ticks));
        Response::Timed {
            effect,
            ready: effect,
        }
    }

    fn sample(&self, req: &CycleReq, effect: Time) -> (u32, CycleStatus) {
        let Some(index) = register(req) else {
            return (0, CycleStatus::OpenBus);
        };
        if effect.domain != DomainId::Md {
            return (0, CycleStatus::OpenBus);
        }
        let byte = self.state.registers[index].sample(effect.edge);
        let data = match req.size {
            Size::Byte => u32::from(byte),
            Size::Word => u32::from(u16::from_be_bytes([byte; 2])),
            Size::Long => 0,
        };
        (data, CycleStatus::Ok)
    }

    fn change(&mut self, req: &CycleReq, effect: Time, out: &mut dyn LineSink) {
        self.change_with_lines(req, effect, out);
    }
}

impl Device for Io {
    fn advance(&mut self, to: Time, out: &mut dyn LineSink) {
        self.advance_with_lines(to, out);
    }

    fn next_output_change(&self) -> Time {
        Time::md(self.state.next())
    }
}

impl Stateful for Io {
    type Scalars = IoState;
    type Config = Config;
    const CHUNK: [u8; 4] = *b"MDIO";
    const VERSION: u16 = 2;

    fn config(&self) -> &Config {
        &self.cfg
    }

    fn save_scalars(&self, out: &mut IoState) {
        *out = self.state;
    }

    fn load_scalars(&mut self, src: &IoState) {
        self.state = *src;
    }

    fn validate(state: &IoState, cfg: &Config) -> Result<(), StateError> {
        if state.next() < state.reached
            || state.reached == NEVER
            || state.ports.iter().enumerate().any(|(i, port)| {
                let device = &port.peripheral;
                !port.uart.valid()
                    || if device.kind == Accessory::XbandKeyboard {
                        i != PortId::Two as usize || !device.xband.valid()
                    } else {
                        device.xband != xband::XbandKeyboard::power()
                    }
            })
            || state
                .values(cfg)
                .into_iter()
                .zip(state.registers)
                .any(|(value, reg)| value != reg.current || reg.changed > state.reached)
            || state.hl == state.ports.iter().any(Port::interrupt)
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    fn blocks<F: FnMut(&MemBlock)>(&self, _: F) {}
    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, _: F) {}
}

impl IoState {
    /// Visit MDIO at the composition's instance path, accepting v1 Files.
    ///
    /// # Errors
    /// Invalid or incompatible file chunks are rejected by the visitor.
    pub fn visit_file<V: file::Visitor>(
        &mut self,
        path: [u8; 4],
        visitor: &mut V,
    ) -> Result<(), file::Error> {
        visitor.instance(
            path,
            &file::Schema {
                tag: Io::CHUNK,
                version: Io::VERSION,
                previous: Some(|prior, current: &mut Self| {
                    let mut old = IoStateV1 {
                        reached: current.reached,
                        ports: current.ports.map(Port::convert),
                        ea: current.ea,
                        disk_present: current.disk_present,
                        hl: current.hl,
                        registers: current.registers,
                    };
                    prior.decode(
                        &file::Schema {
                            tag: Io::CHUNK,
                            version: 1,
                            previous: None,
                        },
                        &mut old,
                    )?;
                    *current = Self {
                        reached: old.reached,
                        ports: old.ports.map(Port::convert),
                        ea: old.ea,
                        disk_present: old.disk_present,
                        hl: old.hl,
                        registers: old.registers,
                    };
                    Ok(())
                }),
            },
            self,
        )
    }
}

#[cfg(test)]
#[test]
fn xband_file_layouts_are_registered() {
    assert_eq!(file::layout::<IoStateV1>(), 0xcad6_54e7_ac7e_aa5a);
    let digest = file::layout::<IoState>();
    let rows = include_str!("../../../schema.lock");
    assert!(
        rows.lines().any(|line| {
            line.strip_prefix("4d44494f 2 ")
                .is_some_and(|value| u64::from_str_radix(value, 16) == Ok(digest))
        }),
        "append schema: 4d44494f 2 {digest:016x}"
    );
}
