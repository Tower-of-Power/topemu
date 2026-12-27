// SPDX-License-Identifier: MPL-2.0
//! Steps of a processor that can stop at any tick, by copy and record.
//!
//! The processor makes one call for each instruction and cannot stop inside
//! it. But nothing may reach the board at or after the target of a run. So a
//! step that is too long is thrown away and made again by the next run.
//! Nothing here knows the processor or the board.
//!
//! # Rules
//!
//! 1. **Time.** A step starts where the one before ended. A call is at the
//!    start plus its clock. The *boundary* between two steps is that end or the
//!    last call of the step before, whichever is later: a write can start
//!    behind the end of its step. No call is before an earlier one, also not
//!    one of the step before.
//! 2. **Copy.** A step works on a copy. [`Steps::processor`] stays that of the
//!    start until the step is complete.
//! 3. **Record.** Each call that reaches the board is recorded: its kind, its
//!    clock, how long it waited for the bus, and the answer.
//! 4. **Target.** The first call at or after the target does not reach the
//!    board, and neither does any call behind it. They are answered with
//!    zeros, so that the attempt is the same on every host.
//!    A call can also find the bus taken: [`Board::grant`] gives the tick at
//!    which it gets it, which is then the one that counts.
//! 5. **Open.** The step is then open, and also if it ends behind the target.
//!    The next run makes it again from the start: the recorded calls are
//!    answered from the record, and the others go to the board.
//! 6. **Defects.** The same answers lead to the same calls. A call whose kind or
//!    clock differs from its record is a defect, and so are a recorded call that
//!    the board has not reached, a step with more calls than the processor
//!    promises, a call that goes back in time, a new call at a tick that the
//!    board has passed in an earlier run, and waits that no board can mean.
//!    Space and time are checked before a call reaches the board. The step stays open, and each further run finds a
//!    defect again.
//! 7. **State.** Between two runs the state is the processor, [`State`] and
//!    the memory block of the record. The block is zero behind the last call.

use alloc::vec::Vec;

use top_state::{MemBlock, MemClass, MemId, Pod, StateError};

/// Something that a processor asks of its board.
pub trait Access: Copy {
    /// A number that tells the kinds of calls apart, for the record.
    fn kind(self) -> u8;
}

/// What the board answers. The data of a call without data is zero.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Answer {
    /// Data.
    pub value: u16,
    /// Clocks that the board adds.
    pub wait: u32,
}

/// The board, as a processor sees it.
pub trait Board<A> {
    /// Find when a call that comes at `at` can reach the board: then, or whole
    /// clocks later if something else has the bus. None if that is not before
    /// `target`, or not known yet. The next run then asks again, and finds the
    /// same.
    fn grant(&mut self, _access: A, at: u64, _target: u64) -> Option<u64> {
        Some(at)
    }

    /// Do what the processor asks for, at a tick.
    fn call(&mut self, access: A, at: u64) -> Answer;

    /// Like [`Self::call`], also carrying the exact linear address of a memory
    /// cycle when known.
    fn call_linear(&mut self, access: A, _linear: Option<u32>, at: u64) -> Answer {
        self.call(access, at)
    }

    /// Return `true` after [`Self::call`] or [`Self::call_linear`] to stop the
    /// step open immediately after the recorded call (for debugger access stops).
    fn stop_after(&mut self) -> bool {
        false
    }
}

/// A processor that can be copied.
pub trait Processor: Copy {
    /// Its calls.
    type Access: Access;
    /// What a step did.
    type Event;
    /// Ticks of one clock.
    const CLOCK: u64;
    /// The most calls that one step makes, at most `u16::MAX`.
    const LONGEST_STEP: usize;

    /// Make one step, with the level of the interrupt input. Returns what it
    /// did and its clocks. The calls depend on the processor, the level and the
    /// answers only. Their clocks never go back, also not behind the last call
    /// of the step before.
    fn step<B: Board<Self::Access>>(
        &mut self,
        level: bool,
        attempt: &mut Attempt<'_, B>,
    ) -> (Self::Event, u32);

    /// Let clocks pass between two steps. A longer time than `u32::MAX` clocks
    /// counts as this one.
    fn rest(&mut self, clocks: u32);
}

/// A call in the record.
#[derive(Clone, Copy, Debug)]
struct Call {
    kind: u8,
    clock: u32,
    /// Clocks until the board granted the call. The wait has them too.
    delay: u32,
    answer: Answer,
}

impl Call {
    /// Bytes of a call in the memory block: kind, clock, delay, value and wait,
    /// each with its low byte first.
    const SIZE: usize = 15;

    fn to_bytes(self) -> [u8; Self::SIZE] {
        let [c0, c1, c2, c3] = self.clock.to_le_bytes();
        let [d0, d1, d2, d3] = self.delay.to_le_bytes();
        let [v0, v1] = self.answer.value.to_le_bytes();
        let [w0, w1, w2, w3] = self.answer.wait.to_le_bytes();
        [
            self.kind, c0, c1, c2, c3, d0, d1, d2, d3, v0, v1, w0, w1, w2, w3,
        ]
    }

    fn from_bytes(bytes: [u8; Self::SIZE]) -> Self {
        let [kind, c0, c1, c2, c3, d0, d1, d2, d3, v0, v1, w0, w1, w2, w3] = bytes;
        Self {
            kind,
            clock: u32::from_le_bytes([c0, c1, c2, c3]),
            delay: u32::from_le_bytes([d0, d1, d2, d3]),
            answer: Answer {
                value: u16::from_le_bytes([v0, v1]),
                wait: u32::from_le_bytes([w0, w1, w2, w3]),
            },
        }
    }
}

/// The most clocks that the board can add to one step: about a minute. It keeps
/// the clocks of a step far from the end of their range.
const LONGEST_WAIT: u32 = 1 << 30;

/// A broken promise of the processor or the board, or a state that does not
/// come from a run. The machine must stop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Defect {
    /// The step did not repeat the calls of its record, or no run can have made
    /// the record.
    Mismatch,
    /// The step has more calls than [`Processor::LONGEST_STEP`].
    TooLong,
    /// A call is before the one that came before it, or a call that is not in
    /// the record is at a tick that the board has passed.
    Backwards,
    /// The board added more clocks to the step than it can.
    Wait,
}

/// Why an attempt no longer reaches the board.
#[derive(Clone, Copy)]
enum Stop {
    Target,
    Defect(Defect),
}

/// One attempt to make a step: what stands between the processor and the board.
pub struct Attempt<'a, B> {
    board: &'a mut B,
    calls: &'a mut Vec<Call>,
    /// Calls of the record that this attempt has made again.
    repeated: usize,
    /// Calls in the record when the attempt began.
    recorded: usize,
    capacity: usize,
    start: u64,
    clock: u64,
    /// Target of the run before: the board has passed every earlier tick.
    from: u64,
    target: u64,
    /// Tick of the last call that reached the board, or the boundary before
    /// the step.
    last: u64,
    /// Clocks that the board has added.
    waits: u32,
    stop: Option<Stop>,
}

impl<B> Attempt<'_, B> {
    /// Pass a call on, `clock` clocks after the start of the step.
    pub fn call<A: Access>(&mut self, access: A, clock: u32) -> Answer
    where
        B: Board<A>,
    {
        self.call_linear(access, None, clock)
    }

    /// Pass a call on with an optional source linear address, `clock` clocks
    /// after the start of the step.
    pub fn call_linear<A: Access>(&mut self, access: A, linear: Option<u32>, clock: u32) -> Answer
    where
        B: Board<A>,
    {
        if self.stop.is_some() {
            return Answer::default();
        }
        let kind = access.kind();
        let at = position(self.start, clock, self.clock);
        if at < self.last {
            return self.defect(Defect::Backwards);
        }
        if self.repeated < self.recorded {
            let call = self.calls[self.repeated];
            if (call.kind, call.clock) != (kind, clock) {
                return self.defect(Defect::Mismatch);
            }
            let granted = position(at, call.delay, self.clock);
            if granted >= self.from || call.delay > call.answer.wait {
                return self.defect(Defect::Mismatch);
            }
            self.repeated += 1;
            return self.answer(call.answer, granted);
        }
        if at >= self.target {
            self.stop = Some(Stop::Target);
            return Answer::default();
        }
        if self.calls.len() == self.capacity {
            return self.defect(Defect::TooLong);
        }
        let granted = self.board.grant(access, at, self.target);
        let Some(granted) = granted.filter(|granted| *granted < self.target) else {
            self.stop = Some(Stop::Target);
            return Answer::default();
        };
        if granted < self.from {
            return self.defect(Defect::Backwards);
        }
        let delay = u32::try_from((granted - at) / self.clock).unwrap_or(u32::MAX);
        let mut answer = self.board.call_linear(access, linear, granted);
        answer.wait = answer.wait.saturating_add(delay);
        self.calls.push(Call {
            kind,
            clock,
            delay,
            answer,
        });
        let result = self.answer(answer, granted);
        if self.stop.is_none() && self.board.stop_after() {
            self.stop = Some(Stop::Target);
        }
        result
    }

    /// Pass the answer to the call at a tick on.
    fn answer(&mut self, answer: Answer, at: u64) -> Answer {
        self.last = at;
        self.waits = self.waits.saturating_add(answer.wait);
        if self.waits > LONGEST_WAIT {
            return self.defect(Defect::Wait);
        }
        answer
    }

    fn defect(&mut self, defect: Defect) -> Answer {
        self.stop = Some(Stop::Defect(defect));
        Answer::default()
    }
}

const fn position(start: u64, clocks: u32, clock: u64) -> u64 {
    start.saturating_add(clock.saturating_mul(clocks as u64))
}

/// Where the processor is in time, and the step that is open.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct State {
    /// Tick at which the next step starts, or at which the open one did.
    #[id(1)]
    start: u64,
    /// Tick of the boundary before that step.
    #[id(2)]
    boundary: u64,
    /// A step is open.
    #[id(3)]
    open: bool,
    /// Level of the interrupt input for the open step.
    #[id(4)]
    level: bool,
    /// Calls in the record of the open step.
    #[id(5)]
    recorded: u16,
}

impl State {
    /// Tick of the boundary before the open step, or before the next one.
    #[must_use]
    pub const fn boundary(&self) -> u64 {
        self.boundary
    }

    /// At a tick, with no step open.
    #[must_use]
    pub const fn at(tick: u64) -> Self {
        Self {
            start: tick,
            boundary: tick,
            open: false,
            level: false,
            recorded: 0,
        }
    }

    /// Mark this closed boundary state as open with zero recorded calls and the
    /// sampled interrupt line level.
    #[must_use]
    pub const fn opened(self, level: bool) -> Self {
        Self {
            start: self.start,
            boundary: self.boundary,
            open: true,
            level,
            recorded: 0,
        }
    }

    /// Whether a processor can have this state.
    ///
    /// # Errors
    /// [`StateError::InvalidScalar`].
    pub fn validate<P: Processor>(&self) -> Result<(), StateError> {
        let closed = !self.level && self.recorded == 0;
        let valid = self.boundary >= self.start
            && usize::from(self.recorded) <= P::LONGEST_STEP
            && (self.open || closed);
        valid.then_some(()).ok_or(StateError::InvalidScalar)
    }

    /// Whether a run to `target` can end like this, with a first step at tick 0
    /// of the grid. An open step began before the target. Otherwise the
    /// processor is at the target, or it rests until its first clock behind it.
    #[must_use]
    pub const fn fits<P: Processor>(&self, target: u64) -> bool {
        self.fits_clock(target, P::CLOCK)
    }

    /// Like [`Self::fits`], checking alignment against an explicit `clock`
    /// period in grid ticks.
    #[must_use]
    pub const fn fits_clock(&self, target: u64, clock: u64) -> bool {
        let boundary = self.boundary;
        self.start % clock == 0
            && if self.open {
                boundary < target
            } else {
                boundary >= target && boundary - target < clock
            }
    }
}

/// How far a run came.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Progress<E> {
    /// The step is complete.
    Complete(E),
    /// The step is open: the board has seen every call before the target.
    Open,
}

/// A processor and its place in time.
pub struct Steps<P> {
    processor: P,
    state: State,
    /// Grid ticks per processor clock cycle (stock `P::CLOCK` by default).
    clock: u64,
    /// The record between two runs.
    record: MemBlock,
    /// The record during a run.
    calls: Vec<Call>,
}

impl<P: Processor> Steps<P> {
    /// Bytes of the record.
    pub const RECORD_SIZE: usize = P::LONGEST_STEP * Call::SIZE;

    /// A processor whose first step starts at a tick. `record` names the memory
    /// block of the record.
    #[must_use]
    pub fn new(processor: P, tick: u64, record: MemId) -> Self {
        Self::with_clock(processor, tick, P::CLOCK, record)
    }

    /// Like [`Self::new`], with an explicit processor clock period in grid
    /// ticks.
    ///
    /// # Panics
    /// Panics if `clock` is zero.
    #[must_use]
    pub fn with_clock(processor: P, tick: u64, clock: u64, record: MemId) -> Self {
        const { assert!(P::LONGEST_STEP <= u16::MAX as usize) }
        assert!(clock != 0, "processor clock period must be non-zero");
        Self {
            processor,
            state: State::at(tick),
            clock,
            record: MemBlock::new(record, MemClass::Volatile, Self::RECORD_SIZE),
            calls: Vec::with_capacity(P::LONGEST_STEP),
        }
    }

    /// The processor at the start of the open step, or of the next one.
    #[must_use]
    pub const fn processor(&self) -> &P {
        &self.processor
    }

    /// The same, to change it. None while a step is open: what changes the
    /// processor waits for the next boundary. A processor that does not know the
    /// last call of the one before must rest until the boundary.
    pub const fn processor_mut(&mut self) -> Option<&mut P> {
        if self.state.open {
            None
        } else {
            Some(&mut self.processor)
        }
    }

    /// Whether a step is currently open (partially executed across cuts).
    #[must_use]
    pub const fn is_open(&self) -> bool {
        self.state.open
    }

    /// Tick at which the board looks at what waits for the processor. None
    /// while a step is open: the board has looked already.
    #[must_use]
    pub const fn boundary(&self) -> Option<u64> {
        if self.state.open {
            None
        } else {
            Some(self.state.boundary)
        }
    }

    /// Run the open step, or a new one with this level of the interrupt input.
    /// The boundary of a new step must be before the target. `from` is the target
    /// of the run before.
    ///
    /// # Errors
    /// The processor broke a promise. The board has seen the calls until then.
    pub fn run<B: Board<P::Access>>(
        &mut self,
        level: bool,
        from: u64,
        target: u64,
        board: &mut B,
    ) -> Result<Progress<P::Event>, Defect> {
        debug_assert!(self.state.open || self.state.boundary < target);
        self.calls.clear();
        if self.state.open {
            self.recall();
        } else {
            self.state.level = level;
        }
        let recorded = self.calls.len();
        let mut attempt = Attempt {
            board,
            calls: &mut self.calls,
            repeated: 0,
            recorded,
            capacity: P::LONGEST_STEP,
            start: self.state.start,
            clock: self.clock,
            from,
            target,
            last: self.state.boundary,
            waits: 0,
            stop: None,
        };
        let mut processor = self.processor;
        let (event, clocks) = processor.step(self.state.level, &mut attempt);
        let (last, repeated, mut stop) = (attempt.last, attempt.repeated, attempt.stop);
        if stop.is_none() && repeated < recorded {
            stop = Some(Stop::Defect(Defect::Mismatch));
        }
        let end = position(self.state.start, clocks, self.clock);
        if stop.is_none() && end <= target {
            self.processor = processor;
            self.forget();
            self.state = State {
                boundary: end.max(last),
                ..State::at(end)
            };
            return Ok(Progress::Complete(event));
        }
        self.keep(recorded);
        match stop {
            Some(Stop::Defect(defect)) => Err(defect),
            _ => Ok(Progress::Open),
        }
    }

    /// Let the processor wait until its first clock at or after a tick. Does
    /// nothing while a step is open.
    pub fn rest_until(&mut self, tick: u64) {
        if self.state.open || tick <= self.state.start {
            return;
        }
        let clocks = (tick - self.state.start).div_ceil(self.clock);
        self.processor
            .rest(u32::try_from(clocks).unwrap_or(u32::MAX));
        let time = clocks.saturating_mul(self.clock);
        self.state.start = self.state.start.saturating_add(time);
        self.state.boundary = self.state.boundary.max(self.state.start);
    }

    /// Place in time and open step, for a state.
    #[must_use]
    pub const fn state(&self) -> State {
        self.state
    }

    /// Take over a processor and its place in time. The memory block of the
    /// record belongs to them, and the caller fills it.
    pub const fn restore(&mut self, processor: P, state: State) {
        self.processor = processor;
        self.state = state;
    }

    /// The record of the open step, for a state.
    #[must_use]
    pub const fn record(&self) -> &MemBlock {
        &self.record
    }

    /// The same, to fill it.
    pub const fn record_mut(&mut self) -> &mut MemBlock {
        &mut self.record
    }

    /// Get the calls of the open step from the memory block.
    fn recall(&mut self) {
        let calls = self.record.bytes().chunks_exact(Call::SIZE);
        let calls = calls.filter_map(|bytes| Some(Call::from_bytes(bytes.try_into().ok()?)));
        self.calls.extend(calls.take(self.state.recorded.into()));
    }

    /// The step is open: put the calls behind the first `stored` in the memory
    /// block.
    fn keep(&mut self, stored: usize) {
        self.state.open = true;
        self.state.recorded = self.calls.len() as u16;
        let new = &self.calls[stored..];
        let written = self
            .record
            .update(stored * Call::SIZE, new.len() * Call::SIZE, |bytes| {
                for (bytes, call) in bytes.chunks_exact_mut(Call::SIZE).zip(new) {
                    bytes.copy_from_slice(&call.to_bytes());
                }
            });
        debug_assert!(written);
    }

    /// The step is complete: clear the memory block.
    fn forget(&mut self) {
        let recorded = usize::from(self.state.recorded);
        let written = self.record.fill(0, recorded * Call::SIZE, 0);
        debug_assert!(written);
    }
}

#[cfg(test)]
mod tests;
