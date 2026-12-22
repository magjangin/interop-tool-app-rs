[한국어](README.md) · [English](README.en.md) · [日本語](README.ja.md) · [简体中文](README.zh-CN.md)

> 本文档是韩语 README 的翻译。

# Interop Tool App RS (`interop-tool-app-rs`)

一款离线桌面工具，用于查找并修复 MelonLoader 在 **32 位（x86）IL2CPP 游戏**中生成程序集时中断的问题。它是 `.NET / Avalonia` 版 [`interop-tool-app`](https://github.com/magjangin/interop-tool-app) 的 **Tauri v2 + Rust + React** 移植版，两者生成的补丁文件和备份完全相同。

如果 `MelonLoader\Latest.log` 中有以下错误，就是本工具要修复的问题。

```text
[Il2CppAssemblyGenerator] Error Generating Interop Assemblies!
System.OverflowException: Arithmetic operation resulted in an overflow.
   at Il2CppInterop.Common.XrefScans.XrefScanUtilFinder.FindByteWriteTargetRightAfterCallTo(...)
```

## 主要功能

- **扫描游戏库：** 在所有 Steam 库中查找 32 位 IL2CPP 游戏，并显示是否已打补丁、程序集是否已生成以及日志中的错误。也可以只输入一个游戏文件夹。
- **打补丁：** 可逐个或一次性处理所有游戏。只会修改 `MelonLoader\net*\Il2CppInterop.Common.dll` 这一个文件。
- **还原：** 原文件保留为 `.orig`，一键即可恢复。如果更新 MelonLoader 后备份版本不再匹配，则不会使用该备份。

打补丁后运行一次游戏即可生成程序集。重新安装或更新 MelonLoader 会使补丁失效，请重新扫描。应用界面为韩语。

## 构建与运行

```powershell
npm install
npm run build
cargo test --manifest-path src-tauri/Cargo.toml
npx tauri build --no-bundle
```

需要 Node.js、Rust 和 WebView2（Windows 11 自带）。生成文件为 `src-tauri\target\release\interop-tool-app-rs.exe`。
