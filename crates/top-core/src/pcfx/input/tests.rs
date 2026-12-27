// SPDX-License-Identifier: MPL-2.0
use core::num::NonZeroU64;

use top_state::StateError;
use top_time::Time;

use super::{END, KPort, PcfxPortDevice, TRANSFER};
use crate::{
    Play, RunOutcome, System,
    pcfx::{PcfxBios, PcfxProfile, Q, board::PCFX_BIOS_SIZE},
};

#[test]
fn latched_words_are_independent_of_the_current_device() {
    let mut input = KPort::POWER_ON;
    for data in [0, 0xf000_5fff, 0xd003_817f, 0xd000_7f81] {
        input.ports[1].data = data;
        for device in [
            PcfxPortDevice::Pad,
            PcfxPortDevice::Mouse,
            PcfxPortDevice::None,
        ] {
            input.ports[1].set_device(device);
            assert!(input.valid(TRANSFER + 1));
            assert_eq!(input.ports[1].data, data);
        }
    }

    for data in [
        1,           // no device signature
        0xe000_0000, // unsupported multitap
        0xf000_2000, // reserved pad bits
        0xf000_8000,
        0xf001_0000,
        0xd004_0000, // extra mouse button
        0xd100_0000, // reserved high bits
        0xd000_8000, // neither axis can report -128
        0xd000_0080,
    ] {
        input.ports[1].data = data;
        assert!(!input.valid(TRANSFER + 1), "{data:08x}");
    }
}

// Single-source (Mednafen), board notes 13–14. A write at the cut has
// not happened yet, but an edge exactly at the cut is still pending.
#[test]
fn transfer_deadlines_require_a_past_trigger_and_room_for_any_prior_word() {
    let mut input = KPort::POWER_ON;
    input.write(0, 5, 0);
    assert!(!input.valid(0));
    assert!(input.valid(1));
    assert!(input.valid(TRANSFER));
    assert!(!input.valid(TRANSFER + 1));
    input.ports[0].deadline = Some(TRANSFER - Q);
    assert!(!input.valid(1));
    input.ports[0].deadline = Some(TRANSFER);
    input.service(TRANSFER);
    assert_eq!(input.peek(0), END); // Even an empty port completes.
    assert!(!input.valid(TRANSFER));
    assert!(input.valid(TRANSFER + 1));

    input.write(0, 5, TRANSFER);
    assert!(input.valid(TRANSFER + 1));
    input.ports[0].deadline = Some(2 * TRANSFER - Q);
    assert!(!input.valid(TRANSFER + 1));
    input.acknowledge(0x40);
    input.ports[0].data = 0xf000_0000;
    assert!(!input.valid(TRANSFER + 1));
}

// Single-source (Mednafen), board notes 13–14. The two ports share a line.
#[test]
fn retrigger_and_low_byte_acknowledgment_are_per_port() {
    let mut input = KPort::POWER_ON;
    input.write(0, 5, 0);
    input.write(0x80, 5, 0);
    input.write(0, 4, Q);
    assert!(input.valid(Q + 1));
    assert_eq!(input.ports[0].deadline, Some(TRANSFER));
    input.write(0, 5, 2 * Q);
    input.write(0x80, 5, 2 * Q); // TRG never fell on the second port.
    input.service(TRANSFER);
    assert_eq!((input.peek(0), input.peek(0x80)), (0, END));
    assert!(input.valid(TRANSFER + 1));
    input.service(TRANSFER + 2 * Q);
    for address in [0, 2, 0x42, 0x80, 0x82, 0xc3] {
        input.acknowledge(address);
    }
    assert_eq!((input.peek(0), input.peek(0x80)), (END, END));
    input.acknowledge(0x41);
    assert_eq!((input.peek(0), input.peek(0x80)), (0, END));
    assert!(input.irq);
    input.acknowledge(0xc0);
    assert!(!input.irq);
}

#[test]
fn malformed_controller_state_is_rejected_before_restore_commits() {
    let bios = PcfxBios::synthetic(alloc::vec![0; PCFX_BIOS_SIZE].into_boxed_slice()).unwrap();
    let mut core =
        System::pcfx_power_on(PcfxProfile::console(&bios, false), bios, NonZeroU64::MIN).unwrap();
    let cut = Time::pcfx(TRANSFER + 1);
    assert_eq!(
        core.run_pcfx_with_output(&mut Play, cut, &mut ()),
        RunOutcome::Reached(cut)
    );
    let mut slot = core.slot();
    core.save(&mut slot).unwrap();
    core.load(&mut slot).unwrap();
    core.machine.sys.bus.kport.ports[0].data = 0xd000_0080;
    core.save(&mut slot).unwrap();
    core.machine.sys.bus.kport = KPort::POWER_ON;
    let later = Time::pcfx(TRANSFER + 10 * Q);
    assert_eq!(
        core.run_pcfx_with_output(&mut Play, later, &mut ()),
        RunOutcome::Reached(later)
    );
    let (mut scratch, mut cache) = core.hash_tools();
    let before = core.state_hash(&mut scratch, &mut cache).unwrap();
    assert_eq!(core.load(&mut slot), Err(StateError::InvalidScalar));
    assert_eq!(core.cut(), later);
    assert_eq!(core.state_hash(&mut scratch, &mut cache).unwrap(), before);
}
