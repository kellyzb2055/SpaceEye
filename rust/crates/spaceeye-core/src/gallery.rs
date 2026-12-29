use crate::localization::{t, Language};

/// Kind of view shown in the gallery.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViewKind {
    FullDisk,
    Region,
    Custom,
}

/// Filter option for the gallery.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ViewFilter {
    #[default]
    All,
    FullDisk,
    Region,
    Custom,
}

pub const VIEW_FILTERS: [ViewFilter; 4] = [
    ViewFilter::All,
    ViewFilter::FullDisk,
    ViewFilter::Region,
    ViewFilter::Custom,
];

impl ViewFilter {
    pub fn label(self, lang: Language) -> &'static str {
        match self {
            ViewFilter::All => t(lang, "All"),
            ViewFilter::FullDisk => t(lang, "Full disk"),
            ViewFilter::Region => t(lang, "Regions"),
            ViewFilter::Custom => t(lang, "Custom"),
        }
    }

    pub fn matches(self, kind: ViewKind) -> bool {
        match self {
            ViewFilter::All => true,
            ViewFilter::FullDisk => kind == ViewKind::FullDisk,
            ViewFilter::Region => kind == ViewKind::Region,
            ViewFilter::Custom => kind == ViewKind::Custom,
        }
    }
}

/// Current status of the active desktop wallpaper.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ViewStatusKind {
    #[default]
    None,
    Live,
    Working,
    Backup,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ViewStatus {
    pub kind: ViewStatusKind,
    pub text: String,
}
