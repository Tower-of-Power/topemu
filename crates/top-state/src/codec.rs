// SPDX-License-Identifier: MPL-2.0
use crate::StateError;
use top_time::{DomainId, Epoch, Ratio, Time};

pub trait Put {
    fn put(&mut self, bytes: &[u8]);
}

pub trait Get {
    /// # Errors
    /// Returns `Truncated` when the source has fewer than `N` bytes.
    fn get<const N: usize>(&mut self) -> Result<[u8; N], StateError>;
}

impl Get for &[u8] {
    fn get<const N: usize>(&mut self) -> Result<[u8; N], StateError> {
        let (head, tail) = self.split_first_chunk().ok_or(StateError::Truncated)?;
        *self = tail;
        Ok(*head)
    }
}

#[derive(Clone, Copy, Debug)]
pub struct FieldDef {
    pub id: u16,
    pub wire: u8,
    pub len: usize,
    pub since: u16,
    pub range: Option<(i128, i128)>,
}

pub trait Pod: Copy + 'static {
    const WIRE_LEN: usize;
    const WIRE: u8 = 0;
    const FIELDS: &'static [FieldDef] = &[];
    const FILE_LEN: usize = Self::WIRE_LEN;
    fn put_file<W: Put>(&self, w: &mut W) {
        self.put(w);
    }
    /// # Errors
    /// Rejects invalid field headers and values.
    fn get_file<R: Get>(&mut self, r: &mut R) -> Result<(), StateError> {
        self.get(r)
    }

    fn put<W: Put>(&self, w: &mut W);
    /// # Errors
    /// Rejects truncated or invalid canonical scalar encodings.
    fn get<R: Get>(&mut self, r: &mut R) -> Result<(), StateError>;
    /// Writes the canonical schema descriptor, recursively and without field names.
    fn describe<W: Put>(w: &mut W);
    /// The descriptor behind a File chunk's layout digest (ADR-0003 §6.1).
    /// It differs from `describe` in one place: an `index(TABLE)` field does
    /// not carry the table's length, because a File never holds a table
    /// index a regenerated table could move (§6.2). Decode still checks the
    /// index against the table of the build that reads it.
    fn describe_file<W: Put>(w: &mut W) {
        Self::describe(w);
    }
}

macro_rules! integer {
    ($($t:ty => ($id:literal,$wire:literal)),+) => {$(
        impl Pod for $t {
            const WIRE: u8 = $wire;
            const WIRE_LEN: usize = core::mem::size_of::<Self>();

            fn put<W: Put>(&self, w: &mut W) { w.put(&self.to_be_bytes()); }

            fn get<R: Get>(&mut self, r: &mut R) -> Result<(), StateError> {
                *self = Self::from_be_bytes(r.get()?);
                Ok(())
            }

            fn describe<W: Put>(w: &mut W) { w.put($id); }
        }
    )+};
}

integer!(u8 => (b"u8;",1), u16 => (b"u16;",2), u32 => (b"u32;",3), u64 => (b"u64;",4),
         i8 => (b"i8;",5), i16 => (b"i16;",6), i32 => (b"i32;",7), i64 => (b"i64;",8));

impl Pod for bool {
    const WIRE: u8 = 9;
    const WIRE_LEN: usize = 1;

    fn put<W: Put>(&self, w: &mut W) {
        u8::from(*self).put(w);
    }

    fn get<R: Get>(&mut self, r: &mut R) -> Result<(), StateError> {
        *self = match r.get()? {
            [0] => false,
            [1] => true,
            _ => return Err(StateError::InvalidScalar),
        };
        Ok(())
    }

    fn describe<W: Put>(w: &mut W) {
        w.put(b"bool;");
    }
}

impl<T: Pod, const N: usize> Pod for [T; N] {
    const WIRE: u8 = 10;
    const FILE_LEN: usize = N * T::FILE_LEN;
    fn put_file<W: Put>(&self, w: &mut W) {
        for value in self {
            value.put_file(w);
        }
    }
    fn get_file<R: Get>(&mut self, r: &mut R) -> Result<(), StateError> {
        for value in self {
            value.get_file(r)?;
        }
        Ok(())
    }
    const WIRE_LEN: usize = N * T::WIRE_LEN;

    fn put<W: Put>(&self, w: &mut W) {
        for field in self {
            field.put(w);
        }
    }

    fn get<R: Get>(&mut self, r: &mut R) -> Result<(), StateError> {
        for field in self {
            field.get(r)?;
        }
        Ok(())
    }

    fn describe<W: Put>(w: &mut W) {
        w.put(b"[");
        (N as u64).put(w);
        T::describe(w);
        w.put(b"]");
    }

    fn describe_file<W: Put>(w: &mut W) {
        w.put(b"[");
        (N as u64).put(w);
        T::describe_file(w);
        w.put(b"]");
    }
}

impl<T: Pod + Default> Pod for Option<T> {
    const WIRE: u8 = 11;
    const FILE_LEN: usize = 1 + T::FILE_LEN;
    fn put_file<W: Put>(&self, w: &mut W) {
        if let Some(value) = self {
            w.put(&[1]);
            value.put_file(w);
        } else {
            w.put(&[0]);
            crate::zeros(w, T::FILE_LEN);
        }
    }
    fn get_file<R: Get>(&mut self, r: &mut R) -> Result<(), StateError> {
        *self = match r.get()? {
            [1] => {
                let mut value = self.unwrap_or_default();
                value.get_file(r)?;
                Some(value)
            }
            [0] => {
                for _ in 0..T::FILE_LEN {
                    if r.get()? != [0] {
                        return Err(StateError::InvalidScalar);
                    }
                }
                None
            }
            _ => return Err(StateError::InvalidScalar),
        };
        Ok(())
    }
    const WIRE_LEN: usize = 1 + T::WIRE_LEN;

    fn put<W: Put>(&self, w: &mut W) {
        if let Some(field) = self {
            w.put(&[1]);
            field.put(w);
        } else {
            w.put(&[0]);
            crate::zeros(w, T::WIRE_LEN);
        }
    }

    fn get<R: Get>(&mut self, r: &mut R) -> Result<(), StateError> {
        *self = match r.get()? {
            [0] => {
                for _ in 0..T::WIRE_LEN {
                    if r.get()? != [0] {
                        return Err(StateError::InvalidScalar);
                    }
                }
                None
            }
            [1] => {
                let mut value = self.unwrap_or_default();
                value.get(r)?;
                Some(value)
            }
            _ => return Err(StateError::InvalidScalar),
        };
        Ok(())
    }

    fn describe<W: Put>(w: &mut W) {
        w.put(b"?");
        T::describe(w);
    }

    fn describe_file<W: Put>(w: &mut W) {
        w.put(b"?");
        T::describe_file(w);
    }
}

/// Implements the positional codec for a named-field scalar struct.
///
/// Every field is listed as `id => name: Type`, in ascending id order; a
/// field left out does not compile. An integer that indexes anything adds
/// its half-open range, `id => name: Type => lo..hi`, or names the generated
/// table it indexes, `id => name: Type; index(TABLE)` (ADR-0003 §2.2). A
/// generic struct puts its parameters first, in brackets:
/// `pod_struct!([const N: usize] Taps<N> { 1 => taps: [u8; N] })`.
///
/// Ids are wire format: unique in the struct and never reused.
#[macro_export]
macro_rules! pod_struct {
    ([$($generics:tt)*] $ty:ty {
        $($id:literal => $field:ident : $ft:ty $(=> $lo:tt .. $hi:tt)? $(; index($table:path))? $(; since($since:literal))?),+ $(,)?
    }) => {
        const _: () = {
            let ids = [$($id as u16),+];
            let mut i = 1;
            assert!(ids[0] != 0);
            while i < ids.len() {
                assert!(ids[i - 1] < ids[i]);
                i += 1;
            }
        };
        impl<$($generics)*> $crate::Pod for $ty {
            const WIRE: u8 = 12;
            const FIELDS: &'static [$crate::FieldDef] = &[$({
                let field=$crate::FieldDef::of::<$ft>($id);
                $(let field=$crate::FieldDef{range:Some((($lo) as i128, ($hi) as i128)),..field};)?
                $(let field=$crate::FieldDef{range:Some((0, $table.len() as i128)),..field};)?
                $(let field=$crate::FieldDef{since:$since,..field};)?
                field
            }),+];
            const FILE_LEN: usize = 0 $(+ 7 + <$ft as $crate::Pod>::FILE_LEN)+;
            fn put_file<W:$crate::Put>(&self,w:&mut W){
                $(<$crate::FieldDef>::of::<$ft>($id).write(w);
                  <$ft as $crate::Pod>::put_file(&self.$field,w);)+
            }
            fn get_file<R:$crate::Get>(&mut self,r:&mut R)->Result<(),$crate::StateError>{
                $(<$crate::FieldDef>::of::<$ft>($id).check(r)?;
                  let mut $field=self.$field;
                  <$ft as $crate::Pod>::get_file(&mut $field,r)?;
                  $(if !($lo..$hi).contains(&$field){return Err($crate::StateError::InvalidScalar)})?
                  $(if usize::try_from($field).map_or(true, |i| i >= $table.len()){return Err($crate::StateError::InvalidScalar)})?
                )+
                *self=Self{$($field),+}; Ok(())
            }
            const WIRE_LEN: usize = 0 $(+ <$ft as $crate::Pod>::WIRE_LEN)+;
            fn put<W: $crate::Put>(&self, w: &mut W) {
                let Self { $($field),+ } = self;
                $(<$ft as $crate::Pod>::put($field, w);)+
            }
            fn get<R: $crate::Get>(&mut self, r: &mut R) -> Result<(), $crate::StateError> {
                $(let mut $field = self.$field;
                <$ft as $crate::Pod>::get(&mut $field, r)?;
                $(if !($lo..$hi).contains(&$field) {
                    return Err($crate::StateError::InvalidScalar);
                })?
                $(if usize::try_from($field).map_or(true, |i| i >= $table.len()){return Err($crate::StateError::InvalidScalar)})?)+
                *self = Self { $($field),+ };
                Ok(())
            }
            fn describe<W: $crate::Put>(w: &mut W) {
                w.put(b"{");
                $(<$ft as $crate::Pod>::describe(w);
                <u16 as $crate::Pod>::put(&$id, w);
                $(w.put(b"range");
                <$ft as $crate::Pod>::put(&$lo, w);
                <$ft as $crate::Pod>::put(&$hi, w);)?
                $(w.put(b"index"); <u64 as $crate::Pod>::put(&($table.len() as u64),w);)?
                w.put(b";");)+
                w.put(b"}");
            }
            fn describe_file<W: $crate::Put>(w: &mut W) {
                w.put(b"{");
                $(<$ft as $crate::Pod>::describe_file(w);
                <u16 as $crate::Pod>::put(&$id, w);
                $(w.put(b"range");
                <$ft as $crate::Pod>::put(&$lo, w);
                <$ft as $crate::Pod>::put(&$hi, w);)?
                $(let _ = &$table; w.put(b"index");)?
                w.put(b";");)+
                w.put(b"}");
            }
        }
    };
    ($ty:ty { $($body:tt)+ }) => {
        $crate::pod_struct!([] $ty { $($body)+ });
    };
}

/// Implements a scalar codec for a fieldless enum with explicit discriminants.
#[macro_export]
macro_rules! pod_enum {
    ($ty:ty : $repr:ty { $($variant:ident = $value:literal),+ $(,)? }) => {
        const _: () = {
            let ids = [$($value as $repr),+];
            let mut i = 1;
            while i < ids.len() {
                assert!(ids[i - 1] < ids[i]);
                i += 1;
            }
            $(assert!(<$ty>::$variant as $repr == $value);)+
        };
        impl $crate::Pod for $ty {
            const WIRE: u8 = 13;
            const WIRE_LEN: usize = <$repr as $crate::Pod>::WIRE_LEN;
            fn put<W: $crate::Put>(&self, w: &mut W) {
                let value: $repr = match self { $(Self::$variant => $value),+ };
                <$repr as $crate::Pod>::put(&value, w);
            }
            fn get<R: $crate::Get>(&mut self, r: &mut R) -> Result<(), $crate::StateError> {
                let mut value: $repr = 0;
                <$repr as $crate::Pod>::get(&mut value, r)?;
                *self = match value {
                    $($value => Self::$variant,)+
                    _ => return Err($crate::StateError::InvalidScalar),
                };
                Ok(())
            }
            fn describe<W: $crate::Put>(w: &mut W) {
                w.put(b"enum(");
                <$repr as $crate::Pod>::describe(w);
                $(<$repr as $crate::Pod>::put(&$value, w);)+
                w.put(b")");
            }
        }
    };
}

// Retain the legacy chip schema descriptor. Standalone family tags extend the encoding
// under their own composition identities. Each composition validates the family
// of the saved pins and bus receipts before installing them.
#[derive(Clone, Copy)]
#[repr(u8)]
enum PinDomain {
    Md = 0,
    Cd = 1,
}
pod_enum!(PinDomain: u8 { Md = 0, Cd = 1 });
impl Pod for DomainId {
    const WIRE: u8 = PinDomain::WIRE;
    const WIRE_LEN: usize = PinDomain::WIRE_LEN;
    fn put<W: Put>(&self, w: &mut W) {
        assert!(*self != Self::Drive, "drive edge in chip pin state");
        (*self as u8).put(w);
    }
    fn get<R: Get>(&mut self, r: &mut R) -> Result<(), StateError> {
        let mut tag = 0u8;
        tag.get(r)?;
        *self = match tag {
            0 => Self::Md,
            1 => Self::Cd,
            3 => Self::Ngcd,
            4 => Self::Ngp,
            5 => Self::NgMvs,
            6 => Self::NgAes,
            7 => Self::Gb,
            8 => Self::Tdo,
            9 => Self::Lynx,
            10 => Self::SnesMaster,
            11 => Self::SnesApu,
            12 => Self::Nes,
            13 => Self::Pce,
            14 => Self::Gba,
            15 => Self::Jag,
            16 => Self::Pcfx,
            17 => Self::A7800,
            18 => Self::Odyssey2,
            19 => Self::Gamecom,
            20 => Self::Psx,
            21 => Self::Cdi,
            22 => Self::Saturn,
            23 => Self::Dc,
            24 => Self::Cd32,
            25 => Self::N64,
            26 => Self::Pippin,
            27 => Self::Marty,
            28 => Self::Arcade,
            29 => Self::HyperScan,
            30 => Self::Zeebo,
            31 => Self::Ngage,
            _ => return Err(StateError::InvalidScalar),
        };
        Ok(())
    }
    fn describe<W: Put>(w: &mut W) {
        PinDomain::describe(w);
    }
}
pod_struct!(Time { 1 => domain: DomainId, 2 => edge: u64 });

impl Pod for Epoch {
    const WIRE: u8 = 14;
    const WIRE_LEN: usize = <[u64; 5]>::WIRE_LEN;

    fn put<W: Put>(&self, w: &mut W) {
        let (num, den) = self.ratio();
        [
            self.ref_origin(),
            self.edge_origin(),
            num,
            den,
            self.phase(),
        ]
        .put(w);
    }

    fn get<R: Get>(&mut self, r: &mut R) -> Result<(), StateError> {
        let mut parts = [0; 5];
        parts.get(r)?;
        let [ref_origin, edge_origin, num, den, phase] = parts;
        *self =
            Self::new(ref_origin, edge_origin, num, den, phase).ok_or(StateError::InvalidScalar)?;
        Ok(())
    }

    fn describe<W: Put>(w: &mut W) {
        w.put(b"epoch;");
    }
}

impl Pod for Ratio {
    const WIRE: u8 = 15;
    const WIRE_LEN: usize = <[u16; 2]>::WIRE_LEN;

    fn put<W: Put>(&self, w: &mut W) {
        let (p, q) = self.parts();
        [p, q].put(w);
    }

    fn get<R: Get>(&mut self, r: &mut R) -> Result<(), StateError> {
        let mut parts = [0; 2];
        parts.get(r)?;
        *self = Self::new(parts[0], parts[1]).ok_or(StateError::InvalidScalar)?;
        Ok(())
    }

    fn describe<W: Put>(w: &mut W) {
        w.put(b"ratio;");
    }
}

impl FieldDef {
    #[must_use]
    pub const fn of<T: Pod>(id: u16) -> Self {
        Self {
            id,
            wire: T::WIRE,
            len: T::FILE_LEN,
            since: 1,
            range: None,
        }
    }
    pub fn write(&self, w: &mut impl Put) {
        self.id.put(w);
        self.wire.put(w);
        u32::try_from(self.len).unwrap_or(u32::MAX).put(w);
    }
    /// # Errors
    /// Rejects unknown, missing, reordered or mistyped fields.
    pub fn check(&self, r: &mut impl Get) -> Result<(), StateError> {
        if u16::from_be_bytes(r.get()?) != self.id
            || r.get()? != [self.wire]
            || u32::from_be_bytes(r.get()?) as usize != self.len
        {
            return Err(StateError::Layout);
        }
        Ok(())
    }
}

#[cfg(test)]
mod domain_tests {
    use super::*;
    use alloc::vec::Vec;
    use top_time::SwitchedClock;

    struct VecWriter(Vec<u8>);

    impl Put for VecWriter {
        fn put(&mut self, bytes: &[u8]) {
            self.0.extend_from_slice(bytes);
        }
    }

    /// ADR-0099 saves a switched clock as its two epochs and adds no encoding.
    /// This covers the epochs alone. The request that waits and the positions of
    /// the owners belong to the state test of the family.
    #[test]
    fn a_switched_clock_round_trips_through_the_epoch_codec() {
        let rates = [(567, 176), (16, 5)];
        let first = Epoch::new(0, 0, 567, 176, 0).unwrap();
        let mut clock = SwitchedClock::power_on(first).unwrap();
        let mut edge = 0;
        for change in 1..9 {
            let at = clock.next_whole_tick(edge + 200).unwrap();
            for changed in [false, true] {
                let mut kept = clock;
                if changed {
                    kept.switch(at, rates[change % 2], &[at]).unwrap();
                }
                let mut out = VecWriter(Vec::new());
                kept.epochs().put(&mut out);
                assert_eq!(out.0.len(), 80);
                let mut epochs = [Epoch::TICKS; 2];
                let mut slice = out.0.as_slice();
                assert_eq!(epochs.get(&mut slice), Ok(()));
                assert!(slice.is_empty());
                let mut restored = SwitchedClock::restore(epochs).unwrap();
                assert_eq!(restored, kept);
                if !changed {
                    restored.switch(at, rates[change % 2], &[at]).unwrap();
                    kept.switch(at, rates[change % 2], &[at]).unwrap();
                }
                for edge in at - 5..at + 200 {
                    assert_eq!(restored.tick_ceiling(edge), kept.tick_ceiling(edge));
                }
            }
            clock.switch(at, rates[change % 2], &[at]).unwrap();
            edge = at;
        }
    }

    #[test]
    fn scalar_domain_round_trips_known_tags_and_preserves_legacy_descriptor() {
        for (tag, domain) in [
            (0u8, DomainId::Md),
            (1, DomainId::Cd),
            (3, DomainId::Ngcd),
            (4, DomainId::Ngp),
            (5, DomainId::NgMvs),
            (6, DomainId::NgAes),
            (7, DomainId::Gb),
            (8, DomainId::Tdo),
            (9, DomainId::Lynx),
            (10, DomainId::SnesMaster),
            (11, DomainId::SnesApu),
            (12, DomainId::Nes),
            (13, DomainId::Pce),
            (14, DomainId::Gba),
            (15, DomainId::Jag),
            (16, DomainId::Pcfx),
            (17, DomainId::A7800),
            (18, DomainId::Odyssey2),
            (19, DomainId::Gamecom),
            (20, DomainId::Psx),
            (21, DomainId::Cdi),
            (22, DomainId::Saturn),
            (23, DomainId::Dc),
            (24, DomainId::Cd32),
            (25, DomainId::N64),
            (26, DomainId::Pippin),
            (27, DomainId::Marty),
            (28, DomainId::Arcade),
            (29, DomainId::HyperScan),
            (30, DomainId::Zeebo),
            (31, DomainId::Ngage),
        ] {
            let mut out = VecWriter(Vec::new());
            domain.put(&mut out);
            assert_eq!(out.0, [tag]);
            let mut decoded = DomainId::Md;
            let mut slice = out.0.as_slice();
            assert_eq!(decoded.get(&mut slice), Ok(()));
            assert_eq!(decoded, domain);
            assert!(slice.is_empty());
        }
        // Drive uses the cut encoding only.
        for tag in core::iter::once(2u8).chain(32..=255) {
            let mut decoded = DomainId::Md;
            let bytes = [tag];
            let mut slice = bytes.as_slice();
            assert_eq!(decoded.get(&mut slice), Err(StateError::InvalidScalar));
            assert_eq!(decoded, DomainId::Md);
        }
        let mut domain_desc = VecWriter(Vec::new());
        let mut pin_desc = VecWriter(Vec::new());
        DomainId::describe(&mut domain_desc);
        PinDomain::describe(&mut pin_desc);
        assert_eq!(domain_desc.0, pin_desc.0);
        assert_eq!(DomainId::WIRE, PinDomain::WIRE);
        assert_eq!(DomainId::WIRE_LEN, PinDomain::WIRE_LEN);
    }
}
