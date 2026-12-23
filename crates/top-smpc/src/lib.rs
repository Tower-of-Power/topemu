// SPDX-License-Identifier: MPL-2.0
//! # Sega Saturn System Manager and Peripheral Control (SMPC, Sega 315-5744)
//!
//! ## Used in
//!
//! Sega Saturn, all console models.
//!
//! ## Overview
//!
//! A 4-bit microcontroller with its own program. It holds the other
//! processors in reset and releases them, switches the system clock, keeps
//! the real-time clock and four bytes of battery-kept memory, reads the
//! peripherals on the two control ports and reports the reset button.
//! The main processors see it as byte registers at odd addresses and drive it
//! with commands. Its program is not public, so this crate models the
//! commands and their results (plan decision D8). Official \[1].
//!
//! Clocks: a 4 MHz resonator for the program and a 32,768 Hz crystal for the
//! real-time clock. Reading of \[1], page owed.
//!
//! ## Register / port map
//!
//! Offsets from the SMPC base (CPU address `0010_0000h`). Only the odd
//! bytes exist. Official \[1].
//!
//! ```text
//! 01..0D  IREG0..IREG6   command parameters (write)
//! 1F      COMREG         command (write)
//! 21..5F  OREG0..OREG31  command results (read)
//! 61      SR             status (read)
//! 63      SF             bit 0: command in progress (set by software before
//!                        a command, cleared by the SMPC when it ends)
//! 75      PDR1           port 1 data, 7 bits
//! 77      PDR2           port 2 data, 7 bits
//! 79      DDR1           port 1 direction, 1 = output
//! 7B      DDR2           port 2 direction
//! 7D      IOSEL          bit 0 port 1, bit 1 port 2: 0 = SMPC control,
//!                        1 = direct (software drives the pins)
//! 7F      EXLE           bit 0 port 1, bit 1 port 2: pin 6 of the port
//!                        latches the VDP2 counters (light gun)
//!
//! SR  bit 7  1 (fixed)                 bit 6  PDL: first peripheral data pass
//!     bit 5  NPE: more peripheral data remains
//!     bit 4  RESB: reset button state at the last INTBACK
//!     bits 3..2  port 2 mode           bits 1..0  port 1 mode
//! ```
//!
//! ## Behaviour and quirks
//!
//! 1. **Command handshake.** Software waits for SF = 0, writes SF = 1, the
//!    parameters and then COMREG. The SMPC runs the command, writes the
//!    results, echoes the command code in OREG31 and clears SF. Official \[1].
//! 2. **Durations.** \[1] gives each command a time range, not a value, and
//!    restricts several commands to a window after V-blank-in: U-4850. This
//!    crate carries a duration table supplied by the board.
//! 3. **Reset-class commands.** MSHON, SSHON, SSHOFF, SNDON, SNDOFF, CDON,
//!    CDOFF and SYSRES change reset lines; the board performs the effect.
//!    Official \[1].
//! 4. **Clock change.** CKCHG352 and CKCHG320 stop the slave SH-2, reset the
//!    video chips, the SCU and the SCSP, switch the clock generator and end
//!    with an NMI on the master SH-2. Official \[1]; the settling time is
//!    U-4851 (filed with the board).
//! 5. **INTBACK.** IREG0 selects the status block, IREG1 the peripheral
//!    options (port modes, optimisation, peripheral data enable) and IREG2
//!    must be `F0h`. The status block is: OREG0 flags (bit 7 SETTIME was never
//!    done, bit 6 reset button masked), OREG1..7 the clock in BCD (year
//!    high, year low, weekday and month, day, hour, minute, second), OREG8
//!    the cartridge code, OREG9 the area code, OREG10 and OREG11 system
//!    status, OREG12..15 the battery-kept memory. Peripheral data then
//!    follows in passes of at most 32 bytes, each ending with the system
//!    manager interrupt; software asks for the next pass by writing the
//!    continue bit (IREG0 bit 7) or stops with the break bit (bit 6).
//!    Official \[1], field positions to be confirmed with the page open.
//! 6. **Peripheral data format.** Per port: one byte with the multitap
//!    type in the high nibble and the connector count in the low nibble,
//!    then per peripheral one byte with the type in the high nibble and the
//!    data size in the low nibble, then the data. Official \[1]; identifier
//!    values are confirmed in research ticket R-09.
//! 7. **Area codes.** 1 Japan, 2 Asia NTSC, 4 North America, 5 Central and
//!    South America NTSC, 6 Korea, A Asia PAL, C Europe PAL, D Central and
//!    South America PAL. Official \[1].
//! 8. **Reset button.** With RESENAB the button raises NMI on the master
//!    SH-2; with RESDISA it only shows in SR. Power-on state: disabled.
//!    Official \[1].
//!
//! ## Known unknowns
//!
//! - U-4850: command durations and the timing of INTBACK passes.
//!
//! ## References
//!
//! 1. Sega, *SMPC User's Manual*: register map, command reference, INTBACK
//!    and peripheral data chapters. Page numbers are owed (research ticket
//!    R-01 in `docs/research/saturn/plan.md`).
//! 2. Tower of Power, `docs/research/saturn/README.md` §7 and §10.
#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

use top_state::{StateError, Stateful, pod_struct};

/// Register offsets from the SMPC base.
pub mod reg {
    /// IREG`n` is at `IREG0 + 2 * n`, `n` in 0..=6.
    pub const IREG0: u32 = 0x01;
    pub const COMREG: u32 = 0x1F;
    /// OREG`n` is at `OREG0 + 2 * n`, `n` in 0..=31.
    pub const OREG0: u32 = 0x21;
    pub const SR: u32 = 0x61;
    pub const SF: u32 = 0x63;
    pub const PDR1: u32 = 0x75;
    pub const PDR2: u32 = 0x77;
    pub const DDR1: u32 = 0x79;
    pub const DDR2: u32 = 0x7B;
    pub const IOSEL: u32 = 0x7D;
    pub const EXLE: u32 = 0x7F;
}

/// Number of input registers.
pub const IREGS: usize = 7;
/// Number of output registers.
pub const OREGS: usize = 32;
/// Largest peripheral data pass, in bytes.
pub const PASS_BYTES: usize = 32;

/// Command codes. Official \[1].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Command {
    /// Master SH-2 on.
    Mshon = 0x00,
    /// Slave SH-2 on.
    Sshon = 0x02,
    /// Slave SH-2 off.
    Sshoff = 0x03,
    /// Sound processor on.
    Sndon = 0x06,
    /// Sound processor off.
    Sndoff = 0x07,
    /// CD block on.
    Cdon = 0x08,
    /// CD block off.
    Cdoff = 0x09,
    /// Reset the whole system.
    Sysres = 0x0D,
    /// Switch to the 352-dot system clock.
    Ckchg352 = 0x0E,
    /// Switch to the 320-dot system clock.
    Ckchg320 = 0x0F,
    /// Report status and peripheral data.
    Intback = 0x10,
    /// Set the real-time clock from IREG0..6.
    Settime = 0x16,
    /// Store IREG0..3 in the battery-kept memory.
    Setsmem = 0x17,
    /// Raise NMI on the master SH-2.
    Nmireq = 0x18,
    /// Let the reset button raise NMI.
    Resenab = 0x19,
    /// Stop the reset button from raising NMI.
    Resdisa = 0x1A,
}

impl Command {
    /// Every command, in code order.
    pub const ALL: [Self; 16] = [
        Self::Mshon,
        Self::Sshon,
        Self::Sshoff,
        Self::Sndon,
        Self::Sndoff,
        Self::Cdon,
        Self::Cdoff,
        Self::Sysres,
        Self::Ckchg352,
        Self::Ckchg320,
        Self::Intback,
        Self::Settime,
        Self::Setsmem,
        Self::Nmireq,
        Self::Resenab,
        Self::Resdisa,
    ];

    /// The command with this code, or `None` for a code \[1] does not define
    /// (what the SMPC does then is part of U-4850).
    #[must_use]
    pub fn from_code(code: u8) -> Option<Self> {
        Self::ALL.into_iter().find(|command| *command as u8 == code)
    }

    /// Index into a per-command table such as [`Config::durations`].
    #[must_use]
    pub fn index(self) -> usize {
        Self::ALL
            .iter()
            .position(|command| *command == self)
            .unwrap_or(0)
    }
}

/// SMPC area codes. Official \[1].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Area {
    Japan = 0x1,
    AsiaNtsc = 0x2,
    NorthAmerica = 0x4,
    CentralSouthAmericaNtsc = 0x5,
    Korea = 0x6,
    AsiaPal = 0xA,
    EuropePal = 0xC,
    CentralSouthAmericaPal = 0xD,
}

impl Area {
    /// True for the areas whose consoles output 50 Hz video.
    #[must_use]
    pub const fn is_pal(self) -> bool {
        matches!(
            self,
            Self::AsiaPal | Self::EuropePal | Self::CentralSouthAmericaPal
        )
    }
}

/// What a finished command asks the board to do. The SMPC model changes
/// only its own registers.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Effect {
    None,
    /// Release (`true`) or hold (`false`) the reset of the master SH-2.
    Master(bool),
    /// Release or hold the reset of the slave SH-2.
    Slave(bool),
    /// Release or hold the reset of the sound processor.
    Sound(bool),
    /// Release or hold the reset of the CD block.
    CdBlock(bool),
    SystemReset,
    /// Switch the system clock; `true` selects the 352-dot clock.
    ClockChange(bool),
    /// Raise NMI on the master SH-2.
    Nmi,
    /// A peripheral data pass is ready: raise the system manager interrupt.
    SystemManagerInterrupt,
}

/// Board identity of the fitted SMPC.
#[derive(Clone, Copy, Debug)]
pub struct Config {
    pub area: Area,
    /// Duration of each command in SMPC clock periods (4 MHz), indexed by
    /// [`Command::index`]. \[1] gives ranges only (U-4850); the board
    /// profile carries the values of the reference.
    pub durations: [u32; 16],
}

/// Complete register and latch state.
#[allow(clippy::struct_excessive_bools, reason = "independent chip latches")]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SmpcState {
    pub ireg: [u8; IREGS],
    pub oreg: [u8; OREGS],
    /// The last command written, also while it runs.
    pub comreg: u8,
    pub sr: u8,
    /// SF bit 0.
    pub busy: bool,
    /// PDR output latches, 7 bits, port 1 then port 2.
    pub pdr: [u8; 2],
    /// DDR, 7 bits, port 1 then port 2.
    pub ddr: [u8; 2],
    /// IOSEL, 2 bits.
    pub iosel: u8,
    /// EXLE, 2 bits.
    pub exle: u8,
    /// The reset button raises NMI.
    pub reset_enabled: bool,
    /// SETTIME has been done since the battery was fitted.
    pub clock_set: bool,
    /// The clock as INTBACK reports it: seven BCD bytes, year high first.
    pub clock: [u8; 7],
    /// 32,768 Hz periods since the clock last advanced one second.
    pub clock_phase: u16,
    /// Battery-kept memory.
    pub memory: [u8; 4],
    /// A command is running and ends after this many SMPC clock periods.
    pub remaining: u32,
    /// An INTBACK is waiting for continue or break.
    pub intback_open: bool,
    /// Bytes of peripheral data already reported in this INTBACK.
    pub intback_sent: u16,
}

pod_struct!(SmpcState {
    1 => ireg: [u8; IREGS],
    2 => oreg: [u8; OREGS],
    3 => comreg: u8,
    4 => sr: u8,
    5 => busy: bool,
    6 => pdr: [u8; 2],
    7 => ddr: [u8; 2],
    8 => iosel: u8,
    9 => exle: u8,
    10 => reset_enabled: bool,
    11 => clock_set: bool,
    12 => clock: [u8; 7],
    13 => clock_phase: u16,
    14 => memory: [u8; 4],
    15 => remaining: u32,
    16 => intback_open: bool,
    17 => intback_sent: u16,
});

impl SmpcState {
    /// State at power-on with a fitted battery that never had SETTIME. The
    /// session supplies the real clock and memory afterwards (kernel gap G8).
    #[must_use]
    pub const fn power_on() -> Self {
        Self {
            ireg: [0; IREGS],
            oreg: [0; OREGS],
            comreg: 0,
            sr: 0x80,
            busy: false,
            pdr: [0; 2],
            ddr: [0; 2],
            iosel: 0,
            exle: 0,
            reset_enabled: false,
            clock_set: false,
            clock: [0x19, 0x94, 0x61, 0x01, 0, 0, 0],
            clock_phase: 0,
            memory: [0; 4],
            remaining: 0,
            intback_open: false,
            intback_sent: 0,
        }
    }
}

/// The System Manager and Peripheral Control.
#[derive(Clone, Debug)]
pub struct Smpc {
    config: Config,
    state: SmpcState,
}

impl Smpc {
    #[must_use]
    pub const fn new(config: Config) -> Self {
        Self {
            config,
            state: SmpcState::power_on(),
        }
    }

    #[must_use]
    pub const fn state(&self) -> &SmpcState {
        &self.state
    }

    /// Byte read at `offset` (0 to `7Fh`). Even offsets and write-only
    /// registers return `None`; the board decides the bus value (U-4801).
    /// `pins` are the levels on the two ports, 7 bits each, used when a pin
    /// is an input.
    #[must_use]
    pub fn read(&self, offset: u32, pins: [u8; 2]) -> Option<u8> {
        let s = &self.state;
        match offset {
            0x21..=0x5F if offset & 1 == 1 => Some(s.oreg[((offset - reg::OREG0) / 2) as usize]),
            reg::SR => Some(s.sr),
            reg::SF => Some(u8::from(s.busy)),
            reg::PDR1 => Some(Self::port(s, 0, pins[0])),
            reg::PDR2 => Some(Self::port(s, 1, pins[1])),
            _ => None,
        }
    }

    /// Output latch on output pins, external level on input pins.
    const fn port(s: &SmpcState, port: usize, pins: u8) -> u8 {
        (s.pdr[port] & s.ddr[port] | pins & !s.ddr[port]) & 0x7F
    }

    /// Byte write at `offset`. A write to COMREG starts the command; its
    /// effect is reported by [`Smpc::advance`] when the duration has passed.
    pub fn write(&mut self, offset: u32, value: u8) {
        let s = &mut self.state;
        match offset {
            0x01..=0x0D if offset & 1 == 1 => s.ireg[((offset - reg::IREG0) / 2) as usize] = value,
            reg::COMREG => {
                s.comreg = value;
                s.remaining = Command::from_code(value)
                    .map_or(1, |command| self.config.durations[command.index()].max(1));
            }
            reg::SF => s.busy = value & 1 != 0,
            reg::PDR1 => s.pdr[0] = value & 0x7F,
            reg::PDR2 => s.pdr[1] = value & 0x7F,
            reg::DDR1 => s.ddr[0] = value & 0x7F,
            reg::DDR2 => s.ddr[1] = value & 0x7F,
            reg::IOSEL => s.iosel = value & 3,
            reg::EXLE => s.exle = value & 3,
            _ => {}
        }
    }

    /// Advance by `periods` SMPC clock periods. Returns the effect of a
    /// command that ended in the interval.
    ///
    /// Only the commands whose result is fully given by \[1] complete here.
    /// INTBACK, SETTIME and the clock tick are plan tickets SMPC-04 and
    /// SMPC-05: until then INTBACK and SETTIME end with the command echo in
    /// OREG31 and nothing else, neither a status block nor peripheral data.
    pub fn advance(&mut self, periods: u32) -> Effect {
        let s = &mut self.state;
        if s.remaining == 0 {
            return Effect::None;
        }
        s.remaining = s.remaining.saturating_sub(periods);
        if s.remaining != 0 {
            return Effect::None;
        }
        s.oreg[OREGS - 1] = s.comreg;
        s.busy = false;
        let Some(command) = Command::from_code(s.comreg) else {
            return Effect::None;
        };
        match command {
            Command::Mshon => Effect::Master(true),
            Command::Sshon => Effect::Slave(true),
            Command::Sshoff => Effect::Slave(false),
            Command::Sndon => Effect::Sound(true),
            Command::Sndoff => Effect::Sound(false),
            Command::Cdon => Effect::CdBlock(true),
            Command::Cdoff => Effect::CdBlock(false),
            Command::Sysres => Effect::SystemReset,
            Command::Ckchg352 => Effect::ClockChange(true),
            Command::Ckchg320 => Effect::ClockChange(false),
            Command::Nmireq => Effect::Nmi,
            Command::Resenab => {
                s.reset_enabled = true;
                Effect::None
            }
            Command::Resdisa => {
                s.reset_enabled = false;
                Effect::None
            }
            Command::Setsmem => {
                s.memory = [s.ireg[0], s.ireg[1], s.ireg[2], s.ireg[3]];
                Effect::None
            }
            Command::Settime | Command::Intback => Effect::None,
        }
    }
}

impl Stateful for Smpc {
    type Scalars = SmpcState;
    type Config = Config;
    /// Provisional: the tag is assigned at integration (plan decision D16).
    const CHUNK: [u8; 4] = *b"SMPC";
    const VERSION: u16 = 1;

    fn config(&self) -> &Self::Config {
        &self.config
    }

    fn save_scalars(&self, out: &mut Self::Scalars) {
        *out = self.state;
    }

    fn load_scalars(&mut self, source: &Self::Scalars) {
        self.state = *source;
    }

    fn validate(st: &Self::Scalars, _: &Self::Config) -> Result<(), StateError> {
        let ports_fit = st.pdr.iter().chain(&st.ddr).all(|byte| byte & 0x80 == 0);
        if ports_fit
            && st.iosel <= 3
            && st.exle <= 3
            && st.sr & 0x80 != 0
            && st.clock_phase < 32_768
        {
            Ok(())
        } else {
            Err(StateError::InvalidScalar)
        }
    }
}
