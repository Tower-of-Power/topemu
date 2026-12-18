// SPDX-License-Identifier: MPL-2.0
//! The core: registers, `step` and `run`.

use top_state::StateError;

use crate::alu::cond_passed;
use crate::bus::{Bus, HostContext, Stop};
use crate::ctx::Ctx;
use crate::exec16::exec16;
use crate::exec32::exec32;
use crate::state::{NO_LOAD, Profile, State};

/// The result of [`Cpu::run`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RunResult {
    /// Cycles retired by this call.
    pub cycles: u64,
    /// Why the run ended early: `None` means the budget was used up.
    pub stop: Option<Stop>,
}

/// An Armv6-M and Armv7-M integer core (tiers T0 and T1 of the header).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cpu {
    state: State,
    profile: Profile,
}

impl Cpu {
    /// A core in the reset state with the given timing profile.
    #[must_use]
    pub const fn new(profile: Profile) -> Self {
        Self {
            state: State::reset(),
            profile,
        }
    }

    /// Returns every register to its reset value (zero, with `T` implied). The timing profile
    /// stays.
    pub fn reset(&mut self) {
        self.state = State::reset();
    }

    #[must_use]
    pub fn profile(&self) -> Profile {
        self.profile
    }

    pub fn set_profile(&mut self, profile: Profile) {
        self.profile = profile;
    }

    /// R0..R14 and the address of the next instruction in R15.
    #[must_use]
    pub fn registers(&self) -> &[u32; 16] {
        &self.state.r
    }

    /// Writes a register. Writing R15 sets the address of the next instruction (bit 0 is
    /// ignored, the core is always in Thumb state). Any IT state and load pipelining history is
    /// kept; set the PC only at an instruction boundary.
    pub fn set_register(&mut self, n: usize, value: u32) {
        let n = n & 15;
        self.state.r[n] = if n == 15 { value & !1 } else { value };
    }

    /// The composite `xPSR`: flags, GE, IT bits, `T` set, exception number 0.
    #[must_use]
    pub fn xpsr(&self) -> u32 {
        self.state.xpsr()
    }

    /// Writes the `xPSR`: flags, GE and IT state. The exception number is ignored.
    ///
    /// # Errors
    /// [`Stop::InvalidState`] when the `T` bit is clear: there is no Arm state to enter.
    pub fn set_xpsr(&mut self, value: u32) -> Result<(), Stop> {
        if value & (1 << 24) == 0 {
            return Err(Stop::InvalidState { target: value });
        }
        let it = (value >> 25 & 3) | (value >> 10 & 0x3F) << 2;
        self.state.apsr = value & crate::state::APSR_MASK;
        self.state.itstate = if it & 0xF == 0 { 0 } else { it as u8 };
        Ok(())
    }

    /// Retired cycles.
    #[must_use]
    pub fn cycles(&self) -> u64 {
        self.state.cycles
    }

    /// The complete state, for a savestate.
    #[must_use]
    pub fn state(&self) -> &State {
        &self.state
    }

    /// Restores a saved state.
    ///
    /// # Errors
    /// [`StateError::InvalidScalar`] when the state violates an invariant of the core.
    pub fn restore(&mut self, state: &State) -> Result<(), StateError> {
        state.validate()?;
        self.state = *state;
        Ok(())
    }

    /// Executes one instruction and returns its cycles in the active profile.
    ///
    /// # Errors
    /// Any [`Stop`]. [`Stop::Blocked`] leaves the retired-cycle counter and the architectural
    /// state untouched and the next step retries the same instruction; every other stop leaves
    /// the architectural state as it was before the instruction.
    pub fn step<B: Bus>(&mut self, bus: &mut B) -> Result<u32, Stop> {
        let pc = self.state.r[15];
        let cycles = self.state.cycles;
        let h1 = u32::from(bus.fetch16(&mut HostContext::new(&mut self.state.r, cycles), pc)?);
        let wide = h1 >> 11 >= 0b11101;
        let h2 = if wide {
            u32::from(bus.fetch16(
                &mut HostContext::new(&mut self.state.r, cycles),
                pc.wrapping_add(2),
            )?)
        } else {
            0
        };
        let len = if wide { 4 } else { 2 };
        let mut c = Ctx {
            st: self.state,
            bus,
            addr: pc,
            op: if wide { h1 << 16 | h2 } else { h1 },
            next: pc.wrapping_add(len),
            cy: 1,
            load_dest: NO_LOAD,
            in_it: self.state.itstate & 0xF != 0,
        };
        let it = c.st.itstate;
        let runs = !c.in_it || cond_passed(u32::from(it >> 4), c.st.apsr);
        if runs {
            if wide {
                exec32(&mut c, h1, h2)?;
            } else {
                exec16(&mut c, h1)?;
            }
        } else {
            c.cy = 1;
        }
        if c.in_it {
            // ITAdvance: the block ends after the instruction that leaves ITSTATE<2:0> clear.
            c.st.itstate = if it & 7 == 0 {
                0
            } else {
                (it & 0xE0) | (it << 1 & 0x1F)
            };
        }
        let spent = match self.profile {
            Profile::Unit => 1,
            Profile::M4 => c.cy,
        };
        c.st.r[15] = c.next;
        c.st.last_load = if runs { c.load_dest } else { NO_LOAD };
        c.st.cycles += u64::from(spent);
        self.state = c.st;
        Ok(spent)
    }

    /// Steps until `budget` cycles are retired or an instruction stops the core. The last
    /// instruction may overshoot the budget.
    pub fn run<B: Bus>(&mut self, bus: &mut B, budget: u64) -> RunResult {
        let start = self.state.cycles;
        loop {
            let spent = self.state.cycles - start;
            if spent >= budget {
                return RunResult {
                    cycles: spent,
                    stop: None,
                };
            }
            if let Err(stop) = self.step(bus) {
                return RunResult {
                    cycles: self.state.cycles - start,
                    stop: Some(stop),
                };
            }
        }
    }
}
