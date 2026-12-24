//! 测试共用的 UMP 编码（TV `SabrProtoBuffer` 的线格式）。

fn varint(mut value: u64, out: &mut Vec<u8>) {
    while value >= 0x80 {
        out.push((value as u8) | 0x80);
        value >>= 7;
    }
    out.push(value as u8);
}

pub fn field_varint(out: &mut Vec<u8>, field: u64, value: u64) {
    varint(field << 3, out);
    varint(value, out);
}

/// TV `SabrProtoBuffer.putNumber`：前导位标记总字节数，其余是**小端**高位。
///
/// 因此 UMP 的 part 类型与长度不是标准 protobuf varint：≥128 的值编码不同，
/// 用 LEB128 会让读取端错位。
pub fn number(value: u64, out: &mut Vec<u8>) {
    let value = value as u32;
    let count = if value < (1 << 7) {
        0
    } else if value < (1 << 14) {
        1
    } else if value < (1 << 21) {
        2
    } else if value < (1 << 28) {
        3
    } else {
        4
    };
    let bits = if count == 4 { 0 } else { 7 - count };
    let prefix = match count {
        0 => 0x00,
        1 => 0x80,
        2 => 0xC0,
        3 => 0xE0,
        _ => 0xF0,
    };
    out.push(prefix | ((value & ((1u32 << bits) - 1)) as u8));
    for index in 0..count {
        out.push(((value >> (bits + index * 8)) & 0xFF) as u8);
    }
}

pub fn part(out: &mut Vec<u8>, kind: u64, payload: &[u8]) {
    number(kind, out);
    number(payload.len() as u64, out);
    out.extend_from_slice(payload);
}

/// 一个完整分段：媒体头（20）+ 媒体体（21）+ 分段结束（22）。
pub fn push_segment(out: &mut Vec<u8>, id: u8, itag: i32, init: bool, seq: u32, data: &[u8]) {
    let mut header = Vec::new();
    field_varint(&mut header, 1, u64::from(id));
    field_varint(&mut header, 3, itag as u64);
    if init {
        field_varint(&mut header, 8, 1);
    }
    field_varint(&mut header, 9, u64::from(seq));
    field_varint(&mut header, 14, data.len() as u64);
    part(out, 20, &header);
    let mut media = vec![id];
    media.extend_from_slice(data);
    part(out, 21, &media);
    part(out, 22, &[id]);
}
