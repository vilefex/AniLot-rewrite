//! iOS link boundary for the shared UniFFI crate.
// The application ships an iOS static archive and links mpv_* from MPVKit's
// XCFramework in the final Xcode step. Cargo also emits a cdylib from the
// shared manifest; it is an intermediate artifact and must not force mpv
// symbols to resolve before the application/framework link takes place.
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("ios") {
        println!("cargo:rustc-cdylib-link-arg=-Wl,-undefined,dynamic_lookup");
    }
}
