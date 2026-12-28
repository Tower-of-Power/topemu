// SPDX-License-Identifier: MPL-2.0
//! Public assembly facade for TopEmu consumers.
//! It re-exports the emulation kernel and its current machine API.

#![no_std]
#![forbid(unsafe_code)]

pub use top_core::*;
pub use top_machine_a8 as a8;
pub use top_machine_arcade as arcade;
pub use top_machine_cd32 as cd32;
pub use top_machine_cdi as cdi;
pub use top_machine_channelf as channelf;
pub use top_machine_coleco as coleco;
pub use top_machine_cps_changer as cps_changer;
pub use top_machine_dc as dc;
pub use top_machine_gamecom as gamecom;
pub use top_machine_hyperscan as hyperscan;
pub use top_machine_intv as intv;
pub use top_machine_marty as marty;
pub use top_machine_n64 as n64;
pub use top_machine_odyssey as odyssey;
pub use top_machine_odyssey2 as odyssey2;
pub use top_machine_pippin as pippin;
pub use top_machine_psx as psx;
pub use top_machine_pyuta as pyuta;
pub use top_machine_saturn as saturn;
pub use top_machine_tdo as tdo;
pub use top_machine_tvboy as tvboy;
pub use top_machine_vb as vb;
pub use top_machine_wswan as wswan;
