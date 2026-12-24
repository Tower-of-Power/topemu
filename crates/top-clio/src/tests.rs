// SPDX-License-Identifier: MPL-2.0
extern crate alloc;

use alloc::vec::Vec;
use top_state::{Pod, Put, StateError};

use super::{
    CHUNK, Clio, ClioReadOutcome, ClioRevision, ClioStandard, ClioState, ClioWriteOutcome,
    DsppResetKind, VERSION, WINDOW_SIZE, XbusCpuReadOp, XbusCpuWriteOp,
};

fn ntsc() -> Clio {
    Clio::power_on(ClioRevision::Green, ClioStandard::Ntsc)
}

fn write(clio: &mut Clio, offset: u32, value: u32) {
    assert_eq!(clio.write_word(offset, value), ClioWriteOutcome::Done);
}

#[test]
fn cold_latches_and_revision_registers() {
    for (revision, id) in [
        (ClioRevision::Green, 0x0202_0000),
        (ClioRevision::Preen, 0x0202_2000),
        (ClioRevision::Anvil, 0x0400_0000),
    ] {
        for (standard, strap) in [(ClioStandard::Ntsc, 0), (ClioStandard::Pal, 1)] {
            let mut clio = Clio::power_on(revision, standard);
            for (offset, expected) in [
                (0x0000, id),
                (0x0028, 1),
                (0x0040, 0),
                (0x0048, 1 << 31),
                (0x0058, 0),
                (0x0060, 0),
                (0x0068, 0),
                (0x0084, strap),
                (0x0220, 64),
                (0x0400, 0x80),
                (0x0410, 0),
                (0x0414, 0),
                (0x3fbc, 565),
            ] {
                assert_eq!(clio.read_word(offset), ClioReadOutcome::Value(expected));
            }
            write(&mut clio, 0x0010, 0xfeed_beef);
            write(&mut clio, 0x0014, 0xcafe_cafe);
            let expected = if revision == ClioRevision::Anvil {
                (0xfeed_beef, 0xcafe_cafe)
            } else {
                (0, 0)
            };
            assert_eq!((clio.peek_word(0x0010), clio.peek_word(0x0014)), expected);
            assert_eq!(clio.validate(), Ok(()));
        }
    }
}

#[test]
fn passive_peeks_and_read_side_effects() {
    let mut clio = ntsc();
    for (offset, value) in [(0x0020, 3), (0x0024, 0xc005_0f0f)] {
        write(&mut clio, offset, value);
        assert_eq!(clio.peek_word(offset), value);
        assert_eq!(clio.peek_word(offset), value);
        assert_eq!(clio.read_word(offset), ClioReadOutcome::Value(value));
        assert_eq!(clio.read_word(offset), ClioReadOutcome::Value(value));
    }
    assert_ne!(clio.peek_word(0x0038), 0);
    assert_ne!(clio.peek_word(0x003c), 0);
    write(&mut clio, 0x0038, 0x1234_5678);
    assert_eq!(clio.peek_word(0x003c), 0x1234_5678);
    assert_eq!(clio.peek_word(0x003c), 0x1234_5678);
    assert_eq!(clio.read_word(0x003c), ClioReadOutcome::Value(0x1234_5678));
    assert_ne!(clio.peek_word(0x003c), 0x1234_5678);
    assert_eq!(clio.peek_word(0x0038), 0x1234_5678);
    write(&mut clio, 0x0038, 0);
    assert_eq!(clio.peek_word(0x0038), 0);
    assert_ne!(clio.peek_word(0x003c), 0);

    for offset in [
        1,
        0x0018,
        0x017e,
        0x030c,
        0x03b4,
        0x03bc,
        0x0600,
        WINDOW_SIZE,
    ] {
        assert_eq!(clio.peek_word(offset), 0);
        assert_eq!(clio.read_word(offset), ClioReadOutcome::Unmapped);
        assert_eq!(clio.write_word(offset, 7), ClioWriteOutcome::Unmapped);
    }
}

#[test]
fn primary_and_secondary_interrupts_mix_edges_and_levels() {
    let mut clio = ntsc();
    write(&mut clio, 0x0040, 0x8000_0007);
    assert_eq!(clio.peek_word(0x0044), 3);
    write(&mut clio, 0x0048, 5);
    assert!(clio.fiq_asserted());
    write(&mut clio, 0x0044, 1);
    assert!(!clio.fiq_asserted());
    clio.set_exint(true);
    write(&mut clio, 0x0044, 4);
    assert_eq!(clio.peek_word(0x0040), 6);
    assert!(clio.fiq_asserted());
    clio.set_exint(false);
    write(&mut clio, 0x004c, u32::MAX);
    assert_eq!(clio.peek_word(0x0048), 1 << 31);

    write(&mut clio, 0x0060, 0x0707);
    assert_eq!(clio.peek_word(0x0064), 3);
    assert_eq!(clio.peek_word(0x0040), 2);
    write(&mut clio, 0x0068, 0x0705);
    assert_eq!(clio.peek_word(0x0040), (1 << 31) | 2);
    assert!(clio.fiq_asserted());
    write(&mut clio, 0x0064, 1);
    assert!(!clio.fiq_asserted());
    clio.set_pdint(true);
    write(&mut clio, 0x0064, 4);
    assert_eq!(clio.peek_word(0x0060), 6);
    assert!(clio.fiq_asserted());
    clio.set_pdint(false);
    assert!(!clio.fiq_asserted());

    clio.latch_badbits_priv();
    clio.state.badbits |= (1 << 12) | (1 << 19);
    write(&mut clio, 0x0064, 0x0700);
    assert_eq!(clio.peek_word(0x0060), 0x0702);
    assert!(clio.fiq_asserted());
    write(&mut clio, 0x006c, 0x0700);
    assert!(!clio.fiq_asserted());
    assert_eq!(clio.peek_word(0x0044), 2);
}

#[test]
fn badbits_preserve_first_dma_fault_until_write_clear() {
    let mut clio = ntsc();
    write(&mut clio, 0x0304, u32::MAX);
    clio.latch_badbits_nfw(6, true);
    clio.latch_badbits_nfw(9, false);
    clio.latch_badbits_priv();
    clio.state.badbits |= 1;
    assert_eq!(clio.peek_word(0x0058), 0x09b0_0001);
    assert_eq!(clio.peek_word(0x0304) & ((1 << 6) | (1 << 9)), 0);
    write(&mut clio, 0x0058, u32::MAX);
    assert_eq!(clio.peek_word(0x0058), 1);
    assert_eq!(clio.peek_word(0x0060), 1 << 9);
    clio.latch_badbits_nfw(9, false);
    assert_eq!(clio.peek_word(0x0058), 0x0260_0001);
}

fn advance_field(clio: &mut Clio) -> bool {
    loop {
        let events = clio.advance_line();
        if events.field_end {
            return events.watchdog_reset;
        }
    }
}

fn exercise_watchdog_counter(clio: &mut Clio) {
    write(clio, 0x0028, 1);
    assert_eq!(clio.peek_word(0x0028), 1);
    write(clio, 0x0028, 0);
    assert_eq!(clio.peek_word(0x0028), 0);
    write(clio, 0x0004, 0x1234_0e00);
    assert_eq!(clio.peek_word(0x0028), 0x0e00);
    write(clio, 0x002c, 0x0a);
    for _ in 0..10 {
        assert!(!advance_field(clio));
    }
    write(clio, 0x002c, 0x7b);
    for _ in 0..10 {
        // Lines within a field do not clock the vertical watchdog counter.
        assert!(!clio.advance_line().watchdog_reset);
    }
    assert_eq!(clio.peek_word(0x0028), 0x0e00);
    clio.set_vcnt(0);
    for field in 1..crate::sync::WDOG_EXPIRY {
        assert!(!advance_field(clio), "field {field}");
        let expected = 0x0e00 | if field == 8 { 8 } else { 0 };
        assert_eq!(clio.peek_word(0x0028), expected, "field {field}");
    }
    write(clio, 0x002c, 0x0b);
    assert_eq!(clio.peek_word(0x0028), 0x0e00);
    for _ in 1..crate::sync::WDOG_EXPIRY {
        assert!(!advance_field(clio));
    }
    assert!(advance_field(clio));
    assert_eq!(clio.peek_word(0x0028), 0x0e04);
    assert!(!advance_field(clio));
}

#[test]
fn watchdog_reset_preserves_raster_and_timer_registers() {
    let mut clio = ntsc();
    write(&mut clio, 0x0040, 1 << 30);
    write(&mut clio, 0x0048, 1 << 30);
    write(&mut clio, 0x0050, 0x0001_0000);
    write(&mut clio, 0x0060, 1);
    write(&mut clio, 0x0068, 1 << 8);
    write(&mut clio, 0x0200, 0x1111_1111);
    write(&mut clio, 0x0208, 0x1111_1111);
    for channel in 0..16 {
        write(&mut clio, 0x0100 + 8 * channel, 7 + channel);
        write(&mut clio, 0x0104 + 8 * channel, 32 + channel);
    }
    write(&mut clio, 0x0008, 19);
    write(&mut clio, 0x000C, 41);
    clio.state.hcnt = 123;
    clio.state.vcnt = 19;
    clio.state.f0_odd = true;
    clio.state.field_index = 45;
    clio.state.dot_emitted = true;
    clio.state.vint_sampled = true;
    clio.state.raster_retime = 3;
    clio.state.wdog_armed = true;
    clio.state.wdog_count = 3;
    write(&mut clio, 0x0084, 0x44);
    write(&mut clio, 0x0400, 0xa00);
    assert!(clio.record_dipir(0x81));
    clio.latch_badbits_priv();
    assert!(clio.fiq_asserted());
    assert_eq!(clio.peek_word(0x0050), 0x0001_0000);
    assert_eq!(clio.peek_word(0x0060), 0x0103);
    clio.watchdog_reset();
    assert_eq!(clio.peek_word(0x0028), 2);
    assert_eq!(clio.peek_word(0x0400), 0x80);
    for offset in [
        0x0040, 0x0050, 0x0058, 0x0060, 0x0068, 0x0084, 0x0200, 0x0208, 0x0410,
    ] {
        assert_eq!(clio.peek_word(offset), 0, "offset {offset:#06x}");
    }
    assert_eq!(clio.peek_word(0x0048), 1 << 31); // Hardwired secondary summary enable.
    assert!(!clio.state.wdog_armed);
    assert_eq!(clio.state.wdog_count, 0);
    assert_eq!(
        (clio.state.hcnt, clio.state.vcnt, clio.state.field_index),
        (123, 19, 45)
    );
    assert!(clio.state.f0_odd && clio.state.dot_emitted && clio.state.vint_sampled);
    assert_eq!(clio.raster_retime(), 3);
    assert_eq!((clio.peek_word(0x0008), clio.peek_word(0x000C)), (19, 41));
    for channel in 0..16 {
        assert_eq!(clio.peek_word(0x0100 + 8 * channel), 7 + channel);
        assert_eq!(clio.peek_word(0x0104 + 8 * channel), 32 + channel);
    }
    assert!(!clio.fiq_asserted());
    assert!(!advance_field(&mut clio));
}

#[test]
fn reset_causes_watchdog_and_software_reset_order() {
    let mut clio = ntsc();
    exercise_watchdog_counter(&mut clio);
    clio.watchdog_reset();
    write(&mut clio, 0x0028, 2);
    assert_eq!(clio.peek_word(0x0028), 2);
    write(&mut clio, 0x0028, 0);
    assert_eq!(clio.peek_word(0x0028), 0);

    write(&mut clio, 0x0084, 0x88);
    assert!(clio.force_watchdog());
    assert_eq!(clio.peek_word(0x0028), 4);
    assert!(!advance_field(&mut clio));
    write(&mut clio, 0x002c, 0x0b);
    assert!(advance_field(&mut clio));
    assert!(clio.record_dipir(0x81));
    write(&mut clio, 0x0400, 0xa00);
    assert_eq!(
        clio.write_word(0x0028, 0x10),
        ClioWriteOutcome::SoftReset { clear_dipir: false }
    );
    clio.soft_reset(false);
    assert_eq!(clio.peek_word(0x0410), 0x8081);
    assert_eq!(clio.peek_word(0x0400), 0x80);
    assert!(!advance_field(&mut clio));

    write(&mut clio, 0x0200, 0x77);
    write(&mut clio, 0x0100, 12);
    write(&mut clio, 0x0048, 1 << 30);
    write(&mut clio, 0x0040, 1 << 30);
    assert_eq!(
        clio.write_word(0x17fc, 1),
        ClioWriteOutcome::DsppControl {
            offset: 0x17fc,
            value: 1
        }
    );
    clio.set_vcnt(0x804);
    clio.set_hcnt(5);
    assert_eq!(
        clio.write_word(0x0028, 0x30),
        ClioWriteOutcome::SoftReset { clear_dipir: true }
    );
    assert_eq!(clio.peek_word(0x0410), 0x8081);
    clio.soft_reset(true);
    for (offset, expected) in [
        (0x0028, 0x44),
        (0x0030, 5),
        (0x0034, 0x804),
        (0x0084, 0x88),
        (0x0100, 12),
        (0x0200, 0x77),
        (0x0400, 0x80),
        (0x0410, 0x4081),
        (0x17fc, 0),
    ] {
        assert_eq!(clio.peek_word(offset), expected);
    }
    assert!(clio.fiq_asserted());
    write(&mut clio, 0x0028, 0x40);
    assert_eq!(clio.peek_word(0x0028), 0x44);
    write(&mut clio, 0x0028, 0);
    assert_eq!(clio.peek_word(0x0028), 4);
}

#[test]
fn gpio_reads_pins_and_requires_output_direction() {
    let mut clio = Clio::power_on(ClioRevision::Green, ClioStandard::Pal);
    assert_eq!(clio.peek_word(0x0084), 1);
    clio.set_external_pads(0xff);
    write(&mut clio, 0x0084, 0x47);
    assert_eq!(clio.peek_word(0x0084), 0x4f);
    assert!(clio.rom2_selected());
    assert!(!clio.audio_enabled());
    assert!(!clio.force_watchdog());
    write(&mut clio, 0x0084, 0x72);
    assert_eq!(clio.peek_word(0x0084), 0x7a);
    assert!(!clio.rom2_selected());
    assert!(clio.audio_enabled());
}

#[test]
fn timer_scan_inserts_336_ticks_after_sixteen_slots() {
    let mut clio = ntsc();
    write(&mut clio, 0x0200, 3);
    write(&mut clio, 0x0104, 0xffff_0001);
    write(&mut clio, 0x0220, 336);
    assert_eq!(clio.ticks_until_next_timer_step(), 4);
    clio.advance_b_ticks(3);
    assert_eq!(clio.peek_word(0x0100), 0);
    assert_eq!(clio.ticks_until_next_timer_step(), 1);
    clio.advance_b_ticks(1);
    assert_eq!(clio.peek_word(0x0100), 1);
    clio.advance_b_ticks(60);
    assert_eq!(clio.state().timer_slot, 16);
    assert_eq!(clio.ticks_until_next_timer_step(), 340);
    clio.advance_b_ticks(336);
    assert_eq!(clio.state().timer_slot, 0);
    assert_eq!(clio.peek_word(0x0100), 1);
    clio.advance_b_ticks(3);
    assert_eq!(clio.peek_word(0x0100), 1);
    clio.advance_b_ticks(1);
    assert_eq!(clio.peek_word(0x0100), 0);
    assert_eq!(clio.peek_word(0x0204), 3);
}

#[test]
fn slack_write_is_sampled_at_end_of_scan() {
    let mut clio = ntsc();
    write(&mut clio, 0x0220, 0x400);
    assert_eq!(clio.peek_word(0x0220), 0);
    clio.advance_b_ticks(64);
    assert_eq!(clio.state().timer_slot, 0);
    assert_eq!(clio.ticks_until_next_timer_step(), 4);

    write(&mut clio, 0x0220, 18);
    clio.advance_b_ticks(64);
    assert_eq!(clio.ticks_until_next_timer_step(), 22);
    write(&mut clio, 0x0220, 2);
    assert_eq!(clio.ticks_until_next_timer_step(), 22);
    clio.advance_b_ticks(18 + 64);
    assert_eq!(clio.ticks_until_next_timer_step(), 6);
}

#[test]
fn timer_cascade_latches_odd_interrupts_and_clears_carry_on_disabled_slots() {
    let mut clio = ntsc();
    // U-1045 baseline: a disabled predecessor clears the cascade carry.
    write(&mut clio, 0x0200, 0x5051);
    clio.advance_b_ticks(16);
    for (offset, expected) in [(0x0100, 0xffff), (0x0108, 0xffff), (0x0118, 0)] {
        assert_eq!(clio.peek_word(offset), expected);
    }
    assert_eq!(clio.peek_word(0x0204), 0x5040);
    assert_eq!(clio.peek_word(0x0040), 1 << 10);
    for offset in [0x0100, 0x0108] {
        write(&mut clio, offset, 0);
    }
    write(&mut clio, 0x0200, 0x5551);
    clio.advance_b_ticks(128);
    assert_eq!(clio.peek_word(0x0040), (1 << 10) | (1 << 9));
    for offset in [0x0100, 0x0108, 0x0110, 0x0118] {
        assert_eq!(clio.peek_word(offset), 0xffff);
    }

    let mut clio = ntsc();
    write(&mut clio, 0x0200, 0x1111_1111);
    write(&mut clio, 0x0208, 0x1111_1111);
    for timer in 0..16 {
        clio.step_timer_slot();
        let pending = if timer & 1 == 0 {
            0
        } else {
            1 << (10 - (timer >> 1))
        };
        assert_eq!(clio.peek_word(0x0040), pending);
        write(&mut clio, 0x0044, pending);
    }
    assert_eq!(clio.peek_word(0x0208), 0);
    assert_eq!(clio.peek_word(0x0178), 0xffff);
}

#[test]
fn raster_counters_and_vint_pulses_cover_both_field_parities() {
    for (standard, dots, even, odd) in [
        (ClioStandard::Ntsc, 780, 263, 262),
        (ClioStandard::Pal, 944, 312, 313),
    ] {
        let mut clio = Clio::power_on(ClioRevision::Green, standard);
        assert_eq!(clio.line_dots(), dots);
        assert_eq!(clio.field_lines(), even);
        write(&mut clio, 0x0008, 0xf800);
        write(&mut clio, 0x000c, 1);
        assert_eq!(clio.peek_word(0x0008), 0);
        for parity in [0, 0x800] {
            clio.set_vcnt(parity);
            assert!(!clio.advance_dots(3).vint0);
            let compare = clio.advance_dots(1);
            assert!(compare.vint0 && !compare.vint1 && !compare.pcsc);
            write(&mut clio, 0x0044, 3);
            assert!(!clio.advance_dots(1).vint0);
            assert_eq!(clio.peek_word(0x0040), 0);
            assert_eq!(clio.peek_word(0x0030), 5);
            let events = clio.advance_dots(u32::from(dots) - 5);
            assert!(events.pcsc && !events.vint0 && !events.vint1 && !events.field_end);
            assert_eq!(clio.peek_word(0x0034), u32::from(parity) | 1);
            assert!(clio.advance_dots(4).vint1);
            assert_eq!(clio.peek_word(0x0040), 2);
            write(&mut clio, 0x0044, 3);
            let last = clio.field_lines() - 1;
            clio.set_vcnt(parity | last);
            clio.set_hcnt(dots - 1);
            let events = clio.advance_dots(1);
            assert!(events.field_end && events.pcsc && !events.vint0);
            assert_eq!(clio.peek_word(0x0034), u32::from(parity ^ 0x800));
            assert_eq!(clio.field_lines(), if parity == 0 { odd } else { even });
        }
        let line = clio.advance_line();
        assert!(line.pcsc && line.vint1);
        write(&mut clio, 0x0044, 3);
        assert!(!clio.advance_dots(6).vint1);
    }
}

#[test]
fn xbus_expctl_grants_and_dma_reset_readback() {
    let mut clio = ntsc();
    write(&mut clio, 0x0400, 0x0e40); // DMAON | DMAWR and writes to read-only bits
    write(&mut clio, 0x0304, 1 << 20);
    assert_eq!(clio.exp_ctl(), 0x0e80);
    assert!(!clio.xbus_dma_allowed());

    write(&mut clio, 0x0404, 0x00c0);
    assert!(clio.xbus_dma_allowed());
    write(&mut clio, 0x0400, 0x0080);
    assert_eq!(clio.exp_ctl(), 0x0e80);
    assert!(!clio.xbus_dma_allowed());
    assert!(clio.xbus_dma_requested());

    write(&mut clio, 0x0400, 0x4000);
    assert_eq!(clio.exp_ctl(), 0x0280);
    assert!(!clio.xbus_dma_requested());
    write(&mut clio, 0x0400, 0x8800);
    assert_eq!(clio.exp_ctl(), 0xc280);
    write(&mut clio, 0x0400, 0x0800);
    write(&mut clio, 0x0304, (1 << 20) | 1);
    assert_eq!(clio.exp_ctl(), 0xc280);
    assert_eq!(clio.peek_word(0x0304), 1);
    write(&mut clio, 0x0404, 0x4000);
    assert_eq!(clio.exp_ctl(), 0xc280);
    write(&mut clio, 0x0404, 0x8000);
    assert_eq!(clio.exp_ctl(), 0x0280);
    assert!(!clio.xbus_dma_requested());

    write(&mut clio, 0x0400, 0x0800);
    clio.finish_xbus_dma();
    assert_eq!(clio.exp_ctl(), 0x0e80);
    write(&mut clio, 0x0404, 0x0800);
    assert_eq!(clio.exp_ctl(), 0x0280);
}

#[test]
fn xbus_softres_clrdip_clears_stale_dipir_and_host_registers() {
    let mut clio = ntsc();
    assert!(clio.record_dipir(0x80));
    assert!(clio.record_dipir(0x81));
    clio.soft_reset(true);
    assert_eq!(clio.peek_word(0x0410), 0x4080);
    assert_eq!(clio.peek_word(0x0414), 0x4081);
    assert!(clio.record_dipir(0x82));
    write(&mut clio, 0x0400, 0x0a00);
    write(&mut clio, 0x0304, (1 << 20) | 1);
    write(&mut clio, 0x0408, 0x3579_1357);
    write(&mut clio, 0x040c, 16);
    let _ = clio.write_word(0x0500, 0x82);
    clio.raise_int1(1 << 5);
    clio.soft_reset(true);
    assert_eq!(clio.peek_word(0x0410), 0x4082);
    assert_eq!(clio.peek_word(0x0414), 0);
    assert_eq!(clio.peek_word(0x0060), 1 << 5);
    assert_eq!(clio.peek_word(0x0304), 1);
    assert_eq!(clio.exp_ctl(), 0x0080);
    for offset in [0x0408, 0x040c, 0x0500] {
        assert_eq!(clio.peek_word(offset), 0);
    }
}

#[test]
fn xbus_mirrors_forward_bytes_and_dipir_gates_cycles() {
    let mut clio = ntsc();
    write(&mut clio, 0x0400, 0xffff);
    assert_eq!(clio.peek_word(0x0400), 0xc280);
    write(&mut clio, 0x0404, 0x8880);
    assert_eq!(clio.peek_word(0x0404), 0x0200);
    write(&mut clio, 0x0408, 0xa5bc_9137);
    write(&mut clio, 0x040c, u32::MAX);
    assert_eq!(clio.peek_word(0x0408), 0xa5bc_9137);
    assert_eq!(clio.peek_word(0x040c), 0x00ff_ffff);

    for mirror in (0..64).step_by(4) {
        assert_eq!(
            clio.write_word(0x0500 + mirror, 0xaa00_0082),
            ClioWriteOutcome::Xbus {
                op: XbusCpuWriteOp::Select(0x82),
                dev_sel: 0x82
            },
        );
        assert_eq!(
            clio.read_word(0x0500 + mirror),
            ClioReadOutcome::Value(0x82)
        );
        assert_eq!(clio.peek_word(0x0400) & 0xc0, 0x80);
        for (base, read, write) in [
            (0x0540, XbusCpuReadOp::Poll, XbusCpuWriteOp::Poll(0xa6)),
            (
                0x0580,
                XbusCpuReadOp::CmdStat,
                XbusCpuWriteOp::CmdStat(0xa6),
            ),
            (0x05c0, XbusCpuReadOp::Data, XbusCpuWriteOp::Data(0xa6)),
        ] {
            assert_eq!(clio.peek_word(base + mirror), 0);
            assert_eq!(
                clio.read_word(base + mirror),
                ClioReadOutcome::Xbus {
                    op: read,
                    dev_sel: 0x82
                },
            );
            assert_eq!(
                clio.write_word(base + mirror, 0x1234_56a6),
                ClioWriteOutcome::Xbus {
                    op: write,
                    dev_sel: 0x82
                },
            );
        }
    }

    assert!(clio.record_dipir(0x82));
    assert!(!clio.record_dipir(0x82));
    assert_eq!(clio.peek_word(0x0410), 0x8082);
    assert_eq!(clio.peek_word(0x0060), 2);
    assert!(clio.dipir_allows_read(XbusCpuReadOp::Poll, 0x82));
    assert!(clio.dipir_allows_read(XbusCpuReadOp::Poll, 0x83));
    assert!(!clio.dipir_allows_read(XbusCpuReadOp::Data, 0x82));
    assert!(!clio.dipir_allows_write(XbusCpuWriteOp::CmdStat(0), 0x82));
    assert!(!clio.dipir_allows_dma(0x82));
    assert!(clio.dipir_allows_dma(0x83));
    write(&mut clio, 0x0064, 2);

    assert!(clio.record_dipir(0x83));
    assert!(!clio.record_dipir(0x84));
    assert_eq!(clio.peek_word(0x0414), 0x8083);
    assert_eq!(clio.peek_word(0x0060), 0);
    assert!(clio.dipir_allows_write(XbusCpuWriteOp::Select(0x84), 0x84));
    assert!(clio.dipir_allows_write(XbusCpuWriteOp::Poll(0), 0x83));
    assert!(!clio.dipir_allows_write(XbusCpuWriteOp::Poll(0), 0x84));
    assert!(!clio.dipir_allows_read(XbusCpuReadOp::CmdStat, 0x84));
    assert!(!clio.dipir_allows_dma(0x84));
    assert_eq!(
        clio.read_word(0x05c0),
        ClioReadOutcome::Xbus {
            op: XbusCpuReadOp::Data,
            dev_sel: 0x82
        },
    );
    clio.soft_reset(true);
    assert_eq!(clio.peek_word(0x0410), 0x4082);
    assert_eq!(clio.peek_word(0x0414), 0x4083);
    assert!(clio.dipir_allows_dma(0x82));
    assert!(clio.dipir_allows_dma(0x84));
}

#[test]
fn fifo_init_and_dma_masks_are_channel_local() {
    let mut clio = ntsc();
    clio.state.ei_fifo_stat[0] = 0x17;
    clio.state.ei_fifo_stat[1] = 0x14;
    clio.state.eo_fifo_stat[0] = 0x11;
    clio.state.eo_fifo_stat[1] = 0x12;
    clio.state.badbits = 0x0013_0003;

    write(&mut clio, 0x0050, u32::MAX);
    assert_eq!(clio.peek_word(0x0054), 0x3fff_0000);
    write(&mut clio, 0x0054, (1 << 29) | 1);
    assert_eq!(clio.peek_word(0x0050), 0x1fff_0000);
    write(&mut clio, 0x0304, u32::MAX);
    assert_eq!(clio.peek_word(0x0308), 0x601f_ffff);
    write(&mut clio, 0x0308, 1 << 29);

    assert_eq!(clio.read_word(0x0380), ClioReadOutcome::Value(0x17));
    assert_eq!(clio.read_word(0x03c0), ClioReadOutcome::Value(0x11));
    assert_eq!(
        clio.write_word(0x0300, 0x0011_0001),
        ClioWriteOutcome::FifoInit(0x0011_0001)
    );
    assert_eq!(clio.peek_word(0x0300), 0);
    assert_eq!(clio.peek_word(0x0304), 0x401e_fffe);
    assert_eq!(clio.peek_word(0x0058), 0x0012_0002);
    assert_eq!(clio.peek_word(0x0380), 0);
    assert_eq!(clio.peek_word(0x0384), 0x14);
    assert_eq!(clio.peek_word(0x03c0), 0);
    assert_eq!(clio.peek_word(0x03c4), 0x12);
}

#[test]
fn dspp_mailbox_reset_and_host_windows() {
    let mut clio = ntsc();
    clio.state.semaphore = 0x0007_0000;
    clio.state.dspp_reload = 77;
    clio.state.dspp_int = 0x1234;
    assert_eq!(
        clio.write_word(0x17d0, 0xffff_cafe),
        ClioWriteOutcome::DsppSemaphore {
            value: 0xcafe,
            ack_only: false
        },
    );
    assert_eq!(clio.peek_word(0x17d0), 0x0008_cafe);
    assert_eq!(
        clio.write_word(0x17d4, 0),
        ClioWriteOutcome::DsppSemaphore {
            value: 0,
            ack_only: true
        },
    );
    assert_eq!(clio.peek_word(0x17d0), 0x000a_cafe);
    for (offset, kind, expected) in [
        (0x17e4, DsppResetKind::Soft, 77),
        (0x17e8, DsppResetKind::Full, 565),
    ] {
        assert_eq!(
            clio.write_word(0x17fc, 3),
            ClioWriteOutcome::DsppControl {
                offset: 0x17fc,
                value: 3
            },
        );
        assert_eq!(
            clio.write_word(offset, 0),
            ClioWriteOutcome::DsppReset(kind)
        );
        assert_eq!(clio.peek_word(0x17fc), 2);
        assert_eq!(clio.peek_word(0x39dc), 0x1234_0000 | expected);
        assert_eq!(clio.peek_word(0x3fb8), 0x1234);
        assert_eq!(clio.peek_word(0x3fbc), expected);
    }
    for (offset, packed, is_program) in [
        (0x1808, true, true),
        (0x2008, false, true),
        (0x3008, true, false),
        (0x3408, false, false),
    ] {
        assert_eq!(
            clio.write_word(offset, 0xabcd_2345),
            ClioWriteOutcome::DsppMemWrite {
                packed,
                is_program,
                offset: 8,
                value: 0xabcd_2345
            },
        );
    }
    assert_eq!(clio.read_word(0x3800), ClioReadOutcome::Value(0));
    assert_eq!(clio.read_word(0x3c00), ClioReadOutcome::Value(0));
    assert_eq!(clio.read_word(0x3a00), ClioReadOutcome::Unmapped);
}

struct Bytes(Vec<u8>);

impl Put for Bytes {
    fn put(&mut self, bytes: &[u8]) {
        self.0.extend_from_slice(bytes);
    }
}

#[test]
fn positional_and_file_round_trip_at_partial_cut() {
    assert_eq!(CHUNK, *b"CLIO");
    assert_eq!(VERSION, 2);
    let mut source = Clio::power_on(ClioRevision::Anvil, ClioStandard::Pal);
    write(&mut source, 0x0200, 0x53);
    write(&mut source, 0x0104, 0xabcd);
    write(&mut source, 0x0048, 1 << 10);
    source.advance_b_ticks(5);
    assert_eq!(source.state().timer_slot, 1);
    assert!(source.state().timer_carry);
    assert!(source.record_dipir(0x8e));
    assert!(source.advance_dots(4).vint0);

    let state = *source.state();
    let mut positional = Bytes(Vec::new());
    let mut file = Bytes(Vec::new());
    state.put(&mut positional);
    state.put_file(&mut file);
    assert_eq!(positional.0.len(), ClioState::WIRE_LEN);
    assert_eq!(file.0.len(), ClioState::FILE_LEN);
    assert_eq!(&positional.0[..2], &[2, 1]);

    let mut positional_input = positional.0.as_slice();
    let mut file_input = file.0.as_slice();
    let mut from_positional = *ntsc().state();
    let mut from_file = from_positional;
    from_positional.get(&mut positional_input).unwrap();
    from_file.get_file(&mut file_input).unwrap();
    assert!(positional_input.is_empty() && file_input.is_empty());
    assert_eq!(from_positional, state);
    assert_eq!(from_file, state);

    let mut restored = Clio::from_state(from_positional).unwrap();
    assert_eq!(restored.state(), source.state());
    restored.load_state(from_file).unwrap();
    source.advance_b_ticks(3);
    restored.advance_b_ticks(3);
    assert!(restored.fiq_asserted());
    assert_eq!(restored.state(), source.state());
}

#[test]
fn validation_rejects_bad_registers_and_timer_phases_before_loading() {
    let mut clio = ntsc();
    let original = *clio.state();
    let mutations: [fn(&mut ClioState); 11] = [
        |s| s.timer_slot = 17,
        |s| s.slack = 1024,
        |s| s.hcnt = 780,
        |s| s.vcnt = 267,
        |s| s.vint0 = 0x800,
        |s| s.vint1 = 0x800,
        |s| s.xfrcnt = 0x0100_0000,
        |s| s.timer_ctrl[15] = 0x10,
        |s| s.slot_b_rem = 0,
        |s| s.slot_b_rem = 5,
        |s| {
            s.timer_slot = 16;
            s.slot_b_rem = 1024;
        },
    ];
    for mutate in mutations {
        let mut bad = original;
        mutate(&mut bad);
        assert_eq!(bad.validate(), Err(StateError::InvalidScalar));
        assert_eq!(clio.load_state(bad), Err(StateError::InvalidScalar));
        assert_eq!(*clio.state(), original);
    }
    let mut zero_slack = original;
    zero_slack.timer_slot = 16;
    zero_slack.slot_b_rem = 0;
    clio.load_state(zero_slack).unwrap();
    assert_eq!(clio.ticks_until_next_timer_step(), 4);
    clio.advance_b_ticks(0);
    assert_eq!(clio.state(), &zero_slack);
    clio.advance_b_ticks(1);
    assert_eq!(clio.state().timer_slot, 0);
    assert_eq!(clio.ticks_until_next_timer_step(), 3);
    assert_eq!(clio.validate(), Ok(()));
}

#[test]
fn integrated_vdlp_scanline_hdelay_serial_window_and_v2_validation() {
    use crate::vdlp::TDO_CLIO_SOURCE_ID;
    use crate::{VdlDmaControl, VdlpDot};
    use top_bus::av::PixelCode;

    let mut clio = Clio::power_on(ClioRevision::Green, ClioStandard::Ntsc);
    write(&mut clio, 0x0080, 10); // HDELAY = 10 -> h_start = 120 + 10 = 130.
    // Advance to line 5 (NTSC VDL start line).
    for _ in 0..5 {
        let _ = clio.advance_line();
    }
    assert!(clio.is_vdl_start_line());
    assert!(clio.is_active_display_line());
    clio.set_hcnt(0);

    let entry = [
        VdlDmaControl::BITMAP | (3 << 9) | 1,
        0x0020_0000,
        0x0020_0000,
        0,
        0x0112_3456, // CLUT entry 1 = 0x123456
        0xE0AB_CDEF, // Background = 0xABCDEF
        0xC000_0020, // Blue LSB from framebuffer bit 0
    ];
    let (width, bitmap) = clio.begin_vdl_scanline(Some(&entry), true, false);
    assert_eq!((width, bitmap), (320, true));
    assert_eq!(clio.vdlp_h_start(), 130);
    assert_eq!(clio.vdlp_active_dots(), 640);
    assert!(!clio.serial_clocks_active());
    assert_eq!(clio.vdlp_source_column(), None);

    // Advance across HBlank to dot 130 (first active dot).
    let _ = clio.advance_dots(130);
    assert!(clio.serial_clocks_active());
    assert_eq!(clio.vdlp_source_column(), Some(0));
    let dot_in = VdlpDot {
        current: [0x0421; 3],
        previous: [0x0421; 3],
        overlay: None,
    };
    let px = clio.render_current_dot(dot_in);
    assert_eq!(
        px,
        PixelCode::rgb888(TDO_CLIO_SOURCE_ID, Some([0x12, 0x34, 0x56]))
    );
    assert!(clio.validate().is_ok());

    // Mid-line checkpoint validation rejects mismatched dot cursor or h_start.
    let mid = *clio.state();
    let mut bad_h = mid;
    bad_h.vdlp_h_start = 200;
    assert_eq!(bad_h.validate(), Err(StateError::InvalidScalar));
    let mut bad_idle = mid;
    bad_idle.vdlp_line_active = false;
    assert_eq!(bad_idle.validate(), Err(StateError::InvalidScalar));

    // PAL with PAL_SELECT selects 384 source pixels (768 output dots).
    let mut pal = Clio::power_on(ClioRevision::Anvil, ClioStandard::Pal);
    for _ in 0..8 {
        let _ = pal.advance_line();
    }
    assert!(pal.is_vdl_start_line());
    pal.set_hcnt(0);
    let pal_entry = [
        VdlDmaControl::BITMAP | (1 << 9) | 1,
        0x0020_0000,
        0x0020_0000,
        0,
        0xC000_0000 | (1 << 27), // PAL_SELECT
    ];
    let (p_width, p_bitmap) = pal.begin_vdl_scanline(Some(&pal_entry), true, false);
    assert_eq!((p_width, p_bitmap), (384, true));
    assert_eq!(pal.vdlp_active_dots(), 768);
    assert_eq!(pal.vdlp_h_start(), 144);
    assert!(pal.validate().is_ok());
}

#[test]
fn batched_scanout_preserves_pixels_and_discarded_dot_state() {
    use crate::{TDO_CLIO_SOURCE_ID, VdlDmaControl, VdlpDot};
    use top_bus::av::PixelCode;

    for standard in [ClioStandard::Ntsc, ClioStandard::Pal] {
        let mut exact = Clio::power_on(ClioRevision::Green, standard);
        while !exact.is_vdl_start_line() {
            let _ = exact.advance_dots(u32::from(exact.line_dots()));
        }
        let entry = [
            VdlDmaControl::BITMAP | (1 << 9) | 1,
            0x0020_0000,
            0x0020_0000,
            0,
            0xc200_0020,
        ];
        let _ = exact.begin_vdl_scanline(Some(&entry), true, false);
        let blank = PixelCode::rgb888(TDO_CLIO_SOURCE_ID, None);
        let _ = exact.render_blank_dot();
        assert!(!exact.vint_sampled());
        for dot in 1..=4 {
            let _ = exact.advance_dots(1);
            assert_eq!(exact.vint_sampled(), dot == 4);
            let _ = exact.render_blank_dot();
        }
        let state = *exact.state();
        let mut batched = Clio::from_state(state).unwrap();
        let mut discarded = Clio::from_state(state).unwrap();
        let input = |col: u16| VdlpDot {
            current: [col.wrapping_sub(1), col, col + 1].map(|x| 0x8000 | x),
            previous: [col.wrapping_sub(1), col, col + 1].map(|x| 0x8000 | (x ^ 0x03e0)),
            overlay: None,
        };
        let mut pixels = [blank; 944];
        let last = exact.line_dots() - 1;
        for end in [35, 198, 499, last] {
            let dots = end - exact.hcnt();
            let output = &mut pixels[..usize::from(dots)];
            batched.render_scanline_dots(output, 320, |col, previous| {
                let dot = input(col);
                let row = if previous { dot.previous } else { dot.current };
                row[1]
            });
            discarded.discard_scanline_dots(dots);
            for &pixel in output.iter() {
                let _ = exact.advance_dots(1);
                let expected = if let Some(col) = exact.vdlp_source_column() {
                    exact.render_current_dot(input(col))
                } else {
                    exact.render_blank_dot()
                };
                assert_eq!(pixel, expected);
            }
            assert_eq!(batched.state(), exact.state());
            assert_eq!(discarded.state(), exact.state());
        }
    }
}

#[test]
fn dspp_host_helpers_sync_latches_irqs_and_audout_divider() {
    use super::{DSPPGW_ERROR, DSPPGW_RUN, DSPPGW_SLEEP, DsppHostMirror, STOCK_AUDOUT_DIVIDER};

    let mut clio = ntsc();
    assert!(!clio.dma_active());
    assert!(clio.arm_ctl());
    clio.set_dma_active(true);
    clio.set_arm_ctl(false);
    assert!(clio.dma_active());
    assert!(!clio.arm_ctl());
    assert_eq!(clio.exp_ctl() & ((1 << 10) | (1 << 7)), 1 << 10);

    assert!(!clio.audout_enabled());
    write(&mut clio, 0x0024, 0xC005_0F0F);
    assert!(clio.audout_enabled());
    assert_eq!(clio.audout(), 0xC005_0F0F);
    assert_eq!(clio.audout_xaclk_divider(), STOCK_AUDOUT_DIVIDER);
    write(&mut clio, 0x0024, 0xC002_0F0F);
    assert_eq!(clio.audout_xaclk_divider(), STOCK_AUDOUT_DIVIDER / 2);
    write(&mut clio, 0x0020, 0x0003);
    assert_eq!(clio.audin(), 3);

    write(&mut clio, 0x0050, 1 << 18);
    assert!(clio.ei_dma_eol_mode(2));
    assert!(!clio.ei_dma_eol_mode(1));
    assert!(!clio.ei_dma_eol_mode(13));
    write(&mut clio, 0x0304, 0x000F_1FFF);
    assert_eq!(clio.audio_dma_enables(), 0x000F_1FFF);
    clio.disable_dma_channel(2);
    assert_eq!(clio.audio_dma_enables() & (1 << 2), 0);

    clio.raise_dspp_irq();
    clio.raise_ei_dma_irq(5);
    clio.raise_eo_dma_irq(3);
    assert_eq!(
        clio.int0_pending_effective(),
        (1 << 11) | (1 << 21) | (1 << 15)
    );

    clio.latch_badbits_priv();
    clio.latch_dspp_error();
    let mirror = DsppHostMirror {
        semaphore: 0x0004_1234,
        noise: 0x5678,
        pc: 0x0042,
        nr: 0x8380,
        sleeping: true,
        running: true,
        interrupt_word: 0xBEEF,
        reload: 400,
        fifo_errors: (1 << 3) | (1 << 17),
    };
    clio.sync_dspp_host(&mirror);
    clio.sync_dspp_fifos([0x11; 13], [0x12; 4]);
    assert_eq!(clio.peek_word(0x17d0), 0x0004_1234);
    assert_eq!(clio.peek_word(0x17f0), 0x5678);
    assert_eq!(clio.peek_word(0x17f4), 0x0042);
    assert_eq!(clio.peek_word(0x17f8), 0x8380);
    assert_eq!(clio.dspp_reload(), 400);
    assert!(clio.dspp_running());
    assert_eq!(
        clio.dspp_gw() & (DSPPGW_ERROR | DSPPGW_SLEEP | DSPPGW_RUN),
        DSPPGW_ERROR | DSPPGW_SLEEP | DSPPGW_RUN
    );
    assert_eq!(clio.badbits(), (1 << 20) | (1 << 3) | (1 << 17));
    assert_eq!(clio.peek_word(0x0380), 0x11);
    assert_eq!(clio.peek_word(0x03c0), 0x12);
    assert_eq!(clio.int1_pending_effective() & 0x0700, 0x0700);
}

#[test]
fn post_audio_latches_survive_reads_and_softreset() {
    let mut clio = ntsc();
    let values = [(0x0020, 0xF123_4567), (0x0024, 0xE001_1F1F)];
    for (offset, value) in values {
        write(&mut clio, offset, value);
        assert_eq!(clio.read_word(offset), ClioReadOutcome::Value(value));
        assert_eq!(clio.read_word(offset), ClioReadOutcome::Value(value));
    }
    clio.soft_reset(true);
    for (offset, value) in values {
        assert_eq!(clio.read_word(offset), ClioReadOutcome::Value(value));
    }
    clio.watchdog_reset();
    for (offset, _) in values {
        assert_eq!(clio.read_word(offset), ClioReadOutcome::Value(0));
    }
}

#[test]
fn post_watchdog_expiry_is_a_single_vertical_edge() {
    for forced in [false, true] {
        let mut clio = ntsc();
        write(&mut clio, 0x002C, 0x0B);
        if forced {
            write(&mut clio, 0x0084, 0x88);
        } else {
            for _ in 1..crate::sync::WDOG_EXPIRY {
                assert!(!advance_field(&mut clio));
            }
        }

        clio.set_vcnt(clio.field_lines() - 1);
        assert!(
            !clio
                .advance_dots(u32::from(clio.line_dots()) - 1)
                .watchdog_reset
        );
        assert_eq!(clio.peek_word(0x0028) & 0x0C, if forced { 4 } else { 0 });
        assert!(clio.watchdog_due());
        let expiry = clio.advance_dots(1);
        assert!(expiry.field_end && expiry.watchdog_reset);
        assert_eq!(clio.peek_word(0x0028) & 0x0C, 4);
        assert!(clio.validate().is_ok());
        assert!(!clio.advance_dots(1).watchdog_reset);

        clio.soft_reset(false);
        assert_eq!(clio.state.wdog_count, 0);
        assert!(!clio.state.wdog_armed);
        assert!(!advance_field(&mut clio));
    }
}
