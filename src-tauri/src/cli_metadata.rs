//! 관리 DLL에서 형식 하나의 메서드 본문과 MemberRef를 찾는 데 필요한 만큼의 ECMA-335 판독기.
//! 손상된 파일에서도 패닉하지 않도록 모든 읽기는 범위를 확인한다.

use std::ops::Range;

const TYPE_REF: usize = 0x01;
const TYPE_DEF: usize = 0x02;
const FIELD_PTR: usize = 0x03;
const FIELD: usize = 0x04;
const METHOD_PTR: usize = 0x05;
const METHOD_DEF: usize = 0x06;
const PARAM_PTR: usize = 0x07;
const PARAM: usize = 0x08;
const INTERFACE_IMPL: usize = 0x09;
const MEMBER_REF: usize = 0x0A;
const MODULE_REF: usize = 0x1A;
const TYPE_SPEC: usize = 0x1B;
const ASSEMBLY_REF: usize = 0x23;

type Result<T> = std::result::Result<T, String>;

pub struct Metadata<'a> {
    image: &'a [u8],
    sections: Vec<Section>,
    strings: Range<usize>,
    blobs: Range<usize>,
    rows: [usize; 64],
    /// 테이블별 (시작 오프셋, 행 크기). MemberRef(0x0A)까지만 채운다.
    tables: [(usize, usize); MEMBER_REF + 1],
    string_size: usize,
    blob_size: usize,
}

struct Section {
    virtual_address: usize,
    raw_size: usize,
    raw_offset: usize,
}

impl<'a> Metadata<'a> {
    pub fn parse(image: &'a [u8]) -> Result<Self> {
        let pe = u32_at(image, 0x3C)? as usize;
        if slice(image, pe, 4)? != b"PE\0\0" {
            return Err("PE 파일이 아닙니다".into());
        }
        let section_count = u16_at(image, add(pe, 6)?)? as usize;
        let optional = add(pe, 24)?;
        let optional_size = u16_at(image, add(pe, 20)?)? as usize;
        // CLI 헤더는 데이터 디렉터리 14번. PE32와 PE32+는 디렉터리 시작 위치가 다르다.
        let dir_offset = if u16_at(image, optional)? == 0x20B { 112 } else { 96 };
        let directories = add(optional, dir_offset)?;

        let sections_start = add(optional, optional_size)?;
        let sections_bytes = section_count.checked_mul(40).ok_or("섹션 테이블이 너무 큽니다")?;
        slice(image, sections_start, sections_bytes)?;
        let sections = (0..section_count)
            .map(|i| {
                let s = sections_start + i * 40;
                Ok(Section {
                    virtual_address: u32_at(image, s + 12)? as usize,
                    raw_size: u32_at(image, s + 16)? as usize,
                    raw_offset: u32_at(image, s + 20)? as usize,
                })
            })
            .collect::<Result<Vec<_>>>()?;

        let cli = offset_in(&sections, u32_at(image, add(directories, 14 * 8)?)? as usize)?;
        let root = offset_in(&sections, u32_at(image, add(cli, 8)?)? as usize)?;
        if u32_at(image, root)? != 0x424A_5342 {
            return Err(".NET 메타데이터가 없습니다".into());
        }

        let version_len = u32_at(image, add(root, 12)?)? as usize;
        let mut at = add(add(root, 16)?, version_len)?;
        let stream_count = u16_at(image, add(at, 2)?)?;
        at = add(at, 4)?;
        let (mut tables_at, mut strings, mut blobs) = (None, 0..0, 0..0);
        for _ in 0..stream_count {
            let offset = u32_at(image, at)? as usize;
            let size = u32_at(image, add(at, 4)?)? as usize;
            let start = add(root, offset)?;
            let end = add(start, size)?;
            if end > image.len() {
                return Err("메타데이터 스트림이 파일 범위를 벗어났습니다".into());
            }
            let name = c_string(image, add(at, 8)?)?;
            match name {
                b"#~" => tables_at = Some(start),
                b"#Strings" => strings = start..end,
                b"#Blob" => blobs = start..end,
                _ => {}
            }
            // 널을 포함해 4바이트로 맞춘다.
            let padded_name = add(name.len(), 4)? / 4 * 4;
            at = add(add(at, 8)?, padded_name)?;
        }

        let header = tables_at.ok_or("메타데이터 테이블이 없습니다")?;
        let heap_sizes = byte_at(image, add(header, 6)?)?;
        let valid =
            u64::from(u32_at(image, add(header, 8)?)?) | u64::from(u32_at(image, add(header, 12)?)?) << 32;
        let mut rows = [0usize; 64];
        let mut cursor = add(header, 24)?;
        for (table, count) in rows.iter_mut().enumerate() {
            if valid >> table & 1 == 1 {
                *count = u32_at(image, cursor)? as usize;
                cursor = add(cursor, 4)?;
            }
        }

        let heap = |bit: u8| if heap_sizes & bit != 0 { 4 } else { 2 };
        let (string, guid, blob) = (heap(1), heap(2), heap(4));
        let index = |table: usize| if rows[table] < 0x1_0000 { 2 } else { 4 };
        let coded = |targets: &[usize], tag_bits: u32| {
            let largest = targets.iter().map(|&t| rows[t]).max().unwrap_or(0);
            if largest < 1 << (16 - tag_bits) { 2 } else { 4 }
        };
        let type_def_or_ref = coded(&[TYPE_DEF, TYPE_REF, TYPE_SPEC], 2);
        let row_sizes: [usize; MEMBER_REF + 1] = [
            2 + string + guid * 3,
            coded(&[0, MODULE_REF, ASSEMBLY_REF, TYPE_REF], 2) + string * 2,
            4 + string * 2 + type_def_or_ref + index(FIELD) + index(METHOD_DEF),
            index(FIELD),
            2 + string + blob,
            index(METHOD_DEF),
            8 + string + blob + index(PARAM),
            index(PARAM),
            4 + string,
            index(TYPE_DEF) + type_def_or_ref,
            coded(&[TYPE_DEF, TYPE_REF, MODULE_REF, METHOD_DEF, TYPE_SPEC], 3) + string + blob,
        ];
        debug_assert_eq!([FIELD_PTR, METHOD_PTR, PARAM_PTR, INTERFACE_IMPL], [3, 5, 7, 9]);

        let mut tables = [(0, 0); MEMBER_REF + 1];
        for (table, size) in row_sizes.into_iter().enumerate() {
            tables[table] = (cursor, size);
            cursor = rows[table].checked_mul(size).and_then(|n| n.checked_add(cursor)).ok_or("테이블이 너무 큽니다")?;
        }

        Ok(Self { image, sections, strings, blobs, rows, tables, string_size: string, blob_size: blob })
    }

    /// 형식에 속한 메서드들의 IL 코드 범위(파일 오프셋). 형식이 없으면 `None`.
    pub fn method_bodies(&self, namespace: &str, name: &str) -> Result<Option<Vec<Range<usize>>>> {
        for row in 0..self.rows[TYPE_DEF] {
            let at = self.row(TYPE_DEF, row)?;
            if self.string(at + 4)? != name.as_bytes()
                || self.string(at + 4 + self.string_size)? != namespace.as_bytes()
            {
                continue;
            }

            let first = self.first_method(row)?;
            let end = if row + 1 < self.rows[TYPE_DEF] {
                self.first_method(row + 1)?
            } else {
                self.rows[METHOD_DEF]
            };
            let mut bodies = Vec::new();
            for method in first..end {
                let rva = u32_at(self.image, self.row(METHOD_DEF, method)?)? as usize;
                if rva != 0 {
                    bodies.push(self.code_range(rva)?);
                }
            }
            return Ok(Some(bodies));
        }
        Ok(None)
    }

    /// 조건에 맞는 MemberRef들의 메타데이터 토큰.
    pub fn member_refs(&self, namespace: &str, type_name: &str, member: &str, signature: &[u8]) -> Result<Vec<u32>> {
        let mut tokens = Vec::new();
        let parent_size = self.tables[MEMBER_REF].1 - self.string_size - self.blob_size;
        for row in 0..self.rows[MEMBER_REF] {
            let at = self.row(MEMBER_REF, row)?;
            let parent = self.index_at(at, parent_size)?;
            const TYPE_REF_TAG: usize = 1;
            if parent & 7 != TYPE_REF_TAG
                || self.string(at + parent_size)? != member.as_bytes()
                || self.blob(at + parent_size + self.string_size)? != signature
            {
                continue;
            }

            let owner_row = (parent >> 3).checked_sub(1).ok_or("잘못된 MemberRef")?;
            let owner = self.row(TYPE_REF, owner_row)? + self.tables[TYPE_REF].1 - self.string_size * 2;
            if self.string(owner)? == type_name.as_bytes()
                && self.string(owner + self.string_size)? == namespace.as_bytes()
            {
                tokens.push((MEMBER_REF as u32) << 24 | (row as u32 + 1));
            }
        }
        Ok(tokens)
    }

    fn first_method(&self, type_row: usize) -> Result<usize> {
        let size = if self.rows[METHOD_DEF] < 0x1_0000 { 2 } else { 4 };
        let end = self.row(TYPE_DEF, type_row)? + self.tables[TYPE_DEF].1;
        self.index_at(end - size, size)?.checked_sub(1).ok_or_else(|| "잘못된 메서드 목록".into())
    }

    fn code_range(&self, rva: usize) -> Result<Range<usize>> {
        let at = offset_in(&self.sections, rva)?;
        let first = byte_at(self.image, at)?;
        let (start, size) = match first & 3 {
            2 => (add(at, 1)?, (first >> 2) as usize),
            3 => {
                let header = (byte_at(self.image, add(at, 1)?)? >> 4) as usize * 4;
                if header < 12 {
                    return Err("잘못된 메서드 헤더입니다".into());
                }
                (add(at, header)?, u32_at(self.image, add(at, 4)?)? as usize)
            }
            _ => return Err("잘못된 메서드 헤더입니다".into()),
        };
        slice(self.image, start, size)?;
        Ok(start..start + size)
    }

    fn row(&self, table: usize, row: usize) -> Result<usize> {
        if row >= self.rows[table] {
            return Err("테이블 범위를 벗어났습니다".into());
        }
        let (start, size) = self.tables[table];
        Ok(start + row * size)
    }

    fn index_at(&self, at: usize, size: usize) -> Result<usize> {
        if size == 2 { u16_at(self.image, at).map(usize::from) } else { u32_at(self.image, at).map(|v| v as usize) }
    }

    fn string(&self, at: usize) -> Result<&'a [u8]> {
        let index = self.index_at(at, self.string_size)?;
        let stream = self.image.get(self.strings.clone()).ok_or("파일이 잘렸거나 손상됐습니다")?;
        c_string(stream, index)
    }

    fn blob(&self, at: usize) -> Result<&'a [u8]> {
        let index = self.index_at(at, self.blob_size)?;
        let stream = self.image.get(self.blobs.clone()).ok_or("파일이 잘렸거나 손상됐습니다")?;
        let first = byte_at(stream, index)? as usize;
        // 찾는 시그니처는 몇 바이트뿐이라 1바이트 길이만 읽는다. 더 긴 것은 같을 수 없다.
        if first & 0x80 != 0 {
            Ok(&[])
        } else {
            slice(stream, add(index, 1)?, first)
        }
    }
}

fn add(a: usize, b: usize) -> Result<usize> {
    a.checked_add(b).ok_or_else(|| "파일이 잘렸거나 손상됐습니다".into())
}

fn offset_in(sections: &[Section], rva: usize) -> Result<usize> {
    sections
        .iter()
        .find(|s| rva >= s.virtual_address && rva - s.virtual_address < s.raw_size)
        .map(|s| add(s.raw_offset, rva - s.virtual_address))
        .transpose()?
        .ok_or_else(|| format!("RVA 0x{rva:X}가 속한 섹션이 없습니다"))
}

fn slice(data: &[u8], at: usize, len: usize) -> Result<&[u8]> {
    at.checked_add(len).and_then(|end| data.get(at..end)).ok_or_else(|| "파일이 잘렸거나 손상됐습니다".into())
}

fn byte_at(data: &[u8], at: usize) -> Result<u8> {
    slice(data, at, 1).map(|b| b[0])
}

fn u16_at(data: &[u8], at: usize) -> Result<u16> {
    slice(data, at, 2).map(|b| u16::from_le_bytes([b[0], b[1]]))
}

pub fn u32_at(data: &[u8], at: usize) -> Result<u32> {
    slice(data, at, 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

fn c_string(data: &[u8], at: usize) -> Result<&[u8]> {
    let rest = data.get(at..).ok_or("파일이 잘렸거나 손상됐습니다")?;
    let len = rest.iter().position(|&b| b == 0).ok_or("끝나지 않은 문자열입니다")?;
    Ok(&rest[..len])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::patcher::tests::SAMPLE;

    #[test]
    fn inflated_section_count_is_rejected_before_allocating() {
        let mut image = SAMPLE.to_vec();
        let pe = u32_at(&image, 0x3C).unwrap() as usize;
        image[pe + 6..pe + 8].copy_from_slice(&u16::MAX.to_le_bytes());
        assert!(Metadata::parse(&image).is_err());
    }

    #[test]
    fn offset_in_rejects_overflowing_raw_offset() {
        let sections = [Section {
            virtual_address: 0x1000,
            raw_size: 0x2000,
            raw_offset: usize::MAX - 4,
        }];
        assert!(offset_in(&sections, 0x1010).is_err());
    }
}
