use serde::{Deserialize, Serialize};

/// Supported UI languages matching `src/shared/localization.ts`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Language {
    #[default]
    En,
    ZhHans,
}

impl Language {
    /// Detects the preferred language from a locale tag such as `"zh-CN"` or `"en-US"`.
    pub fn from_locale(tag: &str) -> Self {
        let lower = tag.trim().to_ascii_lowercase();
        if lower.starts_with("zh") {
            Self::ZhHans
        } else {
            Self::En
        }
    }

    /// Best-effort detection from environment variables.
    pub fn detect_system() -> Self {
        for key in ["SPACEEYE_LANG", "LC_ALL", "LC_MESSAGES", "LANG"] {
            if let Ok(val) = std::env::var(key) {
                if !val.is_empty() {
                    return Self::from_locale(&val);
                }
            }
        }
        Self::En
    }
}

/// Translates a UI string key into the target language.
pub fn t(lang: Language, key: &'static str) -> &'static str {
    if lang == Language::En {
        return key;
    }
    match key {
        "All" => "全部",
        "Full disk" => "全盘",
        "Regions" => "区域",
        "Custom" => "自定义",
        "Gallery" => "图库",
        "Settings" => "设置",
        "Back" => "返回",
        "Refresh" => "立即刷新",
        "New View" => "新建视图",
        "Save" => "保存",
        "Cancel" => "取消",
        "Delete" => "删除",
        "Close" => "关闭",
        "Quit" => "退出 SpaceEye",
        "Show SpaceEye" => "显示 SpaceEye",
        "Start on login" => "随 Windows 启动",
        "Automatic updates" => "自动更新",
        "Displays" => "显示器",
        "All displays" => "所有显示器",
        "Selected displays" => "仅我选择的显示器",
        "Full disk size" => "全盘视图大小",
        "Custom {number}" => "自定义 {number}",
        "No view selected" => "为桌面选择一个视图",
        "Downloading…" => "正在下载最新图像…",
        "Updating wallpaper…" => "正在更新壁纸…",
        "Live" => "实时",
        "Backup" => "备份图像",
        "Create Custom View" => "新建自定义视图",
        "Source view" => "卫星",
        "Drag to select a region" => "拖移矩形以移动，或拖移控制点以调整大小。",
        "Get Started" => "开始使用",
        "Welcome to SpaceEye" => "欢迎使用 SpaceEye",
        "Live Earth from space, on your desktop." => "将来自太空的实时地球设为桌面壁纸。",
        "Version" => "版本",
        "Failed to load satellite views" => "无法加载卫星视图",
        "Retry" => "重试",
        "Loading satellite views…" => "正在加载视图…",
        "Updated just now" => "刚刚更新",
        "Updated {duration} ago" => "{duration}前更新",
        "next image any moment" => "下一张图像即将更新",
        "next image in about {duration}" => "下一张图像约 {duration}后更新",
        "{count} min" => "{count} 分钟",
        "{count} hr" => "{count} 小时",
        _ => key,
    }
}

/// Translates satellite view names from `src/shared/translations/zh_hans.ts`.
pub fn t_view_name<'a>(lang: Language, name: &'a str) -> &'a str {
    if lang == Language::En {
        return name;
    }
    match name {
        "Australia" => "澳大利亚",
        "Continental US" => "美国大陆",
        "East Asia" => "东亚",
        "Europe" => "欧洲",
        "Full Disk" => "全盘",
        "Middle East & South Asia" => "中东和南亚",
        "Northern Africa" => "非洲北部",
        "Northern Pacific" => "北太平洋",
        "Northern South America" => "南美洲北部",
        "Southeast Asia" => "东南亚",
        "Southern Africa" => "非洲南部",
        "Southern South America" => "南美洲南部",
        "Tropical Atlantic" => "热带大西洋",
        "Tropical Pacific" => "热带太平洋",
        "US West Coast" => "美国西海岸",
        _ => name,
    }
}

/// Translates a template string and substitutes `{name}` placeholders.
pub fn t_fmt(lang: Language, key: &'static str, args: &[(&str, &str)]) -> String {
    let mut out = t(lang, key).to_string();
    for (k, v) in args {
        out = out.replace(&format!("{{{k}}}"), v);
    }
    out
}

/// Formats a duration in minutes/hours matching original SpaceEye status bar.
pub fn format_duration(lang: Language, secs: u64) -> String {
    let mins = (secs / 60).max(1);
    if mins < 60 {
        t_fmt(lang, "{count} min", &[("count", &mins.to_string())])
    } else {
        let hrs = (mins + 30) / 60;
        t_fmt(lang, "{count} hr", &[("count", &hrs.to_string())])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_locale_detection_and_translation() {
        assert_eq!(Language::from_locale("zh-CN"), Language::ZhHans);
        assert_eq!(Language::from_locale("zh_Hans_SG"), Language::ZhHans);
        assert_eq!(Language::from_locale("en-US"), Language::En);
        assert_eq!(t(Language::ZhHans, "Settings"), "设置");
        assert_eq!(t(Language::ZhHans, "Full disk"), "全盘");
        assert_eq!(t_view_name(Language::ZhHans, "Continental US"), "美国大陆");
        assert_eq!(t_view_name(Language::ZhHans, "Tropical Atlantic"), "热带大西洋");
        assert_eq!(
            t_fmt(Language::ZhHans, "Custom {number}", &[("number", "3")]),
            "自定义 3"
        );
    }
}
