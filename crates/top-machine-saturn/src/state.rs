// SPDX-License-Identifier: MPL-2.0
//! Saved state (ADR-0056 §3): the identity of a launch, one scalar instance per
//! unit, and their validation. The layouts are registered in
//! `schemas/saturn.lock` and `schemas/shared.lock`.

use sha2::{Digest, Sha256};
use top_bus::Master;
use top_cdblock::CdBlock;
use top_m68000::M68000;
use top_saturn::controller::ControlPad;
use top_saturn::profile::Profile;
use top_saturn::timing::Standard;
use top_scsp::Scsp;
use top_scu::Scu;
use top_sh7604::Sh7604;
use top_smpc::Smpc;
use top_state::file::{
    self, FileMachine, FillProfile, Identity, IdentityField, Medium, PowerOn, Schema, Visitor,
};
use top_state::{MachineIdentity, MemBlock, Pod, Put, StateError, Stateful};
use top_time::{SaturnStandard, SaturnTimebase, Time};
use top_vdp1::Vdp1;
use top_vdp2::Vdp2;

use crate::devices::{SCU_CONFIG, TIE_REVISION, smpc_config, vdp2_config};
use crate::machine::{
    Machine, ROOM, dma_start, latest, processor_config, program_position, runs, waiting_transfer,
};
use crate::processor::{Line, LocalTime, NmiLine, ResetLine, SystemClock};
use crate::sound::{self, OldSoundPins, SoundPins};
use crate::{BEHAVIOUR_EPOCH, MACHINE_TAG};

/// The instance paths of the board, the processors, the sound processor and
/// the backup memory. Those of the chips with memory are in their crates.
pub const BOARD_PATH: [u8; 4] = [0, 0, 0, 0];
pub(crate) const MASTER_PATH: [u8; 4] = [1, 1, 0, 0];
pub(crate) const SLAVE_PATH: [u8; 4] = [1, 2, 0, 0];
const SOUND_CPU_PATH: [u8; 4] = [6, 1, 0, 0];
pub(crate) const BACKUP_PATH: [u8; 4] = [9, 0, 0, 0];

pub const BOARD_CHUNK: [u8; 4] = *b"SABD";
pub const BOARD_VERSION: u16 = 8;

// The v5 SMPC always sampled an open switch. Neither v5 nor v6 kept
// the history of the sound processor's interrupt receiver.
macro_rules! board_versions {
    ($($(#[$attr:meta])* pub $field:ident: $ty:ty,)+) => {
        #[derive(Clone, Copy, Pod)]
        struct BoardV5 {
            $($(#[$attr])* $field: $ty,)+
            #[id(21)]
            sound: OldSoundPins,
        }

        #[allow(clippy::struct_excessive_bools, reason = "independent signals")]
        #[derive(Clone, Copy, Pod)]
        struct BoardV6 {
            $($(#[$attr])* $field: $ty,)+
            #[id(21)]
            sound: OldSoundPins,
            #[id(22)]
            #[since(6)]
            reset_button: bool,
        }

        #[allow(clippy::struct_excessive_bools, reason = "independent signals")]
        #[derive(Clone, Copy, Pod)]
        struct BoardV7 {
            $($(#[$attr])* $field: $ty,)+
            #[id(21)]
            sound: SoundPins,
            #[id(22)]
            #[since(6)]
            reset_button: bool,
        }

        /// The scalars of the board itself. The two entries of a pair are the
        /// master and the slave.
        #[allow(clippy::struct_excessive_bools, reason = "independent signals")]
        #[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
        pub struct BoardScalars {
            $($(#[$attr])* pub $field: $ty,)+
            /// The reset input, bus wait and clocked IPL receiver.
            #[id(21)]
            pub sound: SoundPins,
            /// Live switch level, independent of the last V-blank sample.
            #[id(22)]
            #[since(6)]
            pub reset_button: bool,
            /// Stereo words indexed by the board's absolute sound sample.
            #[id(23)]
            #[since(8)]
            pub dac: [[i16; 2]; crate::audio::HISTORY],
        }

        fn migrate_v5(prior: file::Prior<'_>, out: &mut BoardV6) -> Result<(), file::Error> {
            let mut old = BoardV5 { $($field: out.$field,)+ sound: out.sound };
            prior.decode(&Schema { tag: BOARD_CHUNK, version: 5, previous: None }, &mut old)?;
            *out = BoardV6 { $($field: old.$field,)+ sound: old.sound, reset_button: false };
            Ok(())
        }

        fn board_v6(board: &BoardV7) -> BoardV6 {
            BoardV6 {
                $($field: board.$field,)+
                sound: board.sound.legacy(),
                reset_button: board.reset_button,
            }
        }

        fn migrate_v6(prior: file::Prior<'_>, out: &mut BoardV7) -> Result<(), file::Error> {
            let mut old = board_v6(out);
            prior.decode(&Schema {
                tag: BOARD_CHUNK, version: 6, previous: Some(migrate_v5),
            }, &mut old)?;
            *out = BoardV7 {
                $($field: old.$field,)+
                sound: old.sound.upgrade(),
                reset_button: old.reset_button,
            };
            Ok(())
        }

        fn board_v7(board: &BoardScalars) -> BoardV7 {
            BoardV7 {
                $($field: board.$field,)+
                sound: board.sound,
                reset_button: board.reset_button,
            }
        }

        fn migrate_v7(prior: file::Prior<'_>, out: &mut BoardScalars) -> Result<(), file::Error> {
            let mut old = board_v7(out);
            prior.decode(&Schema {
                tag: BOARD_CHUNK, version: 7, previous: Some(migrate_v6),
            }, &mut old)?;
            *out = BoardScalars {
                $($field: old.$field,)+
                sound: old.sound,
                reset_button: old.reset_button,
                dac: [[0; 2]; crate::audio::HISTORY],
            };
            Ok(())
        }
    };
}

board_versions! {
    /// The relation of both processors to the time of the board.
    #[id(1)]
    pub clock: SystemClock,
    /// The NMI line of the master.
    #[id(2)]
    pub nmi: NmiLine,
    /// The reset lines. The slave is off while its line is held.
    #[id(3)]
    pub resets: [ResetLine; 2],
    /// The interrupt level pins, active low.
    #[id(4)]
    pub irl: [Line; 2],
    /// A processor that nothing but a reset starts again.
    #[id(5)]
    pub halted: [bool; 2],
    /// What the devices have reached.
    #[id(6)]
    pub now: LocalTime,
    /// The end of the last access to the bus of the processors.
    #[id(7)]
    pub bus_free: LocalTime,
    /// The end of the last DMA unit between the A-bus and the B-bus.
    #[id(8)]
    pub scu_free: LocalTime,
    /// `top_saturn::bus::BusTiming`, counted from `bus_free`.
    #[id(9)]
    pub b_bus_busy: u32,
    #[id(10)]
    pub ram_busy: u32,
    /// What the last access left on the data lines.
    #[id(11)]
    pub data: u32,
    /// When the next unit of an SCU transfer can start; `None` without one.
    #[id(12)]
    pub dma_at: Option<LocalTime>,
    /// When the VDP1 reads its next command table; `None` while it is idle.
    #[id(13)]
    pub draw_at: Option<LocalTime>,
    /// When the next long word of a DSP transfer moves; `None` without one.
    #[id(14)]
    pub word_at: Option<LocalTime>,
    /// The first H-blank of the current V-blank.
    #[id(15)]
    pub blank_from: Option<LocalTime>,
    /// The CD block is out of reset.
    #[id(17)]
    pub cd_on: bool,
    /// The interrupt outputs of the SCSP and the CD block as the SCU saw them.
    #[id(18)]
    pub sound_line: bool,
    #[id(19)]
    pub cd_line: bool,
    /// The closed switches of the two pads.
    #[id(20)]
    pub pads: [u16; 2],
}

impl BoardScalars {
    #[cfg(test)]
    pub(crate) fn write_v6(&self, out: &mut impl Put) {
        board_v6(&board_v7(self)).put_file(out);
    }

    /// The board after power-on: the master starts, the slave and the sound
    /// processor wait for the SMPC, and the CD block runs.
    #[must_use]
    pub const fn power_on(clock: SystemClock) -> Self {
        const IDLE: ResetLine = crate::processor::Pins::IDLE.reset;
        const LEVEL: Line = crate::processor::Pins::IDLE.irl;
        const ZERO: LocalTime = LocalTime::from_clocks(0);
        let mut slave = IDLE;
        slave.hold(ZERO);
        Self {
            clock,
            nmi: NmiLine::IDLE,
            resets: [IDLE, slave],
            irl: [LEVEL; 2],
            halted: [false; 2],
            now: ZERO,
            bus_free: ZERO,
            scu_free: ZERO,
            b_bus_busy: 0,
            ram_busy: 0,
            data: 0,
            dma_at: None,
            draw_at: None,
            word_at: None,
            blank_from: None,
            cd_on: true,
            sound_line: false,
            cd_line: false,
            pads: [0; 2],
            sound: SoundPins::HELD,
            reset_button: false,
            dac: [[0; 2]; crate::audio::HISTORY],
        }
    }
}

const POSITIONAL_REVISION: u16 = 1;
const WIRING: &[u8] = b"Saturn; two SH7604, SCU, SMPC, VDP1, VDP2, SCSP with a 68EC000, CD block \
    without a drive, 2 MiB work RAM, 32 KiB backup RAM, 512 KiB boot ROM, no cartridge, \
    a control pad in each port";
const WIRING_WITH_DISC: &[u8] =
    b"Saturn; two SH7604, SCU, SMPC, VDP1, VDP2, SCSP with a 68EC000, CD block \
    with a resident CD, 2 MiB work RAM, 32 KiB backup RAM, 512 KiB boot ROM, no cartridge, \
    a control pad in each port";
/// What the memories hold at power on.
const POWER: PowerOn = PowerOn {
    seed: file::DEFAULT_SEED,
    profile: FillProfile::Seeded,
};
/// The fill of a memory block, as against a scalar field (ADR-0003 §9).
const BLOCK: u8 = 1;
/// Bytes in a page of the fill of a large block.
const PAGE: usize = 4_096;
/// From this size on a block has the fill of ADR-0071 §2.2.
const LARGE: usize = 1 << 20;

/// Give a memory its contents at power on.
pub(crate) fn power_on(block: &mut MemBlock) {
    let id = block.id();
    let key = u16::from(id.key);
    let large = block.len() >= LARGE;
    for page in (0..block.len()).step_by(PAGE) {
        let length = PAGE.min(block.len() - page);
        let filled = block.update(page, length, |bytes| {
            if large {
                let line: [u8; 64] = core::array::from_fn(|at| {
                    POWER.page_byte(id.path, BLOCK, key, (page + at) as u64)
                });
                for part in bytes.chunks_mut(line.len()) {
                    part.copy_from_slice(&line[..part.len()]);
                }
            } else {
                for (at, byte) in bytes.iter_mut().enumerate() {
                    *byte = POWER.byte(id.path, BLOCK, key, (page + at) as u64);
                }
            }
        });
        debug_assert!(filled, "a range inside the block");
    }
}

/// Launch inputs that a state must agree with.
pub struct Parameters {
    pub(crate) profile: Profile,
    media: [Medium; 2],
    tables: u64,
    /// The entry table of the sound processor. The main processors save the
    /// revisions of theirs.
    continuations: [u64; 1],
    fingerprint: [u8; 16],
}

impl Parameters {
    pub(crate) fn new(profile: Profile, boot_rom: &[u8]) -> Self {
        let boot_rom = Medium {
            hash: Sha256::digest(boot_rom).into(),
            len: boot_rom.len() as u64,
        };
        let tables = Machine::resource_table().fingerprint();
        Self {
            profile,
            fingerprint: Self::fingerprint(profile, tables, &boot_rom, BEHAVIOUR_EPOCH),
            media: [
                boot_rom,
                Medium {
                    hash: [0; 32],
                    len: 0,
                },
            ],
            tables,
            continuations: [top_core::cpu_identity::m68000_continuations()],
        }
    }

    pub(crate) fn set_disc(&mut self, disc: &top_disc::CdMedia) {
        // The raw timeline digest alone does not distinguish track boundaries.
        let mut hash = Sha256::new();
        hash.update(disc.media_digest());
        hash.update(
            disc.lead_in()
                .disc_type
                .map_or(0, top_disc::DiscType::to_byte)
                .to_be_bytes(),
        );
        for (i, track) in disc.tracks().iter().enumerate() {
            hash.update(track.start.to_be_bytes());
            hash.update(track.index_one.to_be_bytes());
            hash.update([disc.control(i).unwrap_or_default()]);
        }
        self.media[1] = Medium {
            hash: hash.finalize().into(),
            len: u64::from(disc.lead_out()) * 2448,
        };
        self.fingerprint = self.disc_fingerprint(self.fingerprint);
    }

    fn disc_fingerprint(&self, base: [u8; 16]) -> [u8; 16] {
        let mut combined = Sha256::new();
        combined.update(base);
        combined.update(WIRING_WITH_DISC);
        combined.update(self.media[1].hash);
        combined.update(self.media[1].len.to_be_bytes());
        let mut result = [0; 16];
        result.copy_from_slice(&combined.finalize()[..16]);
        result
    }

    fn fingerprint(profile: Profile, tables: u64, boot_rom: &Medium, epoch: u16) -> [u8; 16] {
        let mut hash = Sha256::new();
        hash.update(MACHINE_TAG);
        hash.update(WIRING);
        hash.update([profile.area as u8]);
        for revision in top_sh7604::CONTINUATION_REVISIONS {
            hash.update(revision.to_be_bytes());
        }
        hash.update(tables.to_be_bytes());
        hash.update(SaturnTimebase::REVISION.to_be_bytes());
        hash.update(TIE_REVISION.to_be_bytes());
        hash.update([POWER.profile as u8]);
        hash.update(POWER.seed.to_be_bytes());
        hash.update(epoch.to_be_bytes());
        hash.update(POSITIONAL_REVISION.to_be_bytes());
        hash.update(boot_rom.hash);
        hash.update(boot_rom.len.to_be_bytes());
        let mut fingerprint = [0; 16];
        fingerprint.copy_from_slice(&hash.finalize()[..16]);
        fingerprint
    }

    /// A copy that outlives a mutable borrow of the machine.
    pub(crate) const fn detached(&self) -> Self {
        Self {
            media: [
                Medium {
                    hash: self.media[0].hash,
                    len: self.media[0].len,
                },
                Medium {
                    hash: self.media[1].hash,
                    len: self.media[1].len,
                },
            ],
            ..*self
        }
    }

    pub(crate) const fn time(&self) -> SaturnTimebase {
        SaturnTimebase::new(self.standard())
    }

    pub(crate) const fn standard(&self) -> SaturnStandard {
        match self.profile.standard() {
            Standard::Ntsc => SaturnStandard::Ntsc,
            Standard::Pal => SaturnStandard::Pal,
        }
    }

    /// Identity of this launch for the state envelope of the kernel.
    #[must_use]
    pub const fn identity(&self) -> MachineIdentity<'_> {
        MachineIdentity {
            fingerprint: self.fingerprint,
            behaviour_epoch: BEHAVIOUR_EPOCH as u32,
            tables: self.tables,
            continuations: &self.continuations,
            host_event_capacity: 0,
        }
    }

    /// Passes the launch identity to the state file codec.
    pub fn with_file_identity<T>(&self, f: impl FnOnce(&Identity<'_>) -> T) -> T {
        f(&Identity {
            major: 0,
            release: u32::from(BEHAVIOUR_EPOCH),
            power: POWER,
            fields: &[
                IdentityField {
                    name: "composition",
                    bytes: if self.media[1].len == 0 {
                        WIRING
                    } else {
                        WIRING_WITH_DISC
                    },
                },
                IdentityField {
                    name: "area",
                    bytes: &[self.profile.area as u8],
                },
                IdentityField {
                    name: "processor revisions",
                    bytes: top_sh7604::CONTINUATION_REVISIONS
                        .map(u16::to_be_bytes)
                        .as_flattened(),
                },
                IdentityField {
                    name: "timebase revision",
                    bytes: &SaturnTimebase::REVISION.to_be_bytes(),
                },
                IdentityField {
                    name: "tie revision",
                    bytes: &TIE_REVISION.to_be_bytes(),
                },
                IdentityField {
                    name: "Exact table",
                    bytes: &self.tables.to_be_bytes(),
                },
            ],
            manifest: &self.media[..if self.media[1].len == 0 { 1 } else { 2 }],
        })
    }
}

/// Every scalar of the machine, one instance per unit.
#[derive(Clone, Copy, Pod)]
pub struct Scalars {
    #[id(1)]
    pub(crate) board: BoardScalars,
    #[id(2)]
    pub(crate) master: top_sh7604::Scalars,
    #[id(3)]
    pub(crate) slave: top_sh7604::Scalars,
    #[id(4)]
    pub(crate) scu: top_scu::ScuState,
    #[id(5)]
    pub(crate) smpc: top_smpc::SmpcState,
    #[id(6)]
    pub(crate) vdp1: top_vdp1::Vdp1State,
    #[id(7)]
    pub(crate) vdp2: top_vdp2::Vdp2State,
    #[id(8)]
    pub(crate) scsp: top_scsp::ScspState,
    #[id(9)]
    pub(crate) sound_cpu: top_m68000::Scalars,
    #[id(10)]
    pub(crate) cd: top_cdblock::CdBlockState,
}

macro_rules! instances {
    ($visit:ident) => {
        $visit!(board, BoardScalars, BOARD_PATH, BOARD_CHUNK, BOARD_VERSION);
        $visit!(master, top_sh7604::Scalars, MASTER_PATH, Sh7604);
        $visit!(slave, top_sh7604::Scalars, SLAVE_PATH, Sh7604);
        $visit!(scu, top_scu::ScuState, [2, 0, 0, 0], Scu);
        $visit!(smpc, top_smpc::SmpcState, [3, 0, 0, 0], Smpc);
        $visit!(vdp1, top_vdp1::Vdp1State, top_vdp1::PATH, Vdp1);
        $visit!(vdp2, top_vdp2::Vdp2State, top_vdp2::PATH, Vdp2);
        $visit!(scsp, top_scsp::ScspState, top_scsp::PATH, Scsp);
        $visit!(sound_cpu, top_m68000::Scalars, SOUND_CPU_PATH, M68000);
        $visit!(cd, top_cdblock::CdBlockState, [7, 0, 0, 0], CdBlock);
    };
}

impl Machine {
    /// Captures every scalar of the machine.
    #[must_use]
    pub fn scalars(&self) -> Scalars {
        let hw = &self.devices.hw;
        let [master, slave] = &self.processors;
        let mut out = Scalars {
            board: hw.board,
            master: *master.state(),
            slave: *slave.state(),
            scu: *self.devices.scu.state(),
            smpc: *hw.smpc.state(),
            vdp1: *hw.vdp1.state(),
            vdp2: *hw.vdp2.state(),
            scsp: *hw.scsp.state(),
            sound_cpu: sound::seed(),
            cd: *hw.cd.state(),
        };
        // The processors add the class of their continuation.
        master.save_scalars(&mut out.master);
        slave.save_scalars(&mut out.slave);
        hw.sound_cpu.save_scalars(&mut out.sound_cpu);
        out
    }
}

impl Stateful for Machine {
    type Scalars = Scalars;
    type Config = Parameters;

    const CHUNK: [u8; 4] = BOARD_CHUNK;
    const VERSION: u16 = BOARD_VERSION;

    fn config(&self) -> &Parameters {
        &self.params
    }

    fn save_scalars(&self, out: &mut Scalars) {
        *out = self.scalars();
    }

    fn load_scalars(&mut self, s: &Scalars) {
        let [master, slave] = &mut self.processors;
        master.load_scalars(&s.master);
        slave.load_scalars(&s.slave);
        self.devices.scu.load_scalars(&s.scu);
        let hw = &mut self.devices.hw;
        hw.smpc.load_scalars(&s.smpc);
        hw.vdp1.load_scalars(&s.vdp1);
        hw.vdp2.load_scalars(&s.vdp2);
        hw.scsp.load_scalars(&s.scsp);
        hw.sound_cpu.load_scalars(&s.sound_cpu);
        hw.cd.load_scalars(&s.cd);
        hw.board = s.board;
        // Epoch 1 could leave a stale pad reading in PDR. The switches and
        // the driving registers determine the live levels on both ports.
        hw.refresh_pads();
        self.devices.restored();
    }

    fn validate(s: &Scalars, params: &Parameters) -> Result<(), StateError> {
        for (index, cpu) in [&s.master, &s.slave].into_iter().enumerate() {
            Sh7604::validate(cpu, &processor_config(index))?;
            // The board never leaves a granted access open, and every instant
            // is a whole clock.
            let whole = |units: u64| units % u64::from(top_time::SH2_TICKS) == 0;
            let waits = cpu.pending_transfers();
            let mut waits = waits.iter().flatten();
            if !whole(cpu.now) || !waits.all(|wait| !wait.granted && whole(wait.req.request.edge)) {
                return Err(StateError::InvalidScalar);
            }
        }
        if s.master.nmi_seen() != s.board.nmi.edge_id() || s.slave.nmi_seen() != 0 {
            return Err(StateError::InvalidScalar);
        }
        let time = params.time();
        Scu::validate(&s.scu, &SCU_CONFIG)?;
        Smpc::validate(&s.smpc, &smpc_config(params.profile))?;
        Vdp1::validate(&s.vdp1, &top_vdp1::Config)?;
        Vdp2::validate(&s.vdp2, &vdp2_config(params.profile))?;
        Scsp::validate(&s.scsp, &top_scsp::Config)?;
        M68000::validate(&s.sound_cpu, sound::processor(time).config())?;
        CdBlock::validate(&s.cd, &top_cdblock::Config)?;
        let lead_out =
            u32::try_from(params.media[1].len / 2448).map_err(|_| StateError::InvalidScalar)?;
        if !s.cd.drive.fits_disc(lead_out)
            || s.cd
                .block_partition
                .iter()
                .zip(s.cd.block_fad)
                .any(|(&owner, fad)| {
                    owner != top_cdblock::DISCONNECTED
                        && !(top_cdblock::FAD_OFFSET..lead_out).contains(&fad)
                })
        {
            return Err(StateError::InvalidScalar);
        }
        // The bus of the sound processor answers at once or not at all.
        if s.sound_cpu.active_grant().is_none() && board_fits(s, time) {
            Ok(())
        } else {
            Err(StateError::InvalidScalar)
        }
    }

    /// `Machine::now` is not before the cut, and nothing is more than a step
    /// past it. The whole position needs the chips, so this checks the parts
    /// that the scalars show.
    fn validate_cut(s: &Scalars, params: &Parameters, cut: Time) -> Result<(), StateError> {
        Self::validate(s, params)?;
        let time = params.time();
        let board = &s.board;
        let tick = |at: LocalTime| board.clock.origin().time_of(at).edge;
        let processors = [&s.master, &s.slave];
        let reached = |at: LocalTime| tick(at) >= cut.edge;
        let masters = [0, 1].into_iter().all(|index| {
            let cpu = processors[index];
            !runs(board, index)
                || reached(program_position(board, cpu, index))
                    && waiting_transfer(board, cpu).is_none_or(reached)
        });
        let mut scu = Scu::new(SCU_CONFIG);
        scu.load_scalars(&s.scu);
        let transfer = dma_start(board, &scu).is_none_or(reached);
        // The devices have an event in each sample.
        let devices = tick(board.now.after(1)).saturating_add(time.sound_sample()) >= cut.edge;
        let ahead = tick(latest(board, processors)).saturating_sub(cut.edge);
        if time.is_live(cut) && masters && transfer && devices && ahead < ROOM * time.line() {
            Ok(())
        } else {
            Err(StateError::InvalidScalar)
        }
    }

    fn blocks<F: FnMut(&MemBlock)>(&self, mut f: F) {
        let hw = &self.devices.hw;
        f(&hw.ram_low);
        f(&hw.ram_high);
        for cpu in &self.processors {
            cpu.blocks(&mut f);
        }
        hw.vdp1.blocks(&mut f);
        hw.vdp2.blocks(&mut f);
        hw.scsp.blocks(&mut f);
        f(&hw.backup);
    }

    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, mut f: F) {
        let hw = &mut self.devices.hw;
        f(&mut hw.ram_low);
        f(&mut hw.ram_high);
        for cpu in &mut self.processors {
            cpu.blocks_mut(&mut f);
        }
        hw.vdp1.blocks_mut(&mut f);
        hw.vdp2.blocks_mut(&mut f);
        hw.scsp.blocks_mut(&mut f);
        f(&mut hw.backup);
    }

    fn describe_instances<W: Put>(w: &mut W) {
        macro_rules! describe {
            ($field:ident, $ty:ty, $path:expr, $chip:ty) => {
                describe!($field, $ty, $path, <$chip>::CHUNK, <$chip>::VERSION);
            };
            ($field:ident, $ty:ty, $path:expr, $tag:expr, $version:expr) => {
                w.put(&$path);
                w.put(&$tag);
                $version.put(w);
                <$ty>::describe(w);
            };
        }
        instances!(describe);
    }

    fn describe_positional<W: Put>(&self, w: &mut W) {
        w.put(&MACHINE_TAG);
        POSITIONAL_REVISION.put(w);
        Self::describe_instances(w);
    }

    fn scalar_instances<F: FnMut([u8; 4], [u8; 4], u64)>(s: &Scalars, mut f: F) {
        macro_rules! hash {
            ($field:ident, $ty:ty, $path:expr, $chip:ty) => {
                hash!($field, $ty, $path, <$chip>::CHUNK, <$chip>::VERSION);
            };
            ($field:ident, $ty:ty, $path:expr, $tag:expr, $version:expr) => {
                f($path, $tag, top_state::scalar_hash($path, $tag, &s.$field));
            };
        }
        instances!(hash);
    }
}

impl FileMachine for Machine {
    fn prior_file_fingerprint(&self, epoch: u32) -> Option<[u8; 16]> {
        let p = &self.params;
        let epoch = u16::try_from(epoch).ok()?;
        let mounted = p.media[1].len != 0;
        if !(1..BEHAVIOUR_EPOCH).contains(&epoch) || (mounted && epoch < 18) {
            return None;
        }
        let base = Parameters::fingerprint(p.profile, p.tables, &p.media[0], epoch);
        Some(if mounted {
            p.disc_fingerprint(base)
        } else {
            base
        })
    }

    fn visit<V: Visitor>(s: &mut Scalars, visitor: &mut V) -> Result<(), file::Error> {
        // The file form of the sound processor has stable addresses in place
        // of its table indices, so it goes through the chip's own visitor.
        macro_rules! visit {
            (board, $ty:ty, $path:expr, $tag:expr, $version:expr) => {
                visitor.instance(
                    $path,
                    &Schema::<$ty> {
                        tag: $tag,
                        version: $version,
                        previous: Some(migrate_v7),
                    },
                    &mut s.board,
                )?;
            };
            (vdp2, $ty:ty, $path:expr, $chip:ty) => {
                visitor.instance($path, &Vdp2::SCHEMA, &mut s.vdp2)?;
            };
            (cd, $ty:ty, $path:expr, $chip:ty) => {
                visitor.instance($path, &CdBlock::SCHEMA, &mut s.cd)?;
            };
            (scsp, $ty:ty, $path:expr, $chip:ty) => {
                visitor.instance($path, &Scsp::SCHEMA, &mut s.scsp)?;
            };
            (sound_cpu, $ty:ty, $path:expr, $chip:ty) => {
                s.sound_cpu.visit_file($path, visitor)?;
            };
            ($field:ident, $ty:ty, $path:expr, $chip:ty) => {
                visit!($field, $ty, $path, <$chip>::CHUNK, <$chip>::VERSION);
            };
            ($field:ident, $ty:ty, $path:expr, $tag:expr, $version:expr) => {
                visitor.instance(
                    $path,
                    &Schema::<$ty> {
                        tag: $tag,
                        version: $version,
                        previous: None,
                    },
                    &mut s.$field,
                )?;
            };
        }
        instances!(visit);
        Ok(())
    }
}

/// Whether the board can have reached these scalars.
fn board_fits(s: &Scalars, time: SaturnTimebase) -> bool {
    /// More clocks than any write keeps a device busy.
    const BUSY: u32 = 64;
    let board = &s.board;
    if !board.clock.is_valid(time) || !board.nmi.is_valid(time, board.clock.origin()) {
        return false;
    }
    let [master, slave] = &board.resets;
    let live = |at: LocalTime| board.clock.origin().time_of(at).edge < time.horizon();
    let lines =
        board.resets.iter().all(|reset| {
            reset.is_valid() && live(reset.line.since) && reset.released.is_none_or(live)
        }) && board
            .irl
            .iter()
            .all(|line| line.level <= 15 && live(line.since));
    let instants = [
        LocalTime::from_units(s.master.now),
        LocalTime::from_units(s.slave.now),
        board.now,
        board.bus_free,
        board.scu_free,
    ];
    // The master is never held, and a reset ends a halt.
    let running = !master.is_held() && (!slave.is_held() || !board.halted[1]);
    let ahead = |at: Option<LocalTime>| at.is_none_or(|at| at > board.now && live(at));
    let units = board.dma_at.is_some() == s.scu.dma_active()
        && board.draw_at.is_some() == s.vdp1.drawing
        && board.word_at.is_some() == s.scu.dsp.transferring()
        && ahead(board.draw_at)
        && ahead(board.word_at)
        && board.dma_at.is_none_or(live)
        && board.blank_from.is_none_or(|at| at <= board.now);
    let mut sound = sound::processor(time);
    sound.load_scalars(&s.sound_cpu);
    let tick = board.clock.origin().time_of(board.now).edge;
    lines
        && instants.into_iter().all(live)
        && board.sound.fits(time, sound.now(), tick)
        && board.sound.reset_matches(&s.sound_cpu, sound.now())
        && board.sound_line == s.scsp.main_interrupt()
        && running
        && units
        && board.b_bus_busy <= BUSY
        && board.ram_busy <= BUSY
        && board.pads.iter().all(|&pressed| {
            let mut pad = ControlPad::default();
            pad.set_pressed(pressed);
            pad.pressed() == pressed
        })
}

#[cfg(test)]
#[path = "state_tests.rs"]
mod tests;
