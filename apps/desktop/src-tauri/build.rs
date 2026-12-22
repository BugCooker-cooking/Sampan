fn main() {
    // The Windows resource compiler embeds the ICO in resource.lib.
    // Cargo cannot infer this dependency, including on cross builds.
    if std::env::var_os("CARGO_CFG_WINDOWS").is_some() {
        println!("cargo:rerun-if-changed=icons/icon.ico");
    }
    tauri_build::build();
}
