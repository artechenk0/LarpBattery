fn main() {
    // Keep the distribution independent of linker PDBs, including paths
    // to the MSVC debug data that is absent from the redistributable SDK.
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc")
        && std::env::var("PROFILE").as_deref() == Ok("release")
        && std::env::var("DEBUG").as_deref() == Ok("false")
    {
        println!("cargo:rustc-link-arg-bins=/DEBUG:NONE");
        // The build script runs on the host. For Linux -> MSVC, lld-link
        // can derive the PE timestamp from the image instead of wall time.
        #[cfg(target_os = "linux")]
        println!("cargo:rustc-link-arg-bins=/Brepro");
    }
    #[cfg(feature = "webview")]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        tauri_build::build();
    }
}
