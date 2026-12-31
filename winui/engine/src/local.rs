use anyhow::{Context, Result, bail, ensure};
use image::ImageFormat;
use std::{
    fs::{File, Metadata},
    os::windows::fs::{MetadataExt, OpenOptionsExt},
    path::{Component, Path, Prefix},
};
use windows_sys::Win32::{
    Storage::FileSystem::{
        FILE_ATTRIBUTE_OFFLINE, FILE_ATTRIBUTE_REPARSE_POINT, FILE_SHARE_READ, GetDriveTypeW,
    },
    System::WindowsProgramming::DRIVE_REMOTE,
};

fn metadata(path: &Path) -> Result<Metadata> {
    let Some(Component::Prefix(prefix)) = path.components().next() else {
        bail!("Use a local drive path.");
    };
    let Prefix::Disk(letter) = prefix.kind() else {
        bail!("Network and device paths are not supported.");
    };
    let root = [u16::from(letter), 58, 92, 0];
    ensure!(
        path.is_absolute()
            && !path.as_os_str().as_encoded_bytes()[2..].contains(&b':')
            && !path.components().any(|c| c == Component::ParentDir)
            && unsafe { GetDriveTypeW(root.as_ptr()) } != DRIVE_REMOTE,
        "Choose a full path on a local drive."
    );
    let mut result = None;
    for part in path.ancestors().collect::<Vec<_>>().into_iter().rev() {
        let meta = part
            .symlink_metadata()
            .context("Cannot read that location.")?;
        ensure!(
            meta.file_attributes() & (FILE_ATTRIBUTE_OFFLINE | FILE_ATTRIBUTE_REPARSE_POINT) == 0,
            "Choose a local file or folder, not a link or online-only placeholder."
        );
        result = Some(meta);
    }
    result.context("Choose an existing file or folder.")
}

pub fn image(path: &Path) -> Result<(File, ImageFormat)> {
    let format = ImageFormat::from_path(path)?;
    ensure!(
        matches!(
            format,
            ImageFormat::Png | ImageFormat::Jpeg | ImageFormat::Bmp | ImageFormat::WebP
        ),
        "Choose a PNG, JPEG, BMP or WebP."
    );
    let meta = metadata(path)?;
    ensure!(
        meta.is_file() && (1..=256 << 20).contains(&meta.len()),
        "Choose a nonempty local image up to 256 MiB."
    );
    let file = File::options()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .open(path)?;
    ensure!(
        file.metadata()?.len() == meta.len(),
        "Image changed during import."
    );
    Ok((file, format))
}

pub fn folder(path: &Path) -> Result<()> {
    ensure!(metadata(path)?.is_dir(), "Choose an output folder.");
    Ok(())
}

pub fn base_name(name: &str, extension: &str) -> Result<String> {
    let mut name = name.trim();
    if let Some((stem, suffix)) = name.rsplit_once('.')
        && suffix.eq_ignore_ascii_case(extension)
    {
        name = stem;
    }
    let stem = name
        .split('.')
        .next()
        .unwrap_or_default()
        .trim()
        .to_ascii_uppercase();
    ensure!(
        (1..=80).contains(&name.encode_utf16().count())
            && !name.ends_with(['.', ' '])
            && !name.contains(['\\', '/', ':', '*', '?', '"', '<', '>', '|'])
            && !name.chars().any(char::is_control)
            && !matches!(
                stem.as_str(),
                "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
            )
            && !["COM", "LPT"]
                .iter()
                .any(|prefix| stem.strip_prefix(prefix).is_some_and(|n| matches!(
                    n,
                    "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
                ))),
        "Enter a file name without a path or reserved Windows characters."
    );
    Ok(name.to_owned())
}
