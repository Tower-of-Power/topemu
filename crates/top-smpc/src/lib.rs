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
//! real-time clock. Reading of \[2].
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
//! SR with a peripheral data pass:
//!     bit 7  1                         bit 6  PDL: first peripheral data pass
//!     bit 5  NPE: more peripheral data remains
//!     bit 4  RESB: reset button is on
//!     bits 3..2  port 2 mode           bits 1..0  port 1 mode
//! SR with the status block:
//!     bit 7  0                         bit 6  1
//!     bit 5  PDE: peripheral data follows
//!     bit 4  RESB                      bits 3..0 not defined
//! ```
//!
//! ## Behaviour and quirks
//!
//! 1. **Command handshake.** Software waits for SF = 0, writes SF = 1, the
//!    parameters and then COMREG. The SMPC runs the command, writes the
//!    results, echoes the command code in OREG31 and clears SF. Official \[1].
//!    Any value written to SF sets it, a COMREG write during a command waits
//!    for its end, and a code that \[1] does not define only ends, with the
//!    echo if it is below 20h. Reading of \[3].
//! 2. **Durations.** \[1] table 2.1, p. 12, gives each command a maximum,
//!    see [`MAXIMUM_MICROSECONDS`], and restricts several commands to a
//!    window of the frame. The actual times are U-4850, so this crate carries
//!    a duration table supplied by the board.
//! 3. **Reset-class commands.** MSHON, SSHON, SSHOFF, SNDON, SNDOFF, CDON,
//!    CDOFF and SYSRES change reset lines; the board performs the effect.
//!    Official \[1].
//! 4. **Clock change.** CKCHG352 and CKCHG320 stop the slave SH-2, reset the
//!    video chips, the SCU and the SCSP, switch the clock generator and end
//!    with an NMI on the master SH-2. Official \[1]; the settling time is
//!    U-4851 (filed with the board).
//! 5. **INTBACK.** IREG0 selects the status block. IREG1 holds the
//!    peripheral options: bits 7..6 port 2 mode and bits 5..4 port 1 mode (0
//!    up to 15 bytes per peripheral, 1 up to 255, 3 none), bit 3 PEN
//!    (peripheral data wanted), bit 1 OPE (0 = optimised timing). IREG2 must
//!    be `F0h`. The status block is: OREG0 flags (bit 7 SETTIME was done,
//!    bit 6 the reset button is disabled), OREG1..7 the clock (year high and
//!    low in BCD, weekday with Sunday 0 and month in hexadecimal, day, hour,
//!    minute and second in BCD), OREG8 the cartridge code, OREG9 the area
//!    code, OREG10 (bit 6 DOTSEL, 1 = 352-dot clock; bit 3 MSHNMI, bit 1
//!    SYSRES, bit 0 SNDRES; bits 5, 4 and 2 read 1), OREG11 (bit 6 CDRES),
//!    each the level of an active-low line, so 1 = not in reset (the level is
//!    a reading of \[3]),
//!    OREG12..15 the battery-kept memory. Peripheral data then follows in
//!    passes of at most 32 bytes, each ending with the system manager
//!    interrupt; a pass may overwrite OREG31. Software asks for the next pass
//!    by changing the value of the continue bit (IREG0 bit 7) or stops by
//!    writing the break bit (bit 6). Official \[1]. The continue bit is
//!    compared with 1 for the first request and then with the opposite value
//!    each time. Reading of \[3].
//! 6. **Peripheral data format.** Per port: one byte with the multitap
//!    type in the high nibble and the connector count in the low nibble,
//!    then per peripheral one byte with the type in the high nibble and the
//!    data size in the low nibble, then the data. Official \[1].
//! 7. **Area codes.** 1 Japan, 2 Asia NTSC, 4 North America, 5 Central and
//!    South America NTSC, 6 Korea, A Asia PAL, C Europe PAL, D Central and
//!    South America PAL. Official \[1].
//! 8. **Reset button.** With RESENAB the button raises NMI on the master
//!    SH-2; with RESDISA it only shows in SR. Power-on state: disabled. SR
//!    shows the button as it was at the last start of a vertical blank.
//!    Official \[1]. The NMI comes once per press, at the third blank with the
//!    button down. Reading of \[3].
//! 9. **Port pins.** With its IOSEL bit clear a port is driven by the SMPC,
//!    which leaves it as an input between collections; with the bit set it is
//!    driven by PDR and DDR. PDR reads the level on the pins either way, so
//!    the software latch does not show in SMPC control mode. Official \[1]
//!    for the modes; the read is a reading of \[3].
//! 10. **External latch.** With an EXLE bit set, a low level on pin 6 of the
//!     port latches the counters of the VDP2 and raises the pad interrupt of
//!     the SCU. Official \[1]; the or of both ports is a reading of \[3].
//! 11. **Identification.** The SMPC reads the data pins with TH high and with
//!     TH low and makes a 4-bit type of them. Bh is the control pad, read with
//!     the four levels of TH and TR. 3h and 5h speak a handshake: the SMPC
//!     changes TR, the device answers with the same level on TL and four bits.
//!     The first byte is the identifier; type 4 there is a multitap and its
//!     number of taps follows in four bits. Any other type is reported as a
//!     port status with no connector; an empty port gives F0h. Results official
//!     \[1]; the wire protocol is a reading of \[3].
//! 12. **Collection time.** Collection starts after the vertical blank. With
//!     OPE = 0 it starts later, so that it ends shortly before the next blank,
//!     from the time that the last one took. A new blank stops a collection
//!     that is not over, and so does one that begins while the command runs.
//!     Official \[1] pp. 55-57 for the scheme (it gives 1 ms of margin); the
//!     margin used here, 1.25 ms, and the stop are readings of \[3].
//! 13. **Extension size.** A device with more than 15 data bytes adds a size
//!     byte in the 255-byte mode (official \[1] p. 71). No device model has
//!     more than 15, so the 255-byte mode works like the 15-byte mode here.
//!
//! 14. **Clock.** SETTIME takes year, weekday and month, day, hour, minute and
//!     second in the form of OREG1 to OREG7. A cold reset sets Friday
//!     1993-12-31 23:59:59 and marks the clock as not set. Leap years are right
//!     until 2099. Official \[1] p. 46. SETTIME starts a new second. Reading of
//!     \[3].
//! 15. **Battery.** It keeps the clock, which is the seven bytes and the mark
//!     that SETTIME was done, and the four bytes of SETSMEM, which are no part
//!     of the clock. Official \[1].
//! 16. **Start.** The clock takes its first date from the session and never
//!     reads another clock (ADR-0069). A date given by the session counts as
//!     set, so the console does not ask for it. A choice.
//!
//! ## Known unknowns
//!
//! - U-4850: command durations and the timing of INTBACK passes.
//! - U-4853: dates that do not exist, and the years after 2099.
//!
//! ## References
//!
//! 1. Sega, *SMPC User's Manual*, document ST-169-R1-072694: register map,
//!    command reference, INTBACK and peripheral data chapters.
//! 2. Tower of Power, `docs/research/saturn/README.md` §7 and §10.
//! 3. Mednafen, Saturn module, `src/ss/smpc.cpp`: read for behaviour that
//!    \[1] leaves open.
#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

pub mod intback;
pub mod port;
pub mod rtc;

use intback::{Next, RESULT_BYTES, duration, step};
use port::Ports;
use top_state::{MemBlock, StateError, Stateful, pod_struct};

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
/// IREG0 bit 7 during INTBACK: a change of its value asks for the next pass.
const INTBACK_CONTINUE: u8 = 0x80;
/// IREG0 bit 6 during INTBACK: writing 1 ends the command.
const INTBACK_BREAK: u8 = 0x40;
/// Largest peripheral data pass, in bytes.
pub const PASS_BYTES: usize = 32;

/// The longest time each command may take, in microseconds, in the order of
/// [`Command::ALL`]. The entries of 100,000 stand for "100 ms + a", where \[1]
/// leaves the addition open. Official \[1] table 2.1, p. 12.
pub const MAXIMUM_MICROSECONDS: [u32; 16] = [
    30, 30, 30, 30, 30, 40, 40, 100_000, 100_000, 100_000, 320_000, 70, 40, 30, 30, 30,
];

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

/// What the SMPC sees of the board when a command ends.
#[allow(clippy::struct_excessive_bools, reason = "independent signals")]
#[derive(Clone, Copy, Debug, Default)]
pub struct Inputs {
    /// The system clock is the 352-dot one (DOTSEL).
    pub dots_352: bool,
    /// The sound processor is held in reset (SNDRES).
    pub sound_reset: bool,
    /// The CD block is held in reset (CDRES).
    pub cd_reset: bool,
    /// Cartridge code, 2 bits.
    pub cartridge: u8,
}

/// Board identity of the fitted SMPC.
#[derive(Clone, Copy, Debug)]
pub struct Config {
    pub area: Area,
    /// Duration of each command in SMPC clock periods (4 MHz), indexed by
    /// [`Command::index`]. \[1] gives ranges only (U-4850); the board
    /// profile carries the values of the reference. The entry of INTBACK is
    /// the time to the status block; [`intback::time`] has the rest.
    pub durations: [u32; 16],
}

/// Complete register and latch state.
#[allow(clippy::struct_excessive_bools, reason = "independent chip latches")]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SmpcState {
    pub ireg: [u8; IREGS],
    pub oreg: [u8; OREGS],
    /// The command that runs or ran last.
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
    /// The clock as INTBACK reports it in OREG1 to OREG7, year high first:
    /// BCD, except the third byte, which holds weekday and month.
    pub clock: [u8; 7],
    /// 32,768 Hz periods since the clock last advanced one second.
    pub clock_phase: u16,
    /// Battery-kept memory.
    pub memory: [u8; 4],
    /// A command is running and ends after this many SMPC clock periods.
    pub remaining: u32,
    /// Where the program is, see `intback::step`.
    pub step: u8,
    /// A command written while another runs.
    pub next_command: u8,
    pub command_waits: bool,
    /// The vertical blank signal.
    pub blank: bool,
    /// A blank began while a command ran.
    pub blank_pending: bool,
    /// Blanks with the reset button held, up to 3; 4 after its NMI.
    pub button_blanks: u8,
    /// The levels and directions that the SMPC itself puts on each port.
    pub own_pdr: [u8; 2],
    pub own_ddr: [u8; 2],
    /// The levels on the pins of each port.
    pub pins: [u8; 2],
    /// The value of the continue bit that asks for the next pass.
    pub next_continue: bool,
    /// The port that is read, 2 after both.
    pub port: u8,
    /// Passes begun in this INTBACK.
    pub passes: u8,
    /// Next half of an output register, 0 to 63.
    pub position: u8,
    /// Data pins at the two identification reads.
    pub reads: [u8; 2],
    /// The byte that comes in.
    pub received: u8,
    /// Type of the device, 4 bits.
    pub kind: u8,
    /// What comes in next, see `intback::expect`.
    pub expect: u8,
    /// The port status byte of the results.
    pub port_status: u8,
    /// The device behind a multitap that is read.
    pub tap: u8,
    /// Data bytes to come from the device.
    pub data_left: u8,
    /// The results of a device before they go to the output registers.
    pub result: [u8; RESULT_BYTES],
    /// Bytes in `result`.
    pub filled: u8,
    /// Halves of `result` that are out.
    pub sent: u8,
    /// SMPC clock periods since the start of the last vertical blank.
    pub frame_time: u32,
    /// `frame_time` when the collection started.
    pub started_at: u32,
    /// How long the last optimised collection took, or 0.
    pub collection_time: u32,
    /// `frame_time` at which the next optimised collection starts.
    pub start_at: u32,
    /// How many times SETTIME loaded the date (ADR-0069 K3).
    pub date_writes: u64,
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
    16 => step: u8,
    17 => next_command: u8,
    18 => command_waits: bool,
    19 => blank: bool,
    20 => blank_pending: bool,
    21 => button_blanks: u8,
    22 => own_pdr: [u8; 2],
    23 => own_ddr: [u8; 2],
    24 => pins: [u8; 2],
    25 => next_continue: bool,
    26 => port: u8,
    27 => passes: u8,
    28 => position: u8,
    29 => reads: [u8; 2],
    30 => received: u8,
    31 => kind: u8,
    32 => expect: u8,
    33 => port_status: u8,
    34 => tap: u8,
    35 => data_left: u8,
    36 => result: [u8; RESULT_BYTES],
    37 => filled: u8,
    38 => sent: u8,
    39 => frame_time: u32,
    40 => started_at: u32,
    41 => collection_time: u32,
    42 => start_at: u32,
    43 => date_writes: u64,
});

impl SmpcState {
    /// State after a cold reset. The session gives the date and the memory
    /// with [`Smpc::start`].
    #[must_use]
    pub const fn power_on() -> Self {
        Self {
            ireg: [0; IREGS],
            oreg: [0; OREGS],
            comreg: 0,
            sr: 0,
            busy: false,
            pdr: [0; 2],
            ddr: [0; 2],
            iosel: 0,
            exle: 0,
            reset_enabled: false,
            clock_set: false,
            clock: rtc::COLD,
            clock_phase: 0,
            memory: [0; 4],
            remaining: 0,
            step: 0,
            next_command: 0,
            command_waits: false,
            blank: false,
            blank_pending: false,
            button_blanks: 0,
            own_pdr: [0; 2],
            own_ddr: [0; 2],
            pins: [port::PINS; 2],
            next_continue: false,
            port: 0,
            passes: 0,
            position: 0,
            reads: [0; 2],
            received: 0,
            kind: 0,
            expect: 0,
            port_status: 0,
            tap: 0,
            data_left: 0,
            result: [0; RESULT_BYTES],
            filled: 0,
            sent: 0,
            frame_time: 0,
            started_at: 0,
            collection_time: 0,
            start_at: 0,
            date_writes: 0,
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

    /// Power off and on again: everything but the battery-kept clock and
    /// memory starts afresh.
    pub fn power_cycle(&mut self) {
        let SmpcState {
            clock_set,
            clock,
            clock_phase,
            memory,
            date_writes,
            ..
        } = self.state;
        self.state = SmpcState {
            clock_set,
            clock,
            clock_phase,
            memory,
            date_writes,
            ..SmpcState::power_on()
        };
    }

    /// Byte read at `offset` (0 to `7Fh`). Even offsets and write-only
    /// registers return `None`; the board decides the bus value (U-4801).
    #[must_use]
    pub fn read(&self, offset: u32) -> Option<u8> {
        let s = &self.state;
        match offset {
            0x21..=0x5F if offset & 1 == 1 => Some(s.oreg[((offset - reg::OREG0) / 2) as usize]),
            reg::SR => Some(s.sr),
            reg::SF => Some(u8::from(s.busy)),
            reg::PDR1 => Some(s.pins[0]),
            reg::PDR2 => Some(s.pins[1]),
            _ => None,
        }
    }

    /// Byte write at `offset`. A write to COMREG starts the command; its
    /// effect is reported by [`Smpc::advance`] when the duration has passed.
    pub fn write(&mut self, offset: u32, value: u8, ports: &mut impl Ports) {
        let s = &mut self.state;
        match offset {
            0x01..=0x0D if offset & 1 == 1 => {
                s.ireg[((offset - reg::IREG0) / 2) as usize] = value;
            }
            reg::COMREG => {
                s.next_command = value;
                s.command_waits = true;
                if s.step == step::IDLE {
                    Self::take_command(s, &self.config);
                }
            }
            reg::SF => s.busy = true,
            reg::PDR1 => s.pdr[0] = value & port::PINS,
            reg::PDR2 => s.pdr[1] = value & port::PINS,
            reg::DDR1 => s.ddr[0] = value & port::PINS,
            reg::DDR2 => s.ddr[1] = value & port::PINS,
            reg::IOSEL => s.iosel = value & 3,
            reg::EXLE => s.exle = value & 3,
            _ => {}
        }
        if (reg::PDR1..=reg::IOSEL).contains(&offset) {
            self.refresh_ports(ports);
        }
    }

    /// Take the waiting command.
    fn take_command(s: &mut SmpcState, config: &Config) {
        s.command_waits = false;
        s.blank_pending = false;
        s.comreg = s.next_command;
        s.step = step::COMMAND;
        s.remaining = duration(Command::from_code(s.comreg), s.ireg[0], &config.durations);
    }

    /// The vertical blank signal changes. The board calls it at both edges,
    /// with the reset button as it is. Returns the NMI of the button.
    pub fn set_blank(&mut self, blank: bool, reset_button: bool) -> Effect {
        let s = &mut self.state;
        let begins = blank && !s.blank;
        s.blank = blank;
        if !begins {
            return Effect::None;
        }
        s.begin_frame();
        s.sr = s.sr & !0x10 | u8::from(reset_button) << 4;
        if !reset_button {
            s.button_blanks = 0;
        } else if s.button_blanks < 3 {
            s.button_blanks += 1;
        }
        if s.button_blanks == 3 && s.reset_enabled {
            s.button_blanks = 4;
            return Effect::Nmi;
        }
        Effect::None
    }

    /// SMPC clock periods until the program does something by itself, or
    /// `None` while it waits for a command, the blank, software or a device.
    #[must_use]
    pub const fn next_event(&self) -> Option<u32> {
        if self.state.remaining == 0 {
            None
        } else {
            Some(self.state.remaining)
        }
    }

    /// Advance by `periods` SMPC clock periods and return the effect of a
    /// command that ended in the interval. At most one effect comes from a call:
    /// a board that needs its exact time advances by [`Smpc::next_event`] at
    /// most. After a write, a change of the blank or of the pins, a call with
    /// 0 lets the program see it. The clock has its own crystal, see
    /// [`Smpc::advance_clock`].
    pub fn advance(&mut self, periods: u32, inputs: Inputs, ports: &mut impl Ports) -> Effect {
        let mut left = periods;
        loop {
            let s = &mut self.state;
            let run = s.remaining.min(left);
            s.remaining -= run;
            s.frame_time = s.frame_time.saturating_add(run);
            left -= run;
            if s.remaining != 0 {
                return Effect::None;
            }
            let next = match s.step {
                step::IDLE if s.command_waits => {
                    Self::take_command(s, &self.config);
                    Next::Run
                }
                step::IDLE => Next::Wait,
                step::COMMAND => Self::end(s, self.config.area, inputs),
                _ => s.collect(ports),
            };
            let effect = match next {
                Next::Run => continue,
                Next::Wait => Effect::None,
                Next::Effect(effect) => effect,
            };
            s.frame_time = s.frame_time.saturating_add(left);
            return effect;
        }
    }

    /// The duration of a command is over.
    fn end(s: &mut SmpcState, area: Area, inputs: Inputs) -> Next {
        if s.comreg < 0x20 {
            s.oreg[OREGS - 1] = s.comreg;
        }
        let command = Command::from_code(s.comreg);
        if command == Some(Command::Intback) {
            return s.start_intback(area, inputs);
        }
        s.finish();
        let effect = match command {
            Some(Command::Mshon) => Effect::Master(true),
            Some(Command::Sshon) => Effect::Slave(true),
            Some(Command::Sshoff) => Effect::Slave(false),
            Some(Command::Sndon) => Effect::Sound(true),
            Some(Command::Sndoff) => Effect::Sound(false),
            Some(Command::Cdon) => Effect::CdBlock(true),
            Some(Command::Cdoff) => Effect::CdBlock(false),
            Some(Command::Sysres) => Effect::SystemReset,
            Some(Command::Ckchg352) => Effect::ClockChange(true),
            Some(Command::Ckchg320) => Effect::ClockChange(false),
            Some(Command::Nmireq) => Effect::Nmi,
            Some(Command::Resenab) => {
                s.reset_enabled = true;
                Effect::None
            }
            Some(Command::Resdisa) => {
                s.reset_enabled = false;
                Effect::None
            }
            Some(Command::Setsmem) => {
                s.memory = [s.ireg[0], s.ireg[1], s.ireg[2], s.ireg[3]];
                Effect::None
            }
            Some(Command::Settime) => {
                s.set_clock(s.ireg);
                Effect::None
            }
            // INTBACK took its own path above.
            Some(Command::Intback) | None => Effect::None,
        };
        if effect == Effect::None {
            Next::Run
        } else {
            Next::Effect(effect)
        }
    }
}

impl Stateful for Smpc {
    type Scalars = SmpcState;
    type Config = Config;
    const CHUNK: [u8; 4] = *b"SASM";
    const VERSION: u16 = 2;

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
        let levels = [st.pdr, st.ddr, st.own_pdr, st.own_ddr, st.pins];
        let ports_fit = levels.as_flattened().iter().all(|byte| byte & 0x80 == 0);
        if ports_fit
            && st.program_valid()
            && st.button_blanks <= 4
            && st.iosel <= 3
            && st.exle <= 3
            && st.clock_phase < rtc::HZ
            && rtc::exists(st.clock)
        {
            Ok(())
        } else {
            Err(StateError::InvalidScalar)
        }
    }

    fn blocks<F: FnMut(&MemBlock)>(&self, _f: F) {}

    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, _f: F) {}
}

#[cfg(test)]
mod port_tests;
#[cfg(test)]
mod rtc_tests;
#[cfg(test)]
mod tests;
