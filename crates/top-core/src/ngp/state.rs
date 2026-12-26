// SPDX-License-Identifier: MPL-2.0
//! ADR-0019. Keep board receipts and CPU continuations in separate instances.
use super::{
    Config, Cpu, EPOCH, Grid, Hle, HleState, KEY, Machine, Mcu, Ngp, Off, OffState, Source, System,
    Time, Z80,
    board::{Board, FLASH_PATH, PATH},
    sound,
};
use sha2::{Digest, Sha256};
use top_audio::ngp::NgpMixer;
use top_bus::RecordPhase;
use top_cart::ngp::Flash;
use top_ngp::{
    TICKS_PER_SECOND,
    rtc::{Rtc, RtcV2},
};
use top_psg::t6w28::{T6w28, T6w28State};
use top_state::{
    Form, MemBlock, Pod, Put, Scratch, StateError, Stateful, describe_instance,
    file::{
        self, Directory, Error, FileMachine, Identity, IdentityField, LoadReport, MediaPolicy,
        Prior, Schema, Visitor,
    },
    scalar_hash,
};

#[derive(Clone, Copy, Pod)]
pub struct Scalars {
    #[id(1)]
    pub(super) board: Board,
    #[id(2)]
    pub(super) mcu: Mcu,
    #[id(3)]
    cpu: top_tlcs900::Scalars,
    #[id(4)]
    sound: top_z80::Z80State,
    #[id(5)]
    rtc: Rtc,
    #[id(6)]
    psg: T6w28State,
    #[id(7)]
    mixer: NgpMixer,
    #[id(8)]
    flash: Flash,
    #[id(9)]
    off: OffState,
    #[id(10)]
    pub(super) hle: HleState,
}

impl Machine {
    pub(super) fn scalars(&self) -> Scalars {
        let mut s = Scalars {
            board: self.board,
            rtc: self.rtc,
            mcu: self.mcu,
            cpu: top_tlcs900::Scalars::COLD,
            sound: *self.sound.state(),
            psg: *self.audio.psg.state(),
            mixer: self.audio.mixer,
            flash: self.flash,
            off: self.off.state(),
            hle: self.hle.state,
        };
        self.save_scalars(&mut s);
        s
    }
}
impl Stateful for Machine {
    type Scalars = Scalars;
    type Config = Config;
    const CHUNK: [u8; 4] = *b"NGP ";
    const VERSION: u16 = 5;
    fn config(&self) -> &Config {
        &self.config
    }
    fn save_scalars(&self, s: &mut Scalars) {
        s.board = self.board;
        s.rtc = self.rtc;
        s.mcu = self.mcu;
        self.cpu.save_scalars(&mut s.cpu);
        self.sound.save_scalars(&mut s.sound);
        self.audio.psg.save_scalars(&mut s.psg);
        self.audio.mixer.save_scalars(&mut s.mixer);
        s.flash = self.flash;
        self.off.save_scalars(&mut s.off);
        self.hle.save_scalars(&mut s.hle);
    }
    fn load_scalars(&mut self, s: &Scalars) {
        self.board = s.board;
        self.rtc = s.rtc;
        self.mcu = s.mcu;
        if let Some(link) = &mut self.link {
            link.rewind();
        }
        self.cpu.load_scalars(&s.cpu);
        self.sound.load_scalars(&s.sound);
        self.audio.psg.load_scalars(&s.psg);
        self.audio.mixer.load_scalars(&s.mixer);
        self.flash.load_scalars(&s.flash);
        self.off.load_scalars(&s.off);
        self.hle.load_scalars(&s.hle);
        // A retained run replays from its recovery image. Pairs captured by the
        // withdrawn attempt must not be published twice.
        if let Some(capture) = &mut self.audio.output {
            capture.frames.clear();
        }
    }
    fn blocks<F: FnMut(&MemBlock)>(&self, mut f: F) {
        f(&self.memory.work);
        f(&self.memory.shared);
        f(&self.memory.video);
        self.memory.flash.iter().flatten().for_each(f);
    }
    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, mut f: F) {
        f(&mut self.memory.work);
        f(&mut self.memory.shared);
        f(&mut self.memory.video);
        self.memory.flash.iter_mut().flatten().for_each(f);
    }
    fn describe_instances<W: Put>(w: &mut W) {
        Self::describe_seat(b'N', w);
    }
    fn scalar_instances<F: FnMut([u8; 4], [u8; 4], u64)>(s: &Scalars, f: F) {
        Self::seat_instances(s, b'N', f);
    }
    fn validate(s: &Scalars, c: &Config) -> Result<(), StateError> {
        Self::validate_seat(s, &c.into())
    }
    fn validate_cut(s: &Scalars, c: &Config, cut: Time) -> Result<(), StateError> {
        Self::validate_seat_cut(s, &c.into(), cut)
    }
}

/// Only the immutable properties needed to validate a seat, without cloning media.
#[derive(Clone, Copy)]
pub struct SeatConfig {
    model: super::Model,
    hle: bool,
    profile: top_cart::ngp::Profile,
}

impl From<&Config> for SeatConfig {
    fn from(c: &Config) -> Self {
        Self {
            model: c.model,
            hle: c.hle,
            profile: c.profile,
        }
    }
}

/// Standalone paths start with N. Each paired seat owns a disjoint subtree.
pub(super) const fn scoped(prefix: u8, path: [u8; 4]) -> [u8; 4] {
    [prefix, path[1], path[2], path[3]]
}

impl Machine {
    pub(super) fn describe_seat<W: Put>(prefix: u8, w: &mut W) {
        w.put(&scoped(prefix, PATH));
        w.put(&Self::CHUNK);
        Self::VERSION.put(w);
        Board::describe(w);
        describe_instance::<Mcu, W>(scoped(prefix, *b"NPMC"), w);
        describe_instance::<Rtc, W>(scoped(prefix, *b"NPRT"), w);
        describe_instance::<Cpu, W>(scoped(prefix, *b"NPTL"), w);
        describe_instance::<Z80, W>(scoped(prefix, *b"NPZ8"), w);
        describe_instance::<T6w28, W>(scoped(prefix, T6w28::PATH), w);
        describe_instance::<NgpMixer, W>(scoped(prefix, NgpMixer::PATH), w);
        describe_instance::<Flash, W>(scoped(prefix, FLASH_PATH), w);
        describe_instance::<Off, W>(scoped(prefix, OFF_PATH), w);
        describe_instance::<Hle, W>(scoped(prefix, Hle::PATH), w);
    }
    pub(super) fn seat_instances<F: FnMut([u8; 4], [u8; 4], u64)>(
        s: &Scalars,
        prefix: u8,
        mut f: F,
    ) {
        f(
            scoped(prefix, PATH),
            Self::CHUNK,
            scalar_hash(scoped(prefix, PATH), Self::CHUNK, &s.board),
        );
        f(
            scoped(prefix, *b"NPMC"),
            Mcu::CHUNK,
            scalar_hash(scoped(prefix, *b"NPMC"), Mcu::CHUNK, &s.mcu),
        );
        f(
            scoped(prefix, *b"NPRT"),
            Rtc::CHUNK,
            scalar_hash(scoped(prefix, *b"NPRT"), Rtc::CHUNK, &s.rtc),
        );
        f(
            scoped(prefix, *b"NPTL"),
            Cpu::CHUNK,
            scalar_hash(scoped(prefix, *b"NPTL"), Cpu::CHUNK, &s.cpu),
        );
        f(
            scoped(prefix, *b"NPZ8"),
            Z80::CHUNK,
            scalar_hash(scoped(prefix, *b"NPZ8"), Z80::CHUNK, &s.sound),
        );
        f(
            scoped(prefix, T6w28::PATH),
            T6w28::CHUNK,
            scalar_hash(scoped(prefix, T6w28::PATH), T6w28::CHUNK, &s.psg),
        );
        f(
            scoped(prefix, NgpMixer::PATH),
            NgpMixer::CHUNK,
            scalar_hash(scoped(prefix, NgpMixer::PATH), NgpMixer::CHUNK, &s.mixer),
        );
        f(
            scoped(prefix, FLASH_PATH),
            Flash::CHUNK,
            scalar_hash(scoped(prefix, FLASH_PATH), Flash::CHUNK, &s.flash),
        );
        f(
            scoped(prefix, OFF_PATH),
            Off::CHUNK,
            scalar_hash(scoped(prefix, OFF_PATH), Off::CHUNK, &s.off),
        );
        f(
            scoped(prefix, Hle::PATH),
            Hle::CHUNK,
            scalar_hash(scoped(prefix, Hle::PATH), Hle::CHUNK, &s.hle),
        );
    }
    pub(super) fn validate_seat(s: &Scalars, c: &SeatConfig) -> Result<(), StateError> {
        Rtc::validate(&s.rtc, &())?;
        Off::validate(&s.off, &())?;
        Hle::validate(&s.hle, &())?;
        if !c.hle && s.hle != HleState::NEW {
            return Err(StateError::InvalidScalar);
        }
        Cpu::validate(&s.cpu, &())?;
        let mut cpu = Cpu::default();
        cpu.load_scalars(&s.cpu);
        s.mcu.validate_cpu(&cpu)?;
        Z80::validate(&s.sound, &sound::CONFIG)?;
        T6w28::validate(&s.psg, &())?;
        NgpMixer::validate(&s.mixer, &())?;
        s.flash.check(&c.profile, None)?;
        let b = &s.board;
        let tx = &b.sound;
        Z80::validate_transaction(&s.sound, tx, 0)?;
        if b.pad > 127
            // Power is active low on the NMI pin, and the alarm line is INT0.
            || s.mcu.level(Source::Nmi) == b.power
            || s.mcu.level(Source::Int0) != s.rtc.line()
            || b.io[0] > 1
            || b.io[1] & !4 != 0
            || b.events.iter().flatten().any(|e| !e.valid())
            || b.events
                .windows(2)
                .any(|p| p[1].is_some_and(|e| p[0].is_none_or(|a| a.at > e.at)))
            || !tx.is_valid()
            || tx.phase() == RecordPhase::Effected
            || (tx.phase() == RecordPhase::Posted) != (b.retry != 0)
            || tx.phase() == RecordPhase::Posted && !sound::shared(tx.req())
            || !b.enabled && tx.phase() != RecordPhase::Idle && !tx.is_abandoned()
            || tx.phase() != RecordPhase::Idle
                && (tx.req().master != 1 || !Grid.is_live(tx.req().request))
            || tx.phase() == RecordPhase::Granted
                && (sound::timing(tx.req(), tx.timing().grant) != (tx.timing(), tx.charged())
                    || sound::shared(tx.req()) && tx.timing().end != Some(b.shared_until))
            || b.beat.is_some_and(|beat| {
                !matches!(beat.req.bytes, 1 | 2)
                    || beat.req.gear > 7
                    || beat.req.address > 0xff_ffff
                    || beat.req.states != 2 + u16::from(beat.req.descriptor.waits)
                    || top_tlcs900::beat(beat.req.address, beat.req.bytes, beat.req.descriptor.wide)
                        != (beat.req.bytes, beat.req.lanes)
                    || beat.mode_write
                        && (c.model != super::Model::Ngpc
                            || !beat.req.write
                            || beat.req.address != 0x87e2)
                    || !beat.req.valid_end(beat.end)
                    || b.grant(beat.req).checked_add(
                        top_tlcs900::period(beat.req.gear) * u64::from(beat.req.states),
                    ) != Some(beat.end)
            })
            || b.beat
                .filter(|beat| !beat.abandoned)
                .map(|beat| (beat.req, beat.end))
                != s.mcu.outstanding().or_else(|| cpu.outstanding())
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }
    pub(super) fn validate_seat_cut(
        s: &Scalars,
        c: &SeatConfig,
        cut: Time,
    ) -> Result<(), StateError> {
        Self::validate_seat(s, c)?;
        let b = &s.board;
        let t = cut.edge;
        s.flash.check(&c.profile, Some(t))?;
        let mut cpu = Cpu::default();
        cpu.load_scalars(&s.cpu);
        let sound_phase = Z80::validate_transaction(&s.sound, &b.sound, 0)?;
        let shared_grant = b.sound.phase() == RecordPhase::Granted && sound::shared(b.sound.req());
        if !Grid.is_live(cut)
            || !s.mcu.valid_at(t)
            || s.rtc.next < t
            || s.rtc.next - t > TICKS_PER_SECOND
            || !s.off.valid_at(t)
            || !b.kge.valid_at(t, c.model.kind())
            || s.mixer.frontier() != t
            || b.shared_until > t && !shared_grant && b.shared_m1_tail.is_none()
            || b.shared_m1_tail.is_some_and(|edge| {
                shared_grant || edge >= t || edge.saturating_add(sound::M1_TAIL) != b.shared_until
            })
            || b.retry.saturating_sub(t) >= u64::from(Grid::Z80.get())
            || b.events[0].is_some_and(|e| e.at < t)
            || b.beat
                .is_some_and(|beat| b.grant(beat.req) >= t || beat.end < t)
            || b.main_deadline(&s.mcu, &cpu).is_some_and(|next| next < t)
            || b.sound
                .pending_effect()
                .is_some_and(|effect| effect < t || b.sound.timing().grant >= t)
            || b.enabled && sound_phase.max(b.retry) < t
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }
}

/// `NRTC` v2 has no count of date writes, so it starts at zero.
fn upgrade_rtc(prior: Prior<'_>, rtc: &mut Rtc) -> Result<(), Error> {
    let mut old = RtcV2::from(*rtc);
    prior.decode(
        &Schema {
            tag: Rtc::CHUNK,
            version: 2,
            previous: None,
        },
        &mut old,
    )?;
    *rtc = old.into();
    Ok(())
}

impl FileMachine for Machine {
    fn visit<V: Visitor>(s: &mut Scalars, v: &mut V) -> Result<(), Error> {
        Self::visit_seat(s, b'N', v)
    }
}

impl Machine {
    pub(super) fn visit_seat<V: Visitor>(
        s: &mut Scalars,
        prefix: u8,
        v: &mut V,
    ) -> Result<(), Error> {
        v.instance(
            scoped(prefix, PATH),
            &Schema {
                tag: Self::CHUNK,
                version: Self::VERSION,
                previous: None,
            },
            &mut s.board,
        )?;
        v.instance(
            scoped(prefix, *b"NPMC"),
            &Schema {
                tag: Mcu::CHUNK,
                version: Mcu::VERSION,
                previous: None,
            },
            &mut s.mcu,
        )?;
        v.instance(
            scoped(prefix, *b"NPRT"),
            &Schema {
                tag: Rtc::CHUNK,
                version: Rtc::VERSION,
                previous: Some(upgrade_rtc),
            },
            &mut s.rtc,
        )?;
        s.cpu.visit_file(scoped(prefix, *b"NPTL"), v)?;
        s.sound.visit_file(scoped(prefix, *b"NPZ8"), v)?;
        v.instance(
            scoped(prefix, T6w28::PATH),
            &Schema {
                tag: T6w28::CHUNK,
                version: T6w28::VERSION,
                previous: None,
            },
            &mut s.psg,
        )?;
        v.instance(
            scoped(prefix, NgpMixer::PATH),
            &Schema {
                tag: NgpMixer::CHUNK,
                version: NgpMixer::VERSION,
                previous: None,
            },
            &mut s.mixer,
        )?;
        v.instance(
            scoped(prefix, FLASH_PATH),
            &Schema {
                tag: Flash::CHUNK,
                version: Flash::VERSION,
                previous: None,
            },
            &mut s.flash,
        )?;
        v.instance(
            scoped(prefix, OFF_PATH),
            &Schema {
                tag: Off::CHUNK,
                version: Off::VERSION,
                previous: None,
            },
            &mut s.off,
        )?;
        v.instance(
            scoped(prefix, Hle::PATH),
            &Schema {
                tag: Hle::CHUNK,
                version: Hle::VERSION,
                previous: None,
            },
            &mut s.hle,
        )
    }
}

/// Instance path of the BIOS off path tracker (ADR-0019 Power and shutdown sequence).
const OFF_PATH: [u8; 4] = *b"NPSD";

/// What a state must share with the machine it loads into: the board, the
/// firmware and the cartridge. The clock, console profile and flash save of one
/// launch are its inputs, not its identity. The chunks hold what became of them.
struct Media {
    board: [u8; 2],
    profile: [u8; 40],
    normalized: [u8; 32],
    bios: [u8; 20],
    images: [file::Medium; 2],
}
impl Media {
    fn new(c: &Config) -> Self {
        Self {
            board: [c.model as u8, if c.hle { 2 } else { u8::from(c.synthetic) }],
            bios: sha1::Sha1::digest(&c.bios).into(),
            profile: c.profile.identity(),
            normalized: c.images,
            images: [&c.bios, &c.cart].map(|image| file::Medium {
                hash: Sha256::digest(image).into(),
                len: image.len() as u64,
            }),
        }
    }
    fn with<T>(&self, f: impl FnOnce(&Identity<'_>) -> T) -> T {
        f(&Identity {
            major: 1,
            release: EPOCH,
            power: file::PowerOn {
                seed: 0,
                profile: file::FillProfile::Zeros,
            },
            fields: &[
                IdentityField {
                    name: "NGP board and fixture",
                    bytes: &self.board,
                },
                IdentityField {
                    name: "NGP firmware SHA-1",
                    bytes: &self.bios,
                },
                IdentityField {
                    name: "NGP cartridge flash geometry and timing",
                    bytes: &self.profile,
                },
                IdentityField {
                    name: "NGP normalized cartridge image SHA-256",
                    bytes: &self.normalized,
                },
                IdentityField {
                    name: "NGP tie, cut, input and audio revisions",
                    bytes: &[1, 1, 1, 1],
                },
            ],
            manifest: &self.images,
        })
    }
}

/// Portable and positional state of a Pocket machine.
pub trait NgpStateExt: Sized {
    #[must_use]
    fn ngp_state_identity(&self) -> ([u8; 16], u32, u64);

    #[must_use]
    fn ngp_positional_size(&self) -> usize;

    /// # Errors
    /// Reports short buffers and provisional states.
    fn save_ngp_positional(
        &self,
        out: &mut [u8],
        scratch: &mut Scratch<Machine>,
    ) -> Result<(), StateError>;

    /// # Errors
    /// Rejects an incompatible image before changing the machine.
    fn load_ngp_positional(
        &mut self,
        bytes: &[u8],
        scratch: &mut Scratch<Machine>,
    ) -> Result<(), StateError>;

    /// # Errors
    /// Reports size overflow or layout errors.
    fn ngp_file_requirements(
        &self,
        scratch: &mut Scratch<Machine>,
    ) -> Result<(usize, usize), Error>;

    /// # Errors
    /// Reports incompatible layouts and short buffers.
    fn save_ngp_file(&self, out: &mut [u8], scratch: &mut Scratch<Machine>)
    -> Result<usize, Error>;

    /// Save a File with frontend slot metadata chunks.
    /// # Errors
    /// Reports incompatible layouts, invalid chunks and short buffers.
    fn save_ngp_file_with_session(
        &self,
        out: &mut [u8],
        scratch: &mut Scratch<Machine>,
        chunks: &[file::SessionChunk<'_>],
    ) -> Result<usize, Error>;

    /// # Errors
    /// Rejects invalid files without importing partial state.
    fn load_ngp_file(
        &mut self,
        bytes: &[u8],
        scratch: &mut Scratch<Machine>,
        dir: &mut Directory,
    ) -> Result<LoadReport, Error>;
}

impl NgpStateExt for System<Ngp> {
    fn ngp_state_identity(&self) -> ([u8; 16], u32, u64) {
        (
            self.state().configuration_fingerprint(),
            self.state().behaviour_epoch(),
            self.state().schema_digest(),
        )
    }

    fn ngp_positional_size(&self) -> usize {
        top_state::size_bound(self.state())
    }

    fn save_ngp_positional(
        &self,
        out: &mut [u8],
        scratch: &mut Scratch<Machine>,
    ) -> Result<(), StateError> {
        self.ensure_state_supported()?;
        top_state::encode(self.state(), Form::Positional, out, scratch)
    }

    fn load_ngp_positional(
        &mut self,
        bytes: &[u8],
        scratch: &mut Scratch<Machine>,
    ) -> Result<(), StateError> {
        self.ensure_state_supported()?;
        if bytes.len() != self.ngp_positional_size() {
            return Err(StateError::Envelope);
        }
        self.access(&KEY).replace_state(|machine| {
            top_state::decode_checked(
                machine,
                Form::Positional,
                bytes,
                scratch,
                Machine::validate_cut,
            )
        })
    }

    fn ngp_file_requirements(
        &self,
        scratch: &mut Scratch<Machine>,
    ) -> Result<(usize, usize), Error> {
        self.ensure_state_supported()?;
        Media::new(&self.machine().config)
            .with(|id| file::buffer_requirements(self.state(), id, scratch))
    }

    fn save_ngp_file(
        &self,
        out: &mut [u8],
        scratch: &mut Scratch<Machine>,
    ) -> Result<usize, Error> {
        self.ensure_state_supported()?;
        Media::new(&self.machine().config).with(|id| file::encode(self.state(), id, out, scratch))
    }

    fn save_ngp_file_with_session(
        &self,
        out: &mut [u8],
        scratch: &mut Scratch<Machine>,
        chunks: &[file::SessionChunk<'_>],
    ) -> Result<usize, Error> {
        self.ensure_state_supported()?;
        Media::new(&self.machine().config)
            .with(|id| file::encode_with_session(self.state(), id, out, scratch, chunks))
    }

    fn load_ngp_file(
        &mut self,
        bytes: &[u8],
        scratch: &mut Scratch<Machine>,
        dir: &mut Directory,
    ) -> Result<LoadReport, Error> {
        self.ensure_state_supported()?;
        let media = Media::new(&self.machine().config);
        self.access(&KEY).replace_state(|machine| {
            media.with(|id| file::decode(machine, id, bytes, scratch, dir, MediaPolicy::Require))
        })
    }
}
