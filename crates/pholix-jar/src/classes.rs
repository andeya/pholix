//! JAR 类名枚举：解 zip + 读 class 文件常量池，列出继承/实现 CatVod Spider 的类。
//!
//! 用 `DexClassLoader` 扫 dex；这里只需要类名，因此直接读 JAR 里的
//! `.class` 常量池（`this_class`/`super_class`/`interfaces`），不加载任何字节码。

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::io::Read;

const SPIDER: &str = "com/github/catvod/crawler/Spider";
const MAX_DEPTH: usize = 8;
const MAX_CLASS_BYTES: usize = 8 * 1024 * 1024;

/// JAR 枚举错误。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JarError {
    /// 不是 zip/JAR。
    NotZip,
    /// 读条目失败。
    Io(String),
    /// class 文件结构非法。
    Class(String),
    /// DEX 运行时加载或执行失败。
    Vm(String),
}

impl fmt::Display for JarError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotZip => f.write_str("不是有效的 JAR"),
            Self::Io(message) => write!(f, "读取 JAR 失败：{message}"),
            Self::Class(name) => write!(f, "类文件损坏：{name}"),
            Self::Vm(message) => write!(f, "DEX 运行失败：{message}"),
        }
    }
}

impl std::error::Error for JarError {}

/// 反编译前的最小类信息（internal name，`a/b/C`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClassInfo {
    pub name: String,
    pub super_name: Option<String>,
    pub interfaces: Vec<String>,
}

/// 列出 JAR 中继承/实现 `com.github.catvod.crawler.Spider` 的顶层类（点号名，已排序）。
///
/// # Errors
/// JAR 不是 zip、条目读取失败或 class 文件结构非法。
pub fn spider_classes(jar: &[u8]) -> Result<Vec<String>, JarError> {
    let mut archive =
        zip::ZipArchive::new(std::io::Cursor::new(jar)).map_err(|_| JarError::NotZip)?;
    let mut classes = BTreeMap::new();
    for index in 0..archive.len() {
        let mut entry = archive
            .by_index(index)
            .map_err(|error| JarError::Io(error.to_string()))?;
        let entry_name = entry
            .name()
            .map_err(|error| JarError::Io(error.to_string()))?
            .into_owned();
        if !entry_name.ends_with(".class")
            || entry_name.contains('$')
            || entry_name == "module-info.class"
        {
            continue;
        }
        if entry.size() > MAX_CLASS_BYTES as u64 {
            return Err(JarError::Class(entry_name));
        }
        let mut bytes = Vec::with_capacity(entry.size() as usize);
        entry
            .read_to_end(&mut bytes)
            .map_err(|error| JarError::Io(error.to_string()))?;
        let info = parse_class(&entry_name, &bytes)?;
        classes.insert(info.name.clone(), info);
    }
    let mut found: Vec<String> = classes
        .values()
        .filter(|info| info.name != SPIDER && extends_spider(&classes, &info.name))
        .map(|info| info.name.replace('/', "."))
        .collect();
    found.sort();
    Ok(found)
}

fn extends_spider(classes: &BTreeMap<String, ClassInfo>, name: &str) -> bool {
    let mut queue = vec![(name.to_owned(), 0_usize)];
    let mut seen = BTreeSet::new();
    while let Some((current, depth)) = queue.pop() {
        if current == SPIDER {
            return true;
        }
        if depth >= MAX_DEPTH || !seen.insert(current.clone()) {
            continue;
        }
        let Some(info) = classes.get(&current) else {
            continue;
        };
        if let Some(parent) = &info.super_name {
            queue.push((parent.clone(), depth + 1));
        }
        for interface in &info.interfaces {
            queue.push((interface.clone(), depth + 1));
        }
    }
    false
}

struct Reader<'a> {
    data: &'a [u8],
    at: usize,
    entry: &'a str,
}

impl<'a> Reader<'a> {
    fn new(entry: &'a str, data: &'a [u8]) -> Self {
        Self { data, at: 0, entry }
    }

    fn take(&mut self, len: usize) -> Result<&'a [u8], JarError> {
        let end = self
            .at
            .checked_add(len)
            .ok_or_else(|| JarError::Class(self.entry.to_owned()))?;
        let slice = self
            .data
            .get(self.at..end)
            .ok_or_else(|| JarError::Class(self.entry.to_owned()))?;
        self.at = end;
        Ok(slice)
    }

    fn u1(&mut self) -> Result<u8, JarError> {
        let byte = *self
            .take(1)?
            .first()
            .ok_or_else(|| JarError::Class(self.entry.to_owned()))?;
        Ok(byte)
    }

    fn u2(&mut self) -> Result<u16, JarError> {
        let bytes = self.take(2)?;
        match bytes {
            [high, low] => Ok(u16::from_be_bytes([*high, *low])),
            _ => Err(JarError::Class(self.entry.to_owned())),
        }
    }

    fn u4(&mut self) -> Result<u32, JarError> {
        let bytes = self.take(4)?;
        match bytes {
            [a, b, c, d] => Ok(u32::from_be_bytes([*a, *b, *c, *d])),
            _ => Err(JarError::Class(self.entry.to_owned())),
        }
    }
}

fn parse_class(entry: &str, bytes: &[u8]) -> Result<ClassInfo, JarError> {
    let mut reader = Reader::new(entry, bytes);
    let header = ClassHeader::read(&mut reader, entry)?;
    let pool = ConstantPool::read(&mut reader, entry, header.count)?;
    let _access = reader.u2()?;
    let this_class = reader.u2()?;
    let super_class = reader.u2()?;
    let name = pool.name_of(this_class, entry)?;
    let super_name = if super_class == 0 {
        None
    } else {
        Some(pool.name_of(super_class, entry)?)
    };
    let interface_count = reader.u2()?;
    let mut interfaces = Vec::with_capacity(interface_count as usize);
    for _ in 0..interface_count {
        interfaces.push(pool.name_of(reader.u2()?, entry)?);
    }
    Ok(ClassInfo {
        name,
        super_name,
        interfaces,
    })
}

/// class 文件头：魔数、版本与常量池槽数。
struct ClassHeader {
    count: usize,
}

impl ClassHeader {
    fn read(reader: &mut Reader<'_>, entry: &str) -> Result<Self, JarError> {
        if reader.u4()? != 0xCAFE_BABE {
            return Err(JarError::Class(entry.to_owned()));
        }
        let _minor = reader.u2()?;
        let _major = reader.u2()?;
        Ok(Self {
            count: reader.u2()? as usize,
        })
    }
}

/// 常量池：只保留后续要用的 Utf8 文本与 Class 名字槽。
struct ConstantPool {
    utf8: Vec<Option<String>>,
    class_names: Vec<Option<u16>>,
}

impl ConstantPool {
    fn read(reader: &mut Reader<'_>, entry: &str, count: usize) -> Result<Self, JarError> {
        let mut pool = Self {
            utf8: vec![None; count],
            class_names: vec![None; count],
        };
        let mut index = 1_usize;
        while index < count {
            let tag = reader.u1()?;
            let takes_two = pool.consume(reader, entry, tag, index)?;
            index += if takes_two { 2 } else { 1 };
        }
        Ok(pool)
    }

    /// 读一个常量项；返回它是否占两个槽（`Long`/`Double`）。
    fn consume(
        &mut self,
        reader: &mut Reader<'_>,
        entry: &str,
        tag: u8,
        index: usize,
    ) -> Result<bool, JarError> {
        match tag {
            1 => {
                self.utf8[index] = Some(self.read_text(reader, entry)?);
            }
            7 => {
                self.class_names[index] = Some(reader.u2()?);
            }
            3 | 4 => {
                reader.take(4)?;
            }
            8 | 16 | 19 | 20 => {
                reader.u2()?;
            }
            5 | 6 => {
                reader.take(8)?;
                return Ok(true);
            }
            9 | 10 | 11 | 12 | 17 | 18 => {
                reader.u2()?;
                reader.u2()?;
            }
            15 => {
                reader.u1()?;
                reader.u2()?;
            }
            _ => return Err(JarError::Class(entry.to_owned())),
        }
        Ok(false)
    }

    fn read_text(&self, reader: &mut Reader<'_>, entry: &str) -> Result<String, JarError> {
        let len = reader.u2()? as usize;
        let text = std::str::from_utf8(reader.take(len)?)
            .map_err(|_| JarError::Class(entry.to_owned()))?;
        Ok(text.to_owned())
    }

    /// `Class` 槽 → 其名字槽 → 文本。
    fn name_of(&self, class_index: u16, entry: &str) -> Result<String, JarError> {
        let name_index = self
            .class_names
            .get(class_index as usize)
            .and_then(|slot| *slot)
            .ok_or_else(|| JarError::Class(entry.to_owned()))?;
        self.utf8
            .get(name_index as usize)
            .and_then(|slot| slot.clone())
            .ok_or_else(|| JarError::Class(entry.to_owned()))
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use super::*;
    use std::io::Write;
    use zip::ZipWriter;
    use zip::write::SimpleFileOptions;

    /// 构造最小 class：常量池只含 this/super 的 Class + Utf8。
    fn class_bytes(name: &str, super_name: &str, interfaces: &[&str]) -> Vec<u8> {
        let mut pool: Vec<u8> = Vec::new();
        // 每个名字占两槽：Class 与 Utf8。
        let mut entries: Vec<(u16, u16)> = Vec::new();
        let mut next = 1_u16;
        for text in std::iter::once(name)
            .chain(std::iter::once(super_name))
            .chain(interfaces.iter().copied())
        {
            entries.push((next, next + 1));
            next += 2;
            pool.push(7);
            pool.extend_from_slice(&(next - 1).to_be_bytes());
            pool.push(1);
            let bytes = text.as_bytes();
            pool.extend_from_slice(&(bytes.len() as u16).to_be_bytes());
            pool.extend_from_slice(bytes);
        }
        let mut out = Vec::new();
        out.extend_from_slice(&0xCAFE_BABEu32.to_be_bytes());
        out.extend_from_slice(&0_u16.to_be_bytes());
        out.extend_from_slice(&52_u16.to_be_bytes());
        out.extend_from_slice(&next.to_be_bytes());
        out.extend_from_slice(&pool);
        out.extend_from_slice(&0x21_u16.to_be_bytes());
        out.extend_from_slice(&entries[0].0.to_be_bytes());
        out.extend_from_slice(&entries[1].0.to_be_bytes());
        out.extend_from_slice(&(interfaces.len() as u16).to_be_bytes());
        for entry in entries.iter().skip(2) {
            out.extend_from_slice(&entry.0.to_be_bytes());
        }
        out
    }

    fn jar(entries: &[(&str, Vec<u8>)]) -> Vec<u8> {
        let mut writer = ZipWriter::new(std::io::Cursor::new(Vec::new()));
        for (name, bytes) in entries {
            writer
                .start_file(*name, SimpleFileOptions::default())
                .unwrap();
            writer.write_all(bytes).unwrap();
        }
        writer.finish().unwrap().into_inner()
    }

    #[test]
    fn lists_subclasses_of_spider() {
        let bytes = jar(&[
            (
                "com/example/Site.class",
                class_bytes("com/example/Site", SPIDER, &[]),
            ),
            (
                "com/example/Other.class",
                class_bytes("com/example/Other", "java/lang/Object", &[]),
            ),
            (
                "com/example/Impl.class",
                class_bytes(
                    "com/example/Impl",
                    "java/lang/Object",
                    &["com/github/catvod/crawler/Spider"],
                ),
            ),
        ]);
        assert_eq!(
            spider_classes(&bytes).unwrap(),
            vec!["com.example.Impl".to_owned(), "com.example.Site".to_owned()]
        );
    }

    #[test]
    fn resolves_transitive_superclass_inside_jar() {
        let bytes = jar(&[
            (
                "com/example/Base.class",
                class_bytes("com/example/Base", SPIDER, &[]),
            ),
            (
                "com/example/Child.class",
                class_bytes("com/example/Child", "com/example/Base", &[]),
            ),
        ]);
        assert_eq!(
            spider_classes(&bytes).unwrap(),
            vec![
                "com.example.Base".to_owned(),
                "com.example.Child".to_owned()
            ]
        );
    }

    #[test]
    fn rejects_non_zip() {
        assert_eq!(spider_classes(b"not a jar"), Err(JarError::NotZip));
    }
}
