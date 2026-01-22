// Compile the Windows version resource so Task Manager shows the friendly
// process description ("LightLoLHelper Overlay") instead of a blank name.
use std::path::PathBuf;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=resources.rc");
    println!("cargo:rerun-if-changed=assets/icon.ico");
    let target = std::env::var("TARGET").unwrap_or_default();
    if !target.contains("windows") {
        return;
    }
    let out_dir = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let out_res = out_dir.join("lightlolhelper.res");
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let rc_script = manifest.join("resources.rc");

    let windres = std::env::var("WINDRES").unwrap_or_else(|_| "windres".to_string());
    let status = Command::new(&windres)
        .current_dir(&manifest)
        .args(["-O", "coff", "-i"])
        .arg(&rc_script)
        .arg("-o")
        .arg(&out_res)
        .status();
    match status {
        Ok(s) if s.success() => {
            println!("cargo:rustc-link-arg={}", out_res.display());
        }
        other => {
            println!("cargo:warning=windres failed ({other:?}); building without version resource");
        }
    }
}
