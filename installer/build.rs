// Embed the requireAdministrator manifest via windres.
use std::path::PathBuf;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=setup.manifest");
    println!("cargo:rerun-if-changed=setup-res.rc");
    let out_dir = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let out_res = out_dir.join("setup-manifest.res");
    let manifest_dir = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let windres = std::env::var("WINDRES").unwrap_or_else(|_| "windres".to_string());
    let status = Command::new(&windres)
        .current_dir(&manifest_dir)
        .args(["-O", "coff", "-i", "setup-res.rc", "-o"])
        .arg(&out_res)
        .status();
    match status {
        Ok(s) if s.success() => println!("cargo:rustc-link-arg={}", out_res.display()),
        other => println!("cargo:warning=windres failed ({other:?}); installer will run without elevation manifest"),
    }
}
