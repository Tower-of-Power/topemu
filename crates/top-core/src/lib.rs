// SPDX-License-Identifier: MPL-2.0
//! System compositions and their schedulers for `TopEmu`.
//!
//! This is the only public core API. It is `no_std`, forbids unsafe code,
//! performs no I/O and reads no clock (see ADR-0001). A live external
//! cartridge board explicitly restricts the session to retained Play.
#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

extern crate alloc;
#[cfg(test)]
extern crate self as top_core;
#[cfg(test)]
#[path = "../tests/support/topsound_expansion.rs"]
mod topsound_expansion;

pub mod a2600;
pub mod a5200;
pub mod a7800;
mod access;
#[doc(hidden)]
pub mod atari8_bus;
mod contracts;
pub mod cpu_identity;
mod exec;
pub mod gb;
pub mod gba;
pub mod jag;
pub mod lynx;
mod mcd;
mod md;
mod mld;
mod neo_video;
pub mod neogeo;
pub mod nes;
pub use mld::{
    LdFormat, LdLine, LdMix, LdRegion, LdRegions, LdRun, LdSide, LdVideo, PictureKey, SegaPacBios,
};
pub mod ngcd;
pub mod ngp;
pub mod pce;
pub mod pcfx;
pub mod profile;
pub mod run;
#[cfg(test)]
mod scheduler_path;
pub mod sms;
pub mod snes;
pub use mcd::{
    CD_BIOS_LEN, CD_BOOT_NONSTRICT_PROFILE, CD_BRAM_LEN, CdBios, CdBiosError, CdBiosIdentity,
    CdBiosStatus, CdBoard, CdBramError, CdCartridgeConflict, CdFileTools, CdLoadError, CdMachine,
    CdMedia, CdModel, CdMounts, CdRegion, CdSector, CdToc, CdTrack, Frame, FrameSource,
    MSU_MD_NONSTRICT_PROFILE, MdCd, MediaFault, Mode1Config, Mode2Config, PCM_CONTRACT_VERSION,
    PictureVbi, SectorKind, VbiEntry, VbiField, VbiTable, WordRamProfile, cd_region_from_board,
    check_cartridge_conflict, word_view_byte,
};
#[cfg(feature = "serial-measurement")]
pub mod measurement;
#[cfg(feature = "x32-bench")]
pub mod structural;
mod x32;
mod x32cd;
pub use x32cd::file::S32xCdFileTools;
pub use x32cd::ram_cart::{PcbCapacity, PcbConfig, PcbSlot};
pub use x32cd::{
    DiscAcceptance, Machine as S32xCdMachine, Profile as S32xCdProfile, S32xCd, S32xCdFirmware,
    S32xCdMode1Config,
};

pub use access::{EditError, HistoryStamp, MachineAccess, MachineOwner, Provisional};
pub use contracts::{ArbiterId, MasterSlot, Resource, Storage};
pub use exec::{
    AddressRegister, AuditDeclaration, AuditError, BusCounters, Composition, Counters, DeviceStop,
    Exec, Execution, Inspect, IssuedAccess, MasterActivity, MasterCounters, Play, ProbeRules,
    ProfiledPlay, RegisterChange, ResourceTable, ResumeSet, Rewind, RuleMatch, RunFault,
    RunOutcome, Silent, StopCause, StopRequest, StopSite, StorageId, SubmitError, System,
    TableKind, Tapped, UNDECLARED_FAULT, WithWorkers,
};
pub use exec::{GLOBAL_ROW, MAX_ARBITERS, MAX_MASTERS, MAX_RESOURCES};
#[cfg(feature = "md-bench")]
#[doc(hidden)]
pub use md::benchmark::{MdCpuOnly, MdWithDormantMaster};
pub use md::{
    Board, DebugMemoryChange, DebugMemorySpace, DebugMemoryWrite, DebugRegisterChange,
    DebugRegisterId, DebugRegisterPoke, DebugRegisterPokeError, DebugWriteMemoryError, DeviceEdges,
    DeviceView, FieldInterval, HackId, MainClock, Md, MdExt, MdFileTools, MdIsland, MdLoadError,
    MdMachine, MdMedium, MdMediumRole, MdMemoryRegion, MdOptions, MdOutput, MdScalars,
    OPEN_TMSS_ROM, Occupancy, OpenWait, PBC_VIDEO_ACCURACY, PbcHost, PbcLoadError, PbcMedia,
    PeekError, RamImport, RamImportError, Refresh, RenderError, SSP1601_MASTER, SvpClockMultiplier,
    VideoHackDefaults, VideoHackFirings, VideoHacks, VideoObservations, application_rank,
    cartridge_ticks_per_ms,
};
pub use top_a8::MACHINE_TAG as A8_MACHINE_TAG;
pub(crate) use top_bus::telemetry as diagnostics;
pub use top_bus::telemetry::{DiagnosticEvent, DiagnosticMachine, Drive, DriveState, DriveStatus};
pub use top_bus::{
    AdapterObservation, Apply, AudioStem, BusIrqEvent, BusWaitCategory, Class as ApplyClass,
    CycleBacking, CycleFact, CycleKind, CycleRole, CycleStatus, DreqChannel, Event, Flow,
    InputKind, IrqSource, MdRam, MdRamWrite, NeoBusEvent, NeoDmaMode, NeoDmaOutcome, NeoDmaSource,
    NeoDmaTarget, NeoPcmRead, NeoResetCause, NeoWaitCause, Observer, ProbeEvent, Reservation, Size,
    SourceId, VdpDmaKind, VdpFifoEvent, VdpSpace,
};
pub use top_disc::{
    CdIndex, CdLayout, CdRawStatus, CdSession, CdTrackExtent, EvidenceHasher, IndexEvidence,
    MainChannelEvidence, SectorEvidence, SectorEvidenceSource, SubcodeEvidence, iso9660, mode2,
    q_position_index,
};
pub use top_huc6270::{Port as Huc6270Port, Vdc as Huc6270};
pub use top_m68000::DebugRegister as M68kDebugRegister;
pub use top_opn2::{EnvelopeStage as Opn2EnvelopeStage, Opn2};
pub use top_opnb::FmEnvelopeStage as OpnbFmEnvelopeStage;
pub use top_sh7604::{decode as sh2_decode, isa::Registers as Sh2Registers};
pub use top_state::{
    Cursor, DeltaSink, HashCache, MemClass, MemId, PAGE, Pending, Scratch, Slot, StateError,
    StateHash, UndoRecord, ack,
};
pub use top_svp::{Inspection as SvpInspection, isa as ssp1601_decode};
pub use top_time::Time;
pub use top_vdp::{CommitPreview, DmaPhase, FifoEntryView, FifoView};
pub use top_z80::DebugPokeError as Z80DebugPokeError;
pub use top_z80::DebugRegister as Z80DebugRegister;
pub use top_z80::Registers as Z80Registers;
#[doc(hidden)]
pub use x32::pro::SD_IDENTITY_FIELD as PRO_SD_IDENTITY_FIELD;
pub use x32::pro::{
    Battery as ProBattery, FpgaModel as ProFpgaModel, M92_PICTURE_PIXELS, M92Host, M92HostFactory,
    Mount as ProMount, MusicPack as ProMusicPack, ProLoadError, SdFile as ProSdFile,
    Track as ProTrack, VirtualSd as ProVirtualSd,
};
pub use x32::{
    BootFixture, S32x, S32xAdapterView, S32xBufferedView, S32xDebugView, S32xDreqView,
    S32xEncoderView, S32xFileTools, S32xFillView, S32xFirmware, S32xIrq, S32xMachine, S32xPeer,
    S32xProfile, S32xPwmView, S32xVdpView, Sh2Engines,
};

pub use top_sh7604::counts as sh2_counts;
pub use top_audio::{MdAudioMix, MdBoardFilter};
pub use top_bus::{av, bus_probes, work};
pub use top_cart as cartridge;
pub use top_io::{Accessory, Attachment, Event as InputEvent, GunInput, PortId, Socket, buttons};

pub use top_state::file::{
    Compatibility, Error as FileError, Key as FileChunkKey, LoadReport, SessionChunk,
};

pub use top_bus::observe;
pub use top_m68000::Registers as M68kRegisters;
