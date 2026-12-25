// SPDX-License-Identifier: MPL-2.0

use super::{
    clr, exg, ext_l, ext_w, extb_l, lea, move_value, movea_value, movem_apply_load,
    movem_load_plan, movem_store_plan, movep_assemble, movep_bytes, moveq, pea, swap,
};
use crate::ea::Size;
use crate::state::{CCR_C as C, CCR_N as N, CCR_V as V, CCR_X as X, CCR_Z as Z, Registers};

#[test]
fn move_preserves_upper_bits_and_sets_nz_flags() {
    assert_eq!(
        move_value(0xAABB_CCDD, 0x00, Size::Byte, X | N | V | C),
        (0xAABB_CC00, X | Z)
    );
    assert_eq!(
        move_value(0xAABB_CCDD, 0x80, Size::Byte, X | Z | V | C),
        (0xAABB_CC80, X | N)
    );
    assert_eq!(
        move_value(0xAABB_CCDD, 0x1234, Size::Word, X | N | Z | V | C),
        (0xAABB_1234, X)
    );
    assert_eq!(
        move_value(0xAABB_CCDD, 0x8000, Size::Word, V | C),
        (0xAABB_8000, N)
    );
    assert_eq!(
        move_value(0x1111_2222, 0x0000_0000, Size::Long, X | N | V | C),
        (0x0000_0000, X | Z)
    );
    assert_eq!(
        move_value(0x1111_2222, 0x8000_0001, Size::Long, V | C),
        (0x8000_0001, N)
    );
}

#[test]
fn movea_and_moveq_sign_extend_properly() {
    assert_eq!(movea_value(0x0000_8000, Size::Word), 0xFFFF_8000);
    assert_eq!(movea_value(0x0000_7FFF, Size::Word), 0x0000_7FFF);
    assert_eq!(movea_value(0x1234_5678, Size::Long), 0x1234_5678);

    assert_eq!(moveq(0x00, X | N | V | C), (0x0000_0000, X | Z));
    assert_eq!(moveq(0x7F, N | Z | V | C), (0x0000_007F, 0));
    assert_eq!(moveq(0x80, X | Z | V | C), (0xFFFF_FF80, X | N));
    assert_eq!(moveq(0xFF, Z | V | C), (0xFFFF_FFFF, N));
}

#[test]
fn clr_clears_sized_bits_and_sets_only_z() {
    assert_eq!(
        clr(0xDEAD_BEEF, Size::Byte, X | N | V | C),
        (0xDEAD_BE00, X | Z)
    );
    assert_eq!(clr(0xDEAD_BEEF, Size::Word, N | V | C), (0xDEAD_0000, Z));
    assert_eq!(
        clr(0xDEAD_BEEF, Size::Long, X | N | V | C),
        (0x0000_0000, X | Z)
    );
}

#[test]
fn swap_ext_and_extb_follow_destination_width() {
    assert_eq!(swap(0x1234_8000, X | Z | V | C), (0x8000_1234, X | N));
    assert_eq!(swap(0x0000_0000, N | V | C), (0x0000_0000, Z));
    assert_eq!(swap(0x0000_7FFF, X | N | Z | V | C), (0x7FFF_0000, X));

    assert_eq!(ext_w(0xABCD_0080, X | Z | V | C), (0xABCD_FF80, X | N));
    assert_eq!(ext_w(0xABCD_FF7F, N | Z | V | C), (0xABCD_007F, 0));
    assert_eq!(ext_w(0xABCD_FF00, X | N | V | C), (0xABCD_0000, X | Z));

    assert_eq!(ext_l(0x1234_8000, X | Z | V | C), (0xFFFF_8000, X | N));
    assert_eq!(ext_l(0xFFFF_7FFF, N | Z | V | C), (0x0000_7FFF, 0));
    assert_eq!(ext_l(0xFFFF_0000, X | N | V | C), (0x0000_0000, X | Z));

    assert_eq!(extb_l(0x1234_5680, X | Z | V | C), (0xFFFF_FF80, X | N));
    assert_eq!(extb_l(0xFFFF_FF7F, N | Z | V | C), (0x0000_007F, 0));
    assert_eq!(extb_l(0xFFFF_FF00, X | N | V | C), (0x0000_0000, X | Z));
}

#[test]
fn exg_lea_and_pea_do_not_change_flags() {
    assert_eq!(exg(0x1122_3344, 0xAABB_CCDD), (0xAABB_CCDD, 0x1122_3344));
    assert_eq!(lea(0x0012_3456), 0x0012_3456);
    assert_eq!(pea(0x0000_2000, 0x0012_3456), (0x0000_1FFC, 0x0012_3456));
}

#[test]
fn movem_predec_stores_base_minus_size_on_68020() {
    let mut regs = Registers::reset();
    regs.d[0] = 0x1111_2222;
    regs.a[2] = 0x0000_2000;
    regs.a[3] = 0x3333_4444;
    // Predecrement mask: bit 4 = A3, bit 5 = A2, bit 15 = D0.
    let mask = (1 << 4) | (1 << 5) | (1 << 15);

    let long_plan = movem_store_plan(mask, 0, Size::Long, Some(2), &regs);
    assert_eq!(long_plan.count, 3);
    assert_eq!(long_plan.final_base, 0x0000_1FF4);
    assert_eq!(
        (
            long_plan.steps[0].reg_index,
            long_plan.steps[0].address,
            long_plan.steps[0].value
        ),
        (11, 0x0000_1FFC, 0x3333_4444)
    );
    // 68020 writes A2_initial - 4 (0x1FFC), not 0x2000 (68000) or 0x1FF4.
    assert_eq!(
        (
            long_plan.steps[1].reg_index,
            long_plan.steps[1].address,
            long_plan.steps[1].value
        ),
        (10, 0x0000_1FF8, 0x0000_1FFC)
    );
    assert_eq!(
        (
            long_plan.steps[2].reg_index,
            long_plan.steps[2].address,
            long_plan.steps[2].value
        ),
        (0, 0x0000_1FF4, 0x1111_2222)
    );

    let word_plan = movem_store_plan(mask, 0, Size::Word, Some(2), &regs);
    assert_eq!(word_plan.count, 3);
    assert_eq!(word_plan.final_base, 0x0000_1FFA);
    // 68020 writes low word of (A2_initial - 2) = 0x1FFE.
    assert_eq!(
        (
            word_plan.steps[1].reg_index,
            word_plan.steps[1].address,
            word_plan.steps[1].value
        ),
        (10, 0x0000_1FFC, 0x1FFE)
    );
    assert_eq!(
        (
            word_plan.steps[2].reg_index,
            word_plan.steps[2].address,
            word_plan.steps[2].value
        ),
        (0, 0x0000_1FFA, 0x2222)
    );
}

#[test]
fn movem_control_and_postinc_follow_ascending_order_and_overwrite_base() {
    let mut regs = Registers::reset();
    regs.d[0] = 0xAAAA_BBBB;
    regs.a[2] = 0x0000_4000;
    // Control/postinc mask: bit 0 = D0, bit 10 = A2.
    let mask = (1 << 0) | (1 << 10);

    let store_plan = movem_store_plan(mask, 0x0000_4000, Size::Long, None, &regs);
    assert_eq!(store_plan.count, 2);
    assert_eq!(store_plan.final_base, 0x0000_4008);
    assert_eq!(
        (
            store_plan.steps[0].reg_index,
            store_plan.steps[0].address,
            store_plan.steps[0].value
        ),
        (0, 0x0000_4000, 0xAAAA_BBBB)
    );
    assert_eq!(
        (
            store_plan.steps[1].reg_index,
            store_plan.steps[1].address,
            store_plan.steps[1].value
        ),
        (10, 0x0000_4004, 0x0000_4000)
    );

    let load_plan = movem_load_plan(mask, 0x0000_4000, Size::Word);
    assert_eq!(load_plan.count, 2);
    assert_eq!(load_plan.steps[0].address, 0x0000_4000);
    assert_eq!(load_plan.steps[1].address, 0x0000_4002);

    // Postincrement load sign-extends words and overwrites A2 with final_base.
    let final_base = movem_apply_load(&mut regs, mask, 0, Size::Word, Some(2), &[0x8001, 0x1234]);
    assert_eq!(final_base, 0x0000_4004);
    assert_eq!(regs.d[0], 0xFFFF_8001);
    assert_eq!(regs.a[2], 0x0000_4004);

    // Empty mask moves nothing and keeps the base pointer unchanged.
    let empty = movem_store_plan(0, 0x0000_5000, Size::Long, Some(2), &regs);
    assert_eq!(empty.count, 0);
    assert_eq!(empty.final_base, 0x0000_4004);
}

#[test]
fn movep_splits_and_assembles_big_endian_bytes() {
    assert_eq!(
        movep_bytes(0x1122_3344, Size::Word),
        ([0x33, 0x44, 0, 0], 2)
    );
    assert_eq!(
        movep_bytes(0x1122_3344, Size::Long),
        ([0x11, 0x22, 0x33, 0x44], 4)
    );
    assert_eq!(
        movep_assemble(0xDEAD_BEEF, [0x12, 0x34, 0, 0], Size::Word),
        0xDEAD_1234
    );
    assert_eq!(
        movep_assemble(0xDEAD_BEEF, [0x12, 0x34, 0x56, 0x78], Size::Long),
        0x1234_5678
    );
}
