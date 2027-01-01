//! 配置正文还原：明文、图片伪装 `xxxxxxxx**`+base64、`2423` CBC、`;pk;` ECB、整段 base64。

use base64::Engine as _;
use cipher::{BlockEncryptMut, KeyInit, KeyIvInit};
use pholix_core::config::{self, decode_body};

/// 构造一份被图片伪装包裹的配置正文：伪 JPEG 头 + 8 位标记 + `**` + base64。
fn image_marked(json: &str, marker: &str) -> Vec<u8> {
    let mut body = vec![
        0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x10, b'J', b'F', b'I', b'F', 0x00, 0x01,
    ];
    body.extend(std::iter::repeat_n(0xAB, 64));
    body.extend_from_slice(marker.as_bytes());
    body.extend_from_slice(b"**");
    body.extend_from_slice(
        base64::engine::general_purpose::STANDARD
            .encode(json)
            .as_bytes(),
    );
    body
}

fn base64_text(bytes: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

fn hex_text(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02X}")).collect()
}

/// AES-ECB/PKCS7 加密（密文 = 测试输入）。
fn ecb_encrypt(plain: &[u8], key: &[u8; 16]) -> Vec<u8> {
    // 输出缓冲区需预留一个块给填充。
    let mut buf = plain.to_vec();
    buf.extend(std::iter::repeat_n(0u8, 16));
    ecb::Encryptor::<aes::Aes128>::new_from_slice(key)
        .expect("16-byte key")
        .encrypt_padded_mut::<cipher::block_padding::Pkcs7>(&mut buf, plain.len())
        .expect("pkcs7")
        .to_vec()
}

const TINY: &str = "{\"sites\":[{\"key\":\"a\",\"name\":\"A\",\"type\":0,\"api\":\"http://a\"}]}";
// 地址里写 `1234567890`，实现右补 `0` 到 16 位。
const KEY: &[u8; 16] = b"1234567890000000";

#[test]
fn plain_json_is_returned_as_is() {
    assert_eq!(decode_body(TINY.as_bytes(), None).trim(), TINY);
}

#[test]
fn bom_is_stripped_from_plain_json() {
    let mut bytes = vec![0xEF, 0xBB, 0xBF];
    bytes.extend_from_slice(TINY.as_bytes());
    assert_eq!(decode_body(&bytes, None).trim(), TINY);
}

#[test]
fn image_marked_base64_is_unwrapped() {
    assert_eq!(
        decode_body(&image_marked(TINY, "WlRdYhpQ"), None).trim(),
        TINY
    );
}

#[test]
fn real_fantaiyi_body_decodes_to_a_vod_config() {
    let body = include_bytes!("fixtures/image-marked-config.bin");
    let text = decode_body(body, None);
    let config = config::parse_json_with_base(&text, "http://www.xn--sss604efuw.net/tv")
        .expect("decodes into a vod config");
    let config::ConfigDocument::Vod(config) = config else {
        panic!("expected a vod config");
    };
    assert!(config.sites.len() > 40, "sites: {}", config.sites.len());
}

#[test]
fn whole_body_base64_is_decoded() {
    assert_eq!(
        decode_body(base64_text(TINY.as_bytes()).as_bytes(), None).trim(),
        TINY
    );
}

#[test]
fn pk_key_ecb_hex_is_decrypted() {
    let cipher = hex_text(&ecb_encrypt(TINY.as_bytes(), KEY));
    assert_eq!(
        decode_body(cipher.as_bytes(), Some("1234567890")).trim(),
        TINY
    );
}

#[test]
fn cbc_2423_prefix_is_decrypted() {
    // 布局（整体是十六进制文本）：`2423`（=`$#`）+ hex(key) + `2324`（=`#$`）+ hex(密文) + hex(13 位 iv)。
    let key = "k".repeat(16);
    let iv = "ivivivivivivi"; // 13 位，右补 0 到 16
    let plain = TINY.as_bytes();
    let mut body = plain.to_vec();
    body.extend(std::iter::repeat_n(0u8, 16));
    let cipher_text = cbc::Encryptor::<aes::Aes128>::new_from_slices(
        key.as_bytes(),
        format!("{iv}000").as_bytes(),
    )
    .expect("key/iv")
    .encrypt_padded_mut::<cipher::block_padding::Pkcs7>(&mut body, plain.len())
    .expect("pkcs7")
    .to_vec();
    let data = format!(
        "2423{}2324{}{}",
        hex_text(key.as_bytes()),
        hex_text(&cipher_text),
        hex_text(iv.as_bytes())
    );
    assert_eq!(decode_body(data.as_bytes(), None).trim(), TINY);
}

/// 南风 `XC.json` 的形状：3 位密钥、iv 里有大小写字母和数字（不能被改写大小写）。
#[test]
fn cbc_2423_short_key_and_mixed_case_iv_are_decrypted() {
    let key = "283";
    let iv: &[u8; 13] = b"AbC1798697570";
    let mut body = TINY.as_bytes().to_vec();
    body.extend(std::iter::repeat_n(0u8, 16));
    let cipher_text = cbc::Encryptor::<aes::Aes128>::new_from_slices(
        format!("{key:0<16}").as_bytes(),
        [iv.as_slice(), b"000"].concat().as_slice(),
    )
    .expect("key/iv")
    .encrypt_padded_mut::<cipher::block_padding::Pkcs7>(&mut body, TINY.len())
    .expect("pkcs7")
    .to_vec();
    let data = format!(
        "2423{}2324{}{}",
        hex_text(key.as_bytes()),
        hex_text(&cipher_text),
        hex_text(iv)
    );
    assert_eq!(decode_body(data.as_bytes(), None).trim(), TINY);
}

/// 解出来的正文以 `//` 注释开头（南风 `XC.json` 如此），仍应被当作配置接受。
#[test]
fn decrypted_body_starting_with_comment_is_accepted() {
    let key = "283";
    let iv: &[u8; 13] = b"AbC1798697570";
    let plain = format!("// 本人无公众号，谨防受骗\n{TINY}");
    let mut body = plain.as_bytes().to_vec();
    body.extend(std::iter::repeat_n(0u8, 16));
    let cipher_text = cbc::Encryptor::<aes::Aes128>::new_from_slices(
        format!("{key:0<16}").as_bytes(),
        [iv.as_slice(), b"000"].concat().as_slice(),
    )
    .expect("key/iv")
    .encrypt_padded_mut::<cipher::block_padding::Pkcs7>(&mut body, plain.len())
    .expect("pkcs7")
    .to_vec();
    let data = format!(
        "2423{}2324{}{}",
        hex_text(key.as_bytes()),
        hex_text(&cipher_text),
        hex_text(iv)
    );
    assert_eq!(decode_body(data.as_bytes(), None), plain);
}

#[test]
fn non_json_garbage_is_returned_as_utf8_text() {
    assert_eq!(
        decode_body(b"<html>not a config</html>", None),
        "<html>not a config</html>"
    );
}

/// 真实南风 `XC.json` 正文（2026-12 抓取）：3 位密钥、带注释的明文。
#[test]
fn real_nanfeng_body_decodes_to_a_vod_config() {
    let body = include_bytes!("fixtures/xc-nanfeng-2423.bin");
    let text = decode_body(body, None);
    let config = config::parse_json_with_base(
        &text,
        "https://raw.githubusercontent.com/yoursmile66/TVBox/main/XC.json",
    )
    .expect("decodes into a vod config");
    let config::ConfigDocument::Vod(config) = config else {
        panic!("expected a vod config");
    };
    assert!(config.sites.len() > 50, "sites: {}", config.sites.len());
}
