import { memo, useCallback, useDeferredValue, useEffect, useMemo, useRef, useState } from "react";
import { Channel, invoke } from "@tauri-apps/api/core";
import { open } from "@tauri-apps/plugin-dialog";
import { FileText, FolderOpen, FolderSearch, RefreshCw, Search, Undo2, Wrench, X } from "lucide-react";
import { STATUS } from "./status";
import type { GameReport, ModifyOutcome, ScanProgress, ScanResult } from "./types";

const messageOf = (error: unknown) => (error instanceof Error ? error.message : String(error));

const normalizeSearch = (value: string) => value.normalize("NFC").toLowerCase();

const loaderText = (game: GameReport) =>
  game.hasLoader ? `ML ${game.loaderVersion ?? "?"} · Interop ${game.interopVersion ?? "?"}` : "MelonLoader 없음";

interface GameRowProps {
  game: GameReport;
  selected: boolean;
  onSelect: (gameDir: string) => void;
}

const GameRow = memo(function GameRow({ game, selected, onSelect }: GameRowProps) {
  const statusInfo = STATUS[game.status];
  return (
    <button
      type="button"
      role="option"
      className="game"
      aria-selected={selected}
      onClick={() => onSelect(game.gameDir)}
    >
      <span className="name">{game.name}</span>
      <span>{game.is32Bit ? "32비트" : "64비트"}</span>
      <span>{loaderText(game)}</span>
      <span className={statusInfo.tone}>{statusInfo.text}</span>
    </button>
  );
});

export default function App() {
  const [path, setPath] = useState("");
  const [only32Bit, setOnly32Bit] = useState(true);
  const [searchQuery, setSearchQuery] = useState("");
  const deferredSearchQuery = useDeferredValue(searchQuery);
  const [reports, setReports] = useState<GameReport[]>([]);
  const [selectedDir, setSelectedDir] = useState<string | null>(null);
  const [busy, setBusy] = useState<"scan" | "modify" | null>(null);
  const [progress, setProgress] = useState<ScanProgress | null>(null);
  const [message, setMessage] = useState("검사할 준비가 됐습니다.");

  const mountedRef = useRef(true);
  const scanSeqRef = useRef(0);
  const busyRef = useRef<"scan" | "modify" | null>(null);
  const reportsRef = useRef<GameReport[]>([]);
  reportsRef.current = reports;

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  const setBusyState = useCallback((next: "scan" | "modify" | null) => {
    busyRef.current = next;
    if (mountedRef.current) setBusy(next);
  }, []);

  const scan = useCallback(async (target: string) => {
    if (busyRef.current !== null) return;
    const seq = scanSeqRef.current + 1;
    scanSeqRef.current = seq;
    setBusyState("scan");
    setProgress(null);
    setMessage("게임을 검사하는 중...");
    try {
      const onProgress = new Channel<ScanProgress>();
      onProgress.onmessage = (next) => {
        if (mountedRef.current && scanSeqRef.current === seq) {
          setProgress(next);
        }
      };
      const result = await invoke<ScanResult | null>("scan", { path: target, onProgress });
      if (!mountedRef.current || scanSeqRef.current !== seq) return;
      if (!result) {
        setMessage("검사를 취소했습니다.");
      } else if (result.folderCount === 0) {
        setMessage("게임 폴더를 찾지 못했습니다. 경로를 확인하세요.");
      } else {
        setReports(result.reports);
        setMessage(`검사 완료 — 폴더 ${result.folderCount}개`);
      }
    } catch (error) {
      if (mountedRef.current && scanSeqRef.current === seq) {
        setMessage(`검사 실패: ${messageOf(error)}`);
      }
    } finally {
      if (scanSeqRef.current === seq) {
        setBusyState(null);
      }
    }
  }, [setBusyState]);

  // StrictMode가 개발 중에 효과를 두 번 실행해도 첫 검사는 한 번만 한다.
  const started = useRef(false);
  useEffect(() => {
    if (started.current) return;
    started.current = true;
    void scan("");
  }, [scan]);

  const browse = async () => {
    if (busyRef.current !== null) return;
    try {
      const folder = await open({ directory: true, title: "게임 폴더 또는 Steam 라이브러리 폴더 선택" });
      if (!folder || !mountedRef.current || busyRef.current !== null) return;
      setPath(folder);
      await scan(folder);
    } catch (error) {
      if (mountedRef.current) setMessage(`폴더 선택 실패: ${messageOf(error)}`);
    }
  };

  const modify = async (request: () => Promise<ModifyOutcome[]>) => {
    if (busyRef.current !== null) return;
    setBusyState("modify");
    try {
      const outcomes = await request();
      if (!mountedRef.current) return;
      const updated = new Map(outcomes.map((o) => [o.gameDir, o.report]));
      setReports((previous) => previous.map((game) => updated.get(game.gameDir) ?? game));

      const describe = (o: ModifyOutcome) =>
        `${o.report?.name ?? reportsRef.current.find((game) => game.gameDir === o.gameDir)?.name ?? o.gameDir}: ${o.message}`;
      const failures = outcomes.filter((o) => !o.success);
      if (outcomes.length === 1) setMessage(describe(outcomes[0]));
      else if (failures.length === 0) setMessage(`${outcomes.length}개 게임을 모두 패치했습니다.`);
      else
        setMessage(
          `성공 ${outcomes.length - failures.length}개, 실패 ${failures.length}개 — ${failures.map(describe).join(" / ")}`
        );
    } catch (error) {
      if (mountedRef.current) setMessage(`작업 실패: ${messageOf(error)}`);
    } finally {
      setBusyState(null);
    }
  };

  const patch = (games: GameReport[]) =>
    modify(() => invoke<ModifyOutcome[]>("patch_games", { gameDirs: games.map((game) => game.gameDir) }));
  const rollback = (game: GameReport) =>
    modify(async () => [await invoke<ModifyOutcome>("rollback_game", { gameDir: game.gameDir })]);
  const show = (command: "open_folder" | "open_log", game: GameReport) =>
    invoke(command, { gameDir: game.gameDir }).catch((error) => setMessage(messageOf(error)));

  const handleSelectGame = useCallback((gameDir: string) => {
    setSelectedDir(gameDir);
  }, []);

  const indexedReports = useMemo(
    () =>
      reports.map((game) => ({
        game,
        searchKey: normalizeSearch(`${game.name}\n${game.gameDir}`),
      })),
    [reports]
  );

  const count32Bit = useMemo(
    () => reports.reduce((acc, game) => (game.is32Bit ? acc + 1 : acc), 0),
    [reports]
  );

  const patchable = useMemo(() => reports.filter((game) => game.canPatch), [reports]);

  const visible = useMemo(() => {
    const q = normalizeSearch(deferredSearchQuery.trim());
    return indexedReports
      .filter(({ game, searchKey }) => {
        if (only32Bit && !game.is32Bit) return false;
        if (q && !searchKey.includes(q)) return false;
        return true;
      })
      .map(({ game }) => game);
  }, [indexedReports, only32Bit, deferredSearchQuery]);

  const selected = useMemo(
    () => visible.find((game) => game.gameDir === selectedDir) ?? visible[0],
    [visible, selectedDir]
  );

  return (
    <div className="app">
      <header>
        <h1>Interop Tool App RS</h1>
        <p>32비트 IL2CPP 게임에서 MelonLoader가 OverflowException으로 멈추는 문제를 찾아 고칩니다.</p>
      </header>

      <form
        className="row"
        onSubmit={(event) => {
          event.preventDefault();
          if (!busy) void scan(path);
        }}
      >
        <input
          type="text"
          aria-label="검사할 폴더"
          value={path}
          onChange={(event) => setPath(event.target.value)}
          placeholder="비워두면 모든 Steam 라이브러리를 검사 · 게임 폴더 경로도 입력 가능"
          spellCheck={false}
        />
        <button type="button" onClick={() => void browse()} disabled={busy !== null}>
          <FolderSearch size={14} />
          폴더 선택...
        </button>
        <button type="submit" className="primary" disabled={busy !== null}>
          <RefreshCw size={14} />
          검사
        </button>
        <button
          type="button"
          onClick={() => void invoke("cancel_scan").catch((error) => setMessage(messageOf(error)))}
          disabled={busy !== "scan"}
        >
          <X size={14} />
          취소
        </button>
      </form>

      <div className="row">
        <label>
          <input type="checkbox" checked={only32Bit} onChange={(event) => setOnly32Bit(event.target.checked)} />
          32비트 게임만 표시
        </label>
        <div className="search-box">
          <Search size={13} className="search-icon" aria-hidden="true" />
          <input
            type="text"
            aria-label="게임 이름 또는 경로 검색"
            value={searchQuery}
            onChange={(event) => setSearchQuery(event.target.value)}
            onKeyDown={(event) => {
              if (event.key === "Escape" && searchQuery) {
                event.preventDefault();
                setSearchQuery("");
              }
            }}
            placeholder="게임 이름/경로 검색 (Esc 지우기)"
            spellCheck={false}
          />
          {searchQuery && (
            <button
              type="button"
              className="search-clear"
              aria-label="검색어 지우기"
              onClick={() => setSearchQuery("")}
            >
              <X size={12} />
            </button>
          )}
        </div>
        <div className="spacer">
          {busy && <progress max={progress?.total} value={progress?.done} aria-label="진행률" />}
        </div>
        <span className="summary">
          IL2CPP {reports.length}개 중 32비트 {count32Bit}개 · 패치 필요 {patchable.length}개
        </span>
        <button
          type="button"
          className="primary"
          onClick={() => void patch(patchable)}
          disabled={busy !== null || patchable.length === 0}
        >
          <Wrench size={14} />
          미패치 게임 모두 패치
        </button>
      </div>

      <div className="games" role="listbox" aria-label="게임 목록">
        {visible.map((game) => (
          <GameRow
            key={game.gameDir}
            game={game}
            selected={game === selected}
            onSelect={handleSelectGame}
          />
        ))}
        {visible.length === 0 && !busy && <p className="empty">표시할 게임이 없습니다.</p>}
      </div>

      {selected && (
        <section className="detail" aria-label="선택한 게임">
          <h2>
            {selected.name} <span className={STATUS[selected.status].tone}>{STATUS[selected.status].text}</span>
          </h2>
          <p>{STATUS[selected.status].explanation}</p>
          <p className="path">{selected.gameDir}</p>
          <div className="row">
            <button
              type="button"
              className="primary"
              onClick={() => void patch([selected])}
              disabled={busy !== null || !selected.canPatch}
            >
              <Wrench size={14} />이 게임 패치
            </button>
            <button
              type="button"
              onClick={() => void rollback(selected)}
              disabled={busy !== null || !selected.canRollback}
            >
              <Undo2 size={14} />
              원본으로 되돌리기
            </button>
            <button type="button" onClick={() => void show("open_folder", selected)}>
              <FolderOpen size={14} />
              게임 폴더 열기
            </button>
            <button type="button" onClick={() => void show("open_log", selected)} disabled={!selected.hasLog}>
              <FileText size={14} />
              최근 로그 열기
            </button>
          </div>
        </section>
      )}

      <footer role="status">{message}</footer>
    </div>
  );
}
