// SPDX-License-Identifier: MPL-2.0
use super::*;
use top_bus::{CycleKind, CycleReq, Device, LineSink, Size, Target};
use top_io::{
    Accessory, Attachment, Config, Event, GunTiming, Identity, Io, PadTiming, PortId, TimeoutOrigin,
};

struct Lines;
impl LineSink for Lines {
    fn drive(&mut self, _: u16, _: u8, _: Time) {}
}
struct Host {
    keys: Vec<ControlChange>,
    mouse: TrackballInput,
}
impl InputProvider for Host {
    fn poll(&mut self, _: u64, _: &mut dyn FnMut(ControlChange)) {}
    fn keyboard(&mut self, capacity: usize, change: &mut dyn FnMut(ControlChange)) {
        for key in self.keys.drain(..capacity.min(self.keys.len())) {
            change(key);
        }
    }
    fn mouse(&mut self) -> TrackballInput {
        self.mouse
    }
}
fn io(kind: Accessory) -> Io {
    let mut io = Io::power_on(
        Config {
            identity: Identity {
                overseas: true,
                pal: false,
                revision: 0,
                disk_present: false,
            },
            hl: 40,
            port_lines: [None; 3],
            pullup: [[0; 7]; 3],
            pad: PadTiming {
                origin: TimeoutOrigin::EveryEdge,
                timeout: 168_000,
                mux: 30,
                released_th: 630,
                count_released_th: true,
            },
            gun: GunTiming {
                transport: 11,
                width: 37,
                short_reset: 350,
                long_reset: 1600,
                menacer_lead: 7,
            },
            mouse_ack: top_io::MOUSE_ACK_BLASTEM,
            tap_start: 336,
            tap_ack: 336,
            tap_end: 120,
            nibble_ready: 44,
            keyboard_ack: 60,
            ps2_half: 6000,
            uart_phase: 0,
            effect_ticks: 3,
        },
        0,
    );
    assert!(io.event(
        PortId::One,
        Event::Attach(Attachment::single(kind, 0)),
        1,
        &mut Lines
    ));
    io
}
fn access(io: &mut Io, at: u64, addr: u32, data: Option<u8>) -> u8 {
    let req = CycleReq {
        addr,
        size: Size::Byte,
        kind: if data.is_some() {
            CycleKind::Write
        } else {
            CycleKind::Read
        },
        data: u32::from(data.unwrap_or(0)),
        ..CycleReq::default()
    };
    io.advance(Time::md(at), &mut Lines);
    let value = io.sample(&req, Time::md(at)).0;
    io.change(&req, Time::md(at), &mut Lines);
    u8::try_from(value & 255).unwrap()
}
fn packet(io: &mut Io, start: u64, count: u64) -> Vec<u8> {
    access(io, start, 0x00a1_0003, Some(0x60));
    access(io, start + 10, 0x00a1_0009, Some(0x60));
    access(io, start + 100, 0x00a1_0003, Some(0x20));
    let mut nibbles = vec![access(io, start + 200, 0x00a1_0003, None) & 15];
    for i in 0..count {
        let at = start + 300 + i * 4000;
        let tr = if i & 1 == 0 { 0 } else { 0x20 };
        access(io, at, 0x00a1_0003, Some(tr));
        let ready = access(io, at + 3500, 0x00a1_0003, None);
        assert_eq!(ready & 0x10, tr >> 1);
        nibbles.push(ready & 15);
    }
    access(io, start + 300 + count * 4000, 0x00a1_0003, Some(0x60));
    nibbles
}
fn deliver(io: &mut Io, device: u32, host: Host) {
    let mut input = Input::new(host, vec![]);
    input
        .latch(0, Time::md(2), [Some(device), None], |host| {
            let event = match host.kind {
                HostEventKind::Mouse {
                    dx, dy, buttons, ..
                } => Event::Mouse {
                    socket: 0,
                    dx,
                    dy,
                    buttons,
                },
                HostEventKind::SaturnKey { code, down, .. } => Event::SaturnKey { code, down },
                HostEventKind::SaturnLeds { locks, .. } => Event::SaturnLeds(locks),
                _ => return Ok(()),
            };
            assert!(io.event(PortId::One, event, 2, &mut Lines));
            Ok(())
        })
        .unwrap();
}
#[test]
fn host_relative_motion_and_all_buttons_reach_spec_mouse_nibbles() {
    for (device, kind, buttons) in [
        (top_session::MD_SEGA_MOUSE, Accessory::SegaMouse, 3),
        (top_session::MD_MEGA_MOUSE, Accessory::MegaMouse, 15),
    ] {
        let mut io = io(kind);
        deliver(
            &mut io,
            device,
            Host {
                keys: vec![],
                mouse: TrackballInput {
                    delta: [-1, -256],
                    buttons: 15,
                },
            },
        );
        // crates/top-io/src/lib.rs's signed-low-byte baseline, including overflow and +Y up.
        assert_eq!(
            packet(&mut io, 100, 8),
            [0xb, 0xf, 0xf, 9, buttons, 15, 15, 0, 0]
        );
    }
}
#[test]
fn physical_key_taps_and_locks_reach_spec_keyboard_make_break_packets() {
    let mut io = io(Accessory::SaturnKeyboard);
    let keys = [(0x39, true), (0x39, false), (0x04, true), (0x04, false)]
        .into_iter()
        .map(|(usage, pressed)| ControlChange {
            control: Control::Key(usage),
            pressed,
        })
        .collect();
    deliver(
        &mut io,
        top_session::MD_SATURN_KEYBOARD,
        Host {
            keys,
            mouse: TrackballInput::default(),
        },
    );
    for (i, code, status) in [(0, 0x58, 14), (1, 0x58, 7), (2, 0x1c, 14), (3, 0x1c, 7)] {
        assert_eq!(
            packet(&mut io, 100 + i * 60000, 12),
            [
                1,
                3,
                4,
                15,
                15,
                15,
                8,
                4,
                status,
                code >> 4,
                code & 15,
                0,
                1
            ]
        );
    }
}

#[test]
fn forty_key_burst_waits_for_device_space_and_delivers_every_make_and_break() {
    let keys: Vec<_> = [true, false]
        .into_iter()
        .flat_map(|pressed| {
            (4..44).map(move |usage| ControlChange {
                control: Control::Key(usage),
                pressed,
            })
        })
        .collect();
    let expected: Vec<_> = keys
        .iter()
        .map(|key| {
            let Control::Key(usage) = key.control else {
                unreachable!()
            };
            (
                saturn_code(usage).unwrap(),
                if key.pressed { 14 } else { 7 },
            )
        })
        .collect();
    let mut input = Input::new(
        Host {
            keys,
            mouse: TrackballInput::default(),
        },
        vec![],
    );
    let mut io = io(Accessory::SaturnKeyboard);
    let mut received = vec![];
    for field in 0..110 {
        let cut = 2 + field * 60000;
        let capacity = io.keyboard_capacity(PortId::One).min(1);
        if (16..20).contains(&field) {
            assert_eq!(capacity, 0);
        }
        input.set_keyboard_capacity(capacity);
        input
            .latch(
                field,
                Time::md(cut),
                [Some(top_session::MD_SATURN_KEYBOARD), None],
                |host| {
                    if let HostEventKind::SaturnKey { code, down, .. } = host.kind {
                        assert!(io.event(
                            PortId::One,
                            Event::SaturnKey { code, down },
                            cut,
                            &mut Lines
                        ));
                    }
                    Ok(())
                },
            )
            .unwrap();
        if field >= 20 {
            let nibbles = packet(&mut io, cut + 100, 12);
            if nibbles[8] != 6 {
                received.push((nibbles[9] * 16 + nibbles[10], nibbles[8]));
            }
            if received.len() == 80 {
                assert_eq!(&nibbles[3..7], &[15, 15, 15, 8]);
                break;
            }
        }
    }
    assert_eq!(received, expected);
}

#[test]
fn profiles_route_each_multitap_socket_and_ten_key_matrix_independently() {
    let mut host = ScriptedInput::default();
    host.push(
        0,
        ControlChange {
            control: Control::Key(4),
            pressed: true,
        },
    );
    host.push(
        0,
        ControlChange {
            control: Control::Key(0x20),
            pressed: true,
        },
    );
    let mut input = Input::new(host, vec![]);
    let mut bindings = ProfileBindings::default();
    bindings
        .devices
        .entry((0, Profile::TeamPlayer))
        .or_default()
        .insert(48 + Button::Start as u16, Some(Control::Key(4)));
    input.set_profiles(bindings);
    let mut sockets = vec![];
    let mut keys = None;
    input
        .latch(
            0,
            Time::md(11),
            [
                Some(top_session::MD_TEAM_PLAYER),
                Some(top_session::MD_TEN_KEY),
            ],
            |event| {
                assert_eq!(event.at, Some(Time::md(11)));
                match event.kind {
                    HostEventKind::TapPad {
                        socket, buttons, ..
                    } => sockets.push((socket, buttons)),
                    HostEventKind::TenKey { port: 1, rows } => keys = Some(rows),
                    _ => {}
                }
                Ok(())
            },
        )
        .unwrap();
    assert_eq!(
        sockets,
        [(0, 0), (1, 0), (2, 0), (3, 1 << Button::Start as u16)]
    );
    assert_eq!(keys.unwrap()[4], 1 << 3);
}

#[test]
fn activator_beams_use_their_default_keys_and_bindings() {
    let mut host = ScriptedInput::default();
    for usage in [0x14, 0x25, 0x04] {
        host.push(
            0,
            ControlChange {
                control: Control::Key(usage),
                pressed: true,
            },
        );
    }
    let mut input = Input::new(host, vec![]);
    let mut bindings = ProfileBindings::default();
    bindings
        .devices
        .entry((1, Profile::Activator))
        .or_default()
        .insert(5, Some(Control::Key(0x04)));
    input.set_profiles(bindings);
    let mut rings = vec![];
    input
        .latch(
            0,
            Time::md(11),
            [Some(top_session::MD_ACTIVATOR); 2],
            |event| {
                if let HostEventKind::Activator { port, sensors } = event.kind {
                    rings.push((port, sensors));
                }
                Ok(())
            },
        )
        .unwrap();
    // Panel 1 low, panel 8 high, and panel 3 high where it is bound.
    assert_eq!(rings, [(0, 0x8001), (1, 0x8021)]);
}

#[test]
fn same_pad_on_two_ports_uses_each_players_own_binding() {
    let north = Control::Gamepad(0, Button::X);
    let west = Control::Gamepad(1, Button::Y);
    let mut host = ScriptedInput::default();
    for (field, control, pressed) in [(0, north, true), (1, north, false), (1, west, true)] {
        host.push(field, ControlChange { control, pressed });
    }
    let mut input = Input::new(host, Layout::MegaDrive.defaults());
    let mut bindings = ProfileBindings::default();
    let mut pads = Layout::MegaDrive.defaults();
    assign(&mut pads, north, Port::One, Button::Y);
    bindings.pads.insert(Profile::Md6, pads);
    input.set_profiles(bindings);
    let a = 1 << (Button::Y as u16);
    for (field, expected) in [(0, [a, 0]), (1, [0, a])] {
        let mut actual = [None; 2];
        input
            .latch(field, Time::md(field), [Some(513); 2], |event| {
                if let HostEventKind::Pad { port, buttons } = event.kind {
                    actual[port as usize] = Some(buttons & a);
                }
                Ok(())
            })
            .unwrap();
        assert_eq!(actual, expected.map(Some));
    }
}

#[test]
fn replacing_one_adapter_discards_only_its_held_keys() {
    let host = Host {
        keys: vec![ControlChange {
            control: Control::Key(4),
            pressed: true,
        }],
        mouse: TrackballInput::default(),
    };
    let mut input = Input::new(host, vec![]);
    let keyboard = Some(top_session::MD_SATURN_KEYBOARD);
    input
        .latch(0, Time::md(0), [keyboard; 2], |_| Ok(()))
        .unwrap();
    assert_eq!(input.adapter_keys.len(), 2);
    input
        .latch(
            1,
            Time::md(1),
            [Some(top_session::MD_PS2_LOW), keyboard],
            |_| Ok(()),
        )
        .unwrap();
    assert_eq!(
        input.adapter_keys.keys().copied().collect::<Vec<_>>(),
        [(1, 4)]
    );
}

#[test]
fn remapped_mouse_button_reaches_only_its_port() {
    let mut host = ScriptedInput::default();
    host.push(
        0,
        ControlChange {
            control: Control::Key(4),
            pressed: true,
        },
    );
    let mut input = Input::new(host, vec![]);
    let mut bindings = ProfileBindings::default();
    bindings.devices.insert(
        (1, Profile::MegaMouse),
        BTreeMap::from([(0, Some(Control::Key(4)))]),
    );
    input.set_profiles(bindings);
    let mut samples = vec![];
    input
        .latch(
            0,
            Time::md(0),
            [Some(top_session::MD_MEGA_MOUSE); 2],
            |event| {
                if let HostEventKind::Mouse { port, buttons, .. } = event.kind {
                    samples.push((port, buttons));
                }
                Ok(())
            },
        )
        .unwrap();
    assert_eq!(samples, [(0, 0), (1, 1)]);
}

#[test]
fn one_pointer_moves_only_the_first_sports_pad() {
    struct Pointer {
        hovering: TrackballInput,
        captured: TrackballInput,
    }
    impl InputProvider for Pointer {
        fn poll(&mut self, _: u64, change: &mut dyn FnMut(ControlChange)) {
            change(ControlChange {
                control: Control::Key(4),
                pressed: true,
            });
        }
        fn mouse(&mut self) -> TrackballInput {
            self.captured
        }
        fn trackball(&mut self) -> TrackballInput {
            self.hovering
        }
    }

    let moved = TrackballInput {
        delta: [3, -4],
        buttons: 1,
    };
    let still = TrackballInput::default();
    let pad = Some(top_session::SMS_SPORTS_PAD);
    for (hovering, captured) in [(moved, still), (still, moved)] {
        for (devices, expected) in [
            ([pad, pad], vec![(0, moved), (1, still)]),
            ([pad, Some(1)], vec![(0, moved)]),
            ([Some(1), pad], vec![(1, moved)]),
        ] {
            let host = Pointer { hovering, captured };
            let mut input = Input::for_layout(host, vec![], Layout::MasterSystem);
            let mut samples = vec![];
            input
                .latch(0, Time::md(0), devices, |event| {
                    if let HostEventKind::Trackball { port, input } = event.kind {
                        samples.push((port, input));
                    }
                    Ok(())
                })
                .unwrap();
            assert_eq!(samples, expected);
        }
    }

    // The second pad still plays from its own bindings.
    let host = Pointer {
        hovering: moved,
        captured: still,
    };
    let mut input = Input::for_layout(host, vec![], Layout::MasterSystem);
    let mut bindings = ProfileBindings::default();
    bindings.devices.insert(
        (1, Profile::SportsPad),
        BTreeMap::from([(0, Some(Control::Key(4)))]),
    );
    input.set_profiles(bindings);
    let mut second = None;
    input
        .latch(0, Time::md(0), [pad; 2], |event| {
            if let HostEventKind::Trackball { port: 1, input } = event.kind {
                second = Some(input);
            }
            Ok(())
        })
        .unwrap();
    assert_eq!(
        second,
        Some(TrackballInput {
            buttons: 1,
            ..still
        })
    );
}

#[test]
fn xband_keyboard_host_positions_emit_atomic_set_two_events_on_port_two() {
    let keys = [(0x04, true), (0x04, false), (0x52, true), (0x52, false)]
        .into_iter()
        .map(|(usage, pressed)| ControlChange {
            control: Control::Key(usage),
            pressed,
        })
        .collect();
    let mut input = Input::new(
        Host {
            keys,
            mouse: TrackballInput::default(),
        },
        vec![],
    );
    let cut = Time::md(123);
    let mut actual = Vec::new();
    input
        .latch(
            0,
            cut,
            [None, Some(top_session::MD_XBAND_KEYBOARD)],
            |event| {
                if let HostEventKind::XbandKey { port, scan } = event.kind {
                    assert_eq!(event.at, Some(cut));
                    assert_eq!(port, 1);
                    actual.push(scan);
                }
                Ok(())
            },
        )
        .unwrap();
    assert_eq!(
        actual,
        [
            [0x1c, 0, 0, 0, 0, 0, 0, 0],
            [0xf0, 0x1c, 0, 0, 0, 0, 0, 0],
            [0xe0, 0x75, 0, 0, 0, 0, 0, 0],
            [0xe0, 0xf0, 0x75, 0, 0, 0, 0, 0],
        ]
    );
}

#[test]
fn snes_xband_keyboard_emits_atomic_set_two_events_on_port_two() {
    let keys = [(0x04, true), (0x04, false), (0x52, true), (0x52, false)]
        .into_iter()
        .map(|(usage, pressed)| ControlChange {
            control: Control::Key(usage),
            pressed,
        })
        .collect();
    let mut input = Input::for_layout(
        Host {
            keys,
            mouse: TrackballInput::default(),
        },
        vec![],
        Layout::Snes,
    );
    let cut = Time::snes_master(456);
    let mut actual = Vec::new();
    input
        .latch(
            0,
            cut,
            [
                Some(top_session::SNES_JOYPAD),
                Some(top_session::SNES_XBAND_KEYBOARD),
            ],
            |event| {
                if let HostEventKind::XbandKey { port, scan } = event.kind {
                    assert_eq!(event.at, Some(cut));
                    assert_eq!(port, 1);
                    actual.push(scan);
                }
                Ok(())
            },
        )
        .unwrap();
    assert_eq!(
        actual,
        [
            [0x1c, 0, 0, 0, 0, 0, 0, 0],
            [0xf0, 0x1c, 0, 0, 0, 0, 0, 0],
            [0xe0, 0x75, 0, 0, 0, 0, 0, 0],
            [0xe0, 0xf0, 0x75, 0, 0, 0, 0, 0],
        ]
    );
}

#[test]
fn two_md_keyboards_deliver_only_to_the_chosen_typing_target() {
    use std::sync::{Arc, Mutex};
    use top_host_api::DevicePath;

    #[derive(Clone, Default)]
    struct Targeted {
        target: Arc<Mutex<Option<DevicePath>>>,
        keys: Arc<Mutex<Vec<ControlChange>>>,
    }
    impl InputProvider for Targeted {
        fn poll(&mut self, _: u64, _: &mut dyn FnMut(ControlChange)) {}
        fn typing_target(&self) -> Option<DevicePath> {
            *self.target.lock().unwrap()
        }
        fn keyboard(&mut self, capacity: usize, change: &mut dyn FnMut(ControlChange)) {
            let mut keys = self.keys.lock().unwrap();
            let count = keys.len().min(capacity);
            let drained: Vec<_> = keys.drain(..count).collect();
            drop(keys);
            drained.into_iter().for_each(change);
        }
    }

    let provider = Targeted::default();
    let mut input = Input::for_layout(provider.clone(), vec![], Layout::MegaDrive);
    let devices = [
        Some(top_session::MD_SATURN_KEYBOARD),
        Some(top_session::MD_SATURN_KEYBOARD),
    ];

    // Typing on port 1 (index 1) sends A only to port 1, never port 0 (H5).
    *provider.target.lock().unwrap() = Some(DevicePath::port(1));
    provider.keys.lock().unwrap().push(ControlChange {
        control: Control::Key(0x04),
        pressed: true,
    });
    let mut seen = Vec::new();
    input
        .latch(0, Time::md(1), devices, |event| {
            if let HostEventKind::SaturnKey { port, code, down } = event.kind {
                seen.push((port, code, down));
            }
            Ok(())
        })
        .unwrap();
    assert_eq!(seen, [(1, 0x1c, true)]);

    // Leaving typing mode still delivers the queued release to port 1.
    *provider.target.lock().unwrap() = None;
    provider.keys.lock().unwrap().push(ControlChange {
        control: Control::Key(0x04),
        pressed: false,
    });
    seen.clear();
    input
        .latch(1, Time::md(2), devices, |event| {
            if let HostEventKind::SaturnKey { port, code, down } = event.kind {
                seen.push((port, code, down));
            }
            Ok(())
        })
        .unwrap();
    assert_eq!(seen, [(1, 0x1c, false)]);

    // Switching targets mid-press releases only the previous port, never the new one.
    *provider.target.lock().unwrap() = Some(DevicePath::port(0));
    provider.keys.lock().unwrap().push(ControlChange {
        control: Control::Key(0x04),
        pressed: true,
    });
    seen.clear();
    input
        .latch(2, Time::md(3), devices, |event| {
            if let HostEventKind::SaturnKey { port, code, down } = event.kind {
                seen.push((port, code, down));
            }
            Ok(())
        })
        .unwrap();
    assert_eq!(seen, [(0, 0x1c, true)]);

    *provider.target.lock().unwrap() = Some(DevicePath::port(1));
    provider.keys.lock().unwrap().push(ControlChange {
        control: Control::Key(0x04),
        pressed: false,
    });
    seen.clear();
    input
        .latch(3, Time::md(4), devices, |event| {
            if let HostEventKind::SaturnKey { port, code, down } = event.kind {
                seen.push((port, code, down));
            }
            Ok(())
        })
        .unwrap();
    assert_eq!(seen, [(0, 0x1c, false)]);
}
