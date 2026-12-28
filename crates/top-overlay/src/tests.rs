// SPDX-License-Identifier: MPL-2.0
use super::*;

#[test]
fn the_same_writes_have_one_body_and_one_pool_in_any_order() {
    let geometry = Geometry::new(12, 4, 3).unwrap();
    let base = |_: u64| Some(&[0x55; 4][..]);
    let mut left = SectorPool::new(geometry).unwrap();
    let mut right = SectorPool::new(geometry).unwrap();
    left.write(2, &[0x55, 0x54, 0x55, 0x55], base).unwrap();
    left.write(0, &[0x57; 4], base).unwrap();
    left.write(1, &[0xff; 4], base).unwrap();
    left.write(1, &[0x55; 4], base).unwrap();
    right.write(0, &[0x57; 4], base).unwrap();
    right.write(2, &[0x55, 0x54, 0x55, 0x55], base).unwrap();
    assert_eq!(left.storage, right.storage);
    assert_eq!(
        left.body(),
        [
            0, 0, 0, 4, 0, 0, 0, 0, 0, 0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0, 2, 2, 2, 2, 0, 0, 0, 0, 0,
            0, 0, 2, 0, 1, 0, 0,
        ]
    );
    let mut restored = SectorPool::new(geometry).unwrap();
    restored.load(left.body()).unwrap();
    let mut out = [0; 4];
    for (index, expected) in [
        (0, [0x57; 4]),
        (1, [0x55; 4]),
        (2, [0x55, 0x54, 0x55, 0x55]),
    ] {
        restored.read(index, &mut out, base).unwrap();
        assert_eq!(out, expected);
    }
}

#[test]
fn a_full_pool_allows_replacement_and_reclaims_restored_sectors() {
    let base = |_: u64| Some(&[0; 4][..]);
    let mut pool = SectorPool::new(Geometry::new(8, 4, 1).unwrap()).unwrap();
    let pristine = pool.storage.clone();
    pool.write(1, &[1; 4], base).unwrap();
    let before = pool.storage.clone();
    assert_eq!(pool.write(0, &[2; 4], base), Err(Error::Full));
    pool.write(0, &[0; 4], base).unwrap();
    assert_eq!(pool.storage, before);
    pool.write(1, &[3; 4], base).unwrap();
    assert_eq!(&pool.body()[20..], &[3; 4]);
    pool.write(1, &[0; 4], base).unwrap();
    assert_eq!(pool.storage, pristine);
    pool.write(0, &[2; 4], base).unwrap();
}

#[test]
fn short_last_sector_uses_zero_beyond_the_base_and_large_indices_do_not_wrap() {
    let geometry = Geometry::new(u64::MAX, 4, 1).unwrap();
    let mut pool = SectorPool::new(geometry).unwrap();
    let last = u64::MAX / 4;
    let base = |index| (index == last).then_some(&[1, 2, 3][..]);
    pool.write(last, &[1, 2, 3, 4], base).unwrap();
    assert_eq!(&pool.body()[20..], &[0, 0, 0, 4]);
    geometry.validate(pool.body()).unwrap();
    let mut out = [0; 4];
    pool.read(last, &mut out, base).unwrap();
    assert_eq!(out, [1, 2, 3, 4]);
    pool.write(last, &[1, 2, 3, 0], base).unwrap();
    assert_eq!(pool.body().len(), HEADER);
}

#[test]
fn invalid_requests_do_not_mutate_the_pool_or_the_read_buffer() {
    for (size, width, slots) in [
        (0, 4, 1),
        (1, 0, 1),
        (1, 1, 0),
        (1, u32::MAX, 1),
        (1, 4, u32::MAX),
    ] {
        assert_eq!(Geometry::new(size, width, slots), Err(Error::Geometry));
    }
    let mut pool = SectorPool::new(Geometry::new(8, 4, 1).unwrap()).unwrap();
    let before = pool.storage.clone();
    let mut out = [7; 4];
    assert_eq!(
        pool.read(2, &mut out, |_| unreachable!()),
        Err(Error::Index)
    );
    assert_eq!(pool.read(0, &mut out, |_| None), Err(Error::Base));
    assert_eq!(
        pool.write(0, &[0; 3], |_| unreachable!()),
        Err(Error::Length)
    );
    assert_eq!(pool.write(0, &out, |_| Some(&[0; 3])), Err(Error::Base));
    assert_eq!(pool.storage, before);
    assert_eq!(out, [7; 4]);
}

#[test]
fn a_malformed_body_is_rejected_before_any_record_changes() {
    let mut pool = SectorPool::new(Geometry::new(12, 4, 2).unwrap()).unwrap();
    for index in [1, 2] {
        pool.write(index, &[1; 4], |_| Some(&[0; 4])).unwrap();
    }
    let valid = pool.body().to_vec();
    for end in 0..valid.len() {
        assert_eq!(pool.load(&valid[..end]), Err(Error::InvalidBody));
    }
    for (offset, value) in [(3, 0), (11, 1), (31, 1), (31, 0), (31, 3)] {
        let mut bad = valid.clone();
        bad[offset] = value;
        assert_eq!(pool.load(&bad), Err(Error::InvalidBody));
    }
    let mut zero = valid.clone();
    zero[32..].fill(0);
    assert_eq!(pool.load(&zero), Err(Error::InvalidBody));
    let mut trailing = valid.clone();
    trailing.push(0);
    assert_eq!(pool.load(&trailing), Err(Error::InvalidBody));
    assert_eq!(pool.body(), valid);
    assert_eq!(
        Geometry::new(12, 4, 1).unwrap().validate(&valid),
        Err(Error::InvalidBody)
    );
}
