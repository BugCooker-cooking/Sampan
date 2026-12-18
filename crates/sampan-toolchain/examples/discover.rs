//! `cargo run -p sampan-toolchain --example discover [project]`
use sampan_toolchain::{Machine, jdk, maven};

fn main() {
    let machine = Machine::current().with_login_shell();
    for j in jdk::discover(&machine, &[]) {
        println!(
            "JDK   {:<10} {:<20} {:?}  {}",
            j.version,
            j.vendor.unwrap_or_default(),
            j.origin,
            j.home.display()
        );
    }
    let project = std::env::args().nth(1).map(std::path::PathBuf::from);
    for m in maven::locate(
        &machine,
        project.as_deref(),
        None,
        &std::env::temp_dir().join("none"),
    ) {
        println!(
            "Maven {:<10} {:?}  {}",
            m.version.unwrap_or_default(),
            m.origin,
            m.launcher.display()
        );
    }
}
