// SPDX-License-Identifier: MPL-2.0
//! Family-owned debugger extensions.
//!
//! [`Probe`] keeps the capabilities every system shares: CPU, trace, CDL,
//! search and profiler. What belongs to one system family, or to one chip that
//! several families share, lives in that family's file under `family/`: an
//! extension trait (`JagProbeExt`) and a command enum (`JagCommand`).
//!
//! `with_families!` is the registration table. Each row generates:
//! - the accessors `Probe::jag_ext` and `Probe::jag_ext_mut`, which return
//!   `None` until a session overrides them with `Some(self)`;
//! - the variant `FamilyCommand::Jag`, reached through
//!   [`WorkspaceCommand::Family`](crate::WorkspaceCommand::Family).
//!
//! To add a debugger capability, edit only the family's file and the sessions
//! that implement it. Extension methods have no default body unless the
//! capability really varies between that family's sessions, so a forgotten
//! method fails to compile. To add a family, add its file, its `mod` line and
//! its row, all in sorted order. The `mod` lines are written out because
//! rustfmt does not find modules declared by a macro.

use super::{DebugError, Probe};

mod a2600;
mod a5200;
mod a7800;
mod a8;
mod channelf;
mod coleco;
mod dc;
mod gamecom;
mod gb;
mod gba;
mod gtia;
mod intv;
mod jag;
mod lspc;
mod lynx;
mod marty;
mod md;
mod n64;
mod neogeo;
mod nes;
mod ngcd;
mod ngp;
mod odyssey;
mod odyssey2;
mod pce;
mod pcfx;
mod pippin;
mod pokey;
mod psx;
mod pyuta;
mod saturn;
mod sms;
mod snes;
mod tdo;
#[cfg(test)]
mod test_double;
mod tvboy;
mod vb;
mod wswan;
mod ym2610;

/// The registration table: calls `$then!` with one row per family or shared chip.
///
/// Columns: module, command variant, shared accessor, mutable accessor,
/// extension trait, command enum.
macro_rules! with_families {
    ($then:ident) => {
        $then! {
            a2600, A2600, a2600_ext, a2600_ext_mut, A2600ProbeExt, A2600Command;
            a5200, A5200, a5200_ext, a5200_ext_mut, A5200ProbeExt, A5200Command;
            a7800, A7800, a7800_ext, a7800_ext_mut, A7800ProbeExt, A7800Command;
            a8, A8, a8_ext, a8_ext_mut, A8ProbeExt, A8Command;
            channelf, ChannelF, channelf_ext, channelf_ext_mut, ChannelFProbeExt, ChannelFCommand;
            coleco, Coleco, coleco_ext, coleco_ext_mut, ColecoProbeExt, ColecoCommand;
            dc, Dc, dc_ext, dc_ext_mut, DcProbeExt, DcCommand;
            gamecom, Gamecom, gamecom_ext, gamecom_ext_mut, GamecomProbeExt, GamecomCommand;
            gb, Gb, gb_ext, gb_ext_mut, GbProbeExt, GbCommand;
            gba, Gba, gba_ext, gba_ext_mut, GbaProbeExt, GbaCommand;
            gtia, Gtia, gtia_ext, gtia_ext_mut, GtiaProbeExt, GtiaCommand;
            intv, Intv, intv_ext, intv_ext_mut, IntvProbeExt, IntvCommand;
            jag, Jag, jag_ext, jag_ext_mut, JagProbeExt, JagCommand;
            lspc, Lspc, lspc_ext, lspc_ext_mut, LspcProbeExt, LspcCommand;
            lynx, Lynx, lynx_ext, lynx_ext_mut, LynxProbeExt, LynxCommand;
            marty, Marty, marty_ext, marty_ext_mut, MartyProbeExt, MartyCommand;
            md, Md, md_ext, md_ext_mut, MdProbeExt, MdCommand;
            n64, N64, n64_ext, n64_ext_mut, N64ProbeExt, N64Command;
            neogeo, NeoGeo, neogeo_ext, neogeo_ext_mut, NeoGeoProbeExt, NeoGeoCommand;
            nes, Nes, nes_ext, nes_ext_mut, NesProbeExt, NesCommand;
            ngcd, Ngcd, ngcd_ext, ngcd_ext_mut, NgcdProbeExt, NgcdCommand;
            ngp, Ngp, ngp_ext, ngp_ext_mut, NgpProbeExt, NgpCommand;
            odyssey, Odyssey, odyssey_ext, odyssey_ext_mut, OdysseyProbeExt, OdysseyCommand;
            odyssey2, Odyssey2, odyssey2_ext, odyssey2_ext_mut, Odyssey2ProbeExt, Odyssey2Command;
            pce, Pce, pce_ext, pce_ext_mut, PceProbeExt, PceCommand;
            pcfx, Pcfx, pcfx_ext, pcfx_ext_mut, PcfxProbeExt, PcfxCommand;
            pippin, Pippin, pippin_ext, pippin_ext_mut, PippinProbeExt, PippinCommand;
            pokey, Pokey, pokey_ext, pokey_ext_mut, PokeyProbeExt, PokeyCommand;
            psx, Psx, psx_ext, psx_ext_mut, PsxProbeExt, PsxCommand;
            pyuta, Pyuta, pyuta_ext, pyuta_ext_mut, PyutaProbeExt, PyutaCommand;
            saturn, Saturn, saturn_ext, saturn_ext_mut, SaturnProbeExt, SaturnCommand;
            sms, Sms, sms_ext, sms_ext_mut, SmsProbeExt, SmsCommand;
            snes, Snes, snes_ext, snes_ext_mut, SnesProbeExt, SnesCommand;
            tdo, Tdo, tdo_ext, tdo_ext_mut, TdoProbeExt, TdoCommand;
            tvboy, TvBoy, tvboy_ext, tvboy_ext_mut, TvBoyProbeExt, TvBoyCommand;
            vb, Vb, vb_ext, vb_ext_mut, VbProbeExt, VbCommand;
            wswan, Wswan, wswan_ext, wswan_ext_mut, WswanProbeExt, WswanCommand;
            ym2610, Ym2610, ym2610_ext, ym2610_ext_mut, Ym2610ProbeExt, Ym2610Command;
            #[cfg(test)]
            test_double, TestDouble, test_double_ext, test_double_ext_mut, TestDoubleProbeExt, TestDoubleCommand;
        }
    };
}
pub(super) use with_families;

/// Accessors of [`Probe`], expanded inside the trait.
macro_rules! family_accessors {
    ($($(#[$attr:meta])* $module:ident, $variant:ident, $get:ident, $get_mut:ident, $ext:ident, $command:ident;)*) => {$(
        $(#[$attr])*
        #[doc = concat!("The session's [`", stringify!($ext), "`], when it implements that extension.")]
        fn $get(&self) -> Option<&dyn $ext> {
            None
        }

        $(#[$attr])*
        #[doc = concat!("Mutable access to the session's [`", stringify!($ext), "`].")]
        fn $get_mut(&mut self) -> Option<&mut dyn $ext> {
            None
        }
    )*};
}
pub(super) use family_accessors;

macro_rules! family_commands {
    ($($(#[$attr:meta])* $module:ident, $variant:ident, $get:ident, $get_mut:ident, $ext:ident, $command:ident;)*) => {
        $(
            $(#[$attr])*
            pub use $module::*;
        )*

        /// A command owned by one system family or shared chip.
        #[derive(Clone, Debug, Eq, PartialEq)]
        pub enum FamilyCommand {
            $($(#[$attr])* $variant($command),)*
        }

        impl FamilyCommand {
            /// Whether the command is admitted only at a stable pause.
            #[must_use]
            pub const fn requires_pause(&self) -> bool {
                match self {
                    $($(#[$attr])* Self::$variant(command) => command.requires_pause(),)*
                }
            }

            /// Apply the command through the family's extension.
            ///
            /// # Errors
            /// Returns [`DebugError::Unsupported`] when the session does not
            /// implement the extension, and forwards its admission errors.
            pub fn apply(self, probe: &mut dyn Probe) -> Result<(), DebugError> {
                match self {
                    $($(#[$attr])* Self::$variant(command) => {
                        command.apply(probe.$get_mut().ok_or(DebugError::Unsupported)?)
                    })*
                }
            }
        }
    };
}
with_families!(family_commands);

#[cfg(test)]
mod tests;
