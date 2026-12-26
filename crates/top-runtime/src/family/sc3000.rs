// SPDX-License-Identifier: MPL-2.0
//! The Sega SC-3000 family: console keyboard as declared `DeviceKeys`, while
//! the two controller ports keep the older SG/SC pad layout
//! ([`FamilyRuntime::keeps_older_controls`], ADR-0067 step 11).

use top_host_api::DevicePath;
use top_session::SC_KEYBOARD;

use super::{DeviceDecl, FamilyRuntime, PortDecl};

pub static RUNTIME: &dyn FamilyRuntime = &Sc3000;

struct Sc3000;

const PORTS: &[PortDecl] = &[
    PortDecl {
        path: DevicePath::CONSOLE,
        label: "Keyboard",
        devices: &[DeviceDecl {
            id: 0,
            label: "SC-3000 keyboard",
            controls: None,
            keys: Some(&SC_KEYBOARD),
        }],
    },
    super::sg1000::PAD_ONE,
    super::sg1000::PAD_TWO,
    super::sg1000::TABLET,
];

impl FamilyRuntime for Sc3000 {
    fn ports(&self) -> &'static [PortDecl] {
        PORTS
    }

    fn keeps_older_controls(&self) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroU64;

    use top_host_api::{
        CoreSession, ExecutionPhase, HostEvent, HostEventKind, KeySet,
        wire::{decode_event, encode_event},
    };
    use top_session::{SC_RESET, SmsBoard, SmsSession, SmsSettings};
    use top_test_pattern::sc::{self, STEPS};

    use super::*;

    fn boot_sc(board: SmsBoard) -> SmsSession {
        SmsSettings::new(board)
            .load(sc::probe(), None, None, NonZeroU64::MIN)
            .unwrap()
    }

    #[test]
    fn the_port_list_matches_the_session() {
        for board in [SmsBoard::Sc3000Ntsc, SmsBoard::Sc3000Pal] {
            let mut session = boot_sc(board);
            // The keyboard and pads are present without the optional cartridge.
            super::super::check_ports(&PORTS[..3], session.ports()).unwrap();
            let mut tablet = SmsSettings::new(board)
                .with_cartridge_board(top_session::SmsBoardChoice::from_key("sg-tablet"))
                .load(sc::probe(), None, None, NonZeroU64::MIN)
                .unwrap();
            super::super::check_ports(PORTS, tablet.ports()).unwrap();
        }
    }

    fn replay_sc_events(events: &[(u64, HostEventKind)]) -> (Vec<u8>, Vec<u8>) {
        let decoded: Vec<_> = events
            .iter()
            .map(|(field, kind)| {
                let mut bytes = Vec::new();
                encode_event(
                    &HostEvent {
                        at: None,
                        kind: kind.clone(),
                    },
                    &mut bytes,
                );
                let mut slice = bytes.as_slice();
                let ev = decode_event(&mut slice).unwrap();
                assert!(slice.is_empty());
                (*field, ev)
            })
            .collect();
        let mut session = boot_sc(SmsBoard::Sc3000Ntsc);
        for (index, step) in STEPS.iter().enumerate() {
            let field = index as u64;
            let cut = session.cut();
            for (_, ev) in decoded.iter().filter(|(f, _)| *f == field) {
                session
                    .push_event(HostEvent {
                        at: Some(cut),
                        kind: ev.kind.clone(),
                    })
                    .unwrap();
            }
            sc::frame(&mut session, ExecutionPhase::Retained);
            assert_eq!(&session.work_ram()[..9], &step.bytes);
        }
        (session.work_ram().to_vec(), sc::snapshot(&mut session))
    }

    #[test]
    fn old_and_new_recordings_reach_the_same_state() {
        let mut old = Vec::new();
        let mut new = Vec::new();
        for (field, step) in STEPS.iter().enumerate() {
            let field = field as u64;
            let mut rows = [0u16; 7];
            let mut down = KeySet::EMPTY;
            if step.a {
                rows[0] |= 1 << 2;
                down = down.with(0x02);
            }
            if step.s {
                rows[1] |= 1 << 2;
                down = down.with(0x12);
            }
            if step.shift {
                rows[6] |= 1 << 11;
                down = down.with(0x6b);
            }
            if step.reset {
                down = down.with(SC_RESET);
            }
            let pad1 = HostEventKind::Pad {
                port: 1,
                buttons: u16::from(step.p2_left) << crate::input::Button::Left as u8,
            };
            old.push((
                field,
                HostEventKind::ScKeyboard {
                    rows,
                    reset: step.reset,
                },
            ));
            old.push((field, pad1.clone()));
            new.push((
                field,
                HostEventKind::Keys {
                    path: DevicePath::CONSOLE,
                    down,
                },
            ));
            new.push((field, pad1));
        }
        assert_eq!(replay_sc_events(&old), replay_sc_events(&new));
    }

    struct ScDesk {
        script: crate::input::ScriptedInput,
        typed: Vec<(u64, crate::input::TypedKey)>,
        typing: bool,
    }

    impl crate::input::InputProvider for ScDesk {
        fn poll(&mut self, field: u64, change: &mut dyn FnMut(crate::input::ControlChange)) {
            if !self.typing {
                self.script.poll(field, change);
            }
        }
        fn typing_target(&self) -> Option<DevicePath> {
            self.typing.then_some(DevicePath::CONSOLE)
        }
        fn keyboard(
            &mut self,
            _capacity: usize,
            change: &mut dyn FnMut(crate::input::ControlChange),
        ) {
            if self.typing {
                self.script.poll(0, change);
            }
        }
        fn keyboard_typed(
            &mut self,
            capacity: usize,
            change: &mut dyn FnMut(crate::input::TypedKey),
        ) {
            if !self.typing {
                return;
            }
            if self.typed.is_empty() {
                self.keyboard(capacity, &mut |edge| {
                    change(crate::input::TypedKey {
                        control: edge.control,
                        pressed: edge.pressed,
                        character: None,
                    });
                });
            } else {
                for (_, ev) in std::mem::take(&mut self.typed) {
                    change(ev);
                }
            }
        }
    }

    #[test]
    fn mixed_latch_handles_typing_character_layout_legacy_bindings_and_panel_keys() {
        use crate::input::{
            Control, ControlChange, Declares, Input, Layout, ProfileBindings, ScriptedInput,
            TypedKey, declared_devices,
        };

        let mut session = boot_sc(SmsBoard::Sc3000Ntsc);
        // 1. Typing mode with legacy binding `input.sc-keyboard.0.18` (S -> Keypad 0 = 0x62)
        //    and Right Shift (0xe5 -> SHIFT = 0x6b) + PanelKeys (RESET = 0x70).
        let mut profiles = ProfileBindings::default();
        assert!(
            profiles
                .declared
                .read("input.sc-keyboard.0.18", r#"{"Key":98}"#)
        );
        let mut script = ScriptedInput::default();
        for usage in [0x62, 0xe5] {
            script.push(
                0,
                ControlChange {
                    control: Control::Key(usage),
                    pressed: true,
                },
            );
        }
        let mut input = Input::for_layout(
            ScDesk {
                script,
                typed: Vec::new(),
                typing: true,
            },
            Layout::MasterSystem.defaults(),
            Layout::MasterSystem,
        )
        .declares(Declares::Mixed);
        input.set_discrete_board(true);
        input.set_profiles(profiles);
        input.observe_declared(&declared_devices(session.ports()));
        assert!(input.reads_matrix());
        input.set_panel_keys(DevicePath::CONSOLE, KeySet::EMPTY.with(SC_RESET));
        let mut events = Vec::new();
        input
            .latch(0, session.cut(), [Some(1); 2], |ev| {
                events.push(ev.kind.clone());
                session.push_event(ev)
            })
            .unwrap();
        assert!(events.contains(&HostEventKind::Keys {
            path: DevicePath::CONSOLE,
            down: KeySet::EMPTY.with(0x12).with(0x6b).with(SC_RESET),
        }));

        // 2. Character layout: typing `"` on any host layout maps to SC-3000 SHIFT + 2 (0x10).
        let mut char_profiles = ProfileBindings::default();
        assert!(
            char_profiles
                .declared
                .read("input.sc-keyboard.console.layout", "character")
        );
        let mut char_input = Input::for_layout(
            ScDesk {
                script: ScriptedInput::default(),
                typed: vec![(
                    0,
                    TypedKey {
                        control: Control::Key(0x34),
                        character: Some('"'),
                        pressed: true,
                    },
                )],
                typing: true,
            },
            Layout::MasterSystem.defaults(),
            Layout::MasterSystem,
        )
        .declares(Declares::Mixed);
        char_input.set_profiles(char_profiles);
        char_input.observe_declared(&declared_devices(session.ports()));
        let mut char_events = Vec::new();
        char_input
            .latch(0, session.cut(), [Some(1); 2], |ev| {
                char_events.push(ev.kind.clone());
                Ok(())
            })
            .unwrap();
        assert!(char_events.contains(&HostEventKind::Keys {
            path: DevicePath::CONSOLE,
            down: KeySet::EMPTY.with(0x10).with(0x6b),
        }));
    }
}
