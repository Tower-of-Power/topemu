// SPDX-License-Identifier: MPL-2.0
//! The sound processor's view of the chip, from §4.2.2 and §8.4.5 of the
//! system architecture manual.

use top_aica::arm_bus::{register_byte, with_register_byte};
use top_aica::common::{self, CommonRegs, Effect, Interrupt};
use top_aica::{ArmClock, ArmTarget, SAMPLE_HZ, Side};

#[test]
fn memory_map() {
    for (address, target) in [
        (0x0000_0000, ArmTarget::Memory(0)),
        (0x001F_FFFF, ArmTarget::Memory(0x1F_FFFF)),
        (0x0020_0004, ArmTarget::Memory(4)),
        (0x0080_0000, ArmTarget::Register(0)),
        (0x0080_2D00, ArmTarget::Register(common::ARM_REQUEST)),
        (0x0080_7FFF, ArmTarget::Register(0x7FFF)),
        (0x0080_8000, ArmTarget::Open),
        // The clock block is not in this map.
        (0x0081_0000, ArmTarget::Open),
    ] {
        assert_eq!(ArmTarget::of(address), target, "{address:08X}");
    }
}

#[test]
fn clock_of_the_audio_block() {
    let clock = ArmClock::AUDIO_BLOCK;
    assert_eq!(clock.per_sample * SAMPLE_HZ, 22_579_200);
    assert_eq!(clock.sample_due(2), 1024);
    assert_eq!((clock.sample_at(1023), clock.sample_at(1024)), (1, 2));
}

#[test]
fn register_bytes() {
    let bytes: Vec<_> = (0..4).map(|lane| register_byte(0x1234, lane)).collect();
    assert_eq!(bytes, [0x34, 0x12, 0, 0]);
    assert_eq!(with_register_byte(0x1234, 0, 0xFF), 0x12FF);
    assert_eq!(with_register_byte(0x1234, 1, 0xFF), 0xFF34);
    assert_eq!(with_register_byte(0x1234, 2, 0xFF), 0x1234);
}

#[test]
fn reset_belongs_to_the_main_processor() {
    let mut regs = CommonRegs::power_on();
    assert_eq!(regs.read(Side::Main, common::ARM_RESET), Some(1));
    assert_eq!(regs.write(Side::Arm, common::ARM_RESET, 0), Effect::None);
    assert!(regs.arm_reset);
    // Video mode 3 travels in the same register.
    let release = regs.write(Side::Main, common::ARM_RESET, 0x0300);
    assert_eq!((release, regs.video_mode), (Effect::ReleaseArm, 3));
    assert_eq!(regs.read(Side::Main, common::ARM_RESET), Some(0x0300));
    let again = regs.write(Side::Main, common::ARM_RESET, 0x0200);
    assert_eq!((again, regs.video_mode), (Effect::None, 2));
    let hold = regs.write(Side::Main, common::ARM_RESET, 1);
    assert_eq!(hold, Effect::HoldArm);
}

#[test]
fn interrupt_from_request_to_end() {
    let mut regs = CommonRegs::power_on();
    let timer = Interrupt::TimerA.mask();
    let software = Interrupt::Software.mask();
    // Timer A on level 2, the software source on level 5.
    regs.write(Side::Arm, common::ARM_LEVEL, software);
    regs.write(Side::Arm, common::ARM_LEVEL + 4, timer);
    regs.write(Side::Arm, common::ARM_LEVEL + 8, software);
    regs.write(Side::Arm, common::ARM_ENABLE, timer | software);
    assert!(!regs.arm_interrupt());

    regs.raise(Interrupt::TimerA);
    assert!(regs.arm_interrupt());
    assert_eq!(regs.read(Side::Arm, common::ARM_REQUEST), Some(2));
    assert_eq!(regs.read(Side::Main, common::ARM_REQUEST), Some(0));
    // The main processor signals the ARM meanwhile.
    regs.write(Side::Main, common::ARM_PENDING, 0xFFFF);
    assert_eq!(regs.arm_pending, timer | software);
    assert_eq!(regs.read(Side::Arm, common::ARM_REQUEST), Some(2));

    // The handler resets its source, then ends the interrupt.
    regs.write(Side::Arm, common::ARM_RESET_PENDING, timer);
    regs.write(Side::Main, common::ARM_CLEAR, 1);
    assert_eq!(regs.arm_request, 2, "only the ARM can end it");
    regs.write(Side::Arm, common::ARM_CLEAR, 1);
    assert_eq!(regs.read(Side::Arm, common::ARM_REQUEST), Some(5));
    regs.write(Side::Arm, common::ARM_RESET_PENDING, software);
    regs.write(Side::Arm, common::ARM_CLEAR, 1);
    assert!(!regs.arm_interrupt());
}

#[test]
fn signal_to_the_main_processor() {
    let mut regs = CommonRegs::power_on();
    regs.write(Side::Main, common::MAIN_ENABLE, 0xFFFF);
    // Reserved sources 1 and 2 stay clear.
    assert_eq!(regs.read(Side::Main, common::MAIN_ENABLE), Some(0x07F9));
    regs.write(Side::Arm, common::MAIN_PENDING, 0x0020);
    assert!(regs.main_interrupt() && !regs.arm_interrupt());
    regs.write(Side::Main, common::MAIN_RESET_PENDING, 0x0020);
    assert!(!regs.main_interrupt());
}

#[test]
fn memory_permissions() {
    let mut regs = CommonRegs::power_on();
    let rights = |regs: &CommonRegs, side| (regs.memory_readable(side), regs.memory_writable(side));
    assert_eq!(rights(&regs, Side::Arm), (true, true));
    assert_eq!(rights(&regs, Side::Main), (true, true));
    // The ARM can lock the main processor out, but not itself.
    regs.write(Side::Arm, common::DMA_MEMORY_HIGH, 0x000F);
    assert_eq!(rights(&regs, Side::Arm), (true, true));
    assert_eq!(rights(&regs, Side::Main), (false, false));
    regs.write(Side::Main, common::DMA_MEMORY_HIGH, 0x0004);
    assert_eq!(rights(&regs, Side::Arm), (false, false));
    // Nor can it give itself the memory back.
    regs.write(Side::Arm, common::DMA_MEMORY_HIGH, 0);
    assert_eq!(rights(&regs, Side::Arm), (false, false));
    regs.write(Side::Main, common::DMA_MEMORY_HIGH, 0);
    regs.write(Side::Arm, common::ARM_CLEAR, 0x0100);
    assert_eq!(rights(&regs, Side::Main), (false, true));
}

#[test]
fn transfer_start_and_end() {
    let mut regs = CommonRegs::power_on();
    regs.write(Side::Arm, common::DMA_REGISTER, 0x8000);
    let start = regs.write(Side::Arm, common::DMA_LENGTH, 0x8011);
    assert_eq!(start, Effect::StartDma);
    assert_eq!(regs.read(Side::Arm, common::DMA_REGISTER), Some(0x8000));
    assert_eq!(regs.read(Side::Arm, common::DMA_LENGTH), Some(0x8001));
    // A second start while it runs does nothing.
    let again = regs.write(Side::Arm, common::DMA_LENGTH, 0x8011);
    assert_eq!(again, Effect::None);
    regs.dma_done();
    assert_eq!(regs.read(Side::Arm, common::DMA_LENGTH), Some(0x8000));
    assert_eq!(regs.arm_pending, Interrupt::DmaEnd.mask());
    assert_eq!(regs.main_pending, Interrupt::DmaEnd.mask());
}

#[test]
fn read_back() {
    let regs = CommonRegs::power_on();
    // Both MIDI buffers empty, no overflow.
    assert_eq!(regs.read(Side::Arm, common::MIDI_IN), Some(0x0900));
    // The monitor belongs to the slots.
    assert_eq!(regs.read(Side::Arm, common::MONITOR_POSITION), None);
    assert_eq!(regs.read(Side::Arm, 0x3000), None);
}
