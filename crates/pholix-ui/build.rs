//! 编译期生成三语消息目录（`assets/i18n`）。

use std::path::PathBuf;

fn main() -> std::io::Result<()> {
    let manifest = PathBuf::from(
        std::env::var_os("CARGO_MANIFEST_DIR")
            .ok_or_else(|| std::io::Error::other("CARGO_MANIFEST_DIR is not set"))?,
    );
    let out = PathBuf::from(
        std::env::var_os("OUT_DIR").ok_or_else(|| std::io::Error::other("OUT_DIR is not set"))?,
    );
    rune_i18n::codegen::generate_with(
        &manifest.join("../../assets/i18n"),
        &out,
        rune_i18n::codegen::Options::new().with_later(false),
    )
}
