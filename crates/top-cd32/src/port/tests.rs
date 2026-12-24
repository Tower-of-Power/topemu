// SPDX-License-Identifier: MPL-2.0
//! Tests of the controller ports. They read and write the registers a
//! program uses: `JOYxDAT`, `POTGO`, `POTGOR` and CIA-A port A.

use super::*;
use top_paula::pot::DISCHARGE_LINES_PAL;

/// All four pot pins as outputs at the high level.
const POTS_HIGH: u16 = 0xFF00;

struct Console {
    ports: [Port; 2],
    held: [Held; 2],
    cia: CiaPort,
    counters: JoyCounters,
    pots: Pots,
    fire: u8,
}

impl Console {
    fn new(devices: [Option<Device>; 2]) -> Self {
        let mut console = Self {
            ports: [Port::default(); 2],
            held: [Held::NOTHING; 2],
            cia: CiaPort {
                data: 0,
                direction: 0x03,
            },
            counters: JoyCounters::default(),
            pots: Pots::reset(),
            fire: 0,
        };
        for (port, device) in console.ports.iter_mut().zip(devices) {
            port.plug(device);
        }
        console.potgo(POTS_HIGH);
        console
    }

    fn connect(&mut self) {
        self.fire = connect(
            &mut self.ports,
            self.held,
            self.cia,
            &mut self.counters,
            &mut self.pots,
        );
    }

    fn potgo(&mut self, value: u16) {
        self.pots.write(value, DISCHARGE_LINES_PAL);
        self.connect();
    }

    fn cia(&mut self, data: u8, direction: u8) {
        self.cia = CiaPort { data, direction };
        self.connect();
    }

    fn hold(&mut self, port: usize, directions: u8, buttons: u8) {
        self.held[port] = Held {
            directions,
            buttons: Buttons(buttons),
        };
        self.connect();
    }

    fn line(&mut self) {
        for port in &mut self.ports {
            port.line();
        }
        self.connect();
        self.pots.line();
    }

    fn joydat(&self, port: usize) -> u16 {
        self.counters.read(port)
    }

    /// Pin 9 of `port` in `POTGOR`.
    fn data(&self, port: usize) -> bool {
        self.pots.read() & (0x0400 << (4 * port)) != 0
    }

    /// Reads a pad as a program does: pin 5 low, then a pulse on pin 6 for
    /// every bit. Returns ten bits, the first in bit 9, a 1 for a low level.
    fn read_pad(&mut self, port: usize) -> u16 {
        let clock = 0x40 << port;
        self.cia(clock, 0x03 | clock);
        // Pin 5 an output at the low level, pin 9 an input.
        self.potgo(0x0200 << (4 * port));
        let mut bits = 0;
        for _ in 0..10 {
            bits = (bits << 1) | u16::from(!self.data(port));
            self.cia(0, 0x03 | clock);
            self.cia(clock, 0x03 | clock);
        }
        self.cia(0, 0x03);
        self.potgo(POTS_HIGH);
        bits
    }
}

/// The bits after the buttons: one high level, then low ones (`U-4930`).
const TAIL: u16 = 0b011;

#[test]
fn an_empty_port_is_idle() {
    let mut console = Console::new([None, None]);
    console.hold(0, 0x0F, Buttons::ALL);
    assert_eq!(console.fire, 0xC0);
    assert_eq!([console.joydat(0), console.joydat(1)], [0, 0]);
    assert_eq!(console.pots.read(), 0x5500);
    // Open pot pins keep the level they had.
    console.potgo(0);
    assert_eq!(console.pots.read(), 0x5500);
    console.potgo(0xAA00);
    console.potgo(0);
    assert_eq!(console.pots.read(), 0);
}

#[test]
fn a_pad_gives_all_buttons_through_the_pins() {
    let order = [
        Buttons::BLUE,
        Buttons::RED,
        Buttons::YELLOW,
        Buttons::GREEN,
        Buttons::RIGHT_SHOULDER,
        Buttons::LEFT_SHOULDER,
        Buttons::PLAY,
    ];
    for port in 0..2 {
        let mut console = Console::new([Some(Device::Pad); 2]);
        assert_eq!(console.read_pad(port), TAIL);
        for (index, button) in order.into_iter().enumerate() {
            console.hold(port, 0, button);
            assert_eq!(console.read_pad(port), (0x200 >> index) | TAIL);
            assert_eq!(console.read_pad(1 - port), TAIL);
        }
        console.hold(port, 0, Buttons::ALL);
        assert_eq!(console.read_pad(port), 0x3F8 | TAIL);
    }
}

#[test]
fn a_pad_is_a_joystick_while_pin_5_is_high() {
    let mut console = Console::new([Some(Device::Pad), None]);
    console.hold(0, direction::RIGHT, Buttons::RED);
    assert_eq!(console.fire, 0x80);
    assert!(console.data(0));
    // The switch takes the count from 0 to 3, which is one step down.
    assert_eq!(console.joydat(0), 0x00FF);
    console.hold(0, direction::UP, Buttons::BLUE);
    assert_eq!(console.fire, 0xC0);
    assert!(!console.data(0));
    assert_eq!(console.joydat(0) & 0x0303, 0x0100);
    // The pad pulls pin 5 up by itself.
    console.potgo(0);
    assert_eq!(console.pots.read() & 0x0100, 0x0100);
    // In shift mode the red button is not on pin 6.
    console.hold(0, 0, Buttons::RED);
    console.potgo(0x0200);
    assert_eq!(console.fire, 0xC0);
}

#[test]
fn a_start_of_the_pot_counters_puts_the_pad_in_shift_mode() {
    let mut console = Console::new([Some(Device::Pad), None]);
    console.hold(0, 0, Buttons::RED);
    console.potgo(0x0001);
    assert_eq!(console.fire, 0xC0);
    for _ in 0..DISCHARGE_LINES_PAL {
        console.line();
    }
    console.line();
    assert_eq!(console.fire, 0x80);
}

#[test]
fn a_joystick_closes_its_switches_to_ground() {
    let mut console = Console::new([None, Some(Device::Joystick)]);
    console.hold(1, direction::LEFT | direction::DOWN, Buttons::RED);
    assert_eq!(console.fire, 0x40);
    assert_eq!(console.joydat(1) & 0x0303, 0x0301);
    assert_eq!(console.pots.read(), 0x5500);
    // A closed switch wins over a high output of the CIA.
    console.cia(0xC0, 0xC0);
    assert_eq!(console.fire, 0x40);
    console.hold(1, 0, Buttons::BLUE);
    assert_eq!((console.fire, console.pots.read()), (0xC0, 0x1500));
    console.hold(1, 0, Buttons::YELLOW);
    assert_eq!(console.pots.read(), 0x4500);
    // A low output reads low without a button.
    console.cia(0, 0xC0);
    assert_eq!(console.fire, 0);
}

#[test]
fn a_mouse_moves_the_counters_in_all_directions() {
    let mut console = Console::new([Some(Device::Mouse), None]);
    let mut moves = |movement: [i16; 2]| {
        console.ports[0].move_mouse(movement);
        for _ in 0..312 {
            console.line();
        }
        console.joydat(0)
    };
    assert_eq!(moves([10, 0]), 0x000A);
    assert_eq!(moves([0, 5]), 0x050A);
    // Left and up, through zero.
    assert_eq!(moves([-12, -6]), 0xFFFE);
    assert_eq!(moves([3, 2]), 0x0101);
    // A field takes no more than it can send.
    assert_eq!(moves([1000, -1000]), 0xAA58);
    assert_eq!(moves([0, 0]), 0xAA58);
}

#[test]
fn a_mouse_changes_one_pin_of_an_axis_at_a_time() {
    let mut mouse = Mouse::default();
    for movement in [[9, -9], [-20, 20]] {
        mouse.push(movement);
        for _ in 0..70 {
            let before = mouse.pins();
            mouse.line();
            let changed = before ^ mouse.pins();
            // Pins 2 and 4, and pins 1 and 3.
            assert!((changed & 0x0A).count_ones() <= 1);
            assert!((changed & 0x05).count_ones() <= 1);
        }
        assert_eq!(mouse.waiting, [0, 0]);
    }
}

#[test]
fn a_mouse_pulls_its_buttons_up() {
    let mut console = Console::new([Some(Device::Mouse), None]);
    console.potgo(0x0A00);
    console.potgo(0);
    assert_eq!(console.pots.read() & 0x0500, 0x0500);
    console.hold(0, 0x0F, Buttons::RED | Buttons::BLUE);
    assert_eq!((console.fire, console.pots.read() & 0x0500), (0x80, 0x0100));
    assert_eq!(console.joydat(0), 0);
    console.hold(0, 0, Buttons::YELLOW);
    assert_eq!((console.fire, console.pots.read() & 0x0500), (0xC0, 0x0400));
}

#[test]
fn a_controller_can_be_changed_at_any_time() {
    let mut console = Console::new([Some(Device::Mouse), None]);
    console.ports[0].move_mouse([7, 0]);
    for _ in 0..312 {
        console.line();
    }
    assert_eq!(console.joydat(0), 7);
    // Out in the middle of a movement: the pins are idle at once and the
    // upper bits of the count stay.
    console.ports[0].move_mouse([50, 50]);
    console.ports[0].plug(None);
    console.connect();
    assert_eq!(console.ports[0].device(), None);
    assert_eq!(console.joydat(0), 8);
    // A pad that comes back in shift mode starts with nothing pressed.
    console.potgo(0x0200);
    console.ports[0].plug(Some(Device::Pad));
    console.connect();
    assert!(console.data(0));
    assert_eq!(console.read_pad(0), TAIL);
}
