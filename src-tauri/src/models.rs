use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GenerationLog {
    None,
    Success,
    /// 이 도구가 고치는 오버플로로 실패.
    Overflow,
    OtherError,
}

/// 목록에 보이는 순서대로 적는다(손봐야 할 것이 먼저).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum GameStatus {
    OverflowConfirmed,
    PatchedButFailed,
    NeedsPatch,
    PatchedPending,
    PatchedReady,
    OtherError,
    NotApplicable,
    NoLoader,
    NotAffected,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GameReport {
    pub name: String,
    pub game_dir: String,
    #[serde(rename = "is32Bit")]
    pub is_32bit: bool,
    pub has_loader: bool,
    pub loader_version: Option<String>,
    pub interop_version: Option<String>,
    pub status: GameStatus,
    pub can_patch: bool,
    pub can_rollback: bool,
    pub has_log: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanResult {
    pub folder_count: usize,
    pub reports: Vec<GameReport>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanProgress {
    pub done: usize,
    pub total: usize,
}

/// 게임 하나를 패치하거나 되돌린 결과. `report`는 작업 뒤 다시 검사한 상태.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModifyOutcome {
    pub game_dir: String,
    pub success: bool,
    pub message: String,
    pub report: Option<GameReport>,
}
