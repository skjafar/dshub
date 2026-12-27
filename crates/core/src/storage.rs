//! The application data folder: Profiles, recordings and logs.
use std::path::PathBuf;

/// The folder of DSHub, for all its applications. It must stay the same as
/// `eframe::storage_dir("DSHub")`, which the desktop application uses for its
/// settings; a test in `dshub` compares them.
pub fn storage_dir() -> Option<PathBuf> {
    if cfg!(target_os = "macos") {
        std::env::home_dir().map(|p| p.join("Library/Application Support/DSHub"))
    } else if cfg!(target_os = "windows") {
        roaming_folder().map(|p| p.join("DSHub").join("data"))
    } else {
        std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .or_else(|| std::env::home_dir().map(|p| p.join(".local").join("share")))
            .map(|p| p.join("dshub"))
    }
}

/// The roaming application data folder of the user.
#[cfg(windows)]
fn roaming_folder() -> Option<PathBuf> {
    use std::{ffi::OsString, os::windows::ffi::OsStringExt};
    use windows_sys::Win32::{
        Foundation::S_OK,
        System::Com::CoTaskMemFree,
        UI::Shell::{FOLDERID_RoamingAppData, SHGetKnownFolderPath, KF_FLAG_DONT_VERIFY},
    };
    let mut raw = std::ptr::null_mut();
    // SAFETY: Windows allocates the text and writes its address to `raw`.
    let result = unsafe {
        SHGetKnownFolderPath(
            &FOLDERID_RoamingAppData,
            KF_FLAG_DONT_VERIFY as u32,
            std::ptr::null_mut(),
            &mut raw,
        )
    };
    let folder = (result == S_OK && !raw.is_null()).then(|| {
        // SAFETY: after a success, `raw` is a text that ends with a zero.
        let text = unsafe {
            let length = (0..).take_while(|i| *raw.add(*i) != 0).count();
            std::slice::from_raw_parts(raw, length)
        };
        PathBuf::from(OsString::from_wide(text))
    });
    // SAFETY: Windows allocated this memory. A null address is permitted.
    unsafe { CoTaskMemFree(raw.cast()) };
    folder
}
#[cfg(not(windows))]
fn roaming_folder() -> Option<PathBuf> {
    None
}
