// SPDX-License-Identifier: MPL-2.0
//! Passive inspection of the RCP interfaces at a published cut.

use top_core::System;
use top_n64::mi::Source;
use top_rdp::dp::COUNTER_MASK;

use crate::N64;

/// The named registers of the eight interfaces, in register order within
/// each interface. Show the AI's playing buffer and programmed rates directly
/// because bus reads alias the length. SI transfer triggers hold no value.
#[must_use]
pub fn rcp_registers(system: &System<N64>) -> impl IntoIterator<Item = (&'static str, u32)> {
    let board = system.machine().board();
    let mi = &board.mi;
    let vi = &board.vi;
    let ai = &board.ai;
    let pi = |index| board.pi.read(index, mi.pending(Source::Pi));
    let ri = |index: u32| board.ram.read_interface(index * 4);
    // Reading the semaphore acquires it. Read only the copy.
    let mut sp = board.signal.interface;
    let dp = &board.display.interface;
    // The board records the counter at the last clear. Its scratch time
    // belongs to the last device access, which may precede the cut.
    let cycles = system.cut().edge / system.machine().time().rcp_clock();
    let elapsed = cycles.wrapping_sub(u64::from(dp.clock)) & u64::from(COUNTER_MASK);
    let clock = u32::try_from(elapsed).unwrap_or_default();

    [
        ("MI_MODE", mi.read(0)),
        ("MI_VERSION", mi.read(4)),
        ("MI_INTR", mi.read(8)),
        ("MI_INTR_MASK", mi.read(12)),
        ("VI_CTRL", vi.read(0)),
        ("VI_ORIGIN", vi.read(1)),
        ("VI_WIDTH", vi.read(2)),
        ("VI_V_INTR", vi.read(3)),
        ("VI_V_CURRENT", vi.read(4)),
        ("VI_BURST", vi.read(5)),
        ("VI_V_TOTAL", vi.read(6)),
        ("VI_H_TOTAL", vi.read(7)),
        ("VI_H_TOTAL_LEAP", vi.read(8)),
        ("VI_H_VIDEO", vi.read(9)),
        ("VI_V_VIDEO", vi.read(10)),
        ("VI_V_BURST", vi.read(11)),
        ("VI_X_SCALE", vi.read(12)),
        ("VI_Y_SCALE", vi.read(13)),
        ("VI_TEST_ADDR", vi.read(14)),
        ("VI_STAGED_DATA", vi.read(15)),
        ("AI_DRAM_ADDR", ai.address[0]),
        ("AI_LEN", ai.length[0]),
        ("AI_CONTROL", u32::from(ai.dma_enable)),
        ("AI_STATUS", ai.read(3)),
        ("AI_DACRATE", ai.dac_rate),
        ("AI_BITRATE", ai.bit_rate),
        ("PI_DRAM_ADDR", pi(0)),
        ("PI_CART_ADDR", pi(1)),
        ("PI_RD_LEN", pi(2)),
        ("PI_WR_LEN", pi(3)),
        ("PI_STATUS", pi(4)),
        ("PI_DOM1_LAT", pi(5)),
        ("PI_DOM1_PWD", pi(6)),
        ("PI_DOM1_PGS", pi(7)),
        ("PI_DOM1_RLS", pi(8)),
        ("PI_DOM2_LAT", pi(9)),
        ("PI_DOM2_PWD", pi(10)),
        ("PI_DOM2_PGS", pi(11)),
        ("PI_DOM2_RLS", pi(12)),
        ("RI_MODE", ri(0)),
        ("RI_CONFIG", ri(1)),
        ("RI_CURRENT_LOAD", ri(2)),
        ("RI_SELECT", ri(3)),
        ("RI_REFRESH", ri(4)),
        ("RI_LATENCY", ri(5)),
        ("RI_ERROR", ri(6)),
        ("RI_BANKS", ri(7)),
        ("SI_DRAM_ADDR", board.si.dram_address),
        ("SI_STATUS", board.si.read(6, mi.pending(Source::Si))),
        ("SP_MEM_ADDR", sp.read(0)),
        ("SP_DRAM_ADDR", sp.read(1)),
        ("SP_RD_LEN", sp.read(2)),
        ("SP_WR_LEN", sp.read(3)),
        ("SP_STATUS", sp.read(4)),
        ("SP_DMA_FULL", sp.read(5)),
        ("SP_DMA_BUSY", sp.read(6)),
        ("SP_SEMAPHORE", sp.read(7)),
        ("SP_PC", board.signal.core.registers.pc),
        ("DP_START", dp.read(0)),
        ("DP_END", dp.read(1)),
        ("DP_CURRENT", dp.read(2)),
        ("DP_STATUS", dp.read(3)),
        ("DP_CLOCK", clock),
        ("DP_BUFBUSY", dp.read(5)),
        ("DP_PIPEBUSY", dp.read(6)),
        ("DP_TMEM", dp.read(7)),
    ]
}
