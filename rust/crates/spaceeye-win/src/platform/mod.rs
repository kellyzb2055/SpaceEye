//! Platform abstraction for monitor enumeration, desktop wallpapers,
//! Windows 11 system tray daemon, UI language detection, autostart,
//! and single-instance locking.

use spaceeye_core::display_targets::DisplayInfo;
use spaceeye_core::wallpaper_layout::DisplayGeometry;

#[derive(Debug, Clone)]
pub struct ConnectedDisplay {
    pub info: DisplayInfo,
    pub geometry: DisplayGeometry,
    pub monitor_index: usize,
}

#[cfg(windows)]
mod windows_impl;
#[cfg(windows)]
pub use windows_impl::*;

#[cfg(not(windows))]
mod stub_impl;
#[cfg(not(windows))]
pub use stub_impl::*;
