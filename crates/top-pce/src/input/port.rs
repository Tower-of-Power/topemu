// SPDX-License-Identifier: MPL-2.0
//! `PCIO` version 2: the socket topology, its `TurboTap` (board note 11), its
//! devices and their timed host events.
//!
//! The events live here rather than in the board queue, whose layout carries
//! only the CORE1 pad. Both queues share the board's acceptance ordinals and
//! the admission loop merges them by `(tick, ordinal)`.

use top_state::Pod;

use super::{
    PceButtons, PceController, PceDevice, PceDeviceInput, PcePad3Switch, PcePad6Mode, PceTurbo,
    QUEUE, mouse,
};

const SEL: u8 = 1;
const CLR: u8 = 2;
/// Levels the tap drives to every child it has not selected.
const IDLE: u8 = SEL | CLR;
const CHILDREN: u8 = 5;

const BUTTONS: u8 = 1;
const MOUSE: u8 = 2;
const TURBO: u8 = 3;
const PAD3: u8 = 4;
const PAD6: u8 = 5;

/// One slot's device, switches and protocol position. A field the fitted
/// device does not have stays zero.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct SlotState {
    #[id(1)]
    pub kind: u8,
    #[id(2)]
    pub lines: u8,
    #[id(3)]
    pub pressed: u16,
    #[id(4)]
    pub turbo_one: u8,
    #[id(5)]
    pub turbo_two: u8,
    /// Avenue Pad 3 wiring or Avenue Pad 6 mode.
    #[id(6)]
    pub switch: u8,
    #[id(7)]
    pub counter: u8,
    /// The Pad 6 extra-button phase.
    #[id(8)]
    pub alternate: bool,
    #[id(9)]
    pub motion_x: i32,
    #[id(10)]
    pub motion_y: i32,
    #[id(11)]
    pub packet: u16,
    #[id(12)]
    pub nibble: u8,
    #[id(13)]
    pub latched: Option<u64>,
}

impl Default for SlotState {
    fn default() -> Self {
        Self::EMPTY
    }
}

impl SlotState {
    /// An empty slot. A fitted device starts from it with its own `kind`
    /// (board note 16).
    const EMPTY: Self = Self {
        kind: PceDevice::Empty as u8,
        // SEL and CLR are low and the host has pressed nothing.
        lines: 0,
        pressed: 0,
        // Switches rest at their first position: turbo off, Avenue Pad 3 on
        // SELECT, Avenue Pad 6 in two-button mode.
        turbo_one: 0,
        turbo_two: 0,
        switch: 0,
        // The turbo counter is zero and the six-button phase is the normal one.
        counter: 0,
        alternate: false,
        // The mouse has no motion and no packet, so its first CLR edge latches.
        motion_x: 0,
        motion_y: 0,
        packet: 0,
        nibble: 0,
        latched: None,
    };

    pub fn device(&self) -> PceDevice {
        PceDevice::from_code(self.kind).unwrap_or_default()
    }

    pub fn nibble_out(&self) -> u8 {
        match self.device() {
            PceDevice::Empty => 15,
            PceDevice::Mouse => self.mouse_nibble(),
            device => self.pad_nibble(device),
        }
    }

    fn drive(&mut self, lines: u8, at: u64) {
        let rose = lines & CLR != 0 && self.lines & CLR == 0;
        self.lines = lines;
        if !rose {
            return;
        }
        match self.device() {
            PceDevice::Empty => {}
            PceDevice::Mouse => self.mouse_clock(at),
            device => self.pad_clock(device),
        }
    }

    fn apply(&mut self, input: PceDeviceInput) {
        match input {
            PceDeviceInput::Buttons(buttons) => self.pressed = buttons.0,
            PceDeviceInput::Turbo { one, two } => {
                self.turbo_one = one as u8;
                self.turbo_two = two as u8;
            }
            PceDeviceInput::Pad3Switch(position) => self.switch = position as u8,
            PceDeviceInput::Pad6Mode(mode) => {
                self.switch = mode as u8;
                self.alternate = false;
            }
            PceDeviceInput::Mouse { dx, dy, buttons } => self.mouse_move(dx, dy, buttons),
        }
    }

    /// Board reset keeps the fitted device, its switches and held buttons.
    fn reset(&mut self) {
        *self = Self {
            kind: self.kind,
            pressed: self.pressed,
            turbo_one: self.turbo_one,
            turbo_two: self.turbo_two,
            switch: self.switch,
            ..Self::default()
        };
    }

    fn valid(&self, device: PceDevice, cut: u64) -> bool {
        if device == PceDevice::Empty {
            // An empty socket still records the levels the tap drives to it.
            return self.lines <= IDLE && Self { lines: 0, ..*self } == Self::default();
        }
        let mouse = device == PceDevice::Mouse;
        let switched = matches!(device, PceDevice::AvenuePad3 | PceDevice::AvenuePad6);
        self.kind == device as u8
            && self.lines <= IDLE
            && self.pressed & !device.buttons() == 0
            && self.turbo_one <= PceTurbo::Slow as u8
            && self.turbo_two <= PceTurbo::Slow as u8
            && self.switch <= u8::from(switched)
            && self.counter <= 7
            && (!self.alternate || device == PceDevice::AvenuePad6)
            && self.nibble <= mouse::NIBBLES
            && self.latched.is_none_or(|at| at <= cut)
            && (!mouse || (self.turbo_one, self.turbo_two, self.counter) == (0, 0, 0))
            && (mouse
                || (
                    self.motion_x,
                    self.motion_y,
                    self.packet,
                    self.nibble,
                    self.latched,
                ) == (0, 0, 0, 0, None))
    }
}

/// A queued host change, encoded as fixed scalars.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct PortEvent {
    #[id(1)]
    pub tick: u64,
    #[id(2)]
    pub ordinal: u64,
    #[id(3)]
    pub slot: u8,
    #[id(4)]
    pub code: u8,
    #[id(5)]
    pub data: u16,
    #[id(6)]
    pub dx: i16,
    #[id(7)]
    pub dy: i16,
}

impl PortEvent {
    /// An unused queue slot. Slots past the queue length always hold this, so
    /// equal queues save equal bytes.
    const EMPTY: Self = Self {
        tick: 0,
        ordinal: 0,
        slot: 0,
        code: 0,
        data: 0,
        dx: 0,
        dy: 0,
    };

    pub fn new(tick: u64, ordinal: u64, slot: u8, input: PceDeviceInput) -> Self {
        let (code, data, [dx, dy]) = match input {
            PceDeviceInput::Buttons(buttons) => (BUTTONS, buttons.0, [0; 2]),
            PceDeviceInput::Mouse { dx, dy, buttons } => (MOUSE, u16::from(buttons), [dx, dy]),
            PceDeviceInput::Turbo { one, two } => {
                (TURBO, u16::from_le_bytes([one as u8, two as u8]), [0; 2])
            }
            PceDeviceInput::Pad3Switch(position) => (PAD3, position as u16, [0; 2]),
            PceDeviceInput::Pad6Mode(mode) => (PAD6, mode as u16, [0; 2]),
        };
        Self {
            tick,
            ordinal,
            slot,
            code,
            data,
            dx,
            dy,
        }
    }

    pub fn input(&self) -> Option<PceDeviceInput> {
        let still = (self.dx, self.dy) == (0, 0);
        Some(match (self.code, self.data) {
            (MOUSE, data) => PceDeviceInput::Mouse {
                dx: self.dx,
                dy: self.dy,
                buttons: u8::try_from(data).ok()?,
            },
            (BUTTONS, data) if still => PceDeviceInput::Buttons(PceButtons(data)),
            (TURBO, data) if still => {
                let [one, two] = data.to_le_bytes();
                PceDeviceInput::Turbo {
                    one: PceTurbo::from_code(one)?,
                    two: PceTurbo::from_code(two)?,
                }
            }
            (PAD3, 0) if still => PceDeviceInput::Pad3Switch(PcePad3Switch::Select),
            (PAD3, 1) if still => PceDeviceInput::Pad3Switch(PcePad3Switch::Run),
            (PAD6, 0) if still => PceDeviceInput::Pad6Mode(PcePad6Mode::TwoButton),
            (PAD6, 1) if still => PceDeviceInput::Pad6Mode(PcePad6Mode::SixButton),
            _ => return None,
        })
    }
}

/// The whole socket when it holds anything but the CORE1 pad.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct PortState {
    /// [`PceController::code`], or zero in the unused default.
    #[id(1)]
    pub topology: u8,
    #[id(2)]
    pub pins: u8,
    /// The tap's selected child, 1–5. Zero is none, before the first
    /// selection and after the fifth.
    #[id(3)]
    pub selected: u8,
    #[id(4)]
    pub slots: [SlotState; 5],
    #[id(5)]
    queue_len: u16,
    #[id(6)]
    queue: [PortEvent; QUEUE as usize],
}

impl Default for PortState {
    fn default() -> Self {
        Self {
            topology: 0,
            pins: 0,
            selected: 0,
            slots: [SlotState::default(); 5],
            queue_len: 0,
            queue: [PortEvent::EMPTY; QUEUE as usize],
        }
    }
}

impl PortState {
    pub fn new(controller: PceController) -> Self {
        Self {
            topology: controller.code(),
            slots: controller.slots().map(|device| SlotState {
                kind: device as u8,
                ..SlotState::default()
            }),
            ..Self::default()
        }
    }

    pub fn is_tap(&self) -> bool {
        self.topology == PceController::TurboTap([PceDevice::Empty; 5]).code()
    }

    /// Latch the console's lines and forward them. Returns whether they moved.
    pub fn write(&mut self, pins: u8, at: u64) -> bool {
        let old = core::mem::replace(&mut self.pins, pins);
        if !self.is_tap() {
            self.slots[0].drive(pins, at);
            return old != pins;
        }
        if pins & CLR != 0 && old & CLR == 0 && pins & SEL != 0 {
            self.selected = 1;
        } else if pins & CLR == 0 && pins & SEL != 0 && old & SEL == 0 && self.selected != 0 {
            self.selected = if self.selected == CHILDREN {
                0
            } else {
                self.selected + 1
            };
        }
        for (child, slot) in (1..).zip(&mut self.slots) {
            let lines = if child == self.selected { pins } else { IDLE };
            slot.drive(lines, at);
        }
        old != pins
    }

    /// D3–D0 as the console sees them.
    pub fn nibble(&self) -> u8 {
        if !self.is_tap() {
            return self.slots[0].nibble_out();
        }
        usize::from(self.selected)
            .checked_sub(1)
            .and_then(|child| self.slots.as_slice().get(child))
            .map_or(15, SlotState::nibble_out)
    }

    pub fn reset(&mut self) -> bool {
        let moved = self.pins != 0;
        self.pins = 0;
        self.selected = 0;
        self.slots.iter_mut().for_each(SlotState::reset);
        moved
    }

    pub const fn queued(&self) -> usize {
        self.queue_len as usize
    }

    pub fn next_host(&self) -> Option<u64> {
        (self.queue_len != 0).then_some(self.queue[0].tick)
    }

    /// The ordinal of the event due at `at`, if any.
    pub fn due(&self, at: u64) -> Option<u64> {
        (self.next_host() == Some(at)).then_some(self.queue[0].ordinal)
    }

    /// Insert behind every event at or before its tick. The caller has
    /// checked capacity and that the slot's device accepts the input.
    pub fn push(&mut self, event: PortEvent) {
        let len = self.queued();
        let index = self.queue[..len].partition_point(|queued| queued.tick <= event.tick);
        self.queue.copy_within(index..len, index + 1);
        self.queue[index] = event;
        self.queue_len += 1;
    }

    /// Remove the head and apply it to its slot.
    pub fn admit(&mut self) -> PortEvent {
        let event = self.queue[0];
        let len = self.queued();
        self.queue.copy_within(1..len, 0);
        self.queue[len - 1] = PortEvent::EMPTY;
        self.queue_len -= 1;
        if let (Some(slot), Some(input)) =
            (self.slots.get_mut(usize::from(event.slot)), event.input())
        {
            slot.apply(input);
        }
        event
    }

    pub fn events(&self) -> &[PortEvent] {
        self.queue
            .split_at_checked(self.queued())
            .map_or(&[], |(live, _)| live)
    }

    /// No line has moved and no device holds anything, as before the first
    /// admission.
    pub fn pristine(&self, controller: PceController) -> bool {
        let fresh = Self::new(controller);
        self.pins == 0 && self.selected == 0 && self.slots == fresh.slots
    }

    /// Scalar and queue invariants against the installed topology. `ordinal`
    /// is the next one the board will hand out.
    pub fn valid(&self, controller: PceController, cut: u64, ordinal: u64) -> bool {
        let devices = controller.slots();
        let Some((live, padding)) = self.queue.split_at_checked(self.queued()) else {
            return false;
        };
        self.topology == controller.code()
            && self.pins <= IDLE
            && self.selected <= CHILDREN
            && (self.is_tap() || self.selected == 0)
            && self
                .slots
                .iter()
                .zip(devices)
                .all(|(slot, device)| slot.valid(device, cut))
            && padding.iter().all(|event| *event == PortEvent::EMPTY)
            && live.iter().enumerate().all(|(index, event)| {
                event.tick >= cut
                    && event.ordinal < ordinal
                    && devices
                        .as_slice()
                        .get(usize::from(event.slot))
                        .zip(event.input())
                        .is_some_and(|(device, input)| device.accepts(input))
                    && live[..index]
                        .iter()
                        .all(|prior| prior.ordinal != event.ordinal)
            })
            && live
                .windows(2)
                .all(|pair| (pair[0].tick, pair[0].ordinal) < (pair[1].tick, pair[1].ordinal))
    }
}
