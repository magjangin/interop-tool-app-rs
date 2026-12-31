mod cli_metadata;
mod models;
mod patcher;
mod scanner;
mod version_info;

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use tauri::ipc::Channel;
use tauri::State;

use models::{ModifyOutcome, ScanProgress, ScanResult};

/// 진행 중인 검사의 번호. 값이 바뀌면 이전 번호로 돌던 검사는 스스로 멈춘다.
#[derive(Default, Clone)]
struct ScanTicket(Arc<AtomicU64>);

/// 취소되면 `None`.
#[tauri::command]
async fn scan(
    path: String,
    on_progress: Channel<ScanProgress>,
    ticket: State<'_, ScanTicket>,
) -> Result<Option<ScanResult>, String> {
    let current = ticket.0.clone();
    let mine = current.fetch_add(1, Ordering::SeqCst) + 1;
    run_blocking(move || {
        let dirs = scanner::resolve_game_dirs(&path).map_err(|e| e.to_string())?;
        let reports = scanner::scan_all(
            &dirs,
            || current.load(Ordering::SeqCst) != mine,
            // 창이 닫히는 중이면 보낼 곳이 없을 뿐이다.
            |progress| drop(on_progress.send(progress)),
        );
        Ok(reports.map(|reports| ScanResult { folder_count: dirs.len(), reports }))
    })
    .await?
}

#[tauri::command]
fn cancel_scan(ticket: State<'_, ScanTicket>) {
    ticket.0.fetch_add(1, Ordering::SeqCst);
}

#[tauri::command]
async fn patch_games(game_dirs: Vec<String>) -> Result<Vec<ModifyOutcome>, String> {
    run_blocking(move || game_dirs.into_iter().map(|dir| modify(dir, patcher::apply)).collect()).await
}

#[tauri::command]
async fn rollback_game(game_dir: String) -> Result<ModifyOutcome, String> {
    run_blocking(move || modify(game_dir, patcher::rollback)).await
}

#[tauri::command(async)]
fn open_folder(game_dir: String) -> Result<(), String> {
    start("explorer.exe", Path::new(&game_dir), true)
}

// .log는 연결된 프로그램이 없는 PC가 있어 메모장으로 연다.
#[tauri::command(async)]
fn open_log(game_dir: String) -> Result<(), String> {
    let dir = Path::new(&game_dir);
    if scanner::has_reserved_windows_name(dir) {
        return Err("허용되지 않는 Windows 예약 장치명이 포함된 경로입니다.".into());
    }
    start("notepad.exe", &scanner::log_path(dir), false)
}

fn modify(game_dir: String, action: fn(&Path) -> Result<String, String>) -> ModifyOutcome {
    let dir = PathBuf::from(&game_dir);
    let result = if scanner::has_reserved_windows_name(&dir) {
        Err("허용되지 않는 Windows 예약 장치명이 포함된 경로입니다.".to_owned())
    } else {
        scanner::find_interop_dll(&dir)
            .ok_or_else(|| "Il2CppInterop.Common.dll을 찾지 못했습니다.".to_owned())
            .and_then(|dll| action(&dll))
    };
    ModifyOutcome {
        game_dir,
        success: result.is_ok(),
        message: result.unwrap_or_else(|error| error),
        report: scanner::scan_game(&dir).ok().flatten(),
    }
}

fn start(program: &str, target: &Path, expect_dir: bool) -> Result<(), String> {
    if scanner::has_reserved_windows_name(target) {
        return Err("허용되지 않는 Windows 예약 장치명이 포함된 경로입니다.".into());
    }
    let valid = if expect_dir { target.is_dir() } else { target.is_file() };
    if !valid {
        return Err(format!("경로가 없습니다: {}", target.display()));
    }
    let target = std::path::absolute(target).map_err(|e| format!("경로를 확인하지 못했습니다: {e}"))?;
    Command::new(program).arg(target).spawn().map(drop).map_err(|e| format!("열지 못했습니다: {e}"))
}

async fn run_blocking<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(work).await.map_err(|e| format!("작업이 중단됐습니다: {e}"))
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(ScanTicket::default())
        .invoke_handler(tauri::generate_handler![scan, cancel_scan, patch_games, rollback_game, open_folder, open_log])
        .run(tauri::generate_context!())
        .expect("Interop Tool App RS 실행 중 오류가 발생했습니다.");
}
