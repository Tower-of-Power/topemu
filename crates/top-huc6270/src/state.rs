//! Fixed, little-endian v1 scalar layouts. Bulk word memories use separate blocks.

/// A malformed or incompatible chip-state payload.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StateError {
    /// A scalar or word block has an incorrect length.
    Length,
    /// The payload contains an invalid scalar or word.
    Value,
    /// The image belongs to a different VRAM population.
    Geometry,
    /// The requested block key is unknown.
    Block,
}

pub(crate) trait Wire: Sized {
    const SIZE: usize;

    fn write<'a>(&self, out: &'a mut [u8]) -> &'a mut [u8];
    fn read(input: &mut &[u8]) -> Result<Self, StateError>;

    fn encode(&self, output: &mut [u8]) -> Result<(), StateError> {
        if output.len() != Self::SIZE {
            return Err(StateError::Length);
        }
        self.write(output);
        Ok(())
    }

    fn decode(mut input: &[u8]) -> Result<Self, StateError> {
        if input.len() != Self::SIZE {
            return Err(StateError::Length);
        }
        Self::read(&mut input)
    }
}

macro_rules! integers {
    ($($kind:ty),+) => {$(
        impl Wire for $kind {
            const SIZE: usize = core::mem::size_of::<Self>();

            fn write<'a>(&self, out: &'a mut [u8]) -> &'a mut [u8] {
                let (head, tail) = out.split_at_mut(Self::SIZE);
                head.copy_from_slice(&self.to_le_bytes());
                tail
            }

            fn read(input: &mut &[u8]) -> Result<Self, StateError> {
                let (head, tail) = input.split_at(Self::SIZE);
                *input = tail;
                Ok(Self::from_le_bytes(head.try_into().map_err(|_| StateError::Length)?))
            }
        }
    )+};
}

integers!(u8, u16, i16, u32, u64);

impl Wire for bool {
    const SIZE: usize = 1;

    fn write<'a>(&self, out: &'a mut [u8]) -> &'a mut [u8] {
        u8::from(*self).write(out)
    }

    fn read(input: &mut &[u8]) -> Result<Self, StateError> {
        match u8::read(input)? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(StateError::Value),
        }
    }
}

impl<T: Wire + Copy + Default, const N: usize> Wire for [T; N] {
    const SIZE: usize = T::SIZE * N;

    fn write<'a>(&self, mut out: &'a mut [u8]) -> &'a mut [u8] {
        for item in self {
            out = item.write(out);
        }
        out
    }

    fn read(input: &mut &[u8]) -> Result<Self, StateError> {
        let mut items = [T::default(); N];
        for item in &mut items {
            *item = T::read(input)?;
        }
        Ok(items)
    }
}

// The order here is the on-disk order. Add a new layout before changing it.
macro_rules! wire_fields {
    ($name:ident { $($field:ident: $kind:ty),+ $(,)? }) => {
        impl $crate::state::Wire for $name {
            const SIZE: usize = $(<$kind as $crate::state::Wire>::SIZE +)+ 0;

            fn write<'a>(&self, out: &'a mut [u8]) -> &'a mut [u8] {
                $(let out = self.$field.write(out);)+
                out
            }

            fn read(input: &mut &[u8]) -> Result<Self, $crate::StateError> {
                Ok(Self { $($field: <$kind as $crate::state::Wire>::read(input)?,)+ })
            }
        }
    };
}

pub(crate) use wire_fields;
