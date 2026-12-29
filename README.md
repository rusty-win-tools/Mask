# Rusty Mask

![Rusty Mask](docs/images/banner.svg)

[Download the latest Windows release](https://github.com/rusty-win-tools/Mask/releases/latest)

Review and permanently cover sensitive pixels in a screen region or local image. Rusty Mask runs offline on Windows 10/11 (x64 and ARM64). **Detection is a starting point, not a guarantee. Review the entire image before sharing.**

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
- No network service, autosave, screenshot history or temporary source files. The desktop bitmap is released after selection. The current image stays in memory for editing until replacement, **Clear** or exit. Undo history contains only geometry and categories. `%LOCALAPPDATA%\Mask` holds appearance preferences and a session lock. Your original file remains unchanged. Clipboard copies and saved files are outside the app; clearing Mask does not erase them.

## Build

Use current stable Rust for the Windows MSVC toolchain, Visual Studio C++ build tools and the Windows SDK. This repository contains the UI, capture and Windows OCR code. Cargo uses the locked Rust image, pattern matching, native dialog and clipboard dependencies.

```powershell
cargo test --locked
cargo clippy --locked --all-targets -- -D warnings
.\release.ps1
```

Use `.\release.ps1 -Architecture arm64` with the corresponding Rust target and MSVC libraries for ARM64. Run `cargo test --locked -- --include-ignored` to include the optional synthetic GDI/OCR test with an installed recognizer for Latin digits.
