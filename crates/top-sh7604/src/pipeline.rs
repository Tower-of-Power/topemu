// SPDX-License-Identifier: MPL-2.0
//! Folded EX/MA interlocks (S-SH2 pipeline tables, P §7).
use crate::decode::{Instruction as I, decode};
use top_state::pod_struct;
use top_time::SH2_TICKS;
#[derive(Clone, Copy, Debug)]
pub struct Interlocks {
    pub load: Option<u8>,
    pub multiplier_free: u64,
}
pod_struct!(Interlocks {
    1 => load: Option<u8>,
    2 => multiplier_free: u64,
});
impl Interlocks {
    pub const EMPTY: Self = Self {
        load: None,
        multiplier_free: 0,
    };
    /// Stretch of the MAC operand traffic can move its final MA past the
    /// projected reservation at issue. The multiply starts at that final MA.
    pub fn mac_operands_ready(&mut self, word: u16, at: u64) {
        let clocks = match decode(word) {
            I::Macw => 2,
            I::Macl => 4,
            _ => return,
        };
        self.multiplier_free = self
            .multiplier_free
            .max(at.saturating_add(clocks * u64::from(SH2_TICKS)));
    }
    pub fn issue(
        &mut self,
        word: u16,
        at: u64,
        source_stalls: bool,
        early_mac: bool,
        rte_id: bool,
    ) -> u16 {
        let decoded = Decoded::new(word);
        let op = decoded.op;
        let depends = self.load_hazard(decoded, source_stalls);
        let (stages, run) = match op {
            I::Mulu | I::Muls => (1, 2),
            I::Mul | I::Dmulu | I::Dmuls | I::Macl => (2, 4),
            I::Macw => (2, 2),
            I::StsMach
            | I::StsMacl
            | I::PushMach
            | I::PushMacl
            | I::LdsMacl
            | I::LdsMach
            | I::PopMacl
            | I::PopMach => (1, 0),
            _ => return u16::from(depends) + u16::from(rte_id && matches!(op, I::Rte)),
        };
        let access = at.saturating_add((stages - 1) * u64::from(SH2_TICKS));
        let free =
            self.multiplier_free
                .saturating_sub(if early_mac { u64::from(SH2_TICKS) } else { 0 });
        let delay = free.saturating_sub(access).div_ceil(u64::from(SH2_TICKS));
        if run > 0 {
            self.multiplier_free = free.max(access).saturating_add(run * u64::from(SH2_TICKS));
        }
        u16::from(depends).saturating_add(u16::try_from(delay).unwrap_or(u16::MAX))
    }
    pub(crate) fn record_load(&mut self, decoded: Decoded) {
        // With destination-only interlocking, a plain load cannot stall:
        // its sole destination is exactly the exempt load-result register.
        self.load = decoded.load.checked_sub(1);
    }

    pub(crate) fn load_hazard(&mut self, decoded: Decoded, source_stalls: bool) -> bool {
        let depends = self.load.is_some_and(|reg| {
            let mask = decoded.dest | if source_stalls { decoded.src } else { 0 };
            // Saved load IDs are byte-sized, including when a state was
            // supplied externally. An absent dependency has no set bit.
            decoded.load.checked_sub(1) != Some(reg)
                && mask.checked_shr(u32::from(reg)).unwrap_or(0) & 1 != 0
        });
        self.load = decoded.load.checked_sub(1);
        depends
    }
}
#[allow(clippy::match_same_arms)] // Keep the instruction families grouped as in P tables 5.3–5.8.
const fn operands(op: I, n: u8, m: u8) -> (u32, u32) {
    let rn = 1 << n;
    let rm = 1 << m;
    let sr = 1 << 16;
    match op {
        I::Add | I::Sub | I::And | I::Or | I::Xor | I::Xtrct => (rn, rn | rm),
        I::Addc | I::Subc | I::Div1 => (rn | sr, rn | rm | sr),
        I::Negc => (rn | sr, rm | sr),
        I::Addv | I::Subv => (rn | sr, rn | rm),
        I::Hs | I::Hi | I::Gt | I::Ge | I::Eq | I::Str | I::Tst | I::Div0s => (sr, rn | rm),
        I::Dt => (rn | sr, rn),
        I::Pz | I::Pl => (sr, rn),
        I::Shal | I::Shar | I::Shll | I::Shlr | I::Rotl | I::Rotr => (rn | sr, rn),
        I::Rotcl | I::Rotcr => (rn | sr, rn | sr),
        I::Shll2 | I::Shll8 | I::Shll16 | I::Shlr2 | I::Shlr8 | I::Shlr16 | I::AddImm => (rn, rn),
        I::Mov
        | I::Neg
        | I::SwapW
        | I::SwapB
        | I::Extsb
        | I::Extsw
        | I::Extub
        | I::Extuw
        | I::Not => (rn, rm),
        I::Movt => (rn, sr),
        I::MovImm
        | I::LoadPcL
        | I::LoadPcW
        | I::StsMacl
        | I::StsMach
        | I::StsPr
        | I::StcVbr
        | I::StcGbr => (rn, 0),
        I::StcSr => (rn, sr),
        I::Bt | I::Bf | I::Bfs | I::Bts => (0, sr),
        I::Bsr | I::Bsrf | I::Jsr => (1 << 17, rn),
        I::Rts => (0, 1 << 17),
        I::Jmp | I::Braf | I::LdcVbr | I::LdcGbr | I::LdsMacl | I::LdsMach | I::LdsPr => (0, rn),
        I::LoadB | I::LoadW | I::LoadL | I::PopB | I::PopW | I::PopL | I::LoadDispL => (rn, rm),
        I::LoadIndexB | I::LoadIndexW | I::LoadIndexL => (rn, rm | 1),
        I::StoreB
        | I::StoreW
        | I::StoreL
        | I::StoreDispL
        | I::Mulu
        | I::Muls
        | I::Mul
        | I::Dmulu
        | I::Dmuls => (0, rn | rm),
        I::PushB | I::PushW | I::PushL => (rn, rn | rm),
        I::StoreIndexB | I::StoreIndexW | I::StoreIndexL => (0, rn | rm | 1),
        I::StoreDispB | I::StoreDispW => (0, rm | 1),
        I::LoadDispB | I::LoadDispW => (1, rm),
        I::EqImm | I::Tsti => (sr, 1),
        I::Andi | I::Xori | I::Ori => (1, 1),
        I::LdcSr => (sr, rn),
        I::Clrt | I::Sett | I::Div0u => (sr, 0),
        I::Mova | I::LoadGlobalB | I::LoadGlobalW | I::LoadGlobalL => (1, 0),
        _ => (0, 0),
    }
}
#[derive(Clone, Copy)]
#[allow(clippy::struct_excessive_bools)] // Independent predecoded properties.
pub(crate) struct Decoded {
    pub word: u16,
    pub op: I,
    // Zero means no load result. Bias the register by one so the result
    // and drain eligibility still fit in the two-byte predecode field.
    load: u8,
    pub can_drain: bool,
    dest: u32,
    src: u32,
    pub system_transfer: bool,
    pub product: bool,
    pub register_only: bool,
}

const FORM_COUNT: usize = I::Illegal as usize + 1;
const LOAD_RN: u8 = u8::MAX;
const FORM_REG_N: u8 = 1;
const FORM_REG_M: u8 = 2;

const fn forms() -> [Decoded; FORM_COUNT] {
    let mut forms = [Decoded::form(I::Illegal); FORM_COUNT];
    let mut word = 0;
    loop {
        let op = decode(word);
        if forms[op as usize].op as usize != op as usize {
            forms[op as usize] = Decoded::form(op);
        }
        if word == u16::MAX {
            break;
        }
        word += 1;
    }
    forms
}

// The 64 KiB opcode table indexes these form templates. The register
// fields are expanded from the word only when a Decoded value is needed.
static FORMS: [Decoded; FORM_COUNT] = forms();

impl Decoded {
    pub fn new(word: u16) -> Self {
        let form = FORMS[decode(word) as usize];
        let n = (word >> 8) & 15;
        let m = (word >> 4) & 15;
        let expand = |mask: u32| {
            let fixed = mask & !((1 << FORM_REG_N) | (1 << FORM_REG_M));
            let use_n = (mask >> FORM_REG_N) & 1;
            let use_m = (mask >> FORM_REG_M) & 1;
            fixed | (use_n << n) | (use_m << m)
        };
        Self {
            word,
            load: if form.load == LOAD_RN {
                n.to_le_bytes()[0] + 1
            } else {
                form.load
            },
            dest: expand(form.dest),
            src: expand(form.src),
            ..form
        }
    }

    // R1 and R2 stand for the opcode's n and m fields. All other
    // bits denote fixed operands (R0, SR and PR).
    const fn form(op: I) -> Self {
        let load = match op {
            I::LoadB
            | I::LoadW
            | I::LoadL
            | I::PopB
            | I::PopW
            | I::PopL
            | I::LoadIndexB
            | I::LoadIndexW
            | I::LoadIndexL
            | I::LoadPcW
            | I::LoadPcL
            | I::LoadDispL
            | I::StsMach
            | I::StsMacl => LOAD_RN,
            I::LoadGlobalB | I::LoadGlobalW | I::LoadGlobalL | I::LoadDispB | I::LoadDispW => 1,
            I::PopPr => 18,
            I::PopMach => 19,
            I::PopMacl => 20,
            _ => 0,
        };
        let (mut dest, mut src) = operands(op, FORM_REG_N, FORM_REG_M);
        // MAC does not interlock with a prior load in this model.
        if matches!(op, I::Macw | I::Macl) {
            (dest, src) = (0, 0);
        }
        let system_transfer = crate::decode::system_transfer(op);
        let register_only = crate::isa::register_only(op);
        Self {
            word: 0,
            op,
            load,
            // The interlock also tracks some special-register transfers.
            // Those are never a plain memory load.
            can_drain: register_only || load != 0 && !system_transfer,
            dest,
            src,
            system_transfer,
            product: crate::decode::product(op),
            register_only,
        }
    }
    pub fn pair(raw: u32) -> [Self; 2] {
        let [a, b, c, d] = raw.to_be_bytes();
        [
            Self::new(u16::from_be_bytes([a, b])),
            Self::new(u16::from_be_bytes([c, d])),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::isa::Load;

    #[test]
    fn form_masks_match_direct_operands_for_every_opcode() {
        for word in 0..=u16::MAX {
            let decoded = Decoded::new(word);
            let op = decode(word);
            let n = ((word >> 8) & 15).to_le_bytes()[0];
            let m = ((word >> 4) & 15).to_le_bytes()[0];
            let expected = if matches!(op, I::Macw | I::Macl) {
                (0, 0)
            } else {
                operands(op, n, m)
            };
            assert_eq!(decoded.word, word);
            assert_eq!(decoded.op as u8, op as u8);
            assert_eq!((decoded.dest, decoded.src), expected, "{word:04x}");
            assert_eq!(decoded.system_transfer, crate::decode::system_transfer(op));
            assert_eq!(decoded.product, crate::decode::product(op));
            assert_eq!(decoded.register_only, crate::isa::register_only(op));
            assert_eq!(
                decoded.can_drain,
                decoded.register_only || Load::decode(op).is_some()
            );
        }
    }

    #[test]
    fn drained_loads_have_only_the_exempt_interlock_destination() {
        for word in 0..=u16::MAX {
            let decoded = Decoded::new(word);
            let is_load = Load::decode(decoded.op).is_some();
            assert_eq!(decoded.can_drain && !decoded.register_only, is_load);
            if is_load {
                assert_eq!(decoded.dest, 1 << (decoded.load - 1));
            }
        }
    }

    #[test]
    fn special_register_loads_keep_their_interlock_ids() {
        let mut interlocks = Interlocks::EMPTY;
        for (opcode, result) in [
            (0x030a, Some(3)),  // STS MACH,R3
            (0x041a, Some(4)),  // STS MACL,R4
            (0x4326, Some(17)), // LDS.L @R3+,PR
            (0x4406, Some(18)), // LDS.L @R4+,MACH
            (0x4516, Some(19)), // LDS.L @R5+,MACL
            (0x0009, None),     // NOP
        ] {
            interlocks.record_load(Decoded::new(opcode));
            assert_eq!(interlocks.load, result);
        }
    }
}
