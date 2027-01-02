// SPDX-License-Identifier: MPL-2.0
//! Arcade kernel composition. Tick targets are exclusive and the synthetic
//! board can stop at every tick without speculative execution.

use crate::{
    ArcadeMachine as Machine, BoardId, CabinetInput, LoadedRegions, Parameters, Scalars, Sink,
    atarisy2,
    debug::{Debuggable, EditError, Retain, Stops},
    drivers::{atomiswave, model1, naomi, psikyo_sh2, zn1_capcom},
    frogger, irem_m52, test_board,
};
use alloc::vec::Vec;
use core::num::NonZeroU64;
use top_core::{
    CdMedia, Composition, Exec, Execution, Inspect, MachineOwner, Observer, Resource,
    ResourceTable, Rewind, RuleMatch, RunOutcome, System, TableKind,
    run::{StopWorkspace, run_stoppable},
};
use top_state::{
    Form, Scratch, Slot, StateError, Synced,
    file::{self, Directory, LoadReport, MediaPolicy, SessionChunk},
    xxh64,
};
use top_time::{DomainId, Time};

static TABLE: ResourceTable =
    ResourceTable::exact::<1, { Resource::Global as usize + 1 }>(|seed| {
        xxh64(seed, b"ARCD single board master v1")
    });

pub struct Arcade;

/// What the durable memories of a board held when it was last off. A memory
/// without an image starts as its set or its driver says.
#[derive(Clone, Copy, Debug, Default)]
pub struct KeptMemory<'a> {
    /// The memory that the driver declares first, a battery RAM on most boards.
    pub battery: Option<&'a [u8]>,
    /// The mainboard serial EEPROM.
    pub eeprom: Option<&'a [u8]>,
    /// The serial EEPROM of the NAOMI MIE.
    pub eeprom_mie: Option<&'a [u8]>,
    /// The serial memory of a NAOMI cartridge.
    pub cart_serial: Option<&'a [u8]>,
}

impl KeptMemory<'_> {
    /// Whether the board has every memory with an image, apart from the battery
    /// RAM, which each driver checks.
    fn fits(&self, board: BoardId) -> bool {
        match board {
            BoardId::Naomi => true,
            BoardId::Model1 => self.eeprom_mie.is_none() && self.cart_serial.is_none(),
            _ => self.eeprom.is_none() && self.eeprom_mie.is_none() && self.cart_serial.is_none(),
        }
    }
}

/// Whether there is a byte for each bank of switches, and each bank has it.
fn accepts_dips(game: &crate::GameDef, dips: &[u8]) -> bool {
    let banks = game.driver.dips;
    banks.len() == dips.len()
        && banks
            .iter()
            .zip(dips)
            .all(|(bank, &bits)| bank.accepts(bits))
}

/// Refuses storage or switches that the board does not have, and the name of a
/// known game on another board.
fn check_launch(
    game: &crate::GameDef,
    dips: &[u8],
    saves: &KeptMemory<'_>,
) -> Result<(), StateError> {
    if !saves.fits(game.driver.board_id) {
        return Err(StateError::InvalidScalar);
    }
    if crate::REGISTRY
        .game(game.set.set_name)
        .is_some_and(|known| known.driver.board_id != game.driver.board_id)
    {
        return Err(StateError::Identity);
    }
    if !accepts_dips(game, dips) {
        return Err(StateError::InvalidScalar);
    }
    Ok(())
}

impl Arcade {
    /// Start a game after validating all DIP banks in declaration order.
    ///
    /// # Errors
    /// Refuses a bank count or setting the driver does not declare, or a
    /// battery or state layout rejected by the board.
    pub fn from_game(
        game: &'static crate::GameDef,
        regions: &LoadedRegions,
        dips: &[u8],
        kept: Option<&[u8]>,
        instance: NonZeroU64,
    ) -> Result<System<Self>, StateError> {
        Self::from_game_with_eeprom(game, regions, dips, kept, None, instance)
    }

    /// Start with independent retained battery and serial memory images.
    ///
    /// # Errors
    /// Rejects incompatible storage, switches, media or state layout.
    pub fn from_game_with_eeprom(
        game: &'static crate::GameDef,
        regions: &LoadedRegions,
        dips: &[u8],
        kept: Option<&[u8]>,
        eeprom: Option<&[u8]>,
        instance: NonZeroU64,
    ) -> Result<System<Self>, StateError> {
        let kept = KeptMemory {
            battery: kept,
            eeprom,
            ..KeptMemory::default()
        };
        Self::from_game_with_saves(game, regions, dips, kept, instance)
    }

    /// Start with an independent image for each durable memory of the board.
    ///
    /// # Errors
    /// Rejects incompatible storage, switches, media or state layout.
    pub fn from_game_with_saves(
        game: &'static crate::GameDef,
        regions: &LoadedRegions,
        dips: &[u8],
        saves: KeptMemory<'_>,
        instance: NonZeroU64,
    ) -> Result<System<Self>, StateError> {
        check_launch(game, dips, &saves)?;
        let KeptMemory {
            battery: kept,
            eeprom,
            eeprom_mie,
            cart_serial,
        } = saves;
        match (game.driver.board_id, dips) {
            (BoardId::TestBoard, [bank]) => {
                Self::power_on(BoardId::TestBoard, regions, *bank, kept, instance)
            }
            (BoardId::System32, [bank]) => Self::start(
                Machine::System32(crate::drivers::system32::Cabinet::new(
                    game, regions, *bank, kept,
                )?),
                instance,
            ),
            (BoardId::Cps1, [a, b, c]) if kept.is_none() => Self::start(
                Machine::Cps1(crate::drivers::cps1::Cabinet::new(
                    game,
                    regions,
                    [*a, *b, *c],
                )?),
                instance,
            ),
            (BoardId::Cps2, []) => Self::start(
                Machine::Cps2(crate::drivers::cps2::Cabinet::new(game, regions, kept)?),
                instance,
            ),
            (BoardId::Cps3, []) => Self::from_cps3(
                game,
                regions,
                crate::drivers::cps3::Saves {
                    eeprom: kept,
                    ..Default::default()
                },
                None,
                instance,
            ),
            (BoardId::Frogger, [bank]) if kept.is_none() => Self::start(
                Machine::Frogger(frogger::Frogger::new(game, regions, *bank)?),
                instance,
            ),
            (BoardId::IremM52, [a, b]) if kept.is_none() => Self::start(
                Machine::IremM52(irem_m52::Cabinet::new(game, regions, [*a, *b])?),
                instance,
            ),
            (BoardId::Model1, [a, b, c]) => Self::start(
                Machine::Model1(model1::Cabinet::new(
                    game,
                    regions,
                    [*a, *b, *c],
                    kept,
                    eeprom,
                )?),
                instance,
            ),
            (BoardId::Atomiswave, [bank]) => {
                let saves = atomiswave::Saves {
                    sram: kept,
                    boot_flash: None,
                };
                Self::from_atomiswave(game, regions, *bank, saves, instance)
            }
            (BoardId::MidwayYUnit | BoardId::MidwayTUnit | BoardId::MidwayWolfUnit, [a, b]) => {
                Self::start(
                    crate::drivers::midway::mount(game, regions, [*a, *b], kept)?,
                    instance,
                )
            }
            (BoardId::AtariSystem2, [a, b]) => Self::start(
                Machine::AtariSystem2(atarisy2::Cabinet::new(game, regions, [*a, *b], kept)?),
                instance,
            ),
            (BoardId::Naomi, [bank]) => {
                let saves = naomi::Saves {
                    sram: kept,
                    eeprom_main: eeprom,
                    eeprom_mie,
                    cart_serial,
                };
                Self::from_naomi(game, regions, *bank, saves, instance)
            }
            (BoardId::PsikyoSh2, [] | [_]) => Self::start(
                Machine::PsikyoSh2(psikyo_sh2::Cabinet::new(game, regions, dips, kept)?),
                instance,
            ),
            (BoardId::Zn1Capcom, [bank]) => Self::start(
                Machine::Zn1Capcom(zn1_capcom::Cabinet::new(game, regions, *bank, kept)?),
                instance,
            ),
            _ => Err(StateError::InvalidScalar),
        }
    }

    /// Mount the cabinet settings and cartridge images before the first SH-2
    /// edge, with the disc of a set that installs from one.
    ///
    /// # Errors
    /// Rejects unsupported cartridges, mismatched regions, invalid saves, a
    /// missing disc and a disc for a set without one.
    pub fn from_cps3(
        game: &'static crate::GameDef,
        regions: &LoadedRegions,
        saves: crate::drivers::cps3::Saves<'_>,
        disc: Option<CdMedia>,
        instance: NonZeroU64,
    ) -> Result<System<Self>, StateError> {
        Self::start(
            Machine::Cps3(crate::drivers::cps3::Cabinet::new(
                game, regions, saves, disc,
            )?),
            instance,
        )
    }

    /// Mount an Atomiswave cabinet with its battery SRAM and the changes of its
    /// boot flash.
    ///
    /// # Errors
    /// Refuses another board, invalid SW1 switches, a cartridge that the driver
    /// refuses, a missing firmware or a save that does not fit it.
    pub fn from_atomiswave(
        game: &'static crate::GameDef,
        regions: &LoadedRegions,
        dips: u8,
        saves: atomiswave::Saves<'_>,
        instance: NonZeroU64,
    ) -> Result<System<Self>, StateError> {
        if game.driver.board_id != BoardId::Atomiswave
            || !game.driver.dips.first().is_some_and(|b| b.accepts(dips))
        {
            return Err(StateError::InvalidScalar);
        }
        Self::start(
            Machine::Atomiswave(atomiswave::Cabinet::new(game, regions, dips, saves)?),
            instance,
        )
    }

    /// Mount a NAOMI cabinet with independent saves of the 32 KiB battery SRAM,
    /// both 93C46 EEPROMs (mainboard ×16 and MIE ×8) and the cartridge `X76F100`.
    ///
    /// # Errors
    /// Refuses a set with a device that has no model, invalid SW1 switches, a
    /// missing boot EPROM, or wrong-length save images.
    pub fn from_naomi(
        game: &'static crate::GameDef,
        regions: &LoadedRegions,
        dips: u8,
        saves: naomi::Saves<'_>,
        instance: NonZeroU64,
    ) -> Result<System<Self>, StateError> {
        if game.driver.board_id != BoardId::Naomi
            || !game.driver.dips.first().is_some_and(|b| b.accepts(dips))
        {
            return Err(StateError::InvalidScalar);
        }
        Self::start(
            Machine::Naomi(naomi::Cabinet::new(game, regions, dips, saves)?),
            instance,
        )
    }

    /// Start a driver on its own time grid with verified regions and battery.
    ///
    /// # Errors
    /// Rejects invalid DIP bits, an incompatible battery or an invalid state layout.
    pub fn power_on(
        board: BoardId,
        regions: &LoadedRegions,
        dips: u8,
        kept: Option<&[u8]>,
        instance: NonZeroU64,
    ) -> Result<System<Self>, StateError> {
        let machine = match board {
            BoardId::Cps1
            | BoardId::Cps2
            | BoardId::Cps3
            | BoardId::System32
            | BoardId::Model1
            | BoardId::MidwayYUnit
            | BoardId::MidwayTUnit
            | BoardId::MidwayWolfUnit
            | BoardId::IremM52
            | BoardId::AtariSystem2
            | BoardId::PsikyoSh2
            | BoardId::Zn1Capcom => {
                return Err(StateError::InvalidScalar);
            }
            BoardId::Atomiswave => {
                return Self::from_game(
                    &atomiswave::DIAGNOSTIC_GAME,
                    regions,
                    &[dips],
                    kept,
                    instance,
                );
            }
            BoardId::Naomi => {
                let game = if regions.get(top_arcade::romset::naomi::CART_ROM).is_some() {
                    &naomi::DIAGNOSTIC_GAME
                } else {
                    &naomi::NO_CARTRIDGE
                };
                return Self::from_game(game, regions, &[dips], kept, instance);
            }
            BoardId::Frogger => {
                return Self::from_game(&frogger::GAME, regions, &[dips], kept, instance);
            }
            BoardId::TestBoard => {
                if !test_board::DIPS.accepts(dips) {
                    return Err(StateError::InvalidScalar);
                }
                let nvram = match kept {
                    Some(bytes) => bytes.try_into().map_err(|_| StateError::InvalidScalar)?,
                    None => [0; test_board::NVRAM_LEN],
                };
                let params = Parameters::new(
                    test_board::GAME.driver,
                    &[dips],
                    regions,
                    crate::state::DriverConfig::Test,
                );
                Machine::TestBoard(test_board::TestBoard::new(&params, nvram))
            }
        };
        Self::start(machine, instance)
    }
    pub(crate) fn start(
        machine: Machine,
        instance: NonZeroU64,
    ) -> Result<System<Self>, StateError> {
        let params = *machine.params();
        let identity = params.identity();
        let mut synced = Synced::new(machine, instance, &identity)?;
        synced.set_cut(Time::arcade(0));
        Ok(System::from_synced(synced))
    }
}

impl Composition for Arcade {
    type Machine = Machine;
    const REFERENCE_DOMAIN: DomainId = DomainId::Arcade;
    fn reference_bounds(machine: &Machine, from: Time, target: Time) -> Option<(u64, u64)> {
        let horizon = match machine {
            Machine::Cps3(_) => top_arcade_cps3::HORIZON,
            Machine::Zn1Capcom(_) => zn1_capcom::HORIZON - 1,
            _ => u64::MAX,
        };
        (from.domain == DomainId::Arcade
            && target.domain == DomainId::Arcade
            && from.edge <= target.edge
            && target.edge <= horizon)
            .then_some((from.edge, target.edge))
    }
    fn table(_: TableKind) -> &'static ResourceTable {
        &TABLE
    }
    fn scalar_seed(machine: &Machine) -> Scalars {
        machine.scalars()
    }
    fn run<X: Exec>(machine: &mut Machine, exec: &mut Execution<'_, X>, _: u64) {
        machine.advance(exec, &mut ());
    }
}

mod owner {
    pub struct Key(());
    pub(super) const KEY: Key = Key(());
}
impl MachineOwner for Arcade {
    type Key = owner::Key;
}
impl Machine {
    #[must_use]
    pub const fn resource_table() -> &'static ResourceTable {
        &TABLE
    }
}
/// Host access to a Arcade system at its published cut.
pub trait ArcadeExt {
    /// What the player holds from the cut on.
    ///
    /// # Errors
    /// Refuses a provisional machine or undefined player bits.
    fn arcade_set_inputs(&mut self, inputs: CabinetInput) -> Result<(), StateError>;

    /// Sample the System 32 board test contact and driving axes at this cut.
    ///
    /// # Errors
    /// Refuses a provisional machine or a different board.
    fn arcade_set_system32_panel(
        &mut self,
        panel: crate::drivers::system32::Panel,
    ) -> Result<(), StateError>;

    /// Hold exactly these keys of a Mahjong panel from the cut on. See
    /// [`psikyo_sh2::MAHJONG_KEYS`](crate::drivers::psikyo_sh2::MAHJONG_KEYS).
    ///
    /// # Errors
    /// Refuses a provisional machine, a cabinet without the panel and unknown
    /// keys.
    fn arcade_set_mahjong_keys(&mut self, keys: u32) -> Result<(), StateError>;

    /// Sample the wheel and pedals at the current published cut.
    ///
    /// # Errors
    /// Rejects provisional machines and cabinets without the driving panel.
    fn arcade_set_driving_inputs(&mut self, axes: model1::DrivingInputs) -> Result<(), StateError>;

    /// Sets the two axes of an Atari System 2 handlebar, X first.
    ///
    /// # Errors
    /// Refuses a provisional machine or a different board.
    fn arcade_set_yoke(&mut self, axes: [u8; 2]) -> Result<(), StateError>;

    /// Sets the wheel speed and the pedal of a driver of an Atari System 2
    /// cabinet.
    ///
    /// # Errors
    /// Refuses a provisional machine, a cabinet without this driver or a
    /// pedal value past the floor.
    fn arcade_set_wheel(&mut self, driver: usize, controls: [u8; 2]) -> Result<(), StateError>;

    /// Turns the Proved paths of the board on or off at this cut. It is a
    /// host choice: inputs, state and identity stay the same.
    ///
    /// # Errors
    /// Refuses a provisional machine and a board without such paths.
    fn arcade_set_balanced(&mut self, on: bool) -> Result<(), StateError>;

    /// Presses the reset button.
    ///
    /// # Errors
    /// Refuses a provisional machine.
    fn arcade_reset(&mut self) -> Result<(), StateError>;

    /// Runs to the exclusive target and gives picture and sound to `sink`.
    ///
    /// When the host cannot read the disc, the outcome is a media fault at the
    /// target: the cabinet has run up to there with its drive standing still.
    /// Every later run ends the same way until a state is loaded.
    fn run_arcade_with_output<X: Exec>(
        &mut self,
        exec: &mut X,
        target: Time,
        recovery: &mut Slot<Machine>,
        sink: &mut impl Sink,
    ) -> RunOutcome<<X::Obs as Observer>::Reason>
    where
        X::Obs: Rewind;

    /// Runs to the exclusive target or to the first stop that the observer
    /// asks for.
    ///
    /// The run is refused as a policy error for a board without debugger
    /// access.
    fn run_arcade_stoppable<O, R, S>(
        &mut self,
        inspect: &mut Inspect<O>,
        target: Time,
        workspace: StopWorkspace<'_, Machine>,
        output: &mut S,
    ) -> RunOutcome<R>
    where
        O: Observer<Reason = Vec<RuleMatch<R>>> + Rewind,
        S: Retain;

    /// Changes memories or registers at the cut.
    ///
    /// # Errors
    /// Returns the error of `edit`, or `Busy` for a provisional machine and
    /// `Invalid` for a board without debugger access. `edit` must leave the
    /// board as it was when it fails.
    fn arcade_edit(
        &mut self,
        edit: impl FnOnce(&mut dyn Debuggable) -> Result<(), EditError>,
    ) -> Result<(), EditError>;

    /// Buffer length and directory entries of a state file.
    ///
    /// # Errors
    /// Returns the file codec's capacity or layout error.
    fn arcade_file_requirements(
        &self,
        scratch: &mut Scratch<Machine>,
    ) -> Result<(usize, usize), file::Error>;

    /// Writes a state file with the chunks of the session after the
    /// machine's, and returns its length.
    ///
    /// # Errors
    /// Refuses a short buffer, a provisional machine or a chunk key that is
    /// not a session's.
    fn arcade_save_file(
        &self,
        output: &mut [u8],
        scratch: &mut Scratch<Machine>,
        chunks: &[SessionChunk<'_>],
    ) -> Result<usize, file::Error>;

    /// Replaces the machine's state with a state file.
    ///
    /// # Errors
    /// Refuses an incompatible or invalid state and leaves the machine
    /// alone.
    fn arcade_load_file(
        &mut self,
        input: &[u8],
        scratch: &mut Scratch<Machine>,
        directory: &mut Directory,
    ) -> Result<LoadReport, file::Error>;

    /// Digest of the launch: model, media, wiring and behaviour epoch.
    fn arcade_fingerprint(&self) -> [u8; 16];

    /// Length of the state image of [`ArcadeExt::arcade_encode`].
    fn arcade_positional_len(&self) -> usize;

    /// Writes the state in the compact form of this build, for rewind.
    ///
    /// # Errors
    /// Refuses a short buffer or a provisional machine.
    fn arcade_encode(
        &self,
        output: &mut [u8],
        scratch: &mut Scratch<Machine>,
    ) -> Result<(), StateError>;

    /// Replaces the machine's state with a compact image.
    ///
    /// # Errors
    /// Refuses an incompatible or invalid image and leaves the machine
    /// alone.
    fn arcade_decode(
        &mut self,
        input: &[u8],
        scratch: &mut Scratch<Machine>,
    ) -> Result<(), StateError>;
}

impl ArcadeExt for System<Arcade> {
    fn arcade_set_system32_panel(
        &mut self,
        panel: crate::drivers::system32::Panel,
    ) -> Result<(), StateError> {
        self.access(&owner::KEY).admit(|machine| {
            let Machine::System32(c) = machine else {
                return Err(StateError::Identity);
            };
            c.set_panel(panel);
            Ok(())
        })
    }

    fn arcade_set_mahjong_keys(&mut self, keys: u32) -> Result<(), StateError> {
        self.access(&owner::KEY).admit(|machine| {
            let Machine::PsikyoSh2(c) = machine else {
                return Err(StateError::Identity);
            };
            c.set_mahjong(keys)
        })
    }

    fn arcade_set_inputs(&mut self, inputs: CabinetInput) -> Result<(), StateError> {
        self.access(&owner::KEY)
            .admit(|machine| machine.set_inputs(inputs))
    }

    fn arcade_set_driving_inputs(&mut self, axes: model1::DrivingInputs) -> Result<(), StateError> {
        self.access(&owner::KEY).admit(|machine| match machine {
            Machine::Model1(c) => c.set_driving_inputs(axes),
            _ => Err(StateError::InvalidScalar),
        })
    }

    fn arcade_set_yoke(&mut self, axes: [u8; 2]) -> Result<(), StateError> {
        self.access(&owner::KEY).admit(|machine| {
            let Machine::AtariSystem2(c) = machine else {
                return Err(StateError::Identity);
            };
            if c.set_yoke(axes) {
                Ok(())
            } else {
                Err(StateError::InvalidScalar)
            }
        })
    }

    fn arcade_set_wheel(&mut self, driver: usize, controls: [u8; 2]) -> Result<(), StateError> {
        self.access(&owner::KEY).admit(|machine| {
            let Machine::AtariSystem2(c) = machine else {
                return Err(StateError::Identity);
            };
            if c.set_wheel(driver, controls) {
                Ok(())
            } else {
                Err(StateError::InvalidScalar)
            }
        })
    }

    fn arcade_set_balanced(&mut self, on: bool) -> Result<(), StateError> {
        self.access(&owner::KEY).admit(|machine| {
            match machine {
                Machine::Cps3(c) => c.board.set_balanced(on),
                Machine::System32(c) => c.board.set_balanced(on),
                Machine::PsikyoSh2(c) => c.board.set_balanced(on),
                Machine::Atomiswave(c) => c.set_balanced(on),
                Machine::Naomi(c) => c.set_balanced(on),
                _ => return Err(StateError::Identity),
            }
            Ok(())
        })
    }

    fn arcade_reset(&mut self) -> Result<(), StateError> {
        self.access(&owner::KEY).admit(|machine| {
            machine.reset();
            Ok(())
        })
    }

    fn run_arcade_with_output<X: Exec>(
        &mut self,
        exec: &mut X,
        target: Time,
        recovery: &mut Slot<Machine>,
        sink: &mut impl Sink,
    ) -> RunOutcome<<X::Obs as Observer>::Reason>
    where
        X::Obs: Rewind,
    {
        let from = self.cut();
        if Arcade::reference_bounds(self.machine(), from, target).is_none() {
            return RunOutcome::InvalidTarget;
        }
        if exec.stopping() {
            return RunOutcome::InvalidPolicy;
        }
        if let Err(error) = self
            .state()
            .canonical()
            .and_then(|()| recovery.check(self.state()))
        {
            return RunOutcome::StateError(error);
        }
        if from == target {
            return RunOutcome::Reached(from);
        }
        let mut access = self.access(&owner::KEY);
        let mut pass = access.begin_pass();
        let mut run = Execution::new_reference(exec, target, &TABLE);
        pass.machine_mut().advance(&mut run, sink);
        let fault = pass.machine_mut().media_fault().cloned();
        pass.commit(target);
        match fault {
            Some(fault) => RunOutcome::MediaFault { cut: target, fault },
            None => RunOutcome::Reached(target),
        }
    }

    fn run_arcade_stoppable<O, R, S>(
        &mut self,
        inspect: &mut Inspect<O>,
        target: Time,
        workspace: StopWorkspace<'_, Machine>,
        output: &mut S,
    ) -> RunOutcome<R>
    where
        O: Observer<Reason = Vec<RuleMatch<R>>> + Rewind,
        S: Retain,
    {
        if self.machine().debuggable().is_none() {
            return RunOutcome::InvalidPolicy;
        }
        let mut stops = Stops { output };
        run_stoppable(self, &owner::KEY, inspect, target, workspace, &mut stops)
    }

    fn arcade_edit(
        &mut self,
        edit: impl FnOnce(&mut dyn Debuggable) -> Result<(), EditError>,
    ) -> Result<(), EditError> {
        let mut result = Err(EditError::Busy);
        // A provisional machine is refused before the edit runs.
        let _ = self.access(&owner::KEY).admit(|machine| {
            result = machine
                .debuggable_mut()
                .map_or(Err(EditError::Invalid), edit);
            result.map_err(|_| StateError::InvalidScalar)
        });
        result
    }

    fn arcade_file_requirements(
        &self,
        scratch: &mut Scratch<Machine>,
    ) -> Result<(usize, usize), file::Error> {
        self.machine()
            .params()
            .with_file_identity(|id| file::buffer_requirements(self.state(), id, scratch))
    }

    fn arcade_save_file(
        &self,
        output: &mut [u8],
        scratch: &mut Scratch<Machine>,
        chunks: &[SessionChunk<'_>],
    ) -> Result<usize, file::Error> {
        self.machine().params().with_file_identity(|id| {
            file::encode_with_session(self.state(), id, output, scratch, chunks)
        })
    }

    fn arcade_load_file(
        &mut self,
        input: &[u8],
        scratch: &mut Scratch<Machine>,
        directory: &mut Directory,
    ) -> Result<LoadReport, file::Error> {
        let params = *self.machine().params();
        params.with_file_identity(|id| {
            self.access(&owner::KEY).replace_state(|state| {
                file::decode(state, id, input, scratch, directory, MediaPolicy::Require)
            })
        })
    }

    fn arcade_fingerprint(&self) -> [u8; 16] {
        self.machine().identity().fingerprint
    }

    fn arcade_positional_len(&self) -> usize {
        top_state::size_bound(self.state())
    }

    fn arcade_encode(
        &self,
        output: &mut [u8],
        scratch: &mut Scratch<Machine>,
    ) -> Result<(), StateError> {
        top_state::encode(self.state(), Form::Positional, output, scratch)
    }

    fn arcade_decode(
        &mut self,
        input: &[u8],
        scratch: &mut Scratch<Machine>,
    ) -> Result<(), StateError> {
        self.access(&owner::KEY)
            .replace_state(|state| top_state::decode(state, Form::Positional, input, scratch))
    }
}

/// Makes an Atomiswave cabinet bring every clock up to the present before each
/// part, as the reference for its clocks that run free.
#[cfg(test)]
pub(crate) fn settle_atomiswave_each_part(system: &mut System<Arcade>) -> Result<(), StateError> {
    system.access(&owner::KEY).edit(|machine| {
        let Machine::Atomiswave(cabinet) = machine else {
            return Err(StateError::InvalidScalar);
        };
        cabinet.settle_each_part = true;
        Ok(((), false))
    })
}
