// SPDX-License-Identifier: MPL-2.0
//! One MD host with independent 32X and Mega CD links.
//! See docs/design/32xcd-composition.md, D1–D8.

mod debugger;
mod driver;
pub(super) mod file;
pub(crate) mod ids;
pub(crate) mod ram_cart;
mod session;

use alloc::{boxed::Box, vec::Vec};
use core::num::NonZeroU64;
use sha2::{Digest, Sha256};
use top_bus::{AdapterObservation, RecordPhase, Transaction, av};
use top_state::{
    Form, MachineIdentity, MemBlock, Scratch, Stateful, Synced,
    file::{Error as FileError, FileMachine, Identity, IdentityField, Medium},
    pod_enum, pod_struct,
};
use top_time::{Time, Timebase};

use crate::{
    Board, CdBios, CdLoadError, CdMachine, CdToc, Composition, Exec, Execution, FieldInterval,
    MdCd, MdLoadError, MdMachine, MdOptions, Mode1Config, Observer, ResourceTable, Rewind,
    RunOutcome, S32xFirmware, StateError, System, TableKind,
    cartridge::Image,
    mcd::{self, Boot, CdConfig, CdIsland, CdLink, CdScalars, MD},
    md,
    profile::{Hooks, Stage},
    x32::{
        XIsland, XLink, XScalars,
        cooperative::MainService,
        map::{BootPolicy, CartridgeSlot},
    },
};

/// The four firmware roles are mandatory in both boot modes.
#[derive(Clone)]
pub struct S32xCdFirmware {
    pub cd: CdBios,
    pub adapter: S32xFirmware,
}

/// Matching firmware does not certify the mounted disc (32xcd/system.md §5).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DiscAcceptance {
    Unverified,
}

impl S32xCdFirmware {
    #[must_use]
    pub const fn disc_acceptance(&self) -> DiscAcceptance {
        DiscAcceptance::Unverified
    }
}

/// One Mega Drive with both the 32X and Mega CD attached.
pub struct S32xCd;

// 0x32434401 is reserved for the complete C4b contract.
const BEHAVIOUR_EPOCH: u32 = 0x3243_4408;
const PROFILE_CONTRACT: &[u8] = b"32X CD; unwired SCI; default X grid; C4.1";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Profile {
    Exact,
    Play,
}
pod_enum!(Profile: u8 { Exact = 0, Play = 1 });

impl Profile {
    /// Whether this execution profile can run the composed machine.
    #[must_use]
    pub const fn available(self) -> bool {
        matches!(self, Self::Exact | Self::Play)
    }

    const fn table(self) -> TableKind {
        match self {
            Self::Exact => TableKind::Exact,
            Self::Play => TableKind::Fast,
        }
    }

    const fn identity(self) -> &'static [u8] {
        match self {
            Self::Exact => b"Exact",
            Self::Play => b"Play",
        }
    }
}

/// Configuration for cartridge boot with a Mega CD attached. A `None`
/// selection leaves the tray empty, even when other discs are available.
#[non_exhaustive]
pub struct S32xCdMode1Config {
    pub board: Board,
    pub options: MdOptions,
    pub profile: Profile,
    pub firmware: S32xCdFirmware,
    pub discs: Vec<CdToc>,
    pub inserted: Option<u32>,
}

impl S32xCdMode1Config {
    #[must_use]
    pub fn new(
        board: Board,
        options: MdOptions,
        profile: Profile,
        firmware: S32xCdFirmware,
        discs: Vec<CdToc>,
        inserted: Option<u32>,
    ) -> Self {
        Self {
            board,
            options,
            profile,
            firmware,
            discs,
            inserted,
        }
    }
}

pub(crate) struct Power<'a> {
    pub board: Board,
    pub options: MdOptions,
    pub profile: Profile,
    pub boot: Boot,
    pub cartridge: Option<Image>,
    pub pcb: Option<(ram_cart::PcbConfig, Box<[u8]>)>,
    pub pro: Option<crate::ProMount>,
    pub tmss: Box<[u8]>,
    pub irom: &'a [u8],
    pub save: Option<&'a [u8]>,
    pub firmware: S32xCdFirmware,
    pub discs: Vec<CdToc>,
    pub inserted: Option<u32>,
}

pub struct Machine {
    md: MdMachine,
    x: XIsland,
    cd: CdIsland,
    links: Links,
    config: Config,
}

#[derive(Clone)]
pub struct Config {
    cd: CdConfig,
    slot: CartridgeSlot,
    pcb: Option<ram_cart::PcbConfig>,
    pro: Option<crate::x32::pro::Config>,
    overlay: Box<[u8; 256]>,
    policy: BootPolicy,
    service: MainService,
    profile: Profile,
    initial_video: crate::x32::InitialVideo,
    adapter_firmware: [([u8; 32], u64); 3],
}

struct Links {
    x: XLink,
    cd: CdLink,
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum MdLink {
    Local,
    Cd,
    X32,
}
pod_enum!(MdLink: u8 { Local = 0, Cd = 1, X32 = 2 });

// CdScalars contains the sole MD subtree, Sub, CD devices and CD crossings.
// XScalars excludes the MD and the standalone seam harness.
#[derive(Clone, Copy)]
pub struct Scalars {
    host_cd: CdScalars,
    x: XScalars,
    link: XLink,
    profile: Profile,
    projected: u64,
    md_links: [MdLink; 3],
    pcb_pages: Option<[u8; 2]>,
    pro: Option<crate::x32::pro::State>,
}
pod_struct!(Scalars {
    1 => host_cd: CdScalars, 2 => x: XScalars, 3 => link: XLink,
    4 => profile: Profile, 5 => projected: u64, 6 => md_links: [MdLink; 3], 7 => pcb_pages: Option<[u8; 2]>,
    8 => pro: Option<crate::x32::pro::State>,
});

impl Scalars {
    fn validate_links(&self, c: &Config) -> Result<(), StateError> {
        let link = &self.link;
        let md = &self.host_cd.md;
        if !match (c.pcb, self.pcb_pages) {
            (Some(pcb), Some(pages)) => pcb.valid_pages(pages),
            (None, None) => true,
            _ => false,
        } || self.profile != c.profile
            || self.projected != md.audio_edge()
            || self.projected != self.x.edge()
            || !link.map.valid()
            || link.map.vres_at.is_some_and(|at| at >= self.projected)
            || link.map.boot_fired & !c.policy.enabled(crate::VideoHacks::STRICT).bits() != 0
            || link
                .irq_edges
                .iter()
                .flatten()
                .any(|&at| at < self.projected || at == u64::MAX)
            || !self
                .x
                .valid_host_state(md, c.cd.md_config(), link.sound_cart_end)
        {
            return Err(StateError::InvalidScalar);
        }
        for (slot, &owner) in self.md_links.iter().enumerate() {
            let cd = md.pending_cd_crossing(slot, c.cd.boot());
            let x = owner == MdLink::X32;
            if cd != (owner == MdLink::Cd)
                || x != (c.profile == Profile::Exact
                    && md.pending_tagged_comm(slot, link.map.aden, x, c.policy))
            {
                return Err(StateError::InvalidScalar);
            }
        }
        match (&c.pro, self.pro) {
            (Some(config), Some(pro)) if pro.valid(config) => {}
            (None, None) => {}
            _ => return Err(StateError::InvalidScalar),
        }
        match c.profile {
            Profile::Exact => {
                if !md.matches_tagged_comm(&link.comm_cycle, |slot| {
                    self.md_links[slot] == MdLink::X32
                }) || [&link.comm_cycle, &link.pair_comm_cycle]
                    .into_iter()
                    .any(|cycle| {
                        cycle.phase() == RecordPhase::Granted
                            && (cycle.timing().grant >= self.projected
                                || cycle.pending_effect().is_some_and(|at| at < self.projected))
                    })
                {
                    return Err(StateError::InvalidScalar);
                }
                self.x
                    .validate_serial(c.slot, &link.map, &link.pair_comm_cycle)
            }
            Profile::Play => {
                // Direct MD cycles, including COMM and palette waits, remain
                // local to MD. Neither serial link can own a continuation.
                if link.map.sh_read_high.is_some()
                    || link.comm_cycle != Transaction::default()
                    || link.pair_comm_cycle != Transaction::default()
                    || link.sound_cart_end.is_some()
                {
                    return Err(StateError::InvalidScalar);
                }
                self.x.validate_play(c.service, c.initial_video)
            }
        }
    }
}

impl Stateful for Machine {
    type Scalars = Scalars;
    type Config = Config;
    const CHUNK: [u8; 4] = *b"XCDL";
    const VERSION: u16 = 3; // Schema v1 is reserved for C4b.

    fn config(&self) -> &Config {
        &self.config
    }

    fn save_scalars(&self, out: &mut Scalars) {
        *out = S32xCd::scalar_seed(self);
    }

    fn load_scalars(&mut self, s: &Scalars) {
        self.cd.restore(
            &mut self.md,
            &self.config.cd,
            &mut self.links.cd,
            &s.host_cd,
        );
        self.x.restore(&mut self.md, &s.x);
        self.links.x = s.link;
        if let Some(pro) = self.md.pro_mut() {
            pro.restore(s.pro.as_ref().expect("validated PRO board"));
        }
        if let Some(cart) = self.md.pcb_ram_cart_mut() {
            cart.pages = s.pcb_pages.expect("validated PCB pages");
            cart.written_pages.clear();
        }
    }

    fn validate(s: &Scalars, c: &Config) -> Result<(), StateError> {
        CdMachine::validate(&s.host_cd, &c.cd)?;
        s.validate_links(c)
    }

    fn validate_cut(s: &Scalars, c: &Config, cut: Time) -> Result<(), StateError> {
        // CD validates the native Sub, stamp, PCM and drive deadlines at T.
        // Its MD subtree validation uses M(T), including the audio cursor.
        CdMachine::validate_image(&s.host_cd, &c.cd, cut)?;
        let timebase = c.cd.timebase();
        if s.projected != timebase.align_up(&mcd::MD, cut) || !s.host_cd.valid_combined_sub_cut() {
            return Err(StateError::InvalidScalar);
        }
        s.validate_links(c)
    }

    fn blocks<F: FnMut(&MemBlock)>(&self, mut f: F) {
        self.md.blocks(&mut f);
        self.x.blocks(&mut f);
        self.cd.blocks(&mut f);
        if let Some(cart) = self.md.pcb_ram_cart() {
            f(&cart.sram);
        }
        if let Some(pro) = self.md.pro() {
            f(&pro.ram);
            f(&pro.sd);
        }
    }

    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, mut f: F) {
        self.md.blocks_mut(&mut f);
        self.x.blocks_mut(&mut f);
        self.cd.blocks_mut(&mut f);
        if let Some(cart) = self.md.pcb_ram_cart_mut() {
            f(&mut cart.sram);
        }
        if let Some(pro) = self.md.pro_mut() {
            f(&mut pro.ram);
            f(&mut pro.sd);
        }
    }
}

impl Composition for S32xCd {
    type Machine = Machine;

    fn table(kind: TableKind) -> &'static ResourceTable {
        ids::tables(kind).0
    }

    fn master_rank(machine: &Machine, master: u8) -> u8 {
        crate::application_rank(master, machine.md.reverse_rank())
    }

    fn scalar_seed(m: &Machine) -> Scalars {
        let host_cd = m.cd.capture(&m.md, &m.config.cd, &m.links.cd);
        let link = m.links.x;
        let md_links = core::array::from_fn(|slot| {
            if host_cd.pending_crossing(slot) {
                MdLink::Cd
            } else if link.comm_cycle.phase() == RecordPhase::Granted
                && usize::from(link.comm_cycle.req().master) == slot
            {
                MdLink::X32
            } else {
                MdLink::Local
            }
        });
        Scalars {
            projected: host_cd.md.audio_edge(),
            host_cd,
            x: m.x.capture(&m.md),
            link,
            profile: m.config.profile,
            md_links,
            pcb_pages: m.md.pcb_ram_cart().map(|cart| cart.pages),
            pro: m.md.pro().map(|cart| cart.state),
        }
    }

    fn admits<X: Exec>(machine: &Machine, exec: &X, kind: TableKind) -> bool {
        if machine.config.profile == Profile::Exact {
            return X::STEPPED && kind == TableKind::Exact;
        }
        #[cfg(feature = "serial-measurement")]
        if X::MEASURE {
            return false;
        }
        #[cfg(feature = "x32-bench")]
        if X::STRUCTURAL {
            return false;
        }
        !X::STEPPED && !X::OBSERVED && !X::COUNTED && exec.table_kind() == TableKind::Fast
    }

    fn device_can_stop(_: &Machine) -> bool {
        true
    }

    fn reference_bounds(m: &Machine, from: crate::Time, target: crate::Time) -> Option<(u64, u64)> {
        m.config.cd.reference_bounds(from, target)
    }
    fn cd_observation_clock(m: &Machine) -> Option<(top_time::DomainTimebase, bool)> {
        Some((m.config.cd.timebase(), m.md.reverse_rank()))
    }

    fn run_interval<X: Exec>(
        m: &mut Machine,
        exec: &mut Execution<'_, X>,
        from: u64,
        target: crate::Time,
    ) -> Result<(), (crate::Time, crate::RunFault)> {
        m.advance(exec, from, target)
    }
    fn run<X: Exec>(m: &mut Machine, exec: &mut Execution<'_, X>, from: u64) {
        m.advance(exec, from, crate::Time::md(exec.target))
            .expect("use domain-qualified 32X CD entry");
    }
}

fn continuation_identity() -> [u64; 4] {
    let [main, sound] = md::continuation_identity();
    let sh = top_sh7604::CONTINUATION_REVISIONS.map(u16::to_be_bytes);
    [
        main,
        sound,
        main,
        u64::from_be_bytes(sh.as_flattened().try_into().unwrap()),
    ]
}

fn adapter_manifest(firmware: &S32xFirmware) -> [([u8; 32], u64); 3] {
    [
        firmware.overlay.as_slice(),
        firmware.master.as_slice(),
        firmware.slave.as_slice(),
    ]
    .map(|bytes| (Sha256::digest(bytes).into(), bytes.len() as u64))
}

impl Config {
    /// Ordered inputs for the machine fingerprint and File identity.
    fn with_identity<T>(
        &self,
        continuations: [u64; 4],
        f: impl FnOnce(&Identity<'_>) -> Result<T, FileError>,
    ) -> Result<T, FileError> {
        self.cd.with_identity(|cd| {
            let epoch = BEHAVIOUR_EPOCH.to_be_bytes();
            let clocks = self.cd.clock_epochs().map(|epoch| {
                let (num, den) = epoch.ratio();
                [
                    num.to_be_bytes(),
                    den.to_be_bytes(),
                    epoch.phase().to_be_bytes(),
                ]
            });
            let boot = self.cd.boot().base().to_be_bytes();
            let slot = [match self.slot {
                CartridgeSlot::Empty => 0,
                CartridgeSlot::Inserted => 1,
                CartridgeSlot::PagedRam => 2,
                CartridgeSlot::Pro => 3,
            }];
            let pcb = self.pcb.map(|pcb| {
                [
                    pcb.capacity.mib(),
                    pcb.slot.number(),
                    u8::from(pcb.write_protected),
                ]
            });
            let policy = [self.policy.comm, self.policy.ren, self.policy.strict].map(u8::from);
            let service = self.service.play_identity(false);
            let tables = [TableKind::Fast, TableKind::Exact]
                .map(|kind| S32xCd::table(kind).fingerprint().to_be_bytes());
            let continuations = continuations.map(u64::to_be_bytes);
            let mut fields: Vec<_> = cd
                .fields
                .iter()
                .map(|field| IdentityField {
                    name: field.name,
                    bytes: field.bytes,
                })
                .collect();
            let extra: [(&str, &[u8]); 11] = [
                ("32X CD composition", PROFILE_CONTRACT),
                ("32X CD behaviour epoch", &epoch),
                ("32X CD profile", self.profile.identity()),
                ("32X CD expansion base", &boot),
                ("32X CD cartridge slot", &slot),
                ("32X CD boot policy", &policy),
                ("32X CD Main service", service.as_bytes()),
                (
                    "32X CD oscillator ratio and phase",
                    clocks[0].as_flattened(),
                ),
                ("32X CD drive ratio and phase", clocks[1].as_flattened()),
                ("32X CD table fingerprints", tables.as_flattened()),
                (
                    "32X CD continuation revisions",
                    continuations.as_flattened(),
                ),
            ];
            fields.extend(
                extra
                    .into_iter()
                    .map(|(name, bytes)| IdentityField { name, bytes }),
            );
            if let Some(bytes) = pcb.as_ref() {
                fields.push(IdentityField {
                    name: "16MB-PCB-CD32X configuration",
                    bytes,
                });
            }
            if let Some(pro) = &self.pro {
                fields.extend([
                    IdentityField {
                        name: crate::x32::pro::SD_IDENTITY_FIELD,
                        bytes: &pro.sd_identity,
                    },
                    IdentityField {
                        name: "Mega EverDrive PRO configuration",
                        bytes: &pro.identity,
                    },
                ]);
            }
            // Mega CD BIOS is the last inherited entry. Append X firmware in
            // 68000, master SH-2, slave SH-2 order.
            let manifest: Vec<_> = cd
                .manifest
                .iter()
                .map(|m| Medium {
                    hash: m.hash,
                    len: m.len,
                })
                .chain(
                    self.adapter_firmware
                        .into_iter()
                        .map(|(hash, len)| Medium { hash, len }),
                )
                .collect();
            f(&Identity {
                fields: &fields,
                manifest: &manifest,
                ..*cd
            })
        })
    }
}

fn fingerprint(id: &Identity<'_>) -> [u8; 16] {
    let mut digest = Sha256::new();
    digest.update(b"32X CD identity");
    digest.update(id.power.seed.to_be_bytes());
    digest.update([id.power.profile as u8]);
    digest.update((id.fields.len() as u64).to_be_bytes());
    for field in id.fields {
        for bytes in [field.name.as_bytes(), field.bytes] {
            digest.update((bytes.len() as u64).to_be_bytes());
            digest.update(bytes);
        }
    }
    digest.update((id.manifest.len() as u64).to_be_bytes());
    for media in id.manifest {
        digest.update(media.hash);
        digest.update(media.len.to_be_bytes());
    }
    digest.finalize()[..16].try_into().unwrap()
}

impl System<S32xCd> {
    /// Power on a pure-disc 32X CD machine in the Exact profile.
    ///
    /// # Errors
    /// Refuses incompatible firmware, media, or machine options.
    pub fn power_on_32xcd_disc(
        board: Board,
        options: MdOptions,
        firmware: S32xCdFirmware,
        discs: Vec<CdToc>,
        inserted: Option<u32>,
        instance: NonZeroU64,
    ) -> Result<Self, CdLoadError> {
        Self::power_on_32xcd_disc_with_profile(
            board,
            options,
            Profile::Exact,
            firmware,
            discs,
            inserted,
            instance,
        )
    }

    /// Power on a pure-disc 32X CD machine with an admitted profile.
    ///
    /// # Errors
    /// Refuses an unavailable profile, incompatible firmware, media, or options.
    pub fn power_on_32xcd_disc_with_profile(
        board: Board,
        options: MdOptions,
        profile: Profile,
        firmware: S32xCdFirmware,
        discs: Vec<CdToc>,
        inserted: Option<u32>,
        instance: NonZeroU64,
    ) -> Result<Self, CdLoadError> {
        if !profile.available() {
            return Err(CdLoadError::InvalidProfile);
        }
        Self::power_on_32xcd(
            Power {
                board,
                options,
                profile,
                boot: Boot::Disc,
                cartridge: None,
                pcb: None,
                pro: None,
                tmss: Box::default(),
                irom: &[],
                save: None,
                firmware,
                discs,
                inserted,
            },
            instance,
        )
    }

    /// Power on from a normalized 32X cartridge with the Mega CD attached.
    /// `save` is the cartridge's native save image. The CD's regional BRAM
    /// is loaded separately through `import_cd_bram`.
    ///
    /// # Errors
    /// Refuses an empty cartridge, incompatible firmware or machine options,
    /// a conflicting cartridge board, a wrong save length, or invalid media.
    pub fn power_on_32xcd_mode1(
        config: S32xCdMode1Config,
        cartridge: Image,
        tmss: Box<[u8]>,
        irom: &[u8],
        save: Option<&[u8]>,
        instance: NonZeroU64,
    ) -> Result<Self, CdLoadError> {
        Self::power_on_32xcd(
            Power {
                board: config.board,
                options: config.options,
                profile: config.profile,
                boot: Boot::Cartridge,
                cartridge: Some(cartridge),
                pcb: None,
                pro: None,
                tmss,
                irom,
                save,
                firmware: config.firmware,
                discs: config.discs,
                inserted: config.inserted,
            },
            instance,
        )
    }

    /// Cold start with a Mega `EverDrive` PRO and an optional boot program.
    ///
    /// # Errors
    /// Refuses unsupported FPGA, incompatible media or invalid machine options.
    pub fn power_on_32xcd_pro(
        config: S32xCdMode1Config,
        cartridge: Option<Image>,
        tmss: Box<[u8]>,
        pro: crate::ProMount,
        save: Option<&[u8]>,
        instance: NonZeroU64,
    ) -> Result<Self, CdLoadError> {
        Self::power_on_32xcd(
            Power {
                board: config.board,
                options: config.options,
                profile: config.profile,
                boot: if cartridge.is_some() {
                    Boot::Cartridge
                } else {
                    Boot::Disc
                },
                cartridge,
                pcb: None,
                pro: Some(pro),
                tmss,
                irom: &[],
                save,
                firmware: config.firmware,
                discs: config.discs,
                inserted: config.inserted,
            },
            instance,
        )
    }

    /// Native cartridge SRAM, EEPROM or flash save image. Disc boot returns
    /// an empty slice. A mounted PCB uses `x32cd_pcb_battery`.
    #[must_use]
    pub fn export_save(&self) -> &[u8] {
        self.machine.sys.md.export_save().unwrap_or_default()
    }

    /// Import the native cartridge's persistent image at the current cut.
    ///
    /// # Errors
    /// Refuses a length different from that of the native save device.
    pub fn import_save(&mut self, bytes: &[u8]) -> Result<(), top_cart::CartError> {
        self.machine.sys.md.import_save(bytes)?;
        self.debug_epoch = self.debug_epoch.wrapping_add(1);
        Ok(())
    }

    /// Power on from CD with a non-bootable paged PCB. Existing battery bytes
    /// replace the erased prefix up to the configured capacity.
    ///
    /// # Errors
    /// Refuses incompatible firmware, media, or machine options.
    #[allow(clippy::too_many_arguments)] // The existing disc boot inputs plus the mounted board.
    pub fn power_on_32xcd_pcb(
        board: Board,
        options: MdOptions,
        profile: Profile,
        firmware: S32xCdFirmware,
        discs: Vec<CdToc>,
        inserted: Option<u32>,
        instance: NonZeroU64,
        pcb: ram_cart::PcbConfig,
        battery: Box<[u8]>,
    ) -> Result<Self, CdLoadError> {
        Self::power_on_32xcd(
            Power {
                board,
                options,
                profile,
                boot: Boot::Disc,
                cartridge: None,
                pcb: Some((pcb, battery)),
                pro: None,
                tmss: Box::default(),
                irom: &[],
                save: None,
                firmware,
                discs,
                inserted,
            },
            instance,
        )
    }

    /// First MD reference tick at or after the joint machine cut.
    #[must_use]
    pub fn next_md_tick(&self) -> Time {
        Time::md(
            self.machine
                .sys
                .config
                .cd
                .timebase()
                .align_up(&MD, self.cut()),
        )
    }

    #[must_use]
    pub fn predict_field(&self) -> Option<FieldInterval> {
        self.machine
            .sys
            .md
            .predict_field_at(self.next_md_tick().edge)
    }

    #[must_use]
    pub fn field_info(&self, index: u64, interval: FieldInterval) -> av::FieldInfo {
        self.machine.sys.md.field_info_at(index, interval)
    }

    /// Deliver the composite, optional unoccluded inputs and audio through the
    /// exclusive MD projection of the retained cut. The second return value
    /// reports the first missing MARS source span.
    pub fn run_32xcd_video<X: Exec>(
        &mut self,
        exec: &mut X,
        target: Time,
        recovery: &mut crate::Slot<Machine>,
        composite: &mut impl av::FrameSink,
        audio: &mut impl av::AudioSink,
        layers: Option<(&mut dyn av::FrameSink, &mut dyn av::FrameSink)>,
    ) -> (
        RunOutcome<<X::Obs as Observer>::Reason>,
        Option<AdapterObservation>,
    )
    where
        X::Obs: Rewind,
    {
        if exec.stopping() || !S32xCd::admits(&self.machine.sys, exec, exec.table_kind()) {
            return (RunOutcome::InvalidPolicy, None);
        }
        let start = self.next_md_tick().edge;
        let sys = &mut self.machine.sys;
        sys.x.begin_capture(start);
        sys.md.begin_output(crate::MdOutput::default(), true);
        let outcome = self.run_until(exec, target, recovery);
        let hooks = exec.hooks();
        let md = {
            let _audio = hooks.scope(Stage::Mix);
            self.machine.sys.md.publish_output(&outcome, &mut (), audio)
        };
        let _video = hooks.scope(Stage::Video);
        let end = matches!(
            outcome,
            RunOutcome::Reached(_)
                | RunOutcome::Stopped { .. }
                | RunOutcome::DeviceStopped { .. }
                | RunOutcome::UnknownHardware { .. }
                | RunOutcome::MediaFault { .. }
        )
        .then(|| self.next_md_tick().edge);
        let missing = self
            .machine
            .sys
            .x
            .finish_capture(end, md, composite, layers);
        (outcome, missing)
    }

    pub(crate) fn power_on_32xcd(
        power: Power<'_>,
        instance: NonZeroU64,
    ) -> Result<Self, CdLoadError> {
        Self::power_on_32xcd_with_phases(power, instance, 0, 0)
    }

    #[allow(clippy::too_many_lines)] // Validate one boot plan before composing its islands.
    fn power_on_32xcd_with_phases(
        power: Power<'_>,
        instance: NonZeroU64,
        phase: u64,
        drive_phase: u64,
    ) -> Result<Self, CdLoadError> {
        let Power {
            mut board,
            mut options,
            profile,
            boot,
            cartridge,
            pcb,
            pro,
            tmss,
            irom,
            save,
            firmware,
            discs,
            inserted,
        } = power;
        let pro = pro
            .map(|mount| {
                crate::x32::pro::Cart::new(
                    mount,
                    cartridge.as_ref().map(|image| image.bytes().into()),
                    save.unwrap_or_default(),
                    board.pal,
                )
                .map_err(MdLoadError::MegaEverDrivePro)
            })
            .transpose()?;
        let (mut slot, mut image) = match (boot, cartridge) {
            (Boot::Disc, None) if options.cartridge_board.is_none() => {
                board.boot_tmss = false;
                (
                    if pcb.is_some() {
                        CartridgeSlot::PagedRam
                    } else {
                        CartridgeSlot::Empty
                    },
                    Image::from_raw(Box::default()),
                )
            }
            (Boot::Cartridge, Some(image)) if pcb.is_none() && !image.bytes().is_empty() => {
                (CartridgeSlot::Inserted, image)
            }
            _ => return Err(CdLoadError::InvalidProfile),
        };
        if pro.is_some() {
            slot = CartridgeSlot::Pro;
            if boot == Boot::Cartridge {
                image = crate::x32::pro::cartridge_image(&image);
                options = crate::x32::pro::cart_options(options, board.pal);
            }
        }
        mcd::validate_disc_set(&discs, inserted)?;
        // Save the adapter switches here so only the 32X policy binds them in the identity.
        let policy = BootPolicy::from_options(options);
        if (profile == Profile::Play && policy.strict)
            || options
                .video_hacks
                .is_some_and(|bits| bits.used(crate::HackId::X32FastCartridgeRom))
        {
            return Err(CdLoadError::InvalidProfile);
        }
        options.video_hacks = options.video_hacks.map(|bits| {
            bits.with(crate::HackId::X32PreEnableComm, false)
                .with(crate::HackId::X32ResetEnable, false)
        });
        let (attachment, _) = System::<MdCd>::build_attachment(
            Mode1Config {
                board,
                options,
                bios: firmware.cd,
                toc: CdToc::default(),
                phase,
                drive_phase,
                strict: policy.strict,
                word: crate::WordRamProfile::default(),
            },
            image,
            tmss,
            irom,
            if pro.is_some() { None } else { save },
            (boot, crate::mcd::DiscSet::Cd(discs), inserted),
        )?;
        let (mut md, cd, cd_link, config) = attachment.into_parts();
        let pcb_config = pcb.as_ref().map(|(config, _)| *config);
        if let Some((config, bytes)) = pcb {
            md.mount_pcb_ram_cart(ram_cart::PcbRamCart::new(config, &bytes));
        }
        let pro_config = pro.as_ref().map(|p| p.config.clone());
        if let Some(pro) = pro {
            md.mount_pro(pro);
        }
        md.enable_cd_pwm_mix();
        let service = MainService::CD;
        let play = profile == Profile::Play;
        let adapter_firmware = adapter_manifest(&firmware.adapter);
        let (x, map, overlay) = XIsland::for_cd(&md, slot, firmware.adapter, play);
        let machine = Machine {
            md,
            config: Config {
                initial_video: x.initial_video(),
                cd: config,
                slot,
                pcb: pcb_config,
                pro: pro_config,
                overlay,
                profile,
                policy,
                service,
                adapter_firmware,
            },
            x,
            cd,
            links: Links {
                cd: cd_link,
                x: XLink {
                    map,
                    comm_cycle: Transaction::default(),
                    pair_comm_cycle: Transaction::default(),
                    sound_cart_end: None,
                    irq_edges: [None; 3],
                },
            },
        };
        let continuations = continuation_identity();
        let fingerprint = machine
            .config
            .with_identity(continuations, |id| Ok(fingerprint(id)))
            .expect("hashing the combined identity is infallible");
        Synced::new(
            machine,
            instance,
            &MachineIdentity {
                fingerprint,
                behaviour_epoch: BEHAVIOUR_EPOCH,
                tables: S32xCd::table(profile.table()).fingerprint(),
                continuations: &continuations,
                host_event_capacity: md::HOST_CAPACITY,
            },
        )
        .map(Self::new)
        .map_err(|e| CdLoadError::Md(MdLoadError::State(e)))
    }
}

impl System<S32xCd> {
    #[must_use]
    pub const fn x32cd_positional_len(&self) -> usize {
        top_state::size_bound(&self.machine)
    }

    /// Encode a Positional checkpoint for this combined configuration.
    ///
    /// # Errors
    /// Refuses a provisional cut or a short output.
    pub fn encode_x32cd(
        &self,
        out: &mut [u8],
        scratch: &mut Scratch<Machine>,
    ) -> Result<(), StateError> {
        top_state::encode(&self.machine, Form::Positional, out, scratch)
    }

    /// Restore a validated Positional checkpoint.
    ///
    /// # Errors
    /// Refuses an incompatible identity or an invalid machine cut.
    pub fn decode_x32cd(
        &mut self,
        input: &[u8],
        scratch: &mut Scratch<Machine>,
    ) -> Result<(), StateError> {
        top_state::decode_checked(
            &mut self.machine,
            Form::Positional,
            input,
            scratch,
            Machine::validate_cut,
        )?;
        self.debug_epoch = self.debug_epoch.wrapping_add(1);
        Ok(())
    }
}

#[cfg(test)]
#[path = "../../tests/support/x32cd_fixture.rs"]
mod fixture;

#[cfg(test)]
#[path = "../../tests/support/x32cd_differential.rs"]
pub(crate) mod differential;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{CD_BIOS_LEN, CdBiosStatus, CdModel, CdRegion, CdTrack, MemClass, Time};
    use alloc::vec;
    use top_state::Slot;
    use top_time::DomainId;

    pub(super) fn power(boot: Boot, profile: Profile) -> Power<'static> {
        let board = Board::EARLY_NTSC;
        let cd = CdBios::new(
            vec![0; CD_BIOS_LEN].into(),
            CdRegion::Usa,
            CdModel::Model1,
            CdBiosStatus::Candidate,
        )
        .unwrap();
        let disc = CdToc::new(
            Box::new([CdTrack {
                start: 0,
                index_one: 150,
                data: true,
            }]),
            177,
        )
        .unwrap()
        .with_fingerprint([1; 32]);
        Power {
            board,
            profile,
            boot,
            options: MdOptions::default(),
            firmware: S32xCdFirmware {
                cd,
                adapter: S32xFirmware {
                    overlay: Box::new([0x12; 256]),
                    master: Box::new([0x34; 2048]),
                    slave: Box::new([0x56; 1024]),
                },
            },
            pcb: None,
            pro: None,
            cartridge: (boot == Boot::Cartridge).then(|| Image::from_raw(vec![0; 0x400].into())),
            tmss: Box::default(),
            irom: &[],
            save: None,
            discs: vec![disc],
            inserted: Some(0),
        }
    }

    pub(super) fn build(p: Power<'_>) -> Result<System<S32xCd>, CdLoadError> {
        System::power_on_32xcd(p, NonZeroU64::MIN)
    }

    fn hash(system: &mut System<S32xCd>) -> u64 {
        let (mut scratch, mut cache) = system.hash_tools();
        system.state_hash(&mut scratch, &mut cache).unwrap()
    }

    fn positional(system: &System<S32xCd>) -> Vec<u8> {
        let mut bytes = vec![0; system.x32cd_positional_len()];
        system
            .encode_x32cd(&mut bytes, &mut system.state_scratch())
            .unwrap();
        bytes
    }

    fn assert_refused(
        live: &mut System<S32xCd>,
        slot: &mut Slot<Machine>,
        bytes: &[u8],
        errors: [StateError; 2],
    ) {
        live.machine.sys.blocks_mut(|block| {
            if let Some(byte) = block.get(0) {
                assert!(block.set(0, byte ^ 0xff));
            }
        });
        let before = hash(live);
        let cut = live.cut();
        let debug_epoch = live.debug_epoch;
        assert_eq!(live.load(slot), Err(errors[0]));
        assert_eq!(hash(live), before);
        assert_eq!(live.cut(), cut);
        assert_eq!(live.debug_epoch, debug_epoch);
        assert_eq!(
            live.decode_x32cd(bytes, &mut live.state_scratch()),
            Err(errors[1])
        );
        assert_eq!(hash(live), before);
        assert_eq!(live.cut(), cut);
        assert_eq!(live.debug_epoch, debug_epoch);
    }

    fn with_two_discs(profile: Profile) -> Power<'static> {
        let mut p = power(Boot::Disc, profile);
        p.discs.push(p.discs[0].clone().with_fingerprint([2; 32]));
        p
    }

    #[test]
    fn rejects_inconsistent_slot_media_region_and_profile() {
        for boot in [Boot::Disc, Boot::Cartridge] {
            let mut p = power(boot, Profile::Exact);
            p.boot = if boot == Boot::Disc {
                Boot::Cartridge
            } else {
                Boot::Disc
            };
            assert_eq!(build(p).err(), Some(CdLoadError::InvalidProfile));
            let mut p = power(boot, Profile::Exact);
            p.board.overseas = false;
            assert_eq!(
                build(p).err(),
                Some(CdLoadError::BiosRegionMismatch {
                    board: Some(CdRegion::Japan),
                    bios: CdRegion::Usa
                })
            );
            let mut p = power(boot, Profile::Play);
            p.options.strict_video = true;
            assert_eq!(build(p).err(), Some(CdLoadError::InvalidProfile));
            let mut p = power(boot, Profile::Exact);
            p.inserted = Some(1);
            assert_eq!(build(p).err(), Some(CdLoadError::InvalidProfile));
            let mut p = power(boot, Profile::Exact);
            p.discs.push(CdToc::default());
            assert_eq!(build(p).err(), Some(CdLoadError::InvalidProfile));
        }
        let mut p = power(Boot::Cartridge, Profile::Exact);
        p.cartridge = Some(Image::from_raw(Box::default()));
        assert_eq!(build(p).err(), Some(CdLoadError::InvalidProfile));
    }

    // Single-source cold adapter levels and CD gate ownership, system.md §§2–3.
    #[test]
    fn cold_pins_follow_the_slot_with_no_disc_inserted() {
        for (boot, slot) in [
            (Boot::Disc, CartridgeSlot::Empty),
            (Boot::Cartridge, CartridgeSlot::Inserted),
        ] {
            let mut p = power(boot, Profile::Exact);
            p.inserted = None;
            let mut system = build(p).unwrap();
            let m = &mut system.machine.sys;
            m.cd.assert_cold(&m.links.cd);
            m.x.assert_cold(slot);
            assert_eq!(m.config.slot, slot);
            assert!(m.config.policy.ren);
            let map = &mut m.links.x.map;
            assert!(map.released && !map.aden && !map.rv && !map.irq.fm);
            assert_eq!(
                map.read(
                    m.config.overlay.as_slice(),
                    &crate::x32::map::Comm::EMPTY,
                    0x70
                ),
                0x12
            );
            let req = top_bus::CycleReq {
                master: crate::MasterSlot::MasterSh2 as u8,
                addr: 0x2000_4000,
                size: top_bus::Size::Word,
                ..Default::default()
            };
            assert_eq!(
                map.irq.access_with_slot(&req, map.aden, m.config.slot).0 & 0x300,
                if boot == Boot::Disc { 0x100 } else { 0 }
            );
            let port = m.cd.port(&m.config.cd, &mut m.links.cd);
            assert!(port.boot() == boot);
            assert_eq!(
                port.boot().base(),
                if boot == Boot::Disc { 0 } else { 0x40_0000 }
            );
            assert_eq!(system.cut(), Time::md(0));
        }
    }

    #[test]
    fn pro_combined_file_restores_mapper_timer_and_pending_music() {
        use crate::{ProMount, ProMusicPack, ProSdFile, ProTrack, ProVirtualSd};
        use top_bus::{CycleKind, CycleReq, Size};
        let build_pro = |sd| {
            let mut p = power(Boot::Disc, Profile::Play);
            p.pro = Some(ProMount {
                music: Some(
                    ProMusicPack::new(vec![ProTrack {
                        number: 2,
                        samples: vec![[111, -111]; 1000].into(),
                    }])
                    .unwrap(),
                ),
                sd,
                ..ProMount::default()
            });
            build(p).unwrap()
        };
        let sd = ProVirtualSd {
            capacity: 1024,
            rom_path: "/fixture.32x".into(),
            files: vec![ProSdFile {
                path: "/data".into(),
                data: Box::new([1, 2, 3]),
            }],
        };
        let q = |addr, data| CycleReq {
            addr,
            data,
            size: Size::Word,
            kind: CycleKind::Write,
            ..CycleReq::default()
        };
        let mut source = build_pro(Some(sd.clone()));
        let cart = source.machine.sys.md.pro_mut().unwrap();
        cart.time_write(&q(0xa1_30f2, 31));
        assert_eq!(cart.time_read(0xa1_30d6), Some(0));
        cart.write(&q(0x03_f7fa, 0xcd54), 0x03_f7fa, false);
        cart.write(&q(0x03_f7fe, 0x1202), 0x03_f7fe, false);
        cart.write(&q(0x03_f7fe, 0x1300), 0x03_f7fe, false);
        assert_eq!(cart.pcm(0), [0; 2]);

        let mut tools = source.x32cd_file_tools(0).unwrap();
        let mut file = vec![0; tools.size_bound()];
        let length = source.save_x32cd_file(&mut file, &mut tools).unwrap();
        let before = hash(&mut source);
        let mut no_sd = build_pro(None);
        let before_refusal = hash(&mut no_sd);
        let mut no_sd_tools = no_sd.x32cd_file_tools(0).unwrap();
        assert_eq!(
            no_sd
                .load_x32cd_file(&file[..length], &mut no_sd_tools)
                .err(),
            Some(top_state::file::Error::Identity(
                crate::PRO_SD_IDENTITY_FIELD
            )),
        );
        assert_eq!(hash(&mut no_sd), before_refusal);

        let mut restored = build_pro(Some(sd));
        restored
            .load_x32cd_file(&file[..length], &mut tools)
            .unwrap();
        assert_eq!(hash(&mut restored), before);
        let cart = restored.machine.sys.md.pro_mut().unwrap();
        assert_eq!(cart.time_read(0xa1_30d6), Some(1));
        assert_eq!(cart.read(0x03_f7fe, Size::Word), 0xffff);
        cart.vblank(0);
        assert_eq!(cart.pcm(0), [111, -111]);
        assert_eq!(cart.read(0x03_f7fe, Size::Word), 0xffff);
        cart.vblank(10_000_000);
        assert_eq!(cart.pcm(10_000_000), [0; 2]);
        assert_eq!(cart.read(0x03_f7fe, Size::Word), 0);
    }

    fn pro_write_fixture(
        profile: Profile,
        address: u32,
        datum: u16,
        protected: bool,
    ) -> Power<'static> {
        let mut p = power(Boot::Disc, profile);
        p.pro = Some(crate::ProMount {
            write_protected: protected,
            ..crate::ProMount::default()
        });
        let mut bios = vec![0; CD_BIOS_LEN];
        bios[..8].copy_from_slice(&[0, 0xff, 0xff, 0xf0, 0, 0, 2, 0]);
        let [hi, mid, lo, end] = address.to_be_bytes();
        let mut code = vec![];
        if address == 0xa0_0000 {
            code.extend([0x33fc, 0x0100, 0x00a1, 0x1100]); // BUSREQ
            code.extend([0x4e71; 16]);
        }
        code.extend([
            0x33fc,
            datum,
            u16::from_be_bytes([hi, mid]),
            u16::from_be_bytes([lo, end]),
            0x60fe,
        ]);
        for (pair, word) in bios[0x200..].chunks_exact_mut(2).zip(code) {
            pair.copy_from_slice(&word.to_be_bytes());
        }
        p.firmware.cd = CdBios::new(
            bios.into_boxed_slice(),
            CdRegion::Usa,
            CdModel::Model1,
            CdBiosStatus::Candidate,
        )
        .unwrap();
        p
    }

    fn pro_main_write_system(
        profile: Profile,
        address: u32,
        datum: u16,
        protected: bool,
    ) -> System<S32xCd> {
        let mut system = build(pro_write_fixture(profile, address, datum, protected)).unwrap();
        system.machine.sys.links.x.map.aden = true;
        system
    }

    #[test]
    fn pro_play_rv_returns_invalid_word_and_bytes_to_the_sh() {
        let mut p = pro_write_fixture(Profile::Play, 0xff_0800, 0x5678, false);
        p.firmware.adapter.master[..28].copy_from_slice(&[
            0, 0, 0, 8, 0x06, 0x03, 0xf0, 0, // Reset PC and SP.
            0xd1, 0x03, // Load the cache-through cart address.
            0x60, 0x11, // MOV.W @R1,R0
            0x62, 0x10, // MOV.B @R1,R2
            0x71, 0x01, // ADD #1,R1
            0x63, 0x10, // MOV.B @R1,R3
            0xaf, 0xfe, 0, 9, 0, 0, // BRA to itself, NOP, padding.
            0x22, 0x08, 0, 0,
        ]);
        p.firmware.adapter.slave[..12]
            .copy_from_slice(&[0, 0, 0, 8, 0x06, 0x03, 0xf0, 0, 0xaf, 0xfe, 0, 9]);
        let mut system = build(p).unwrap();
        let map = &mut system.machine.sys.links.x.map;
        map.aden = true;
        map.rv = true;
        map.released = true;
        let mut slot = system.slot();
        let end = Time::md(2500);
        assert_eq!(
            system.run_until(&mut crate::Play, end, &mut slot),
            RunOutcome::Reached(end)
        );
        let regs = &system.debug_sh_registers()[0].regs;
        assert_eq!([regs.r[0], regs.r[2], regs.r[3]], [u32::MAX; 3]);
    }

    #[test]
    fn pro_overlap_snoops_main_ram_vdp_and_cd_writes() {
        check_pro_overlap(
            Profile::Exact,
            crate::Inspect::trace(crate::Silent, TableKind::Exact),
        );
        check_pro_overlap(Profile::Play, crate::Play);
    }

    fn check_pro_overlap<X: Exec>(profile: Profile, mut exec: X)
    where
        X::Obs: Observer<Reason = core::convert::Infallible> + Rewind,
    {
        use top_bus::Size;
        const OFFSET: u32 = 0x08_0000;
        for (addr, datum) in [
            (0xff_0800, 0x5678), // work RAM
            (0xa0_0000, 0x9a9a), // Z80 RAM
            (0xc0_0004, 0x8004), // VDP control
            (0xa1_200e, 0x00cd), // CD gate
        ] {
            let advance = |system: &mut System<S32xCd>, exec: &mut X| {
                let mut slot = system.slot();
                let end = Time::md(6000);
                assert_eq!(
                    system.run_until(exec, end, &mut slot),
                    RunOutcome::Reached(end)
                );
            };
            let mut probe = pro_main_write_system(profile, addr, datum, false);
            advance(&mut probe, &mut exec);
            let (at, written) = probe
                .machine
                .sys
                .md
                .pro()
                .unwrap()
                .last_main_write()
                .unwrap_or_else(|| panic!("Missing {profile:?} Main write to ${addr:06X}"));
            assert_eq!(written, datum, "{profile:?} addr={addr:x}");

            let mut system = pro_main_write_system(profile, addr, datum, false);
            let cart = system.machine.sys.md.pro_mut().unwrap();
            let original = cart.sh_read(OFFSET, Size::Word, at - 1);
            let stored = u32::from(datum);
            assert_ne!(original, stored);
            advance(&mut system, &mut exec);
            let cart = system.machine.sys.md.pro_mut().unwrap();
            assert_eq!(
                cart.read(OFFSET, Size::Word),
                stored,
                "{profile:?} addr={addr:x}"
            );
            assert_eq!(cart.sh_read(OFFSET + 2, Size::Word, at + 1), 0);
            assert_eq!(cart.read(OFFSET + 2, Size::Word), stored);

            if addr == 0xff_0800 {
                let mut protected = pro_main_write_system(profile, addr, datum, true);
                let cart = protected.machine.sys.md.pro_mut().unwrap();
                assert_eq!(cart.sh_read(OFFSET, Size::Word, at - 1), original);
                advance(&mut protected, &mut exec);
                let cart = protected.machine.sys.md.pro().unwrap();
                assert_eq!(cart.read(OFFSET, Size::Word), original);
                assert_eq!(cart.last_main_write(), None);
            }
        }
    }

    #[test]
    #[ignore = "build the authored PRO fixture first"]
    fn pro_authored_mode1_uses_the_same_board_and_keeps_the_tray_attached() {
        extern crate std;
        use crate::{ProMount, ProMusicPack, ProTrack};
        let path = std::env::var_os("TOP_PRO_FIXTURE").expect("path to the authored pro.32x");
        let bytes = std::fs::read(path).unwrap();
        let music = ProMusicPack::new(vec![
            ProTrack {
                number: 2,
                samples: vec![[111, -111]; 1000].into(),
            },
            ProTrack {
                number: 3,
                samples: vec![[222, -222]; 1000].into(),
            },
        ])
        .unwrap();
        let mut power = power(Boot::Cartridge, Profile::Play);
        power.pro = Some(ProMount {
            music: Some(music),
            ..ProMount::default()
        });
        power.cartridge = Some(Image::from_raw(bytes.into()));
        for sh in [
            power.firmware.adapter.master.as_mut_slice(),
            power.firmware.adapter.slave.as_mut_slice(),
        ] {
            sh[..12].copy_from_slice(&[0, 0, 0, 8, 0x06, 0x03, 0xf0, 0, 0xaf, 0xfe, 0x00, 0x09]);
        }
        let mut system = build(power).unwrap();
        let end = Time::md(12_000_000);
        let mut slot = system.slot();
        assert_eq!(
            system.run_until(&mut crate::Play, end, &mut slot),
            RunOutcome::Reached(end)
        );
        assert_eq!(&system.machine.sys.md.work_ram()[0x100..0x104], b"PASS");
        assert_eq!(system.x32cd_media(), (false, Some(0), 1));
        let mut tools = system.x32cd_file_tools(0).unwrap();
        let mut file = vec![0; tools.size_bound()];
        let length = system.save_x32cd_file(&mut file, &mut tools).unwrap();
        system.load_x32cd_file(&file[..length], &mut tools).unwrap();
        assert_eq!(&system.machine.sys.md.work_ram()[0x100..0x104], b"PASS");
    }

    #[test]
    fn blocks_are_unique_with_one_host_and_unseeded_expansion_ram() {
        let system = build(power(Boot::Disc, Profile::Exact)).unwrap();
        let m = &system.machine.sys;
        let mut host = Vec::new();
        m.md.blocks(|b| host.push(b.id()));
        let mut all = Vec::new();
        m.blocks(|b| all.push(b.id()));
        assert!(!host.is_empty() && all.starts_with(&host));
        assert!(all.windows(2).all(|ids| ids[0] < ids[1]));
        let mut x = Vec::new();
        m.x.blocks(|b| {
            if matches!(&b.id().path, b"X32 " | b"XVDP") {
                assert!(b.bytes().iter().all(|&v| v == 0));
                x.push(b.len());
            }
        });
        assert_eq!(x, [262_144, 131_072, 131_072, 512]);
        let mut cd = Vec::new();
        m.cd.blocks(|b| {
            assert_eq!(b.id().path, *b"scd ");
            assert_eq!(b.class() == MemClass::Durable, b.id().key == 5);
            cd.push(b.len());
        });
        assert_eq!(cd, [524_288, 262_144, 16_384, 65_536, 8192]);
    }

    #[test]
    fn exact_rejects_fast_even_at_a_zero_cut() {
        let mut system = build(power(Boot::Disc, Profile::Exact)).unwrap();
        let mut recovery = system.slot();
        assert_eq!(
            system.run_until(&mut crate::Play, Time::md(0), &mut recovery),
            crate::RunOutcome::InvalidPolicy
        );
        assert_eq!(
            system.run_until(&mut crate::Play, Time::md(1), &mut recovery),
            crate::RunOutcome::InvalidPolicy
        );
        assert_eq!(system.cut(), Time::md(0));
    }

    pub(super) fn pending_links_power() -> Power<'static> {
        // Main asserts and releases RES, then polls the CD gate. Both SHs poll COMM
        // independently. Stop with actual physical grants on both links.
        let mut p = power(Boot::Disc, Profile::Exact);
        let mut bios = vec![0; CD_BIOS_LEN];
        bios[..8].copy_from_slice(&[0, 0xff, 0xff, 0xf0, 0, 0, 4, 0]);
        bios[0x400..0x418].copy_from_slice(&[
            0x33, 0xfc, 0, 1, 0, 0xa1, 0x51, 0, // move.w #1,$a15100
            0x33, 0xfc, 0, 3, 0, 0xa1, 0x51, 0, // move.w #3,$a15100
            0x30, 0x39, 0, 0xa1, 0x20, 2, // move.w $a12002,d0
            0x60, 0xf8, // bra.s poll
        ]);
        p.firmware.cd = CdBios::new(
            bios.into(),
            CdRegion::Usa,
            CdModel::Model1,
            CdBiosStatus::Candidate,
        )
        .unwrap();
        let boot = [
            0, 0, 0, 16, 6, 3, 0xf0, 0, // cold PC, SP
            0, 0, 0, 16, 6, 3, 0xf0, 0, // warm PC, SP
            0xd1, 1, 0x60, 0x11, // load pointer, mov.w @r1,r0
            0xaf, 0xfd, 0, 9, // bra poll, nop
            0x20, 0, 0x40, 0x20,
        ];
        p.firmware.adapter.master[..boot.len()].copy_from_slice(&boot);
        p.firmware.adapter.slave[..boot.len()].copy_from_slice(&boot);
        p
    }

    #[test]
    fn exact_cd_retry_keeps_one_post_until_granted() {
        use top_bus::{Access, CycleReq};
        let mut system = build(pending_links_power()).unwrap();
        let m = &mut system.machine.sys;
        let mut cd = m.cd.port(&m.config.cd, &mut m.links.cd);
        let mut window = crate::mcd::Window::default();
        let mut port = crate::md::CdPort::<false> {
            window: &mut window,
            cd: &mut cd,
        };
        let req = CycleReq {
            addr: 0xa1_2002,
            ..CycleReq::default()
        };
        for _ in 0..2 {
            assert_eq!(port.post(req, req.addr, 0, None), Access::Posted);
        }
        let pending = port.window.post.take().unwrap();
        assert_eq!(pending, (req, req.addr));
        let mut inspect = crate::Inspect::trace(crate::Silent, TableKind::Exact);
        let mut exec = crate::Execution::new(&mut inspect, 1, S32xCd::table(TableKind::Exact));
        port.grant_serial(&m.md, &mut exec, 0, pending);
        assert!(matches!(
            port.post(req, req.addr, 0, None),
            Access::Granted(_)
        ));
        assert!(port.window.post.is_none() && port.window.grant.is_none());
    }

    #[test]
    fn both_links_pending_survive_a_cut() {
        let mut system = build(pending_links_power()).unwrap();
        let mut recovery = system.slot();
        let mut inspect = crate::Inspect::trace(crate::Silent, TableKind::Exact);
        let mut reach = |s: &mut System<S32xCd>, edge| {
            let cut = Time::md(edge);
            assert_eq!(
                s.run_until(&mut inspect, cut, &mut recovery),
                crate::RunOutcome::Reached(cut)
            );
        };
        // Inspect every SH clock from power. The field is a deadlock guard.
        for edge in (0..262 * 10_260).step_by(top_time::SH2_TICKS as usize) {
            reach(&mut system, edge);
            let links = &system.machine.sys.links;
            if let (Some(cd), Some(sh)) = (
                links.cd.main_effect(),
                links.x.pair_comm_cycle.pending_effect(),
            ) {
                assert!(cd >= edge && sh >= edge);
                let mut saved = system.slot();
                system.save(&mut saved).unwrap();
                let bytes = positional(&system);
                let mut file_tools = system.x32cd_file_tools(0).unwrap();
                let mut file = vec![0; file_tools.size_bound()];
                let len = system.save_x32cd_file(&mut file, &mut file_tools).unwrap();
                for cd in [false, true] {
                    if cd {
                        system.machine.sys.links.cd.clear_main_grant();
                    } else {
                        system.machine.sys.links.x.pair_comm_cycle = Transaction::default();
                    }
                    let mut missing_grant = system.slot();
                    system.save(&mut missing_grant).unwrap();
                    let grant_bytes = positional(&system);
                    system.load(&mut saved).unwrap();
                    assert_refused(
                        &mut system,
                        &mut missing_grant,
                        &grant_bytes,
                        [StateError::InvalidScalar; 2],
                    );
                    system.load(&mut saved).unwrap();
                }
                let mut hash = system.hash_tools();
                let end = cd.max(sh) + 1;
                reach(&mut system, end);
                let expected = system.state_hash(&mut hash.0, &mut hash.1).unwrap();
                system.load(&mut saved).unwrap();
                assert_eq!(system.machine.sys.links.cd.main_effect(), Some(cd));
                assert_eq!(
                    system.machine.sys.links.x.pair_comm_cycle.pending_effect(),
                    Some(sh)
                );
                reach(&mut system, end);
                assert_eq!(
                    system.state_hash(&mut hash.0, &mut hash.1).unwrap(),
                    expected
                );
                system.decode_x32cd(&bytes, &mut hash.0).unwrap();
                reach(&mut system, end);
                assert_eq!(
                    system.state_hash(&mut hash.0, &mut hash.1).unwrap(),
                    expected
                );
                system
                    .load_x32cd_file(&file[..len], &mut file_tools)
                    .unwrap();
                assert_eq!(system.machine.sys.links.cd.main_effect(), Some(cd));
                assert_eq!(
                    system.machine.sys.links.x.pair_comm_cycle.pending_effect(),
                    Some(sh)
                );
                reach(&mut system, end);
                assert_eq!(
                    system.state_hash(&mut hash.0, &mut hash.1).unwrap(),
                    expected
                );
                return;
            }
        }
        panic!("no overlapping CD and SH grants");
    }

    #[test]
    fn play_rejects_serial_link_state_at_an_active_cut() {
        let mut system = build(power(Boot::Disc, Profile::Play)).unwrap();
        let at = Time::md(210);
        assert_eq!(
            system.run_until(&mut crate::Play, at, &mut system.slot()),
            RunOutcome::Reached(at)
        );
        let m = &system.machine.sys;
        let mut s = S32xCd::scalar_seed(m);
        Machine::validate_cut(&s, &m.config, at).unwrap();
        s.md_links[0] = MdLink::X32;
        assert_eq!(
            Machine::validate_cut(&s, &m.config, at),
            Err(StateError::InvalidScalar)
        );
        s.md_links[0] = MdLink::Local;
        s.link.pair_comm_cycle = Transaction::posted(top_bus::CycleReq::default());
        assert_eq!(
            Machine::validate_cut(&s, &m.config, at),
            Err(StateError::InvalidScalar)
        );
    }

    #[test]
    fn play_refuses_debugger_before_mutation_even_at_power() {
        let mut system = build(power(Boot::Disc, Profile::Play)).unwrap();
        let mut recovery = system.slot();
        for edge in [0, 13, 4096] {
            let at = Time::md(edge);
            assert_eq!(
                system.run_until(&mut crate::Play, at, &mut recovery),
                RunOutcome::Reached(at)
            );
            let before = hash(&mut system);
            for kind in [TableKind::Fast, TableKind::Exact, TableKind::Audit] {
                let mut inspect = crate::Inspect::trace(crate::Silent, kind);
                assert_eq!(
                    system.run_until(&mut inspect, at, &mut recovery),
                    RunOutcome::InvalidPolicy
                );
                assert!(!inspect.stopping);
                assert_eq!(
                    system
                        .run_32xcd_video(
                            &mut inspect,
                            Time::md(edge + 1),
                            &mut recovery,
                            &mut (),
                            &mut (),
                            None
                        )
                        .0,
                    RunOutcome::InvalidPolicy
                );
            }
            assert_eq!(system.cut(), at);
            assert_eq!(hash(&mut system), before);
        }
    }

    #[test]
    fn cold_slot_restores_memory_and_link_state_in_both_profiles() {
        for boot in [Boot::Disc, Boot::Cartridge] {
            for profile in [Profile::Play, Profile::Exact] {
                let mut system = build(power(boot, profile)).unwrap();
                let mut slot = system.slot();
                system.save(&mut slot).unwrap();
                let bytes = positional(&system);
                let (mut scratch, mut cache) = system.hash_tools();
                let hash = system.state_hash(&mut scratch, &mut cache).unwrap();
                for decode in [false, true] {
                    let m = &mut system.machine.sys;
                    m.links.x.map.aden = true;
                    m.blocks_mut(|b| {
                        if !b.is_empty() {
                            assert!(b.set(0, b.bytes()[0] ^ 0xff));
                        }
                    });
                    assert_ne!(system.state_hash(&mut scratch, &mut cache).unwrap(), hash);
                    if decode {
                        system.decode_x32cd(&bytes, &mut scratch).unwrap();
                    } else {
                        system.load(&mut slot).unwrap();
                    }
                    assert_eq!(system.state_hash(&mut scratch, &mut cache).unwrap(), hash);
                    assert!(!system.machine.sys.links.x.map.aden);
                    assert_eq!(system.cut(), Time::md(0));
                }
            }
        }
    }

    #[test]
    fn slot_is_bound_to_profile_firmware_and_ordered_media() {
        let input = || with_two_discs(Profile::Exact);
        let mut system = build(input()).unwrap();
        let mut slot = system.slot();
        system.save(&mut slot).unwrap();
        let bytes = positional(&system);
        for change in 0..7 {
            let mut p = input();
            match change {
                0 => p.profile = Profile::Play,
                1 => p.firmware.adapter.overlay[0] ^= 1,
                2 => p.firmware.adapter.master[0] ^= 1,
                3 => p.firmware.adapter.slave[0] ^= 1,
                4 => {
                    p.firmware.cd = CdBios::new(
                        vec![1; CD_BIOS_LEN].into(),
                        CdRegion::Usa,
                        CdModel::Model1,
                        CdBiosStatus::Candidate,
                    )
                    .unwrap();
                }
                5 => p.discs.reverse(),
                _ => {
                    p.boot = Boot::Cartridge;
                    p.cartridge = Some(Image::from_raw(vec![0; 0x400].into()));
                }
            }
            let positional_error = if change == 0 {
                StateError::Layout
            } else {
                StateError::Identity
            };
            assert_refused(
                &mut build(p).unwrap(),
                &mut slot,
                &bytes,
                [StateError::Identity, positional_error],
            );
        }
    }

    #[test]
    fn both_phases_and_epoch_refuse_without_replacing_live_state() {
        let input = || power(Boot::Disc, Profile::Exact);
        let mut source = build(input()).unwrap();
        let mut slot = source.slot();
        source.save(&mut slot).unwrap();
        let bytes = positional(&source);
        for (clock, drive) in [(1, 0), (0, 1)] {
            let mut live =
                System::power_on_32xcd_with_phases(input(), NonZeroU64::MIN, clock, drive).unwrap();
            assert_refused(&mut live, &mut slot, &bytes, [StateError::Identity; 2]);
        }

        let mut live = build(input()).unwrap();
        let mut old = System::<S32xCd>::new(
            Synced::new(
                source.machine.sys,
                NonZeroU64::MIN,
                &MachineIdentity {
                    fingerprint: live.machine.identity_fingerprint(),
                    behaviour_epoch: BEHAVIOUR_EPOCH - 1,
                    tables: S32xCd::table(TableKind::Exact).fingerprint(),
                    continuations: &continuation_identity(),
                    host_event_capacity: md::HOST_CAPACITY,
                },
            )
            .unwrap(),
        );
        let mut slot = old.slot();
        old.save(&mut slot).unwrap();
        assert_refused(
            &mut live,
            &mut slot,
            &positional(&old),
            [StateError::Layout; 2],
        );
    }

    #[test]
    fn equal_md_projections_preserve_the_fractional_sub_cut() {
        check_fractional_cut(
            Profile::Exact,
            crate::Inspect::trace(crate::Silent, TableKind::Exact),
        );
        check_fractional_cut(Profile::Play, crate::Play);
    }

    fn check_fractional_cut<X: Exec>(profile: Profile, mut inspect: X)
    where
        X::Obs: Observer<Reason = core::convert::Infallible> + Rewind,
    {
        let start = Time {
            domain: DomainId::Cd,
            edge: 4,
        };
        let end = Time::md(13);
        let input = || power(Boot::Disc, profile);
        let mut source = build(input()).unwrap();
        let mut live =
            System::<S32xCd>::power_on_32xcd(input(), NonZeroU64::new(2).unwrap()).unwrap();
        let mut recovery = source.slot();
        assert_eq!(
            source.run_until(&mut inspect, start, &mut recovery),
            crate::RunOutcome::Reached(start)
        );
        let at_start = S32xCd::scalar_seed(&source.machine.sys);
        let mut slot = source.slot();
        source.save(&mut slot).unwrap();
        let bytes = positional(&source);
        let start_hash = hash(&mut source);
        assert_eq!(
            source.run_until(&mut inspect, end, &mut recovery),
            crate::RunOutcome::Reached(end)
        );
        let at_end = S32xCd::scalar_seed(&source.machine.sys);
        let end_hash = hash(&mut source);
        assert_ne!(start_hash, end_hash);
        assert_eq!([at_start.projected, at_end.projected], [13; 2]);
        assert_eq!(
            top_state::scalar_hash(*b"X32 ", *b"X32 ", &at_start.x),
            top_state::scalar_hash(*b"X32 ", *b"X32 ", &at_end.x)
        );
        assert_eq!(
            top_state::scalar_hash(*b"MD  ", *b"MD  ", &at_start.host_cd.md),
            top_state::scalar_hash(*b"MD  ", *b"MD  ", &at_end.host_cd.md)
        );

        assert_eq!(
            source.run_until(&mut inspect, start, &mut recovery),
            crate::RunOutcome::InvalidTarget
        );
        for decode in [false, true] {
            if decode {
                live.decode_x32cd(&bytes, &mut live.state_scratch())
                    .unwrap();
            } else {
                live.load(&mut slot).unwrap();
            }
            assert_eq!(live.cut(), start);
            assert_eq!(hash(&mut live), start_hash);
            let mut recovery = live.slot();
            assert_eq!(
                live.run_until(&mut inspect, end, &mut recovery),
                crate::RunOutcome::Reached(end)
            );
            assert_eq!(hash(&mut live), end_hash);
        }

        // The same MD projection cannot pass validation with the other
        // Sub frontier. Exercise this mismatch in both loaders.
        source.machine.set_cut(start);
        let mut wrong_cut = source.slot();
        source.save(&mut wrong_cut).unwrap();
        assert_refused(
            &mut live,
            &mut wrong_cut,
            &positional(&source),
            [StateError::InvalidScalar; 2],
        );
    }

    #[test]
    fn disc_selection_round_trips_as_state() {
        let mut second = with_two_discs(Profile::Exact);
        second.inserted = Some(1);
        let mut source = build(second).unwrap();
        let mut slot = source.slot();
        source.save(&mut slot).unwrap();
        let bytes = positional(&source);
        let expected = hash(&mut source);
        for inserted in [None, Some(0)] {
            let mut p = with_two_discs(Profile::Exact);
            p.inserted = inserted;
            let mut live =
                System::<S32xCd>::power_on_32xcd(p, NonZeroU64::new(2).unwrap()).unwrap();
            assert_ne!(hash(&mut live), expected);
            if inserted.is_some() {
                live.decode_x32cd(&bytes, &mut live.state_scratch())
                    .unwrap();
            } else {
                live.load(&mut slot).unwrap();
            }
            assert_eq!(hash(&mut live), expected);
        }
    }
}
