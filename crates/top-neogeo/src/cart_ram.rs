// SPDX-License-Identifier: MPL-2.0
//! `BrezzaSoft` cartridge battery RAM (`CartRam8K`) and V-Liner input ports
//! (`VlinerIo`) (S-NG-PROT R6, quirks 49–52, I-NG-CARTRAM #923).
//!
//! # Used in
//!
//! - `jockeygp`, `jockeygpa`: `CMC50` + 8 KiB battery-backed RAM (`CartRam8K`),
//!   no extra cartridge ports \[1]\[2].
//! - `vliner`, `vliner7e`, `vliner6e`, `vliner54`, `vliner53`: plain PROG board
//!   with 8 KiB battery-backed RAM (`CartRam8K`), an operator panel and
//!   auxiliary input ports (`VlinerIo`) \[1]\[3]\[4].
//!
//! # Overview
//!
//! Both cartridge families map 8 KiB of battery-backed big-endian RAM into the
//! start of the banked P window (`$200000..=$201FFF`). The RAM bytes themselves
//! live in a durable `MemBlock` (`NCS0` key 2) in `top-core::neogeo::memory`
//! and persist through the host's confirmed offer/ack store
//! (`top-session::neogeo_persist`, plan D9).
//!
//! V-Liner additionally exposes two read-only 16-bit input ports at `$280000`
//! (operator panel) and `$2C0000` (auxiliary unknown input). All other
//! addresses in `$202000..=$2FFFFF` fall through to the plain banked P window
//! (MAME contract, quirk 50, U-2437).
//!
//! # Register / port map (68000 side)
//!
//! ```text
//! Address             Access       Function
//! $200000..=$201FFF   read/write   8 KiB battery-backed big-endian RAM (word and byte)
//! $280000..=$280001   read         V-Liner operator panel, active low, idle $FFFF
//!                                    bit 0: coin 1
//!                                    bit 1: coin 2
//!                                    bit 2..3: unknown (active low, idle 1)
//!                                    bit 4: operator menu
//!                                    bit 5: clear credit
//!                                    bit 6: unknown (active low, idle 1)
//!                                    bit 7: hopper out
//!                                    bit 8..15: unknown (active low, idle 1)
//! $2C0000..=$2C0001   read         V-Liner auxiliary input, idle $0003
//!                                    bit 0..1: unknown (active low, idle 1)
//!                                    bit 2..5: 0 when idle
//!                                    bit 6..15: unknown (active high, idle 0)
//! $202000..=$2FFFFF   read/write   plain banked P window and latch (except ports above)
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **8 KiB battery RAM (quirk 49).** Word and byte access at
//!    `$200000..=$201FFF`, big-endian byte order. Zero the first time a
//!    cartridge instance is created and retained across soft resets and power
//!    cycles via durable host storage (plan D9). Confidence: `consensus (MAME,
//!    FBNeo, Geolith)` \[1]\[2]\[3]\[4].
//! 2. **Unclaimed banked window reads (quirk 50).** `FBNeo` and Geolith return
//!    `$FFFF` for reads in `$202000..=$2FFFFF` (outside the V-Liner ports) and
//!    ignore writes. MAME leaves the plain banked P window there: for
//!    `jockeygp`, P above `$100000` is filled with `$FF`, so reads still yield
//!    `$FFFF`; for `vliner*` (P of 1 MiB or less), MAME mirrors the fixed P
//!    window. Contract: MAME, recorded as divergence (U-2437) \[1]\[3]\[4].
//! 3. **V-Liner input ports (quirk 51).** `$280000` returns the active-low
//!    operator panel word (`$FFFF` when idle). `$2C0000` returns `$0003` when
//!    idle in MAME and `FBNeo` (`$FFC0` in Geolith); contract MAME. Reads of
//!    either port are side-effect free, and writes are ignored. `FBNeo` also
//!    clears bit 7 of `$320000` for V-Liner when sound is pending; MAME does
//!    not (contract MAME) \[1]\[3]\[4].
//! 4. **Jockey GP inputs (quirk 52).** Jockey GP uses `CartRam8K` with no
//!    extra cartridge ports. Its two system freeze inputs belong to the
//!    S-NG-MVS input profile \[1].
//! 5. **Soft reset.** Both the 8 KiB battery RAM and the live V-Liner input
//!    levels survive a soft reset (host reset or watchdog expiry).
//!
//! # Known unknowns
//!
//! - U-2437: `BrezzaSoft` unclaimed reads in `$202000..=$2FFFFF`, meaning of
//!   the `$2C0000` input, and initial battery RAM contents on new hardware.
//!
//! # References
//!
//! 1. MAME arcade driver: `BrezzaSoft` address installation and V-Liner /
//!    Jockey GP inputs (`ref: MAME@7713cf7:src/mame/snk/neogeo.cpp:1525-1535,2857-2873,3008-3054`).
//! 2. MAME V-Liner RAM (`ref: MAME@7713cf7:src/devices/bus/neogeo/rom.cpp:69-91`).
//! 3. Geolith `BrezzaSoft` handler (`ref: Geolith@b165a0d:src/geo_m68k.c:643-679`).
//! 4. `FBNeo` gambling boards (`ref: FBNeo@c6e0c69:src/burn/drv/neogeo/neo_run.cpp:1108-1150,1244-1260`).

pub use top_cart::neogeo::CART_RAM_8K_BYTES as CART_RAM_BYTES;
use top_cart::neogeo::CartRamProfile;
use top_state::pod_struct;

/// First 68000 byte address of the 8 KiB `BrezzaSoft` battery RAM window.
pub const CART_RAM_START: u32 = 0x20_0000;
/// Last 68000 byte address (inclusive) of the 8 KiB `BrezzaSoft` battery RAM window.
pub const CART_RAM_END: u32 = 0x20_1fff;

/// 68000 word address of the V-Liner operator panel input port (`$280000..=$280001`).
pub const VLINER_PANEL_ADDR: u32 = 0x28_0000;
/// 68000 word address of the V-Liner auxiliary input port (`$2C0000..=$2C0001`).
pub const VLINER_AUX_ADDR: u32 = 0x2c_0000;

/// Idle word returned by [`VLINER_PANEL_ADDR`] (all active-low bits high, quirk 51).
pub const VLINER_PANEL_IDLE: u16 = 0xffff;
/// Idle word returned by [`VLINER_AUX_ADDR`] (MAME contract, quirk 51, U-2437).
pub const VLINER_AUX_IDLE: u16 = 0x0003;

/// Active-high input mask for coin 1 (mapped to active-low bit 0 of `$280000`).
pub const VLINER_COIN1: u8 = 1 << 0;
/// Active-high input mask for coin 2 (mapped to active-low bit 1 of `$280000`).
pub const VLINER_COIN2: u8 = 1 << 1;
/// Active-high input mask for operator menu (mapped to active-low bit 4 of `$280000`).
pub const VLINER_OPERATOR: u8 = 1 << 4;
/// Active-high input mask for clear credit (mapped to active-low bit 5 of `$280000`).
pub const VLINER_CLEAR_CREDIT: u8 = 1 << 5;
/// Active-high input mask for hopper out (mapped to active-low bit 7 of `$280000`).
pub const VLINER_HOPPER_OUT: u8 = 1 << 7;
/// Mask of all documented buttons on the V-Liner operator panel low byte.
pub const VLINER_PANEL_MASK: u8 =
    VLINER_COIN1 | VLINER_COIN2 | VLINER_OPERATOR | VLINER_CLEAR_CREDIT | VLINER_HOPPER_OUT;

/// Whether a 68000 address (masked to 24 bits) falls in `$200000..=$201FFF`.
#[must_use]
pub const fn claims_ram(address: u32) -> bool {
    matches!(address & 0xff_ffff, CART_RAM_START..=CART_RAM_END)
}

/// Byte offset inside the 8 KiB cartridge RAM block for an address in
/// `$200000..=$201FFF`.
#[must_use]
pub const fn ram_index(address: u32) -> usize {
    (address as usize) & (CART_RAM_BYTES - 1)
}

/// Whether a 68000 address (masked to 24 bits) falls in either V-Liner input
/// port (`$280000..=$280001` or `$2C0000..=$2C0001`).
#[must_use]
pub const fn claims_vliner_io(address: u32) -> bool {
    matches!(
        address & 0xff_ffff,
        VLINER_PANEL_ADDR | 0x28_0001 | VLINER_AUX_ADDR | 0x2c_0001
    )
}

/// V-Liner cartridge input ports (`$280000` operator panel and `$2C0000`
/// auxiliary input; S-NG-PROT R6, quirk 51, U-2437).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct VlinerIo {
    /// Active-low 16-bit operator panel word at `$280000` (idle `0xFFFF`).
    panel: u16,
    /// 16-bit auxiliary input word at `$2C0000` (idle `0x0003`, MAME contract).
    aux: u16,
}

pod_struct!(VlinerIo {
    1 => panel: u16,
    2 => aux: u16,
});

impl Default for VlinerIo {
    fn default() -> Self {
        Self::power_on()
    }
}

impl VlinerIo {
    /// Power-on / idle levels: `$280000 = $FFFF`, `$2C0000 = $0003` (quirk 51).
    #[must_use]
    pub const fn power_on() -> Self {
        Self {
            panel: VLINER_PANEL_IDLE,
            aux: VLINER_AUX_IDLE,
        }
    }

    /// Current 16-bit operator panel word (`$280000`).
    #[must_use]
    pub const fn panel(self) -> u16 {
        self.panel
    }

    /// Current 16-bit auxiliary input word (`$2C0000`).
    #[must_use]
    pub const fn aux(self) -> u16 {
        self.aux
    }

    /// Update the low byte of the operator panel word (`$280000`) from an
    /// active-high pressed mask (`1` = pressed / bit cleared on the bus).
    /// Upper unknown active-low bits (`8..=15`) remain idle high (`0xFF`).
    pub fn set_panel(&mut self, active_high: u8) {
        self.panel = 0xff00 | u16::from(!active_high);
    }

    /// Read a 16-bit big-endian port word, or `None` if `address` is unclaimed.
    /// Side-effect free.
    #[must_use]
    pub const fn read_word(self, address: u32) -> Option<u16> {
        match address & 0xff_ffff {
            VLINER_PANEL_ADDR | 0x28_0001 => Some(self.panel),
            VLINER_AUX_ADDR | 0x2c_0001 => Some(self.aux),
            _ => None,
        }
    }

    /// Read a single big-endian byte lane of a V-Liner port, or `None` if
    /// `address` is unclaimed. Side-effect free.
    #[must_use]
    pub const fn read_byte(self, address: u32) -> Option<u8> {
        let Some(word) = self.read_word(address) else {
            return None;
        };
        let [hi, lo] = word.to_be_bytes();
        Some(if address & 1 == 0 { hi } else { lo })
    }

    /// Enforce that cartridges without V-Liner I/O keep the idle state on
    /// savestate restore.
    #[must_use]
    pub const fn valid(self, profile: CartRamProfile) -> bool {
        if profile.has_vliner_io() {
            (self.panel & 0xff00) == 0xff00 && self.aux == VLINER_AUX_IDLE
        } else {
            self.panel == VLINER_PANEL_IDLE && self.aux == VLINER_AUX_IDLE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec::Vec;
    use top_state::{Pod, Put};

    struct Wire(Vec<u8>);

    impl Put for Wire {
        fn put(&mut self, bytes: &[u8]) {
            self.0.extend_from_slice(bytes);
        }
    }

    fn round_trip<T: Pod + Default + core::fmt::Debug + Eq>(value: T) -> T {
        let mut buf = Wire(Vec::new());
        value.put(&mut buf);
        assert_eq!(buf.0.len(), T::WIRE_LEN);
        let mut slice = buf.0.as_slice();
        let mut out = T::default();
        out.get(&mut slice).unwrap();
        assert!(slice.is_empty());
        assert_eq!(out, value);
        out
    }

    #[test]
    fn ram_window_claims_exact_8k_range_and_masks_24_bits() {
        assert!(!claims_ram(0x1f_ffff));
        assert!(claims_ram(0x20_0000));
        assert!(claims_ram(0x20_1fff));
        assert!(claims_ram(0xff20_0000));
        assert!(claims_ram(0xff20_1fff));
        assert!(!claims_ram(0x20_2000));
        assert!(!claims_ram(0x2f_fff0));

        assert_eq!(ram_index(0x20_0000), 0);
        assert_eq!(ram_index(0x20_0001), 1);
        assert_eq!(ram_index(0x20_1fff), CART_RAM_BYTES - 1);
        assert_eq!(ram_index(0xff20_0abc), 0x0abc);
    }

    #[test]
    fn vliner_ports_report_idle_values_and_active_low_panel_bits() {
        let mut io = VlinerIo::power_on();
        assert_eq!(io.read_word(VLINER_PANEL_ADDR), Some(0xffff));
        assert_eq!(io.read_word(VLINER_AUX_ADDR), Some(0x0003));
        assert_eq!(io.read_byte(0x28_0000), Some(0xff));
        assert_eq!(io.read_byte(0x28_0001), Some(0xff));
        assert_eq!(io.read_byte(0x2c_0000), Some(0x00));
        assert_eq!(io.read_byte(0x2c_0001), Some(0x03));
        // 24-bit masking matches 68000 bus decode.
        assert_eq!(io.read_word(0xff28_0000), Some(0xffff));
        assert_eq!(io.read_word(0xff2c_0000), Some(0x0003));
        // Unclaimed addresses fall through to the plain banked window.
        for addr in [
            0x20_2000, 0x27_ffff, 0x28_0002, 0x2b_ffff, 0x2c_0002, 0x2f_fff0,
        ] {
            assert!(!claims_vliner_io(addr), "{addr:#08x}");
            assert_eq!(io.read_word(addr), None, "{addr:#08x}");
            assert_eq!(io.read_byte(addr), None, "{addr:#08x}");
        }

        // Pressing each documented button clears its active-low bit in $280001.
        for mask in [
            VLINER_COIN1,
            VLINER_COIN2,
            VLINER_OPERATOR,
            VLINER_CLEAR_CREDIT,
            VLINER_HOPPER_OUT,
            VLINER_PANEL_MASK,
        ] {
            io.set_panel(mask);
            let expected = 0xff00 | u16::from(!mask);
            assert_eq!(io.read_word(VLINER_PANEL_ADDR), Some(expected));
            assert_eq!(io.read_byte(0x28_0000), Some(0xff));
            assert_eq!(io.read_byte(0x28_0001), Some(!mask));
            assert_eq!(io.read_word(VLINER_AUX_ADDR), Some(0x0003));
        }

        io = round_trip(io);
        assert_eq!(
            io.read_word(VLINER_PANEL_ADDR),
            Some(0xff00 | u16::from(!VLINER_PANEL_MASK))
        );
        assert_eq!(io.read_word(VLINER_AUX_ADDR), Some(0x0003));
    }

    #[test]
    fn vliner_io_validation_enforces_profile() {
        let idle = VlinerIo::power_on();
        let mut active = VlinerIo::power_on();
        active.set_panel(VLINER_COIN1);

        assert!(idle.valid(CartRamProfile::None));
        assert!(idle.valid(CartRamProfile::Ram8K));
        assert!(idle.valid(CartRamProfile::Ram8KVlinerIo));

        assert!(!active.valid(CartRamProfile::None));
        assert!(!active.valid(CartRamProfile::Ram8K));
        assert!(active.valid(CartRamProfile::Ram8KVlinerIo));

        let bad_hi = VlinerIo {
            panel: 0x00ff,
            aux: VLINER_AUX_IDLE,
        };
        assert!(!bad_hi.valid(CartRamProfile::Ram8KVlinerIo));

        let bad_aux = VlinerIo {
            panel: VLINER_PANEL_IDLE,
            aux: 0xffc0,
        };
        assert!(!bad_aux.valid(CartRamProfile::Ram8KVlinerIo));
    }
}
