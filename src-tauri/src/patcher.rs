//! Il2CppInterop의 `XrefScanUtilFinder`는 `mov byte ptr [ebp-N]`의 음수 변위를 주소로 읽고
//! `(IntPtr)(long)`으로 바꾼다. 32비트에서는 이 변환이 범위 검사를 해 OverflowException이 난다.
//! 그 호출(5바이트)을 검사 없는 `conv.i` + `nop` 4개로 제자리 치환한다. 64비트 동작은 같다.
//! 결과와 백업 이름은 .NET판(interop-tool-app)과 같아야 한다.

use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use serde::Serialize;

use crate::cli_metadata::{u32_at, Metadata};

/// 정상 `Il2CppInterop.Common.dll`은 수백 KB 수준이므로 과도한 할당(OOM)을 막기 위해 상한을 둔다.
pub(crate) const MAX_DLL_SIZE: u64 = 64 * 1024 * 1024;
static TEMP_SEQ: AtomicU64 = AtomicU64::new(0);

const TARGET_NAMESPACE: &str = "Il2CppInterop.Common.XrefScans";
const TARGET_TYPE: &str = "XrefScanUtilFinder";
/// `static native int (int64)`
const CONVERSION_SIGNATURE: [u8; 4] = [0x00, 0x01, 0x18, 0x0A];
const CALL: u8 = 0x28;
const UNCHECKED_CONVERSION: [u8; 5] = [0xD3, 0, 0, 0, 0];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DllState {
    /// 범위 검사가 있는 변환이 남아 있어 32비트에서 멈출 수 있다.
    Vulnerable,
    Patched,
    /// 고칠 곳이 없다(상류가 고쳤거나 구조가 달라짐).
    NotApplicable,
}

#[derive(Default)]
struct Sites {
    vulnerable: Vec<usize>,
    patched: usize,
}

pub fn backup_path(dll: &Path) -> PathBuf {
    let mut name = dll.as_os_str().to_owned();
    name.push(".orig");
    name.into()
}

pub fn analyze(image: &[u8]) -> Result<DllState, String> {
    let sites = find_sites(image)?;
    Ok(if !sites.vulnerable.is_empty() {
        DllState::Vulnerable
    } else if sites.patched > 0 {
        DllState::Patched
    } else {
        DllState::NotApplicable
    })
}

/// 패치한 사본을 돌려준다. 고칠 곳이 없으면 내용이 같다.
pub fn patch(image: &[u8]) -> Result<Vec<u8>, String> {
    let mut patched = image.to_vec();
    for at in find_sites(image)?.vulnerable {
        patched[at..at + UNCHECKED_CONVERSION.len()].copy_from_slice(&UNCHECKED_CONVERSION);
    }
    Ok(patched)
}

pub fn apply(dll: &Path) -> Result<String, String> {
    let original = read_limited(dll)?;
    match analyze(&original)? {
        // 다시 백업하면 패치된 파일이 원본 백업을 덮어쓴다.
        DllState::Patched => return Ok("이미 패치되어 있어 바꾸지 않았습니다.".into()),
        DllState::NotApplicable => return Err("이 버전의 Il2CppInterop에는 고칠 곳이 없습니다.".into()),
        DllState::Vulnerable => {}
    }

    let patched = patch(&original)?;
    if analyze(&patched)? != DllState::Patched {
        return Err("패치 결과 검증에 실패해 파일을 바꾸지 않았습니다.".into());
    }

    // 지금 파일이 진짜 원본이므로, MelonLoader 업데이트 전에 남은 옛 백업은 덮어쓴다.
    write_atomically(&backup_path(dll), &original)?;
    write_atomically(dll, &patched)?;
    Ok("패치했습니다. 원본은 .orig 파일에 있습니다.".into())
}

pub fn rollback(dll: &Path) -> Result<String, String> {
    let backup = backup_path(dll);
    if !backup.is_file() {
        return Err("원본 백업이 없습니다.".into());
    }
    let original = read_limited(&backup)?;
    if patch(&original)? != read_limited(dll)? {
        return Err("백업이 지금 DLL과 다른 버전이라 되돌리지 않았습니다.".into());
    }
    write_atomically(dll, &original)?;
    fs::remove_file(&backup).map_err(|e| format!("되돌렸지만 백업을 지우지 못했습니다: {e}"))?;
    Ok("원본으로 되돌렸습니다.".into())
}

fn find_sites(image: &[u8]) -> Result<Sites, String> {
    let metadata = Metadata::parse(image)?;
    let mut sites = Sites::default();
    let Some(bodies) = metadata.method_bodies(TARGET_NAMESPACE, TARGET_TYPE)? else {
        return Ok(sites);
    };
    let conversions = metadata.member_refs("System", "IntPtr", "op_Explicit", &CONVERSION_SIGNATURE)?;

    for body in bodies {
        let mut at = body.start;
        while at < body.end {
            let next = at + instruction_length(&image[at..body.end])?;
            if image[at] == CALL && conversions.contains(&u32_at(image, at + 1)?) {
                sites.vulnerable.push(at);
            } else if image[at..body.end].starts_with(&UNCHECKED_CONVERSION) {
                sites.patched += 1;
            }
            at = next;
        }
    }
    Ok(sites)
}

/// IL 명령 하나의 길이(ECMA-335 III). 토큰 바이트를 명령으로 잘못 읽지 않으려면 처음부터 순서대로 걸어야 한다.
fn instruction_length(code: &[u8]) -> Result<usize, String> {
    let unknown = || format!("알 수 없는 IL 명령입니다: {:02X?}", &code[..code.len().min(2)]);
    let length = match code[0] {
        0x00..=0x0D | 0x14..=0x1E | 0x25 | 0x26 | 0x2A | 0x46..=0x6E | 0x76 | 0x7A => 1,
        0x82..=0x8B | 0x8E | 0x90..=0xA2 | 0xB3..=0xBA | 0xC3 | 0xD1..=0xDC | 0xDF | 0xE0 => 1,
        0x0E..=0x13 | 0x1F | 0x2B..=0x37 | 0xDE => 2,
        0x20 | 0x22 | 0x27..=0x29 | 0x38..=0x44 | 0x6F..=0x75 | 0x79 | 0x7B..=0x81 => 5,
        0x8C | 0x8D | 0x8F | 0xA3..=0xA5 | 0xC2 | 0xC6 | 0xD0 | 0xDD => 5,
        0x21 | 0x23 => 9,
        0x45 => (u32_at(code, 1)? as usize).checked_mul(4).and_then(|n| n.checked_add(5)).ok_or_else(unknown)?,
        0xFE => match code.get(1).ok_or_else(unknown)? {
            0x00..=0x05 | 0x0F | 0x11 | 0x13 | 0x14 | 0x17 | 0x18 | 0x1A | 0x1D | 0x1E => 2,
            0x12 | 0x19 => 3,
            0x09..=0x0E => 4,
            0x06 | 0x07 | 0x15 | 0x16 | 0x1C => 6,
            _ => return Err(unknown()),
        },
        _ => return Err(unknown()),
    };
    if length > code.len() { Err(unknown()) } else { Ok(length) }
}

pub(crate) fn read_limited(path: &Path) -> Result<Vec<u8>, String> {
    let file = File::open(path).map_err(|e| format!("읽지 못했습니다: {e}"))?;
    if file.metadata().map_err(|e| format!("읽지 못했습니다: {e}"))?.len() > MAX_DLL_SIZE {
        return Err("파일이 비정상적으로 큽니다.".into());
    }
    let mut bytes = Vec::new();
    file.take(MAX_DLL_SIZE + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("읽지 못했습니다: {e}"))?;
    if bytes.len() as u64 > MAX_DLL_SIZE {
        return Err("파일이 비정상적으로 큽니다.".into());
    }
    Ok(bytes)
}

/// 같은 폴더의 고유한 임시 파일에 다 쓰고 디스크에 반영한 뒤 바꿔치기해, 도중에 끊겨도 반쪽짜리 DLL이 남지 않게 한다.
fn write_atomically(path: &Path, content: &[u8]) -> Result<(), String> {
    let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let mut temp = path.as_os_str().to_owned();
    temp.push(format!(".{}.{seq}.tmp", std::process::id()));
    let temp = PathBuf::from(temp);

    let mut cleared_readonly = false;
    let result = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temp)
        .and_then(|mut file| {
            file.write_all(content)?;
            file.sync_all()
        })
        .and_then(|()| {
            if let Ok(metadata) = fs::metadata(path) {
                let mut permissions = metadata.permissions();
                if permissions.readonly() {
                    #[allow(clippy::permissions_set_readonly_false)] // Windows 전용이라 읽기 전용 속성만 지운다
                    permissions.set_readonly(false);
                    fs::set_permissions(path, permissions)?;
                    cleared_readonly = true;
                }
            }
            fs::rename(&temp, path)
        });
    if result.is_err() {
        let _ = fs::remove_file(&temp);
        if cleared_readonly {
            if let Ok(metadata) = fs::metadata(path) {
                let mut permissions = metadata.permissions();
                permissions.set_readonly(true);
                let _ = fs::set_permissions(path, permissions);
            }
        }
    }
    result.map_err(|e| format!("바꾸지 못했습니다(게임을 끄고 다시 시도): {e}"))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// C#판 테스트의 InteropDllFixture로 만든 어셈블리. 짧은 헤더 메서드에 1곳, 긴 헤더 메서드에 20곳이 있다.
    pub const SAMPLE: &[u8] = include_bytes!("../tests/fixtures/interop_sample.bin");

    /// 고칠 형식이 없는 DLL: 형식 이름 한 글자만 바꾼다.
    fn without_target() -> Vec<u8> {
        let mut image = SAMPLE.to_vec();
        let at = image.windows(TARGET_TYPE.len()).position(|w| w == TARGET_TYPE.as_bytes()).unwrap();
        image[at] = b'Y';
        image
    }

    /// 다른 버전의 DLL: 코드와 무관한 DOS 스텁 한 바이트만 다르다.
    fn other_version() -> Vec<u8> {
        let mut image = SAMPLE.to_vec();
        image[0x50] ^= 1;
        image
    }

    fn dll(content: &[u8]) -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.dll");
        fs::write(&path, content).unwrap();
        (dir, path)
    }

    #[test]
    fn patch_replaces_every_conversion_and_nothing_else() {
        let patched = patch(SAMPLE).unwrap();

        assert_eq!(find_sites(SAMPLE).unwrap().vulnerable.len(), 21);
        assert_eq!(find_sites(&patched).unwrap().patched, 21);
        assert_eq!(analyze(&patched), Ok(DllState::Patched));
        assert_eq!(patched.len(), SAMPLE.len());
        let sites = find_sites(SAMPLE).unwrap().vulnerable;
        assert!(SAMPLE.iter().zip(&patched).enumerate().all(|(i, (a, b))| a == b || sites.iter().any(|&s| (s..s + 5).contains(&i))));
    }

    #[test]
    fn dll_without_the_problem_is_left_alone() {
        let image = without_target();
        assert_eq!(analyze(&image), Ok(DllState::NotApplicable));

        let (_dir, path) = dll(&image);
        assert!(apply(&path).is_err());
        assert_eq!(fs::read(&path).unwrap(), image);
        assert!(!backup_path(&path).exists());
    }

    #[test]
    fn apply_then_rollback_restores_original_even_when_read_only() {
        let (dir, path) = dll(SAMPLE);
        let mut permissions = fs::metadata(&path).unwrap().permissions();
        permissions.set_readonly(true);
        fs::set_permissions(&path, permissions).unwrap();

        apply(&path).unwrap();
        assert_eq!(analyze(&fs::read(&path).unwrap()), Ok(DllState::Patched));
        assert_eq!(fs::read(backup_path(&path)).unwrap(), SAMPLE);

        rollback(&path).unwrap();
        assert_eq!(fs::read(&path).unwrap(), SAMPLE);
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[test]
    fn applying_twice_keeps_the_original_backup() {
        let (_dir, path) = dll(SAMPLE);
        apply(&path).unwrap();
        apply(&path).unwrap();
        assert_eq!(fs::read(backup_path(&path)).unwrap(), SAMPLE);
    }

    #[test]
    fn stale_backup_is_replaced_after_a_loader_update() {
        let (_dir, path) = dll(SAMPLE);
        apply(&path).unwrap();
        fs::write(&path, other_version()).unwrap();

        apply(&path).unwrap();
        assert_eq!(fs::read(backup_path(&path)).unwrap(), other_version());
    }

    #[test]
    fn rollback_refuses_a_backup_of_another_version() {
        let current = patch(&other_version()).unwrap();
        let (_dir, path) = dll(&current);
        fs::write(backup_path(&path), SAMPLE).unwrap();

        assert!(rollback(&path).is_err());
        assert_eq!(fs::read(&path).unwrap(), current);
    }

    #[cfg(windows)]
    #[test]
    fn dll_held_by_the_game_is_left_untouched() {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_SHARE_READ: u32 = 1;
        let (dir, path) = dll(SAMPLE);
        let held = fs::OpenOptions::new().read(true).share_mode(FILE_SHARE_READ).open(&path).unwrap();

        assert!(apply(&path).is_err());
        drop(held);
        assert_eq!(fs::read(&path).unwrap(), SAMPLE);
        assert!(fs::read_dir(dir.path())
            .unwrap()
            .all(|e| !e.unwrap().file_name().to_string_lossy().ends_with(".tmp")));
    }

    #[cfg(windows)]
    #[test]
    fn failed_replace_restores_readonly_flag() {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_SHARE_READ: u32 = 1;
        let (_dir, path) = dll(SAMPLE);
        let mut permissions = fs::metadata(&path).unwrap().permissions();
        permissions.set_readonly(true);
        fs::set_permissions(&path, permissions).unwrap();
        let held = fs::OpenOptions::new().read(true).share_mode(FILE_SHARE_READ).open(&path).unwrap();

        assert!(apply(&path).is_err());
        drop(held);
        assert!(fs::metadata(&path).unwrap().permissions().readonly());
        assert_eq!(fs::read(&path).unwrap(), SAMPLE);
    }

    #[test]
    fn damaged_files_return_errors_instead_of_panicking() {
        for len in 0..SAMPLE.len() {
            let _ = analyze(&SAMPLE[..len]);
        }
        for at in 0..SAMPLE.len() {
            for value in [0x00, 0x7F, 0xFF] {
                let mut image = SAMPLE.to_vec();
                image[at] = value;
                if let Ok(patched) = patch(&image) {
                    assert_eq!(patched.len(), image.len());
                }
            }
        }
    }
}
