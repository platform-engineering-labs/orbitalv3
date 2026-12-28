//! Reading a bbolt file, which is what the old orbital kept a tree's state
//! in. It is read whole and never written: nothing here opens a file to
//! change it.
//!
//! The format, as bbolt 1.3 writes it. A file is pages of one size. The
//! first two are meta pages, and the one of the later transaction that is
//! whole is the one that counts. A bucket is a B+tree of pages: a branch
//! page has keys and the pages under them, and a leaf page has keys and
//! values. A value may be a bucket: one of its own pages, or, where it is
//! small, one written inside the value. A page that is too long for one
//! page runs on into those that follow it. Every number is little-endian.
//!
//! A file is not trusted to be well formed: every offset is checked, and
//! what does not fit is an error and never a panic.

use std::path::Path;

const MAGIC: u32 = 0xED0C_DAED;
const VERSION: u32 = 2;
/// A page's header: its id, flags, count and overflow.
const PAGE_HEADER: usize = 16;
/// A leaf's element, and a branch's: both are 16 bytes.
const ELEMENT: usize = 16;
/// A bucket's header in a value: its root page and its sequence.
const BUCKET_HEADER: usize = 16;
const BRANCH: u16 = 0x01;
const LEAF: u16 = 0x02;
/// The flag of a leaf's element whose value is a bucket.
const IS_BUCKET: u32 = 0x01;
/// A tree deeper than this is not one bbolt wrote.
const MAX_DEPTH: usize = 64;

pub type Result<T> = std::result::Result<T, String>;

/// A bbolt file, read into memory.
pub struct Bolt {
    data: Vec<u8>,
    page_size: usize,
    root: u64,
}

/// A bucket of a file: its keys, each with a value or a bucket.
#[derive(Clone, Copy)]
pub struct Bucket<'a> {
    file: &'a Bolt,
    at: At<'a>,
}

/// Where a bucket's tree starts.
#[derive(Clone, Copy)]
enum At<'a> {
    /// At a page of the file.
    Page(u64),
    /// In a value: the page is written there.
    Inline(&'a [u8]),
}

/// What a key of a bucket has.
pub enum Entry<'a> {
    Value(&'a [u8]),
    Bucket(Bucket<'a>),
}

fn u16_at(bytes: &[u8], at: usize) -> Result<u16> {
    let raw = bytes.get(at..at + 2).ok_or("a number runs past the end")?;
    Ok(u16::from_le_bytes([raw[0], raw[1]]))
}

fn u32_at(bytes: &[u8], at: usize) -> Result<u32> {
    let raw = bytes.get(at..at + 4).ok_or("a number runs past the end")?;
    Ok(u32::from_le_bytes([raw[0], raw[1], raw[2], raw[3]]))
}

fn u64_at(bytes: &[u8], at: usize) -> Result<u64> {
    let raw = bytes.get(at..at + 8).ok_or("a number runs past the end")?;
    let mut eight = [0u8; 8];
    eight.copy_from_slice(raw);
    Ok(u64::from_le_bytes(eight))
}

/// The meta that a meta page holds, if it is whole: its page size, the
/// root bucket's page, and its transaction.
fn meta(data: &[u8], at: usize) -> Option<(usize, u64, u64)> {
    let meta = data.get(at + PAGE_HEADER..at + PAGE_HEADER + 64)?;
    if u32_at(meta, 0).ok()? != MAGIC || u32_at(meta, 4).ok()? != VERSION {
        return None;
    }
    // FNV-1a over what comes before the checksum
    let mut sum: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in &meta[..56] {
        sum ^= u64::from(*byte);
        sum = sum.wrapping_mul(0x0000_0100_0000_01b3);
    }
    if sum != u64_at(meta, 56).ok()? {
        return None;
    }
    let page_size = usize::try_from(u32_at(meta, 8).ok()?).ok()?;
    Some((page_size, u64_at(meta, 16).ok()?, u64_at(meta, 48).ok()?))
}

impl Bolt {
    /// Read the file at `path`.
    pub fn open(path: &Path) -> Result<Bolt> {
        let data = std::fs::read(path).map_err(|error| format!("{}: {error}", path.display()))?;
        Bolt::of(data).map_err(|why| format!("{}: {why}", path.display()))
    }

    /// A file that was read already.
    pub fn of(data: Vec<u8>) -> Result<Bolt> {
        // The first meta page says the size of a page, which is where the
        // second one is. Where the first is not whole, the second is looked
        // for at each size a page may have.
        let first = meta(&data, 0);
        let second = match first {
            Some((page_size, ..)) => meta(&data, page_size),
            None => (9..=16).find_map(|bits| meta(&data, 1usize << bits)),
        };
        let (page_size, root, _) = [first, second]
            .into_iter()
            .flatten()
            .max_by_key(|(_, _, transaction)| *transaction)
            .ok_or("not a bbolt file, or neither of its meta pages is whole")?;
        if page_size < PAGE_HEADER + ELEMENT {
            return Err(format!("a page of {page_size} bytes is none"));
        }
        Ok(Bolt {
            data,
            page_size,
            root,
        })
    }

    /// The bucket that has every other: the file's own.
    pub fn root(&self) -> Bucket<'_> {
        Bucket {
            file: self,
            at: At::Page(self.root),
        }
    }

    /// A page, with those it runs on into.
    fn page(&self, id: u64) -> Result<&[u8]> {
        let start = usize::try_from(id)
            .ok()
            .and_then(|id| id.checked_mul(self.page_size))
            .ok_or_else(|| format!("page {id} is past what a file can have"))?;
        let header = self
            .data
            .get(start..start.saturating_add(PAGE_HEADER))
            .ok_or_else(|| format!("page {id} is past the end of the file"))?;
        let more = usize::try_from(u32_at(header, 12)?).map_err(|_| "a page is too long")?;
        let end = more
            .checked_add(1)
            .and_then(|pages| pages.checked_mul(self.page_size))
            .and_then(|length| start.checked_add(length))
            .ok_or("a page is too long")?;
        self.data
            .get(start..end)
            .ok_or_else(|| format!("page {id} runs past the end of the file"))
    }
}

impl<'a> Bucket<'a> {
    /// Every key of the bucket in order, each with what it has.
    pub fn entries(&self) -> Result<Vec<(&'a [u8], Entry<'a>)>> {
        let mut found = Vec::new();
        let page = match self.at {
            At::Page(id) => self.file.page(id)?,
            At::Inline(page) => page,
        };
        self.walk(page, 0, &mut found)?;
        Ok(found)
    }

    /// The value of a key, if the bucket has the key and it is no bucket.
    pub fn get(&self, key: &[u8]) -> Result<Option<&'a [u8]>> {
        Ok(self
            .entries()?
            .into_iter()
            .find_map(|(k, entry)| match entry {
                Entry::Value(value) if k == key => Some(value),
                _ => None,
            }))
    }

    /// The bucket of a key, if the bucket has the key and it is one.
    pub fn bucket(&self, key: &[u8]) -> Result<Option<Bucket<'a>>> {
        Ok(self
            .entries()?
            .into_iter()
            .find_map(|(k, entry)| match entry {
                Entry::Bucket(bucket) if k == key => Some(bucket),
                _ => None,
            }))
    }

    fn walk(
        &self,
        page: &'a [u8],
        depth: usize,
        found: &mut Vec<(&'a [u8], Entry<'a>)>,
    ) -> Result<()> {
        if depth > MAX_DEPTH {
            return Err("its pages go round, or deeper than a file's do".to_string());
        }
        let flags = u16_at(page, 8)?;
        let count = usize::from(u16_at(page, 10)?);
        for index in 0..count {
            let element = PAGE_HEADER + index * ELEMENT;
            // a key and a value are found from where their element is
            let part = |from: usize, length: usize| -> Result<&'a [u8]> {
                element
                    .checked_add(from)
                    .and_then(|start| Some(start..start.checked_add(length)?))
                    .and_then(|range| page.get(range))
                    .ok_or_else(|| "a key or a value runs past its page".to_string())
            };
            if flags & BRANCH != 0 {
                let under = u64_at(page, element + 8)?;
                self.walk(self.file.page(under)?, depth + 1, found)?;
            } else if flags & LEAF != 0 {
                let is_bucket = u32_at(page, element)? & IS_BUCKET != 0;
                let at = u32_at(page, element + 4)? as usize;
                let key_size = u32_at(page, element + 8)? as usize;
                let value_size = u32_at(page, element + 12)? as usize;
                let key = part(at, key_size)?;
                let value = part(at.saturating_add(key_size), value_size)?;
                let entry = match is_bucket {
                    false => Entry::Value(value),
                    true => {
                        // a bucket's root page, or none where its page is
                        // written after its header
                        let root = u64_at(value, 0)?;
                        let at = match root {
                            0 => At::Inline(
                                value
                                    .get(BUCKET_HEADER..)
                                    .ok_or("a bucket's value is too short")?,
                            ),
                            page => At::Page(page),
                        };
                        Entry::Bucket(Bucket {
                            file: self.file,
                            at,
                        })
                    }
                };
                found.push((key, entry));
            } else {
                return Err(format!("a page of a bucket has the flags {flags:#x}"));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What a real file has, said to see it: the file `OPS_V2_STATE` names.
    #[test]
    #[ignore = "reads the file OPS_V2_STATE names"]
    fn a_real_file_is_shown() {
        let path = std::env::var("OPS_V2_STATE").unwrap();
        let file = Bolt::open(Path::new(&path)).unwrap();
        fn show(bucket: &Bucket<'_>, depth: usize) {
            let entries = bucket.entries().unwrap();
            let mut shown = 0;
            for (key, entry) in entries.iter() {
                let key = String::from_utf8_lossy(key).replace('\0', "\\0");
                match entry {
                    Entry::Bucket(inner) => {
                        let count = inner.entries().unwrap().len();
                        println!("{}[{key}] {count} keys", "  ".repeat(depth));
                        if depth < 2 {
                            show(inner, depth + 1);
                        }
                    }
                    Entry::Value(value) if shown < 2 => {
                        shown += 1;
                        let text = String::from_utf8_lossy(value);
                        let cut: String = text.chars().take(100).collect();
                        println!("{}{key} = {cut}", "  ".repeat(depth));
                    }
                    Entry::Value(_) => {}
                }
            }
        }
        println!("page size {}", file.page_size);
        show(&file.root(), 0);
    }
}
