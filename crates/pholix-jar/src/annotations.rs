//! 只读 DEX 注解扫描：提取 Gson `@SerializedName` 字段映射与字段泛型签名。
//!
//! dexvm 不暴露 DEX 注解，这里直接读 `classes*.dex` 的 `annotations_directory_item`，
//! 得到「类描述符 → 字段名 → 序列化名 / 泛型签名」，供宿主 Gson 反射序列化/反序列化使用。

use std::collections::HashMap;
use std::io::Read;

/// 类描述符 → 字段名 → `@SerializedName` 的 `value`。
pub type SerializedNames = HashMap<String, HashMap<String, String>>;

/// 类描述符 → 字段名 → 字段泛型签名（`Ldalvik/annotation/Signature;`，如
/// `Ljava/util/List<Lcom/foo/Bar;>;`）。
pub type FieldSignatures = HashMap<String, HashMap<String, String>>;

/// 一个 JAR（或裸 DEX）里宿主 Gson 需要的类注解。
#[derive(Debug, Default)]
pub struct ClassAnnotations {
    pub serialized_names: SerializedNames,
    pub field_signatures: FieldSignatures,
}

const SERIALIZED_NAME: &str = "Lcom/google/gson/annotations/SerializedName;";
const FIELD_SIGNATURE: &str = "Ldalvik/annotation/Signature;";

/// 扫描 JAR（或裸 DEX）中的字段注解；格式异常时返回已读到的部分。
#[must_use]
pub fn class_annotations(data: &[u8]) -> ClassAnnotations {
    let mut annotations = ClassAnnotations::default();
    if data.starts_with(b"PK\x03\x04") || data.starts_with(b"PK\x05\x06") {
        let Ok(mut archive) = zip::ZipArchive::new(std::io::Cursor::new(data)) else {
            return annotations;
        };
        let mut entries: Vec<String> = (0..archive.len())
            .filter_map(|index| {
                let entry = archive.by_index(index).ok()?;
                let name = entry.name().ok()?.into_owned();
                (name.ends_with(".dex") && !name.contains('/')).then_some(name)
            })
            .collect();
        entries.sort();
        for name in entries {
            let Ok(mut entry) = archive.by_name(&name) else {
                continue;
            };
            let mut bytes = Vec::new();
            if entry.read_to_end(&mut bytes).is_ok() {
                scan_dex(&bytes, &mut annotations);
            }
        }
    } else {
        scan_dex(data, &mut annotations);
    }
    annotations
}

fn scan_dex(data: &[u8], annotations: &mut ClassAnnotations) {
    let Some(dex) = Dex::parse(data) else {
        return;
    };
    for class_index in 0..dex.classes_size {
        let Some(base) = class_index
            .checked_mul(32)
            .and_then(|offset| dex.classes_off.checked_add(offset))
        else {
            continue;
        };
        let Some(annotations_off) = u32_at(dex.data, base + 20) else {
            continue;
        };
        if annotations_off == 0 {
            continue;
        }
        let Some(class_idx) = u32_at(dex.data, base) else {
            continue;
        };
        let Some(class_desc) = dex.type_desc(class_idx) else {
            continue;
        };
        let Ok(annotations_off) = usize::try_from(annotations_off) else {
            continue;
        };
        let Some(fields_size) = u32_at(dex.data, annotations_off + 4) else {
            continue;
        };
        let Ok(fields_size) = usize::try_from(fields_size) else {
            continue;
        };
        let Some(entries_off) = annotations_off.checked_add(16) else {
            continue;
        };
        for index in 0..fields_size {
            let Some(entry) = index
                .checked_mul(8)
                .and_then(|offset| entries_off.checked_add(offset))
            else {
                continue;
            };
            let Some(field_idx) = u32_at(dex.data, entry) else {
                continue;
            };
            let Some(set_off) = u32_at(dex.data, entry + 4) else {
                continue;
            };
            let Ok(set_off) = usize::try_from(set_off) else {
                continue;
            };
            let Some(field_name) = dex.field_name(field_idx) else {
                continue;
            };
            let (serialized, signature) = dex.field_annotations(set_off);
            if let Some(serialized) = serialized {
                annotations
                    .serialized_names
                    .entry(class_desc.clone())
                    .or_default()
                    .insert(field_name.clone(), serialized);
            }
            if let Some(signature) = signature {
                annotations
                    .field_signatures
                    .entry(class_desc.clone())
                    .or_default()
                    .insert(field_name, signature);
            }
        }
    }
}

struct Dex<'a> {
    data: &'a [u8],
    strings_size: usize,
    strings_off: usize,
    types_size: usize,
    types_off: usize,
    fields_size: usize,
    fields_off: usize,
    classes_size: usize,
    classes_off: usize,
}

impl<'a> Dex<'a> {
    fn parse(data: &'a [u8]) -> Option<Self> {
        if data.len() < 0x70 || &data[0..4] != b"dex\n" {
            return None;
        }
        Some(Self {
            data,
            strings_size: usize::try_from(u32_at(data, 0x38)?).ok()?,
            strings_off: usize::try_from(u32_at(data, 0x3C)?).ok()?,
            types_size: usize::try_from(u32_at(data, 0x40)?).ok()?,
            types_off: usize::try_from(u32_at(data, 0x44)?).ok()?,
            fields_size: usize::try_from(u32_at(data, 0x50)?).ok()?,
            fields_off: usize::try_from(u32_at(data, 0x54)?).ok()?,
            classes_size: usize::try_from(u32_at(data, 0x60)?).ok()?,
            classes_off: usize::try_from(u32_at(data, 0x64)?).ok()?,
        })
    }

    fn uleb128(&self, mut offset: usize) -> Option<(u32, usize)> {
        let mut result: u32 = 0;
        let mut shift = 0_u32;
        loop {
            let byte = *self.data.get(offset)?;
            offset += 1;
            result |= u32::from(byte & 0x7f).checked_shl(shift)?;
            if byte & 0x80 == 0 {
                return Some((result, offset));
            }
            shift += 7;
            if shift >= 35 {
                return None;
            }
        }
    }

    fn string(&self, index: u32) -> Option<String> {
        let index = usize::try_from(index).ok()?;
        if index >= self.strings_size {
            return None;
        }
        let entry = index
            .checked_mul(4)
            .and_then(|offset| self.strings_off.checked_add(offset))?;
        let offset = usize::try_from(u32_at(self.data, entry)?).ok()?;
        let (_, cursor) = self.uleb128(offset)?;
        let bytes = self.data.get(cursor..)?;
        let end = bytes.iter().position(|&byte| byte == 0)?;
        Some(String::from_utf8_lossy(&bytes[..end]).into_owned())
    }

    fn type_desc(&self, index: u32) -> Option<String> {
        let index = usize::try_from(index).ok()?;
        if index >= self.types_size {
            return None;
        }
        let entry = index
            .checked_mul(4)
            .and_then(|offset| self.types_off.checked_add(offset))?;
        self.string(u32_at(self.data, entry)?)
    }

    fn field_name(&self, index: u32) -> Option<String> {
        let index = usize::try_from(index).ok()?;
        if index >= self.fields_size {
            return None;
        }
        let entry = index
            .checked_mul(8)
            .and_then(|offset| self.fields_off.checked_add(offset))?;
        self.string(u32_at(self.data, entry.checked_add(4)?)?)
    }

    /// 读一个字段的注解集合：返回 `@SerializedName.value` 与 `Signature.value`（字符串数组拼接）。
    fn field_annotations(&self, set_off: usize) -> (Option<String>, Option<String>) {
        let mut serialized = None;
        let mut signature = None;
        let Some(size) = u32_at(self.data, set_off).and_then(|size| usize::try_from(size).ok())
        else {
            return (None, None);
        };
        for index in 0..size {
            let Some(item) = index
                .checked_mul(4)
                .and_then(|offset| set_off.checked_add(4)?.checked_add(offset))
                .and_then(|entry| u32_at(self.data, entry))
                .and_then(|value| usize::try_from(value).ok())
            else {
                continue;
            };
            // annotation_item: visibility(1) + encoded_annotation
            let Some(mut cursor) = item.checked_add(1) else {
                continue;
            };
            let Some((type_idx, next)) = self.uleb128(cursor) else {
                continue;
            };
            cursor = next;
            let Some(annotation_type) = self.type_desc(type_idx) else {
                continue;
            };
            let wanted = annotation_type == SERIALIZED_NAME || annotation_type == FIELD_SIGNATURE;
            let Some((elements, next)) = self.uleb128(cursor) else {
                continue;
            };
            cursor = next;
            for _ in 0..elements {
                let Some((name_idx, next)) = self.uleb128(cursor) else {
                    break;
                };
                cursor = next;
                let name = self.string(name_idx);
                if !wanted {
                    let Some((_, next)) = self.encoded_value(cursor) else {
                        break;
                    };
                    cursor = next;
                    continue;
                }
                if annotation_type == SERIALIZED_NAME {
                    let Some((parsed, next)) = self.encoded_value(cursor) else {
                        break;
                    };
                    cursor = next;
                    if name.as_deref() == Some("value")
                        && let Some(text) = parsed
                    {
                        serialized = Some(text);
                    }
                } else {
                    let Some((parts, next)) = self.encoded_strings(cursor) else {
                        break;
                    };
                    cursor = next;
                    if name.as_deref() == Some("value") && !parts.is_empty() {
                        signature = Some(parts.concat());
                    }
                }
            }
        }
        (serialized, signature)
    }

    /// 解析字符串或字符串数组形式的 `encoded_value`。
    fn encoded_strings(&self, offset: usize) -> Option<(Vec<String>, usize)> {
        let header = *self.data.get(offset)?;
        match header & 0x1f {
            0x17 => {
                let (value, next) = self.encoded_value(offset)?;
                Some((value.into_iter().collect(), next))
            }
            0x1c => {
                let (size, next) = self.uleb128(offset.checked_add(1)?)?;
                let mut cursor = next;
                let mut parts = Vec::new();
                for _ in 0..size {
                    let (value, next) = self.encoded_value(cursor)?;
                    cursor = next;
                    if let Some(text) = value {
                        parts.push(text);
                    }
                }
                Some((parts, cursor))
            }
            _ => self
                .encoded_value(offset)
                .map(|(_, next)| (Vec::new(), next)),
        }
    }

    /// 解析一个 `encoded_value`，返回其中的字符串值（若有）与下一个字节偏移。
    fn encoded_value(&self, offset: usize) -> Option<(Option<String>, usize)> {
        let header = *self.data.get(offset)?;
        let value_type = header & 0x1f;
        let value_arg = usize::from(header >> 5);
        let mut cursor = offset.checked_add(1)?;
        match value_type {
            // VALUE_STRING：索引按 value_arg+1 字节小端存放
            0x17 => {
                let size = value_arg.checked_add(1)?;
                let bytes = self.data.get(cursor..cursor.checked_add(size)?)?;
                let mut index = 0_u32;
                for (position, byte) in bytes.iter().enumerate() {
                    let shift = u32::try_from(position.checked_mul(8)?).ok()?;
                    index |= u32::from(*byte).checked_shl(shift)?;
                }
                cursor = cursor.checked_add(size)?;
                Some((self.string(index), cursor))
            }
            // 定长原始值/索引值：value_arg+1 字节
            0x00 | 0x02 | 0x03 | 0x04 | 0x06 | 0x10 | 0x11 | 0x15 | 0x16 | 0x18 | 0x19 | 0x1a
            | 0x1b => {
                let size = value_arg.checked_add(1)?;
                cursor = cursor.checked_add(size)?;
                self.data.get(..cursor)?;
                Some((None, cursor))
            }
            // VALUE_ARRAY
            0x1c => {
                let (size, next) = self.uleb128(cursor)?;
                cursor = next;
                for _ in 0..size {
                    let (_, next) = self.encoded_value(cursor)?;
                    cursor = next;
                }
                Some((None, cursor))
            }
            // VALUE_ANNOTATION
            0x1d => {
                let (_, next) = self.uleb128(cursor)?;
                let (size, next) = self.uleb128(next)?;
                cursor = next;
                for _ in 0..size {
                    let (_, next) = self.uleb128(cursor)?;
                    let (_, next) = self.encoded_value(next)?;
                    cursor = next;
                }
                Some((None, cursor))
            }
            // VALUE_NULL / VALUE_BOOLEAN：无附加字节
            0x1e | 0x1f => Some((None, cursor)),
            _ => None,
        }
    }
}

fn u32_at(data: &[u8], offset: usize) -> Option<u32> {
    let bytes = data.get(offset..offset.checked_add(4)?)?;
    let array: [u8; 4] = bytes.try_into().ok()?;
    Some(u32::from_le_bytes(array))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use super::*;

    #[test]
    fn malformed_input_is_ignored() {
        assert!(class_annotations(b"not a jar").serialized_names.is_empty());
        assert!(
            class_annotations(b"PK\x03\x04garbage")
                .serialized_names
                .is_empty()
        );
    }

    #[test]
    fn reads_field_signatures_from_fixture_dex() {
        let dex = include_bytes!("../tests/fixtures/catvod-hostapi.dex");
        let annotations = class_annotations(dex);
        let holder = annotations
            .field_signatures
            .iter()
            .find(|(class, _)| class.contains("HostApiDemo$Holder"))
            .map(|(_, fields)| fields);
        assert_eq!(
            holder
                .and_then(|fields| fields.get("items"))
                .map(String::as_str),
            Some("Ljava/util/List<Lcom/github/catvod/spider/HostApiDemo$Bean;>;")
        );
    }

    #[test]
    fn reads_serialized_name_from_fixture_dex() {
        let dex = include_bytes!("../tests/fixtures/catvod-hostapi.dex");
        let annotations = class_annotations(dex);
        let bean = annotations
            .serialized_names
            .iter()
            .find(|(class, _)| class.contains("HostApiDemo$Bean"))
            .map(|(_, fields)| fields)
            .unwrap();
        assert_eq!(bean.get("name").map(String::as_str), Some("renamed"));
    }
}
