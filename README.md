<p align="center"><img src="docs/images/banner.svg" width="100%" alt="Rusty Mask: Find and cover private details in screenshots"></p>
<h1 align="center"><img src="docs/images/icon.svg" width="40" height="40" align="middle" alt=""> Rusty Mask</h1>
<p align="center">
  <a href="https://github.com/rusty-win-tools/Mask/actions/workflows/windows.yml"><img src="https://github.com/rusty-win-tools/Mask/actions/workflows/windows.yml/badge.svg?branch=main" alt="Windows CI and release"></a>
  <a href="https://github.com/rusty-win-tools/Mask/actions/workflows/security.yml"><img src="https://github.com/rusty-win-tools/Mask/actions/workflows/security.yml/badge.svg?branch=main" alt="Repository security"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-blue" alt="MIT license"></a>
</p>
<p align="center"><a href="#windows-downloads">Install</a> &middot; <a href="#redact-an-image">Redact an image</a> &middot; <a href="#images-and-privacy">Privacy</a> &middot; <a href="#build">Build</a> &middot; <a href="https://github.com/rusty-win-tools/Mask/blob/main/docs/images/icon.ico?raw=true">Windows icon</a></p>

Review and permanently cover sensitive pixels in a screen region or local image. Rusty Mask runs offline on Windows 10/11 (x64 and ARM64). **Detection is a starting point, not a guarantee. Review the entire image before sharing.**

## Windows downloads

Choose the download that matches **Settings > System > About > System type**. No GitHub account is required.

| Your PC | Installer | Portable |
| --- | --- | --- |
| Intel or AMD (x64) | [Install x64](https://github.com/rusty-win-tools/Mask/releases/latest/download/Mask-windows-x64.msi) | [x64 ZIP](https://github.com/rusty-win-tools/Mask/releases/latest/download/Mask-windows-x64.zip) |
| Windows on Arm (ARM64) | [Install ARM64](https://github.com/rusty-win-tools/Mask/releases/latest/download/Mask-windows-arm64.msi) | [ARM64 ZIP](https://github.com/rusty-win-tools/Mask/releases/latest/download/Mask-windows-arm64.zip) |

- **Installer:** Close the app before updating. Run the MSI, then open **Rusty Mask** from Start. It installs for your account only. Uninstall in **Settings > Apps** without removing your data or portable copies.
- **Portable:** Extract the **entire ZIP** into a new folder and run `Mask.exe`. Keep `rusty-mask-engine.exe`, the runtime, resources and subfolders together.

Both formats contain the WinUI 3 app, its local Rust engine, .NET and the Windows App SDK.
`Mask.exe` alone is not a portable copy. To check the download in PowerShell, run
`Get-FileHash .\Mask-windows-x64.msi -Algorithm SHA256`, replacing the filename with your MSI or ZIP.
Compare the hash with the entry in [SHA256SUMS.txt](https://github.com/rusty-win-tools/Mask/releases/latest/download/SHA256SUMS.txt) from the same release.

## Redact an image

1. Run `Mask.exe`. Use **Capture region**, **F8** in Mask or **Ctrl+Alt+R** globally while Mask runs. The button and F8 work if the global shortcut is occupied. Drag across the frozen desktop, including between monitors. Release to capture; **Esc** or right-click cancels. **Ctrl+O** or drag-and-drop opens PNG, JPEG, BMP and WebP images.
2. In **Review**, automatic matches start covered with solid black. Select a box or list entry. Hold **Hold to reveal** to compare with the original. Unchecked entries are outlined but **will not be covered** in the export.
3. Drag on an empty area to add a manual mask. **Shift+drag** draws over an existing one. Move boxes by dragging, resize from a selected corner, or use **Grow** and **Shrink**. Arrow keys move a selected mask one source pixel; Shift+arrow moves ten. Zoom and scroll to check fine detail.
4. Right-click a box for options. **Delete** removes the selection. **Ctrl+Z / Ctrl+Y** undo and redo edits. **Ctrl+B** toggles the sidebar. **Output preview** hides handles and outlines so you can check which areas remain visible.
5. Review the full image. Choose **Save PNG** (**Ctrl+S**) or **Copy image** (**Ctrl+Shift+C**) and confirm your review. At least one enabled mask is required. Saved files use a new name and never overwrite the input or other existing files.

## What is detected

Installed Windows Media OCR reads text locally. Mask maps pattern matches to whole word boxes with a small safety margin. It checks for common email and phone formats, payment card candidates with a Luhn check, long numbers, US SSN/EIN patterns, IBAN-like account numbers, IPv4 addresses and some English-labelled identifiers. Category labels are estimates.

OCR and patterns can both miss details or select too much. Unusual identifiers, handwriting, small or rotated text, broken lines, punctuation and densely packed columns are particularly challenging. Names, street addresses, faces, signatures, QR codes and barcodes are not generally detected. Add manual masks. Without a suitable OCR language, manual tools remain available; install the relevant OCR language in Windows Settings to enable automatic review.

## Images and privacy

- The picker uses physical desktop coordinates. Protected windows can appear blank. The desktop is limited to 80 megapixels. Images and selected regions are limited to 40 megapixels and 32,768 pixels per side. Very large images may use a reduced preview or OCR input; masking is applied to the original oriented pixel dimensions.
- Transparent inputs are composited on white. Exports use a fresh opaque pixel buffer, replacing all enabled rectangles with solid black. The PNG and clipboard use the same flattened pixels, not an overlay, removable layer, original metadata, OCR text or a reversible blur. Visible content outside those areas is still present.
- No network service, autosave, screenshot history or temporary source files. The desktop bitmap is released after selection. The current image stays in memory for editing until replacement, **Clear** or exit. Undo history contains only geometry and categories. `%LOCALAPPDATA%\Rusty\Mask.WinUI` holds appearance preferences and a session lock. Your original file remains unchanged. Clipboard copies and saved files are outside the app; clearing Mask does not erase them.

## App updates

**App updates > Check for updates** compares this copy with the latest stable release on GitHub.
Turn on **Check automatically** for daily checks while the app is open and an in-app notice for each new version.
Checks are optional and off by default. They request only this app's public release address, never upload
your files or install anything. Check preferences and results are saved locally.

## Worksets and offline guide

Open **Worksets** from the sidebar or press **Ctrl+Alt+J**. Search page names,
saved worksets and the built-in guide. Press Enter to open the first matching page.
Choose **Build**, add pages in the order you use them, rearrange the steps and
save a named workset. Reopen it under **Saved** and choose a step to go there.
Press **Ctrl+Alt+J** again to pick up at the next step. A step changes the view;
it never automatically runs a command. Up to 24 worksets are stored locally in
`worksets.txt` alongside appearance settings.

To reuse inputs, drop them into the app first. **Attach last drop** adds up to
64 local paths to a draft. Saving records the paths in plain text, not the files
or unsaved changes. Review the list and use **Open inputs in this view** to send
it through the normal drop handler. Existing format and item limits still apply.
Removing a workset never removes source files.

From Hub or a shortcut, `Mask.exe --handoff "C:\Example\input"` routes local
paths through the same import flow at startup. Use supported input types only.

## WinUI 3 and local builds

The Windows downloads use WinUI 3 and a local Rust engine. Settings and
Worksets live in `%LOCALAPPDATA%\Rusty\Mask.WinUI`, separate from the classic app.

For a framework-dependent build, use the .NET 10 SDK, Windows App Runtime 2, stable Rust
for MSVC, Visual C++ tools and the Windows SDK:

```powershell
dotnet build .\winui\RustyMask.csproj -c Release -r win-x64 -p:Platform=x64
cargo test --locked --release --manifest-path .\winui\engine\Cargo.toml
```

Open `Mask.exe` in the build output. Keep `rusty-mask-engine.exe` and
the other output files beside it. Press **Ctrl+Alt+J** for Worksets and help.

For a self-contained build, run `.\release.ps1` from the repository root.
It checks the Rust engine, publishes the WinUI project and verifies the ZIP
under `dist`. The root Cargo project also contains the classic interface.
GitHub Actions builds x64 and ARM64, checks the installers against the ZIPs,
and publishes both formats and checksums only for the PR merge at the tip of `main`.

## Build

Use current stable Rust for the Windows MSVC toolchain, Visual Studio C++ build tools and the Windows SDK. This repository contains the UI, capture and Windows OCR code. Cargo uses the locked Rust image, pattern matching, native dialog and clipboard dependencies.

```powershell
cargo test --locked
cargo clippy --locked --all-targets -- -D warnings
.\release.ps1
```

Use `.\release.ps1 -Architecture arm64` with the corresponding Rust target and MSVC libraries for ARM64. Run `cargo test --locked -- --include-ignored` to include the optional synthetic GDI/OCR test with an installed recognizer for Latin digits.

### Build the Windows installer

From the repository root in PowerShell 7.3 or later, with the .NET 10 SDK:

```powershell
.\release.ps1 -Architecture x64
.\installer\build.ps1 -Architecture x64
```

Use `arm64` in both commands for Windows on Arm. The installer script restores WiX 5.0.2
in a temporary folder and checks every installed file against the ZIP before writing
the MSI to `dist`.
