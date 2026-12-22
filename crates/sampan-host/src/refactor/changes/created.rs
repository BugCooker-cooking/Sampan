//! A batch of new source files. Prepare the whole batch and publish with
//! no-clobber semantics. A conflicting file is never a candidate for undo.
use super::{Done, changed_meanwhile, checked_path};
use crate::error::{HostError, Result};
use crate::{files, project::Project};
use std::collections::BTreeSet;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[derive(Debug, Default)]
pub(super) struct Created {
    pub files: Vec<(PathBuf, String)>,
    folders: Vec<PathBuf>,
}

fn unchanged(root: &Path, path: &Path, text: &str) -> bool {
    checked_path(root, path).is_ok()
        && path
            .symlink_metadata()
            .is_ok_and(|m| m.is_file() && m.len() == text.len() as u64)
        && std::fs::read(path).is_ok_and(|bytes| bytes == text.as_bytes())
}

impl Created {
    pub(super) fn make_parents(&mut self, root: &Path, path: &Path) -> Result<()> {
        let missing: Vec<_> = path.ancestors().skip(1).take_while(|dir| !dir.exists()).collect();
        for dir in missing.into_iter().rev() {
            checked_path(root, dir)?;
            std::fs::create_dir(dir)?;
            self.folders.push(dir.to_path_buf());
        }
        Ok(())
    }

    pub(super) fn clean_up(&self, root: &Path) {
        for dir in self.folders.iter().rev() {
            // Keep any folder that somebody else has since put something into.
            if checked_path(root, dir).is_ok() {
                let _ = std::fs::remove_dir(dir);
            }
        }
    }

    fn create(&mut self, root: &Path, drafts: Vec<(PathBuf, String)>) -> Result<()> {
        let mut seen = BTreeSet::new();
        for (path, text) in &drafts {
            let checked = checked_path(root, path)?;
            if checked != *path
                || text.len() as u64 > files::MAX_TEXT
                || path
                    .ancestors()
                    .skip(1)
                    .take_while(|p| *p != root)
                    .any(files::is_excluded_dir)
            {
                return Err(HostError::invalid("not a source file"));
            }
            if path.exists() || !seen.insert(path) {
                return Err(changed_meanwhile(path));
            }
        }
        let mut prepared = Vec::with_capacity(drafts.len());
        for (path, text) in drafts {
            self.make_parents(root, &path)?;
            checked_path(root, &path)?;
            let mut builder = tempfile::Builder::new();
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                builder.permissions(std::fs::Permissions::from_mode(0o666));
            }
            let parent = path
                .parent()
                .ok_or_else(|| HostError::invalid("missing parent"))?;
            let mut temp = builder.prefix(".sampan-").tempfile_in(parent)?;
            temp.write_all(text.as_bytes())?;
            prepared.push((path, text, temp));
        }
        for (path, text, temp) in prepared {
            checked_path(root, &path)?;
            temp.persist_noclobber(&path).map_err(|e| {
                if e.error.kind() == std::io::ErrorKind::AlreadyExists {
                    changed_meanwhile(&path)
                } else {
                    e.error.into()
                }
            })?;
            self.files.push((path, text));
        }
        Ok(())
    }

    pub(super) fn undo(&self, project: &Project) -> Result<()> {
        let remove = |path: &Path, text: &str| -> Result<()> {
            project.with_history(path, true, || {
                if !unchanged(&project.root, path, text) {
                    return Err(changed_meanwhile(path));
                }
                Ok(std::fs::remove_file(path)?)
            })
        };
        for (path, text) in &self.files {
            if !unchanged(&project.root, path, text) {
                return Err(changed_meanwhile(path));
            }
        }
        for (index, (path, text)) in self.files.iter().enumerate() {
            if let Err(error) = remove(path, text) {
                for (removed, original) in &self.files[..index] {
                    if checked_path(&project.root, removed).is_ok() {
                        let _ = files::restore(removed, original, "UTF-8", files::LineEnds::Lf);
                    }
                }
                return Err(error);
            }
        }
        self.clean_up(&project.root);
        for (path, _) in &self.files {
            project.moved(path, None);
        }
        Ok(())
    }
}

impl Project {
    /// Create files only if all paths are free. One checked undo for the group.
    pub(crate) fn create_group(self: &Arc<Self>, drafts: Vec<(PathBuf, String)>) -> Result<Done> {
        if drafts.is_empty() {
            return Err(HostError::invalid("no files to create"));
        }
        let mut made = Created::default();
        if let Err(error) = made.create(&self.root, drafts) {
            for (path, text) in &made.files {
                if unchanged(&self.root, path, text) {
                    let _ = std::fs::remove_file(path);
                }
            }
            made.clean_up(&self.root);
            return Err(error);
        }
        for (path, text) in &made.files {
            self.track_written(path, text, ("UTF-8", files::LineEnds::Lf));
        }
        Ok(self.remember_change(super::Change::Created(made)))
    }
}

#[cfg(test)]
mod tests {
    use crate::{Dirs, Host, error::ErrorCode};

    #[test]
    fn group_checks_every_path_before_creating_or_removing_anything() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path().canonicalize().unwrap();
        let root = dir.join("project");
        std::fs::create_dir(&root).unwrap();
        let host = Host::new(
            Dirs {
                data: dir.join("data"),
                cache: dir.join("cache"),
            },
            |_| {},
        );
        let project = host.open_project(root.to_str().unwrap()).unwrap();
        // The host removes the Windows verbatim drive prefix when opening a project.
        let root = &project.root;
        let first = root.join("p/User.java");
        let second = root.join("p/mapper/UserMapper.xml");
        let draft = || {
            vec![
                (first.clone(), "user".to_owned()),
                (second.clone(), "mapper".to_owned()),
            ]
        };
        let mut outside = draft();
        outside.push((dir.join("outside.java"), "".into()));
        assert!(project.create_group(outside).is_err());
        assert!(!first.exists());
        let result = project.create_group(draft()).unwrap();
        assert_eq!(result.files.len(), 2);
        assert!(project.create_group(draft()).is_err());
        std::fs::write(&second, "edited").unwrap();
        assert_eq!(
            project.take_back(result.undo).unwrap_err().code,
            ErrorCode::Conflict
        );
        assert_eq!(std::fs::read_to_string(&first).unwrap(), "user");
        assert_eq!(std::fs::read_to_string(&second).unwrap(), "edited");
        std::fs::write(&second, "mapper").unwrap();
        assert!(result.removed.is_empty());
        let reversed = project.take_back(result.undo).unwrap();
        assert_eq!(reversed.removed, result.files);
        assert!(!root.join("p").exists());
        let next = project.create_group(draft()).unwrap();
        assert_ne!(next.undo, result.undo);
        let sibling = root.join("p/Other.java");
        std::fs::write(&sibling, "keep").unwrap();
        project.take_back(next.undo).unwrap();
        assert_eq!(std::fs::read_to_string(sibling).unwrap(), "keep");
        assert!(!second.exists());
        host.close_project(project.id);
    }
}
