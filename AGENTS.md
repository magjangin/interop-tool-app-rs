# interop-tool-app-rs — 작업자 진입점 (AGENTS.md)

> 최종 갱신: 2026-12-31 (v1.0.0, UI·IPC 응답성 최적화). 32비트 IL2CPP 게임에서 MelonLoader의 어셈블리 생성이 `OverflowException`으로 멈추는 문제를 탐지·패치·롤백하는 오프라인 앱. `H:\source\repos\interop-tool-app`(.NET / Avalonia)의 **Tauri v2 + Rust + React** 이식판이다.
> **원인 분석, 패치가 안전한 이유, 게임별 실측, 헷갈리기 쉬운 것은 원본의 [AGENTS.md](https://github.com/magjangin/interop-tool-app/blob/main/AGENTS.md)(로컬 `H:\source\repos\interop-tool-app`)에 있다.** 여기에는 이 판에만 해당하는 내용을 적는다.

## .NET판과 맞춰야 하는 것

두 도구를 같은 게임에 번갈아 써도 되도록 아래는 늘 같아야 한다. 한쪽을 고치면 다른 쪽도 고친다.

1. 패치 결과 바이트: `XrefScanUtilFinder` 안의 `call IntPtr::op_Explicit(int64)` 5바이트 → `D3 00 00 00 00`(`conv.i` + `nop`×4).
2. 백업 이름 `<dll>.orig`, 롤백 조건(`.orig`를 패치한 결과가 지금 DLL과 같을 때만), 이미 패치됐으면 아무것도 쓰지 않는 것.
3. 상태 판정과 문구: `scanner.rs`의 `status_of`와 `src/status.ts` ↔ .NET판 `Models/InteropModels.cs`.

## 구조

- [src-tauri/src/cli_metadata.rs](src-tauri/src/cli_metadata.rs): Mono.Cecil 대신 쓰는 최소 ECMA-335 판독기. 형식 하나의 메서드 본문 범위와 MemberRef 토큰만 찾는다. 테이블은 `MemberRef`(0x0A)까지만 읽는다.
- [src-tauri/src/patcher.rs](src-tauri/src/patcher.rs): 분석·패치·롤백. IL을 명령 길이대로 처음부터 걸어 자리를 찾는다(토큰 바이트를 명령으로 잘못 읽지 않도록). 모르는 명령이 나오면 추측하지 않고 오류로 끝낸다.
- [src-tauri/src/scanner.rs](src-tauri/src/scanner.rs): Steam 라이브러리 탐색, 비트 수 판별, 로그 판정, `rayon` 병렬 검사.
- [src-tauri/src/version_info.rs](src-tauri/src/version_info.rs): 파일 속성의 제품 버전(Win32 API). `unsafe`는 여기에만 있다.
- [src-tauri/src/lib.rs](src-tauri/src/lib.rs): Tauri 명령. 화면은 게임 폴더만 넘기고 DLL 경로는 Rust가 다시 찾는다. 취소는 검사 번호(`ScanTicket`)를 올려서 한다.
- [src/App.tsx](src/App.tsx) · [src/status.ts](src/status.ts) · [src/styles.css](src/styles.css): .NET판과 같은 한 화면 구성. Vite 개발 포트는 `1430`(다른 `-rs` 레포와 겹치지 않는 값).

## 테스트

- `src-tauri/tests/fixtures/interop_sample.bin`은 게임이나 MelonLoader의 파일이 아니라, .NET판 테스트의 `InteropDllFixture.Create()`(Cecil)가 만든 2KB 어셈블리다. 짧은 헤더 메서드에 1곳, 긴 헤더 메서드에 20곳이 있다. 다시 만들려면 그 메서드의 결과를 그대로 저장한다.
- `real_library`(평소에는 건너뜀)는 실제 Steam 라이브러리를 **읽기만** 하며, 백업이 있는 게임마다 "원본을 패치한 결과 = 지금 DLL"을 확인하고 `@경로|32비트|로더|Interop|상태|패치 가능|롤백 가능`을 출력한다. .NET판과 대조할 때 쓴다.

## 실측 (2026-12-22, `H:\steam`)

- 폴더 1,230개 중 IL2CPP 194개, 32비트 11개. .NET판 `GameScanner`와 194개 전부 모든 항목이 같다(이름 정렬 순서만 한글·일본어에서 다름).
- 32비트 11개 게임의 `.orig`를 Rust로 패치한 결과가 .NET판이 만든 DLL과 바이트까지 같다.
- 검사 시간은 디스크 캐시가 있을 때 약 50ms다. 캐시가 비었을 때는 재지 않았다.
- 실제 창 확인(릴리스 실행 파일, 버튼 조작): 자동 검사, 64비트 표시 전환, 경로 입력(한 게임·없는 폴더), 취소, 폴더 선택 창, 폴더·로그 열기, 되돌리기, 일괄 패치, 한 게임 패치. 되돌리기와 재패치 뒤 해시가 처음과 같았다. DLL 하나를 잠근 채 일괄 패치하면 그 게임만 실패로 알리고 파일은 그대로다.
- 패치된 게임의 실행 확인은 .NET판에서 한 것(Cursed to Golf, Braveland Wizard)뿐이다. 이 판이 만드는 DLL이 같아서 따로 실행하지 않았다.
- 개발 모드(`npm run tauri dev`)도 창이 뜨고 자동 검사까지 되는 것을 확인했다.

## 빌드 · 테스트 · 실행

```powershell
npm install
npm run build
cargo test --manifest-path src-tauri/Cargo.toml
cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets
npx tauri build --no-bundle
```

- **`cargo build --release`로 실행 파일을 만들지 말 것.** 화면 파일이 빠져, 켜면 "localhost 연결을 거부했습니다"만 나온다(2026-12-31에 만든 것이 그랬다). `src/main.rs`가 컴파일 단계에서 막는다. 만든 뒤에는 창 제목만 보지 말고 목록이 뜨는지까지 볼 것.

- 실행 파일: `src-tauri\target\release\interop-tool-app-rs.exe`(파일 하나로 실행된다)
- `cargo test`는 `dist\`가 있어야 컴파일되므로 `npm run build`를 먼저 한다.
- 실제 라이브러리 대조: `cargo test --manifest-path src-tauri/Cargo.toml real_library -- --ignored --nocapture`
- 패치 대상 경로: `<게임>\MelonLoader\net*\Il2CppInterop.Common.dll`

> **쓰는 실행 파일은 `publish\interop-tool-app-rs.exe`에 둔다(Git 제외, 2026-12-26):** `src-tauri\target`은 디스크를 정리할 때 통째로 지워져 EXE까지 두 번 사라졌다. 새로 빌드하면 `target\release`의 EXE를 `publish`로 복사한다.

## Git 원격

- 원격은 `origin`(GitHub 공개 레포, `main`의 기본 푸시 대상)과 `local`(`H:/local-repos/interop-tool-app-rs.git` 백업)이다. 커밋한 뒤 둘 다 푸시한다: `git push` 와 `git push local main`.

## 성능 · 응답성 (2026-12-31)

- `open_folder`, `open_log`를 `#[tauri::command(async)]`로 전환해 창 스레드 블로킹을 제거했다.
- `src/App.tsx`: 게임 이름/경로 검색창(`.normalize("NFC")` + `useDeferredValue`, `Escape` 지우기)을 추가하고, 목록 행 `GameRow`를 `memo`로 분리해 대량 표시/연속 패치/롤백 시 전체 목록 재렌더를 줄였다.
