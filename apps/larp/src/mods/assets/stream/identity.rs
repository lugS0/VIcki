//! Bounded identity check for a decoded RSC8 standalone box prop. This
//! checks the reachable archetype, not the provenance of the source file.
const MAP_TYPES: u32 = 0xd98b_b561; // CMapTypes
const BASE_DEF: u32 = 0x82d6_fc83; // CBaseArchetypeDef
const POINTERS: u32 = 7;

fn word(data: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(data.get(at..at + 4)?.try_into().ok()?))
}

fn long(data: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_le_bytes(data.get(at..at + 8)?.try_into().ok()?))
}

fn system_slice(data: &[u8], address: u64, len: usize) -> Option<&[u8]> {
    let offset = usize::try_from(address.checked_sub(0x5000_0000)?).ok()?;
    data.get(offset..)?.get(..len)
}

// Meta references select a one-based block and a byte offset within it.
// A donor block can contain additional records outside the active list.
fn record<'a>(
    data: &'a [u8],
    table: &[u8],
    reference: u64,
    kind: u32,
    stride: usize,
) -> Option<&'a [u8]> {
    let index = ((reference & 0xfffff) as usize).checked_sub(1)?;
    let row = table.get(index * 16..)?.get(..16)?;
    let size = word(row, 4)? as usize;
    let offset = usize::try_from(reference >> 20).ok()?;
    if word(row, 0)? != kind || !size.is_multiple_of(stride) || !offset.is_multiple_of(stride) {
        return None;
    }
    system_slice(data, long(row, 8)?, size)?
        .get(offset..)?
        .get(..stride)
}

fn check(file: &[u8], short: u32, model: u64) -> Option<()> {
    let data = file.get(16..)?;
    let sys = word(file, 8)?;
    if short == 0
        || model == 0
        || &file[..4] != b"RSC8"
        || word(file, 4)? != 0x1f03
        || (sys & 0x7fff_ffff) as usize != data.len()
        || sys & 15 != 0
        || word(file, 12)? != 3
        || data.get(0x10..0x18)? != b"0DRPz\0\0\0"
    {
        return None;
    }
    let count = (word(data, 0x4c)? & 0xffff) as usize;
    let table = system_slice(data, long(data, 0x38)?, count * 16)?;
    let root = record(data, table, long(data, 0x20)?, MAP_TYPES, 80)?;
    // The supported independent file has no other root arrays, including
    // extensions or entity sets. The pointer array has length and capacity 1.
    if root[..0x18].iter().chain(&root[0x24..]).any(|&v| v != 0) || word(root, 0x20)? != 0x0001_0001
    {
        return None;
    }
    let list = record(data, table, long(root, 0x18)?, POINTERS, 8)?;
    let def = record(data, table, long(list, 0)?, BASE_DEF, 184)?;
    let guid = long(def, 0xa0)?;
    if long(def, 8)? != model
        || long(def, 0x20)? != model
        || word(def, 0x78)? != short
        || word(def, 0x80)? != short
        || word(def, 0x84)? != 2
        || word(def, 0x88)? != short
        || def[0x90..0xa0].iter().any(|&v| v != 0)
        || guid == 0
        || long(def, 0xa8)? != guid
    {
        return None;
    }
    let value = |at| word(def, at).map(f32::from_bits).filter(|v| v.is_finite());
    let mut squared = 0.;
    for i in [0, 4, 8] {
        let min = value(0x40 + i)?;
        let extent = value(0x4c + i)? - min;
        if !(0.01..=50.).contains(&extent)
            || (value(0x58 + i)? - (min + extent * 0.5)).abs() > 0.0001
        {
            return None;
        }
        squared += extent * extent;
    }
    ((value(0x64)? - squared.sqrt() * 0.5).abs() <= 0.0001).then_some(())
}

pub(super) fn validate_archetype(data: &[u8], short: u32, model: u64) -> bool {
    check(data, short, model).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;
    fn put<const N: usize>(data: &mut [u8], at: usize, v: [u8; N]) {
        data[at..at + N].copy_from_slice(&v);
    }

    fn fixture() -> Vec<u8> {
        let mut file = vec![0; 16 + 0x300];
        put(&mut file, 0, *b"RSC8");
        put(&mut file, 4, 0x1f03u32.to_le_bytes());
        put(&mut file, 8, 0x300u32.to_le_bytes());
        file[12] = 3;
        let d = &mut file[16..];
        put(d, 0x10, *b"0DRPz\0\0\0");
        d[0x20] = 1;
        put(d, 0x38, 0x5000_0080u64.to_le_bytes());
        d[0x4c] = 3;
        for (at, kind, len, addr) in [
            (0x80, MAP_TYPES, 80u32, 0x100u64),
            (0x90, POINTERS, 16, 0x180),
            (0xa0, BASE_DEF, 184, 0x200),
        ] {
            put(d, at, kind.to_le_bytes());
            put(d, at + 4, len.to_le_bytes());
            put(d, at + 8, (0x5000_0000 + addr).to_le_bytes());
        }
        put(d, 0x118, (2u64 | (8 << 20)).to_le_bytes());
        put(d, 0x120, 0x10001u32.to_le_bytes());
        d[0x188] = 3;
        let a = &mut d[0x200..];
        for (offset, id) in [(8, 123u64), (0x20, 123), (0xa0, 77), (0xa8, 77)] {
            put(a, offset, id.to_le_bytes());
        }
        for offset in [0x78, 0x80, 0x88] {
            a[offset] = 42;
        }
        a[0x84] = 2;
        for i in [0, 4, 8] {
            put(a, 0x4c + i, 2f32.to_le_bytes());
            put(a, 0x58 + i, 1f32.to_le_bytes());
        }
        put(a, 0x64, 3f32.sqrt().to_le_bytes());
        file
    }

    #[test]
    fn requires_a_single_matching_drawable_and_dictionary() {
        let file = fixture();
        assert!(validate_archetype(&file, 42, 123));
        assert!(!validate_archetype(&file, 41, 123));
        assert!(!validate_archetype(&file, 42, 124));
        for field in [
            0x80, 0x90, 0xa0, 0x110, 0x120, 0x122, 0x138, 0x208, 0x220, 0x278, 0x280, 0x284, 0x288,
            0x290, 0x2a8,
        ] {
            let mut bad = file.clone();
            bad[16 + field] ^= 1;
            assert!(!validate_archetype(&bad, 42, 123), "{field:x}");
        }
    }

    #[test]
    fn rejects_truncation_invalid_references_and_nonfinite_bounds() {
        let file = fixture();
        for n in 0..file.len() {
            assert!(!validate_archetype(&file[..n], 42, 123));
        }
        for field in [0x20, 0x38, 0x88, 0x98, 0xa8, 0x118, 0x188] {
            for raw in [0u64, u64::MAX, 1 << 20 | 1, 0x5000_02ff] {
                let mut bad = file.clone();
                put(&mut bad, 16 + field, raw.to_le_bytes());
                assert!(!validate_archetype(&bad, 42, 123), "{field:x}");
            }
        }
        for field in [0x240, 0x24c, 0x258, 0x264] {
            for f in [f32::NAN, f32::INFINITY, -4.] {
                let mut bad = file.clone();
                put(&mut bad, 16 + field, f.to_le_bytes());
                assert!(!validate_archetype(&bad, 42, 123));
            }
        }
    }
}
