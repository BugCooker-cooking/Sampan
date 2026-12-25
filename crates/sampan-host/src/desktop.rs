//! Local companion. No paths, URLs, arguments, shell or working
//! directory are taken from the workspace or from an RPC caller.

use std::path::Path;
use std::process::{Command, Stdio};

const APPS: [(&str, &str); 3] = [
    ("DeepSeek Harness", "/Applications/DeepSeek Harness.app"),
    ("ChatGPT", "/Applications/ChatGPT.app"),
    ("Claude", "/Applications/Claude.app"),
];

fn installed(path: &str) -> bool {
    let bundle = Path::new(path);
    bundle.symlink_metadata().is_ok_and(|m| m.file_type().is_dir())
        && bundle.join("Contents/Info.plist").is_file()
}

pub(crate) fn available(enabled: bool) -> Vec<&'static str> {
    #[cfg(windows)]
    if enabled {
        return crate::chatgpt::windows::available();
    }
    if !enabled || !cfg!(target_os = "macos") {
        return vec![];
    }
    APPS.iter()
        .filter(|(_, path)| installed(path))
        .map(|&(name, _)| name)
        .collect()
}

fn command(name: &str) -> Option<Command> {
    let &(_, bundle) = APPS.iter().find(|&&(app, _)| app == name)?;
    let mut cmd = Command::new("/usr/bin/open");
    cmd.arg(bundle)
        .env_clear()
        .current_dir("/")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    Some(cmd)
}

pub(crate) fn activate(enabled: bool, name: &str) -> bool {
    if !cfg!(target_os = "macos") || !available(enabled).contains(&name) {
        return false;
    }
    command(name).is_some_and(|mut cmd| cmd.status().is_ok_and(|s| s.success()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_app_launch_on_server() {
        assert!(available(false).is_empty());
        for (name, _) in APPS {
            assert!(!activate(false, name));
        }
    }

    #[test]
    fn launch_only_takes_a_known_application_bundle() {
        for (name, path) in APPS {
            let cmd = command(name).unwrap();
            assert_eq!(cmd.get_program(), "/usr/bin/open");
            assert_eq!(cmd.get_current_dir(), Some(Path::new("/")));
            assert_eq!(cmd.get_args().collect::<Vec<_>>(), [path]);
            assert_eq!(cmd.get_envs().count(), 0);
        }
        for unknown in [
            "",
            "/Applications/ChatGPT.app",
            "--args",
            "Claude Code",
            "ChatGPT project",
            "file:///",
        ] {
            assert!(command(unknown).is_none());
            assert!(!activate(true, unknown));
        }
    }
}
