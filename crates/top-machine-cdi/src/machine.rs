// SPDX-License-Identifier: MPL-2.0
//! The player on the kernel: the board and its processor, launch identity,
//! power on and runs to a cut (note 13 of the crate header).

extern crate alloc;

use alloc::{sync::Arc, vec};
use core::num::NonZeroU64;

use sha2::{Digest, Sha256};
use top_bus::Observer;
use top_cdi::{dvc, firmware::SYSTEM_ROM_BYTES, pointing::DeviceClass};
use top_core::{
    Composition, Exec, Execution, MachineOwner, ResourceTable, Rewind, RunFault, RunOutcome,
    System, TableKind,
};
use top_disc::{CdMedia, DiscSet};
use top_m48t08::SIZE as BATTERY_BYTES;
use top_m68000::{Config as CpuConfig, Cpu, Registers, Scc68070};
use top_state::{
    MachineIdentity, Scratch, Slot, StateError, Stateful, Synced,
    file::{
        self, Directory, FillProfile, Identity, IdentityField, LoadReport, MediaPolicy, Medium,
        PowerOn,
    },
};
use top_time::{CdiStandard, CdiTimebase, ClockDef, DomainId, Ratio, Time, civil::CivilTime};

use crate::{
    BEHAVIOUR_EPOCH, MACHINE_TAG,
    board::{Board, Config, LaunchError, PointerPort, Sink},
    drive::Tray,
    run::{CPU, advance, resource_table},
    state::Scalars,
};

pub(crate) const POSITIONAL_REVISION: u16 = 1;
/// Bytes of a frame of a disc: the sector and the 96 subcode symbols.
const FRAME_BYTES: u64 = 2352 + 96;
const WIRING: &[u8] = b"CD-i Mono-I: SCC68070, MCD212 with 1 MiB, CDIC with a drive, SLAVE messages, 8 KiB battery RAM";

/// The DRAM starts clear (note 13), whatever the host's fill choice.
const POWER: PowerOn = PowerOn {
    seed: 0,
    profile: FillProfile::Zeros,
};

/// The processor of the board, without the devices on its chip.
pub type Processor = Cpu<Scc68070>;

/// What a player is powered on with.
pub struct Launch<'a> {
    pub config: Config,
    /// The user's image. There is no substitute for it.
    pub system_rom: Option<Arc<[u8]>>,
    /// Optional 128 KiB Digital Video Cartridge ROM image. When `Some`, the
    /// cartridge (1 MiB system RAM, 128 KiB ROM, 512 KiB decoder DRAM and
    /// register windows) is fitted in the expansion slot.
    pub cartridge_rom: Option<Arc<[u8]>>,
    /// Contents of the battery RAM. A new one is clear.
    pub battery: Option<&'a [u8; BATTERY_BYTES]>,
    /// Date and time at tick zero, for a clock that does not go on from the
    /// battery RAM (ADR-0069 §3).
    pub now: CivilTime,
    /// Seconds that the clock of `battery` ran since it was saved. With
    /// `None` it takes `now` instead. Means nothing without `battery`.
    pub away: Option<u64>,
    /// The discs of the title. The first one is in the drive, whose tray is
    /// closed; an empty set leaves it empty.
    pub discs: DiscSet,
    /// The sockets that have a pointing device.
    pub pointers: [bool; 2],
}

/// Launch inputs that a state must agree with.
#[derive(Clone)]
pub struct Parameters {
    pub(crate) config: Config,
    pub(crate) cartridge: bool,
    pub(crate) discs: usize,
    /// The system ROM, optional cartridge ROM, then every disc of the set in
    /// its order. An empty drive is a row of zeros (ADR-0066 §2.9).
    media: Arc<[Medium]>,
    fingerprint: [u8; 16],
}

fn geometry(config: Config, cartridge: bool) -> [u8; 2] {
    [
        match config.standard {
            CdiStandard::Hz50 => 0,
            CdiStandard::Hz60 => 1,
        },
        u8::from(cartridge),
    ]
}

impl Parameters {
    fn new(
        config: Config,
        system_rom: &[u8],
        cartridge_rom: Option<&[u8]>,
        discs: &[CdMedia],
        processor: [u8; 4],
    ) -> Result<Self, LaunchError> {
        let cartridge = cartridge_rom.is_some();
        let mut media = vec![Medium {
            hash: Sha256::digest(system_rom).into(),
            len: SYSTEM_ROM_BYTES as u64,
        }];
        if let Some(cart_rom) = cartridge_rom {
            media.push(Medium {
                hash: Sha256::digest(cart_rom).into(),
                len: dvc::ROM_BYTES as u64,
            });
        }
        for (position, disc) in discs.iter().enumerate() {
            media.push(medium(disc).ok_or(LaunchError::Disc(position))?);
        }
        if discs.is_empty() {
            media.push(Medium {
                hash: [0; 32],
                len: 0,
            });
        }
        let mut hash = Sha256::new();
        hash.update(MACHINE_TAG);
        hash.update(WIRING);
        hash.update(processor);
        hash.update(geometry(config, cartridge));
        hash.update(CdiTimebase::TICKS_PER_SECOND.to_be_bytes());
        hash.update(resource_table().fingerprint().to_be_bytes());
        hash.update(BEHAVIOUR_EPOCH.to_be_bytes());
        hash.update(POSITIONAL_REVISION.to_be_bytes());
        for medium in &media {
            hash.update(medium.hash);
            hash.update(medium.len.to_be_bytes());
        }
        let mut fingerprint = [0; 16];
        fingerprint.copy_from_slice(&hash.finalize()[..16]);
        Ok(Self {
            config,
            cartridge,
            discs: discs.len(),
            media: media.into(),
            fingerprint,
        })
    }

    /// Passes the launch identity to the state file codec.
    fn with_file_identity<T>(&self, f: impl FnOnce(&Identity<'_>) -> T) -> T {
        f(&Identity {
            major: 0,
            release: u32::from(BEHAVIOUR_EPOCH),
            power: POWER,
            fields: &[
                IdentityField {
                    name: "composition",
                    bytes: WIRING,
                },
                IdentityField {
                    name: "geometry",
                    bytes: &geometry(self.config, self.cartridge),
                },
                IdentityField {
                    name: "Exact table",
                    bytes: &resource_table().fingerprint().to_be_bytes(),
                },
            ],
            manifest: &self.media,
        })
    }
}

/// A disc in the list of media: its canonical fingerprint, and the bytes of
/// its timeline with the subcode.
fn medium(disc: &CdMedia) -> Option<Medium> {
    let hash = disc.fingerprint().filter(|_| !disc.tracks().is_empty())?;
    Some(Medium {
        hash,
        len: u64::from(disc.lead_out()) * FRAME_BYTES,
    })
}

/// The processor configuration of a board.
pub(crate) fn processor(config: Config) -> CpuConfig {
    let period = CdiTimebase::new(config.standard).processor_clock();
    CpuConfig {
        master: CPU,
        clock: ClockDef {
            domain: DomainId::Cdi,
            period: NonZeroU64::new(period).expect("a clock has a period"),
            phase: 0,
            cost: Ratio::IDENTITY,
        },
    }
}

/// What the registers hold at power on. The reset sequence replaces the
/// supervisor stack pointer and the program counter.
pub(crate) const REGISTERS: Registers = Registers {
    d: [0; 8],
    a: [0; 7],
    usp: 0,
    ssp: 0,
    sr: 0x2700,
    au: 0,
    ird: 0,
    irc: 0,
};

/// A CD-i player: the board and its processor.
pub struct Machine {
    pub(crate) params: Parameters,
    pub(crate) cpu: Processor,
    pub(crate) board: Board,
}

impl Machine {
    /// Assembles a player that stands at tick zero.
    ///
    /// # Errors
    ///
    /// Refuses a missing system ROM, one of the wrong size, and a disc that
    /// no state could be told by.
    pub fn new(launch: Launch<'_>) -> Result<Self, LaunchError> {
        let config = launch.config;
        let mut board = Board::with_cartridge(config, launch.system_rom, launch.cartridge_rom)?;
        let battery = board.battery_mut();
        match (launch.battery, launch.away) {
            (Some(contents), Some(away)) => {
                battery.restore(contents);
                battery.advance(away);
            }
            (Some(contents), None) => {
                battery.restore(contents);
                battery.set_date(launch.now);
            }
            (None, _) => {
                battery.set_date(launch.now);
                battery.start();
            }
        }
        for (port, connected) in [PointerPort::One, PointerPort::Two]
            .into_iter()
            .zip(launch.pointers)
        {
            board.connect_pointer(port, connected);
        }
        let params = Parameters::new(
            config,
            board.system_rom(),
            board.cartridge_rom(),
            launch.discs.discs(),
            Processor::CHUNK,
        )?;
        board.load_discs(launch.discs);
        Ok(Self {
            params,
            cpu: Processor::power_on(processor(config), REGISTERS, 0),
            board,
        })
    }

    /// The same player with the same discs, switched off and on. The battery
    /// RAM and its clock go on, the first disc is back in the drive, and the
    /// pointing devices stay in their sockets.
    ///
    /// # Errors
    ///
    /// None that [`Self::new`] did not give.
    pub fn power_cycled(&self) -> Result<Self, LaunchError> {
        Ok(Self {
            params: self.params.clone(),
            cpu: Processor::power_on(processor(self.params.config), REGISTERS, 0),
            board: self.board.power_cycled()?,
        })
    }

    #[must_use]
    pub const fn processor(&self) -> &Processor {
        &self.cpu
    }

    #[must_use]
    pub const fn board(&self) -> &Board {
        &self.board
    }

    /// Identity of this launch for the kernel's state envelope.
    #[must_use]
    pub fn identity(&self) -> MachineIdentity<'static> {
        MachineIdentity {
            fingerprint: self.params.fingerprint,
            behaviour_epoch: u32::from(BEHAVIOUR_EPOCH),
            tables: resource_table().fingerprint(),
            continuations: &[],
            host_event_capacity: 0,
        }
    }
}

/// The static CD-i composition.
pub struct Cdi;

impl Cdi {
    /// Powers a player on at tick zero.
    ///
    /// # Errors
    ///
    /// Returns the kernel's error for a state layout it cannot represent.
    pub fn power_on(machine: Machine, instance: NonZeroU64) -> Result<System<Self>, StateError> {
        let identity = machine.identity();
        let mut synced = Synced::new(machine, instance, &identity)?;
        synced.set_cut(Time::cdi(0));
        Ok(System::from_synced(synced))
    }
}

impl Composition for Cdi {
    type Machine = Machine;
    const REFERENCE_DOMAIN: DomainId = DomainId::Cdi;

    fn table(_: TableKind) -> &'static ResourceTable {
        resource_table()
    }

    fn scalar_seed(machine: &Machine) -> Scalars {
        machine.scalars()
    }

    /// Any tick of the grid is a cut (note 9 of the crate header).
    fn normalize_target(machine: &Machine, target: Time) -> Option<Time> {
        let live = target.domain == DomainId::Cdi && machine.board.timebase().is_live(target);
        live.then_some(target)
    }

    /// Only the host's media can stop a run.
    fn device_can_stop(machine: &Machine) -> bool {
        machine.board.drive.has_media()
    }

    /// The kernel calls [`Self::run_interval`], which reports the stop.
    fn run<X: Exec>(machine: &mut Machine, exec: &mut Execution<'_, X>, from: u64) {
        let target = Time::cdi(exec.target());
        let _ = Self::run_interval(machine, exec, from, target);
    }

    fn run_interval<X: Exec>(
        machine: &mut Machine,
        exec: &mut Execution<'_, X>,
        from: u64,
        _: Time,
    ) -> Result<(), (Time, RunFault)> {
        advance(&mut machine.board, &mut machine.cpu, exec, from, &mut ())
            .map_err(|(at, fault)| (Time::cdi(at), RunFault::Media(fault)))
    }
}

mod owner {
    pub struct Key(());
    pub(super) const KEY: Key = Key(());
}

impl MachineOwner for Cdi {
    type Key = owner::Key;
}

/// Host access to a CD-i system at its published cut.
pub trait CdiExt {
    /// Runs to the cut `target`. Stops of a debugger are not supported yet.
    fn run_cdi_with_output<X: Exec>(
        &mut self,
        exec: &mut X,
        target: Time,
        recovery: &mut Slot<Machine>,
        output: &mut impl Sink,
    ) -> RunOutcome<<X::Obs as Observer>::Reason>
    where
        X::Obs: Rewind;

    /// Movement since the last call, and the buttons that are down, of the
    /// pointing device in a socket.
    ///
    /// # Errors
    ///
    /// Refuses a provisional machine.
    fn cdi_move_pointer(
        &mut self,
        port: PointerPort,
        by: [i16; 2],
        buttons: [bool; 2],
    ) -> Result<(), StateError>;

    /// Connects a pointing device of any Green Book class to a socket, or
    /// unplugs it with `None`.
    ///
    /// # Errors
    ///
    /// Refuses a provisional machine.
    fn cdi_connect_pointer(
        &mut self,
        port: PointerPort,
        class: Option<DeviceClass>,
    ) -> Result<(), StateError>;

    /// Sets deflection and buttons of a maneuvering pointing device in a socket.
    ///
    /// # Errors
    ///
    /// Refuses a provisional machine.
    fn cdi_set_maneuvering(
        &mut self,
        port: PointerPort,
        deflection: [i8; 2],
        buttons: [bool; 2],
    ) -> Result<(), StateError>;

    /// Sets 10-bit position (`0..=1023`), pen-down state, and buttons of an
    /// absolute or absolute-screen pointing device in a socket.
    ///
    /// # Errors
    ///
    /// Refuses a provisional machine.
    fn cdi_set_absolute_pointer(
        &mut self,
        port: PointerPort,
        position: [u16; 2],
        pen_down: bool,
        buttons: [bool; 2],
    ) -> Result<(), StateError>;

    /// Moves the tray or changes the disc in it (note 18 of the crate
    /// header). Takes any tray that a cut can have. That another disc needs an
    /// open tray is for the caller to see to.
    ///
    /// # Errors
    ///
    /// Refuses a disc that is not in the set, and a provisional machine.
    fn cdi_set_tray(&mut self, tray: Tray) -> Result<(), StateError>;

    /// Index of the next sample of the 48 kHz grid.
    fn cdi_audio_position(&self) -> u64;

    /// Buffer length and directory entries of a state file.
    ///
    /// # Errors
    ///
    /// Returns the file codec's capacity or layout error.
    fn cdi_file_requirements(
        &self,
        scratch: &mut Scratch<Machine>,
    ) -> Result<(usize, usize), file::Error>;

    /// Writes a state file and returns its length.
    ///
    /// # Errors
    ///
    /// Refuses a short buffer or a provisional machine.
    fn cdi_save_file(
        &self,
        output: &mut [u8],
        scratch: &mut Scratch<Machine>,
    ) -> Result<usize, file::Error>;

    /// Replaces the state of the machine with a state file.
    ///
    /// # Errors
    ///
    /// Refuses an incompatible or invalid state and leaves the machine alone.
    fn cdi_load_file(
        &mut self,
        input: &[u8],
        scratch: &mut Scratch<Machine>,
        directory: &mut Directory,
    ) -> Result<LoadReport, file::Error>;
}

impl CdiExt for System<Cdi> {
    fn run_cdi_with_output<X: Exec>(
        &mut self,
        exec: &mut X,
        target: Time,
        recovery: &mut Slot<Machine>,
        output: &mut impl Sink,
    ) -> RunOutcome<<X::Obs as Observer>::Reason>
    where
        X::Obs: Rewind,
    {
        let from = self.cut();
        let target = match Cdi::normalize_target(self.machine(), target) {
            Some(target) if target.edge >= from.edge => target,
            _ => return RunOutcome::InvalidTarget,
        };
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
        let mut run = Execution::new_reference(exec, target, resource_table());
        let machine = pass.machine_mut();
        let ran = advance(
            &mut machine.board,
            &mut machine.cpu,
            &mut run,
            from.edge,
            output,
        );
        // A run that the host's media stopped stands at a cut too, and what
        // it gave to the output is what a run to that cut gives.
        let (cut, fault) = match ran {
            Ok(()) => (Time::cdi(run.stop_at()), None),
            Err((at, fault)) => (Time::cdi(at), Some(fault)),
        };
        pass.commit(cut);
        fault.map_or(RunOutcome::Reached(cut), |fault| RunOutcome::MediaFault {
            cut,
            fault,
        })
    }

    fn cdi_move_pointer(
        &mut self,
        port: PointerPort,
        [dx, dy]: [i16; 2],
        buttons: [bool; 2],
    ) -> Result<(), StateError> {
        self.access(&owner::KEY).admit(|machine| {
            machine.board.move_pointer(port, dx, dy, buttons);
            Ok(())
        })
    }

    fn cdi_connect_pointer(
        &mut self,
        port: PointerPort,
        class: Option<DeviceClass>,
    ) -> Result<(), StateError> {
        self.access(&owner::KEY).admit(|machine| {
            machine.board.connect_pointer_class(port, class);
            Ok(())
        })
    }

    fn cdi_set_maneuvering(
        &mut self,
        port: PointerPort,
        [x, y]: [i8; 2],
        buttons: [bool; 2],
    ) -> Result<(), StateError> {
        self.access(&owner::KEY).admit(|machine| {
            machine.board.set_maneuvering(port, x, y, buttons);
            Ok(())
        })
    }

    fn cdi_set_absolute_pointer(
        &mut self,
        port: PointerPort,
        [x, y]: [u16; 2],
        pen_down: bool,
        buttons: [bool; 2],
    ) -> Result<(), StateError> {
        self.access(&owner::KEY).admit(|machine| {
            machine
                .board
                .set_absolute_pointer(port, x, y, pen_down, buttons);
            Ok(())
        })
    }

    fn cdi_set_tray(&mut self, tray: Tray) -> Result<(), StateError> {
        self.access(&owner::KEY).admit(|machine| {
            if !tray.is_valid(machine.params.discs) {
                return Err(StateError::InvalidScalar);
            }
            machine.board.set_tray(tray);
            Ok(())
        })
    }

    fn cdi_audio_position(&self) -> u64 {
        self.machine().board.sound.state.output.next_index()
    }

    fn cdi_file_requirements(
        &self,
        scratch: &mut Scratch<Machine>,
    ) -> Result<(usize, usize), file::Error> {
        self.machine()
            .params
            .with_file_identity(|id| file::buffer_requirements(self.state(), id, scratch))
    }

    fn cdi_save_file(
        &self,
        output: &mut [u8],
        scratch: &mut Scratch<Machine>,
    ) -> Result<usize, file::Error> {
        self.machine()
            .params
            .with_file_identity(|id| file::encode(self.state(), id, output, scratch))
    }

    fn cdi_load_file(
        &mut self,
        input: &[u8],
        scratch: &mut Scratch<Machine>,
        directory: &mut Directory,
    ) -> Result<LoadReport, file::Error> {
        let params = self.machine().params.clone();
        params.with_file_identity(|id| {
            self.access(&owner::KEY).replace_state(|state| {
                file::decode(state, id, input, scratch, directory, MediaPolicy::Require)
            })
        })
    }
}
