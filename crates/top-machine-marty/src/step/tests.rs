// SPDX-License-Identifier: MPL-2.0
use super::*;

/// A clock of 10 ticks.
const CLOCK: u64 = 10;
const RECORD: MemId = MemId {
    path: [1, 1, 0, 0],
    key: 1,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Ask(u8);

impl Access for Ask {
    fn kind(self) -> u8 {
        self.0
    }
}

/// Calls at clocks 1, 3, 5 and so on, each later by the waits before it. It
/// adds up the answers. The step ends `tail` clocks after its last call, and
/// the next one waits for the bus if that is before the end of the call.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Adder {
    calls: u8,
    tail: i8,
    sum: u32,
    rested: u32,
    /// Clocks of the next step until the bus is free.
    busy: u32,
}

impl Processor for Adder {
    type Access = Ask;
    type Event = bool;
    const CLOCK: u64 = CLOCK;
    const LONGEST_STEP: usize = 4;

    fn step<B: Board<Ask>>(&mut self, level: bool, attempt: &mut Attempt<'_, B>) -> (bool, u32) {
        let mut clock = self.busy;
        for call in 0..self.calls {
            clock += 1;
            let answer = attempt.call(Ask(call), clock);
            self.sum += u32::from(answer.value);
            clock += 1 + answer.wait;
        }
        self.busy = (-i32::from(self.tail)).max(0).unsigned_abs();
        (level, clock.saturating_add_signed(self.tail.into()))
    }

    fn rest(&mut self, clocks: u32) {
        self.rested += clocks;
        self.busy = self.busy.saturating_sub(clocks);
    }
}

/// Answers with the number of the call, and one wait clock.
#[derive(Default)]
struct Log(Vec<(u8, u64)>);

impl Board<Ask> for Log {
    fn call(&mut self, access: Ask, at: u64) -> Answer {
        self.0.push((access.0, at));
        Answer {
            value: self.0.len() as u16,
            wait: 1,
        }
    }
}

fn adder(calls: u8, tail: i8) -> Steps<Adder> {
    let processor = Adder {
        calls,
        tail,
        sum: 0,
        rested: 0,
        busy: 0,
    };
    Steps::new(processor, 100, RECORD)
}

/// Three calls at 110, 140 and 170, and the end at 190.
const CALLS: [(u8, u64); 3] = [(0, 110), (1, 140), (2, 170)];

#[test]
fn every_target_gives_the_same_calls() {
    for first in 101..=190 {
        for second in first..=190 {
            let (mut steps, mut log) = (adder(3, 0), Log::default());
            let mut from = 0;
            for target in [first, second] {
                if steps.boundary().is_none_or(|boundary| boundary < target) {
                    let progress = steps.run(true, from, target, &mut log).unwrap();
                    let before = CALLS.iter().filter(|(_, at)| *at < target).count();
                    assert_eq!(log.0, CALLS[..before], "{first} {second}");
                    assert_eq!(progress == Progress::Open, target < 190);
                }
                from = target;
            }
            if steps.boundary().is_none() {
                // The level is that of the start of the step.
                let progress = steps.run(false, from, 1000, &mut log);
                assert_eq!(progress, Ok(Progress::Complete(true)));
            }
            assert_eq!(log.0, CALLS);
            assert_eq!(steps.processor().sum, 1 + 2 + 3);
            assert_eq!(steps.state(), State::at(190));
            assert!(steps.record().bytes().iter().all(|byte| *byte == 0));
        }
    }
}

#[test]
fn an_open_step_keeps_the_processor_of_its_start() {
    let (mut steps, mut log) = (adder(3, 0), Log::default());
    let before = *steps.processor();
    assert_eq!(steps.run(false, 0, 150, &mut log), Ok(Progress::Open));
    assert_eq!(*steps.processor(), before);
    assert_eq!(steps.processor_mut(), None);
    assert_eq!(steps.boundary(), None);
    steps.rest_until(500);
    assert_eq!(*steps.processor(), before);
    assert_eq!(steps.state().start, 100);
}

#[test]
fn an_open_step_goes_on_from_its_state() {
    let (mut first, mut log) = (adder(3, 0), Log::default());
    assert_eq!(first.run(true, 0, 150, &mut log), Ok(Progress::Open));

    let mut second = adder(1, 0);
    second.restore(*first.processor(), first.state());
    assert!(second.record_mut().write(0, first.record().bytes()));
    assert_eq!(second.state().validate::<Adder>(), Ok(()));
    let done = Ok(Progress::Complete(true));
    assert_eq!(second.run(false, 150, 190, &mut log), done);
    assert_eq!(log.0, CALLS);
    assert_eq!(second.processor().sum, 1 + 2 + 3);
}

#[test]
fn the_boundary_is_behind_the_last_call() {
    // The step ends 5 clocks after its last wait, or 5 before.
    for (tail, end, boundary) in [(5, 240, 240), (-5, 140, 170)] {
        let (mut steps, mut log) = (adder(3, tail), Log::default());
        let progress = steps.run(false, 0, 1000, &mut log);
        assert_eq!(progress, Ok(Progress::Complete(false)));
        assert_eq!(steps.boundary(), Some(boundary));
        // The next step starts at the end, and its calls behind the last one.
        assert_eq!(steps.state().start, end);
        log.0.clear();
        steps.run(false, 0, 1000, &mut log).unwrap();
        assert_eq!(log.0[0].1, end.max(190) + CLOCK);
    }
}

#[test]
fn a_call_that_goes_back_does_not_reach_the_board() {
    let (mut steps, mut log) = (adder(3, -5), Log::default());
    steps.run(false, 0, 1000, &mut log).unwrap();
    // The processor forgets the end of its last call, at 190.
    steps.processor_mut().unwrap().busy = 0;
    for _ in 0..2 {
        let found = steps.run(false, 0, 1000, &mut log);
        assert_eq!(found, Err(Defect::Backwards));
        assert_eq!(log.0, CALLS);
    }
}

#[test]
fn waits_have_a_limit() {
    struct Slow(u32);
    impl Board<Ask> for Slow {
        fn call(&mut self, _: Ask, _: u64) -> Answer {
            let wait = self.0;
            Answer { value: 0, wait }
        }
    }
    let mut steps = adder(2, 0);
    let done = Ok(Progress::Complete(false));
    let found = steps.run(false, 0, u64::MAX, &mut Slow(LONGEST_WAIT / 2));
    assert_eq!(found, done);
    for wait in [LONGEST_WAIT / 2 + 1, u32::MAX] {
        let mut steps = adder(2, 0);
        // The second run finds it in the record.
        for from in [0, u64::MAX] {
            let found = steps.run(false, from, u64::MAX, &mut Slow(wait));
            assert_eq!(found, Err(Defect::Wait));
        }
    }
}

/// The bus is taken until a tick.
struct Taken {
    until: u64,
    log: Log,
}

impl Board<Ask> for Taken {
    fn grant(&mut self, _: Ask, at: u64, target: u64) -> Option<u64> {
        let free = self.until.saturating_sub(at).div_ceil(CLOCK) * CLOCK + at;
        (free < target).then_some(free)
    }

    fn call(&mut self, access: Ask, at: u64) -> Answer {
        self.log.call(access, at)
    }
}

#[test]
fn a_call_waits_until_the_bus_is_free() {
    // The second call comes at 140 and gets the bus at 230.
    let calls = [(0, 110), (1, 230), (2, 260)];
    for target in 121..=280 {
        let mut board = Taken {
            until: 0,
            log: Log::default(),
        };
        let mut steps = adder(3, 0);
        // Only the first call is before the bus is taken.
        let mut from = 0;
        for target in [120, target, 280] {
            if steps.boundary().is_none_or(|boundary| boundary < target) {
                let open = steps.run(false, from, target, &mut board).unwrap() == Progress::Open;
                assert_eq!(open, target < 280);
            }
            board.until = 225;
            from = target;
            let before = calls.iter().filter(|(_, at)| *at < target).count();
            assert_eq!(board.log.0, calls[..before], "{target}");
        }
        assert_eq!(steps.boundary(), Some(280));
    }
    // A step can end before its last call reaches the board.
    let mut board = Taken {
        until: 225,
        log: Log::default(),
    };
    let mut steps = adder(1, -20);
    steps.run(false, 0, 1000, &mut board).unwrap();
    assert_eq!((steps.state().start, steps.boundary()), (100, Some(230)));
}

#[test]
fn a_call_missing_from_the_record_does_not_reach_the_board() {
    let (mut steps, mut log) = (adder(3, 0), Log::default());
    steps.run(false, 0, 150, &mut log).unwrap();
    let state = State {
        recorded: 1,
        ..steps.state()
    };
    steps.restore(*steps.processor(), state);
    let found = steps.run(false, 150, 1000, &mut log);
    assert_eq!(found, Err(Defect::Backwards));
    assert_eq!(log.0, CALLS[..2]);
}

#[test]
fn a_recorded_call_that_the_board_has_not_reached_is_a_defect() {
    // The second call is at 140, without a delay and with a wait of one clock.
    // Byte 5 of a call is the low one of its delay.
    for (from, delay, fits) in [
        (150, 0, true),
        (141, 0, true),
        (140, 0, false),
        (151, 1, true),
        (150, 1, false),
        (1000, 2, false),
    ] {
        let (mut steps, mut log) = (adder(3, 0), Log::default());
        steps.run(false, 0, 150, &mut log).unwrap();
        assert!(steps.record_mut().set(Call::SIZE + 5, delay));
        let found = steps.run(false, from, 1000, &mut log);
        assert_eq!(found.is_ok(), fits, "{from} {delay}");
        if !fits {
            assert_eq!(found, Err(Defect::Mismatch));
            assert_eq!(log.0, CALLS[..2]);
        }
    }
}

#[test]
fn a_call_that_differs_from_its_record_is_a_defect() {
    // Byte 0 is the kind of the first call and byte 1 the clock.
    for byte in [0, 1] {
        let (mut steps, mut log) = (adder(3, 0), Log::default());
        steps.run(false, 0, 150, &mut log).unwrap();
        assert!(steps.record_mut().set(byte, 9));
        for _ in 0..2 {
            let found = steps.run(false, 150, 1000, &mut log);
            assert_eq!(found, Err(Defect::Mismatch));
            assert_eq!(log.0, CALLS[..2]);
        }
    }
    // A step with fewer calls than its record.
    let (mut steps, mut log) = (adder(3, 0), Log::default());
    steps.run(false, 0, 150, &mut log).unwrap();
    let mut processor = *steps.processor();
    processor.calls = 1;
    steps.restore(processor, steps.state());
    assert_eq!(steps.run(false, 150, 1000, &mut log), Err(Defect::Mismatch));
}

#[test]
fn a_step_that_is_too_long_does_not_reach_the_board() {
    let (mut steps, mut log) = (adder(4, 0), Log::default());
    assert!(steps.run(false, 0, 1000, &mut log).is_ok());
    let (mut steps, mut log) = (adder(5, 0), Log::default());
    for from in [0, 1000] {
        assert_eq!(steps.run(false, from, 1000, &mut log), Err(Defect::TooLong));
        assert_eq!(log.0.len(), 4);
    }
}

#[test]
fn a_rest_ends_on_a_clock() {
    let mut steps = adder(1, 0);
    for (tick, start, rested) in [(90, 100, 0), (100, 100, 0), (101, 110, 1), (130, 130, 3)] {
        steps.rest_until(tick);
        assert_eq!(steps.boundary(), Some(start));
        assert_eq!(steps.processor().rested, rested);
    }
    let mut steps = adder(1, 0);
    steps.rest_until(u64::MAX);
    assert_eq!(steps.boundary(), Some(u64::MAX));
    assert_eq!(steps.processor().rested, u32::MAX);
}

#[test]
fn a_state_fits_the_target_of_its_run() {
    let clock = Adder::CLOCK;
    let state = |clocks: u64, open| State {
        open,
        ..State::at(clocks * clock)
    };
    for (state, target, fits) in [
        (state(3, false), 3 * clock, true),
        (state(3, false), 2 * clock + 1, true),
        (state(3, false), 2 * clock, false),
        (state(3, false), 3 * clock + 1, false),
        (state(3, true), 3 * clock + 1, true),
        (state(3, true), 9 * clock, true),
        (state(3, true), 3 * clock, false),
        (State::at(3 * clock + 1), 3 * clock + 1, false),
    ] {
        assert_eq!(state.fits::<Adder>(target), fits, "{state:?} {target}");
    }
}

#[test]
fn impossible_states_are_refused() {
    let open = State {
        open: true,
        level: true,
        recorded: 4,
        ..State::at(5)
    };
    assert_eq!(open.validate::<Adder>(), Ok(()));
    for state in [
        State {
            recorded: 5,
            ..open
        },
        State {
            boundary: 4,
            ..open
        },
        State {
            open: false,
            level: false,
            ..open
        },
        State {
            open: false,
            recorded: 0,
            ..open
        },
    ] {
        let refused = Err(StateError::InvalidScalar);
        assert_eq!(state.validate::<Adder>(), refused, "{state:?}");
    }
}
