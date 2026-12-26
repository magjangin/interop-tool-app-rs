use std::fs::{self, File};
use std::io::{self, BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::{absolute, Component, Path, PathBuf, Prefix};
use std::sync::atomic::{AtomicUsize, Ordering};

use rayon::prelude::*;

use crate::models::{GameReport, GameStatus, GenerationLog, ScanProgress};
use crate::patcher::{self, DllState};
use crate::version_info::product_version;

const INTEROP_DLL: &str = "Il2CppInterop.Common.dll";
const MACHINE_I386: u16 = 0x14C;
const PROGRESS_STEP: usize = 20;
const MAX_LOG_BYTES: u64 = 32 * 1024 * 1024;
const MAX_LOG_LINE_BYTES: u64 = 128 * 1024;

/// Windows 예약 장치명(`CON`, `PRN`, `AUX`, `NUL`, `CONIN$`, `CONOUT$`, `COM1..9`, `LPT1..9`) 및 `\\.\` 장치 경로를 걸러낸다.
pub fn has_reserved_windows_name(path: &Path) -> bool {
    path.components().any(|component| match component {
        Component::Prefix(prefix) => matches!(prefix.kind(), Prefix::DeviceNS(_)),
        Component::Normal(segment) => {
            let name = segment.to_string_lossy();
            let base = name.split('.').next().unwrap_or("").trim_end_matches(' ');
            let upper = base.to_ascii_uppercase();
            matches!(upper.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$")
                || matches!(
                    upper.as_bytes(),
                    [b'C', b'O', b'M', b'1'..=b'9'] | [b'L', b'P', b'T', b'1'..=b'9']
                )
        }
        _ => false,
    })
}

pub fn log_path(game_dir: &Path) -> PathBuf {
    game_dir.join("MelonLoader").join("Latest.log")
}

/// IL2CPP 게임이 아니면 `None`.
pub fn scan_game(game_dir: &Path) -> Result<Option<GameReport>, String> {
    if has_reserved_windows_name(game_dir) {
        return Err("허용되지 않는 Windows 예약 장치명이 포함된 경로입니다.".into());
    }
    let game_dir = normalize(game_dir).map_err(text)?;
    let game_assembly = game_dir.join("GameAssembly.dll");
    if !game_assembly.is_file() {
        return Ok(None);
    }
    let Some(machine) = read_machine(&game_assembly).map_err(text)? else {
        return Ok(None);
    };

    let is_32bit = machine == MACHINE_I386;
    let log = log_path(&game_dir);
    let mut report = GameReport {
        name: game_dir.file_name().unwrap_or_default().to_string_lossy().into_owned(),
        game_dir: game_dir.to_string_lossy().into_owned(),
        is_32bit,
        has_loader: false,
        loader_version: None,
        interop_version: None,
        status: if is_32bit { GameStatus::NoLoader } else { GameStatus::NotAffected },
        can_patch: false,
        can_rollback: false,
        has_log: log.is_file(),
    };

    let Some(dll) = find_interop_dll(&game_dir) else {
        return Ok(Some(report));
    };
    report.has_loader = true;
    report.loader_version = product_version(&dll.with_file_name("MelonLoader.dll"));
    report.interop_version = product_version(&dll);
    if !is_32bit {
        return Ok(Some(report));
    }

    let state = patcher::analyze(&patcher::read_limited(&dll)?)?;
    let has_assemblies = game_dir.join(r"MelonLoader\Il2CppAssemblies\Assembly-CSharp.dll").is_file();
    report.status = status_of(state, read_generation_log(&log).map_err(text)?, is_newer(&log, &dll), has_assemblies);
    report.can_patch = state == DllState::Vulnerable;
    report.can_rollback = state == DllState::Patched && patcher::backup_path(&dll).is_file();
    Ok(Some(report))
}

/// 게임 폴더의 `Il2CppInterop.Common.dll`. MelonLoader가 없으면 `None`.
pub fn find_interop_dll(game_dir: &Path) -> Option<PathBuf> {
    subdirectories(&game_dir.join("MelonLoader"))
        .ok()?
        .into_iter()
        .filter(|dir| dir.file_name().is_some_and(|n| n.to_string_lossy().to_lowercase().starts_with("net")))
        .map(|dir| dir.join(INTEROP_DLL))
        .find(|dll| dll.is_file())
}

/// `is_cancelled`가 참이 되면 `None`을 돌려준다.
pub fn scan_all(
    game_dirs: &[PathBuf],
    is_cancelled: impl Fn() -> bool + Sync,
    on_progress: impl Fn(ScanProgress) + Sync,
) -> Option<Vec<GameReport>> {
    let total = game_dirs.len();
    let done = AtomicUsize::new(0);
    let scanned: Option<Vec<_>> = game_dirs
        .par_iter()
        .map(|dir| {
            if is_cancelled() {
                return None;
            }
            // 깨지거나 잠긴 게임 하나 때문에 전체 검사를 멈추지 않는다.
            let report = scan_game(dir).unwrap_or_else(|error| {
                eprintln!("{}: {error}", dir.display());
                None
            });
            let done = done.fetch_add(1, Ordering::Relaxed) + 1;
            if done.is_multiple_of(PROGRESS_STEP) || done == total {
                on_progress(ScanProgress { done, total });
            }
            Some(report)
        })
        .collect();

    let mut reports: Vec<_> = scanned?.into_iter().flatten().collect();
    reports.sort_by_cached_key(|r| (r.status, r.name.to_lowercase()));
    Some(reports)
}

/// 비어 있으면 모든 Steam 라이브러리. 게임 폴더, common, steamapps, Steam 폴더를 모두 받는다.
pub fn resolve_game_dirs(input: &str) -> io::Result<Vec<PathBuf>> {
    let input = input.trim().trim_matches('"');
    if input.is_empty() {
        let mut dirs = Vec::new();
        for library in discover_steam_libraries() {
            let common = library.join(r"steamapps\common");
            if common.is_dir() {
                dirs.extend(subdirectories(&common)?);
            }
        }
        return Ok(dirs);
    }

    let input_path = Path::new(input);
    if has_reserved_windows_name(input_path) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "허용되지 않는 Windows 예약 장치명이 포함된 경로입니다.",
        ));
    }
    let root = normalize(input_path)?;
    if !root.is_dir() {
        return Ok(Vec::new());
    }
    if root.join("GameAssembly.dll").is_file() {
        return Ok(vec![root]);
    }
    let common = [r"steamapps\common", "common"].map(|relative| root.join(relative)).into_iter().find(|dir| dir.is_dir());
    subdirectories(&common.unwrap_or(root))
}

pub fn parse_library_folders(vdf: &str) -> Vec<PathBuf> {
    let values = vdf.split("\"path\"").skip(1).filter_map(|rest| rest.split('"').nth(1));
    values.map(|path| path.replace(r"\\", r"\").into()).collect()
}

pub fn read_generation_log(path: &Path) -> io::Result<GenerationLog> {
    // 게임이 실행 중이어도 읽힌다: Rust는 Windows에서 파일을 읽기·쓰기·삭제 공유로 연다.
    let mut reader = match File::open(path) {
        Ok(file) => BufReader::new(file),
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(GenerationLog::None),
        Err(error) => return Err(error),
    };

    let (mut failed, mut overflow) = (false, false);
    let mut bytes = Vec::new();
    let mut total_read = 0u64;
    while total_read < MAX_LOG_BYTES {
        bytes.clear();
        let read = reader.by_ref().take(MAX_LOG_LINE_BYTES).read_until(b'\n', &mut bytes)?;
        if read == 0 {
            break;
        }
        total_read = total_read.saturating_add(read as u64);
        let line = String::from_utf8_lossy(&bytes);
        if line.contains("Assembly Generation Successful!") || line.contains("No Generation Needed") {
            return Ok(GenerationLog::Success);
        }
        if line.contains("Error Generating Interop Assemblies!") {
            failed = true;
        } else if failed && line.contains("OverflowException") {
            overflow = true;
        } else if overflow && line.contains("XrefScanUtilFinder") {
            return Ok(GenerationLog::Overflow);
        } else if line.contains("Loading Mods...") {
            break; // 생성 단계가 끝났다
        }
    }
    Ok(if failed { GenerationLog::OtherError } else { GenerationLog::None })
}

fn status_of(state: DllState, log: GenerationLog, log_is_newer: bool, has_assemblies: bool) -> GameStatus {
    // 패치 전에 남은 로그의 오류로 "여전히 실패"라고 하지 않는다.
    let failed = log_is_newer && matches!(log, GenerationLog::Overflow | GenerationLog::OtherError);
    match state {
        DllState::Vulnerable if log == GenerationLog::Overflow => GameStatus::OverflowConfirmed,
        DllState::Vulnerable => GameStatus::NeedsPatch,
        DllState::NotApplicable if failed => GameStatus::OtherError,
        DllState::NotApplicable => GameStatus::NotApplicable,
        DllState::Patched if failed => GameStatus::PatchedButFailed,
        DllState::Patched if has_assemblies => GameStatus::PatchedReady,
        DllState::Patched => GameStatus::PatchedPending,
    }
}

/// COFF 헤더의 Machine 값. PE 파일이 아니면 `None`.
fn read_machine(path: &Path) -> io::Result<Option<u16>> {
    let mut file = File::open(path)?;
    let mut read = || -> io::Result<Option<u16>> {
        let mut dos = [0u8; 0x40];
        file.read_exact(&mut dos)?;
        if !dos.starts_with(b"MZ") {
            return Ok(None);
        }
        let pe = u32::from_le_bytes([dos[0x3C], dos[0x3D], dos[0x3E], dos[0x3F]]);
        let mut coff = [0u8; 6];
        file.seek(SeekFrom::Start(pe.into()))?;
        file.read_exact(&mut coff)?;
        Ok(coff.starts_with(b"PE\0\0").then(|| u16::from_le_bytes([coff[4], coff[5]])))
    };
    match read() {
        Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => Ok(None),
        result => result,
    }
}

fn is_newer(path: &Path, than: &Path) -> bool {
    let modified = |p: &Path| fs::metadata(p).and_then(|m| m.modified()).ok();
    matches!((modified(path), modified(than)), (Some(a), Some(b)) if a > b)
}

fn subdirectories(dir: &Path) -> io::Result<Vec<PathBuf>> {
    let mut dirs = Vec::new();
    for entry in fs::read_dir(dir)? {
        let Ok(entry) = entry else { continue };
        // 다른 드라이브로 옮긴 게임은 정션일 수 있어 링크도 따라가 본다.
        if entry.file_type().is_ok_and(|t| t.is_dir()) || entry.path().is_dir() {
            dirs.push(entry.path());
        }
    }
    Ok(dirs)
}

/// 절대 경로로 바꾸고 끝의 구분자를 뗀다.
fn normalize(path: &Path) -> io::Result<PathBuf> {
    Ok(absolute(path)?.components().collect())
}

fn discover_steam_libraries() -> Vec<PathBuf> {
    let Some(steam) = steam_path() else {
        return Vec::new();
    };
    let vdf = fs::read_to_string(steam.join(r"steamapps\libraryfolders.vdf")).unwrap_or_default();
    let mut libraries: Vec<PathBuf> = Vec::new();
    for library in parse_library_folders(&vdf).into_iter().chain([steam]) {
        let Ok(library) = normalize(&library) else { continue };
        let same = |known: &PathBuf| known.to_string_lossy().to_lowercase() == library.to_string_lossy().to_lowercase();
        if !libraries.iter().any(same) {
            libraries.push(library);
        }
    }
    libraries
}

#[cfg(windows)]
fn steam_path() -> Option<PathBuf> {
    use winreg::{enums::HKEY_CURRENT_USER, RegKey};
    let key = RegKey::predef(HKEY_CURRENT_USER).open_subkey(r"Software\Valve\Steam").ok()?;
    key.get_value::<String, _>("SteamPath").ok().map(PathBuf::from)
}

#[cfg(not(windows))]
fn steam_path() -> Option<PathBuf> {
    None
}

fn text(error: io::Error) -> String {
    error.to_string()
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, SystemTime};

    use super::*;
    use crate::patcher::tests::SAMPLE;

    const OVERFLOW_LOG: &str = "\
[22:16:54.341] [ERROR] [Il2CppAssemblyGenerator] Error Generating Interop Assemblies!
System.AggregateException: One or more errors occurred. (Arithmetic operation resulted in an overflow.)
 ---> System.OverflowException: Arithmetic operation resulted in an overflow.
   at Il2CppInterop.Common.XrefScans.XrefScanUtilFinder.FindByteWriteTargetRightAfterCallTo(IntPtr codeStart, IntPtr callTarget)
";
    const OTHER_ERROR_LOG: &str = "\
[ERROR] [Il2CppAssemblyGenerator] Error Generating Interop Assemblies!
System.IO.IOException: disk full
[22:22:11.987] Loading Mods...
";

    struct Library(tempfile::TempDir);

    impl Library {
        fn new() -> Self {
            Self(tempfile::tempdir().unwrap())
        }

        fn path(&self, relative: &str) -> PathBuf {
            self.0.path().join(relative)
        }

        fn write(&self, relative: &str, content: impl AsRef<[u8]>) -> PathBuf {
            let path = self.path(relative);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, content).unwrap();
            path
        }

        fn game(&self, name: &str, machine: u16, loader: bool) -> PathBuf {
            // 비트 수만 읽으므로 작은 관리 DLL의 COFF Machine 값만 바꿔 쓴다.
            let mut pe = SAMPLE.to_vec();
            let coff = u32::from_le_bytes(pe[0x3C..0x40].try_into().unwrap()) as usize + 4;
            pe[coff..coff + 2].copy_from_slice(&machine.to_le_bytes());
            self.write(&format!(r"{name}\GameAssembly.dll"), pe);
            if loader {
                self.write(&format!(r"{name}\MelonLoader\net6\{INTEROP_DLL}"), SAMPLE);
            }
            self.path(name)
        }
    }

    fn status(game: &Path) -> GameStatus {
        scan_game(game).unwrap().unwrap().status
    }

    fn set_modified(path: &Path, time: SystemTime) {
        File::options().write(true).open(path).unwrap().set_modified(time).unwrap();
    }

    #[test]
    fn folders_that_are_not_il2cpp_are_ignored() {
        let library = Library::new();
        library.write(r"Mono\Game_Data\Managed\Assembly-CSharp.dll", "x");
        library.write(r"Broken\GameAssembly.dll", "not a pe file");

        assert!(scan_game(&library.path("Mono")).unwrap().is_none());
        assert!(scan_game(&library.path("Broken")).unwrap().is_none());
    }

    #[test]
    fn only_32bit_games_with_a_loader_can_be_patched() {
        let library = Library::new();
        let x64 = scan_game(&library.game("X64", 0x8664, true)).unwrap().unwrap();
        let bare = scan_game(&library.game("Bare", MACHINE_I386, false)).unwrap().unwrap();
        let x86 = scan_game(&library.game("X86", MACHINE_I386, true)).unwrap().unwrap();

        assert_eq!((x64.status, x64.can_patch), (GameStatus::NotAffected, false));
        assert_eq!((bare.status, bare.can_patch), (GameStatus::NoLoader, false));
        assert_eq!((x86.status, x86.can_patch), (GameStatus::NeedsPatch, true));
    }

    #[test]
    fn status_follows_patch_and_generation_through_the_whole_cycle() {
        let library = Library::new();
        let game = library.game("Game", MACHINE_I386, true);
        let log = library.write(r"Game\MelonLoader\Latest.log", OVERFLOW_LOG);
        let (before, after) = (SystemTime::now() - Duration::from_secs(300), SystemTime::now() + Duration::from_secs(300));
        assert_eq!(status(&game), GameStatus::OverflowConfirmed);

        // 패치 전에 남은 오류 로그는 새 실패가 아니다.
        patcher::apply(&find_interop_dll(&game).unwrap()).unwrap();
        set_modified(&log, before);
        assert_eq!(status(&game), GameStatus::PatchedPending);

        // 패치 뒤에 새로 난 오류는 알려야 한다.
        fs::write(&log, OTHER_ERROR_LOG).unwrap();
        set_modified(&log, after);
        assert_eq!(status(&game), GameStatus::PatchedButFailed);

        fs::write(&log, "[Il2CppAssemblyGenerator] Assembly Generation Successful!").unwrap();
        set_modified(&log, after);
        library.write(r"Game\MelonLoader\Il2CppAssemblies\Assembly-CSharp.dll", "x");
        assert_eq!(status(&game), GameStatus::PatchedReady);
        assert!(scan_game(&game).unwrap().unwrap().can_rollback);
    }

    #[test]
    fn log_is_readable_while_the_game_is_writing_it() {
        let library = Library::new();
        let log = library.write("Latest.log", OVERFLOW_LOG);
        let _held = File::options().append(true).open(&log).unwrap();

        assert_eq!(read_generation_log(&log).unwrap(), GenerationLog::Overflow);
    }

    #[test]
    fn broken_games_are_skipped_and_problems_come_first() {
        let library = Library::new();
        library.game("A64", 0x8664, true);
        library.game("Needs", MACHINE_I386, true);
        library.game("Corrupt", MACHINE_I386, true);
        library.write(&format!(r"Corrupt\MelonLoader\net6\{INTEROP_DLL}"), "not a dll");
        let dirs = resolve_game_dirs(library.0.path().to_str().unwrap()).unwrap();

        let reports = scan_all(&dirs, || false, |_| {}).unwrap();

        assert_eq!(reports.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(), ["Needs", "A64"]);
        assert!(scan_all(&dirs, || true, |_| {}).is_none());
    }

    #[test]
    fn game_folders_are_found_from_steam_common_or_a_single_game() {
        let library = Library::new();
        let game = library.game(r"Steam\steamapps\common\Game", MACHINE_I386, true);
        let steam = library.path("Steam").to_string_lossy().into_owned();

        for input in [steam.clone(), format!(r"{steam}\steamapps\"), format!(r"{steam}\steamapps\common"), format!("\"{}\"", game.display())] {
            assert_eq!(resolve_game_dirs(&input).unwrap(), std::slice::from_ref(&game), "{input}");
        }
        assert!(resolve_game_dirs(&format!(r"{steam}\없는 폴더")).unwrap().is_empty());
    }

    #[test]
    fn library_folders_are_read_with_escaped_paths() {
        let vdf = r#""libraryfolders" { "0" { "path"		"C:\\Program Files (x86)\\Steam" "label" "" } "1" { "path"		"H:\\steam" } }"#;
        assert_eq!(parse_library_folders(vdf), [r"C:\Program Files (x86)\Steam", r"H:\steam"].map(PathBuf::from));
    }

    #[test]
    fn reserved_windows_device_names_are_rejected() {
        for bad in ["CON", "nul.txt", r"C:\Games\COM1", r"C:\Games\LPT9 ", r"C:\Games\CONIN$", r"\\.\CON"] {
            assert!(has_reserved_windows_name(Path::new(bad)), "expected reserved: {bad}");
        }
        assert!(resolve_game_dirs("NUL").is_err());
        for ok in [r"C:\Games\Control", r"C:\Games\COM10", r"C:\Games\MY_NUL", r"C:\Steam\steamapps\common\Game"] {
            assert!(!has_reserved_windows_name(Path::new(ok)), "expected allowed: {ok}");
        }
    }

    #[test]
    fn oversized_newline_free_log_line_does_not_oom() {
        let library = Library::new();
        let mut content = vec![b'A'; (MAX_LOG_LINE_BYTES as usize) * 2 + 128];
        content.extend_from_slice(OVERFLOW_LOG.as_bytes());
        let log = library.write("Latest.log", content);
        assert_eq!(read_generation_log(&log).unwrap(), GenerationLog::Overflow);
    }

    /// 실제 라이브러리 검사 결과를 .NET판과 대조할 때 쓴다: `cargo test real_library -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn real_library() {
        let dirs = resolve_game_dirs("").unwrap();
        let started = std::time::Instant::now();
        let reports = scan_all(&dirs, || false, |_| {}).unwrap();
        println!("folders={} il2cpp={} ms={}", dirs.len(), reports.len(), started.elapsed().as_millis());
        for r in reports {
            if r.can_rollback {
                let dll = find_interop_dll(Path::new(&r.game_dir)).unwrap();
                let original = fs::read(patcher::backup_path(&dll)).unwrap();
                assert!(patcher::patch(&original).unwrap() == fs::read(&dll).unwrap(), "{}", r.game_dir);
            }
            println!(
                "@{}|{}|{}|{}|{:?}|{}|{}",
                r.game_dir,
                r.is_32bit,
                r.loader_version.unwrap_or_default(),
                r.interop_version.unwrap_or_default(),
                r.status,
                r.can_patch,
                r.can_rollback
            );
        }
    }
}
