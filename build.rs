//! Windows 打包：把 manifest 与图标内嵌进 exe。
//!
//! rune-pkg 的 `check_windows_bin` 在打包前按字节比对 exe 内的 RT_MANIFEST/RT_ICON；
//! macOS 交叉编译没有 rc 工具链，因此用 pholix-winres 直接生成 `.res` 并在链接期嵌入
//! （lld-link 与 MSVC link 都接受 `.res` 输入）。非 Windows 目标为 no-op。

use std::{env, fs, path::PathBuf};

fn main() {
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    for source in [
        "packaging/windows/pholix.manifest",
        "packaging/windows/pholix.ico",
    ] {
        println!("cargo:rerun-if-changed={source}");
    }
    let manifest = fs::read("packaging/windows/pholix.manifest")
        .expect("Windows 构建需要 packaging/windows/pholix.manifest");
    let icon = fs::read("packaging/windows/pholix.ico")
        .expect("Windows 构建需要 packaging/windows/pholix.ico");
    let res = pholix_winres::generate(&manifest, &icon).expect("生成 pholix.res");
    let out =
        PathBuf::from(env::var_os("OUT_DIR").expect("build.rs 由 cargo 运行")).join("pholix.res");
    fs::write(&out, res).expect("写入 pholix.res");
    println!("cargo:rustc-link-arg-bins={}", out.display());
}
