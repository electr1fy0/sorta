//! Finds a photo's details in a HEIC file, so that they can go with the pixels.
#![cfg_attr(not(any(windows, test)), allow(dead_code))]

/// The boxes in `data`: their names and what is in them.
fn boxes(mut data: &[u8]) -> impl Iterator<Item = (&[u8], &[u8])> {
    std::iter::from_fn(move || {
        let size = number(data, 0, 4)?;
        let name = data.get(4..8)?;
        let (header, size) = match size {
            0 => (8, data.len()),
            1 => (16, usize::try_from(number(data, 8, 8)?).ok()?),
            size => (8, usize::try_from(size).ok()?),
        };
        let inside = data.get(header..size)?;
        data = &data[size..];
        Some((name, inside))
    })
}

fn number(data: &[u8], at: usize, bytes: usize) -> Option<u64> {
    let digits = data.get(at..at.checked_add(bytes)?)?;
    Some(digits.iter().fold(0, |n, byte| n << 8 | u64::from(*byte)))
}

/// Reads one number after another.
struct Reader<'a> {
    data: &'a [u8],
    at: usize,
}

impl Reader<'_> {
    fn next(&mut self, bytes: usize) -> Option<u64> {
        let n = number(self.data, self.at, bytes)?;
        self.at += bytes;
        Some(n)
    }
}

/// The EXIF of the picture, starting at its `II` or `MM`.
pub(crate) fn exif(file: &[u8]) -> Option<Vec<u8>> {
    let (_, meta) = boxes(file).find(|(name, _)| *name == b"meta")?;
    // It starts with its version.
    let meta = meta.get(4..)?;
    let find = |wanted: &[u8]| boxes(meta).find(|(name, _)| *name == wanted).map(|(_, inside)| inside);
    let items = find(b"iinf")?;
    let skip = if *items.first()? == 0 { 6 } else { 8 };
    let id = boxes(items.get(skip..)?).find_map(|(_, entry)| {
        let wide = if *entry.first()? == 3 { 4 } else { 2 };
        (entry.get(4 + wide + 2..4 + wide + 6)? == b"Exif").then(|| number(entry, 4, wide))?
    })?;

    let places = find(b"iloc")?;
    let version = *places.first()?;
    let mut read = Reader { data: places, at: 4 };
    let sizes = read.next(2)?;
    let nibble = |at: u32| (sizes >> at & 15) as usize;
    let (offset_size, length_size, base_size) = (nibble(12), nibble(8), nibble(4));
    let index_size = if version == 0 { 0 } else { nibble(0) };
    let wide = if version == 2 { 4 } else { 2 };
    for _ in 0..read.next(wide)? {
        let item = read.next(wide)?;
        let method = if version == 0 { 0 } else { read.next(2)? & 15 };
        read.next(2)?;
        let base = read.next(base_size)?;
        let mut first = None;
        for _ in 0..read.next(2)? {
            read.next(index_size)?;
            let offset = read.next(offset_size)?;
            let length = read.next(length_size)?;
            first.get_or_insert((offset, length));
        }
        if item != id {
            continue;
        }
        let (offset, length) = first?;
        let source = match method {
            0 => file,
            1 => find(b"idat")?,
            _ => return None,
        };
        let start = usize::try_from(base.checked_add(offset)?).ok()?;
        let data = source.get(start..start.checked_add(usize::try_from(length).ok()?)?)?;
        // It begins with how far the `II` or `MM` is behind these four bytes.
        let skip = usize::try_from(number(data, 0, 4)?).ok()?.checked_add(4)?;
        let details = data.get(skip..)?;
        return (details.starts_with(b"II") || details.starts_with(b"MM")).then(|| details.to_vec());
    }
    None
}
