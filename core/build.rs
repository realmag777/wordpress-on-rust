// Embeds the exact compiler version so the core can refuse plugins built by another toolchain.
fn main() {
    let rustc = std::env::var("RUSTC").unwrap_or_else(|_| "rustc".into());
    let out = std::process::Command::new(rustc).arg("--version").output();
    let v = out.ok().map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).unwrap_or_default();
    println!("cargo:rustc-env=WPRUST_RUSTC={v}");
    println!("cargo:rerun-if-changed=build.rs");
}
