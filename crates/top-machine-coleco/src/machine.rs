// SPDX-License-Identifier: MPL-2.0
//! The console with its processor, and host access at a cut.

extern crate alloc;

use alloc::{sync::Arc, vec::Vec};

use top_bus::{
    Observer,
    av::{Field, FieldWriter, FrameSink, Retain},
};
use top_core::{
    Exec, Inspect, Rewind, RuleMatch, RunOutcome, System,
    run::{StopWorkspace, run_stoppable},
};
use top_state::{
    Scratch, Slot, StateError,
    file::{self, Directory, LoadReport, MediaPolicy},
};
use top_time::{DomainId, Time};
use top_z80::{DebugPokeError, DebugRegister, Registers, Z80};

use crate::{
    Cartridge, Coleco, Config, ControllerPort, FieldTarget, LaunchError,
    board::{Board, CPU, CPU_CONFIG},
    debug::{Stops, Storage},
    input::{ControllerInput, ControllerKind, ControllerLevels, InputError, Inputs},
    output,
    reset::ResetLine,
    run::{self, MAX_CUT, Wires, owner::KEY},
    state::Parameters,
};

/// Firmware image as the launch layer hands it over.
pub type Firmware = Arc<[u8]>;

/// The `ColecoVision` main logic board with everything plugged into it.
pub struct Machine {
    pub(crate) params: Parameters,
    pub(crate) cpu: Z80,
    pub(crate) board: Board,
    pub(crate) wires: Wires,
    pub(crate) inputs: Inputs,
    pub(crate) reset: ResetLine,
}

impl Machine {
    /// Assemble the console at tick zero. The launch layer resolves the
    /// firmware and the cartridge board first.
    ///
    /// # Errors
    ///
    /// Refuses missing or wrong-sized firmware and a missing external board.
    pub fn new(
        config: Config,
        firmware: Option<Firmware>,
        cartridge: Cartridge,
    ) -> Result<Self, LaunchError> {
        let params = Parameters::new(config, firmware.as_deref(), &cartridge);
        let board = Board::new(config, firmware, cartridge)?;
        Ok(Self::from_board(params, board))
    }

    pub(crate) fn from_board(params: Parameters, board: Board) -> Self {
        Self {
            params,
            cpu: Z80::new(CPU_CONFIG, Registers::power_on(), 0),
            board,
            wires: Wires::cold(),
            inputs: Inputs::COLD,
            reset: ResetLine::cold(),
        }
    }

    /// Everything on the board except the processor.
    #[must_use]
    pub const fn board(&self) -> &Board {
        &self.board
    }

    #[must_use]
    pub const fn cpu_registers(&self) -> &Registers {
        &self.cpu.state().regs
    }
}

/// Host access to a `ColecoVision` system at its published cut.
pub trait ColecoExt {
    /// Queue controller changes, all of them or none. Each reaches its
    /// connector at its own tick; one at the cut is the first thing the next
    /// run does. Changes of equal ticks keep the order given.
    ///
    /// # Errors
    ///
    /// Refuses a tick before the cut or out of range, a batch that does not
    /// fit the queue and a provisional machine.
    fn coleco_push_inputs(&mut self, inputs: &[(Time, ControllerInput)]) -> Result<(), InputError>;

    /// Queue presses (`true`) and releases of the reset button, all of them
    /// or none, under the rules of [`Self::coleco_push_inputs`].
    ///
    /// # Errors
    ///
    /// As [`Self::coleco_push_inputs`].
    fn coleco_push_reset(&mut self, changes: &[(Time, bool)]) -> Result<(), InputError>;

    /// The unit on a connector once every queued change has been made.
    fn coleco_controller(&self, connector: ControllerPort) -> ControllerKind;

    /// The contacts closed on a connector once every queued change has been
    /// made.
    fn coleco_contacts(&self, connector: ControllerPort) -> ControllerLevels;

    /// Run to an exclusive target, delivering the picture and the 48 kHz
    /// sound of the interval.
    fn run_coleco_with_output<X: Exec>(
        &mut self,
        exec: &mut X,
        target: Time,
        recovery: &mut Slot<Machine>,
        output: &mut impl FrameSink,
    ) -> RunOutcome<<X::Obs as Observer>::Reason>
    where
        X::Obs: Rewind;

    /// Run to an exclusive target or to an earlier stop that the observer asks
    /// for. A stopped run gives the same machine and output as one that never
    /// stopped.
    fn run_coleco_stoppable<O, R, S>(
        &mut self,
        inspect: &mut Inspect<O>,
        target: Time,
        workspace: StopWorkspace<'_, Machine>,
        output: &mut S,
    ) -> RunOutcome<R>
    where
        O: Observer<Reason = Vec<RuleMatch<R>>> + Rewind,
        S: Retain;

    /// Change processor registers for a debugger.
    ///
    /// # Errors
    ///
    /// Refuses a machine whose processor is inside an instruction, a value or
    /// register that cannot be set, and a provisional machine.
    fn coleco_edit_registers(
        &mut self,
        changes: &[(DebugRegister, u64)],
    ) -> Result<(), DebugPokeError>;

    /// Address of the instruction that runs, or of the next one. An
    /// instruction that ends in a bus cycle ends when that byte has moved.
    fn coleco_instruction_address(&self) -> u16;

    /// Change bytes of either RAM for a debugger, all of them or none.
    ///
    /// # Errors
    ///
    /// Refuses another memory, an offset past its end and a provisional
    /// machine.
    fn coleco_write_ram(&mut self, writes: &[(Storage, usize, u8)]) -> Result<(), StateError>;

    /// The next field boundary after the published cut, unless it lies
    /// beyond the last tick this board can represent.
    fn coleco_field_target(&self) -> Option<FieldTarget>;

    /// Index of the next frame of the 48 kHz grid.
    fn coleco_audio_position(&self) -> u64;

    /// Close the raster of a field that has been run to its target. A field
    /// entered part way, a gap or a short arena marks it incomplete.
    fn coleco_finish_field<'a>(
        &self,
        field: FieldTarget,
        writer: FieldWriter<'a>,
    ) -> Option<Field<'a>>;

    /// Buffer length and directory entries of a state file.
    ///
    /// # Errors
    ///
    /// Returns the file codec's capacity or layout error.
    fn coleco_file_requirements(
        &self,
        scratch: &mut Scratch<Machine>,
    ) -> Result<(usize, usize), file::Error>;

    /// Write a state file and return its length.
    ///
    /// # Errors
    ///
    /// Refuses a short buffer or a provisional machine.
    fn coleco_save_file(
        &self,
        output: &mut [u8],
        scratch: &mut Scratch<Machine>,
    ) -> Result<usize, file::Error>;

    /// Replace the machine's state with a state file.
    ///
    /// # Errors
    ///
    /// Refuses an incompatible or invalid state and leaves the machine alone.
    fn coleco_load_file(
        &mut self,
        input: &[u8],
        scratch: &mut Scratch<Machine>,
        directory: &mut Directory,
    ) -> Result<LoadReport, file::Error>;
}

fn queue_tick(at: Time, cut: Time) -> Result<u64, InputError> {
    if at.domain != DomainId::Md || !(cut.edge..=MAX_CUT).contains(&at.edge) {
        return Err(InputError::Time);
    }
    Ok(at.edge)
}

impl ColecoExt for System<Coleco> {
    fn coleco_push_inputs(&mut self, inputs: &[(Time, ControllerInput)]) -> Result<(), InputError> {
        let cut = self.cut();
        let mut queued = self.machine().inputs;
        for &(at, input) in inputs {
            queued.insert(queue_tick(at, cut)?, input)?;
        }
        self.state().canonical().map_err(InputError::State)?;
        // A plain change keeps what a debugger knows about its last stop.
        self.access(&KEY).drive(|machine| machine.inputs = queued);
        Ok(())
    }

    fn coleco_push_reset(&mut self, changes: &[(Time, bool)]) -> Result<(), InputError> {
        let cut = self.cut();
        let mut queued = self.machine().reset;
        for &(at, held) in changes {
            queued.insert(queue_tick(at, cut)?, held)?;
        }
        self.state().canonical().map_err(InputError::State)?;
        self.access(&KEY).drive(|machine| machine.reset = queued);
        Ok(())
    }

    fn coleco_controller(&self, connector: ControllerPort) -> ControllerKind {
        let machine = self.machine();
        machine
            .inputs
            .kind_after(&machine.board.controllers(), connector)
    }

    fn coleco_contacts(&self, connector: ControllerPort) -> ControllerLevels {
        let machine = self.machine();
        machine
            .inputs
            .levels_after(&machine.board.controllers(), connector)
    }

    fn run_coleco_with_output<X: Exec>(
        &mut self,
        exec: &mut X,
        target: Time,
        recovery: &mut Slot<Machine>,
        output: &mut impl FrameSink,
    ) -> RunOutcome<<X::Obs as Observer>::Reason>
    where
        X::Obs: Rewind,
    {
        run::run_with_output(self, exec, target, recovery, output)
    }

    fn run_coleco_stoppable<O, R, S>(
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
        let mut stops = Stops { sink: output };
        run_stoppable(self, &KEY, inspect, target, workspace, &mut stops)
    }

    fn coleco_edit_registers(
        &mut self,
        changes: &[(DebugRegister, u64)],
    ) -> Result<(), DebugPokeError> {
        self.state()
            .canonical()
            .map_err(|_| DebugPokeError::Unavailable)?;
        self.machine().cpu.debug_validate_registers(changes)?;
        self.access(&KEY)
            .drive(|machine| machine.cpu.debug_apply_registers(changes));
        Ok(())
    }

    fn coleco_instruction_address(&self) -> u16 {
        let ends = self.receipts().instruction_end_announced(CPU);
        let machine = self.machine();
        let next = machine.cpu_registers().pc;
        machine.cpu.debug_location(ends).unwrap_or(next)
    }

    fn coleco_write_ram(&mut self, writes: &[(Storage, usize, u8)]) -> Result<(), StateError> {
        self.state().canonical()?;
        let board = &self.machine().board;
        let fits = |&(storage, offset, _): &(Storage, usize, u8)| {
            matches!(storage, Storage::Ram | Storage::ModuleRam)
                && board
                    .storage(storage)
                    .is_some_and(|bytes| offset < bytes.len())
        };
        if !writes.iter().all(fits) {
            return Err(StateError::InvalidScalar);
        }
        self.access(&KEY).drive(|machine| {
            for &(storage, offset, byte) in writes {
                machine.board.poke_ram(storage, offset, byte);
            }
        });
        Ok(())
    }

    fn coleco_field_target(&self) -> Option<FieldTarget> {
        output::field_target(self)
    }

    fn coleco_audio_position(&self) -> u64 {
        self.machine().board.latches().mixer.index()
    }

    fn coleco_finish_field<'a>(
        &self,
        field: FieldTarget,
        writer: FieldWriter<'a>,
    ) -> Option<Field<'a>> {
        output::finish_field(self, field, writer)
    }

    fn coleco_file_requirements(
        &self,
        scratch: &mut Scratch<Machine>,
    ) -> Result<(usize, usize), file::Error> {
        self.machine()
            .params
            .with_file_identity(|id| file::buffer_requirements(self.state(), id, scratch))
    }

    fn coleco_save_file(
        &self,
        output: &mut [u8],
        scratch: &mut Scratch<Machine>,
    ) -> Result<usize, file::Error> {
        self.machine()
            .params
            .with_file_identity(|id| file::encode(self.state(), id, output, scratch))
    }

    fn coleco_load_file(
        &mut self,
        input: &[u8],
        scratch: &mut Scratch<Machine>,
        directory: &mut Directory,
    ) -> Result<LoadReport, file::Error> {
        let params = self.machine().params.detached();
        params.with_file_identity(|id| {
            self.access(&KEY).replace_state(|state| {
                file::decode(state, id, input, scratch, directory, MediaPolicy::Require)
            })
        })
    }
}
