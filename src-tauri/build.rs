use std::{env, fs, path::PathBuf, process::Command};

// GCC 16 on MinGW may inject a second RT_MANIFEST/1 at link time. Preserve
// the toolchain's other end files and let Tauri own the single application
// manifest. No changes to the installed compiler or system libraries.
fn mingw_manifest() {
    let compiler = env::var_os("RUSTC_LINKER").unwrap_or_else(|| "gcc".into());
    let Ok(result) = Command::new(compiler).arg("-dumpspecs").output() else {
        return;
    };
    let specs = String::from_utf8_lossy(&result.stdout);
    let Some(end) = specs.lines().skip_while(|line| *line != "*endfile:").nth(1) else {
        return;
    };
    let implicit = "%{!shared:%:if-exists(default-manifest.o%s)}";
    if end.contains(implicit) {
        let path = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("ltv-endfile.specs");
        fs::write(
            &path,
            format!("*endfile:\n{}\n\n", end.replace(implicit, "")),
        )
        .unwrap();
        println!("cargo:rustc-link-arg=-specs={}", path.display());
    }
}

fn main() {
    if env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("gnu") {
        mingw_manifest();
    }
    // The Windows loader needs Common-Controls v6 to resolve TaskDialogIndirect.
    let windows = tauri_build::WindowsAttributes::new().app_manifest(include_str!("app.manifest"));
    println!("cargo:rerun-if-changed=app.manifest");
    tauri_build::try_build(tauri_build::Attributes::new().windows_attributes(windows)).unwrap();
}
