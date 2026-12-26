use std::path::Path;

/// 정상 PE 버전 리소스는 수 KB 수준이므로 손상된 파일의 과도한 할당(OOM)을 막기 위해 상한을 둔다.
#[cfg(windows)]
const MAX_VERSION_INFO_SIZE: u32 = 4 * 1024 * 1024;

/// 파일 속성의 제품 버전. 커밋 해시(`+` 뒤)는 뗀다.
#[cfg(windows)]
pub fn product_version(path: &Path) -> Option<String> {
    use std::os::windows::ffi::OsStrExt;
    use std::ptr;
    use windows_sys::Win32::Storage::FileSystem::{GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW};

    let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    // SAFETY: wide는 널로 끝나고, block은 API가 알려 준 크기만큼(상한 이내로) 잡아 그 크기를 그대로 넘긴다.
    let block = unsafe {
        let size = GetFileVersionInfoSizeW(wide.as_ptr(), ptr::null_mut());
        if size == 0 || size > MAX_VERSION_INFO_SIZE {
            return None;
        }
        let mut block = vec![0u8; size as usize];
        if GetFileVersionInfoW(wide.as_ptr(), 0, size, block.as_mut_ptr().cast()) == 0 {
            return None;
        }
        block
    };

    // 돌려받는 포인터는 block 안을 가리키므로 block 범위 안인지 확인한 뒤 이 함수 안에서 복사해 쓴다.
    let query = |key: &str, unit: usize| -> Option<Vec<u16>> {
        let key: Vec<u16> = key.encode_utf16().chain([0]).collect();
        let (mut value, mut len) = (ptr::null_mut(), 0u32);
        // SAFETY: 성공하면 value와 len 단위가 block 버퍼 안에 있는지 주소 범위로 검증한 뒤 복사한다.
        unsafe {
            if VerQueryValueW(block.as_ptr().cast(), key.as_ptr(), &mut value, &mut len) == 0 || value.is_null() {
                return None;
            }
            let base = block.as_ptr() as usize;
            let end = base.checked_add(block.len())?;
            let ptr_addr = value as usize;
            let count = len as usize / unit;
            let byte_len = count.checked_mul(std::mem::size_of::<u16>())?;
            if ptr_addr < base || ptr_addr.checked_add(byte_len)? > end {
                return None;
            }
            Some((0..count).map(|i| ptr::read_unaligned(value.cast::<u16>().add(i))).collect())
        }
    };

    let translation = query(r"\VarFileInfo\Translation", 2)
        .filter(|t| t.len() >= 2)
        .map(|t| format!("{:04x}{:04x}", t[0], t[1]));
    translation
        .into_iter()
        .chain(["040904b0".to_owned()])
        .find_map(|language| query(&format!(r"\StringFileInfo\{language}\ProductVersion"), 1))
        .map(|text| String::from_utf16_lossy(&text))
        .map(|text| text.trim_end_matches('\0').split('+').next().unwrap_or_default().trim().to_owned())
        .filter(|text| !text.is_empty())
}

#[cfg(not(windows))]
pub fn product_version(_: &Path) -> Option<String> {
    None
}
