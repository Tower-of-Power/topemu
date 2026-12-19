// SPDX-License-Identifier: MPL-2.0
use super::irq::Irq;
use top_bus::neo_irq;
use top_state::{Pod, Put};

struct Buf<const N: usize> {
    bytes: [u8; N],
    len: usize,
}

impl<const N: usize> Buf<N> {
    const fn new() -> Self {
        Self {
            bytes: [0; N],
            len: 0,
        }
    }

    fn as_slice(&self) -> &[u8] {
        &self.bytes[..self.len]
    }
}

impl<const N: usize> Put for Buf<N> {
    fn put(&mut self, bytes: &[u8]) {
        self.bytes[self.len..self.len + bytes.len()].copy_from_slice(bytes);
        self.len += bytes.len();
    }
}

#[test]
fn default_reset_state_is_clean_and_valid() {
    let mut irq = Irq::default();
    assert_eq!(irq.cd_mask, 0);
    assert_eq!(irq.vblank_mask(), 0);
    assert!(!irq.comm_enabled);
    assert_eq!(irq.status, 0);
    assert_eq!(irq.pending(), 0);
    assert_eq!(irq.level(), 0);
    assert!(!irq.decoder_enabled());
    assert!(!irq.communication_unmasked());
    assert!(!irq.decoder_pending());
    assert!(irq.valid());
    for level in 0..=7 {
        assert_eq!(irq.acknowledge(level), None);
    }
}

#[test]
fn masked_vblank_latches_once_and_replays_on_enable() {
    let mut irq = Irq::default();
    for mask in [0x0000, 0x0010, 0x0020, 0xff00] {
        irq.set_vblank_mask(mask);
        assert_eq!(irq.vblank_mask(), mask);
        irq.vblank();
        assert_eq!(irq.level(), 0);
        assert_eq!(irq.pending(), 0);
        assert!(irq.valid());
    }
    // Repeated VBlank while masked latches only once.
    irq.vblank();
    assert_eq!(irq.level(), 0);
    assert_eq!(irq.pending(), 0);
    assert!(irq.valid());

    irq.set_vblank_mask(0xff30);
    assert_eq!(irq.vblank_mask(), 0xff30);
    assert_eq!(irq.level(), 1);
    assert_eq!(irq.pending(), neo_irq::VBLANK);
    assert!(irq.valid());

    assert_eq!(irq.acknowledge(1), Some(0x1a));
    assert_eq!(irq.level(), 0);
    assert_eq!(irq.pending(), 0);

    // Re-writing the enabling mask does not re-issue VBlank.
    irq.set_vblank_mask(0xff30);
    assert_eq!(irq.level(), 0);
    assert_eq!(irq.pending(), 0);
    assert!(irq.valid());

    // VBlank while already enabled raises immediately without latching.
    irq.vblank();
    assert_eq!(irq.level(), 1);
    assert_eq!(irq.pending(), neo_irq::VBLANK);
    assert!(irq.valid());

    // Video acknowledge bit 2 clears a masked VBlank latch.
    let mut fresh = Irq::default();
    fresh.vblank();
    assert_eq!(fresh.pending(), 0);
    fresh.acknowledge_video(4);
    fresh.set_vblank_mask(0x0030);
    assert_eq!(fresh.level(), 0);
    assert_eq!(fresh.pending(), 0);
    assert!(fresh.valid());
}

#[test]
fn simultaneous_decoder_and_communication_requests_and_level2_priority() {
    let mut irq = Irq::default();
    for mask in [0x0000, 0x0400, 0x0100] {
        irq.cd_mask = mask;
        assert!(!irq.decoder_enabled());
        irq.decoder();
        assert_eq!(irq.status, 0);
        assert_eq!(irq.pending(), 0);
        assert!(!irq.decoder_pending());
    }

    irq.comm_enabled = true;
    for mask in [0x0040, 0x0010] {
        irq.cd_mask = mask;
        assert!(!irq.communication_unmasked());
        irq.communication();
        assert_eq!(irq.status, 0);
        assert_eq!(irq.pending(), 0);
    }

    irq.cd_mask = 0x0050;
    irq.comm_enabled = false;
    assert!(irq.communication_unmasked());
    irq.communication();
    assert_eq!(irq.status, 0);
    assert_eq!(irq.pending(), 0);

    irq.cd_mask = 0x0550;
    irq.comm_enabled = true;
    irq.decoder();
    irq.communication();
    assert_eq!(irq.status, neo_irq::DECODER | neo_irq::COMMUNICATION);
    assert_eq!(irq.pending(), neo_irq::DECODER | neo_irq::COMMUNICATION);
    assert!(irq.decoder_pending());
    assert_eq!(irq.level(), 2);
    assert!(irq.valid());

    assert_eq!(irq.acknowledge(2), Some(0x15));
    assert_eq!(irq.pending(), neo_irq::COMMUNICATION);
    assert_eq!(irq.level(), 2);
    assert_eq!(irq.status, neo_irq::DECODER | neo_irq::COMMUNICATION);
    assert!(irq.decoder_pending());

    assert_eq!(irq.acknowledge(2), Some(0x16));
    assert_eq!(irq.level(), 0);
    assert_eq!(irq.pending(), 0);
    assert_eq!(irq.status, neo_irq::DECODER | neo_irq::COMMUNICATION);
    assert!(irq.valid());
    assert_eq!(irq.acknowledge(2), None);

    // Order of assertion does not change decoder-before-communication priority.
    let mut reversed = Irq::default();
    reversed.cd_mask = 0x0550;
    reversed.comm_enabled = true;
    reversed.communication();
    reversed.decoder();
    assert_eq!(reversed.acknowledge(2), Some(0x15));
    assert_eq!(reversed.acknowledge(2), Some(0x16));
    assert_eq!(reversed.acknowledge(2), None);
}

#[test]
fn timer_priority_over_level2_and_vblank() {
    let mut irq = Irq::default();
    irq.set_vblank_mask(0x0030);
    irq.cd_mask = 0x0550;
    irq.comm_enabled = true;
    irq.vblank();
    irq.communication();
    irq.decoder();
    irq.timer();
    assert_eq!(
        irq.pending(),
        neo_irq::VBLANK | neo_irq::TIMER | neo_irq::COMMUNICATION | neo_irq::DECODER
    );

    assert_eq!(irq.level(), 3);
    assert_eq!(irq.acknowledge(3), Some(0x19));
    assert_eq!(irq.level(), 2);
    assert_eq!(irq.acknowledge(2), Some(0x15));
    assert_eq!(irq.level(), 2);
    assert_eq!(irq.acknowledge(2), Some(0x16));
    assert_eq!(irq.level(), 1);
    assert_eq!(irq.acknowledge(1), Some(0x1a));
    assert_eq!(irq.level(), 0);
    assert_eq!(irq.pending(), 0);

    // Non-pending or out-of-range acknowledges leave pending bits intact.
    irq.vblank();
    for level in [0, 3, 4, 5, 6, 7] {
        assert_eq!(irq.acknowledge(level), None);
        assert_eq!(irq.pending(), neo_irq::VBLANK);
    }
}

#[test]
fn selective_software_acknowledge_cd_and_video() {
    let mut irq = Irq::default();
    irq.set_vblank_mask(0x0030);
    irq.cd_mask = 0x0550;
    irq.comm_enabled = true;
    irq.vblank();
    irq.timer();
    irq.communication();
    irq.decoder();
    assert_eq!(irq.status, 0x30);
    assert_eq!(
        irq.pending(),
        neo_irq::VBLANK | neo_irq::TIMER | neo_irq::COMMUNICATION | neo_irq::DECODER
    );

    irq.acknowledge_cd(0x20);
    assert_eq!(irq.status, neo_irq::COMMUNICATION);
    assert!(!irq.decoder_pending());
    assert_eq!(
        irq.pending(),
        neo_irq::VBLANK | neo_irq::TIMER | neo_irq::COMMUNICATION
    );
    assert_eq!(irq.level(), 3);

    irq.acknowledge_cd(0xcf);
    assert_eq!(irq.status, neo_irq::COMMUNICATION);
    assert_eq!(
        irq.pending(),
        neo_irq::VBLANK | neo_irq::TIMER | neo_irq::COMMUNICATION
    );

    irq.acknowledge_cd(0x10);
    assert_eq!(irq.status, 0);
    assert_eq!(irq.pending(), neo_irq::VBLANK | neo_irq::TIMER);

    irq.acknowledge_video(0xfff8);
    assert_eq!(irq.pending(), neo_irq::TIMER | neo_irq::VBLANK);

    irq.acknowledge_video(0x0002);
    assert_eq!(irq.pending(), neo_irq::VBLANK);
    assert_eq!(irq.level(), 1);

    // Geolith bit-0 quirk: bit 0 also clears the timer level.
    irq.timer();
    irq.acknowledge_video(0x0001);
    assert_eq!(irq.pending(), neo_irq::VBLANK);
    assert_eq!(irq.level(), 1);

    irq.acknowledge_video(0x0004);
    assert_eq!(irq.level(), 0);
    assert_eq!(irq.pending(), 0);
    assert!(irq.valid());
}

#[test]
fn pod_round_trip_and_validity_invariants() {
    assert_eq!(Irq::WIRE_LEN, 8);

    let mut irq = Irq::default();
    irq.cd_mask = 0x0550;
    irq.set_vblank_mask(0xff30);
    irq.comm_enabled = true;
    irq.vblank();
    irq.decoder();
    irq.communication();
    irq.timer();
    assert_eq!(irq.acknowledge(2), Some(0x15));
    assert!(irq.valid());

    let mut raw = Buf::<8>::new();
    irq.put(&mut raw);
    let mut wire = raw.as_slice();
    let mut decoded = Irq::default();
    decoded.get(&mut wire).unwrap();
    assert!(wire.is_empty());
    assert_eq!(decoded.cd_mask, irq.cd_mask);
    assert_eq!(decoded.vblank_mask(), irq.vblank_mask());
    assert_eq!(decoded.comm_enabled, irq.comm_enabled);
    assert_eq!(decoded.status, irq.status);
    assert_eq!(decoded.pending(), irq.pending());
    assert_eq!(decoded.level(), irq.level());
    assert!(decoded.valid());

    let mut file = Buf::<64>::new();
    irq.put_file(&mut file);
    let mut file_wire = file.as_slice();
    let mut file_decoded = Irq::default();
    file_decoded.get_file(&mut file_wire).unwrap();
    assert!(file_wire.is_empty());
    assert_eq!(file_decoded.cd_mask, irq.cd_mask);
    assert_eq!(file_decoded.vblank_mask(), irq.vblank_mask());
    assert_eq!(file_decoded.comm_enabled, irq.comm_enabled);
    assert_eq!(file_decoded.status, irq.status);
    assert_eq!(file_decoded.pending(), irq.pending());
    assert_eq!(file_decoded.level(), irq.level());
    assert!(file_decoded.valid());

    // Field order (big-endian integers):
    // cd_mask (u16), vblank_mask (u16), vblank_latched (bool),
    // comm_enabled (bool), status (u8), pending (u8).
    let invalid_payloads: [[u8; 8]; 4] = [
        // 1: stray status bit 0x01.
        [0x00, 0x00, 0x00, 0x00, 0, 0, 0x01, 0x00],
        // 2: pending = DECODER with status = 0.
        [0x00, 0x00, 0x00, 0x00, 0, 0, 0x00, neo_irq::DECODER],
        // 3: stray pending bit 0x80.
        [0x00, 0x00, 0x00, 0x00, 0, 0, 0x00, 0x80],
        // 4: vblank_latched = true with vblank_mask = 0x0030.
        [0x00, 0x00, 0x00, 0x30, 1, 0, 0x00, 0x00],
    ];
    for bytes in invalid_payloads {
        let mut bad_wire = bytes.as_slice();
        let mut bad = Irq::default();
        bad.get(&mut bad_wire).unwrap();
        assert!(bad_wire.is_empty());
        assert!(!bad.valid());
    }
}
