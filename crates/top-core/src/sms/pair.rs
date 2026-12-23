// SPDX-License-Identifier: MPL-2.0
//! Two native Game Gear boards on a common exclusive-cut scheduler.

use super::{
    BatterySave, BlockPaths, Get, HostChange, InputKind, MemBlock, Pod, Put, Sms, SmsBios,
    SmsBoard, SmsInput, SmsMachine, SmsOutput, SmsScalars, StateError, Stateful, Time,
    VideoAperture,
    bus::{self, LinkPort},
    cart, enhanced_psg,
    file::GgPairFileTools,
    pod_struct, z80_continuation_digest,
};
use crate::{
    Composition, Exec, Execution, Play, Resource, ResourceTable, RunOutcome, Slot, SubmitError,
    System, TableKind,
    av::{AudioSink, FrameSink},
};
use alloc::boxed::Box;
use core::num::NonZeroU64;
use top_bus::{Apply, Class, CycleStatus, Event, HackId, SourceId};
use top_cart::sms::PayloadIdentity;
use top_sms::link::{Cable, GG_LINK_MODEL_REVISION, GgLinkOptions};
use top_sms::output::publish_sms_pcm;
use top_state::{
    Form, MachineIdentity, Scratch, Synced,
    file::{self, Directory, Error, FileMachine, LoadReport, MediaPolicy},
};
use top_time::DomainId;

const BOARD: SmsBoard = SmsBoard::GameGear3155378Ntsc;
pub(super) const BEHAVIOUR_EPOCH: u32 = 1;
static TABLE: ResourceTable =
    ResourceTable::exact::<2, { Resource::Global as usize + 1 }>(|seed| {
        top_state::xxh64(seed, b"GG pair / composition")
    });

/// The two independent pad, cartridge, video and audio owners.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum GgSeat {
    A,
    B,
}

impl GgSeat {
    pub const ALL: [Self; 2] = [Self::A, Self::B];

    pub(super) const fn paths(self) -> BlockPaths {
        let prefix = match self {
            Self::A => b'A',
            Self::B => b'B',
        };
        BlockPaths {
            board: [prefix, 0, 0, 0],
            vdp: [prefix, b'V', b'D', b'P'],
        }
    }
}

pub struct GgPair;

/// Resolved identity of one native GG seat in the pair manifest.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GgPairSeatIdentity {
    pub payload: PayloadIdentity,
    pub firmware: Option<[u8; 32]>,
    pub wiring: cart::Board,
    pub enhanced_psg: Option<u16>,
}

/// Ordered A, B manifest for the native NTSC GG pair composition.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GgPairManifest {
    pub seats: [GgPairSeatIdentity; 2],
    pub cable_revision: u16,
    pub link_options: GgLinkOptions,
}

/// Compatibility fields for a pair's movie or netplay handshake.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GgPairSessionIdentity {
    pub manifest: GgPairManifest,
    pub fingerprint: [u8; 16],
    pub behaviour_epoch: u32,
    pub schema: u64,
}

impl GgPairSessionIdentity {
    /// Check recorded or peer configuration before execution.
    ///
    /// # Errors
    /// Names the first incompatible part of the configuration.
    pub fn check(self, other: Self) -> Result<(), &'static str> {
        if self.manifest != other.manifest {
            Err("Game Gear pair manifest")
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

/// Resolved power-on media and options for one native GG seat.
pub struct GgPairBoard<'a> {
    pub payload: Box<[u8]>,
    pub wiring: Option<cart::Board>,
    pub save: Option<BatterySave<'a>>,
    pub bios: Option<SmsBios>,
    pub enhanced_psg: bool,
}

pub struct GgPairMachine {
    boards: [SmsMachine; 2],
    config: ([<SmsMachine as Stateful>::Config; 2], GgLinkOptions),
    reset_pending: bool,
    cable: Cable,
}

impl GgPairMachine {
    pub(super) fn manifest(&self) -> GgPairManifest {
        GgPairManifest {
            seats: self.boards.each_ref().map(|board| GgPairSeatIdentity {
                payload: board.cartridge.identity(),
                firmware: board.bios.as_ref().map(SmsBios::sha256),
                wiring: board.config.1,
                enhanced_psg: board.config.2.then_some(enhanced_psg::REVISION),
            }),
            cable_revision: GG_LINK_MODEL_REVISION,
            link_options: self.config.1,
        }
    }

    /// Power on both boards at the start of the common clock.
    ///
    /// # Errors
    /// Identifies the seat whose firmware or cartridge save failed validation.
    pub fn power_on(boards: [GgPairBoard<'_>; 2]) -> Result<Self, (GgSeat, StateError)> {
        Self::power_on_with_link(boards, GgLinkOptions::DEFAULT)
    }

    /// Power on both boards with explicit connected EXT hypotheses.
    ///
    /// # Errors
    /// Identifies the seat whose firmware or cartridge save failed validation.
    pub fn power_on_with_link(
        [a, b]: [GgPairBoard<'_>; 2],
        options: GgLinkOptions,
    ) -> Result<Self, (GgSeat, StateError)> {
        let boot = |seat: GgSeat, board: GgPairBoard<'_>| {
            SmsMachine::power_on(
                BOARD,
                board.payload,
                board.wiring,
                board.save,
                board.bios,
                board.enhanced_psg,
                seat.paths(),
            )
            .map_err(|error| (seat, error))
        };
        let boards = [boot(GgSeat::A, a)?, boot(GgSeat::B, b)?];
        let config = (core::array::from_fn(|i| *boards[i].config()), options);
        Ok(Self {
            boards,
            config,
            reset_pending: false,
            cable: Cable::new(options),
        })
    }
}

#[derive(Clone, Copy)]
pub(super) struct GgPairState {
    reset_pending: bool,
    pub(super) cable: Cable,
}

pod_struct!(GgPairState { 1 => reset_pending: bool, 2 => cable: Cable });

#[derive(Clone, Copy)]
pub struct GgPairScalars {
    pub(super) pair: GgPairState,
    pub(super) boards: [SmsScalars; 2],
}

pod_struct!(GgPairScalars { 1 => pair: GgPairState, 2 => boards: [SmsScalars; 2] });

impl GgPairScalars {
    fn describe_pair<W: Put>(w: &mut W) {
        w.put(&[0; 4]);
        w.put(&GgPairMachine::CHUNK);
        GgPairMachine::VERSION.put(w);
        GgPairState::describe(w);
    }
}

impl Stateful for GgPairMachine {
    type Scalars = GgPairScalars;
    type Config = ([<SmsMachine as Stateful>::Config; 2], GgLinkOptions);
    const CHUNK: [u8; 4] = *b"GGPR";
    const VERSION: u16 = 1;

    fn config(&self) -> &Self::Config {
        &self.config
    }

    fn save_scalars(&self, out: &mut Self::Scalars) {
        out.pair = GgPairState {
            reset_pending: self.reset_pending,
            cable: self.cable,
        };
        for (board, scalars) in self.boards.iter().zip(&mut out.boards) {
            board.save_scalars(scalars);
        }
    }

    fn load_scalars(&mut self, src: &Self::Scalars) {
        self.reset_pending = src.pair.reset_pending;
        self.cable = src.pair.cable;
        for (board, scalars) in self.boards.iter_mut().zip(&src.boards) {
            board.load_scalars(scalars);
        }
    }

    fn validate(src: &Self::Scalars, config: &Self::Config) -> Result<(), StateError> {
        for (scalars, config) in src.boards.iter().zip(&config.0) {
            SmsMachine::validate(scalars, config)?;
            if scalars.base.bus.host.iter().flatten().any(|change| {
                !matches!(
                    change.kind,
                    InputKind::PadA | InputKind::Start | InputKind::PadAWithConsole
                )
            }) {
                return Err(StateError::InvalidScalar);
            }
        }
        let origin = src.boards[0].base.bus.reset_at;
        if origin != src.boards[1].base.bus.reset_at || !src.pair.cable.valid(config.1, origin) {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    fn describe_instances<W: Put>(w: &mut W) {
        GgPairScalars::describe_pair(w);
        for seat in GgSeat::ALL {
            top_state::describe_instance::<SmsMachine, _>(seat.paths().board, w);
        }
    }

    fn describe_positional<W: Put>(&self, w: &mut W) {
        GgPairScalars::describe_pair(w);
        for (seat, board) in GgSeat::ALL.into_iter().zip(&self.boards) {
            top_state::describe_instance::<SmsMachine, _>(seat.paths().board, w);
            if board.config.2 {
                w.put(&seat.paths().board);
                w.put(&enhanced_psg::TAG);
                enhanced_psg::VERSION.put(w);
                enhanced_psg::EnhancedPsg::describe(w);
            }
        }
    }

    fn positional_scalar_len(&self) -> usize {
        GgPairState::WIRE_LEN
            + self
                .boards
                .iter()
                .map(Stateful::positional_scalar_len)
                .sum::<usize>()
    }

    fn put_positional<W: Put>(&self, scalars: &Self::Scalars, w: &mut W) {
        scalars.pair.put(w);
        for (board, scalars) in self.boards.iter().zip(&scalars.boards) {
            board.put_positional(scalars, w);
        }
    }

    fn get_positional<R: Get>(
        &self,
        scalars: &mut Self::Scalars,
        r: &mut R,
    ) -> Result<(), StateError> {
        scalars.pair.get(r)?;
        for (board, scalars) in self.boards.iter().zip(&mut scalars.boards) {
            board.get_positional(scalars, r)?;
        }
        Ok(())
    }

    fn scalar_instances<F: FnMut([u8; 4], [u8; 4], u64)>(src: &Self::Scalars, mut f: F) {
        let path = [0; 4];
        f(
            path,
            Self::CHUNK,
            top_state::scalar_hash(path, Self::CHUNK, &src.pair),
        );
        for (seat, scalars) in GgSeat::ALL.into_iter().zip(&src.boards) {
            scalars.instances(seat.paths().board, &mut f);
        }
    }

    fn blocks<F: FnMut(&MemBlock)>(&self, mut f: F) {
        for board in &self.boards {
            board.blocks(&mut f);
        }
    }

    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, mut f: F) {
        for board in &mut self.boards {
            board.blocks_mut(&mut f);
        }
    }
}

impl Composition for GgPair {
    type Machine = GgPairMachine;
    const REFERENCE_DOMAIN: top_time::DomainId = top_time::DomainId::Md;

    fn table(_: TableKind) -> &'static ResourceTable {
        &TABLE
    }

    fn scalar_seed(m: &Self::Machine) -> GgPairScalars {
        GgPairScalars {
            pair: GgPairState {
                reset_pending: m.reset_pending,
                cable: m.cable,
            },
            boards: core::array::from_fn(|i| Sms::scalar_seed(&m.boards[i])),
        }
    }

    fn device_can_stop(_machine: &Self::Machine) -> bool {
        true
    }

    fn run_interval<X: Exec>(
        m: &mut Self::Machine,
        exec: &mut Execution<'_, X>,
        from: u64,
        _: Time,
    ) -> Result<(), (Time, crate::RunFault)> {
        m.advance::<_, false>(exec, from)
            .map_err(|(at, why)| (at, crate::RunFault::UnknownHardware(why)))
    }

    /// At equal edges A is observed before B. Both seats use the same
    /// delivered cable snapshot, and final drivers resolve in one batch.
    fn run<X: Exec>(m: &mut Self::Machine, exec: &mut Execution<'_, X>, from: u64) {
        m.advance::<_, false>(exec, from)
            .expect("use the fallible paired interval for strict execution");
    }
}

impl GgPairMachine {
    fn advance<X: Exec, const REVERSE: bool>(
        &mut self,
        exec: &mut Execution<'_, X>,
        from: u64,
    ) -> Result<(), (Time, &'static str)> {
        let m = self;
        let [a, b] = &mut m.boards;
        if from < exec.target && core::mem::take(&mut m.reset_pending) {
            a.apply_boot_preset(from);
            b.apply_boot_preset(from);
            m.cable = Cable::new(m.config.1);
        }
        let (mut next_a, mut next_b) = (a.next_deadline(), b.next_deadline());
        loop {
            let at = next_a.at.min(next_b.at).min(m.cable.deadline());
            if at >= exec.target {
                exec.check_frontier(at);
                break;
            }
            debug_assert!(at >= from);
            if let Some(evidence) = strict_stop(m.cable.options, [&a.bus, &b.bus], at) {
                return Err((Time::md(at), evidence));
            }
            apply_pad_inputs::<_, { GgSeat::A as u8 }>(a, at, exec);
            apply_pad_inputs::<_, { GgSeat::B as u8 }>(b, at, exec);
            let before = m.cable.levels();
            let falls = m.cable.deliver(at);
            let levels = m.cable.levels();
            let nmi_before = m.cable.endpoints.map(|e| e.nmi);
            if X::OBSERVED {
                for (i, (old, new)) in before.into_iter().zip(levels).enumerate() {
                    if old != new {
                        trace_delivery(exec, GgSeat::ALL[i] as u8, at, new);
                    }
                }
            }
            let error_clear = m.cable.options.rx_error_clear;
            let [link_a, link_b] = &mut m.cable.endpoints;
            macro_rules! step {
                ($board:ident, $next:ident, $link:ident, $seat:ident) => {
                    if $next.at == at {
                        $board.step::<_, { GgSeat::$seat as u8 }>(
                            $next,
                            exec,
                            Some(LinkPort {
                                endpoint: $link,
                                delivered: levels[GgSeat::$seat as usize],
                                error_clear,
                            }),
                        )?;
                        $next = $board.next_deadline();
                    }
                };
            }
            if REVERSE {
                step!(b, next_b, link_b, B);
                step!(a, next_a, link_a, A);
            } else {
                step!(a, next_a, link_a, A);
                step!(b, next_b, link_b, B);
            }
            m.cable.finish_tick(at, levels, falls);
            if X::OBSERVED {
                for (i, (old, endpoint)) in
                    nmi_before.into_iter().zip(m.cable.endpoints).enumerate()
                {
                    let new = endpoint.nmi;
                    if old != new {
                        let seat = GgSeat::ALL[i] as u8;
                        exec.event(
                            seat,
                            &Event::Seen {
                                line: seat_resource(seat, bus::LINK_NMI),
                                level: new.level,
                                edge_id: new.edge_id,
                                at,
                            },
                        );
                    }
                }
            }
            // A probe can lower the exclusive cut during either seat's
            // phase. The entire cable tick then belongs to replay.
            if at >= exec.target {
                exec.verify_cut(at);
            }
        }
        a.finish_cut(from, exec.target);
        b.finish_cut(from, exec.target);
        Ok(())
    }
}

fn apply_pad_inputs<X: Exec, const SEAT: u8>(
    board: &mut SmsMachine,
    at: u64,
    exec: &mut Execution<'_, X>,
) {
    if board.bus.host[0].is_some_and(|change| change.at == at) {
        // Only the shared reset above may move the VDP deadline or reset
        // either endpoint. All linked seat inputs leave it valid for step.
        debug_assert!(
            board
                .bus
                .host
                .iter()
                .flatten()
                .take_while(|change| change.at == at)
                .all(|change| !matches!(change.kind, InputKind::WarmReset))
        );
        board.apply_host::<_, SEAT>(at, exec);
    }
}

fn strict_stop(
    options: GgLinkOptions,
    boards: [&super::BusState; 2],
    at: u64,
) -> Option<&'static str> {
    if options.cable_model {
        return None;
    }
    let due = boards.map(|board| {
        let tx = &board.transaction;
        tx.pending_effect() == Some(at) && bus::linked_strobe(tx.req())
    });
    match due {
        [true, true] => Some("GG seats A and B require HACK-0015 (U-0444)"),
        [true, false] => Some("GG seat A requires HACK-0015 (U-0444)"),
        [false, true] => Some("GG seat B requires HACK-0015 (U-0444)"),
        [false, false] => None,
    }
}

fn seat_resource(seat: u8, local: u16) -> u16 {
    (u16::from(seat) << 8) | local
}

fn trace_delivery<X: Exec>(exec: &mut Execution<'_, X>, seat: u8, at: u64, new: u8) {
    let resource = seat_resource(seat, bus::LINK_RESOURCE);
    exec.apply(
        resource,
        &Apply {
            source: SourceId::Device(resource),
            class: Class::Change,
            at: Time::md(at),
            order: seat,
            addr: 0,
            written: u32::from(new),
            sampled: 0,
            status: CycleStatus::Ok,
        },
    );
}

impl System<GgPair> {
    /// Core contract for File, Positional and Slot recovery.
    pub const PRESERVES_STATE_ON_LOAD_FAILURE: bool = true;

    /// Boot both native GG seats with a cable attached at the common origin.
    ///
    /// # Errors
    /// Refuses incompatible firmware, battery SRAM, or machine layout.
    pub fn gg_pair_boot(
        boards: [GgPairBoard<'_>; 2],
        options: GgLinkOptions,
        instance: NonZeroU64,
    ) -> Result<Self, StateError> {
        let machine = GgPairMachine::power_on_with_link(boards, options).map_err(|(_, e)| e)?;
        let content_hash = machine.manifest().content_hash();
        let mut fingerprint = [0; 16];
        fingerprint.copy_from_slice(&content_hash[..16]);
        Synced::new(
            machine,
            instance,
            &MachineIdentity {
                fingerprint,
                behaviour_epoch: BEHAVIOUR_EPOCH,
                tables: TABLE.fingerprint(),
                continuations: &[z80_continuation_digest(); 2],
                host_event_capacity: 2 * super::HOST_CAPACITY + 1,
            },
        )
        .map(Self::new)
    }

    #[must_use]
    pub fn gg_pair_session_identity(&self) -> GgPairSessionIdentity {
        GgPairSessionIdentity {
            manifest: self.machine.sys.manifest(),
            fingerprint: self.machine.identity_fingerprint(),
            behaviour_epoch: self.machine.behaviour_epoch(),
            schema: self.machine.schema_digest(),
        }
    }

    #[must_use]
    pub fn gg_pair_content_hash(&self) -> [u8; 32] {
        self.machine.sys.manifest().content_hash()
    }

    /// Inspect connected $01–$05 or pad aliases without consuming RX data.
    #[must_use]
    pub fn gg_peek_link_port(&self, seat: GgSeat, port: u8) -> Option<u8> {
        let pair = &self.machine.sys;
        let i = seat as usize;
        let endpoint = &pair.cable.endpoints[i];
        let delivered = pair.cable.levels()[i];
        match port {
            1..=5 => Some(endpoint.peek(port, delivered)),
            0xc0 | 0xc1 | 0xdc | 0xdd => {
                let odd = port & 1 != 0;
                let local = pair.boards[i].bus.io.read_pad(BOARD, odd, self.cut().edge);
                Some(endpoint.pad(odd, local, delivered))
            }
            _ => None,
        }
    }

    /// Native LCD aperture of one board at the current cut.
    #[must_use]
    pub fn gg_lcd_aperture(&self, seat: GgSeat) -> Option<VideoAperture> {
        self.machine.sys.boards[seat as usize]
            .vdp
            .sega()
            .and_then(super::Vdp::lcd_aperture)
    }

    /// The first PCM index at or after the cut, in seat order.
    #[must_use]
    pub fn gg_audio_positions(&self) -> [u64; 2] {
        self.machine
            .sys
            .boards
            .each_ref()
            .map(|board| board.audio.mixer.index())
    }

    /// Read-only view of one seat's internal work RAM.
    #[must_use]
    pub fn gg_wram(&self, seat: GgSeat) -> &[u8] {
        self.machine.sys.boards[seat as usize].wram.bytes()
    }

    /// Read-only view of one seat's cartridge RAM (battery-backed or volatile).
    #[must_use]
    pub fn gg_cart_ram(&self, seat: GgSeat) -> &[u8] {
        self.machine.sys.boards[seat as usize]
            .cartridge
            .sram()
            .map_or(&[], MemBlock::bytes)
    }

    /// The cartridge's normal battery identity and the live bytes for this seat.
    #[must_use]
    pub fn gg_battery_save(&self, seat: GgSeat) -> Option<BatterySave<'_>> {
        self.machine.sys.boards[seat as usize]
            .cartridge
            .battery_save()
    }

    /// Install a resolved battery image before the first run.
    ///
    /// # Errors
    /// Refuses a non-boot cut, missing save RAM, or a size mismatch.
    pub fn gg_import_initial_save(&mut self, seat: GgSeat, bytes: &[u8]) -> Result<(), StateError> {
        self.machine.canonical()?;
        if self.cut() != Time::md(0) {
            return Err(StateError::InvalidScalar);
        }
        let block = self.machine.sys.boards[seat as usize]
            .cartridge
            .sram()
            .ok_or(StateError::Layout)?;
        if bytes.len() != block.bytes().len() {
            return Err(StateError::Layout);
        }
        let id = block.id();
        for (page, data) in bytes.chunks(top_state::PAGE).enumerate() {
            self.machine
                .import_page(id, page, data)
                .map_err(|_| StateError::Layout)?;
        }
        Ok(())
    }

    /// Run one common interval and lend the retained video and PCM of
    /// each board to its own capture sinks in A, B order.
    pub fn run_gg_pair_with_output<V: FrameSink, A: AudioSink>(
        &mut self,
        target: Time,
        recovery: &mut Slot<GgPairMachine>,
        workspace: &mut [SmsOutput; 2],
        video: [&mut V; 2],
        audio: [&mut A; 2],
    ) -> RunOutcome<core::convert::Infallible> {
        let start = self.cut().edge;
        let origin = self.gg_field_origin();
        let first = self.gg_audio_positions();
        for (board, output) in self.machine.sys.boards.iter_mut().zip(&mut *workspace) {
            board.video_output = Some(core::mem::take(&mut output.samples));
            board.audio.output = Some(core::mem::take(&mut output.pcm));
        }
        let outcome = self.run_until(&mut Play, target, recovery);
        let end = self.cut().edge;
        let positions = self.gg_audio_positions();
        for (i, ((output, video), audio)) in workspace.iter_mut().zip(video).zip(audio).enumerate()
        {
            let board = &mut self.machine.sys.boards[i];
            output.samples = board.video_output.take().unwrap_or_default();
            output.pcm = board.audio.output.take().unwrap_or_default();
            output.finish_video(video, (start, end, origin), u32::from(super::DOT_PERIOD));
            publish_sms_pcm(&mut output.pcm, audio, first[i], positions[i]);
        }
        outcome
    }

    /// Settings for the linked pair's behaviour identity and diagnostics.
    #[must_use]
    pub const fn gg_link_options(&self) -> GgLinkOptions {
        self.machine.sys.config.1
    }

    /// Whether this seat used the given link hypothesis since its last reset.
    #[must_use]
    pub fn gg_link_hack_used(&self, seat: GgSeat, hack: HackId) -> bool {
        self.machine.sys.cable.endpoints[seat as usize].hack_used(hack)
    }

    /// Common origin for field cuts, including a reset accepted at this cut.
    #[must_use]
    pub fn gg_field_origin(&self) -> u64 {
        if self.machine.sys.reset_pending {
            self.cut().edge
        } else {
            self.machine.sys.boards[0].bus.reset_at
        }
    }

    /// Free slots in this seat's independent host input queue.
    #[must_use]
    pub fn sms_input_slots_remaining(&self, seat: GgSeat) -> usize {
        self.machine.sys.boards[seat as usize]
            .bus
            .input_slots_remaining()
    }

    /// Admit a local pad or Start change at an MD reference tick.
    ///
    /// # Errors
    /// Rejects non-pad controls, invalid or past ticks and a full seat queue.
    pub fn gg_submit_input(
        &mut self,
        seat: GgSeat,
        at: Time,
        input: SmsInput,
    ) -> Result<(), SubmitError> {
        if !matches!(
            input,
            SmsInput::PadA(_) | SmsInput::Start(_) | SmsInput::PadAWithConsole { .. }
        ) {
            return Err(SubmitError::Invalid);
        }
        let cut = self.cut();
        self.machine.sys.boards[seat as usize].bus.submit(
            BOARD,
            at,
            cut,
            HostChange::new(at.edge, input),
        )
    }

    /// Admit a shared reset at the current cut, ahead of the seat changes due there.
    ///
    /// # Errors
    /// Rejects a time other than the common cut or a second pending reset.
    pub fn gg_submit_reset(&mut self, at: Time) -> Result<(), SubmitError> {
        let cut = self.cut();
        if at.domain != DomainId::Md || at.edge == u64::MAX || at.edge > cut.edge {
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
}

impl System<GgPair> {
    /// # Errors
    /// Refuses unrepresentable state buffer sizes or invalid CPU continuations.
    pub fn gg_pair_file_tools(&self) -> Result<GgPairFileTools, Error> {
        let mut scratch = self.state_scratch();
        let (bound, chunks) =
            self.machine.sys.manifest().with_file_identity(|id| {
                file::buffer_requirements(&self.machine, id, &mut scratch)
            })?;
        Ok(GgPairFileTools {
            scratch,
            directory: Directory::try_new(chunks.max(32))?,
            bound,
        })
    }

    /// # Errors
    /// Refuses provisional cuts and short output buffers.
    pub fn gg_pair_save_file(
        &self,
        out: &mut [u8],
        tools: &mut GgPairFileTools,
    ) -> Result<usize, Error> {
        self.gg_pair_save_file_with_session(out, tools, &[])
    }

    /// Encode the pair and host metadata in one File image.
    ///
    /// # Errors
    /// Refuses provisional cuts and short output buffers.
    pub fn gg_pair_save_file_with_session(
        &self,
        out: &mut [u8],
        tools: &mut GgPairFileTools,
        chunks: &[file::SessionChunk<'_>],
    ) -> Result<usize, Error> {
        self.machine.sys.manifest().with_file_identity(|id| {
            file::encode_with_session(&self.machine, id, out, &mut tools.scratch, chunks)
        })
    }

    /// # Errors
    /// Refuses incompatible or invalid Files before committing either seat.
    pub fn gg_pair_load_file(
        &mut self,
        input: &[u8],
        tools: &mut GgPairFileTools,
    ) -> Result<LoadReport, Error> {
        if file::image_epoch(input)? != BEHAVIOUR_EPOCH {
            return Err(Error::Identity("Game Gear pair behaviour epoch"));
        }
        let report = self.machine.sys.manifest().with_file_identity(|id| {
            file::decode(
                &mut self.machine,
                id,
                input,
                &mut tools.scratch,
                &mut tools.directory,
                MediaPolicy::Require,
            )
        })?;
        self.debug_epoch = self.debug_epoch.wrapping_add(1);
        Ok(report)
    }

    #[must_use]
    pub const fn gg_pair_positional_len(&self) -> usize {
        top_state::size_bound(&self.machine)
    }

    /// Save a Positional recovery image, including for Netplay.
    ///
    /// # Errors
    /// Refuses provisional cuts and short output buffers.
    pub fn gg_pair_encode(
        &self,
        out: &mut [u8],
        scratch: &mut Scratch<GgPairMachine>,
    ) -> Result<(), StateError> {
        top_state::encode(&self.machine, Form::Positional, out, scratch)
    }

    /// Restore a Positional recovery image, including for Netplay.
    ///
    /// # Errors
    /// Refuses incompatible or invalid images before committing either seat.
    pub fn gg_pair_decode(
        &mut self,
        input: &[u8],
        scratch: &mut Scratch<GgPairMachine>,
    ) -> Result<(), StateError> {
        if input.len() != self.gg_pair_positional_len() {
            return Err(StateError::Layout);
        }
        top_state::decode_checked(
            &mut self.machine,
            Form::Positional,
            input,
            scratch,
            GgPairMachine::validate_image,
        )?;
        self.debug_epoch = self.debug_epoch.wrapping_add(1);
        Ok(())
    }
}

#[cfg(test)]
mod tests;
