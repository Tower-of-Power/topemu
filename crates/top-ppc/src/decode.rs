// SPDX-License-Identifier: MPL-2.0
//! Instruction decode tables of the 32-bit `PowerPC` instruction set as the
//! 603 implements it (\[2] appendix A; \[1] ch. 2 for the 603 additions).
//!
//! An instruction is a 32-bit word. Bits 0-5 are the primary opcode. Primary
//! opcodes 19, 31, 59 and 63 select a second table by an extended opcode in
//! bits 21-30 (ten bits) or, for the floating-point arithmetic forms, bits
//! 26-30 (five bits). The arithmetic forms of opcode 31 that have an
//! overflow-enable bit use bits 22-30 with `OE` in bit 21; the tables
//! register those at both values.
//!
//! The opcode numbers were written from memory of appendix A and are to be
//! checked line by line against it by the instruction-test ticket (C-26).
//! Reserved-bit checks (a reserved field that must be zero) are not made
//! here: the executor decides whether a set reserved bit is an illegal
//! instruction (U-5006).

/// Instruction mnemonics. Record (`Rc`) and overflow (`OE`) variants share
/// one entry; the executor reads those bits from the word.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Op {
    /// No instruction has this encoding on the 603.
    Illegal,
    // Primary opcodes.
    Twi,
    Mulli,
    Subfic,
    Cmpli,
    Cmpi,
    Addic,
    AddicRc,
    Addi,
    Addis,
    Bc,
    Sc,
    B,
    Rlwimi,
    Rlwinm,
    Rlwnm,
    Ori,
    Oris,
    Xori,
    Xoris,
    AndiRc,
    AndisRc,
    Lwz,
    Lwzu,
    Lbz,
    Lbzu,
    Stw,
    Stwu,
    Stb,
    Stbu,
    Lhz,
    Lhzu,
    Lha,
    Lhau,
    Sth,
    Sthu,
    Lmw,
    Stmw,
    Lfs,
    Lfsu,
    Lfd,
    Lfdu,
    Stfs,
    Stfsu,
    Stfd,
    Stfdu,
    // Opcode 19.
    Mcrf,
    Bclr,
    Crnor,
    Rfi,
    Crandc,
    Isync,
    Crxor,
    Crnand,
    Crand,
    Creqv,
    Crorc,
    Cror,
    Bcctr,
    // Opcode 31.
    Cmp,
    Tw,
    Subfc,
    Addc,
    Mulhwu,
    Mfcr,
    Lwarx,
    Lwzx,
    Slw,
    Cntlzw,
    And,
    Cmpl,
    Subf,
    Dcbst,
    Lwzux,
    Andc,
    Mulhw,
    Mfmsr,
    Dcbf,
    Lbzx,
    Neg,
    Lbzux,
    Nor,
    Subfe,
    Adde,
    Mtcrf,
    Mtmsr,
    Stwcx,
    Stwx,
    Stwux,
    Subfze,
    Addze,
    Mtsr,
    Stbx,
    Subfme,
    Addme,
    Mullw,
    Mtsrin,
    Dcbtst,
    Stbux,
    Add,
    Dcbt,
    Lhzx,
    Eqv,
    Tlbie,
    Eciwx,
    Lhzux,
    Xor,
    Mfspr,
    Lhax,
    Tlbia,
    Mftb,
    Lhaux,
    Sthx,
    Orc,
    Ecowx,
    Sthux,
    Or,
    Divwu,
    Mtspr,
    Dcbi,
    Nand,
    Divw,
    Mcrxr,
    Lswx,
    Lwbrx,
    Lfsx,
    Srw,
    Tlbsync,
    Lfsux,
    Mfsr,
    Lswi,
    Sync,
    Lfdx,
    Lfdux,
    Mfsrin,
    Stswx,
    Stwbrx,
    Stfsx,
    Stfsux,
    Stswi,
    Stfdx,
    Stfdux,
    Lhbrx,
    Sraw,
    Srawi,
    Eieio,
    Sthbrx,
    Extsh,
    Extsb,
    Tlbld,
    Icbi,
    Stfiwx,
    Tlbli,
    Dcbz,
    // Opcode 59 (single precision).
    Fdivs,
    Fsubs,
    Fadds,
    Fres,
    Fmuls,
    Fmsubs,
    Fmadds,
    Fnmsubs,
    Fnmadds,
    // Opcode 63 (double precision and FPSCR).
    Fdiv,
    Fsub,
    Fadd,
    Fsel,
    Fmul,
    Frsqrte,
    Fmsub,
    Fmadd,
    Fnmsub,
    Fnmadd,
    Fcmpu,
    Frsp,
    Fctiw,
    Fctiwz,
    Fcmpo,
    Mtfsb1,
    Fneg,
    Mcrfs,
    Mtfsb0,
    Fmr,
    Mtfsfi,
    Fnabs,
    Fabs,
    Mffs,
    Mtfsf,
}

/// Primary opcode table (bits 0-5). Opcodes 19, 31, 59 and 63 are resolved
/// by [`decode`] before this table is read.
static PRIMARY: [Op; 64] = {
    use Op as O;
    let mut table = [O::Illegal; 64];
    table[3] = O::Twi;
    table[7] = O::Mulli;
    table[8] = O::Subfic;
    table[10] = O::Cmpli;
    table[11] = O::Cmpi;
    table[12] = O::Addic;
    table[13] = O::AddicRc;
    table[14] = O::Addi;
    table[15] = O::Addis;
    table[16] = O::Bc;
    table[17] = O::Sc;
    table[18] = O::B;
    table[20] = O::Rlwimi;
    table[21] = O::Rlwinm;
    table[23] = O::Rlwnm;
    table[24] = O::Ori;
    table[25] = O::Oris;
    table[26] = O::Xori;
    table[27] = O::Xoris;
    table[28] = O::AndiRc;
    table[29] = O::AndisRc;
    table[32] = O::Lwz;
    table[33] = O::Lwzu;
    table[34] = O::Lbz;
    table[35] = O::Lbzu;
    table[36] = O::Stw;
    table[37] = O::Stwu;
    table[38] = O::Stb;
    table[39] = O::Stbu;
    table[40] = O::Lhz;
    table[41] = O::Lhzu;
    table[42] = O::Lha;
    table[43] = O::Lhau;
    table[44] = O::Sth;
    table[45] = O::Sthu;
    table[46] = O::Lmw;
    table[47] = O::Stmw;
    table[48] = O::Lfs;
    table[49] = O::Lfsu;
    table[50] = O::Lfd;
    table[51] = O::Lfdu;
    table[52] = O::Stfs;
    table[53] = O::Stfsu;
    table[54] = O::Stfd;
    table[55] = O::Stfdu;
    table
};

/// Fill a ten-bit extended opcode table from `(extended opcode, mnemonic)`
/// rows.
const fn extended(rows: &[(u16, Op)], with_overflow: &[(u16, Op)]) -> [Op; 1024] {
    let mut table = [Op::Illegal; 1024];
    let mut index = 0;
    while index < rows.len() {
        table[rows[index].0 as usize] = rows[index].1;
        index += 1;
    }
    index = 0;
    while index < with_overflow.len() {
        let row = with_overflow[index];
        table[row.0 as usize] = row.1;
        table[row.0 as usize + 512] = row.1;
        index += 1;
    }
    table
}

/// Opcode 19: condition register logic, branches to `LR`/`CTR`, `rfi`.
static OP19: [Op; 1024] = {
    use Op as O;
    extended(
        &[
            (0, O::Mcrf),
            (16, O::Bclr),
            (33, O::Crnor),
            (50, O::Rfi),
            (129, O::Crandc),
            (150, O::Isync),
            (193, O::Crxor),
            (225, O::Crnand),
            (257, O::Crand),
            (289, O::Creqv),
            (417, O::Crorc),
            (449, O::Cror),
            (528, O::Bcctr),
        ],
        &[],
    )
};

/// Opcode 31: integer, indexed load and store, system and cache
/// instructions.
static OP31: [Op; 1024] = {
    use Op as O;
    extended(
        &[
            (0, O::Cmp),
            (4, O::Tw),
            (11, O::Mulhwu),
            (19, O::Mfcr),
            (20, O::Lwarx),
            (23, O::Lwzx),
            (24, O::Slw),
            (26, O::Cntlzw),
            (28, O::And),
            (32, O::Cmpl),
            (54, O::Dcbst),
            (55, O::Lwzux),
            (60, O::Andc),
            (75, O::Mulhw),
            (83, O::Mfmsr),
            (86, O::Dcbf),
            (87, O::Lbzx),
            (119, O::Lbzux),
            (124, O::Nor),
            (144, O::Mtcrf),
            (146, O::Mtmsr),
            (150, O::Stwcx),
            (151, O::Stwx),
            (183, O::Stwux),
            (210, O::Mtsr),
            (215, O::Stbx),
            (242, O::Mtsrin),
            (246, O::Dcbtst),
            (247, O::Stbux),
            (278, O::Dcbt),
            (279, O::Lhzx),
            (284, O::Eqv),
            (306, O::Tlbie),
            (310, O::Eciwx),
            (311, O::Lhzux),
            (316, O::Xor),
            (339, O::Mfspr),
            (343, O::Lhax),
            (370, O::Tlbia),
            (371, O::Mftb),
            (375, O::Lhaux),
            (407, O::Sthx),
            (412, O::Orc),
            (438, O::Ecowx),
            (439, O::Sthux),
            (444, O::Or),
            (467, O::Mtspr),
            (470, O::Dcbi),
            (476, O::Nand),
            (512, O::Mcrxr),
            (533, O::Lswx),
            (534, O::Lwbrx),
            (535, O::Lfsx),
            (536, O::Srw),
            (566, O::Tlbsync),
            (567, O::Lfsux),
            (595, O::Mfsr),
            (597, O::Lswi),
            (598, O::Sync),
            (599, O::Lfdx),
            (631, O::Lfdux),
            (659, O::Mfsrin),
            (661, O::Stswx),
            (662, O::Stwbrx),
            (663, O::Stfsx),
            (695, O::Stfsux),
            (725, O::Stswi),
            (727, O::Stfdx),
            (759, O::Stfdux),
            (790, O::Lhbrx),
            (792, O::Sraw),
            (824, O::Srawi),
            (854, O::Eieio),
            (918, O::Sthbrx),
            (922, O::Extsh),
            (954, O::Extsb),
            (978, O::Tlbld),
            (982, O::Icbi),
            (983, O::Stfiwx),
            (1010, O::Tlbli),
            (1014, O::Dcbz),
        ],
        &[
            (8, O::Subfc),
            (10, O::Addc),
            (40, O::Subf),
            (104, O::Neg),
            (136, O::Subfe),
            (138, O::Adde),
            (200, O::Subfze),
            (202, O::Addze),
            (232, O::Subfme),
            (234, O::Addme),
            (235, O::Mullw),
            (266, O::Add),
            (459, O::Divwu),
            (491, O::Divw),
        ],
    )
};

/// Opcode 63, ten-bit forms: compares, moves, conversions and FPSCR.
static OP63: [Op; 1024] = {
    use Op as O;
    extended(
        &[
            (0, O::Fcmpu),
            (12, O::Frsp),
            (14, O::Fctiw),
            (15, O::Fctiwz),
            (32, O::Fcmpo),
            (38, O::Mtfsb1),
            (40, O::Fneg),
            (64, O::Mcrfs),
            (70, O::Mtfsb0),
            (72, O::Fmr),
            (134, O::Mtfsfi),
            (136, O::Fnabs),
            (264, O::Fabs),
            (583, O::Mffs),
            (711, O::Mtfsf),
        ],
        &[],
    )
};

/// Opcode 63, five-bit arithmetic forms (bits 26-30). Entry 22 (square
/// root) is absent on the 603.
static OP63_ARITH: [Op; 32] = {
    use Op as O;
    let mut table = [O::Illegal; 32];
    table[18] = O::Fdiv;
    table[20] = O::Fsub;
    table[21] = O::Fadd;
    table[23] = O::Fsel;
    table[25] = O::Fmul;
    table[26] = O::Frsqrte;
    table[28] = O::Fmsub;
    table[29] = O::Fmadd;
    table[30] = O::Fnmsub;
    table[31] = O::Fnmadd;
    table
};

/// Opcode 59, five-bit single-precision forms. Entry 22 (square root) is
/// absent on the 603.
static OP59: [Op; 32] = {
    use Op as O;
    let mut table = [O::Illegal; 32];
    table[18] = O::Fdivs;
    table[20] = O::Fsubs;
    table[21] = O::Fadds;
    table[24] = O::Fres;
    table[25] = O::Fmuls;
    table[28] = O::Fmsubs;
    table[29] = O::Fmadds;
    table[30] = O::Fnmsubs;
    table[31] = O::Fnmadds;
    table
};

/// Decode one instruction word to its mnemonic. Every table index is
/// masked to the table size.
#[must_use]
pub fn decode(word: u32) -> Op {
    let insn = Insn(word);
    let xo10 = insn.xo10() as usize;
    match insn.opcd() {
        19 => OP19[xo10],
        31 => OP31[xo10],
        59 => OP59[xo10 & 31],
        63 => match OP63_ARITH[xo10 & 31] {
            // The five-bit forms occupy every ten-bit value that ends in
            // their five bits; the ten-bit forms use values whose low five
            // bits name no arithmetic form.
            Op::Illegal => OP63[xo10],
            op => op,
        },
        opcd => PRIMARY[opcd as usize],
    }
}

/// Field accessors for one instruction word. Names follow \[2] ch. 8.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Insn(pub u32);

impl Insn {
    /// Primary opcode, bits 0-5.
    #[must_use]
    pub const fn opcd(self) -> u32 {
        self.0 >> 26
    }

    /// Ten-bit extended opcode, bits 21-30.
    #[must_use]
    pub const fn xo10(self) -> u32 {
        (self.0 >> 1) & 0x3FF
    }

    /// `rD`, `rS`, `frD`, `frS`, `TO`, `BO` or `crbD`: bits 6-10.
    #[must_use]
    pub const fn d(self) -> usize {
        ((self.0 >> 21) & 31) as usize
    }

    /// `rA`, `frA`, `BI` or `crbA`: bits 11-15.
    #[must_use]
    pub const fn a(self) -> usize {
        ((self.0 >> 16) & 31) as usize
    }

    /// `rB`, `frB`, `SH`, `NB` or `crbB`: bits 16-20.
    #[must_use]
    pub const fn b(self) -> usize {
        ((self.0 >> 11) & 31) as usize
    }

    /// `frC` or `MB`: bits 21-25.
    #[must_use]
    pub const fn c(self) -> usize {
        ((self.0 >> 6) & 31) as usize
    }

    /// `ME`: bits 26-30.
    #[must_use]
    pub const fn me(self) -> u32 {
        (self.0 >> 1) & 31
    }

    /// Record bit (`Rc`) or link bit (`LK`): bit 31.
    #[must_use]
    pub const fn rc(self) -> bool {
        self.0 & 1 != 0
    }

    /// Absolute-address bit (`AA`): bit 30.
    #[must_use]
    pub const fn aa(self) -> bool {
        self.0 & 2 != 0
    }

    /// Overflow-enable bit (`OE`): bit 21.
    #[must_use]
    pub const fn oe(self) -> bool {
        self.0 & 0x400 != 0
    }

    /// Sign-extended 16-bit immediate or displacement.
    #[must_use]
    pub const fn simm(self) -> u32 {
        self.0 as u16 as i16 as i32 as u32
    }

    /// Zero-extended 16-bit immediate.
    #[must_use]
    pub const fn uimm(self) -> u32 {
        self.0 & 0xFFFF
    }

    /// Conditional branch displacement: bits 16-29, sign-extended, times 4.
    #[must_use]
    pub const fn bd(self) -> u32 {
        (self.0 & 0xFFFC) as u16 as i16 as i32 as u32
    }

    /// Unconditional branch displacement: bits 6-29, sign-extended, times 4.
    #[must_use]
    pub const fn li(self) -> u32 {
        (((self.0 & 0x03FF_FFFC) << 6) as i32 >> 6) as u32
    }

    /// Special-purpose register number: bits 11-20 with the halves swapped.
    #[must_use]
    pub const fn spr(self) -> u32 {
        ((self.0 >> 16) & 0x1F) | ((self.0 >> 6) & 0x3E0)
    }

    /// Destination condition register field (`crfD`): bits 6-8.
    #[must_use]
    pub const fn crfd(self) -> u32 {
        (self.0 >> 23) & 7
    }

    /// Source condition register field (`crfS`): bits 11-13.
    #[must_use]
    pub const fn crfs(self) -> u32 {
        (self.0 >> 18) & 7
    }

    /// Field mask of `mtcrf` (`CRM`): bits 12-19.
    #[must_use]
    pub const fn crm(self) -> u32 {
        (self.0 >> 12) & 0xFF
    }

    /// Field mask of `mtfsf` (`FM`): bits 7-14.
    #[must_use]
    pub const fn fm(self) -> u32 {
        (self.0 >> 17) & 0xFF
    }

    /// Segment register number of `mtsr` and `mfsr`: bits 12-15.
    #[must_use]
    pub const fn sr(self) -> usize {
        ((self.0 >> 16) & 15) as usize
    }
}

/// Mask of the rotate instructions: ones from bit `mb` to bit `me`
/// inclusive in the manuals' numbering, wrapping when `mb > me` \[2] ch. 8.
#[must_use]
pub const fn rotate_mask(mb: u32, me: u32) -> u32 {
    let from = u32::MAX >> (mb & 31);
    let to = u32::MAX << (31 - (me & 31));
    if (mb & 31) <= (me & 31) {
        from & to
    } else {
        from | to
    }
}
