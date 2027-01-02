// SPDX-License-Identifier: MPL-2.0
//! Stretches of the cooperative board against its turn loop.
//!
//! An observed run never starts a stretch. So the same board must reach the
//! same state with and without an observer, whatever arrives while a CPU waits
//! with its DMAC on or in SLEEP (#5350).
use super::*;

const MAIN_VECTORS: &[u8] = &[0, 0xff, 0xff, 0xfc, 0, 0xff, 0x10, 0];
const HANDLER: u32 = 0x140;
/// Two lines of the raster, and more, for the boot and for each event.
const END: u64 = 60_000;
/// After the first vertical interrupt.
const FIELD_END: u64 = 2_400_000;
const PRESS: u64 = 30_000;

const SAR0: u32 = 0xffff_ff80;
const SAR1: u32 = 0xffff_ff90;
const DMAOR: u32 = 0xffff_ffb0;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Event {
    Reset,
    Vertical,
    Horizontal,
    Command,
    Pwm,
    /// Words from Main for the DMAC of this CPU, then its end interrupt.
    Fifo(usize),
    /// Requests of the PWM for both DMACs, then their end interrupts.
    PwmDma,
}

/// How the CPUs wait.
#[derive(Clone, Copy, Debug)]
enum Wait {
    Sleep,
    Loop,
}

struct Watch;

impl crate::Rewind for Watch {
    type Mark = ();
    fn mark(&mut self) {}
    fn rewind(&mut self, (): &()) {}
}

impl Observer for Watch {
    type Reason = Infallible;
    const ENABLED: bool = true;
    fn event(&mut self, _: u8, _: &top_bus::Event) {}
    fn apply(&mut self, _: u16, _: &Apply) {}
    fn probe(&mut self, _: &ProbeEvent, _: bool) -> Flow<Infallible> {
        Flow::Continue
    }
}

impl Event {
    /// Whether the interrupt of this event enters on `chip`.
    fn enters(self, chip: usize) -> bool {
        !matches!(self, Self::Fifo(owner) if owner != chip)
    }

    /// The bit in the interrupt mask of the adapter.
    fn mask(self) -> u16 {
        match self {
            Self::Vertical => 8,
            Self::Horizontal => 4,
            Self::Command => 2,
            Self::Pwm => 1,
            Self::Reset | Self::Fifo(_) | Self::PwmDma => 0,
        }
    }

    /// PWM control: one interrupt or request for each cycle.
    fn pwm(self) -> Option<u32> {
        match self {
            Self::Pwm => Some(0x0105),
            Self::PwmDma => Some(0x0185),
            _ => None,
        }
    }

    /// Source, destination, count and control of a channel of `chip`.
    fn transfer(self, chip: usize) -> Option<(u32, [u32; 4])> {
        match self {
            Self::Fifo(owner) if owner == chip => {
                Some((SAR0, [0x2000_4012, 0x2600_4000, 4, 0x44e5]))
            }
            Self::PwmDma => Some((SAR1, [0x2600_5000, 0x2000_4038, 3, 0x14e5])),
            _ => None,
        }
    }

    /// What Main does after it has released both CPUs.
    fn main(self, delay: usize) -> Vec<u8> {
        let mut main = Vec::new();
        emit(&mut main, &vec![0x4e71; delay]); // NOP
        store(&mut main, 0xa1_5100, 3, true); // ADEN and release both SHs
        emit(&mut main, &[0x743c, 0x51ca, 0xfffe]); // MOVEQ #60,D2 / DBF D2,*
        let start = main.len();
        match self {
            Self::Command => store(&mut main, 0xa1_5102, 3, true),
            Self::Fifo(_) => {
                store(&mut main, 0xa1_5110, 4, true);
                store(&mut main, 0xa1_5106, 4, true);
                for word in 1..=4 {
                    store(&mut main, 0xa1_5112, word, true);
                    emit(&mut main, &vec![0x4e71; 7 * usize::from(word)]);
                }
            }
            _ => {}
        }
        if self == Self::Command {
            emit(&mut main, &[0x4e71; 40]);
            let back = u8::try_from(main.len() + 2 - start).unwrap();
            emit(&mut main, &[0x6000 | u16::from(back.wrapping_neg())]); // BRA.S
        } else {
            emit(&mut main, &[0x60fe]); // BRA .
        }
        main
    }

    /// The boot ROM of one CPU. R3 and R4 count its passes, R5 its interrupts.
    fn boot(self, chip: usize, wait: Wait, dmac: bool) -> Vec<u8> {
        let stack: u32 = [0x0603_f000, 0x0603_e000][chip];
        let mut code = Vec::new();
        for value in [8, stack] {
            code.extend(value.to_be_bytes());
        }
        let mut pool = Vec::new();
        // MOV.L value,Rn
        let mut load = |code: &mut Vec<u8>, register: u16, value: u32| {
            pool.push((code.len(), value));
            emit(code, &[0xd000 | register << 8]);
        };
        let (base, registers) = self.transfer(chip).unwrap_or((SAR0, [0; 4]));
        let mut writes: Vec<(u32, u32)> =
            (0..).step_by(4).map(|i| base + i).zip(registers).collect();
        // VCRDMA0 and VCRDMA1, and then the channels may run.
        writes.push((
            if base == SAR0 {
                0xffff_ffa0
            } else {
                0xffff_ffa8
            },
            72,
        ));
        writes.push((DMAOR, dmac.into()));
        for (address, value) in writes {
            load(&mut code, 1, address);
            load(&mut code, 0, value);
            emit(&mut code, &[0x2102]); // MOV.L R0,@R1
        }
        load(&mut code, 1, 0xffff_fee2); // IPRA
        load(&mut code, 0, 0x0500);
        emit(&mut code, &[0x2101]); // MOV.W R0,@R1
        load(&mut code, 1, 0xffff_fe92); // CCR
        emit(&mut code, &[0xe001, 0x2100]); // MOV #1,R0 / MOV.B R0,@R1
        load(&mut code, 8, base + 12); // CHCR, for the handler
        load(&mut code, 7, 0x2000_4020);
        load(&mut code, 1, 0x2000_4000);
        if let (0, Some(control)) = (chip, self.pwm()) {
            load(&mut code, 0, control);
            emit(&mut code, &[0x8178]); // MOV.W R0,@(16,R7)
            load(&mut code, 0, 512);
            emit(&mut code, &[0x8179]); // MOV.W R0,@(18,R7)
        }
        emit(&mut code, &[0xe000 | self.mask(), 0x8110]); // MOV.W R0,@(0,R1)
        emit(&mut code, &[0xe000, 0x400e]); // MOV #0,R0 / LDC R0,SR
        emit(
            &mut code,
            match wait {
                // ADD #1,R3 / SLEEP / ADD #1,R4 / BRA to the first / NOP
                Wait::Sleep => &[0x7301, 0x001b, 0x7401, 0xaffb, 0x0009],
                // ADD #1,R3 / MOV #9,R6 / DT R6 / BF to the DT
                // BRA to the first / ADD #1,R4 (slot)
                Wait::Loop => &[0x7301, 0xe609, 0x4610, 0x8bfd, 0xaffa, 0x7401],
            },
        );
        if code.len() & 3 != 0 {
            emit(&mut code, &[0x0009]);
        }
        for (pc, value) in pool {
            code[pc + 1] = u8::try_from((code.len() - ((pc + 4) & !3)) / 4).unwrap();
            code.extend(value.to_be_bytes());
        }
        // Autovectors of the levels 6 to 14, and the one of both channels.
        assert!(code.len() <= 4 * 67);
        code.resize(4 * 67, 0);
        for _ in 67..=72 {
            code.extend(HANDLER.to_be_bytes());
        }
        code.resize(HANDLER as usize, 0);
        emit(
            &mut code,
            &[
                0x7501, 0xe000, // ADD #1,R5 / MOV #0,R0
                0x811a, 0x811b, 0x811c, 0x811d, 0x811e, // clear every source
                0x6082, 0xe000, 0x2802, // read CHCR, then clear it
                0x002b, 0x0009, // RTE
            ],
        );
        code
    }
}

fn adapter(boots: &[Vec<u8>; 2]) -> S32xFirmware {
    fn rom<const N: usize>(boot: &[u8]) -> Box<[u8; N]> {
        let mut rom = Box::new([0; N]);
        rom[..boot.len()].copy_from_slice(boot);
        rom
    }
    S32xFirmware {
        overlay: Box::new([0; 256]),
        master: rom(&boots[0]),
        slave: rom(&boots[1]),
    }
}

/// The state after turns that are cut every `step` edges. `reload` goes back
/// to a saved state at every cut, after the board has run on from there.
fn outcome(
    event: Event,
    (main, boots): (&[u8], &[Vec<u8>; 2]),
    observed: bool,
    step: u64,
    reload: bool,
) -> crate::StateHash {
    let mut system = System::<S32x>::load_cartridge(
        Board::EARLY_NTSC,
        Image::from_raw(vec![0; 0x200].into()),
        Box::default(),
        MdOptions::default(),
        adapter(boots),
        NonZeroU64::MIN,
    )
    .unwrap();
    system.machine.sys.md.seed_writer(MAIN_VECTORS, main);
    // A cold boot under Play selects the schedule.
    let mut at = 1;
    run(&mut system, &mut Play, at);
    let end = if event == Event::Vertical {
        FIELD_END
    } else {
        END
    };
    while at < end {
        let cut = (at + step).min(end);
        if event == Event::Reset && (at..cut).contains(&PRESS) {
            system.submit_soft_reset(Time::md(PRESS)).unwrap();
        }
        if observed {
            run(
                &mut system,
                &mut Inspect::trace(Watch, TableKind::Exact),
                cut,
            );
        } else {
            run(&mut system, &mut Play, cut);
        }
        if reload {
            let mut slot = system.slot();
            system.save(&mut slot).unwrap();
            run(&mut system, &mut Play, cut + 5_000);
            system.load(&mut slot).unwrap();
        }
        at = cut;
    }
    let island = &system.machine.sys.slot.island;
    assert!(island.cooperative.active);
    for (chip, cpu) in island.pair.inspect().iter().enumerate() {
        let entered = cpu.regs.r[5] != 0;
        assert_eq!(entered, event.enters(chip), "{event:?}, CPU {chip}");
    }
    hash(&mut system)
}

fn stretches_equal_the_turn_loop(event: Event, steps: &[u64]) {
    for wait in [Wait::Sleep, Wait::Loop] {
        // The delay moves the release, and so every event, against the turns.
        for (delay, dmac) in [(0, true), (5, false)] {
            let dmac = dmac || event.transfer(0).or(event.transfer(1)).is_some();
            let main = event.main(delay);
            let boots = [0, 1].map(|chip| event.boot(chip, wait, dmac));
            let what = alloc::format!("{event:?}, {wait:?}, {delay}");
            for &step in steps {
                let run =
                    |observed, reload| outcome(event, (&main, &boots), observed, step, reload);
                let turns = run(true, false);
                assert_eq!(run(false, false), turns, "{what}, step {step}");
                if step < END {
                    assert_eq!(run(false, true), turns, "{what}, reload {step}");
                }
            }
        }
    }
}

#[test]
fn a_raster_interrupt_ends_a_wait_as_in_the_turn_loop() {
    stretches_equal_the_turn_loop(Event::Horizontal, &[END, 1_777]);
}

#[test]
fn a_vertical_interrupt_ends_a_wait_as_in_the_turn_loop() {
    // A turn is much shorter than this step, and a run of a field is slow.
    stretches_equal_the_turn_loop(Event::Vertical, &[57_777]);
}

#[test]
fn a_command_interrupt_ends_a_wait_as_in_the_turn_loop() {
    stretches_equal_the_turn_loop(Event::Command, &[END, 1_777]);
}

#[test]
fn a_pwm_interrupt_ends_a_wait_as_in_the_turn_loop() {
    stretches_equal_the_turn_loop(Event::Pwm, &[END, 1_777]);
}

#[test]
fn a_reset_interrupt_ends_a_wait_as_in_the_turn_loop() {
    stretches_equal_the_turn_loop(Event::Reset, &[END, 1_777]);
}

#[test]
fn fifo_requests_reach_the_dmac_of_a_waiting_cpu_as_in_the_turn_loop() {
    for owner in [0, 1] {
        stretches_equal_the_turn_loop(Event::Fifo(owner), &[END, 1_777]);
    }
}

#[test]
fn pwm_requests_reach_the_dmacs_of_waiting_cpus_as_in_the_turn_loop() {
    stretches_equal_the_turn_loop(Event::PwmDma, &[END, 1_777]);
}
