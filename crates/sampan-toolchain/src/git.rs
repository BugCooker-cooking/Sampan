//! Finds git.

use crate::machine::{Machine, Os};
use std::path::PathBuf;

/// The git that a terminal would use, or else one in a usual place.
pub fn locate(machine: &Machine) -> Option<PathBuf> {
    let name = machine.exe("git");
    let on_path = machine.path_dirs().into_iter().map(|dir| dir.join(&name));
    let usual: Vec<PathBuf> = match machine.os {
        Os::MacOs => ["/opt/homebrew/bin/git", "/usr/local/bin/git", "/usr/bin/git"]
            .map(|file| machine.at(file))
            .into(),
        Os::Linux => ["/usr/bin/git", "/usr/local/bin/git"]
            .map(|file| machine.at(file))
            .into(),
        Os::Windows => [
            ("ProgramFiles", "Git/cmd"),
            ("ProgramW6432", "Git/cmd"),
            ("LocalAppData", "Programs/Git/cmd"),
            ("USERPROFILE", "scoop/shims"),
        ]
        .iter()
        .filter_map(|(var, dir)| Some(machine.var_path(var)?.join(dir).join(&name)))
        .collect(),
    };
    on_path.chain(usual).find_map(|file| real(machine, file))
}

/// Every Mac has a `git`, but without Apple's developer tools it only asks to
/// install them. This is the one that it would start.
fn real(machine: &Machine, file: PathBuf) -> Option<PathBuf> {
    if machine.os != Os::MacOs || file != machine.at("/usr/bin/git") {
        return file.is_file().then_some(file);
    }
    let places = [
        "/var/db/xcode_select_link",
        "/Applications/Xcode.app/Contents/Developer",
        "/Library/Developer/CommandLineTools",
    ];
    let chosen = machine.var_path("DEVELOPER_DIR");
    chosen
        .into_iter()
        .chain(places.map(|dir| machine.at(dir)))
        .map(|dir| dir.join("usr/bin/git"))
        .find(|git| git.is_file())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::path::Path;

    fn machine(root: &Path, os: Os, vars: &[(&str, &str)]) -> Machine {
        let inside = |path: &str| root.join(path).to_string_lossy().into_owned();
        Machine {
            os,
            home: root.join("home"),
            root: root.to_path_buf(),
            vars: vars
                .iter()
                .map(|(name, path)| ((*name).to_owned(), inside(path)))
                .collect::<HashMap<_, _>>(),
        }
    }

    fn touch(root: &Path, file: &str) -> PathBuf {
        let path = root.join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, "").unwrap();
        path
    }

    #[test]
    fn the_git_of_macos_counts_only_with_developer_tools() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        touch(root, "usr/bin/git");
        let mac = machine(root, Os::MacOs, &[("PATH", "usr/bin")]);
        assert_eq!(locate(&mac), None);
        let tools = touch(root, "Library/Developer/CommandLineTools/usr/bin/git");
        assert_eq!(locate(&mac), Some(tools));
        let own = touch(root, "opt/bin/git");
        assert_eq!(
            locate(&machine(root, Os::MacOs, &[("PATH", "opt/bin")])),
            Some(own)
        );
    }

    #[test]
    fn git_for_windows_is_found_without_a_path() {
        let tmp = tempfile::tempdir().unwrap();
        let git = touch(tmp.path(), "Programs/Git/cmd/git.exe");
        let windows = machine(tmp.path(), Os::Windows, &[("LOCALAPPDATA", "")]);
        assert_eq!(locate(&windows), Some(git));
    }
}
