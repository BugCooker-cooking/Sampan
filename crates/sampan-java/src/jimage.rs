//! Reads `lib/modules`, the file that holds the classes of a JDK since 9.
//!
//! The format is described in the JDK sources (`imageFile.hpp`). The file is
//! memory-mapped, so looking up a class reads only the pages it needs.

use memmap2::Mmap;
use std::collections::HashMap;
use std::path::Path;

pub struct Image {
    data: Mmap,
    resources: usize,
    /// Binary class name, such as `java/util/Map$Entry`, to its place.
    classes: HashMap<Box<str>, (u64, u32)>,
}

const MAGIC: u32 = 0xCAFE_DADA;
const HEADER: usize = 28;

impl Image {
    pub fn open(path: &Path) -> std::io::Result<Self> {
        let file = std::fs::File::open(path)?;
        // SAFETY: a JDK is not modified in place while it is installed; updates
        // put a new file next to the old one.
        let data = unsafe { Mmap::map(&file)? };
        let invalid = || std::io::Error::new(std::io::ErrorKind::InvalidData, "not a JDK module image");
        Self::index(data).ok_or_else(invalid)
    }

    fn index(data: Mmap) -> Option<Self> {
        let word = |at: usize| Some(u32::from_ne_bytes(data.get(at..at + 4)?.try_into().ok()?));
        if word(0)? != MAGIC {
            return None;
        }
        let table = word(16)? as usize;
        let (locations_size, strings_size) = (word(20)? as usize, word(24)? as usize);
        let offsets = HEADER + table * 4;
        let locations = offsets + table * 4;
        let strings = locations + locations_size;
        let resources = strings + strings_size;
        let string = |at: u64| -> Option<&str> {
            let tail = data.get(strings + at as usize..resources)?;
            let end = tail.iter().position(|&b| b == 0)?;
            std::str::from_utf8(&tail[..end]).ok()
        };

        let mut classes = HashMap::with_capacity(table);
        for i in 0..table {
            let at = locations + word(offsets + i * 4)? as usize;
            // Fields: module, parent, base, extension, offset, compressed and
            // uncompressed size. A zero byte ends the list.
            let (mut field, mut at) = ([0u64; 8], at);
            loop {
                let head = *data.get(at)?;
                let kind = (head >> 3) as usize;
                if kind == 0 || kind > 7 {
                    break;
                }
                let length = (head & 7) as usize + 1;
                let value = data.get(at + 1..at + 1 + length)?;
                field[kind] = value.iter().fold(0, |n, &b| n << 8 | u64::from(b));
                at += 1 + length;
            }
            let [_, _module, parent, base, extension, offset, compressed, size] = field;
            // Images made with `jlink --compress` are not supported; the JDKs
            // that are distributed do not use it.
            if compressed != 0 || string(extension) != Some("class") {
                continue;
            }
            let (parent, base) = (string(parent)?, string(base)?);
            if base == "module-info" || parent.is_empty() {
                continue;
            }
            classes.insert(format!("{parent}/{base}").into_boxed_str(), (offset, size as u32));
        }
        Some(Image {
            resources,
            classes,
            data,
        })
    }

    pub fn class_names(&self) -> impl Iterator<Item = &str> {
        self.classes.keys().map(|k| &**k)
    }

    pub fn class(&self, binary_name: &str) -> Option<&[u8]> {
        let &(offset, size) = self.classes.get(binary_name)?;
        let start = self.resources + offset as usize;
        self.data.get(start..start + size as usize)
    }
}
