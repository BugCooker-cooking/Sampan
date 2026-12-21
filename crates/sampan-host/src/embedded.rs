//! Java programs that are part of the IDE: the one that runs tests, and the
//! one that talks to databases. Their sources are compiled with the JDK of the
//! project, so that they fit it whatever its version is.

use crate::compile::quote;
use crate::error::{ErrorCode, HostError, Result};
use sampan_toolchain::Jdk;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::process::Command;

pub struct Program<'p> {
    /// What its folder is called.
    pub name: &'p str,
    /// The names of its classes and their sources.
    pub sources: &'p [(&'p str, &'p str)],
    /// What it is compiled against.
    pub jars: &'p [&'p Path],
}

/// Compiles a program, unless this was done before. Returns the folder with
/// its classes.
pub fn compile(program: &Program, jdk: &Jdk, cache: &Path) -> Result<PathBuf> {
    let key = {
        let mut h = DefaultHasher::new();
        (&jdk.home, &jdk.version, program.jars, program.sources).hash(&mut h);
        h.finish()
    };
    let target = cache.join(format!("{}-{key:016x}", program.name));
    if target.is_dir() {
        return Ok(target);
    }

    std::fs::create_dir_all(cache)?;
    let temp = tempfile::Builder::new().prefix("compile-").tempdir_in(cache)?;
    let classes = temp.path().join("classes");
    std::fs::create_dir_all(&classes)?;
    let classpath = std::env::join_paths(program.jars).map_err(|e| HostError::invalid(e.to_string()))?;
    let mut args: Vec<String> = ["-nowarn", "-proc:none", "-encoding", "UTF-8"]
        .map(str::to_owned)
        .into();
    args.extend(["-d".to_owned(), classes.to_string_lossy().into_owned()]);
    args.extend(["-cp".to_owned(), classpath.to_string_lossy().into_owned()]);
    for (name, text) in program.sources {
        let file = temp.path().join(format!("{name}.java"));
        std::fs::write(&file, text)?;
        args.push(file.to_string_lossy().into_owned());
    }
    let list = temp.path().join("javac.args");
    std::fs::write(
        &list,
        args.iter().map(|a| quote(a)).collect::<Vec<_>>().join("\n"),
    )?;
    let mut command = Command::new(jdk.javac());
    command
        .args(["-J-XX:+UseSerialGC", "-J-XX:TieredStopAtLevel=1"])
        .arg(format!("@{}", list.display()));
    crate::run::no_window(&mut command);
    let output = command.output()?;
    if !output.status.success() {
        let text = String::from_utf8_lossy(&output.stderr).into_owned();
        return Err(HostError::new(
            ErrorCode::Io,
            format!("{} does not compile:\n{text}", program.name),
        ));
    }
    if std::fs::rename(&classes, &target).is_err() && !target.is_dir() {
        return Err(HostError::new(
            ErrorCode::Io,
            format!("{} cannot be stored", program.name),
        ));
    }
    Ok(target)
}
