//! Built-in presets, never shell text assembled from a project or a prompt.

use super::{ActivityKind, bridge::Bridge};
use crate::settings::AgentPrograms;
use crate::{HostError, Project, Result, terminal};
use portable_pty::CommandBuilder;
use sampan_toolchain::{Machine, Os};
use std::path::{Path, PathBuf};

fn automatic(machine: &Machine, name: &str) -> Vec<PathBuf> {
    let mut dirs = machine.path_dirs();
    dirs.push(machine.home.join(".local/bin"));
    if machine.os == Os::Windows
        && let Some(data) = machine.var_path("APPDATA")
    {
        dirs.push(data.join("npm"));
    }
    if machine.os == Os::MacOs && name == "codex" {
        for apps in [machine.at("/Applications"), machine.home.join("Applications")] {
            dirs.push(apps.join("Codex.app/Contents/Resources"));
            dirs.push(apps.join("ChatGPT.app/Contents/Resources/codex-cli/CodexCLI.app/Contents/MacOS"));
        }
    }
    let mut found = Vec::new();
    for dir in dirs {
        if machine.os == Os::Windows {
            for ext in ["exe", "cmd", "ps1"] {
                found.push(dir.join(format!("{name}.{ext}")));
            }
        } else {
            found.push(dir.join(name));
        }
    }
    found
}

fn executable(machine: &Machine, root: &Path, name: &str, configured: Option<&str>) -> Result<PathBuf> {
    let canonical = std::fs::canonicalize(root)?;
    // Never fall back to another program if an explicit choice is missing.
    let candidates = match configured {
        Some(path) => vec![PathBuf::from(path)],
        None => automatic(machine, name),
    };
    for candidate in candidates {
        if !candidate.is_absolute()
            || candidate.starts_with(root)
            || !candidate.is_file()
            || !std::fs::canonicalize(&candidate).is_ok_and(|p| !p.starts_with(&canonical))
        {
            continue;
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if candidate.metadata()?.permissions().mode() & 0o111 == 0 {
                continue;
            }
        }
        #[cfg(windows)]
        if !candidate
            .extension()
            .and_then(|x| x.to_str())
            .is_some_and(|ext| ["exe", "ps1", "cmd"].iter().any(|s| ext.eq_ignore_ascii_case(s)))
        {
            continue;
        }
        return Ok(candidate);
    }
    Err(HostError::not_found(name))
}

impl Project {
    /// Discovery only checks the files. Even a version probe would execute the program.
    pub(crate) fn agent_programs(&self) -> AgentPrograms {
        let programs = self.shared.settings.lock().agents.programs.clone();
        let find = |name: &str, configured: Option<String>| {
            executable(self.shared.machine(), &self.root, name, configured.as_deref())
                .ok()
                .map(|path| path.to_string_lossy().into_owned())
        };
        AgentPrograms {
            codex: find("codex", programs.codex),
            claude: find("claude", programs.claude),
        }
    }
}

pub(super) fn program(project: &Project, kind: ActivityKind) -> Result<Option<PathBuf>> {
    let programs = project.shared.settings.lock().agents.programs.clone();
    let (name, configured) = match kind {
        ActivityKind::Codex => ("codex", programs.codex),
        ActivityKind::Claude => ("claude", programs.claude),
        _ => return Ok(None),
    };
    executable(
        project.shared.machine(),
        &project.root,
        name,
        configured.as_deref(),
    )
    .map(Some)
}

fn config(kind: ActivityKind, url: &str) -> (&'static str, String) {
    match kind {
        ActivityKind::Codex => (
            "-c",
            format!(r#"mcp_servers.sampan={{url="{url}/mcp",bearer_token_env_var="SAMPAN_AGENT_TOKEN"}}"#),
        ),
        ActivityKind::Claude => (
            "--mcp-config",
            serde_json::json!({"mcpServers": {"sampan": {
                "type": "http", "url": format!("{url}/mcp"),
                "headers": {"Authorization": "Bearer ${SAMPAN_AGENT_TOKEN}"}
            }}})
            .to_string(),
        ),
        _ => unreachable!(),
    }
}

// A Windows npm shim forwards its arguments to a native program. Keep the
// inline configuration a single word through the legacy native parser used
// by Windows PowerShell and by cmd shims. The only space is in a JSON string.
fn shim_argument(config: &str) -> String {
    config.replace(' ', r"\u0020").replace('"', r#"\""#)
}

// Only fixed words go into the PowerShell command. The PTY already starts
// in the project root, including when its path contains spaces or metacharacters.
fn edit_args(kind: ActivityKind, project_edits: bool) -> &'static [&'static str] {
    match (kind, project_edits) {
        // A folder without version control may otherwise start read-only.
        (ActivityKind::Codex, true) => &["--sandbox", "workspace-write"],
        // Ask for edits interactively, even if the user's default is Plan.
        (ActivityKind::Claude, true) => &["--permission-mode", "default"],
        _ => &[],
    }
}

const LONGEST_PROMPT: usize = 4000;

/// The first message for a CLI, if there is one. It becomes an argument of
/// its own: never part of a script, and short enough for every platform.
pub(super) fn prompt(kind: ActivityKind, text: Option<&str>) -> Result<Option<&str>> {
    let Some(text) = text.map(str::trim).filter(|text| !text.is_empty()) else {
        return Ok(None);
    };
    if !matches!(kind, ActivityKind::Codex | ActivityKind::Claude)
        || text.encode_utf16().count() > LONGEST_PROMPT
        || text.chars().any(|c| c.is_control() && !matches!(c, '\n' | '\t'))
    {
        return Err(HostError::invalid("invalid first message"));
    }
    Ok(Some(text))
}

/// Whether a program receives an argument exactly as it was given. The shims
/// of npm on Windows go through a shell, which reads signs such as `%` and
/// `&` in its own way.
pub(super) fn takes_prompt(program: &Path) -> bool {
    !cfg!(windows)
        || program
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"))
}

// Everything after the separator is text, even if it starts with a dash. A
// lone word could still be taken for a subcommand such as `update`.
fn prompt_args(text: &str) -> [String; 2] {
    let end = if text.contains(char::is_whitespace) {
        ""
    } else {
        " "
    };
    ["--".to_owned(), format!("{text}{end}")]
}

pub(super) fn command(
    project: &Project,
    kind: ActivityKind,
    program: Option<PathBuf>,
    bridge: &Bridge,
    project_edits: bool,
    prompt: Option<&str>,
) -> CommandBuilder {
    let machine = project.shared.machine();
    let mut command = if let Some(path) = program {
        let (flag, value) = config(kind, &bridge.url);
        let edits = edit_args(kind, project_edits);
        let mut command = if cfg!(windows)
            && path
                .extension()
                .is_some_and(|x| x.eq_ignore_ascii_case("ps1") || x.eq_ignore_ascii_case("cmd"))
        {
            // npm installations often expose a PowerShell shim. Keep paths
            // and JSON out of the script, including paths with spaces.
            let mut command = terminal::shell(&project.shared);
            command.env("SAMPAN_AGENT_EXE", path);
            command.env("SAMPAN_AGENT_CONFIG", shim_argument(&value));
            command.args(["-NoLogo", "-NoProfile", "-Command"]);
            let options = edits.join(" ");
            command.arg(format!(
                "$ErrorActionPreference='Stop'; $PSNativeCommandArgumentPassing='Legacy'; \
                 & $env:SAMPAN_AGENT_EXE {flag} $env:SAMPAN_AGENT_CONFIG {options}; exit $LASTEXITCODE"
            ));
            command
        } else {
            let mut command = CommandBuilder::new(path);
            command.arg(flag);
            command.arg(value);
            command.args(edits);
            if let Some(text) = prompt {
                command.args(prompt_args(text));
            }
            command
        };
        // A Node shebang also needs the login shell's PATH when launched
        // from the Dock.
        if let Some(path) = machine.var("PATH") {
            command.env("PATH", path);
        }
        command
    } else {
        terminal::shell(&project.shared)
    };
    command.env("SAMPAN_AGENT_URL", &bridge.url);
    command.env("SAMPAN_AGENT_TOKEN", &bridge.token);
    command.env("SAMPAN_MCP_URL", format!("{}/mcp", bridge.url));
    command
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn project_edits_keep_the_sandbox_and_interactive_prompts() {
        assert_eq!(
            edit_args(ActivityKind::Codex, true),
            ["--sandbox", "workspace-write"]
        );
        assert_eq!(
            edit_args(ActivityKind::Claude, true),
            ["--permission-mode", "default"]
        );
        for kind in [
            ActivityKind::Codex,
            ActivityKind::Claude,
            ActivityKind::Shell,
            ActivityKind::Watch,
        ] {
            assert!(edit_args(kind, false).is_empty());
        }
        assert!(edit_args(ActivityKind::Shell, true).is_empty());
        assert!(edit_args(ActivityKind::Watch, true).is_empty());
    }

    #[test]
    fn a_first_message_is_one_argument_and_never_an_option_or_a_subcommand() {
        let text = "--help me; echo $(whoami) \"now\"\nand then `this`";
        assert_eq!(prompt_args(text), ["--", text]);
        assert_eq!(prompt_args("update"), ["--", "update "]);
        assert_eq!(prompt_args("更新依赖"), ["--", "更新依赖 "]);
    }

    #[test]
    fn a_first_message_is_only_for_known_clients_and_has_a_limit() {
        for kind in [ActivityKind::Codex, ActivityKind::Claude] {
            assert_eq!(prompt(kind, None).unwrap(), None);
            assert_eq!(prompt(kind, Some(" \n ")).unwrap(), None);
            assert_eq!(
                prompt(kind, Some(" 修好测试\n\t谢谢 ")).unwrap(),
                Some("修好测试\n\t谢谢")
            );
            assert!(prompt(kind, Some(&"江".repeat(LONGEST_PROMPT))).is_ok());
            assert!(prompt(kind, Some(&"江".repeat(LONGEST_PROMPT + 1))).is_err());
            assert!(prompt(kind, Some("a\u{1b}[31m b")).is_err());
            assert!(prompt(kind, Some("a\0b")).is_err());
        }
        assert!(prompt(ActivityKind::Shell, Some("ls")).is_err());
        assert!(prompt(ActivityKind::Watch, Some("ls")).is_err());
        assert_eq!(prompt(ActivityKind::Shell, None).unwrap(), None);
    }

    #[test]
    fn shims_that_go_through_a_shell_do_not_receive_a_first_message() {
        assert!(takes_prompt(Path::new("claude.exe")));
        assert_eq!(takes_prompt(Path::new("codex.cmd")), !cfg!(windows));
        assert_eq!(takes_prompt(Path::new("codex.ps1")), !cfg!(windows));
    }

    #[test]
    fn shim_arguments_preserve_the_embedded_quotes_and_header() {
        for kind in [ActivityKind::Codex, ActivityKind::Claude] {
            let (_, value) = config(kind, "http://127.0.0.1:11223");
            let arg = shim_argument(&value);
            assert!(!arg.contains(char::is_whitespace));
            let native = arg.replace(r#"\""#, "\"");
            if kind == ActivityKind::Codex {
                assert_eq!(native, value);
            } else {
                let parsed = |s: &str| serde_json::from_str::<serde_json::Value>(s).unwrap();
                assert_eq!(parsed(&native), parsed(&value));
            }
        }
    }

    #[test]
    fn client_config_uses_environment_references() {
        let url = "http://127.0.0.1:11223";
        let (flag, codex) = config(ActivityKind::Codex, url);
        assert_eq!(flag, "-c");
        assert!(codex.contains(r#"url="http://127.0.0.1:11223/mcp""#));
        assert!(codex.contains(r#"bearer_token_env_var="SAMPAN_AGENT_TOKEN""#));
        let (flag, claude) = config(ActivityKind::Claude, url);
        assert_eq!(flag, "--mcp-config");
        let json: serde_json::Value = serde_json::from_str(&claude).unwrap();
        let server = &json["mcpServers"]["sampan"];
        assert_eq!(server["headers"]["Authorization"], "Bearer ${SAMPAN_AGENT_TOKEN}");
        assert_eq!(server["url"], format!("{url}/mcp"));
    }

    #[cfg(windows)]
    #[test]
    fn clearing_a_pin_follows_the_first_path_shim_not_the_roaming_npm_copy() {
        let tmp = tempfile::tempdir().unwrap();
        let mut machine = Machine::current();
        let node = tmp.path().join("nodejs");
        let npm = tmp.path().join("npm");
        let root = tmp.path().join("workspace");
        for dir in [&node, &npm, &root] {
            std::fs::create_dir(dir).unwrap();
        }
        for dir in [&node, &npm] {
            std::fs::write(dir.join("codex.cmd"), "never executed").unwrap();
        }
        machine.vars.retain(|k, _| !k.eq_ignore_ascii_case("path"));
        machine.vars.insert(
            "Path".into(),
            std::env::join_paths([&node, &npm])
                .unwrap()
                .into_string()
                .unwrap(),
        );
        let pinned = npm.join("codex.cmd");
        assert_eq!(
            executable(&machine, &root, "codex", pinned.to_str()).unwrap(),
            pinned
        );
        assert_eq!(
            executable(&machine, &root, "codex", None).unwrap(),
            node.join("codex.cmd")
        );
    }

    #[test]
    fn a_project_program_cannot_impersonate_the_installed_client() {
        let tmp = tempfile::tempdir().unwrap();
        let mut machine = Machine::current();
        machine.home = tmp.path().into();
        machine.root = tmp.path().into();
        machine.vars.remove("APPDATA");
        let bin = tmp.path().join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        let fake = bin.join(machine.exe("codex"));
        std::fs::write(&fake, "never executed").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        machine.vars.retain(|k, _| !k.eq_ignore_ascii_case("PATH"));
        machine
            .vars
            .insert("PATH".into(), bin.to_string_lossy().into_owned());
        assert!(executable(&machine, tmp.path(), "codex", None).is_err());
        assert!(executable(&machine, tmp.path(), "codex", fake.to_str()).is_err());
        let project = tmp.path().join("workspace");
        std::fs::create_dir(&project).unwrap();
        assert_eq!(executable(&machine, &project, "codex", None).unwrap(), fake);
        assert!(executable(&machine, &project, "codex", Some("codex --unsafe")).is_err());
        assert!(executable(&machine, &project, "codex", bin.join("missing").to_str()).is_err());
        assert_eq!(
            executable(&machine, &project, "claude", fake.to_str()).unwrap(),
            fake
        );
    }
}
