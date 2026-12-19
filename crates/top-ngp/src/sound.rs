// SPDX-License-Identifier: MPL-2.0
//! Sound-CPU addresses the music export uses.
//!
//! The map is the one in the Pocket system spec: the Z80 reaches the T6W28
//! at `$4000` and `$4001`, raises the main CPU's INT5 with a write to
//! `$C000`, and shares the 4 KiB block at `$0000`. The direct DACs and the
//! source select are main-CPU ports, so they are not in this map.

/// Z80 memory address of the T6W28 right port.
pub const Z80_PSG_RIGHT: u16 = 0x4000;
/// Z80 memory address of the T6W28 left port.
pub const Z80_PSG_LEFT: u16 = 0x4001;
/// Z80 memory write that raises the main CPU's INT5. The data is ignored.
pub const Z80_INT5: u16 = 0xC000;
/// Shared-RAM byte in which the player posts a service tag.
pub const SERVICE_TAG: u16 = 0x0FE0;
/// Shared-RAM byte in which the player posts the service value.
pub const SERVICE_VALUE: u16 = 0x0FE1;
/// Bytes of shared RAM (`$0000`–`$0FFF`).
pub const SHARED_LEN: usize = 0x1000;
/// Bytes the export image may occupy at the bottom of shared RAM.
///
/// `$0FE0` and `$0FE1` are the service slots. The bytes above them are the
/// player's stack, which starts at `$1000` and grows down.
pub const EXPORT_RAM: usize = 0x0FE0;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_ram_export_window_stays_below_service_slots_and_stack() {
        assert_eq!(Z80_PSG_RIGHT, 0x4000);
        assert_eq!(Z80_PSG_LEFT, 0x4001);
        assert_eq!(Z80_INT5, 0xC000);
        assert_eq!(EXPORT_RAM, usize::from(SERVICE_TAG));
        assert_eq!(SERVICE_VALUE, SERVICE_TAG + 1);
        assert!(usize::from(SERVICE_VALUE) < SHARED_LEN);
        assert_eq!(SHARED_LEN, 4096);
    }
}
