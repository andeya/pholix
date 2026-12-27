//! CatVod `Crypto` 宿主实现（JS 宿主桥与 JAR 宿主 `com.github.catvod.utils.Crypto` 共用）。
//!
//! 契约对齐：密钥/IV 不足块长时补零、输入可 Base64、
//! 输出可 Base64；任何不支持的模式或非法输入返回空串。摘要（`md5`/`sha256`）输出小写十六进制，
//! `decrypt_aes_cbc` 按 `AES/CBC/PKCS5Padding` 解密原始字节。

use aes::{Aes128, Aes192, Aes256};
use aes_gcm::aead::{Aead, KeyInit as AeadKeyInit, Payload};
use aes_gcm::{Aes128Gcm, Aes256Gcm, Nonce};
use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use cipher::block_padding::Pkcs7;
use cipher::{BlockDecryptMut, BlockEncryptMut, KeyInit, KeyIvInit};
use des::TdesEde3;
use md5::{Digest as _, Md5};
use rand::RngCore;
use rsa::BigUint;
use rsa::pkcs8::{DecodePrivateKey, DecodePublicKey};
use rsa::traits::{PrivateKeyParts, PublicKeyParts};
use rsa::{Oaep, Pkcs1v15Encrypt, RsaPrivateKey, RsaPublicKey};
use sha1::Sha1;
use sha2::Sha256;

/// `aes(mode, encrypt, input, inputBase64, key, iv, outputBase64)`。
#[must_use]
pub fn aes(
    mode: &str,
    encrypt: bool,
    input: &str,
    input_base64: bool,
    key: &str,
    iv: &str,
    output_base64: bool,
) -> String {
    if mode.contains("GCM") {
        return aes_gcm_string(encrypt, input, input_base64, key, iv, output_base64);
    }
    aes_impl(mode, encrypt, input, input_base64, key, iv)
        .map(|bytes| encode(&bytes, output_base64))
        .unwrap_or_default()
}

/// `des(mode, encrypt, input, inputBase64, key, iv, outputBase64)`，使用 DESede。
#[must_use]
pub fn des(
    mode: &str,
    encrypt: bool,
    input: &str,
    input_base64: bool,
    key: &str,
    iv: &str,
    output_base64: bool,
) -> String {
    des_impl(mode, encrypt, input, input_base64, key, iv)
        .map(|bytes| encode(&bytes, output_base64))
        .unwrap_or_default()
}

/// `rsa(mode, publicKey, encrypt, input, inputBase64, key, outputBase64)`。
#[must_use]
pub fn rsa(
    mode: &str,
    public_key: bool,
    encrypt: bool,
    input: &str,
    input_base64: bool,
    key: &str,
    output_base64: bool,
) -> String {
    rsa_impl(mode, public_key, encrypt, input, input_base64, key)
        .map(|bytes| encode(&bytes, output_base64))
        .unwrap_or_default()
}

/// `Crypto.md5(String)`：UTF-8 输入的 MD5 小写十六进制。
#[must_use]
pub fn md5(value: &str) -> String {
    hex(&Md5::digest(value.as_bytes()))
}

/// `Crypto.sha256(String)`：UTF-8 输入的 SHA-256 小写十六进制。
#[must_use]
pub fn sha256(value: &str) -> String {
    hex(&Sha256::digest(value.as_bytes()))
}

/// `Crypto.decryptAesCbc(data, key, iv)`：`AES/CBC/PKCS5Padding` 解密，密钥长度须为 16/24/32。
#[must_use]
pub fn decrypt_aes_cbc(data: &[u8], key: &[u8], iv: &[u8]) -> Option<Vec<u8>> {
    if iv.len() != 16 {
        return None;
    }
    match key.len() {
        16 => run_aes::<Aes128>(key, Some(iv), true, false, data),
        24 => run_aes::<Aes192>(key, Some(iv), true, false, data),
        32 => run_aes::<Aes256>(key, Some(iv), true, false, data),
        _ => None,
    }
}

/// `randomX(size)`：`size` 字节的 URL-safe Base64（无 padding）。
#[must_use]
pub fn random_url_safe(size: usize) -> String {
    if size == 0 || size > 1024 {
        return String::new();
    }
    let mut bytes = vec![0_u8; size];
    rand::thread_rng().fill_bytes(&mut bytes);
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
}

fn aes_impl(
    mode: &str,
    encrypt: bool,
    input: &str,
    input_base64: bool,
    key: &str,
    iv: &str,
) -> Option<Vec<u8>> {
    if mode.contains("GCM") {
        return None;
    }
    let data = decode(input, input_base64)?;
    let key = pad_key(key.as_bytes(), 16);
    let iv = pad_iv(iv, 16);
    let cbc = mode.contains("CBC");
    if cbc && iv.is_none() {
        return None;
    }
    match key.len() {
        16 => run_aes::<Aes128>(&key, iv.as_deref(), cbc, encrypt, &data),
        24 => run_aes::<Aes192>(&key, iv.as_deref(), cbc, encrypt, &data),
        32 => run_aes::<Aes256>(&key, iv.as_deref(), cbc, encrypt, &data),
        _ => None,
    }
}

fn run_aes<C>(
    key: &[u8],
    iv: Option<&[u8]>,
    cbc: bool,
    encrypt: bool,
    data: &[u8],
) -> Option<Vec<u8>>
where
    C: BlockEncryptMut + BlockDecryptMut + KeyInit + Clone,
    C: cipher::BlockCipher,
{
    if cbc {
        let iv = iv?;
        if encrypt {
            let cipher = cbc::Encryptor::<C>::new_from_slices(key, iv).ok()?;
            Some(cipher.encrypt_padded_vec_mut::<Pkcs7>(data))
        } else {
            let cipher = cbc::Decryptor::<C>::new_from_slices(key, iv).ok()?;
            cipher.decrypt_padded_vec_mut::<Pkcs7>(data).ok()
        }
    } else if encrypt {
        let cipher = ecb::Encryptor::<C>::new_from_slice(key).ok()?;
        Some(cipher.encrypt_padded_vec_mut::<Pkcs7>(data))
    } else {
        let cipher = ecb::Decryptor::<C>::new_from_slice(key).ok()?;
        cipher.decrypt_padded_vec_mut::<Pkcs7>(data).ok()
    }
}

/// AES-GCM：密钥与 IV 都是十六进制；密文尾部带 16 字节 tag。
///
/// Java `GCMParameterSpec` 允许任意 IV 长度，这里只实现最常见的 12 字节；
/// 其它长度返回空串（见）。加密默认输出十六进制，解密默认输出原文，
/// 与的 `aesGcm` 一致（区别于 CBC 的默认 UTF-8 输出）。
fn aes_gcm_string(
    encrypt: bool,
    input: &str,
    input_base64: bool,
    key: &str,
    iv: &str,
    output_base64: bool,
) -> String {
    let Some(bytes) = aes_gcm_impl(encrypt, input, input_base64, key, iv) else {
        return String::new();
    };
    if output_base64 {
        return BASE64.encode(bytes);
    }
    if encrypt {
        hex(&bytes)
    } else {
        String::from_utf8_lossy(&bytes).into_owned()
    }
}

fn aes_gcm_impl(
    encrypt: bool,
    input: &str,
    input_base64: bool,
    key: &str,
    iv: &str,
) -> Option<Vec<u8>> {
    let key = from_hex(key)?;
    let iv = from_hex(iv)?;
    if iv.len() != 12 {
        return None;
    }
    let data = if decrypt_hex(encrypt, input_base64) {
        from_hex(input)?
    } else {
        decode(input, input_base64)?
    };
    if !encrypt && data.len() < 16 {
        return None;
    }
    match key.len() {
        16 => run_gcm::<Aes128Gcm>(&key, &iv, encrypt, &data),
        32 => run_gcm::<Aes256Gcm>(&key, &iv, encrypt, &data),
        _ => None,
    }
}

fn decrypt_hex(encrypt: bool, input_base64: bool) -> bool {
    !encrypt && !input_base64
}

fn run_gcm<C>(key: &[u8], iv: &[u8], encrypt: bool, data: &[u8]) -> Option<Vec<u8>>
where
    C: AeadKeyInit + Aead,
{
    let cipher = C::new_from_slice(key).ok()?;
    let nonce = Nonce::from_slice(iv);
    if encrypt {
        cipher
            .encrypt(
                nonce,
                Payload {
                    msg: data,
                    aad: &[],
                },
            )
            .ok()
    } else {
        cipher
            .decrypt(
                nonce,
                Payload {
                    msg: data,
                    aad: &[],
                },
            )
            .ok()
    }
}

fn from_hex(value: &str) -> Option<Vec<u8>> {
    if value.is_empty() || !value.len().is_multiple_of(2) {
        return None;
    }
    let mut bytes = Vec::with_capacity(value.len() / 2);
    let raw = value.as_bytes();
    for pair in raw.as_chunks::<2>().0 {
        let high = (pair[0] as char).to_digit(16)?;
        let low = (pair[1] as char).to_digit(16)?;
        bytes.push(((high << 4) | low) as u8);
    }
    Some(bytes)
}

fn des_impl(
    mode: &str,
    encrypt: bool,
    input: &str,
    input_base64: bool,
    key: &str,
    iv: &str,
) -> Option<Vec<u8>> {
    let data = decode(input, input_base64)?;
    let key = des_key(key.as_bytes());
    let iv = pad_iv(iv, 8);
    let cbc = mode.contains("CBC");
    if cbc && iv.is_none() {
        return None;
    }
    if cbc {
        let iv = iv?;
        if encrypt {
            let cipher = cbc::Encryptor::<TdesEde3>::new_from_slices(&key, &iv).ok()?;
            Some(cipher.encrypt_padded_vec_mut::<Pkcs7>(&data))
        } else {
            let cipher = cbc::Decryptor::<TdesEde3>::new_from_slices(&key, &iv).ok()?;
            cipher.decrypt_padded_vec_mut::<Pkcs7>(&data).ok()
        }
    } else if encrypt {
        let cipher = ecb::Encryptor::<TdesEde3>::new_from_slice(&key).ok()?;
        Some(cipher.encrypt_padded_vec_mut::<Pkcs7>(&data))
    } else {
        let cipher = ecb::Decryptor::<TdesEde3>::new_from_slice(&key).ok()?;
        cipher.decrypt_padded_vec_mut::<Pkcs7>(&data).ok()
    }
}

fn rsa_impl(
    mode: &str,
    public_key: bool,
    encrypt: bool,
    input: &str,
    input_base64: bool,
    key: &str,
) -> Option<Vec<u8>> {
    let data = decode(input, input_base64)?;
    if data.is_empty() {
        return Some(Vec::new());
    }
    let der = pem_body(key)?;
    let mut rng = rand::thread_rng();
    let (overhead, oaep) = match mode {
        "RSA/PKCS1" => (11, false),
        "RSA/None/OAEPPadding" => (42, true),
        "RSA/None/NoPadding" => (0, false),
        _ => return None,
    };
    let padding = Padding {
        overhead,
        oaep,
        no_padding: overhead == 0,
    };
    match (public_key, encrypt) {
        (true, true) => rsa_encrypt(&der, &data, padding, &mut rng),
        (false, false) => rsa_decrypt(&der, &data, padding),
        // 私钥加密 / 公钥解密是 Java Cipher 允许的方向；无填充时按 RSA 原语直接做模幂。
        (false, true) if padding.no_padding => {
            let key = RsaPrivateKey::from_pkcs8_der(&der).ok()?;
            let size = key.size();
            let mut output = Vec::new();
            for chunk in data.chunks(size) {
                output.extend_from_slice(&raw_op(chunk, key.d(), key.n(), size));
            }
            Some(output)
        }
        (true, false) if padding.no_padding => {
            let key = RsaPublicKey::from_public_key_der(&der).ok()?;
            let size = key.size();
            let mut output = Vec::new();
            for chunk in data.chunks(size) {
                output.extend_from_slice(&raw_op(chunk, key.e(), key.n(), size));
            }
            Some(output)
        }
        _ => None,
    }
}

/// RSA 填充参数：块开销字节数、是否 OAEP、是否无填充。
#[derive(Clone, Copy)]
struct Padding {
    overhead: usize,
    oaep: bool,
    no_padding: bool,
}

/// 公钥加密：按 `size - overhead` 分块，逐块填充后拼回。
fn rsa_encrypt(
    der: &[u8],
    data: &[u8],
    padding: Padding,
    rng: &mut (impl rand::RngCore + rand::CryptoRng),
) -> Option<Vec<u8>> {
    let key = RsaPublicKey::from_public_key_der(der).ok()?;
    let size = key.size();
    let mut output = Vec::new();
    for chunk in data.chunks(size.checked_sub(padding.overhead)?) {
        let block = if padding.no_padding {
            raw_op(chunk, key.e(), key.n(), size)
        } else if padding.oaep {
            key.encrypt(rng, Oaep::new::<Sha1>(), chunk).ok()?
        } else {
            key.encrypt(rng, Pkcs1v15Encrypt, chunk).ok()?
        };
        output.extend_from_slice(&block);
    }
    Some(output)
}

/// 私钥解密：按整块长分块，逐块去填充后拼回。
fn rsa_decrypt(der: &[u8], data: &[u8], padding: Padding) -> Option<Vec<u8>> {
    let key = RsaPrivateKey::from_pkcs8_der(der).ok()?;
    let size = key.size();
    let mut output = Vec::new();
    for chunk in data.chunks(size) {
        let block = if padding.no_padding {
            raw_op(chunk, key.d(), key.n(), size)
        } else if padding.oaep {
            key.decrypt(Oaep::new::<Sha1>(), chunk).ok()?
        } else {
            key.decrypt(Pkcs1v15Encrypt, chunk).ok()?
        };
        output.extend_from_slice(&block);
    }
    Some(output)
}

/// 无填充 RSA：`value^exponent mod modulus`，左补零到固定块长。
fn raw_op(value: &[u8], exponent: &BigUint, modulus: &BigUint, size: usize) -> Vec<u8> {
    let result = BigUint::from_bytes_be(value).modpow(exponent, modulus);
    let bytes = result.to_bytes_be();
    let mut output = vec![0_u8; size];
    let start = size.saturating_sub(bytes.len());
    output[start..].copy_from_slice(&bytes[bytes.len().saturating_sub(size)..]);
    output
}

/// 去掉 PEM 头尾与换行后 Base64 解码。
fn pem_body(key: &str) -> Option<Vec<u8>> {
    let body = key
        .lines()
        .filter(|line| !line.starts_with("-----"))
        .collect::<String>();
    BASE64.decode(body.trim()).ok()
}

fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push(char::from(DIGITS[usize::from(byte >> 4)]));
        out.push(char::from(DIGITS[usize::from(byte & 0x0f)]));
    }
    out
}

fn decode(input: &str, base64: bool) -> Option<Vec<u8>> {
    if !base64 {
        return Some(input.as_bytes().to_vec());
    }
    let normalized = input
        .trim()
        .replace(['\r', '\n', ' ', '\t'], "")
        .replace('_', "/")
        .replace('-', "+");
    BASE64.decode(normalized).ok()
}

fn encode(bytes: &[u8], base64: bool) -> String {
    if base64 {
        BASE64.encode(bytes)
    } else {
        String::from_utf8_lossy(bytes).into_owned()
    }
}

fn pad_key(value: &[u8], min: usize) -> Vec<u8> {
    if value.len() >= min {
        return value.to_vec();
    }
    let mut key = value.to_vec();
    key.resize(min, 0);
    key
}

fn pad_iv(iv: &str, block: usize) -> Option<Vec<u8>> {
    if iv.is_empty() {
        return None;
    }
    let mut bytes = iv.as_bytes().to_vec();
    if bytes.len() < block {
        bytes.resize(block, 0);
    }
    Some(bytes)
}

/// Java 侧不足 16 字节补零；16 字节时按 K1|K2|K1 扩成 24 字节。
fn des_key(value: &[u8]) -> Vec<u8> {
    let key = pad_key(value, 16);
    if key.len() == 16 {
        let mut expanded = key.clone();
        expanded.extend_from_slice(&key[..8]);
        expanded
    } else {
        key
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use super::*;
    use rsa::pkcs8::{EncodePrivateKey, EncodePublicKey};

    #[test]
    fn aes_cbc_round_trips_and_honours_base64() {
        let key = "0123456789abcdef";
        let iv = "abcdef0123456789";
        let cipher = aes(
            "AES/CBC/PKCS5Padding",
            true,
            "你好 Pholix",
            false,
            key,
            iv,
            true,
        );
        assert!(!cipher.is_empty());
        let plain = aes("AES/CBC/PKCS5Padding", false, &cipher, true, key, iv, false);
        assert_eq!(plain, "你好 Pholix");
    }

    #[test]
    fn aes_ecb_matches_a_known_vector() {
        // openssl enc -aes-128-ecb -K 30313233343536373839616263646566 -nosalt
        let cipher = aes(
            "AES/ECB/PKCS5Padding",
            true,
            "hello",
            false,
            "0123456789abcdef",
            "",
            true,
        );
        assert_eq!(cipher, "Z0x+8454yr2c7JwSWCOmOQ==");
    }

    #[test]
    fn des_cbc_round_trips() {
        let cipher = des(
            "DESede/CBC/PKCS5Padding",
            true,
            "pholix",
            false,
            "0123456789abcdef",
            "12345678",
            true,
        );
        assert!(!cipher.is_empty());
        let plain = des(
            "DESede/CBC/PKCS5Padding",
            false,
            &cipher,
            true,
            "0123456789abcdef",
            "12345678",
            false,
        );
        assert_eq!(plain, "pholix");
    }

    #[test]
    fn rsa_pkcs1_encrypts_to_private_key() {
        let mut rng = rand::thread_rng();
        let private = RsaPrivateKey::new(&mut rng, 1024).unwrap();
        let public = RsaPublicKey::from(&private);
        let public_pem = public.to_public_key_der().unwrap();
        let private_pem = private.to_pkcs8_der().unwrap();
        let public_pem = BASE64.encode(public_pem.as_bytes());
        let private_pem = BASE64.encode(private_pem.as_bytes());
        let cipher = rsa("RSA/PKCS1", true, true, "secret", false, &public_pem, true);
        assert!(!cipher.is_empty());
        let plain = rsa(
            "RSA/PKCS1",
            false,
            false,
            &cipher,
            true,
            &private_pem,
            false,
        );
        assert_eq!(plain, "secret");
    }

    #[test]
    fn aes_gcm_matches_the_nist_vector_and_round_trips() {
        let key = "00000000000000000000000000000000";
        let iv = "000000000000000000000000";
        assert_eq!(
            aes("AES/GCM/NoPadding", true, "", false, key, iv, false),
            "58e2fccefa7e3061367f1d57a4e7455a"
        );
        let cipher = aes("AES/GCM/NoPadding", true, "hello", false, key, iv, true);
        assert!(!cipher.is_empty());
        assert_eq!(
            aes("AES/GCM/NoPadding", false, &cipher, true, key, iv, false),
            "hello"
        );
        assert!(
            aes(
                "AES/GCM/NoPadding",
                true,
                "hello",
                false,
                key,
                "00000000000000000000000000000000",
                true
            )
            .is_empty()
        );
        assert!(aes("AES/GCM/NoPadding", false, "00", false, key, iv, false).is_empty());
    }

    #[test]
    fn rsa_no_padding_round_trips_raw_blocks() {
        let mut rng = rand::thread_rng();
        let private = RsaPrivateKey::new(&mut rng, 1024).unwrap();
        let public = RsaPublicKey::from(&private);
        let public_pem = BASE64.encode(public.to_public_key_der().unwrap().as_bytes());
        let private_pem = BASE64.encode(private.to_pkcs8_der().unwrap().as_bytes());
        let cipher = rsa(
            "RSA/None/NoPadding",
            true,
            true,
            "secret",
            false,
            &public_pem,
            true,
        );
        assert!(!cipher.is_empty());
        let plain = rsa(
            "RSA/None/NoPadding",
            false,
            false,
            &cipher,
            true,
            &private_pem,
            true,
        );
        let bytes = BASE64.decode(plain).unwrap();
        assert_eq!(bytes.len(), 128);
        assert!(bytes.ends_with(b"secret"));
        let signed = rsa(
            "RSA/None/NoPadding",
            false,
            true,
            "secret",
            false,
            &private_pem,
            true,
        );
        let verified = rsa(
            "RSA/None/NoPadding",
            true,
            false,
            &signed,
            true,
            &public_pem,
            true,
        );
        assert!(BASE64.decode(verified).unwrap().ends_with(b"secret"));
    }

    #[test]
    fn digests_and_decrypt_aes_cbc_match_the_java_contract() {
        assert_eq!(md5("abc"), "900150983cd24fb0d6963f7d28e17f72");
        assert_eq!(
            sha256("abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        let cipher = aes(
            "AES/CBC/PKCS5Padding",
            true,
            "hello pholix",
            false,
            "0123456789abcdef",
            "abcdef0123456789",
            true,
        );
        let bytes = BASE64.decode(cipher).unwrap();
        assert_eq!(
            decrypt_aes_cbc(&bytes, b"0123456789abcdef", b"abcdef0123456789").unwrap(),
            b"hello pholix"
        );
        assert!(decrypt_aes_cbc(&bytes, b"short", b"abcdef0123456789").is_none());
    }

    #[test]
    fn random_is_url_safe_and_sized() {
        let value = random_url_safe(32);
        assert_eq!(value.len(), 43);
        assert!(!value.contains(['+', '/', '=']));
        assert!(random_url_safe(0).is_empty());
        assert!(random_url_safe(1025).is_empty());
    }
}
