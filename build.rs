use std::{env, path::PathBuf, process::Command};
fn main() {
    println!("cargo:rerun-if-changed=assets/nakamas.ico");
    println!("cargo:rerun-if-changed=assets/nakamas.rc");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let dir = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let msvc = env::var("CARGO_CFG_TARGET_ENV").unwrap() == "msvc";
    let path = dir.join(if msvc { "nakamas.res" } else { "nakamas.o" });
    let mut cmd = if msvc {
        let mut c = Command::new("rc.exe");
        c.args(["/nologo", "/fo"])
            .arg(&path)
            .arg("assets/nakamas.rc");
        c
    } else {
        let mut c = Command::new(env::var("WINDRES").unwrap_or_else(|_| {
            if cfg!(windows) {
                "windres".into()
            } else {
                "x86_64-w64-mingw32-windres".into()
            }
        }));
        c.args(["-i", "assets/nakamas.rc", "-O", "coff", "-o"])
            .arg(&path);
        c
    };
    assert!(
        cmd.status()
            .expect("Install the Windows SDK resource compiler or MinGW windres")
            .success()
    );
    println!("cargo:rustc-link-arg={}", path.display());
}
