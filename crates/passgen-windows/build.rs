//! 构建脚本：将 `icon.rc`（引用 `PassGen.ico`）编译为 `.res` 并链接进 Windows exe。
//!
//! - rc.exe 来源：Windows SDK（`%ProgramFiles(x86)%\Windows Kits\10\bin\<ver>\<arch>\rc.exe`），
//!   按当前编译目标架构优先选择，其次回退 x64。
//! - 找不到 rc.exe 时仅发出 cargo warning 并继续构建（图标缺失不影响功能），
//!   避免在缺少 SDK 的开发机上硬失败；CI（GitHub windows runner）必有 SDK。

use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=icon.rc");
    println!("cargo:rerun-if-changed=PassGen.ico");

    let target_arch = std::env::var("CARGO_CFG_TARGET_ARCH").unwrap_or_default();
    let preferred = match target_arch.as_str() {
        "x86_64" => "x64",
        "aarch64" => "arm64",
        _ => "x64",
    };

    let Some(rc) = find_rc(preferred) else {
        println!("cargo:warning=Windows SDK rc.exe not found; building without embedded icon");
        return;
    };

    let out_dir = std::env::var("OUT_DIR").expect("OUT_DIR set by cargo");
    let manifest_dir = std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR set");
    let res_path = Path::new(&out_dir).join("passgen-icon.res");
    let rc_path = Path::new(&manifest_dir).join("icon.rc");

    let status = Command::new(&rc)
        .args([
            "/nologo",
            "/fo",
            &res_path.to_string_lossy(),
            &rc_path.to_string_lossy(),
        ])
        .current_dir(&manifest_dir)
        .status();
    match status {
        Ok(s) if s.success() && res_path.exists() => {
            println!("cargo:rustc-link-arg={}", res_path.display());
        }
        other => {
            println!("cargo:warning=rc.exe failed ({other:?}); building without embedded icon");
        }
    }
}

fn find_rc(preferred_arch: &str) -> Option<PathBuf> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    let roots = [
        std::env::var("ProgramFiles(x86)").unwrap_or_else(|_| r"C:\Program Files (x86)".into()),
        std::env::var("ProgramFiles").unwrap_or_else(|_| r"C:\Program Files".into()),
    ];
    for root in &roots {
        let bin = Path::new(root).join("Windows Kits").join("10").join("bin");
        let Ok(entries) = std::fs::read_dir(&bin) else {
            continue;
        };
        for entry in entries.flatten() {
            for arch in [preferred_arch, "x64", "arm64"] {
                let p = entry.path().join(arch).join("rc.exe");
                if p.exists() {
                    candidates.push(p);
                }
            }
        }
    }
    // Prefer the newest SDK version (lexicographically greatest path wins
    // because version directories sort ascending).
    candidates.sort();
    candidates.pop()
}
