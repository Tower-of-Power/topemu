// SPDX-License-Identifier: MPL-2.0
//! The C7010 chess module in the cartridge slot (note 10 of the crate
//! header): its NSC800 processor (`top-z80`), 8 KiB ROM, 2 KiB static RAM,
//! communication latches, rational crystal clock and saved state.

use alloc::boxed::Box;
use core::num::NonZeroU32;

use top_bus::{
    Access, AsyncIn, Bus, Cycle, CycleKind, CycleReq, CycleStatus, Finish, Limit, Master,
    RecordPhase, SampleAt, Stop, Timing, Transaction,
};
use top_odyssey2::chess::{
    CHESS_CLOCK_HZ, CHESS_RAM_BASE, CHESS_RAM_LEN, CHESS_RAM_MASK, CHESS_ROM_LEN, ChessBoard,
};
use top_state::{MemBlock, MemClass, MemId, Pod, StateError, Stateful};
use top_time::{DomainId, Odyssey2Timebase};
use top_z80::{Registers, Silicon, Z80, Z80Config, Z80Inputs, Z80State};

/// Master identifier of the chess module's NSC800 on its local bus.
const CHESS_MASTER: u8 = 0;

/// Due tick when no chess module is present.
pub(crate) const NEVER: u64 = u64::MAX;

/// Memory block identity for the module's 2 KiB static RAM.
const CHESS_RAM_ID: MemId = MemId {
    path: [3, 2, 2, 0],
    key: 1,
};

/// Processor configuration for the C7010's NSC800 (CMOS Z80-compatible,
/// uncontended local bus). `Silicon::Cmos` is chosen provisionally because
/// the NSC800 is CMOS; MAME's NSC800 shares Z80 flag behaviour and the
/// NSC800's extra interrupt lines are unused by the C7010 (U-4197).
pub(crate) const fn cpu_config() -> Z80Config {
    Z80Config {
        master: CHESS_MASTER,
        domain: DomainId::Odyssey2,
        period: NonZeroU32::MIN,
        silicon: Silicon::Cmos,
        private_ram_halt: false,
    }
}

/// Uncontended local Z80 M-cycle timing, matching the standard Z80 cycle
/// lengths (M1 fetch: 4T with effect at end-2 and sample at end-1; IACK:
/// 6T with effect at end-2 and sample at end-1; I/O: 4T; memory: 3T).
fn timing(req: &CycleReq) -> (Timing, u32) {
    let (length, tail) = match req.kind {
        CycleKind::Fetch => (4, 2),
        CycleKind::Iack => (6, 2),
        CycleKind::IoRead | CycleKind::IoWrite => (4, 0),
        _ => (3, 0),
    };
    let cost = length + u32::from(req.extra_clocks);
    let grant = req.request.edge;
    let end = grant.saturating_add(u64::from(cost));
    (
        Timing {
            grant,
            sample: SampleAt::At(end - 1),
            effect: Some(end - tail),
            end: Some(end),
        },
        cost,
    )
}

/// Checks that the local bus transaction matches the deterministic timing
/// schedule at `clock`, including a granted cycle cut short by `/RESET`.
fn valid_bus(record: &Transaction, cpu: &Z80State, now: u64, clock: u64) -> bool {
    if record.phase() == RecordPhase::Idle {
        return *record == Transaction::default();
    }
    let req = record.req();
    let (schedule, cost) = timing(req);
    let mut expected = Transaction::posted(*req);
    if !record.is_valid()
        || req.master != CHESS_MASTER
        || req.request.domain != DomainId::Odyssey2
        || req.request.edge >= clock
        || record.pending_effect().is_none_or(|at| at < clock)
        || !expected.grant(0, schedule, cost)
    {
        return false;
    }
    if record.is_abandoned() {
        // A cycle cut short by /RESET still ends on the bus, and the
        // processor cannot leave reset before that edge.
        cpu.in_reset()
            && record.phase() == RecordPhase::Granted
            && record.timing() == schedule
            && record.charged() == cost
            && record.timing().end == Some(now)
    } else {
        *record == expected
    }
}

struct Local<'a> {
    pending: &'a mut Transaction,
    until: u64,
}

impl Bus for Local<'_> {
    fn cycle(&mut self, req: &CycleReq) -> Access {
        if req.kind == CycleKind::Pin {
            let edge = req.request.edge;
            return Access::Done(Cycle {
                grant: edge,
                effect: edge,
                end: edge,
                sample: SampleAt::None,
                data: req.data,
                status: CycleStatus::Ok,
            });
        }
        let (schedule, cost) = timing(req);
        *self.pending = Transaction::posted(*req);
        let granted = self.pending.grant(0, schedule, cost);
        debug_assert!(granted, "fresh local transaction must grant");
        Access::Granted(schedule)
    }

    fn finish(&mut self, master: u8, seq: u32) -> Finish {
        if !self.pending.granted(master, seq) {
            return Finish::Pending;
        }
        self.pending.retire().map_or(Finish::Pending, Finish::Done)
    }

    fn abandon(&mut self, _: u8, at: u64) -> u64 {
        self.pending.abandon().unwrap_or(at).max(at)
    }

    fn dismiss(&mut self, _: u8, _: u64) {}

    fn granted(&self, master: u8, seq: u32) -> bool {
        self.pending.granted(master, seq)
    }

    fn until(&self) -> u64 {
        self.until
    }

    fn charge(&mut self, nominal: u16) -> u32 {
        u32::from(nominal.max(1))
    }
}

/// The chess module's board latches, local clock, pending bus cycle and reset
/// input line.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub(crate) struct ChessBoardScalars {
    #[id(1)]
    pub(crate) board: ChessBoard,
    /// Number of NSC800 T-state edges already stepped since power-on.
    #[id(2)]
    pub(crate) clock: u64,
    /// Outstanding local bus cycle, if any.
    #[id(3)]
    pub(crate) bus: Transaction,
    /// Asynchronous `/RESET` line driven by console port 1 bit 1.
    #[id(4)]
    pub(crate) reset: AsyncIn,
}

/// State of the chess module board and its NSC800 processor, saved as two
/// instances.
#[derive(Clone, Copy, Pod)]
pub(crate) struct ChessScalars {
    #[id(1)]
    pub(crate) board: ChessBoardScalars,
    #[id(2)]
    pub(crate) cpu: Z80State,
}

impl Default for ChessScalars {
    fn default() -> Self {
        Self::power_on()
    }
}

impl ChessScalars {
    pub(crate) fn power_on() -> Self {
        let cpu = Z80::new(cpu_config(), Registers::power_on(), 0);
        Self {
            board: ChessBoardScalars {
                board: ChessBoard::POWER_ON,
                clock: 0,
                bus: Transaction::default(),
                reset: AsyncIn::default(),
            },
            cpu: *cpu.state(),
        }
    }

    pub(crate) fn validate(&self) -> Result<(), StateError> {
        let clock = self.board.clock;
        self.board.board.validate()?;
        let pin = self.board.reset;
        let pin_ok = pin.level <= 1
            && self.board.board.reset_held() == (pin.level != 0)
            && pin.since <= clock
            && pin.released.is_none_or(|at| at >= pin.since && at <= clock)
            && (pin.level == 0 || pin.released.is_none())
            && (pin.edge_id == 0 || pin.level != 0 || pin.released.is_some())
            && (pin.edge_id != 0 || pin == AsyncIn::default());
        if !pin_ok {
            return Err(StateError::InvalidScalar);
        }
        Z80::validate(&self.cpu, &cpu_config())?;
        // A newly asserted reset line can arrive while a granted cycle or
        // internal operation has already scheduled a future sample.
        let check = |decided| Z80::validate_transaction(&self.cpu, &self.board.bus, decided);
        let now = match check(pin.edge_id) {
            Err(_) if pin.edge_id > 0 && clock <= pin.since.saturating_add(u64::from(u8::MAX)) => {
                check(pin.edge_id - 1)?
            }
            result => result?,
        };
        if !valid_bus(&self.board.bus, &self.cpu, now, clock)
            || now < clock
            || now > clock.saturating_add(u64::from(u8::MAX))
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }
}

impl core::fmt::Debug for ChessScalars {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("ChessScalars")
            .field("board", &self.board)
            .finish_non_exhaustive()
    }
}

impl PartialEq for ChessScalars {
    fn eq(&self, other: &Self) -> bool {
        self.board == other.board
            && top_state::scalar_hash([3, 2, 1, 0], Z80::CHUNK, &self.cpu)
                == top_state::scalar_hash([3, 2, 1, 0], Z80::CHUNK, &other.cpu)
    }
}

impl Eq for ChessScalars {}

/// The C7010 chess module in a running console.
pub(crate) struct Chess {
    rom: Box<[u8; CHESS_ROM_LEN]>,
    pub(crate) cpu: Z80,
    pub(crate) ram: MemBlock,
    pub(crate) board: ChessBoardScalars,
}

impl Chess {
    pub(crate) fn new(rom: Box<[u8; CHESS_ROM_LEN]>) -> Self {
        Self {
            rom,
            cpu: Z80::new(cpu_config(), Registers::power_on(), 0),
            ram: MemBlock::new(CHESS_RAM_ID, MemClass::Volatile, CHESS_RAM_LEN),
            board: ChessBoardScalars {
                board: ChessBoard::POWER_ON,
                clock: 0,
                bus: Transaction::default(),
                reset: AsyncIn::default(),
            },
        }
    }

    /// Snapshot both the board scalars and the processor state.
    pub(crate) fn scalars(&self) -> ChessScalars {
        let mut cpu = *self.cpu.state();
        self.cpu.save_scalars(&mut cpu);
        ChessScalars {
            board: self.board,
            cpu,
        }
    }

    /// Restore validated scalars into the module and processor.
    pub(crate) fn load_scalars(&mut self, scalars: &ChessScalars) {
        self.board = scalars.board;
        self.cpu.load_scalars(&scalars.cpu);
    }

    /// Updates the NSC800 `/RESET` line from console port 1.
    pub(crate) fn write_p1(&mut self, port1: u8) {
        let asserted = self.board.board.write_p1(port1);
        if asserted == (self.board.reset.level != 0) {
            return;
        }
        self.board.reset.level = u8::from(asserted);
        if asserted {
            self.board.reset.edge_id += 1;
            self.board.reset.since = self.board.clock;
            self.board.reset.released = None;
        } else {
            self.board.reset.released = Some(self.board.clock);
        }
    }

    /// Console `MOVX` read from the module.
    pub(crate) const fn read(&self, port1: u8, address: u8) -> Option<u8> {
        self.board.board.console_read(port1, address)
    }

    /// Console `MOVX` write to the module.
    pub(crate) const fn write(&mut self, port1: u8, address: u8, data: u8) {
        let _ = self.board.board.console_write(port1, address, data);
    }

    fn access(&mut self, req: CycleReq) -> u32 {
        let [lo, hi, ..] = req.addr.to_le_bytes();
        let address = u16::from_le_bytes([lo, hi]);
        let data = req.data.to_le_bytes()[0];
        let value = match req.kind {
            CycleKind::Write => {
                if address >= CHESS_RAM_BASE {
                    let _ = self.ram.set(usize::from(address) & CHESS_RAM_MASK, data);
                }
                data
            }
            CycleKind::IoRead => self.board.board.io_read(),
            CycleKind::IoWrite => {
                self.board.board.io_write(data);
                data
            }
            CycleKind::Iack => 0xff,
            _ => ChessBoard::mem_read(&self.rom[..], self.ram.bytes(), address),
        };
        if req.kind.is_write() {
            req.data
        } else {
            u32::from(value)
        }
    }

    /// Advances the NSC800 by one T-state edge.
    pub(crate) fn step(&mut self) {
        let edge = self.board.clock;
        if self.board.bus.pending_effect() == Some(edge) {
            let req = *self.board.bus.req();
            let value = self.access(req);
            self.board.bus.mark_sample_taken();
            let applied = self.board.bus.apply_effect(value, CycleStatus::Ok);
            debug_assert!(applied, "pending effect must apply on its due edge");
        }
        self.board.clock += 1;
        if self.cpu.now() > edge {
            return;
        }
        let pins = Z80Inputs {
            reset: self.board.reset,
            ..Z80Inputs::default()
        };
        let until = edge + 1;
        let mut local = Local {
            pending: &mut self.board.bus,
            until,
        };
        if self.cpu.run(
            &mut local,
            &pins,
            Limit {
                until,
                steps: u32::MAX,
            },
        ) == Stop::Dormant
        {
            self.cpu.skip_to(until);
        }
    }
}

/// Family tick of NSC800 T-state edge `edge` (`edge = 0` is tick `0`).
pub(crate) fn chess_t_due(grid: Odyssey2Timebase, edge: u64) -> u64 {
    let (rate, parts) = grid.rate();
    let (rate, den) = (
        u128::from(rate),
        u128::from(parts * u64::from(CHESS_CLOCK_HZ)),
    );
    u64::try_from((u128::from(edge) * rate).div_ceil(den)).unwrap_or(NEVER)
}

/// Exact number of NSC800 T-state edges due strictly before `tick`.
pub(crate) fn expected_chess_clock(grid: Odyssey2Timebase, tick: u64) -> u64 {
    let Some(before) = tick.checked_sub(1) else {
        return 0;
    };
    let (rate, parts) = grid.rate();
    let (rate, den) = (
        u128::from(rate),
        u128::from(parts * u64::from(CHESS_CLOCK_HZ)),
    );
    u64::try_from(u128::from(before) * den / rate + 1).unwrap_or(u64::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn abandoned_cycle_during_reset_validates_and_roundtrips() {
        let mut rom = Box::new([0; CHESS_ROM_LEN]);
        rom[0] = 0xd3;
        rom[1] = 0x00; // OUT ($00),A (4T M1 + 3T read + 4T I/O write)
        rom[2] = 0x18;
        rom[3] = 0xfe; // JR $0002
        let mut chess = Chess::new(rom);

        // Advance until the 4-T IoWrite cycle is granted (sample = end - 1 <
        // effect = end, so /RESET aborts before pending_effect applies).
        let mut granted_io = false;
        for _ in 0..12 {
            chess.step();
            assert_eq!(chess.scalars().validate(), Ok(()));
            if chess.board.bus.phase() == RecordPhase::Granted
                && chess.board.bus.req().kind == CycleKind::IoWrite
            {
                granted_io = true;
                break;
            }
        }
        assert!(granted_io, "expected OUT ($00),A to grant an IoWrite cycle");
        assert!(!chess.board.bus.is_abandoned());

        // Asserting /RESET during the granted IoWrite abandons the cycle
        // while keeping the record live until its effect edge.
        chess.write_p1(0);
        let mut saw_abandoned = false;
        for _ in 0..8 {
            chess.step();
            let scalars = chess.scalars();
            assert_eq!(scalars.validate(), Ok(()));
            if chess.board.bus.is_abandoned() {
                saw_abandoned = true;
            }
            let mut restored = Chess::new(Box::new([0; CHESS_ROM_LEN]));
            restored.load_scalars(&scalars);
            assert_eq!(restored.scalars(), scalars);
        }
        assert!(
            saw_abandoned,
            "expected /RESET mid-IoWrite to leave an abandoned granted cycle"
        );

        // Release /RESET and verify every edge continues to validate cleanly.
        chess.write_p1(0xff);
        for _ in 0..8 {
            chess.step();
            assert_eq!(chess.scalars().validate(), Ok(()));
        }
    }
}
