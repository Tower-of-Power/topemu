// SPDX-License-Identifier: MPL-2.0
//! Atomic guest input admission and state I/O for the native session.

use top_a8::{console::ConsoleKey, controller::ControllerDevice};
use top_cart::a8::Slot as CartSlot;
use top_core::System;
use top_state::{
    Scratch, Slot, StateError,
    file::{self, Directory, LoadReport, MediaPolicy},
};
use top_time::Time;

use crate::{
    A8, ConsoleInput, ControllerInput, ControllerKind, InputError, KeyboardInput, Machine,
    input::PanelInput, machine::MAX_CUT, run::owner::KEY,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GuestInput {
    Console(ConsoleInput),
    Keyboard(KeyboardInput),
    Controller(ControllerInput),
}

/// A held contact or controller position applied at the published cut.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GuestLevel {
    Console(ConsoleInput),
    Key(crate::MatrixKey, bool),
    Modifier(crate::KeyboardModifier, bool),
    Controller(ControllerInput),
}

/// One console key as the machine has it at a cut.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ConsoleContact {
    pub pressed: bool,
    /// Its release is already queued: a power-on holds a key until then.
    pub releasing: bool,
}

pub trait A8SessionExt {
    /// Fit released devices on the cold launch before admitting input.
    ///
    /// # Errors
    /// Refuses a running, provisional or previously edited machine.
    fn a8_fit_boot_ports(&mut self, ports: [ControllerKind; 2]) -> Result<(), StateError>;

    /// Admit already ordered legacy events and apply declared levels at the cut.
    ///
    /// # Errors
    /// Invalid ticks, ports and queue overflow leave both input queues intact.
    fn a8_admit_batch(
        &mut self,
        events: &[(Time, GuestInput)],
        levels: &[GuestLevel],
    ) -> Result<(), InputError>;

    /// Replace physical cartridge patches at a retained cut.
    fn a8_replace_rom_patches(&mut self, writes: &[(usize, u8)]) -> bool;

    /// Apply byte freezes to physical RAM without touching the I/O bus.
    ///
    /// # Errors
    /// Refuses a provisional cut.
    fn a8_apply_ram_patches(
        &mut self,
        writes: impl Iterator<Item = (u16, u8)>,
    ) -> Result<(), StateError>;

    fn a8_port(&self, port: usize) -> Option<ControllerKind>;

    fn a8_controller(&self, port: usize) -> Option<ControllerDevice>;

    fn a8_reset_pressed(&self) -> bool;

    /// Whether the keyboard peripheral is attached.
    fn a8_keyboard_connected(&self) -> bool;

    /// The matrix and KR2 switches physically held at this cut.
    fn a8_keyboard_contacts(&self) -> (u64, u8);

    /// Start, Select and Option at the present cut.
    fn a8_console_contacts(&self) -> [ConsoleContact; 3];

    /// # Errors
    /// Returns the canonical File codec's capacity or layout error.
    fn a8_file_requirements(
        &self,
        scratch: &mut Scratch<Machine>,
    ) -> Result<(usize, usize), file::Error>;

    /// # Errors
    /// Refuses a short buffer or an invalid machine cut.
    fn a8_save_file(
        &self,
        output: &mut [u8],
        scratch: &mut Scratch<Machine>,
    ) -> Result<usize, file::Error>;

    /// # Errors
    /// Refuses incompatible or invalid states before replacing the live cut.
    fn a8_load_file(
        &mut self,
        input: &[u8],
        scratch: &mut Scratch<Machine>,
        directory: &mut Directory,
    ) -> Result<LoadReport, file::Error>;

    /// Restore the entry slot of a discarded prediction.
    ///
    /// # Errors
    /// Refuses an invalid or foreign recovery slot.
    fn a8_discard_prediction(&mut self, slot: &mut Slot<Machine>) -> Result<(), StateError>;
}

impl A8SessionExt for System<A8> {
    fn a8_fit_boot_ports(&mut self, ports: [ControllerKind; 2]) -> Result<(), StateError> {
        let history = self.history_stamp();
        if history.cut() != Time::md(0) || history.epoch() != 0 || history.admissions() != 0 {
            return Err(StateError::InvalidScalar);
        }
        self.access(&KEY).admit(|machine| {
            machine.controllers.fit_boot_ports(ports);
            machine.ports = machine.controllers.devices();
            machine.publish_triggers();
            machine.drive_pots();
            machine.schedule_guns(0);
            Ok(())
        })
    }

    fn a8_admit_batch(
        &mut self,
        events: &[(Time, GuestInput)],
        levels: &[GuestLevel],
    ) -> Result<(), InputError> {
        let cut = self.cut();
        if events
            .iter()
            .any(|(at, _)| at.domain != cut.domain || at.edge < cut.edge || at.edge > MAX_CUT)
        {
            return Err(InputError::Time);
        }
        if levels
            .iter()
            .any(|level| matches!(level, GuestLevel::Controller(input) if input.port >= 2))
        {
            return Err(InputError::Port);
        }
        self.access(&KEY).admit(|machine| {
            let mut panel = machine.inputs;
            let mut controllers = machine.controllers;
            for &(at, input) in events {
                match input {
                    GuestInput::Console(input) => {
                        panel.insert(at.edge, PanelInput::Console(input))?;
                    }
                    GuestInput::Keyboard(input) => {
                        panel.insert(at.edge, PanelInput::Keyboard(input))?;
                    }
                    GuestInput::Controller(input) => controllers.insert(at.edge, input)?,
                }
            }
            for &level in levels {
                match level {
                    GuestLevel::Console(input) => {
                        // A queued release owns the boot contact, including
                        // when the queue came from a saved state.
                        if !panel.releases(input.key) {
                            panel.reset_pending |=
                                machine.console.set_key(input.key, input.pressed);
                            machine.publish_console();
                        }
                    }
                    GuestLevel::Key(key, pressed) => machine.keyboard.set_key(key, pressed),
                    GuestLevel::Modifier(modifier, pressed) => {
                        machine.keyboard.set_modifier(modifier, pressed);
                    }
                    GuestLevel::Controller(input) => controllers.apply(input),
                }
            }
            machine.inputs = panel;
            machine.controllers = controllers;
            if levels
                .iter()
                .any(|level| matches!(level, GuestLevel::Controller(_)))
            {
                machine.publish_controllers();
                machine.drive_pots();
            }
            Ok(())
        })
    }

    fn a8_replace_rom_patches(&mut self, writes: &[(usize, u8)]) -> bool {
        let mut access = self.access(&KEY);
        if access.canonical().is_err() {
            return false;
        }
        // Like the cartridge bytes, the host overlay is outside the state
        // layout. Replacing it leaves the mapper and debugger history intact.
        access.with_auxiliary(|machine| match machine.board.primary_mut() {
            CartSlot::Mounted(cart) => cart.replace_rom_patches(writes),
            CartSlot::Empty => writes.is_empty(),
        })
    }

    fn a8_apply_ram_patches(
        &mut self,
        writes: impl Iterator<Item = (u16, u8)>,
    ) -> Result<(), StateError> {
        let mut access = self.access(&KEY);
        access.canonical()?;
        // Field freezes are recurring host writes. Speculative passes may
        // discard their bytes without changing debugger admission history.
        access.drive(|machine| {
            let ram = machine.board.ram_mut();
            for (address, value) in writes {
                let _ = ram.set(usize::from(address), value);
            }
        });
        Ok(())
    }

    fn a8_keyboard_connected(&self) -> bool {
        self.machine().keyboard.connected()
    }

    fn a8_keyboard_contacts(&self) -> (u64, u8) {
        self.machine().keyboard.contacts()
    }

    fn a8_console_contacts(&self) -> [ConsoleContact; 3] {
        let machine = self.machine();
        let open = machine.console.consol_levels();
        [ConsoleKey::Start, ConsoleKey::Select, ConsoleKey::Option].map(|key| ConsoleContact {
            pressed: open & (1 << (key as u8)) == 0,
            releasing: machine.inputs.releases(key),
        })
    }

    fn a8_controller(&self, port: usize) -> Option<ControllerDevice> {
        self.machine().ports.get(port).copied()
    }

    fn a8_reset_pressed(&self) -> bool {
        self.machine().console.reset_pressed()
    }

    fn a8_port(&self, port: usize) -> Option<ControllerKind> {
        Some(match self.a8_controller(port)? {
            ControllerDevice::Empty => ControllerKind::Empty,
            ControllerDevice::Joystick(_) => ControllerKind::Joystick,
            ControllerDevice::Paddles(_) => ControllerKind::Paddles,
            ControllerDevice::Xg1(_) => ControllerKind::LightGun,
            ControllerDevice::Trackball(_) => return None,
        })
    }

    fn a8_file_requirements(
        &self,
        scratch: &mut Scratch<Machine>,
    ) -> Result<(usize, usize), file::Error> {
        self.machine()
            .params
            .with_file_identity(|id| file::buffer_requirements(self.state(), id, scratch))
    }

    fn a8_save_file(
        &self,
        output: &mut [u8],
        scratch: &mut Scratch<Machine>,
    ) -> Result<usize, file::Error> {
        self.machine()
            .params
            .with_file_identity(|id| file::encode(self.state(), id, output, scratch))
    }

    fn a8_load_file(
        &mut self,
        input: &[u8],
        scratch: &mut Scratch<Machine>,
        directory: &mut Directory,
    ) -> Result<LoadReport, file::Error> {
        let params = self.machine().params.copy_for_file();
        params.with_file_identity(|id| {
            self.access(&KEY).replace_state(|state| {
                file::decode(state, id, input, scratch, directory, MediaPolicy::Require)
            })
        })
    }

    fn a8_discard_prediction(&mut self, slot: &mut Slot<Machine>) -> Result<(), StateError> {
        self.access(&KEY).restore_recovery(slot)
    }
}
