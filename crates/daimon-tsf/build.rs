// SPDX-License-Identifier: Apache-2.0
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn find_rc_exe() -> Option<PathBuf> {
    if let Ok(status) = Command::new("rc.exe").arg("/?").output() {
        if !status.stdout.is_empty() || !status.stderr.is_empty() {
            return Some(PathBuf::from("rc.exe"));
        }
    }
    let kits = Path::new(r"C:\Program Files (x86)\Windows Kits\10\bin");
    let mut best: Option<PathBuf> = None;
    if let Ok(entries) = fs::read_dir(kits) {
        let mut versions: Vec<PathBuf> = entries
            .filter_map(|e| e.ok().map(|x| x.path()))
            .filter(|p| p.is_dir())
            .collect();
        versions.sort();
        for dir in versions.into_iter().rev() {
            let cand = dir.join("x64").join("rc.exe");
            if cand.is_file() {
                best = Some(cand);
                break;
            }
        }
    }
    best
}

fn pkg_version_quad() -> (String, String) {
    let ver = env::var("CARGO_PKG_VERSION").unwrap_or_else(|_| "1.0.0".to_owned());
    let mut parts = ver.split(['.', '-', '+']).take(3).map(|s| s.parse::<u32>().unwrap_or(0));
    let major = parts.next().unwrap_or(1);
    let minor = parts.next().unwrap_or(0);
    let patch = parts.next().unwrap_or(0);
    (
        format!("{major},{minor},{patch},0"),
        format!("{major}.{minor}.{patch}.0"),
    )
}

fn main() {
    let manifest_dir = PathBuf::from(
        env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR must be set"),
    );
    let def_path = manifest_dir.join("daimon_tsf.def");
    let ico_path = manifest_dir
        .join("..")
        .join("..")
        .join("installer")
        .join("daimon_tsf.ico");
    println!("cargo:rerun-if-changed={}", def_path.display());
    println!("cargo:rerun-if-changed={}", ico_path.display());
    println!("cargo:rustc-cdylib-link-arg=/DEF:{}", def_path.display());

    println!("cargo:rerun-if-changed=build.rs");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let Some(rc_exe) = find_rc_exe() else {
        return;
    };
    let (ver_comma, ver_dot) = pkg_version_quad();
    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR missing"));
    let icon_line = if ico_path.is_file() {
        let ico_esc = ico_path.display().to_string().replace('\\', "\\\\");
        format!("1 ICON \"{ico_esc}\"\n")
    } else {
        String::new()
    };
    let rc_content = format!(
        r#"{icon_line}1 VERSIONINFO
FILEVERSION {ver_comma}
PRODUCTVERSION {ver_comma}
FILEOS 0x40004L
FILETYPE 0x2L
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904B0"
    BEGIN
      VALUE "CompanyName", "Daimon Open Source\0"
      VALUE "FileDescription", "Daimon IME Text Services Framework Module\0"
      VALUE "FileVersion", "{ver_dot}\0"
      VALUE "InternalName", "daimon_tsf.dll\0"
      VALUE "LegalCopyright", "Copyright (c) 2026 Daimon Contributors (Apache-2.0)\0"
      VALUE "OriginalFilename", "daimon_tsf.dll\0"
      VALUE "ProductName", "Daimon IME\0"
      VALUE "ProductVersion", "{ver_dot}\0"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x409, 1200
  END
END
"#
    );
    let rc_path = out_dir.join("daimon_meta.rc");
    let res_path = out_dir.join("daimon_meta.res");
    if fs::write(&rc_path, rc_content).is_err() {
        return;
    }
    let ok = Command::new(rc_exe)
        .args(["/nologo", "/fo"])
        .arg(&res_path)
        .arg(&rc_path)
        .status()
        .is_ok_and(|s| s.success());
    if ok && res_path.is_file() {
        println!("cargo:rustc-link-arg-cdylib={}", res_path.display());
    }
}
