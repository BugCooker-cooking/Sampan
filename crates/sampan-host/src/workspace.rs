//! Small, private, replaceable files under Sampan's data directory.
use crate::Project;
use serde::{Serialize, de::DeserializeOwned};
use sha2::{Digest, Sha256};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

impl Project {
    /// Reopen only ordinary source files. Ignore missing tabs, oversize files
    /// and paths that no longer resolve inside the workspace after checkout.
    pub(crate) fn resume_files(&self, paths: Vec<String>) -> Vec<crate::files::TextFile> {
        let mut left = 8u64 * 1024 * 1024;
        let mut visited = std::collections::HashSet::new();
        paths
            .into_iter()
            .take(32)
            .filter_map(|name| {
                let path = crate::files::resolve(&self.root, &name).ok()?;
                if !visited.insert(path.clone()) || path.metadata().ok()?.len() > left.min(2 * 1024 * 1024) {
                    return None;
                }
                let file = crate::files::read(&path).ok()?;
                left = left.checked_sub(file.text.len() as u64)?;
                Some(file)
            })
            .collect()
    }

    pub(crate) fn private_file(&self, area: &str) -> PathBuf {
        let root = self.root.as_os_str().as_encoded_bytes();
        use std::fmt::Write as _;
        let mut name = String::with_capacity(69);
        for byte in Sha256::digest(root) {
            write!(name, "{byte:02x}").unwrap();
        }
        name.push_str(".json");
        self.shared.dirs.data.join(area).join(name)
    }
}

/// Use owner-only temporary files and replace the old value in one operation.
pub(crate) fn save(path: &Path, value: &impl Serialize) -> io::Result<()> {
    let dir = path.parent().expect("a private file has a directory");
    std::fs::create_dir_all(dir)?;
    let mut file = tempfile::NamedTempFile::new_in(dir)?;
    {
        let mut out = io::BufWriter::new(&mut file);
        serde_json::to_writer(&mut out, value)?;
        out.flush()?;
    }
    file.persist(path).map_err(|e| e.error)?;
    Ok(())
}

pub(crate) fn load<T: DeserializeOwned>(path: &Path, limit: u64) -> Option<T> {
    let f = std::fs::File::open(path).ok()?;
    if f.metadata().ok()?.len() > limit {
        return None;
    }
    serde_json::from_reader(io::BufReader::new(f.take(limit + 1))).ok()
}

pub(crate) fn remove(path: &Path) -> io::Result<()> {
    match std::fs::remove_file(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        result => result,
    }
}
