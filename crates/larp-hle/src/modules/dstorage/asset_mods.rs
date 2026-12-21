//! Verified same-size changes to file-backed decoded blocks. The backing
//! file, decoded store and in-memory cache always contain the original.
use super::Request;
use std::{collections::BTreeMap, sync::OnceLock};

type Key = (String, u64);
static FILES: OnceLock<BTreeMap<Key, Blocks>> = OnceLock::new();

struct Block {
    encoded: u32,
    original: Vec<u8>,
    replacement: Vec<u8>,
}
#[derive(Default)]
pub struct Blocks(BTreeMap<u64, Block>);
impl Blocks {
    fn replace(&self, at: u64, encoded: u32, out: &mut [u8]) {
        if let Some(b) = self.0.get(&at)
            && b.encoded == encoded
            && b.original == out
        {
            out.copy_from_slice(&b.replacement);
        }
    }
}

#[derive(Default)]
pub struct Catalog {
    files: BTreeMap<Key, Blocks>,
    count: usize,
    remaining: usize,
}
impl Catalog {
    #[cfg(test)]
    pub(super) fn test_blocks(mut self, name: &str, size: u64) -> &'static Blocks {
        Box::leak(Box::new(self.files.remove(&(name.into(), size)).unwrap()))
    }

    pub fn new() -> Self {
        Self {
            remaining: 64 << 20,
            ..Self::default()
        }
    }

    pub fn insert(
        &mut self,
        archive: &str,
        size: u64,
        at: u64,
        encoded: u32,
        old: &[u8],
        new: &[u8],
    ) -> bool {
        if archive.len() > 128
            || !archive.ends_with(".rpf")
            || !archive
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"._-".contains(&b))
            || encoded == 0
            || at
                .checked_add(u64::from(encoded))
                .is_none_or(|end| end > size)
            || old.is_empty()
            || old.len() != new.len()
            || old.len() > self.remaining
            || self.count >= 8192
        {
            return false;
        }
        let blocks = &mut self.files.entry((archive.into(), size)).or_default().0;
        if blocks
            .range(..=at)
            .next_back()
            .is_some_and(|(start, b)| *start + u64::from(b.encoded) > at)
            || blocks
                .range(at..)
                .next()
                .is_some_and(|(next, _)| *next < at + u64::from(encoded))
        {
            return false;
        }
        self.remaining -= old.len();
        self.count += 1;
        blocks.insert(
            at,
            Block {
                encoded,
                original: old.to_vec(),
                replacement: new.to_vec(),
            },
        );
        true
    }

    pub fn merge(&mut self, other: Self) -> bool {
        let cost = (64 << 20) - other.remaining;
        if cost > self.remaining || self.count + other.count > 8192 {
            return false;
        }
        for (key, blocks) in &other.files {
            if let Some(current) = self.files.get(key) {
                for (&start, b) in &blocks.0 {
                    let end = start + u64::from(b.encoded);
                    if current
                        .0
                        .range(..end)
                        .next_back()
                        .is_some_and(|(a, x)| *a + u64::from(x.encoded) > start)
                    {
                        return false;
                    }
                }
            }
        }
        for (key, mut blocks) in other.files {
            self.files.entry(key).or_default().0.append(&mut blocks.0);
        }
        self.remaining -= cost;
        self.count += other.count;
        true
    }
    pub fn install(self) {
        if self.count > 0 {
            tracing::info!(blocks = self.count, "mods: decoded asset blocks registered");
            let _ = FILES.set(self.files);
        }
    }
}

pub(super) fn attach(name: &str, size: Option<u64>) -> Option<&'static Blocks> {
    FILES
        .get()?
        .get(&(super::basename(name).to_ascii_lowercase(), size?))
}

pub(super) fn apply(req: &Request, out: &mut [u8]) {
    if req.options != super::ZLIB {
        return;
    }
    let Some(file) = req.file_source() else {
        return;
    };
    // SAFETY: execute retains the original file for the request's lifetime.
    if let Some(blocks) = unsafe { &*file }.state.assets {
        blocks.replace(req.offset, req.source_size, out);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_exact_stock_blocks_match() {
        let mut c = Catalog::new();
        let mut add = |at| c.insert("test.rpf", 10, at, 4, b"old", b"new");
        assert!(add(4));
        assert!(!add(1));
        assert!(!add(5));
        assert!(!add(u64::MAX));
        assert!(add(0));
        let b = &c.files[&("test.rpf".into(), 10)];
        let mut out = *b"old";
        b.replace(4, 3, &mut out);
        b.replace(2, 4, &mut out);
        assert_eq!(&out, b"old");
        b.replace(4, 4, &mut out);
        assert_eq!(&out, b"new");
        b.replace(4, 4, &mut out);
        assert_eq!(&out, b"new");
        assert_eq!(&b.0[&4].original, b"old");
    }
}
