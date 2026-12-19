// SPDX-License-Identifier: MPL-2.0
//! Two linked Neo Geo Pocket / Pocket Color boards on a common exclusive-cut
//! scheduler (`ADR-0019`, issue #310).
//!
//! Each seat is a complete [`Machine`] connected through [`LinkCable`] over
//! `SIO0` (`$50..=$53`), `RTS` (`$B2.0`), `CTS0` and link sense (`$B1.2`).
//! Both seats share the 12,288,000 Hz `DomainId::Ngp` grid and one joint
//! savestate (`NGPR` v1 plus each seat's `AP..`/`BP..` chunks).
//!
//! # Black-box peer seam (#1194)
//!
//! Every linked hook on [`Machine`] (`next_with_link`, `capture_samples`,
//! `advance_mcu_with_link`, `step_with_link`, `finish_cut_with_link`) takes
//! only `(&mut UartEndpoint, PeerIn)`, decoupled from [`NgpPairMachine`]. A
//! single-console black-box serial endpoint (#1194, such as the Dreamcast link
//! adapter) can compose one [`Machine`], one [`UartEndpoint`] and an
//! implementation of [`top_ngp::link::SerialPeer`] over those exact hooks
//! without duplicating `SIO0` framing or changing standalone `System<Ngp>`.

use super::{
    BIOS_LEN, Boot, BootError, CAPACITY, Cartridge, Config, ConsoleProfile, Frame, Grid, Input,
    Machine, Model, Resource, Scalars, Start, audio::Capture, board, cart_absent, state,
};
use crate::{
    Composition, Exec, Execution, ResourceTable, RunFault, RunOutcome, Slot, SubmitError, System,
    TableKind,
};
use alloc::boxed::Box;
use core::num::NonZeroU64;
use sha2::{Digest, Sha256};
use top_cart::ngp::{Evidence, FlashSave, Profile, Timing, resolve};
use top_ngp::link::{LINK_MODEL_REVISION, LinkCable, PeerIn};
use top_state::{
    Form, MachineIdentity, MemBlock, Pod, Put, Scratch, StateError, Stateful, Synced,
    file::{
        self, Directory, Error, FileMachine, Identity, IdentityField, LoadReport, MediaPolicy,
        Schema, Visitor,
    },
    scalar_hash,
};
use top_time::{DomainId, Time};
use top_tlcs900::Cpu;

/// Behaviour epoch of the paired NGP composition (independent of standalone `NGP `).
pub const PAIR_EPOCH: u32 = 1;
const PAIR_PATH: [u8; 4] = *b"NGPR";
const PAIR_MANIFEST_TAG: &[u8] = b"NGPR / Neo Geo Pocket link pair / v1";

static PAIR_TABLE: ResourceTable =
    ResourceTable::exact::<2, { Resource::Global as usize + 1 }>(|seed| {
        top_state::xxh64(
            seed,
            b"NGP pair tie 1: A/B crossed SIO0 cable delay 1, shared Ngp grid",
        )
    });

/// One console in a wired two-console Pocket session.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum NgpSeat {
    A = 0,
    B = 1,
}

impl NgpSeat {
    pub const ALL: [Self; 2] = [Self::A, Self::B];

    pub(super) const fn prefix(self) -> u8 {
        match self {
            Self::A => b'A',
            Self::B => b'B',
        }
    }

    pub(super) const fn board_path(self) -> [u8; 4] {
        state::seat_path(self.prefix(), board::PATH)
    }

    pub(super) const fn flash_path(self) -> [u8; 4] {
        state::seat_path(self.prefix(), board::FLASH_PATH)
    }
}

/// Composition marker for two linked Neo Geo Pocket / Pocket Color consoles.
pub struct NgpPair;

/// Boot inputs for one seat of a linked Pocket session.
pub struct NgpPairSeatBoot<'a> {
    pub model: Model,
    pub bios: Box<[u8]>,
    pub cartridge: Option<Cartridge>,
    pub start: Start,
    pub flash: Option<&'a FlashSave>,
}

/// Resolved identity of one seat inside [`NgpPairManifest`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NgpPairSeatIdentity {
    pub model: Model,
    pub synthetic: bool,
    pub boot: [u8; 59],
    pub bios_sha1: [u8; 20],
    pub profile: [u8; 40],
    pub normalized: [u8; 32],
    pub flash_save: [u8; 32],
    pub bios_sha256: [u8; 32],
    pub bios_len: u64,
    pub cart_sha256: [u8; 32],
    pub cart_len: u64,
}

impl NgpPairSeatIdentity {
    fn from_config(c: &Config) -> Self {
        Self {
            model: c.model,
            synthetic: c.synthetic,
            boot: c.boot.bytes(),
            bios_sha1: sha1::Sha1::digest(&c.bios).into(),
            profile: c.profile.identity(),
            normalized: c.images,
            flash_save: c.boot.flash,
            bios_sha256: Sha256::digest(&c.bios).into(),
            bios_len: c.bios.len() as u64,
            cart_sha256: Sha256::digest(&c.cart).into(),
            cart_len: c.cart.len() as u64,
        }
    }

    fn config_bytes(self) -> [u8; 189] {
        let mut out = [0; 189];
        out[0] = self.model as u8;
        out[1] = u8::from(self.synthetic);
        out[2..61].copy_from_slice(&self.boot);
        out[61..81].copy_from_slice(&self.bios_sha1);
        out[81..121].copy_from_slice(&self.profile);
        out[121..153].copy_from_slice(&self.normalized);
        out[153..185].copy_from_slice(&self.flash_save);
        out[185..189].copy_from_slice(&[1, 1, 1, 1]); // tie, cut, input, audio revisions
        out
    }
}

/// Ordered A, B manifest for a linked Pocket pair.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NgpPairManifest {
    pub seats: [NgpPairSeatIdentity; 2],
    pub cable_revision: u16,
}

impl NgpPairManifest {
    /// SHA-256 over the composition tag, cable revision and both seats'
    /// resolved identities and media hashes.
    #[must_use]
    pub fn content_hash(self) -> [u8; 32] {
        let mut digest = Sha256::new();
        digest.update(PAIR_MANIFEST_TAG);
        digest.update(self.cable_revision.to_be_bytes());
        digest.update(PAIR_TABLE.fingerprint().to_be_bytes());
        for seat in self.seats {
            digest.update(seat.config_bytes());
            digest.update(seat.bios_len.to_be_bytes());
            digest.update(seat.bios_sha256);
            digest.update(seat.cart_len.to_be_bytes());
            digest.update(seat.cart_sha256);
        }
        digest.finalize().into()
    }

    fn with_file_identity<T>(self, f: impl FnOnce(&Identity<'_>) -> T) -> T {
        let cable = self.cable_revision.to_be_bytes();
        let [a, b] = self.seats.map(NgpPairSeatIdentity::config_bytes);
        let media = [
            file::Medium {
                hash: self.seats[0].bios_sha256,
                len: self.seats[0].bios_len,
            },
            file::Medium {
                hash: self.seats[0].cart_sha256,
                len: self.seats[0].cart_len,
            },
            file::Medium {
                hash: self.seats[1].bios_sha256,
                len: self.seats[1].bios_len,
            },
            file::Medium {
                hash: self.seats[1].cart_sha256,
                len: self.seats[1].cart_len,
            },
        ];
        f(&Identity {
            major: 1,
            release: PAIR_EPOCH,
            power: file::PowerOn {
                seed: 0,
                profile: file::FillProfile::Zeros,
            },
            fields: &[
                IdentityField {
                    name: "NGP pair composition",
                    bytes: PAIR_MANIFEST_TAG,
                },
                IdentityField {
                    name: "NGP link cable model revision",
                    bytes: &cable,
                },
                IdentityField {
                    name: "NGP seat A configuration",
                    bytes: &a,
                },
                IdentityField {
                    name: "NGP seat B configuration",
                    bytes: &b,
                },
            ],
            manifest: &media,
        })
    }
}

/// Compatibility fields for a paired session's movie or netplay handshake.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NgpPairSessionIdentity {
    pub manifest: NgpPairManifest,
    pub fingerprint: [u8; 16],
    pub behaviour_epoch: u32,
    pub schema: u64,
}

impl NgpPairSessionIdentity {
    /// Check recorded or peer configuration before execution.
    ///
    /// # Errors
    /// Names the first incompatible part of the configuration.
    pub fn check(self, other: Self) -> Result<(), &'static str> {
        if self.manifest != other.manifest {
            Err("NGP pair manifest")
        } else if self.behaviour_epoch != other.behaviour_epoch {
            Err("behaviour epoch")
        } else if self.schema != other.schema {
            Err("Positional schema")
        } else if self.fingerprint != other.fingerprint {
            Err("machine configuration")
        } else {
            Ok(())
        }
    }
}

/// Pair-level savestate chunk (`NGPR` v1): shared reset flag and the crossed
/// `SIO0` link cable with both wire endpoints.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Pod)]
pub struct NgpPairState {
    #[id(1)]
    pub reset_pending: bool,
    #[id(2)]
    pub cable: LinkCable,
}

/// Complete scalar snapshot of both linked consoles and the cable.
#[derive(Clone, Copy, Pod)]
pub struct NgpPairScalars {
    #[id(1)]
    pub pair: NgpPairState,
    #[id(2)]
    pub seats: [Scalars; 2],
}

/// Lightweight validation configuration for one seat (no ROM/BIOS cloning).
#[derive(Clone, Copy)]
pub struct NgpPairSeatConfig {
    model: Model,
    profile: Profile,
}

/// Two [`Machine`] boards coupled by one [`LinkCable`].
pub struct NgpPairMachine {
    seats: [Machine; 2],
    config: [NgpPairSeatConfig; 2],
    reset_pending: bool,
    cable: LinkCable,
}

impl NgpPairMachine {
    fn manifest(&self) -> NgpPairManifest {
        NgpPairManifest {
            seats: self
                .seats
                .each_ref()
                .map(|m| NgpPairSeatIdentity::from_config(&m.config)),
            cable_revision: LINK_MODEL_REVISION,
        }
    }

    fn from_seats(seats: [Machine; 2]) -> Self {
        let config = seats.each_ref().map(|m| NgpPairSeatConfig {
            model: m.config.model,
            profile: m.config.profile,
        });
        Self {
            seats,
            config,
            reset_pending: false,
            cable: LinkCable::new(),
        }
    }

    fn scalars(&self) -> NgpPairScalars {
        NgpPairScalars {
            pair: NgpPairState {
                reset_pending: self.reset_pending,
                cable: self.cable,
            },
            seats: [self.seats[0].scalars(), self.seats[1].scalars()],
        }
    }

    fn advance<X: Exec, const REVERSE: bool>(
        &mut self,
        exec: &mut Execution<'_, X>,
        from: u64,
    ) -> Result<(), (Time, &'static str)> {
        let hooks = exec.exec.hooks();
        if from < exec.target && core::mem::take(&mut self.reset_pending) {
            let delivered = self.cable.delivered();
            for i in 0..2 {
                self.seats[i].reset_with_link(
                    from,
                    Some((&mut self.cable.endpoints[i], delivered[i])),
                );
            }
            self.cable = LinkCable::new();
        }
        loop {
            let next_a = self.seats[0].next_with_link(Some(&self.cable.endpoints[0]));
            let next_b = self.seats[1].next_with_link(Some(&self.cable.endpoints[1]));
            let next_c = self.cable.next_deadline().unwrap_or(u64::MAX);
            let at = next_a.min(next_b).min(next_c);
            exec.check_frontier(at);
            if at >= exec.target {
                break;
            }
            exec.verify_cut(at);

            let due_a = next_a == at;
            let due_b = next_b == at;
            let del_a = self.cable.due(0, at);
            let del_b = self.cable.due(1, at);
            let old = self.cable.delivered();

            // 1. Sample strictly before tick `at` on both seats.
            let pre_a = due_a.then(|| {
                self.seats[0].capture_samples(at, Some((&self.cable.endpoints[0], old[0])))
            });
            let pre_b = due_b.then(|| {
                self.seats[1].capture_samples(at, Some((&self.cable.endpoints[1], old[1])))
            });

            // 2. Advance MCU timers/shifters through `at - 1` under the pre-tick wire snapshot.
            let pre_tick = at.saturating_sub(1);
            if due_a || del_a {
                self.seats[0].advance_mcu_with_link(
                    pre_tick,
                    hooks,
                    Some((&mut self.cable.endpoints[0], old[0])),
                );
            }
            if due_b || del_b {
                self.seats[1].advance_mcu_with_link(
                    pre_tick,
                    hooks,
                    Some((&mut self.cable.endpoints[1], old[1])),
                );
            }

            // 3. Deliver the cable batch scheduled for tick `at`.
            self.cable.deliver(at);
            let delivered = self.cable.delivered();

            // 4. Step due seats (order-independent) and apply delivered pin edges.
            let [seat_a, seat_b] = &mut self.seats;
            let [ep_a, ep_b] = &mut self.cable.endpoints;
            macro_rules! run_seat {
                ($seat:ident, $ep:ident, $pre:ident, $del:ident, $idx:expr) => {
                    if let Some(pre) = $pre {
                        $seat
                            .step_with_link(exec, at, pre, Some(($ep, delivered[$idx])))
                            .map_err(|reason| (Time::ngp(at), reason))?;
                    } else if $del {
                        $seat.advance_mcu_with_link(at, hooks, Some(($ep, delivered[$idx])));
                        if !$seat.mcu.is_gated() {
                            $ep.on_pins(delivered[$idx]);
                        }
                    }
                };
            }
            if REVERSE {
                run_seat!(seat_b, ep_b, pre_b, del_b, 1);
                run_seat!(seat_a, ep_a, pre_a, del_a, 0);
            } else {
                run_seat!(seat_a, ep_a, pre_a, del_a, 0);
                run_seat!(seat_b, ep_b, pre_b, del_b, 1);
            }

            // 5. Batch settled outgoing pins for delivery at `at + LINK_DELAY_TICKS`.
            let outs = [
                self.cable.endpoints[0].output(self.seats[0].rts()),
                self.cable.endpoints[1].output(self.seats[1].rts()),
            ];
            self.cable.finish_tick(at, outs);
        }
        let delivered = self.cable.delivered();
        for i in 0..2 {
            self.seats[i].finish_cut_with_link(
                exec.target,
                hooks,
                Some((&mut self.cable.endpoints[i], delivered[i])),
            );
        }
        Ok(())
    }

    fn validate_cut(
        s: &NgpPairScalars,
        config: &[NgpPairSeatConfig; 2],
        cut: Time,
    ) -> Result<(), StateError> {
        Self::validate(s, config)?;
        if !s.pair.cable.valid_at(cut.edge) {
            return Err(StateError::InvalidScalar);
        }
        for (seat, cfg) in s.seats.iter().zip(config) {
            state::validate_seat_cut(seat, cfg.model, &cfg.profile, cut)?;
        }
        Ok(())
    }
}

impl Stateful for NgpPairMachine {
    type Scalars = NgpPairScalars;
    type Config = [NgpPairSeatConfig; 2];
    const CHUNK: [u8; 4] = *b"NGPR";
    const VERSION: u16 = 1;

    fn config(&self) -> &Self::Config {
        &self.config
    }

    fn save_scalars(&self, out: &mut Self::Scalars) {
        out.pair = NgpPairState {
            reset_pending: self.reset_pending,
            cable: self.cable,
        };
        for (seat, scalars) in self.seats.iter().zip(&mut out.seats) {
            seat.save_scalars(scalars);
        }
    }

    fn load_scalars(&mut self, src: &Self::Scalars) {
        self.reset_pending = src.pair.reset_pending;
        self.cable = src.pair.cable;
        for (seat, scalars) in self.seats.iter_mut().zip(&src.seats) {
            seat.load_scalars(scalars);
        }
    }

    fn validate(s: &Self::Scalars, config: &Self::Config) -> Result<(), StateError> {
        if !s.pair.cable.valid() {
            return Err(StateError::InvalidScalar);
        }
        for (seat, cfg) in s.seats.iter().zip(config) {
            state::validate_seat(seat, cfg.model, &cfg.profile)?;
        }
        Ok(())
    }

    fn describe_instances<W: Put>(w: &mut W) {
        w.put(&PAIR_PATH);
        w.put(&Self::CHUNK);
        Self::VERSION.put(w);
        NgpPairState::describe(w);
        for seat in NgpSeat::ALL {
            state::describe_seat_instances(seat.prefix(), w);
        }
    }

    fn scalar_instances<F: FnMut([u8; 4], [u8; 4], u64)>(s: &Self::Scalars, mut f: F) {
        f(
            PAIR_PATH,
            Self::CHUNK,
            scalar_hash(PAIR_PATH, Self::CHUNK, &s.pair),
        );
        for (seat, scalars) in NgpSeat::ALL.into_iter().zip(&s.seats) {
            state::seat_scalar_instances(scalars, seat.prefix(), &mut f);
        }
    }

    fn blocks<F: FnMut(&MemBlock)>(&self, mut f: F) {
        for seat in &self.seats {
            seat.blocks(&mut f);
        }
    }

    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, mut f: F) {
        for seat in &mut self.seats {
            seat.blocks_mut(&mut f);
        }
    }
}

impl FileMachine for NgpPairMachine {
    fn visit<V: Visitor>(s: &mut NgpPairScalars, v: &mut V) -> Result<(), Error> {
        v.instance(
            PAIR_PATH,
            &Schema {
                tag: Self::CHUNK,
                version: Self::VERSION,
                previous: None,
            },
            &mut s.pair,
        )?;
        for (seat, scalars) in NgpSeat::ALL.into_iter().zip(&mut s.seats) {
            state::visit_seat(scalars, seat.prefix(), v)?;
        }
        Ok(())
    }

    fn validate_image(
        s: &NgpPairScalars,
        config: &Self::Config,
        cut: Time,
    ) -> Result<(), StateError> {
        Self::validate_cut(s, config, cut)
    }
}

impl Composition for NgpPair {
    type Machine = NgpPairMachine;
    const REFERENCE_DOMAIN: DomainId = DomainId::Ngp;

    fn table(_: TableKind) -> &'static ResourceTable {
        &PAIR_TABLE
    }

    fn scalar_seed(m: &NgpPairMachine) -> NgpPairScalars {
        m.scalars()
    }

    fn device_can_stop(_: &NgpPairMachine) -> bool {
        true
    }

    fn device_stop_source() -> top_bus::SourceId {
        top_bus::SourceId::Master(0)
    }

    fn run<X: Exec>(m: &mut NgpPairMachine, exec: &mut Execution<'_, X>, from: u64) {
        m.advance::<_, false>(exec, from)
            .expect("retained NGP pair prefix");
    }

    fn run_interval<X: Exec>(
        m: &mut NgpPairMachine,
        exec: &mut Execution<'_, X>,
        from: u64,
        _: Time,
    ) -> Result<(), (Time, RunFault)> {
        m.advance::<_, false>(exec, from)
            .map_err(|(at, why)| (at, RunFault::UnknownHardware(why)))
    }
}

/// Reusable File allocations for a linked Pocket pair.
pub struct NgpPairFileTools {
    scratch: Scratch<NgpPairMachine>,
    directory: Directory,
    bound: usize,
}

impl NgpPairFileTools {
    #[must_use]
    pub const fn size_bound(&self) -> usize {
        self.bound
    }
}

fn build_seat_stock(seat: NgpSeat, boot_in: NgpPairSeatBoot<'_>) -> Result<Machine, BootError> {
    if boot_in.bios.len() != BIOS_LEN {
        return Err(BootError::Firmware);
    }
    let (mut boot, started) = Boot::resolve(&boot_in.start)?;
    let (profile, cart) = match boot_in.cartridge {
        Some(Cartridge {
            image,
            evidence,
            timing,
        }) => {
            let profile = resolve(&image, evidence, timing)
                .map_err(|_| BootError::Cartridge)?
                .profile;
            (profile, image)
        }
        None => (
            Profile {
                chips: [None, None],
                timing: Timing::IMMEDIATE,
            },
            Box::default(),
        ),
    };
    if let Some(save) = boot_in.flash {
        boot.flash = Sha256::digest(save.to_body()).into();
    }
    let config = Config::new(boot_in.model, boot_in.bios, cart, profile, false, boot);
    if boot_in
        .flash
        .is_some_and(|save| save.identity != config.flash || cart_absent(&config))
    {
        return Err(BootError::Flash);
    }
    Machine::build_with_paths(
        config,
        &started,
        boot_in.start.profile.as_ref(),
        boot_in.flash,
        seat.board_path(),
        seat.flash_path(),
    )
    .map_err(BootError::State)
}

fn build_seat_testboot(
    seat: NgpSeat,
    model: Model,
    bios: Box<[u8]>,
    cart: Box<[u8]>,
) -> Result<Machine, StateError> {
    if bios.len() != BIOS_LEN
        || !matches!(cart.len(), 0x8_0000 | 0x10_0000 | 0x20_0000 | 0x40_0000)
        || top_cart::ngp::classify(&cart, false, cart.len() == 0x40_0000).is_err()
    {
        return Err(StateError::Layout);
    }
    let profile = resolve(&cart, Evidence::Auto, Timing::IMMEDIATE)
        .map_err(|_| StateError::Layout)?
        .profile;
    let (boot, started) = Boot::resolve(&Start::FIXED).map_err(|_| StateError::Layout)?;
    let config = Config::new(model, bios, cart, profile, true, boot);
    Machine::build_with_paths(
        config,
        &started,
        None,
        None,
        seat.board_path(),
        seat.flash_path(),
    )
}

impl System<NgpPair> {
    /// Core contract for File, Positional and Slot recovery.
    pub const PRESERVES_STATE_ON_LOAD_FAILURE: bool = true;

    /// Boot two stock Pocket / Pocket Color consoles connected over the wired
    /// link cable at cold tick zero.
    ///
    /// # Errors
    /// Names the seat whose firmware, cartridge, RTC seed, profile or flash
    /// save failed validation.
    pub fn ngp_pair_boot(
        [a, b]: [NgpPairSeatBoot<'_>; 2],
        instance: NonZeroU64,
    ) -> Result<Self, (NgpSeat, BootError)> {
        let seat_a = build_seat_stock(NgpSeat::A, a).map_err(|e| (NgpSeat::A, e))?;
        let seat_b = build_seat_stock(NgpSeat::B, b).map_err(|e| (NgpSeat::B, e))?;
        Self::finish_pair_boot([seat_a, seat_b], instance)
            .map_err(|e| (NgpSeat::A, BootError::State(e)))
    }

    /// Boot two paired synthetic testboot consoles connected over the wired
    /// link cable (no stock BIOS or game ROMs required).
    ///
    /// # Errors
    /// Identifies the seat whose synthetic fixture failed validation.
    pub fn ngp_pair_testboot(
        models: [Model; 2],
        [bios_a, bios_b]: [Box<[u8]>; 2],
        [cart_a, cart_b]: [Box<[u8]>; 2],
        instance: NonZeroU64,
    ) -> Result<Self, (NgpSeat, StateError)> {
        let seat_a = build_seat_testboot(NgpSeat::A, models[0], bios_a, cart_a)
            .map_err(|e| (NgpSeat::A, e))?;
        let seat_b = build_seat_testboot(NgpSeat::B, models[1], bios_b, cart_b)
            .map_err(|e| (NgpSeat::B, e))?;
        Self::finish_pair_boot([seat_a, seat_b], instance).map_err(|e| (NgpSeat::A, e))
    }

    fn finish_pair_boot(seats: [Machine; 2], instance: NonZeroU64) -> Result<Self, StateError> {
        let machine = NgpPairMachine::from_seats(seats);
        let content_hash = machine.manifest().content_hash();
        let mut fingerprint = [0; 16];
        fingerprint.copy_from_slice(&content_hash[..16]);
        let identity = MachineIdentity {
            fingerprint,
            behaviour_epoch: PAIR_EPOCH,
            tables: PAIR_TABLE.fingerprint(),
            continuations: &[
                Cpu::continuation_digest(),
                crate::md::continuation_identity()[1],
                Cpu::continuation_digest(),
                crate::md::continuation_identity()[1],
            ],
            host_event_capacity: u16::try_from(2 * CAPACITY + 1).map_err(|_| StateError::Layout)?,
        };
        let mut synced = Synced::new(machine, instance, &identity)?;
        synced.set_cut(Time::ngp(0));
        Ok(Self::new(synced))
    }

    #[must_use]
    pub fn ngp_pair_session_identity(&self) -> NgpPairSessionIdentity {
        NgpPairSessionIdentity {
            manifest: self.machine.sys.manifest(),
            fingerprint: self.machine.configuration_fingerprint(),
            behaviour_epoch: self.machine.behaviour_epoch(),
            schema: self.machine.schema_digest(),
        }
    }

    #[must_use]
    pub const fn ngp_pair_state_identity(&self) -> ([u8; 16], u32, u64) {
        (
            self.machine.configuration_fingerprint(),
            self.machine.behaviour_epoch(),
            self.machine.schema_digest(),
        )
    }

    #[must_use]
    pub fn ngp_pair_content_hash(&self) -> [u8; 32] {
        self.machine.sys.manifest().content_hash()
    }

    /// First strictly future tick at which seat A's raster enters line 152,
    /// defining the pair's common field cut.
    #[must_use]
    pub fn ngp_pair_field_end(&self) -> Time {
        self.machine.sys.seats[0].field_end(self.cut().edge)
    }

    /// Whether seat A stands immediately before an entry into line 152.
    #[must_use]
    pub fn ngp_pair_field_aligned(&self) -> bool {
        self.machine.sys.seats[0].field_aligned(self.cut().edge)
    }

    /// Index of the next 48 kHz stereo pair each seat's mixer will emit.
    #[must_use]
    pub fn ngp_pair_audio_positions(&self) -> [u64; 2] {
        self.machine
            .sys
            .seats
            .each_ref()
            .map(|seat| seat.audio.mixer.index())
    }

    /// Resolved model (NGP mono or NGPC color) of one seat.
    #[must_use]
    pub const fn ngp_pair_model(&self, seat: NgpSeat) -> Model {
        self.machine.sys.seats[seat as usize].config.model
    }

    /// Last finished pixel frame of one seat.
    #[must_use]
    pub const fn ngp_pair_frame(&self, seat: NgpSeat) -> &Frame {
        &self.machine.sys.seats[seat as usize].frame
    }

    /// Convert one seat's last finished frame into `0x00RRGGBB` words.
    pub fn ngp_pair_xrgb8888(&self, seat: NgpSeat, out: &mut [u32]) {
        self.machine.sys.seats[seat as usize].write_xrgb8888(out);
    }

    /// Side-effect-free bus peek for one seat, seeing live `SIO0` and `$B1.2`.
    #[must_use]
    pub fn ngp_pair_peek(&self, seat: NgpSeat, address: u32) -> u8 {
        let i = seat as usize;
        let m = &self.machine.sys.seats[i];
        let cable = &self.machine.sys.cable;
        m.board.read_with_link(
            &m.config,
            &m.memory,
            &m.mcu,
            &m.rtc,
            &m.flash,
            address & 0xff_ffff,
            self.cut().edge,
            Some((&cable.endpoints[i], cable.delivered()[i])),
        )
    }

    /// CPU registers of one seat.
    #[must_use]
    pub fn ngp_pair_registers(&self, seat: NgpSeat) -> &top_tlcs900::Registers {
        self.machine.sys.seats[seat as usize].cpu.registers()
    }

    /// Incoming pins currently delivered to one seat.
    #[must_use]
    pub const fn ngp_pair_delivered(&self, seat: NgpSeat) -> PeerIn {
        self.machine.sys.cable.delivered()[seat as usize]
    }

    /// Free slots in one seat's timestamped host input queue.
    #[must_use]
    pub fn ngp_pair_input_slots_remaining(&self, seat: NgpSeat) -> usize {
        self.machine.sys.seats[seat as usize]
            .board
            .events
            .iter()
            .filter(|e| e.is_none())
            .count()
    }

    /// Admit a timestamped pad, Power or seat-local reset event on `seat`.
    ///
    /// # Errors
    /// Refuses invalid, past or excess events before changing the queue.
    pub fn ngp_pair_submit_input(
        &mut self,
        seat: NgpSeat,
        at: Time,
        input: Input,
    ) -> Result<(), SubmitError> {
        if !Grid.is_live(at) || at.edge == u64::MAX || matches!(input, Input::Pad(128..)) {
            return Err(SubmitError::Invalid);
        }
        if at.edge < self.cut().edge {
            return Err(SubmitError::Past);
        }
        let queue = &mut self.machine.sys.seats[seat as usize].board.events;
        if queue[CAPACITY - 1].is_some() {
            return Err(SubmitError::Full);
        }
        let index = queue.partition_point(|e| e.is_some_and(|e| e.at <= at.edge));
        queue[index..].rotate_right(1);
        queue[index] = Some(board::Change::new(at.edge, input));
        self.debug_admissions = self.debug_admissions.wrapping_add(1);
        Ok(())
    }

    /// Admit a shared reset of both consoles and the cable at the common cut.
    ///
    /// # Errors
    /// Rejects a time other than the current cut or a second pending reset.
    pub fn ngp_pair_submit_reset(&mut self, at: Time) -> Result<(), SubmitError> {
        let cut = self.cut();
        if !Grid.is_live(at) || at.edge == u64::MAX || at.edge > cut.edge {
            return Err(SubmitError::Invalid);
        }
        if at.edge < cut.edge {
            return Err(SubmitError::Past);
        }
        if self.machine.sys.reset_pending {
            return Err(SubmitError::Full);
        }
        self.machine.sys.reset_pending = true;
        self.debug_epoch = self.debug_epoch.wrapping_add(1);
        Ok(())
    }

    /// Console profile of one seat at the current cut.
    #[must_use]
    pub fn ngp_pair_console_profile(&self, seat: NgpSeat) -> ConsoleProfile {
        let m = &self.machine.sys.seats[seat as usize];
        ConsoleProfile {
            work: m.memory.work.bytes().into(),
            shared: m.memory.shared.bytes().into(),
            rtc: m.rtc.backup(self.cut().edge),
        }
    }

    /// Run both linked consoles to `target`, publishing each seat's indexed
    /// 48 kHz stereo pairs to its respective sink in `[A, B]` order.
    pub fn run_ngp_pair_with_audio<X: Exec>(
        &mut self,
        exec: &mut X,
        target: Time,
        recovery: &mut Slot<NgpPairMachine>,
        audio: [&mut dyn top_bus::av::AudioSink; 2],
    ) -> RunOutcome<<X::Obs as top_bus::Observer>::Reason>
    where
        X::Obs: crate::Rewind,
    {
        for seat in &mut self.machine.sys.seats {
            let first = seat.audio.mixer.index();
            seat.audio.output = Some(Capture {
                first,
                frames: alloc::vec::Vec::new(),
            });
        }
        let outcome = self.run_until(exec, target, recovery);
        let keep = matches!(
            outcome,
            RunOutcome::Reached(_)
                | RunOutcome::DeviceStopped { .. }
                | RunOutcome::MediaFault { .. }
        );
        for (seat, sink) in self.machine.sys.seats.iter_mut().zip(audio) {
            if let Some(capture) = seat.audio.output.take() {
                if keep && !capture.frames.is_empty() {
                    sink.push(top_bus::av::PcmBatch {
                        first: capture.first,
                        rate: top_audio::RATE,
                        frames: &capture.frames,
                    });
                }
            }
        }
        outcome
    }

    /// Exact byte size of a joint Positional snapshot.
    #[must_use]
    pub const fn ngp_pair_positional_len(&self) -> usize {
        top_state::size_bound(&self.machine)
    }

    /// Encode a joint Positional snapshot of both consoles and the cable.
    ///
    /// # Errors
    /// Reports short buffers and provisional states.
    pub fn save_ngp_pair_positional(
        &self,
        out: &mut [u8],
        scratch: &mut Scratch<NgpPairMachine>,
    ) -> Result<(), StateError> {
        top_state::encode(&self.machine, Form::Positional, out, scratch)
    }

    /// Restore a joint Positional snapshot atomically before mutating either seat.
    ///
    /// # Errors
    /// Rejects wrong lengths, foreign identities or invalid states without mutation.
    pub fn load_ngp_pair_positional(
        &mut self,
        bytes: &[u8],
        scratch: &mut Scratch<NgpPairMachine>,
    ) -> Result<(), StateError> {
        if bytes.len() != self.ngp_pair_positional_len() {
            return Err(StateError::Envelope);
        }
        top_state::decode_checked(
            &mut self.machine,
            Form::Positional,
            bytes,
            scratch,
            NgpPairMachine::validate_cut,
        )?;
        self.debug_epoch = self.debug_epoch.wrapping_add(1);
        Ok(())
    }

    /// Allocate reusable File scratch and directory buffers for this pair.
    ///
    /// # Errors
    /// Reports size overflow or layout errors.
    pub fn ngp_pair_file_tools(&self) -> Result<NgpPairFileTools, Error> {
        let mut scratch = self.state_scratch();
        let (bound, chunks) = self
            .machine
            .sys
            .manifest()
            .with_file_identity(|id| file::buffer_requirements(&self.machine, id, &mut scratch))?;
        Ok(NgpPairFileTools {
            scratch,
            directory: Directory::try_new(chunks + 4)?,
            bound,
        })
    }

    /// Save a joint portable File image of both consoles and the cable.
    ///
    /// # Errors
    /// Reports incompatible layouts and short buffers.
    pub fn save_ngp_pair_file(
        &self,
        out: &mut [u8],
        tools: &mut NgpPairFileTools,
    ) -> Result<usize, Error> {
        self.save_ngp_pair_file_with_session(out, tools, &[])
    }

    /// Save a joint File image with optional host session chunks.
    ///
    /// # Errors
    /// Reports incompatible layouts, invalid chunks and short buffers.
    pub fn save_ngp_pair_file_with_session(
        &self,
        out: &mut [u8],
        tools: &mut NgpPairFileTools,
        chunks: &[file::SessionChunk<'_>],
    ) -> Result<usize, Error> {
        self.machine.sys.manifest().with_file_identity(|id| {
            file::encode_with_session(&self.machine, id, out, &mut tools.scratch, chunks)
        })
    }

    /// Load a joint portable File image atomically before changing either seat.
    ///
    /// # Errors
    /// Rejects invalid or foreign Files without mutating either seat.
    pub fn load_ngp_pair_file(
        &mut self,
        bytes: &[u8],
        tools: &mut NgpPairFileTools,
    ) -> Result<LoadReport, Error> {
        if file::image_epoch(bytes)? != PAIR_EPOCH {
            return Err(Error::Identity("NGP pair behaviour epoch"));
        }
        let report = self.machine.sys.manifest().with_file_identity(|id| {
            file::decode(
                &mut self.machine,
                id,
                bytes,
                &mut tools.scratch,
                &mut tools.directory,
                MediaPolicy::Require,
            )
        })?;
        self.debug_epoch = self.debug_epoch.wrapping_add(1);
        Ok(report)
    }
}

#[cfg(test)]
mod tests;
