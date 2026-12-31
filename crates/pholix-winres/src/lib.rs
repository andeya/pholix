//! Windows `.res` 资源文件生成。
//!
//! `rune-pkg` 的 Windows 打包契约要求 exe 在链接期就内嵌 manifest 与图标
//! （`check_windows_bin` 按字节比对 `packaging/windows/pholix.manifest` 与
//! `pholix.ico` 的载荷）；而 macOS 交叉编译没有 `rc.exe`/`llvm-rc`，`init` 生成的
//! `.rc` 无人编译。本 crate 直接按微软 `.res` 二进制格式写出资源树，`lld-link`
//! 与 MSVC `link.exe` 都接受 `.res` 作为链接输入。
//!
//! 格式依据 LLVM `llvm/lib/Object/WindowsResource.cpp` 的解析器：
//! - 文件头 16 字节固定签名 `WinResMagic`，随后 16 字节空条目，解析器整体跳过 32 字节；
//! - 每条资源：`DataSize(4) HeaderSize(4)=0x20`，Type/Name 各为 `0xffff` 转义 + u16 ID，
//!   `DataVersion(4) MemoryFlags(2)=0x30 LanguageId(2)=0x0409 Version(4) Characteristics(4)`，
//!   然后是数据与 4 字节对齐；
//! - 数字 ID 不是高位置位编码：u16 值 `0xffff` 之后紧跟的 u16 才是 ID，其余值都被解析器
//!   当作 UTF-16 字符串的第一个码元（见 `readStringOrId`）。

/// `.res` 文件起始的 16 字节签名（LLVM `COFF::WinResMagic`）。
const RES_MAGIC: [u8; 16] = [
    0x00, 0x00, 0x00, 0x00, 0x20, 0x00, 0x00, 0x00, 0xff, 0xff, 0x00, 0x00, 0xff, 0xff, 0x00, 0x00,
];

const RT_ICON: u16 = 3;
const RT_GROUP_ICON: u16 = 14;
const RT_MANIFEST: u16 = 24;

/// 一条 ICO 目录项。
struct IconFrame {
    width: u8,
    height: u8,
    planes: u16,
    bit_count: u16,
    size: u32,
    offset: u32,
}

/// 把 manifest 与 ICO 编译为一个 `.res` 文件的字节序列。
///
/// ICO 须为标准格式：`u16 reserved=0, u16 type=1, u16 count`，随后 count 条 16 字节目录项；
/// 图像载荷可以是 PNG 或 DIB，原样嵌入（rune-pkg 按载荷字节比对）。
pub fn generate(manifest: &[u8], icon: &[u8]) -> Result<Vec<u8>, String> {
    let frames = parse_ico(icon)?;
    let mut out = Vec::with_capacity(icon.len() + manifest.len() + 32);
    out.extend_from_slice(&RES_MAGIC);
    // 16 字节空条目：解析器把 magic + 空条目一并跳过（LeadingSize = 32）。
    out.extend_from_slice(&[0; 16]);

    for (i, frame) in frames.iter().enumerate() {
        let start = frame.offset as usize;
        let end = start + frame.size as usize;
        let data = icon.get(start..end).ok_or_else(|| {
            format!(
                "ICO 第 {} 帧越界：offset={start} size={} 文件长度 {}",
                i + 1,
                frame.size,
                icon.len()
            )
        })?;
        write_entry(
            &mut out,
            RT_ICON,
            u16::try_from(i + 1).map_err(|_| "ICO 帧数超过 65535".to_string())?,
            data,
        );
    }

    let group = group_icon(&frames);
    write_entry(&mut out, RT_GROUP_ICON, 1, &group);
    write_entry(&mut out, RT_MANIFEST, 1, manifest);
    Ok(out)
}

/// 解析 ICO 目录，校验头与边界。
fn parse_ico(icon: &[u8]) -> Result<Vec<IconFrame>, String> {
    if icon.len() < 6 || icon[0..4] != [0, 0, 1, 0] {
        return Err(format!("ICO 头无效（长度 {}）", icon.len()));
    }
    let count = u16::from_le_bytes([icon[4], icon[5]]) as usize;
    let entries_end = 6 + count * 16;
    let bytes = icon
        .get(6..entries_end)
        .ok_or_else(|| format!("ICO 目录越界：{count} 帧需要 {entries_end} 字节"))?;
    let mut frames = Vec::with_capacity(count);
    for (i, entry) in bytes.as_chunks::<16>().0.iter().enumerate() {
        let size = u32::from_le_bytes(entry[8..12].try_into().expect("16 字节目录项"));
        let offset = u32::from_le_bytes(entry[12..16].try_into().expect("16 字节目录项"));
        if size == 0
            || offset
                .checked_add(size)
                .is_none_or(|end| end as usize > icon.len())
        {
            return Err(format!(
                "ICO 第 {} 帧越界：offset={offset} size={size} 文件长度 {}",
                i + 1,
                icon.len()
            ));
        }
        frames.push(IconFrame {
            width: entry[0],
            height: entry[1],
            planes: u16::from_le_bytes([entry[4], entry[5]]),
            bit_count: u16::from_le_bytes([entry[6], entry[7]]),
            size,
            offset,
        });
    }
    Ok(frames)
}

/// `GRPICONDIR`：图标组资源，Explorer 用它把 RT_ICON 载荷拼成显示用的图标。
fn group_icon(frames: &[IconFrame]) -> Vec<u8> {
    let mut group = Vec::with_capacity(6 + frames.len() * 14);
    group.extend_from_slice(&0u16.to_le_bytes()); // reserved
    group.extend_from_slice(&1u16.to_le_bytes()); // type: icon
    group.extend_from_slice(&(frames.len() as u16).to_le_bytes());
    for (i, frame) in frames.iter().enumerate() {
        group.push(frame.width);
        group.push(frame.height);
        group.push(0); // color count
        group.push(0); // reserved
        group.extend_from_slice(&frame.planes.to_le_bytes());
        group.extend_from_slice(&frame.bit_count.to_le_bytes());
        group.extend_from_slice(&frame.size.to_le_bytes());
        group.extend_from_slice(
            &u16::try_from(i + 1)
                .expect("帧数已在 generate 校验")
                .to_le_bytes(),
        );
    }
    group
}

/// 写一条资源：32 字节头 + 数据 + 4 字节对齐。
fn write_entry(out: &mut Vec<u8>, typ: u16, name: u16, data: &[u8]) {
    out.extend_from_slice(
        &u32::try_from(data.len())
            .expect("资源不超过 4 GiB")
            .to_le_bytes(),
    );
    out.extend_from_slice(&0x20u32.to_le_bytes()); // HeaderSize
    out.extend_from_slice(&0xffffu16.to_le_bytes());
    out.extend_from_slice(&typ.to_le_bytes());
    out.extend_from_slice(&0xffffu16.to_le_bytes());
    out.extend_from_slice(&name.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes()); // data version
    out.extend_from_slice(&0x30u16.to_le_bytes()); // PURE | MOVEABLE
    out.extend_from_slice(&0x0409u16.to_le_bytes()); // LANG_ENGLISH (1033)
    out.extend_from_slice(&0u32.to_le_bytes()); // version
    out.extend_from_slice(&0u32.to_le_bytes()); // characteristics
    out.extend_from_slice(data);
    while !out.len().is_multiple_of(4) {
        out.push(0);
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use super::*;

    /// 手工拼一个两帧 PNG ico。
    fn sample_ico() -> Vec<u8> {
        let png1 = b"\x89PNG-frame-one-payload";
        let png2 = b"\x89PNG-frame-two-payload";
        let mut ico = Vec::new();
        ico.extend_from_slice(&[0, 0, 1, 0, 2, 0]); // reserved, type=1, count=2 (LE)
        // ICONDIRENTRY ×2：width/height/colorCount/reserved/planes/bitCount/bytesInRes/imageOffset
        ico.extend_from_slice(&[16, 16, 0, 0, 1, 0, 32, 0]);
        ico.extend_from_slice(&(png1.len() as u32).to_le_bytes());
        ico.extend_from_slice(&38u32.to_le_bytes());
        ico.extend_from_slice(&[0, 0, 0, 0, 1, 0, 32, 0]);
        ico.extend_from_slice(&(png2.len() as u32).to_le_bytes());
        ico.extend_from_slice(&(38 + png1.len() as u32).to_le_bytes());
        ico.extend_from_slice(png1);
        ico.extend_from_slice(png2);
        ico
    }

    /// 测试端最小解析器：镜像 LLVM `WindowsResource` 的布局，逐条核对。
    fn parse_entries(res: &[u8]) -> Vec<(u16, u16, Vec<u8>)> {
        assert_eq!(&res[..16], &RES_MAGIC, "文件头必须是 WinResMagic");
        let mut pos = 32; // magic + 空条目
        let mut entries = Vec::new();
        while pos < res.len() {
            let data_size = u32::from_le_bytes(res[pos..pos + 4].try_into().unwrap());
            let header_size = u32::from_le_bytes(res[pos + 4..pos + 8].try_into().unwrap());
            assert_eq!(header_size, 0x20);
            pos += 8;
            let read_id = |pos: &mut usize| -> u16 {
                let flag = u16::from_le_bytes(res[*pos..*pos + 2].try_into().unwrap());
                assert_eq!(flag, 0xffff, "数字 ID 必须用 0xffff 转义");
                *pos += 2;
                let id = u16::from_le_bytes(res[*pos..*pos + 2].try_into().unwrap());
                *pos += 2;
                id
            };
            let typ = read_id(&mut pos);
            let name = read_id(&mut pos);
            pos += 4 + 2 + 2 + 4 + 4; // data version + memory flags + language + version + characteristics
            let data = res[pos..pos + data_size as usize].to_vec();
            pos += data_size as usize;
            while pos % 4 != 0 {
                pos += 1;
            }
            entries.push((typ, name, data));
        }
        entries
    }

    #[test]
    fn magic_and_null_entry_prefix() {
        let res = generate(b"<assembly/>", &sample_ico()).unwrap();
        assert_eq!(&res[..16], &RES_MAGIC);
        assert_eq!(&res[16..32], &[0; 16], "magic 后必须跟 16 字节空条目");
    }

    #[test]
    fn entries_round_trip_manifest_and_icons() {
        let manifest = b"<assembly manifestVersion=\"1.0\"/>";
        let ico = sample_ico();
        let res = generate(manifest, &ico).unwrap();
        let entries = parse_entries(&res);

        assert_eq!(entries.len(), 4, "两帧图标 + 图标组 + manifest");
        assert_eq!(
            entries[0],
            (RT_ICON, 1, b"\x89PNG-frame-one-payload".to_vec())
        );
        assert_eq!(
            entries[1],
            (RT_ICON, 2, b"\x89PNG-frame-two-payload".to_vec())
        );
        assert_eq!(entries[2].0, RT_GROUP_ICON);
        assert_eq!(entries[3], (RT_MANIFEST, 1, manifest.to_vec()));

        // 图标组：reserved=0, type=1, count=2, 两条 14 字节目录项指向 RT_ICON id 1/2。
        let group = &entries[2].2;
        assert_eq!(&group[0..2], &[0, 0]);
        assert_eq!(&group[2..4], &[1, 0]);
        assert_eq!(&group[4..6], &[2, 0]);
        assert_eq!(
            u16::from_le_bytes([group[18], group[19]]),
            1,
            "第一条指向 RT_ICON 1"
        );
        assert_eq!(
            u16::from_le_bytes([group[32], group[33]]),
            2,
            "第二条指向 RT_ICON 2"
        );
    }

    #[test]
    fn rejects_truncated_ico_and_bad_frames() {
        assert!(
            generate(b"x", &[0, 0, 1, 0, 0, 2]).is_err(),
            "目录越界必须报错"
        );
        let mut bad = sample_ico();
        bad[21] = 0xFF; // 第一帧 offset 最高字节改到文件外
        assert!(generate(b"x", &bad).is_err());
    }

    #[test]
    fn odd_sized_data_still_parses() {
        // manifest 与第二帧 PNG 都不是 4 的倍数；解析器逐条走到 EOF 即证明对齐正确。
        let manifest = b"abc";
        let ico = sample_ico();
        let res = generate(manifest, &ico).unwrap();
        let entries = parse_entries(&res);
        assert_eq!(entries.len(), 4);
        assert_eq!(entries[3].2, manifest);
    }
}
