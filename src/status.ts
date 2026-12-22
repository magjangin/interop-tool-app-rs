import type { GameStatus } from "./types";

type Tone = "error" | "warn" | "pending" | "ready" | "muted";

export const STATUS: Record<GameStatus, { text: string; tone: Tone; explanation: string }> = {
  overflowConfirmed: {
    text: "오버플로 오류 확인 (패치 필요)",
    tone: "error",
    explanation:
      "최근 로그에 Il2CppInterop의 오버플로 오류가 있습니다. 패치한 뒤 게임을 한 번 실행하면 어셈블리를 다시 만듭니다.",
  },
  patchedButFailed: {
    text: "패치 후에도 생성 실패",
    tone: "error",
    explanation: "패치는 들어갔지만 그 뒤 실행에서도 생성에 실패했습니다. 다른 원인이니 로그를 확인하세요.",
  },
  needsPatch: {
    text: "미패치 (패치 권장)",
    tone: "warn",
    explanation: "32비트 게임이라 어셈블리를 만들 때 오버플로로 멈출 수 있습니다. 미리 패치해 두면 됩니다.",
  },
  patchedPending: {
    text: "패치 완료 · 게임 1회 실행 필요",
    tone: "pending",
    explanation:
      "게임을 한 번 실행하면 MelonLoader가 Il2CppAssemblies를 만듭니다. 첫 실행은 수십 초 걸릴 수 있습니다.",
  },
  patchedReady: {
    text: "패치 완료 · 어셈블리 생성됨",
    tone: "ready",
    explanation: "정상입니다. 모드를 넣어 쓸 수 있습니다.",
  },
  otherError: {
    text: "다른 원인의 생성 오류",
    tone: "error",
    explanation: "이 도구가 고치는 오버플로가 아닌 다른 오류입니다. 로그를 확인하세요.",
  },
  notApplicable: {
    text: "고칠 곳 없음",
    tone: "muted",
    explanation: "이 버전의 Il2CppInterop에는 문제의 코드가 없습니다.",
  },
  noLoader: {
    text: "MelonLoader 미설치",
    tone: "muted",
    explanation: "MelonLoader를 설치한 뒤 다시 검사하세요.",
  },
  notAffected: {
    text: "해당 없음 (64비트)",
    tone: "muted",
    explanation: "이 오류는 32비트 게임에서만 납니다.",
  },
};
