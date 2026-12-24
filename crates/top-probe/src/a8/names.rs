// SPDX-License-Identifier: MPL-2.0
//! XEGS debugger vocabulary. The chip select and mirror masks are those in
//! the board's address map. Read and write names stay distinct. OS names
//! are the documented application-facing locations in the XL/XE OS workspace.
//! The table names variable bases and individual fields of documented tables.
//!
//! References
//! - XEGS map and PIA order: `crates/top-machine-a8/src/lib.rs:25`.
//! - GTIA register map: `crates/top-gtia/src/lib.rs:93`.
//! - POKEY register map: `crates/top-pokey/src/lib.rs:24`.
//! - ANTIC register map: `crates/top-antic/src/lib.rs:17`.
//! - Atari XL Operating System Manual addendum, system address equates,
//!   <https://seriouscomputerist.atariverse.com/media/pdf/book/Atari%20XL%20Addendum%20-%20Operating%20System%20Manual.pdf#page=48>.
//! - Atari System Reference Manual, Appendix B, "OS Equates",
//!   <https://www.atarionline.pl/biblioteka/materialy_ksiazkowe/Atari%20System%20Reference%20Manual.pdf#page=141>.

const GTIA_READ: [&str; 32] = [
    "M0PF", "M1PF", "M2PF", "M3PF", "P0PF", "P1PF", "P2PF", "P3PF", "M0PL", "M1PL", "M2PL", "M3PL",
    "P0PL", "P1PL", "P2PL", "P3PL", "TRIG0", "TRIG1", "TRIG2", "TRIG3", "PAL", "", "", "", "", "",
    "", "", "", "", "", "CONSOL",
];
const GTIA_WRITE: [&str; 32] = [
    "HPOSP0", "HPOSP1", "HPOSP2", "HPOSP3", "HPOSM0", "HPOSM1", "HPOSM2", "HPOSM3", "SIZEP0",
    "SIZEP1", "SIZEP2", "SIZEP3", "SIZEM", "GRAFP0", "GRAFP1", "GRAFP2", "GRAFP3", "GRAFM",
    "COLPM0", "COLPM1", "COLPM2", "COLPM3", "COLPF0", "COLPF1", "COLPF2", "COLPF3", "COLBK",
    "PRIOR", "VDELAY", "GRACTL", "HITCLR", "CONSOL",
];
const POKEY_READ: [&str; 16] = [
    "POT0", "POT1", "POT2", "POT3", "POT4", "POT5", "POT6", "POT7", "ALLPOT", "KBCODE", "RANDOM",
    "", "", "SERIN", "IRQST", "SKSTAT",
];
const POKEY_WRITE: [&str; 16] = [
    "AUDF1", "AUDC1", "AUDF2", "AUDC2", "AUDF3", "AUDC3", "AUDF4", "AUDC4", "AUDCTL", "STIMER",
    "SKRES", "POTGO", "", "SEROUT", "IRQEN", "SKCTL",
];
const PIA: [&str; 4] = ["PORTA", "PORTB", "PACTL", "PBCTL"];
const ANTIC_READ: [&str; 16] = [
    "", "", "", "", "", "", "", "", "", "", "", "VCOUNT", "PENH", "PENV", "", "NMIST",
];
const ANTIC_WRITE: [&str; 16] = [
    "DMACTL", "CHACTL", "DLISTL", "DLISTH", "HSCROL", "VSCROL", "", "PMBASE", "", "CHBASE",
    "WSYNC", "", "", "", "NMIEN", "NMIRES",
];

/// The hardware name for the direction of a CPU access, including mirrors.
#[must_use]
pub fn register_name(address: u16, write: bool) -> Option<&'static str> {
    let (registers, mask): (&[&str], u16) = match (address >> 8, write) {
        (0xd0, false) => (&GTIA_READ, 0x1f),
        (0xd0, true) => (&GTIA_WRITE, 0x1f),
        (0xd2, false) => (&POKEY_READ, 0x0f),
        (0xd2, true) => (&POKEY_WRITE, 0x0f),
        (0xd3, _) => (&PIA, 0x03),
        (0xd4, false) => (&ANTIC_READ, 0x0f),
        (0xd4, true) => (&ANTIC_WRITE, 0x0f),
        _ => return None,
    };
    let name = registers[usize::from(address & mask)];
    (!name.is_empty()).then_some(name)
}

const IOCB: [&str; 8] = [
    "IOCB0", "IOCB1", "IOCB2", "IOCB3", "IOCB4", "IOCB5", "IOCB6", "IOCB7",
];

/// A documented OS variable or entry in an OS-managed table.
#[must_use]
pub fn os_variable(address: u16) -> Option<&'static str> {
    Some(match address {
        0x0008 => "WARMST",
        0x0009 => "BOOT",
        0x000a => "DOSVEC",
        0x000c => "DOSINI",
        0x000e => "APPMHI",
        0x0010 => "POKMSK",
        0x0011 => "BRKKEY",
        0x0012 => "RTCLOK",
        0x0014 => "RTCLOK+2",
        0x0015 => "BUFADR",
        0x0020 => "ZIOCB",
        0x0041 => "SOUNDR",
        0x0042 => "CRITIC",
        0x004d => "ATRACT",
        0x004e => "DRKMSK",
        0x004f => "COLRSH",
        0x0052 => "LMARGN",
        0x0053 => "RMARGN",
        0x0054 => "ROWCRS",
        0x0055 => "COLCRS",
        0x0057 => "DINDEX",
        0x0058 => "SAVMSC",
        0x006a => "RAMTOP",
        0x006b => "BUFCNT",
        0x0200 => "VDSLST",
        0x0202 => "VPRCED",
        0x0204 => "VINTER",
        0x0206 => "VBREAK",
        0x0208 => "VKEYBD",
        0x020a => "VSERIN",
        0x020c => "VSEROR",
        0x020e => "VSEROC",
        0x0210 => "VTIMR1",
        0x0212 => "VTIMR2",
        0x0214 => "VTIMR4",
        0x0216 => "VIMIRQ",
        0x0218 => "CDTMV1",
        0x021a => "CDTMV2",
        0x021c => "CDTMV3",
        0x021e => "CDTMV4",
        0x0220 => "CDTMV5",
        0x0222 => "VVBLKI",
        0x0224 => "VVBLKD",
        0x0226 => "CDTMA1",
        0x0228 => "CDTMA2",
        0x022a => "CDTMF3",
        0x022c => "CDTMF4",
        0x022e => "CDTMF5",
        0x022f => "SDMCTL",
        0x0230 => "SDLSTL",
        0x0231 => "SDLSTH",
        0x0232 => "SSKCTL",
        0x026b => "CHSALT",
        0x026d => "KEYDIS",
        0x026f => "GPRIOR",
        0x0270 => "PADDL0",
        0x0271 => "PADDL1",
        0x0272 => "PADDL2",
        0x0273 => "PADDL3",
        0x0278 => "STICK0",
        0x0279 => "STICK1",
        0x027c => "PTRIG0",
        0x027d => "PTRIG1",
        0x027e => "PTRIG2",
        0x027f => "PTRIG3",
        0x0284 => "STRIG0",
        0x0285 => "STRIG1",
        0x02be => "SHFLOK",
        0x02c0 => "PCOLR0",
        0x02c1 => "PCOLR1",
        0x02c2 => "PCOLR2",
        0x02c3 => "PCOLR3",
        0x02c4 => "COLOR0",
        0x02c5 => "COLOR1",
        0x02c6 => "COLOR2",
        0x02c7 => "COLOR3",
        0x02c8 => "COLOR4",
        0x02dc => "HELPFG",
        0x02e4 => "RAMSIZ",
        0x02e5 => "MEMTOP",
        0x02e7 => "MEMLO",
        0x02f0 => "CRSINH",
        0x02f2 => "CH1",
        0x02f3 => "CHACT",
        0x02f4 => "CHBAS",
        0x02fc => "CH",
        0x02fd => "FILDAT",
        0x0300 => "DCB",
        0x031a => "HATABS",
        0x0340..=0x03b0 if address.trailing_zeros() >= 4 => {
            IOCB[usize::from((address - 0x0340) >> 4)]
        }
        _ => return None,
    })
}
