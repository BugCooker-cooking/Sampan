fn main() {
    #[cfg(feature = "local-chat")]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        println!("cargo:rerun-if-changed=src/chatgpt/window.m");
        println!("cargo:rerun-if-changed=src/chatgpt/frame.h");
        let mut native = cc::Build::new();
        native
            .file("src/chatgpt/window.m")
            .flag("-fobjc-arc")
            .flag("-fblocks")
            .compile("sampan_chatgpt");
        // When targeting pre-Sonoma systems Clang lowers @available to a
        // compiler-rt call. rustc links with -nodefaultlibs, so use the same
        // compiler's runtime rather than assuming a particular Xcode location.
        let runtime = native
            .get_compiler()
            .to_command()
            .arg("-print-file-name=libclang_rt.osx.a")
            .output()
            .expect("locate the macOS Clang runtime");
        let path = String::from_utf8(runtime.stdout).expect("Clang runtime path");
        let path = std::path::Path::new(path.trim());
        assert!(
            runtime.status.success() && path.is_file(),
            "missing macOS compiler-rt"
        );
        println!(
            "cargo:rustc-link-search=native={}",
            path.parent().unwrap().display()
        );
        println!("cargo:rustc-link-lib=static:-bundle=clang_rt.osx");
        println!("cargo:rustc-link-lib=framework=AppKit");
        println!("cargo:rustc-link-lib=framework=ApplicationServices");
    }
}
