[한국어](README.md) · [English](README.en.md) · [日本語](README.ja.md) · [简体中文](README.zh-CN.md)

> This is a translation of the Korean README.

# Interop Tool App RS (`interop-tool-app-rs`)

An offline desktop tool that finds and fixes **32-bit (x86) IL2CPP games** where MelonLoader fails while generating its assemblies. It is a **Tauri v2 + Rust + React** port of the `.NET / Avalonia` [`interop-tool-app`](https://github.com/magjangin/interop-tool-app); both produce the same patched file and the same backup.

If `MelonLoader\Latest.log` contains the error below, this is the problem the tool fixes.

```text
[Il2CppAssemblyGenerator] Error Generating Interop Assemblies!
System.OverflowException: Arithmetic operation resulted in an overflow.
   at Il2CppInterop.Common.XrefScans.XrefScanUtilFinder.FindByteWriteTargetRightAfterCallTo(...)
```

## Key features

- **Library scan:** finds 32-bit IL2CPP games in every Steam library and shows whether each is patched, whether its assemblies were generated, and any error in the log. You can also enter a single game folder.
- **Patch:** patches one game or all of them at once. The only file changed is `MelonLoader\net*\Il2CppInterop.Common.dll`.
- **Rollback:** keeps the original as `.orig` and restores it with one button. It refuses a backup whose version no longer matches after a MelonLoader update.

Run the game once after patching to generate the assemblies. Reinstalling or updating MelonLoader removes the patch, so scan again afterwards. The app's interface is in Korean.

## Build and run

```powershell
npm install
npm run build
cargo test --manifest-path src-tauri/Cargo.toml
npx tauri build --no-bundle
```

Requires Node.js, Rust and WebView2 (included with Windows 11). The result is `src-tauri\target\release\interop-tool-app-rs.exe`.
