use top_bus::arm::{
    ArmCycleKind, ArmEndian, ArmInternalStep, ArmInternalWork, ArmMeta, arm_cycle_req, extract_read,
};
use top_bus::sync::{Suspension, SyncError, Transfer};
use top_bus::{Access, CycleKind, CycleReq, CycleStatus, Finish, Limit, MasterId, Timing};
use top_time::Time;

/// Exclusive upper bound of the 26-bit legacy ARM address space (`0x0000_0000..=0x03FF_FFFF`).
pub const ADDR26_LIMIT: u32 = 0x0400_0000;

/// Static board-level configuration pins of an ARM60 (`ARMv3`) core
/// (`armv3` header, notes 9 and 10).
///
/// Each field maps one-to-one onto a physical configuration strap on the
/// 100-pin ARM60 package (`BIGEND`, `PROG32`, `DATA32`, `LATEABT`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "four independent hardware configuration straps on the ARM60 package"
)]
pub struct Arm60Pins {
    /// `BIGEND` pin: `true` for big-endian (3DO), `false` for little-endian (ST018).
    pub big_endian: bool,
    /// `PROG32` pin: `true` for 32-bit program space, `false` for 26-bit compatibility.
    pub prog32: bool,
    /// `DATA32` pin: `true` for 32-bit data space, `false` for 26-bit compatibility.
    pub data32: bool,
    /// `LATEABT` pin: `true` for late-abort base writeback (3DO), `false` for early abort.
    pub late_abort: bool,
}

impl Arm60Pins {
    /// Retail 3DO board strapping (FZ-1 and FZ-10 tie all four pins HIGH; note 9).
    pub const TDO_RETAIL: Self = Self {
        big_endian: true,
        prog32: true,
        data32: true,
        late_abort: true,
    };

    /// Bus byte order selected by the `BIGEND` pin.
    #[must_use]
    pub const fn endian(self) -> ArmEndian {
        if self.big_endian {
            ArmEndian::Big
        } else {
            ArmEndian::Little
        }
    }

    /// Validate an instruction fetch address against the `PROG32` pin.
    ///
    /// When `PROG32` is HIGH, the full 32-bit address is returned unchanged.
    /// When `PROG32` is LOW (26-bit compatibility mode, reusable by ST018 and
    /// 26-bit software), addresses below [`ADDR26_LIMIT`] (`0x0400_0000`) pass
    /// through unchanged and addresses with any bit in `31:26` set fault with
    /// [`Arm60Abort::AddressException`] (vector `0x0000_0014`; note 9). Callers
    /// running in a 26-bit mode unpack `PC[25:2]` from combined `R15` before
    /// presenting a legal fetch address.
    ///
    /// # Errors
    /// Returns [`Arm60Abort::AddressException`] if `!self.prog32` and
    /// `addr >= ADDR26_LIMIT`.
    pub const fn effective_fetch_addr(self, addr: u32) -> Result<u32, Arm60Abort> {
        if self.prog32 || addr < ADDR26_LIMIT {
            Ok(addr)
        } else {
            Err(Arm60Abort::AddressException)
        }
    }

    /// Validate a data access address against the `DATA32` pin.
    ///
    /// When `DATA32` is HIGH, the full unmasked 32-bit address is returned
    /// unchanged (preserving `A[1:0]` for byte lane decode and `BWACC` checks).
    /// When `DATA32` is LOW (26-bit compatibility mode), addresses below
    /// [`ADDR26_LIMIT`] (`0x0400_0000`) pass through unchanged and any address
    /// with bits `31:26` non-zero faults with [`Arm60Abort::AddressException`]
    /// (vector `0x0000_0014`; note 9).
    ///
    /// # Errors
    /// Returns [`Arm60Abort::AddressException`] if `!self.data32` and
    /// `addr >= ADDR26_LIMIT`.
    pub const fn effective_data_addr(self, addr: u32) -> Result<u32, Arm60Abort> {
        if self.data32 || addr < ADDR26_LIMIT {
            Ok(addr)
        } else {
            Err(Arm60Abort::AddressException)
        }
    }
}

/// ARM60 transfer width encoded on the single 1-bit `nBW` pin (`armv3` header, note 13).
///
/// ARM60 has no `MAS[1:0]` bus and never issues 16-bit halfword transfers
/// (`top_bus::Size::Word` / [`crate::Size::Half`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Arm60Width {
    /// `nBW = 0`: 8-bit byte transfer (`top_bus::Size::Byte`, [`crate::Size::Byte`]).
    Byte = 1,
    /// `nBW = 1`: 32-bit word transfer (`top_bus::Size::Long`, [`crate::Size::Word`]).
    Word = 4,
}

impl Arm60Width {
    /// Decode the `nBW` pin (`false` = byte, `true` = word).
    #[must_use]
    pub const fn from_nbw(nbw: bool) -> Self {
        if nbw { Self::Word } else { Self::Byte }
    }

    /// Encode this width as the `nBW` pin level (`false` = byte, `true` = word).
    #[must_use]
    pub const fn to_nbw(self) -> bool {
        matches!(self, Self::Word)
    }

    /// Convert to `top-bus` transfer size (`Byte` or `Long`; never 16-bit `Word`).
    #[must_use]
    pub const fn to_bus_size(self) -> top_bus::Size {
        match self {
            Self::Byte => top_bus::Size::Byte,
            Self::Word => top_bus::Size::Long,
        }
    }

    /// Convert to [`crate::Size`] (`Byte` or `Word`; never `Half`).
    #[must_use]
    pub const fn to_arm_size(self) -> crate::Size {
        match self {
            Self::Byte => crate::Size::Byte,
            Self::Word => crate::Size::Word,
        }
    }

    /// Narrow a [`crate::Size`] to an ARM60 width, rejecting 16-bit [`crate::Size::Half`].
    #[must_use]
    pub const fn from_arm_size(size: crate::Size) -> Option<Self> {
        match size {
            crate::Size::Byte => Some(Self::Byte),
            crate::Size::Half => None,
            crate::Size::Word => Some(Self::Word),
        }
    }
}

/// Memory-system and address-range faults taken by an ARM60 core
/// (`armv3` header, exception vector table and notes 9–11).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Arm60Abort {
    /// Instruction fetch aborted by the bus (`ABORT` asserted on fetch; vector `0x0000_000C`).
    PrefetchAbort,
    /// Data access aborted by the bus (`ABORT` asserted on data / MADAM `BWACC`;
    /// vector `0x0000_0010`).
    DataAbort,
    /// Out-of-range 26-bit address (`addr >= 0x0400_0000` when `!PROG32` or `!DATA32`;
    /// vector `0x0000_0014`).
    AddressException,
}

impl Arm60Abort {
    /// Exception vector address for this abort kind (`0x0C`, `0x10`, or `0x14`).
    #[must_use]
    pub const fn vector(self) -> u32 {
        match self {
            Self::PrefetchAbort => 0x0000_000C,
            Self::DataAbort => 0x0000_0010,
            Self::AddressException => 0x0000_0014,
        }
    }
}

const fn abort_for_cycle(is_fetch: bool) -> Arm60Abort {
    if is_fetch {
        Arm60Abort::PrefetchAbort
    } else {
        Arm60Abort::DataAbort
    }
}

/// Rotate an aligned 32-bit word right by `8 * (addr & 3)` bits, matching
/// ARM60's barrel-shifter rotation on unaligned `LDR` and word `SWP` reads
/// when the bus completes without a fault (`armv3` header, note 11).
#[must_use]
pub const fn rotate_unaligned_word(word: u32, addr: u32) -> u32 {
    word.rotate_right(8 * (addr & 3))
}

/// Active-high 4-bit byte lane mask `[D31:24, D23:16, D15:8, D7:0]` for an
/// ARM60 transfer of `width` at `addr` under `pins` (`armv3` header, note 13).
///
/// Delegates to [`top_bus::CycleReq::lanes`] so `top-bus` remains the single
/// source of truth for 32-bit ARM lane decoding.
#[must_use]
pub const fn arm60_lanes(width: Arm60Width, addr: u32, pins: Arm60Pins) -> u8 {
    let meta = ArmMeta {
        cycle: ArmCycleKind::NonSequential,
        privileged: false,
    };
    let req = arm_cycle_req(
        0,
        0,
        CycleKind::Read,
        addr,
        width.to_bus_size(),
        0,
        Time::tdo(0),
        meta,
    );
    req.lanes(pins.endian())
}

/// Map a [`crate::Cycle`]'s fetch, lock, and direction pins onto a
/// [`top_bus::CycleKind`].
#[must_use]
pub const fn arm60_cycle_kind(cycle: crate::Cycle) -> CycleKind {
    if cycle.fetch {
        CycleKind::Fetch
    } else {
        match (cycle.lock, cycle.dir) {
            (true, crate::Dir::Read) => CycleKind::RmwRead,
            (true, crate::Dir::Write) => CycleKind::RmwWrite,
            (false, crate::Dir::Read) => CycleKind::Read,
            (false, crate::Dir::Write) => CycleKind::Write,
        }
    }
}

/// Build [`ArmMeta`] (`SEQ`, `nTRANS`, `nMREQ`) from a [`crate::Kind`] and
/// privilege flag (`nTRANS`).
///
/// The resulting `fc` uses only the six orthogonal encodings
/// `{0, 1, 2, 3, 4, 6}`; `5` and `7` remain reserved.
#[must_use]
pub const fn arm60_meta(kind: crate::Kind, privileged: bool) -> ArmMeta {
    let cycle = match kind {
        crate::Kind::N => ArmCycleKind::NonSequential,
        crate::Kind::S => ArmCycleKind::Sequential,
        crate::Kind::I => ArmCycleKind::Internal,
    };
    ArmMeta { cycle, privileged }
}

/// Build an ARM60 [`top_bus::CycleReq`] preserving the unmasked `addr`,
/// right-justified `data`, and orthogonal [`ArmMeta`] pins (`fc` in
/// `{0, 1, 2, 3, 4, 6}`), while enforcing [`Arm60Width`] so 16-bit halfword
/// cycles are never emitted (`armv3` header, note 13).
#[must_use]
#[allow(
    clippy::too_many_arguments,
    reason = "mirrors top_bus::arm::arm_cycle_req with Arm60Width"
)]
pub const fn arm60_cycle_req(
    master: MasterId,
    seq: u32,
    kind: CycleKind,
    addr: u32,
    width: Arm60Width,
    data: u32,
    request: Time,
    meta: ArmMeta,
) -> CycleReq {
    arm_cycle_req(
        master,
        seq,
        kind,
        addr,
        width.to_bus_size(),
        data,
        request,
        meta,
    )
}

/// Complete an ARM60 read from an aligned 32-bit bus beat `word` (`D[31:0]`).
///
/// For [`Arm60Width::Byte`], extracts the lane selected by `addr` and
/// `pins.endian()` via [`top_bus::arm::extract_read`]. For
/// [`Arm60Width::Word`], applies [`rotate_unaligned_word`] when
/// `rotate_unaligned` is `true` (`LDR` and word `SWP`) and leaves `word`
/// unrotated otherwise (`LDM` and instruction fetches) (`armv3` header,
/// notes 11 and 13).
#[must_use]
pub const fn finish_read(
    word: u32,
    width: Arm60Width,
    addr: u32,
    pins: Arm60Pins,
    rotate_unaligned: bool,
) -> u32 {
    match width {
        Arm60Width::Byte => extract_read(word, top_bus::Size::Byte, addr, pins.endian()),
        Arm60Width::Word => {
            if rotate_unaligned {
                rotate_unaligned_word(word, addr)
            } else {
                word
            }
        }
    }
}

/// Classify a [`top_bus::CycleStatus`] into an [`Arm60Abort`] fault, if any.
///
/// [`CycleStatus::BusError`] yields [`Arm60Abort::PrefetchAbort`] for
/// instruction fetches and [`Arm60Abort::DataAbort`] for data accesses
/// (including MADAM `BWACC` and protection faults). [`CycleStatus::Ok`] and
/// [`CycleStatus::OpenBus`] do not raise an abort.
#[must_use]
pub const fn classify_fault(is_fetch: bool, status: CycleStatus) -> Option<Arm60Abort> {
    match status {
        CycleStatus::BusError => Some(abort_for_cycle(is_fetch)),
        CycleStatus::Ok | CycleStatus::OpenBus => None,
    }
}

/// Outcome of driving one ARM60 memory transfer through [`top_bus::Bus::cycle`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arm60BusOutcome {
    /// The transfer completed inline without `CycleStatus::BusError`.
    Done(top_bus::Cycle),
    /// The transfer was granted and will retire through [`arm60_finish_cycle`].
    Granted(Timing),
    /// The transfer was posted and must be retried with the same `seq`.
    Pending,
}

/// Issue one ARM60 [`CycleReq`] to `bus` and classify any inline `BusError`.
///
/// # Errors
/// Returns [`Arm60Abort::PrefetchAbort`] (`is_fetch == true`) or
/// [`Arm60Abort::DataAbort`] (`is_fetch == false`) when an inline completion
/// reports [`CycleStatus::BusError`].
pub fn arm60_issue_cycle<B: top_bus::Bus>(
    bus: &mut B,
    req: &CycleReq,
    is_fetch: bool,
) -> Result<Arm60BusOutcome, Arm60Abort> {
    match bus.cycle(req) {
        Access::Done(done) => {
            if let Some(abort) = classify_fault(is_fetch, done.status) {
                Err(abort)
            } else {
                Ok(Arm60BusOutcome::Done(done))
            }
        }
        Access::Granted(timing) => Ok(Arm60BusOutcome::Granted(timing)),
        Access::Posted => Ok(Arm60BusOutcome::Pending),
    }
}

/// Retire a previously granted ARM60 transfer through [`top_bus::Bus::finish`]
/// and classify any `BusError`.
///
/// Returns `Ok(None)` while the transfer is still [`Finish::Pending`].
///
/// # Errors
/// Returns [`Arm60Abort::PrefetchAbort`] (`is_fetch == true`) or
/// [`Arm60Abort::DataAbort`] (`is_fetch == false`) when the retired cycle
/// reports [`CycleStatus::BusError`].
pub fn arm60_finish_cycle<B: top_bus::Bus>(
    bus: &mut B,
    master: MasterId,
    seq: u32,
    is_fetch: bool,
) -> Result<Option<top_bus::Cycle>, Arm60Abort> {
    match bus.finish(master, seq) {
        Finish::Done(done) => {
            if let Some(abort) = classify_fault(is_fetch, done.status) {
                Err(abort)
            } else {
                Ok(Some(done))
            }
        }
        Finish::Pending => Ok(None),
    }
}

/// Schedule a resumable burst of ARM60 internal (`I`) cycles broadcasting
/// `next_addr` with privilege `privileged` (`nTRANS`).
///
/// The returned [`ArmInternalWork`] encodes orthogonal `fc = 6` (`I, priv`) or
/// `fc = 4` (`I, user`) and serializes across cuts via `top_state::Pod`.
///
/// # Errors
/// Returns [`Arm60Abort::AddressException`] if `next_addr >= ADDR26_LIMIT` in
/// 26-bit mode (`!pins.prog32` when `next_is_fetch`, or `!pins.data32`
/// otherwise).
pub const fn arm60_internal_work(
    cycles: u16,
    next_addr: u32,
    next_is_fetch: bool,
    privileged: bool,
    pins: Arm60Pins,
) -> Result<ArmInternalWork, Arm60Abort> {
    let checked_addr = if next_is_fetch {
        match pins.effective_fetch_addr(next_addr) {
            Ok(addr) => addr,
            Err(abort) => return Err(abort),
        }
    } else {
        match pins.effective_data_addr(next_addr) {
            Ok(addr) => addr,
            Err(abort) => return Err(abort),
        }
    };
    Ok(ArmInternalWork::new(cycles, checked_addr, privileged))
}

/// Progress made while advancing an [`ArmInternalWork`] burst up to a [`Limit`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Arm60InternalProgress {
    /// Nominal `I` cycles charged during this run.
    pub charged_cycles: u16,
    /// Total bus clocks returned by [`top_bus::Bus::charge`] during this run.
    pub elapsed_clocks: u64,
    /// Master edge after all charged cycles.
    pub now: u64,
    /// Whether the burst finished (`work.is_done()`).
    pub done: bool,
}

/// Advance a resumable [`ArmInternalWork`] burst against `bus` starting at
/// `now` within `limit`.
///
/// Stops cleanly as soon as the burst completes, `limit.steps` reaches zero,
/// `now >= limit.until`, or `now >= bus.until()`. Remaining cycles, broadcast
/// `next_addr`, and `privileged` stay in `work` for `top_state::Pod`
/// persistence across cuts.
#[must_use]
pub fn run_arm60_internal_work<B: top_bus::Bus>(
    work: &mut ArmInternalWork,
    bus: &mut B,
    mut now: u64,
    mut limit: Limit,
) -> Arm60InternalProgress {
    let mut charged_cycles: u16 = 0;
    let mut elapsed_clocks: u64 = 0;
    loop {
        match work.step(bus, now, limit) {
            ArmInternalStep::Done => {
                return Arm60InternalProgress {
                    charged_cycles,
                    elapsed_clocks,
                    now,
                    done: true,
                };
            }
            ArmInternalStep::Charged { clocks, remaining } => {
                charged_cycles = charged_cycles.saturating_add(1);
                let delta = u64::from(clocks);
                elapsed_clocks = elapsed_clocks.saturating_add(delta);
                now = now.saturating_add(delta);
                limit.steps = limit.steps.saturating_sub(1);
                if remaining == 0 {
                    return Arm60InternalProgress {
                        charged_cycles,
                        elapsed_clocks,
                        now,
                        done: true,
                    };
                }
            }
            ArmInternalStep::Stopped => {
                return Arm60InternalProgress {
                    charged_cycles,
                    elapsed_clocks,
                    now,
                    done: false,
                };
            }
        }
    }
}

/// Result of a failed or incomplete bridge transfer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arm60TransferError {
    Abort(Arm60Abort),
    Suspended(Suspension),
    /// Another request is still posted or granted.
    RequestChanged,
}

struct Outstanding {
    cycle: crate::Cycle,
    value: u32,
    privileged: bool,
    transfer: Transfer,
}

/// Drive ARM60 cycles on the 3DO clock grid. Use [`Self::transfer`] directly.
/// The boolean fault bit in [`crate::Bus`] cannot represent a suspension.
/// Keep this bridge alive until the posted or granted request retires.
/// Dropping it leaves the bus record live, and a replacement bridge starts
/// again at sequence zero. For independently scheduled phases
/// use [`arm60_issue_cycle`] and [`arm60_finish_cycle`] instead.
pub struct Arm60BusBridge<'a, B: top_bus::Bus> {
    bus: &'a mut B,
    master: MasterId,
    pins: Arm60Pins,
    privileged: bool,
    edge: u64,
    next_seq: u32,
    last_abort: Option<Arm60Abort>,
    outstanding: Option<Outstanding>,
}

impl<'a, B: top_bus::Bus> Arm60BusBridge<'a, B> {
    /// Construct a bridge bound to `bus` at initial 3DO edge `edge`.
    #[must_use]
    pub fn new(
        bus: &'a mut B,
        master: MasterId,
        pins: Arm60Pins,
        privileged: bool,
        edge: u64,
    ) -> Self {
        Self {
            bus,
            master,
            pins,
            privileged,
            edge,
            next_seq: 0,
            last_abort: None,
            outstanding: None,
        }
    }

    /// Let the scheduler advance other masters or move the horizon before
    /// retrying. It must preserve this master's outstanding transaction.
    pub fn bus_mut(&mut self) -> &mut B {
        self.bus
    }

    /// Static ARM60 configuration pins held by this bridge.
    #[must_use]
    pub fn pins(&self) -> Arm60Pins {
        self.pins
    }

    /// Current `nTRANS` privilege state driven on bus requests.
    #[must_use]
    pub fn privileged(&self) -> bool {
        self.privileged
    }

    /// Update the `nTRANS` privilege state for subsequent cycles.
    /// Retries require the privilege of the original request. A change yields
    /// [`Arm60TransferError::RequestChanged`] until that privilege is restored.
    pub fn set_privileged(&mut self, privileged: bool) {
        self.privileged = privileged;
    }

    /// Current master edge on the 3DO clock grid.
    #[must_use]
    pub fn edge(&self) -> u64 {
        self.edge
    }

    /// Current master timestamp as a `Time::tdo` value.
    #[must_use]
    pub fn request_time(&self) -> Time {
        Time::tdo(self.edge)
    }

    /// Abort recorded by the most recent [`Self::transfer`] call, if any.
    /// Success, suspension and request mismatch all clear an earlier abort.
    #[must_use]
    pub fn last_abort(&self) -> Option<Arm60Abort> {
        self.last_abort
    }

    /// Advance a multi-cycle [`ArmInternalWork`] burst from the bridge's
    /// current edge and update [`Self::edge`].
    ///
    /// # Errors
    /// Returns [`Arm60TransferError::RequestChanged`] while a transfer is outstanding.
    pub fn run_internal(
        &mut self,
        work: &mut ArmInternalWork,
        limit: Limit,
    ) -> Result<Arm60InternalProgress, Arm60TransferError> {
        if self.outstanding.is_some() {
            return Err(Arm60TransferError::RequestChanged);
        }
        let progress = run_arm60_internal_work(work, self.bus, self.edge, limit);
        self.edge = progress.now;
        Ok(progress)
    }

    /// Execute one cycle. Retry a posted or pending transfer with the same
    /// cycle, value and privilege. A horizon stop issued and charged nothing.
    ///
    /// # Errors
    /// Returns an abort on address exception, unsupported halfword or retired
    /// bus fault, a suspension on a scheduling stop, or a request mismatch
    /// if the caller changes an outstanding cycle.
    pub fn transfer(&mut self, cycle: crate::Cycle, value: u32) -> Result<u32, Arm60TransferError> {
        let result = self.try_transfer(cycle, value);
        self.last_abort = match result {
            Err(Arm60TransferError::Abort(abort)) => Some(abort),
            _ => None,
        };
        result
    }

    fn try_transfer(&mut self, cycle: crate::Cycle, value: u32) -> Result<u32, Arm60TransferError> {
        use Arm60TransferError::{Abort, RequestChanged, Suspended};
        let privileged = self.privileged;
        let result = if let Some(old) = self.outstanding.take() {
            if (cycle, value, privileged) != (old.cycle, old.value, old.privileged) {
                self.outstanding = Some(old);
                return Err(RequestChanged);
            }
            old.transfer.resume(self.bus)
        } else {
            if cycle.kind == crate::Kind::I {
                // A stopped single cycle has no partial charge to retain.
                let mut work =
                    arm60_internal_work(1, cycle.address, cycle.fetch, privileged, self.pins)
                        .map_err(Abort)?;
                let progress = self.run_internal(
                    &mut work,
                    Limit {
                        until: self.bus.until(),
                        steps: 1,
                    },
                )?;
                return if progress.done {
                    Ok(0)
                } else {
                    Err(Suspended(Suspension::HorizonReached))
                };
            }
            let addr = if cycle.fetch {
                self.pins.effective_fetch_addr(cycle.address)
            } else {
                self.pins.effective_data_addr(cycle.address)
            }
            .map_err(Abort)?;
            let width = Arm60Width::from_arm_size(cycle.size)
                .ok_or_else(|| Abort(abort_for_cycle(cycle.fetch)))?;
            let req = arm60_cycle_req(
                self.master,
                self.next_seq,
                arm60_cycle_kind(cycle),
                addr,
                width,
                value,
                self.request_time(),
                arm60_meta(cycle.kind, privileged),
            );
            let result = Transfer::start(self.bus, req);
            if !matches!(
                result,
                Err(SyncError::Suspended(Suspension::HorizonReached, _))
            ) {
                self.next_seq = self.next_seq.wrapping_add(1);
            }
            result
        };
        match result {
            Ok(done) => {
                self.edge = done.end;
                Ok(done.data)
            }
            Err(SyncError::BusFault(done)) => {
                self.edge = done.end;
                Err(Abort(abort_for_cycle(cycle.fetch)))
            }
            Err(SyncError::Suspended(reason, transfer)) => {
                if reason != Suspension::HorizonReached {
                    self.outstanding = Some(Outstanding {
                        cycle,
                        value,
                        privileged,
                        transfer,
                    });
                }
                Err(Suspended(reason))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Arm60TransferError::{Abort, RequestChanged, Suspended};
    use top_bus::arm::{
        ArmCycleKind, ArmEndian, ArmInternalWork, ArmMeta, bus_write_word, extract_read,
        merge_lanes,
    };
    use top_bus::sync::Suspension;
    use top_bus::{
        Access, Bus as TopBus, Cycle as TopCycle, CycleKind, CycleReq, CycleStatus, Finish, Limit,
        MasterId, SampleAt, Size as TopSize, Timing,
    };
    use top_state::{Pod, Put};
    use top_time::Time;

    use super::{
        ADDR26_LIMIT, Arm60Abort, Arm60BusBridge, Arm60BusOutcome, Arm60Pins, Arm60Width,
        arm60_cycle_kind, arm60_cycle_req, arm60_finish_cycle, arm60_internal_work,
        arm60_issue_cycle, arm60_lanes, arm60_meta, classify_fault, finish_read,
        rotate_unaligned_word, run_arm60_internal_work,
    };
    use crate::{Bus as ArmBus, Cycle as ArmCycle, Dir, Kind, Size as ArmSize};

    struct SliceWriter<'a> {
        bytes: &'a mut [u8],
        written: usize,
    }

    impl Put for SliceWriter<'_> {
        fn put(&mut self, bytes: &[u8]) {
            let end = self.written + bytes.len();
            self.bytes[self.written..end].copy_from_slice(bytes);
            self.written = end;
        }
    }

    #[test]
    fn big_endian_and_little_endian_lanes_cover_every_width_and_alignment() {
        let be_pins = Arm60Pins::TDO_RETAIL;
        let le_pins = Arm60Pins {
            big_endian: false,
            ..Arm60Pins::TDO_RETAIL
        };
        assert_eq!(be_pins.endian(), ArmEndian::Big);
        assert_eq!(le_pins.endian(), ArmEndian::Little);

        for (offset, (expected_be, expected_le)) in [(0x8, 0x1), (0x4, 0x2), (0x2, 0x4), (0x1, 0x8)]
            .into_iter()
            .enumerate()
        {
            let addr = 0x0010_2000 + u32::try_from(offset).unwrap();
            assert_eq!(arm60_lanes(Arm60Width::Byte, addr, be_pins), expected_be);
            assert_eq!(arm60_lanes(Arm60Width::Byte, addr, le_pins), expected_le);
            assert_eq!(arm60_lanes(Arm60Width::Word, addr, be_pins), 0xF);
            assert_eq!(arm60_lanes(Arm60Width::Word, addr, le_pins), 0xF);

            let byte_req = arm60_cycle_req(
                0,
                0,
                CycleKind::Read,
                addr,
                Arm60Width::Byte,
                0,
                Time::tdo(0),
                arm60_meta(Kind::N, true),
            );
            assert_eq!(byte_req.lanes_be(), expected_be);
            assert_eq!(byte_req.lanes_le(), expected_le);

            let half_req = CycleReq {
                kind: CycleKind::Read,
                addr,
                size: TopSize::Word,
                ..CycleReq::default()
            };
            let expected_half_be = if offset < 2 { 0xC } else { 0x3 };
            let expected_half_le = if offset < 2 { 0x3 } else { 0xC };
            assert_eq!(half_req.lanes_be(), expected_half_be);
            assert_eq!(half_req.lanes_le(), expected_half_le);

            for size in [TopSize::Byte, TopSize::Word, TopSize::Long] {
                let pin_req = CycleReq {
                    kind: CycleKind::Pin,
                    addr,
                    size,
                    ..CycleReq::default()
                };
                assert_eq!(pin_req.lanes_be(), 0);
                assert_eq!(pin_req.lanes_le(), 0);
            }
        }
    }

    #[test]
    fn slowbus_nvram_lane_zero_and_byte_routing_match_be_contract() {
        let be = Arm60Pins::TDO_RETAIL;
        let le = Arm60Pins {
            big_endian: false,
            ..Arm60Pins::TDO_RETAIL
        };

        // SlowBus / NVRAM sits on D[7:0] (lane 0), addressed at A[1:0] == 11 in BE.
        let nvram_addr = 0x0310_0003;
        let nvram_lanes = arm60_lanes(Arm60Width::Byte, nvram_addr, be);
        assert_eq!(nvram_lanes, 0x1);
        assert_eq!(
            extract_read(0x1122_33A5, TopSize::Byte, nvram_addr, ArmEndian::Big),
            0xA5
        );
        assert_eq!(
            finish_read(0x0000_00A5, Arm60Width::Byte, nvram_addr, be, false),
            0xA5
        );
        let replicated = bus_write_word(Arm60Width::Byte.to_bus_size(), 0x5A);
        assert_eq!(replicated, 0x5A5A_5A5A);
        assert_eq!(
            merge_lanes(0x1122_3344, replicated, nvram_lanes),
            0x1122_335A
        );

        // Full BE vs LE byte extraction and write merge across all four offsets.
        let beat = 0x1122_3344;
        let be_bytes = [0x11, 0x22, 0x33, 0x44];
        let le_bytes = [0x44, 0x33, 0x22, 0x11];
        let be_merged = [0x5A22_3344, 0x115A_3344, 0x1122_5A44, 0x1122_335A];
        for offset in 0..4_u32 {
            let addr = 0x0000_4000 + offset;
            let idx = usize::try_from(offset).unwrap();
            assert_eq!(
                finish_read(beat, Arm60Width::Byte, addr, be, true),
                be_bytes[idx]
            );
            assert_eq!(
                finish_read(beat, Arm60Width::Byte, addr, le, true),
                le_bytes[idx]
            );
            let lanes = arm60_lanes(Arm60Width::Byte, addr, be);
            assert_eq!(merge_lanes(beat, replicated, lanes), be_merged[idx]);
        }
    }

    #[test]
    fn unaligned_word_rotation_matches_note_11_and_non_rotated_paths_stay_intact() {
        let pins = Arm60Pins::TDO_RETAIL;
        // [B0, B1, B2, B3] = [0x11, 0x22, 0x33, 0x44].
        let word = 0x1122_3344;
        let expected_ldr = [
            0x1122_3344, // A[1:0] = 00 -> [B0, B1, B2, B3]
            0x4411_2233, // A[1:0] = 01 -> [B3, B0, B1, B2]
            0x3344_1122, // A[1:0] = 10 -> [B2, B3, B0, B1]
            0x2233_4411, // A[1:0] = 11 -> [B1, B2, B3, B0]
        ];

        for offset in 0..4_u32 {
            let addr = 0x0008_0000 + offset;
            let idx = usize::try_from(offset).unwrap();
            assert_eq!(rotate_unaligned_word(word, addr), expected_ldr[idx]);
            assert_eq!(
                finish_read(word, Arm60Width::Word, addr, pins, true),
                expected_ldr[idx]
            );
            // LDM / fetch do not rotate.
            assert_eq!(finish_read(word, Arm60Width::Word, addr, pins, false), word);
            // STR / STM do not rotate and enable all four lanes.
            let write_beat = bus_write_word(Arm60Width::Word.to_bus_size(), word);
            assert_eq!(write_beat, word);
            assert_eq!(
                merge_lanes(
                    0xAABB_CCDD,
                    write_beat,
                    arm60_lanes(Arm60Width::Word, addr, pins)
                ),
                word
            );
        }
    }

    #[test]
    fn pins_strapping_and_26bit_address_exception_boundaries() {
        let retail = Arm60Pins::TDO_RETAIL;
        assert_eq!(
            retail,
            Arm60Pins {
                big_endian: true,
                prog32: true,
                data32: true,
                late_abort: true,
            }
        );
        assert_eq!(ADDR26_LIMIT, 0x0400_0000);
        assert_eq!(Arm60Abort::PrefetchAbort.vector(), 0x0000_000C);
        assert_eq!(Arm60Abort::DataAbort.vector(), 0x0000_0010);
        assert_eq!(Arm60Abort::AddressException.vector(), 0x0000_0014);

        for addr in [0x03FF_FFFC, 0x03FF_FFFF, 0x0400_0000, 0xFFFF_FFFC] {
            assert_eq!(retail.effective_fetch_addr(addr), Ok(addr));
            assert_eq!(retail.effective_data_addr(addr), Ok(addr));
        }

        let prog26 = Arm60Pins {
            prog32: false,
            ..retail
        };
        assert_eq!(prog26.effective_fetch_addr(0x03FF_FFFC), Ok(0x03FF_FFFC));
        assert_eq!(prog26.effective_fetch_addr(0x03FF_FFFF), Ok(0x03FF_FFFF));
        assert_eq!(
            prog26.effective_fetch_addr(0x0400_0000),
            Err(Arm60Abort::AddressException)
        );
        assert_eq!(prog26.effective_data_addr(0x0400_0000), Ok(0x0400_0000));

        let data26 = Arm60Pins {
            data32: false,
            ..retail
        };
        assert_eq!(data26.effective_fetch_addr(0x0400_0000), Ok(0x0400_0000));
        assert_eq!(data26.effective_data_addr(0x03FF_FFFC), Ok(0x03FF_FFFC));
        assert_eq!(data26.effective_data_addr(0x03FF_FFFF), Ok(0x03FF_FFFF));
        assert_eq!(
            data26.effective_data_addr(0x0400_0000),
            Err(Arm60Abort::AddressException)
        );

        let both26 = Arm60Pins {
            prog32: false,
            data32: false,
            ..retail
        };
        assert_eq!(
            both26.effective_fetch_addr(0x0400_0000),
            Err(Arm60Abort::AddressException)
        );
        assert_eq!(
            both26.effective_data_addr(0x0400_0000),
            Err(Arm60Abort::AddressException)
        );
    }

    #[test]
    fn arm60_width_never_emits_halfword_size() {
        assert_eq!(Arm60Width::from_nbw(false), Arm60Width::Byte);
        assert_eq!(Arm60Width::from_nbw(true), Arm60Width::Word);
        assert!(!Arm60Width::Byte.to_nbw());
        assert!(Arm60Width::Word.to_nbw());
        assert_eq!(Arm60Width::Byte.to_bus_size(), TopSize::Byte);
        assert_eq!(Arm60Width::Word.to_bus_size(), TopSize::Long);
        assert_eq!(Arm60Width::Byte.to_arm_size(), ArmSize::Byte);
        assert_eq!(Arm60Width::Word.to_arm_size(), ArmSize::Word);
        assert_eq!(
            Arm60Width::from_arm_size(ArmSize::Byte),
            Some(Arm60Width::Byte)
        );
        assert_eq!(Arm60Width::from_arm_size(ArmSize::Half), None);
        assert_eq!(
            Arm60Width::from_arm_size(ArmSize::Word),
            Some(Arm60Width::Word)
        );

        for nbw in [false, true] {
            let width = Arm60Width::from_nbw(nbw);
            assert_ne!(width.to_bus_size(), TopSize::Word);
            assert_ne!(width.to_arm_size(), ArmSize::Half);
            let req = arm60_cycle_req(
                1,
                9,
                CycleKind::Write,
                0x0310_0003,
                width,
                0xDEAD_BEEF,
                Time::tdo(42),
                arm60_meta(Kind::S, true),
            );
            assert_ne!(req.size, TopSize::Word);
            assert_eq!(req.addr, 0x0310_0003);
            assert_eq!(req.request, Time::tdo(42));
            assert_eq!(req.fc, 3);
        }

        // Verify all six orthogonal fc codes and that 5/7 are never produced.
        let expected_fc = [
            (Kind::N, false, 0),
            (Kind::S, false, 1),
            (Kind::N, true, 2),
            (Kind::S, true, 3),
            (Kind::I, false, 4),
            (Kind::I, true, 6),
        ];
        for (kind, privileged, fc) in expected_fc {
            let meta = arm60_meta(kind, privileged);
            assert_eq!(meta.to_fc(), fc);
            assert_eq!(ArmMeta::from_fc(fc), Some(meta));
        }
        assert_eq!(ArmMeta::from_fc(5), None);
        assert_eq!(ArmMeta::from_fc(7), None);
    }

    #[derive(Clone, Copy)]
    struct DefaultArmBus(u32);

    impl ArmBus for DefaultArmBus {
        fn cycle(&mut self, _: ArmCycle, _: u32) -> u32 {
            self.0
        }
    }

    fn call_arm_bus<B: ArmBus>(mut bus: B, cycle: ArmCycle, value: u32) -> (u32, bool) {
        bus.cycle_checked(cycle, value)
    }

    #[derive(Clone, Copy)]
    enum MockMode {
        Inline,
        DeferredOnce,
        Posted,
    }

    struct MockTopBus {
        mode: MockMode,
        status: CycleStatus,
        read_data: u32,
        until: u64,
        charges: u32,
        last_req: Option<CycleReq>,
        pending_finish: Option<(MasterId, u32, u64)>,
        finish_pending_once: bool,
    }

    impl MockTopBus {
        fn new(mode: MockMode, status: CycleStatus, read_data: u32) -> Self {
            Self {
                mode,
                status,
                read_data,
                until: 1000,
                charges: 0,
                last_req: None,
                pending_finish: None,
                finish_pending_once: false,
            }
        }
    }

    impl TopBus for MockTopBus {
        fn cycle(&mut self, req: &CycleReq) -> Access {
            self.last_req = Some(*req);
            let end = req.request.edge + 5;
            match self.mode {
                MockMode::Inline => Access::Done(TopCycle {
                    grant: req.request.edge,
                    sample: SampleAt::None,
                    effect: req.request.edge + 2,
                    end,
                    data: self.read_data,
                    status: self.status,
                }),
                MockMode::DeferredOnce => {
                    self.pending_finish = Some((req.master, req.seq, end));
                    Access::Granted(Timing {
                        grant: req.request.edge,
                        sample: SampleAt::None,
                        effect: Some(req.request.edge + 2),
                        end: Some(end),
                    })
                }
                MockMode::Posted => Access::Posted,
            }
        }

        fn finish(&mut self, master: MasterId, seq: u32) -> Finish {
            if self.finish_pending_once {
                self.finish_pending_once = false;
                return Finish::Pending;
            }
            match self.pending_finish {
                Some((m, s, end)) if m == master && s == seq => {
                    self.pending_finish = None;
                    Finish::Done(TopCycle {
                        grant: end - 5,
                        sample: SampleAt::None,
                        effect: end - 3,
                        end,
                        data: self.read_data,
                        status: self.status,
                    })
                }
                Some(_) | None => Finish::Pending,
            }
        }

        fn abandon(&mut self, _: MasterId, at: u64) -> u64 {
            at
        }

        fn dismiss(&mut self, _: MasterId, _: u64) {}

        fn granted(&self, master: MasterId, seq: u32) -> bool {
            matches!(self.pending_finish, Some((m, s, _)) if m == master && s == seq)
        }

        fn until(&self) -> u64 {
            self.until
        }

        fn charge(&mut self, nominal: u16) -> u32 {
            assert_eq!(nominal, 1);
            self.charges += 1;
            2 + (self.charges % 2)
        }
    }

    #[test]
    fn fault_classification_and_checked_bus_forwarding() {
        assert_eq!(
            classify_fault(true, CycleStatus::BusError),
            Some(Arm60Abort::PrefetchAbort)
        );
        assert_eq!(
            classify_fault(false, CycleStatus::BusError),
            Some(Arm60Abort::DataAbort)
        );
        assert_eq!(classify_fault(true, CycleStatus::Ok), None);
        assert_eq!(classify_fault(false, CycleStatus::Ok), None);
        assert_eq!(classify_fault(true, CycleStatus::OpenBus), None);
        assert_eq!(classify_fault(false, CycleStatus::OpenBus), None);

        let data_cycle = ArmCycle {
            kind: Kind::N,
            address: 0x0000_1002,
            size: ArmSize::Word,
            dir: Dir::Read,
            fetch: false,
            lock: false,
        };

        // Default cycle_checked returns (val, false) both directly and via &mut B.
        let mut plain = DefaultArmBus(0xCAFE_BABE);
        assert_eq!(plain.cycle_checked(data_cycle, 0), (0xCAFE_BABE, false));
        assert_eq!(
            call_arm_bus(&mut plain, data_cycle, 0),
            (0xCAFE_BABE, false)
        );

        // A retired data abort advances the edge for the next request.
        let mut bwacc_bus = MockTopBus::new(MockMode::Inline, CycleStatus::BusError, 0x1122_3344);
        let mut bridge = Arm60BusBridge::new(&mut bwacc_bus, 0, Arm60Pins::TDO_RETAIL, true, 10);
        assert_eq!(bridge.pins(), Arm60Pins::TDO_RETAIL);
        assert!(bridge.privileged());
        assert_eq!(
            bridge.transfer(data_cycle, 0),
            Err(Abort(Arm60Abort::DataAbort))
        );
        assert_eq!(bridge.last_abort(), Some(Arm60Abort::DataAbort));
        assert_eq!(bridge.edge(), 15);
        assert_eq!(
            bridge.transfer(data_cycle, 0),
            Err(Abort(Arm60Abort::DataAbort))
        );
        let last = bwacc_bus.last_req.unwrap();
        assert_eq!(last.addr, 0x0000_1002);
        assert_eq!(last.size, TopSize::Long);
        assert_eq!(last.request, Time::tdo(15));
        assert_eq!(last.fc, 2);
    }

    #[test]
    fn bus_bridge_handles_prefetch_abort_open_bus_swp_and_resumable_helpers() {
        let data_cycle = ArmCycle {
            kind: Kind::N,
            address: 0x0000_1002,
            size: ArmSize::Word,
            dir: Dir::Read,
            fetch: false,
            lock: false,
        };
        let fetch_cycle = ArmCycle {
            kind: Kind::S,
            address: 0x0000_0004,
            size: ArmSize::Word,
            dir: Dir::Read,
            fetch: true,
            lock: false,
        };

        // Deferred Granted -> Finish::Done Prefetch Abort.
        let mut fetch_fault_bus = MockTopBus::new(MockMode::DeferredOnce, CycleStatus::BusError, 0);
        let mut fetch_bridge =
            Arm60BusBridge::new(&mut fetch_fault_bus, 1, Arm60Pins::TDO_RETAIL, true, 20);
        fetch_bridge.set_privileged(false);
        assert!(!fetch_bridge.privileged());
        assert_eq!(
            fetch_bridge.transfer(fetch_cycle, 0),
            Err(Abort(Arm60Abort::PrefetchAbort))
        );
        assert_eq!(fetch_bridge.last_abort(), Some(Arm60Abort::PrefetchAbort));
        assert_eq!(fetch_bridge.request_time(), Time::tdo(25));
        assert_eq!(fetch_fault_bus.last_req.unwrap().kind, CycleKind::Fetch);
        assert_eq!(fetch_fault_bus.last_req.unwrap().fc, 1);

        // OpenBus succeeds and SWP maps lock onto RmwRead / RmwWrite.
        let mut ok_bus = MockTopBus::new(MockMode::DeferredOnce, CycleStatus::OpenBus, 0x1122_3344);
        let mut ok_bridge = Arm60BusBridge::new(&mut ok_bus, 0, Arm60Pins::TDO_RETAIL, true, 0);
        let swp_read = ArmCycle {
            lock: true,
            ..data_cycle
        };
        let swp_write = ArmCycle {
            dir: Dir::Write,
            lock: true,
            ..data_cycle
        };
        assert_eq!(arm60_cycle_kind(swp_read), CycleKind::RmwRead);
        assert_eq!(arm60_cycle_kind(swp_write), CycleKind::RmwWrite);
        assert_eq!(ok_bridge.transfer(swp_read, 0), Ok(0x1122_3344));
        assert_eq!(ok_bridge.last_abort(), None);
        assert_eq!(ok_bridge.transfer(swp_write, 0x5566_7788), Ok(0x1122_3344));
        assert_eq!(ok_bus.last_req.unwrap().kind, CycleKind::RmwWrite);

        // Unsupported 16-bit Half transfer is rejected without touching top-bus.
        let mut half_bus = MockTopBus::new(MockMode::Inline, CycleStatus::Ok, 0);
        let mut half_bridge = Arm60BusBridge::new(&mut half_bus, 0, Arm60Pins::TDO_RETAIL, true, 0);
        let half_cycle = ArmCycle {
            size: ArmSize::Half,
            ..data_cycle
        };
        assert_eq!(
            half_bridge.transfer(half_cycle, 0),
            Err(Abort(Arm60Abort::DataAbort))
        );
        assert!(half_bus.last_req.is_none());
    }

    #[test]
    fn bridge_retries_without_issuing_or_charging_twice() {
        let cycle = ArmCycle {
            kind: Kind::N,
            address: 0,
            size: ArmSize::Word,
            dir: Dir::Read,
            fetch: false,
            lock: false,
        };
        let mut bus = MockTopBus::new(MockMode::Inline, CycleStatus::BusError, 7);
        let mut bridge = Arm60BusBridge::new(&mut bus, 0, Arm60Pins::TDO_RETAIL, true, 0);
        assert_eq!(bridge.transfer(cycle, 0), Err(Abort(Arm60Abort::DataAbort)));
        bridge.bus_mut().until = 5;
        assert_eq!(
            bridge.transfer(cycle, 0),
            Err(Suspended(Suspension::HorizonReached))
        );
        assert_eq!(bridge.last_abort(), None);
        assert_eq!(bridge.next_seq, 1);
        assert_eq!(bridge.bus.last_req.unwrap().seq, 0);
        let internal = ArmCycle {
            kind: Kind::I,
            ..cycle
        };
        assert_eq!(
            bridge.transfer(internal, 0),
            Err(Suspended(Suspension::HorizonReached))
        );
        assert_eq!(bridge.bus.charges, 0);
        bridge.bus_mut().until = 100;
        assert_eq!(bridge.transfer(internal, 0), Ok(0));
        assert_eq!(bridge.bus.charges, 1);
        bridge.bus.mode = MockMode::Posted;
        assert_eq!(
            bridge.transfer(cycle, 0),
            Err(Suspended(Suspension::Posted))
        );
        let req = bridge.bus.last_req;
        assert_eq!(req.unwrap().seq, 1);
        assert_eq!(bridge.transfer(internal, 0), Err(RequestChanged));
        bridge.bus.mode = MockMode::DeferredOnce;
        bridge.bus.finish_pending_once = true;
        assert_eq!(
            bridge.transfer(cycle, 0),
            Err(Suspended(Suspension::Pending))
        );
        assert_eq!(bridge.bus.last_req, req);
        assert_eq!(bridge.edge(), 8);
        bridge.bus.last_req = None;
        bridge.bus_mut().until = 8;
        assert_eq!(bridge.transfer(cycle, 0), Err(Abort(Arm60Abort::DataAbort)));
        assert_eq!(bridge.edge(), 13);
        assert_eq!(bridge.next_seq, 2);
        assert!(bridge.bus.last_req.is_none());
    }

    #[test]
    fn resumable_issue_and_finish_helpers_preserve_pending_and_bus_errors() {
        let req = arm60_cycle_req(
            2,
            7,
            CycleKind::Read,
            0x0000_2003,
            Arm60Width::Byte,
            0,
            Time::tdo(30),
            arm60_meta(Kind::N, true),
        );

        let mut posted_bus = MockTopBus::new(MockMode::Posted, CycleStatus::Ok, 0);
        assert_eq!(
            arm60_issue_cycle(&mut posted_bus, &req, false),
            Ok(Arm60BusOutcome::Pending)
        );

        let mut deferred_bus = MockTopBus::new(MockMode::DeferredOnce, CycleStatus::Ok, 0xAB);
        deferred_bus.finish_pending_once = true;
        assert!(matches!(
            arm60_issue_cycle(&mut deferred_bus, &req, false),
            Ok(Arm60BusOutcome::Granted(_))
        ));
        assert!(deferred_bus.granted(2, 7));
        assert_eq!(arm60_finish_cycle(&mut deferred_bus, 2, 7, false), Ok(None));
        let retired = arm60_finish_cycle(&mut deferred_bus, 2, 7, false)
            .unwrap()
            .unwrap();
        assert_eq!(retired.data, 0xAB);

        let mut inline_err_bus = MockTopBus::new(MockMode::Inline, CycleStatus::BusError, 0);
        assert_eq!(
            arm60_issue_cycle(&mut inline_err_bus, &req, false),
            Err(Arm60Abort::DataAbort)
        );
        let mut deferred_err_bus =
            MockTopBus::new(MockMode::DeferredOnce, CycleStatus::BusError, 0);
        assert!(matches!(
            arm60_issue_cycle(&mut deferred_err_bus, &req, true),
            Ok(Arm60BusOutcome::Granted(_))
        ));
        assert_eq!(
            arm60_finish_cycle(&mut deferred_err_bus, 2, 7, true),
            Err(Arm60Abort::PrefetchAbort)
        );
    }

    fn roundtrip_internal_work(work: ArmInternalWork) -> [ArmInternalWork; 2] {
        let mut positional = [0_u8; ArmInternalWork::WIRE_LEN];
        let mut file = [0_u8; ArmInternalWork::FILE_LEN];
        work.put(&mut SliceWriter {
            bytes: &mut positional,
            written: 0,
        });
        work.put_file(&mut SliceWriter {
            bytes: &mut file,
            written: 0,
        });
        let mut from_positional = ArmInternalWork::default();
        let mut pos_in = positional.as_slice();
        from_positional.get(&mut pos_in).unwrap();
        assert!(pos_in.is_empty());
        let mut from_file = ArmInternalWork::default();
        let mut file_in = file.as_slice();
        from_file.get_file(&mut file_in).unwrap();
        assert!(file_in.is_empty());
        [from_positional, from_file]
    }

    #[test]
    fn resumed_internal_work_on_tdo_request_matches_uninterrupted_run() {
        let pins = Arm60Pins::TDO_RETAIL;
        let next_addr = 0x0004_1234;
        let start = arm60_internal_work(5, next_addr, true, true, pins).unwrap();
        assert_eq!(start.meta().to_fc(), 6);
        let budget = Limit {
            until: 200,
            steps: 10,
        };

        // Uninterrupted baseline run followed by its broadcast big-endian S fetch.
        let mut baseline_bus = MockTopBus::new(MockMode::Inline, CycleStatus::Ok, 0xE1A0_0000);
        let mut uninterrupted = start;
        let baseline = run_arm60_internal_work(&mut uninterrupted, &mut baseline_bus, 10, budget);
        assert!(baseline.done);
        assert_eq!(baseline.charged_cycles, 5);
        assert_eq!(uninterrupted.remaining(), 0);
        let baseline_req = arm60_cycle_req(
            0,
            1,
            CycleKind::Fetch,
            uninterrupted.next_addr(),
            Arm60Width::Word,
            0,
            Time::tdo(baseline.now),
            arm60_meta(Kind::S, uninterrupted.privileged()),
        );
        assert_eq!(baseline_req.lanes_be(), 0xF);
        assert_eq!(baseline_req.fc, 3);

        // Split after 2 cycles, round-trip through Pod positional and file formats, then resume.
        let mut split_bus = MockTopBus::new(MockMode::Inline, CycleStatus::Ok, 0xE1A0_0000);
        let mut work = start;
        let first_half = run_arm60_internal_work(
            &mut work,
            &mut split_bus,
            10,
            Limit {
                until: 200,
                steps: 2,
            },
        );
        assert!(!first_half.done);
        assert_eq!(first_half.charged_cycles, 2);
        assert_eq!(work.remaining(), 3);

        for mut restored in roundtrip_internal_work(work) {
            assert_eq!(restored, work);
            assert_eq!(restored.remaining(), 3);
            assert_eq!(restored.next_addr(), next_addr);
            assert!(restored.privileged());
            assert_eq!(restored.meta().to_fc(), 6);

            let mut resumed_bus = MockTopBus::new(MockMode::Inline, CycleStatus::Ok, 0xE1A0_0000);
            resumed_bus.charges = split_bus.charges;
            let second_half =
                run_arm60_internal_work(&mut restored, &mut resumed_bus, first_half.now, budget);
            assert!(second_half.done);
            assert_eq!(second_half.charged_cycles, 3);
            assert_eq!(restored.remaining(), 0);
            assert_eq!(restored, uninterrupted);
            assert_eq!(resumed_bus.charges, baseline_bus.charges);
            assert_eq!(second_half.now, baseline.now);

            let resumed_req = arm60_cycle_req(
                0,
                1,
                CycleKind::Fetch,
                restored.next_addr(),
                Arm60Width::Word,
                0,
                Time::tdo(second_half.now),
                arm60_meta(Kind::S, restored.privileged()),
            );
            assert_eq!(resumed_req, baseline_req);
        }
    }

    #[test]
    fn internal_work_user_encoding_bridge_i_cycle_and_26bit_check() {
        let pins = Arm60Pins::TDO_RETAIL;
        let next_addr = 0x0004_1234;

        let user_work = arm60_internal_work(2, next_addr, true, false, pins).unwrap();
        assert_eq!(
            user_work.meta(),
            ArmMeta {
                cycle: ArmCycleKind::Internal,
                privileged: false,
            }
        );
        assert_eq!(user_work.meta().to_fc(), 4);

        let mut i_bus = MockTopBus::new(MockMode::Inline, CycleStatus::Ok, 0);
        let mut bridge = Arm60BusBridge::new(&mut i_bus, 0, pins, true, 10);
        let i_cycle = ArmCycle {
            kind: Kind::I,
            address: next_addr,
            size: ArmSize::Word,
            dir: Dir::Read,
            fetch: true,
            lock: false,
        };
        assert_eq!(bridge.transfer(i_cycle, 0), Ok(0));
        assert_eq!(bridge.edge(), 13);
        assert_eq!(i_bus.charges, 1);

        let prog26 = Arm60Pins {
            prog32: false,
            ..pins
        };
        assert_eq!(
            arm60_internal_work(1, 0x0400_0000, true, true, prog26),
            Err(Arm60Abort::AddressException)
        );
        let mut bus26 = MockTopBus::new(MockMode::Inline, CycleStatus::Ok, 0);
        let mut bridge26 = Arm60BusBridge::new(&mut bus26, 0, prog26, true, 0);
        let bad_fetch = ArmCycle {
            kind: Kind::N,
            address: 0x0400_0000,
            size: ArmSize::Word,
            dir: Dir::Read,
            fetch: true,
            lock: false,
        };
        assert_eq!(
            bridge26.transfer(bad_fetch, 0),
            Err(Abort(Arm60Abort::AddressException))
        );
        assert_eq!(bridge26.last_abort(), Some(Arm60Abort::AddressException));
        assert!(bus26.last_req.is_none());
    }
}
