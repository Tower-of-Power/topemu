// SPDX-License-Identifier: MPL-2.0
/// Unpack four already-fetched Mode 4 planes. Plane 0 is the low bit.
pub(crate) fn unpack(planes: [u8; 4]) -> [u8; 8] {
    let mut pixels = [0; 8];
    for (plane, bits) in planes.into_iter().enumerate() {
        for (x, pixel) in pixels.iter_mut().enumerate() {
            *pixel |= ((bits >> (7 - x)) & 1) << plane;
        }
    }
    pixels
}

#[cfg(test)]
mod tests {
    #[test]
    fn one_hot_plane_bytes_select_one_colour_bit_and_one_pixel() {
        for plane in 0..4 {
            for x in 0..8 {
                let mut planes = [0; 4];
                planes[plane] = 0x80 >> x;
                let mut expected = [0; 8];
                expected[x] = 1 << plane;
                assert_eq!(super::unpack(planes), expected);
            }
        }
    }
}
