use crate::settings::FontChoice;
use cpui::{FontSet, FontSpec};
use std::{collections::HashSet, sync::OnceLock};

pub const RECOMMENDED_LATIN: &str = "Inter";
pub const RECOMMENDED_CJK: &str = "Noto Sans SC";
pub const RECOMMENDED_MONO: &str = "JetBrains Mono";
pub const MAX_FAMILY_CHARS: usize = 128;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Platform {
    Windows,
    #[cfg_attr(not(test), allow(dead_code))]
    MacOs,
    #[cfg_attr(not(test), allow(dead_code))]
    Linux,
}

impl Platform {
    pub const CURRENT: Self = if cfg!(target_os = "windows") {
        Self::Windows
    } else if cfg!(target_vendor = "apple") {
        Self::MacOs
    } else {
        Self::Linux
    };

    fn native_latin(self) -> &'static [&'static str] {
        match self {
            Self::Windows => &["Segoe UI"],
            Self::MacOs => &["SF Pro", "Helvetica Neue"],
            Self::Linux => &["sans-serif"],
        }
    }

    fn native_cjk(self) -> &'static [&'static str] {
        match self {
            Self::Windows => &["Microsoft YaHei UI", "Microsoft YaHei", "SimSun"],
            Self::MacOs => &["PingFang SC", "Hiragino Sans GB"],
            Self::Linux => &["sans-serif"],
        }
    }

    fn native_mono(self) -> &'static [&'static str] {
        match self {
            Self::Windows => &["Cascadia Mono", "Consolas"],
            Self::MacOs => &["SF Mono", "Menlo"],
            Self::Linux => &["monospace"],
        }
    }
}

/// Lowercases and removes spaces, hyphens and underscores, matching CPUI's own family deduplication.
pub fn normalize(name: &str) -> String {
    name.to_ascii_lowercase().replace([' ', '-', '_'], "")
}

/// Validates and trims a font family name for storage, matching, and listing.
pub fn sanitize_family(name: &str) -> Option<String> {
    let trimmed = name.trim();
    if trimmed.is_empty()
        || trimmed.starts_with('.')
        || trimmed.starts_with('@')
        || trimmed.chars().any(char::is_control)
        || trimmed.chars().count() > MAX_FAMILY_CHARS
    {
        return None;
    }
    Some(trimmed.to_owned())
}

/// Filters, sorts (case-insensitively), and deduplicates font family names by [`normalize`].
pub fn filter_families<'a>(names: impl IntoIterator<Item = &'a str>) -> Vec<String> {
    let mut families: Vec<String> = names.into_iter().filter_map(sanitize_family).collect();
    families.sort_by_cached_key(|name| (name.to_lowercase(), name.clone()));
    let mut seen = HashSet::with_capacity(families.len());
    families.retain(|name| seen.insert(normalize(name)));
    families
}

static FAMILIES: OnceLock<Vec<String>> = OnceLock::new();

/// Returns already-cached installed family names without triggering a directory scan.
pub fn cached_families() -> Option<Vec<String>> {
    FAMILIES.get().cloned()
}

/// Returns the installed system font families, scanning once via `cpui_render::installed_fonts()`
/// and caching for the lifetime of the process.
pub fn installed_families() -> &'static [String] {
    FAMILIES.get_or_init(|| {
        filter_families(
            cpui_render::installed_fonts()
                .iter()
                .map(|family| family.name.as_str()),
        )
    })
}

/// Matches a family name against `installed` using exact normalized equality (preventing CPUI's
/// Windows filename-prefix collisions such as `InterTight` matching `Inter`).
pub fn find_exact(installed: &[String], target: &str) -> Option<String> {
    let key = normalize(target);
    if key.is_empty() {
        return None;
    }
    installed
        .iter()
        .find(|family| normalize(family) == key)
        .cloned()
}

/// Resolved startup font state used both to construct CPUI's [`FontSet`] and to display the active
/// font summary in Settings.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ResolvedFonts {
    pub choice: FontChoice,
    pub ui: Vec<String>,
    pub mono: Vec<String>,
    pub unavailable: Option<String>,
    pub custom_active: Option<String>,
    active_latin: Option<String>,
    active_cjk: Option<String>,
}

impl ResolvedFonts {
    pub fn font_set(&self) -> FontSet {
        let mut set = FontSet::default();
        set.ui = self.ui.iter().cloned().map(FontSpec::Name).collect();
        set.mono = self.mono.iter().cloned().map(FontSpec::Name).collect();
        set.isolate_mono = true;
        set.cjk_language = Some("zh-CN".into());
        set
    }

    pub fn active_summary(&self) -> String {
        if let Some(custom) = &self.custom_active {
            return custom.clone();
        }
        match (&self.active_latin, &self.active_cjk) {
            (Some(latin), Some(cjk)) if latin != cjk => format!("{latin} · {cjk}"),
            (Some(name), _) | (_, Some(name)) => name.clone(),
            (None, None) => String::new(),
        }
    }

    /// Canonicalizes `choice` against `installed` for equality comparisons between startup and
    /// pending selections in Settings.
    pub fn same_choice(&self, candidate: &FontChoice, installed: Option<&[String]>) -> bool {
        canonical_choice(&self.choice, installed) == canonical_choice(candidate, installed)
    }
}

pub fn canonical_choice(choice: &FontChoice, installed: Option<&[String]>) -> FontChoice {
    match choice.clone().sanitized() {
        FontChoice::Recommended => FontChoice::Recommended,
        FontChoice::System => FontChoice::System,
        FontChoice::Family(name) => {
            if let Some(list) = installed
                && let Some(found) = find_exact(list, &name)
            {
                return FontChoice::Family(found);
            }
            FontChoice::Family(name)
        }
    }
}

/// Resolves the startup font set for the current system.
pub fn resolve_current(choice: &FontChoice) -> ResolvedFonts {
    resolve_with(choice, installed_families(), Platform::CURRENT)
}

/// Pure resolution function taking an injectable `installed` font list and `platform`.
pub fn resolve_with(
    choice: &FontChoice,
    installed: &[String],
    platform: Platform,
) -> ResolvedFonts {
    let choice = choice.clone().sanitized();
    let (latin, cjk) = if choice == FontChoice::System {
        (None, None)
    } else {
        (
            find_exact(installed, RECOMMENDED_LATIN),
            find_exact(installed, RECOMMENDED_CJK),
        )
    };
    let native_latin = platform
        .native_latin()
        .iter()
        .find_map(|name| find_exact(installed, name));
    let native_cjk = platform
        .native_cjk()
        .iter()
        .find_map(|name| find_exact(installed, name));
    let (custom_active, unavailable) = match &choice {
        FontChoice::Family(name) => match find_exact(installed, name) {
            Some(family) => (Some(family), None),
            None => (None, Some(name.clone())),
        },
        _ => (None, None),
    };

    // Different roles can resolve to the same canonical name, including the user's choice.
    let mut ui = Vec::new();
    for name in [&custom_active, &latin, &native_latin, &cjk, &native_cjk]
        .into_iter()
        .flatten()
    {
        if !ui.contains(name) {
            ui.push(name.clone());
        }
    }
    let mono = std::iter::once(RECOMMENDED_MONO)
        .chain(platform.native_mono().iter().copied())
        .filter_map(|name| find_exact(installed, name))
        .collect();

    ResolvedFonts {
        choice,
        ui,
        mono,
        unavailable,
        custom_active,
        active_latin: latin.or(native_latin),
        active_cjk: cjk.or(native_cjk),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list(names: &[&str]) -> Vec<String> {
        filter_families(names.iter().copied())
    }

    #[test]
    fn f01_clean_windows_falls_back_to_platform_native_roles() {
        let installed = list(&["Segoe UI", "Microsoft YaHei UI", "Consolas", "Arial"]);
        let resolved = resolve_with(&FontChoice::Recommended, &installed, Platform::Windows);
        assert_eq!(resolved.ui, ["Segoe UI", "Microsoft YaHei UI"]);
        assert_eq!(resolved.mono, ["Consolas"]);
        assert_eq!(resolved.active_summary(), "Segoe UI · Microsoft YaHei UI");
        assert!(resolved.unavailable.is_none());
        assert_eq!(resolved.font_set().cjk_language.as_deref(), Some("zh-CN"));
    }

    #[test]
    fn summary_only_names_fonts_found_on_this_machine() {
        for choice in [
            FontChoice::Recommended,
            FontChoice::System,
            FontChoice::Family("Missing".into()),
        ] {
            let latin = resolve_with(&choice, &list(&["Segoe UI", "Consolas"]), Platform::Windows);
            assert_eq!(latin.active_summary(), "Segoe UI");
            let cjk = resolve_with(&choice, &list(&["SimSun"]), Platform::Windows);
            assert_eq!(cjk.active_summary(), "SimSun");
            let empty = resolve_with(&choice, &[], Platform::Windows);
            assert!(empty.active_summary().is_empty());
        }
    }

    #[test]
    fn source_glyphs_are_independent_of_the_ui_font() {
        use cpui::{App, Ui};
        use cpui_test::{Harness, Setup};

        struct Sample(bool);
        impl App for Sample {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                ui.text("A𠀀中😀")
                    .when(self.0, |text| text.mono())
                    .selectable();
            }
        }
        let render = |choice, mono| {
            let fonts = resolve_current(&choice).font_set();
            let mut h = Harness::with(Setup::new().size(180, 48).fonts(fonts), Sample(mono));
            h.settle();
            h.snapshot().pixels.clone()
        };
        assert!(resolve_current(&FontChoice::System).font_set().isolate_mono);
        // Pixel verification requires SimSun-ExtB (preinstalled on Windows 10/11 desktops)
        // to supply U+20000 and distinguish UI-chain vs mono-chain fallback.
        let custom = FontChoice::Family("SimSun-ExtB".into());
        if resolve_current(&custom).unavailable.is_some() {
            eprintln!(
                "SKIP source_glyphs_are_independent_of_the_ui_font pixel check: SimSun-ExtB is not installed"
            );
            return;
        }
        assert!(render(FontChoice::System, false) != render(custom.clone(), false));
        assert!(render(FontChoice::System, true) == render(custom, true));
    }

    #[test]
    fn source_color_emoji_is_independent_of_the_ui_font() {
        use cpui::{App, Ui};
        use cpui_test::{Harness, Setup};

        // Minimal TrueType font with an empty COLR table mapping U+1F469 (👩), U+1F4BB (💻),
        // and U+1F600 (😀) to a blank glyph, enough for CPUI to classify it as a color emoji font
        // ahead of the platform emoji font for both single-code-point and ZWJ emoji.
        fn color_emoji_stub() -> &'static [u8] {
            static BYTES: OnceLock<Vec<u8>> = OnceLock::new();
            BYTES
                .get_or_init(|| {
                    let mut head = [0u8; 54];
                    head[0..4].copy_from_slice(&0x0001_0000u32.to_be_bytes());
                    head[12..16].copy_from_slice(&0x5F0F_3CF5u32.to_be_bytes());
                    head[18..20].copy_from_slice(&1000u16.to_be_bytes());
                    head[44..46].copy_from_slice(&8u16.to_be_bytes());
                    head[48..50].copy_from_slice(&2i16.to_be_bytes());

                    let mut hhea = [0u8; 36];
                    hhea[0..4].copy_from_slice(&0x0001_0000u32.to_be_bytes());
                    hhea[4..6].copy_from_slice(&800i16.to_be_bytes());
                    hhea[6..8].copy_from_slice(&(-200i16).to_be_bytes());
                    hhea[10..12].copy_from_slice(&500u16.to_be_bytes());
                    hhea[34..36].copy_from_slice(&2u16.to_be_bytes());

                    let mut maxp = [0u8; 32];
                    maxp[0..4].copy_from_slice(&0x0001_0000u32.to_be_bytes());
                    maxp[4..6].copy_from_slice(&2u16.to_be_bytes());

                    let hmtx = [500u16, 0, 500, 0]
                        .into_iter()
                        .flat_map(u16::to_be_bytes)
                        .collect::<Vec<_>>();
                    let mut cmap = Vec::with_capacity(64);
                    for v in [0u16, 1, 3, 10] {
                        cmap.extend_from_slice(&v.to_be_bytes());
                    }
                    cmap.extend_from_slice(&12u32.to_be_bytes());
                    for v in [12u16, 0] {
                        cmap.extend_from_slice(&v.to_be_bytes());
                    }
                    for v in [
                        52u32, 0, 3, 0x1F469, 0x1F469, 1, 0x1F4BB, 0x1F4BB, 1, 0x1F600, 0x1F600, 1,
                    ] {
                        cmap.extend_from_slice(&v.to_be_bytes());
                    }
                    let mut colr = Vec::with_capacity(14);
                    colr.extend_from_slice(&[0, 0, 0, 0]);
                    colr.extend_from_slice(&14u32.to_be_bytes());
                    colr.extend_from_slice(&14u32.to_be_bytes());
                    colr.extend_from_slice(&0u16.to_be_bytes());

                    let tables: [(&[u8; 4], &[u8]); 8] = [
                        (b"COLR", &colr),
                        (b"cmap", &cmap),
                        (b"glyf", &[0, 0]),
                        (b"head", &head),
                        (b"hhea", &hhea),
                        (b"hmtx", &hmtx),
                        (b"loca", &[0; 6]),
                        (b"maxp", &maxp),
                    ];
                    let mut out = Vec::new();
                    out.extend_from_slice(&0x0001_0000u32.to_be_bytes());
                    for v in [tables.len() as u16, 128, 3, 0] {
                        out.extend_from_slice(&v.to_be_bytes());
                    }
                    let mut offset = 12 + tables.len() * 16;
                    for (tag, data) in tables {
                        out.extend_from_slice(tag);
                        out.extend_from_slice(&0u32.to_be_bytes());
                        out.extend_from_slice(&(offset as u32).to_be_bytes());
                        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
                        offset += (data.len() + 3) & !3;
                    }
                    for (_, data) in tables {
                        out.extend_from_slice(data);
                        out.resize((out.len() + 3) & !3, 0);
                    }
                    out
                })
                .as_slice()
        }

        struct Sample {
            text: &'static str,
            mono: bool,
        }
        impl App for Sample {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                ui.text(self.text).when(self.mono, |text| text.mono());
            }
        }
        let render = |fonts, text, mono| {
            let mut h = Harness::with(
                Setup::new().size(72, 36).fonts(fonts),
                Sample { text, mono },
            );
            h.settle();
            h.snapshot().pixels.clone()
        };
        let base_fonts = resolve_current(&FontChoice::System).font_set();
        let mut unisolated = base_fonts.clone();
        unisolated.isolate_mono = false;
        unisolated.ui.insert(0, FontSpec::Bytes(color_emoji_stub()));
        let mut isolated = unisolated.clone();
        isolated.isolate_mono = true;

        for text in ["😀", "👩‍💻"] {
            let mono_base = render(base_fonts.clone(), text, true);
            let ui_base = render(base_fonts.clone(), text, false);
            // Without isolate_mono, the UI color emoji stub overrides the platform emoji in mono.
            assert!(
                mono_base != render(unisolated.clone(), text, true),
                "{text}"
            );
            // With isolate_mono, mono ignores the UI color emoji font while UI keeps using it.
            assert!(mono_base == render(isolated.clone(), text, true), "{text}");
            assert!(ui_base != render(isolated.clone(), text, false), "{text}");
        }

        // Drawing UI then mono in the same frame must not leak cached sequence glyphs across kinds.
        struct Combined;
        impl App for Combined {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                ui.column().children(|ui| {
                    ui.text("👩‍💻");
                    ui.text("👩‍💻").mono();
                });
            }
        }
        let combined = |fonts| {
            let mut h = Harness::with(Setup::new().size(72, 72).fonts(fonts), Combined);
            h.settle();
            let frame = h.snapshot();
            let mid = frame.pixels.len() / 2;
            (frame.pixels[..mid].to_vec(), frame.pixels[mid..].to_vec())
        };
        let (base_top, base_bottom) = combined(base_fonts);
        let (iso_top, iso_bottom) = combined(isolated);
        assert!(
            base_top != iso_top,
            "UI row should use configured color emoji"
        );
        assert!(
            base_bottom == iso_bottom,
            "mono row should keep platform color emoji after UI row"
        );
    }

    #[test]
    fn f02_partial_and_full_recommended_respect_role_order_and_reject_prefix_collisions() {
        // Only Noto Sans SC + prefix-colliding "Inter Tight" (no real "Inter"):
        // Latin MUST use Segoe UI before Noto Sans SC, and Inter Tight MUST NOT match.
        let noto_only = list(&[
            "Inter Tight",
            "Interstate",
            "Noto Sans SC",
            "Segoe UI",
            "Microsoft YaHei UI",
            "Cascadia Mono",
            "Consolas",
        ]);
        let r = resolve_with(&FontChoice::Recommended, &noto_only, Platform::Windows);
        assert_eq!(
            r.ui,
            ["Segoe UI", "Noto Sans SC", "Microsoft YaHei UI"],
            "Latin must stay on Segoe UI ahead of Noto Sans SC"
        );
        assert_eq!(r.mono, ["Cascadia Mono", "Consolas"]);
        assert_eq!(r.active_summary(), "Segoe UI · Noto Sans SC");

        // Only Inter installed:
        let inter_only = list(&["Inter", "Segoe UI", "Microsoft YaHei UI", "Consolas"]);
        let r = resolve_with(&FontChoice::Recommended, &inter_only, Platform::Windows);
        assert_eq!(r.ui, ["Inter", "Segoe UI", "Microsoft YaHei UI"]);
        assert_eq!(r.mono, ["Consolas"]);
        assert_eq!(r.active_summary(), "Inter · Microsoft YaHei UI");

        // All three recommended fonts installed:
        let all = list(&[
            "Inter",
            "Noto Sans SC",
            "JetBrains Mono",
            "Segoe UI",
            "Microsoft YaHei UI",
            "Cascadia Mono",
            "Consolas",
        ]);
        let r = resolve_with(&FontChoice::Recommended, &all, Platform::Windows);
        assert_eq!(
            r.ui,
            ["Inter", "Segoe UI", "Noto Sans SC", "Microsoft YaHei UI"]
        );
        assert_eq!(r.mono, ["JetBrains Mono", "Cascadia Mono", "Consolas"]);
        assert_eq!(r.active_summary(), "Inter · Noto Sans SC");
    }

    #[test]
    fn f03_system_choice_bypasses_recommended_ui_but_keeps_mono_rule() {
        let all = list(&[
            "Inter",
            "Noto Sans SC",
            "JetBrains Mono",
            "Segoe UI",
            "Microsoft YaHei UI",
            "Cascadia Mono",
            "Consolas",
        ]);
        let r = resolve_with(&FontChoice::System, &all, Platform::Windows);
        assert_eq!(r.ui, ["Segoe UI", "Microsoft YaHei UI"]);
        assert_eq!(r.mono, ["JetBrains Mono", "Cascadia Mono", "Consolas"]);
        assert_eq!(r.active_summary(), "Segoe UI · Microsoft YaHei UI");
    }

    #[test]
    fn f04_custom_font_preserves_primary_and_role_ordered_fallback_without_duplicates() {
        let installed = list(&[
            "Noto Sans SC",
            "JetBrains Mono",
            "Segoe UI",
            "Microsoft YaHei UI",
            "SimSun",
            "KaiTi",
            "Consolas",
        ]);

        // Choosing Segoe UI deduplicates Segoe UI and keeps Noto Sans SC for Chinese.
        let segoe = resolve_with(
            &FontChoice::Family("segoe ui".into()),
            &installed,
            Platform::Windows,
        );
        assert_eq!(segoe.ui, ["Segoe UI", "Noto Sans SC", "Microsoft YaHei UI"]);
        assert_eq!(segoe.custom_active.as_deref(), Some("Segoe UI"));
        assert_eq!(segoe.mono, ["JetBrains Mono", "Consolas"]);

        // Choosing a CJK font when Inter is absent still falls back to Segoe UI before Noto Sans SC.
        let kaiti = resolve_with(
            &FontChoice::Family("KaiTi".into()),
            &installed,
            Platform::Windows,
        );
        assert_eq!(
            kaiti.ui,
            ["KaiTi", "Segoe UI", "Noto Sans SC", "Microsoft YaHei UI"]
        );
        assert_eq!(kaiti.custom_active.as_deref(), Some("KaiTi"));
    }

    #[test]
    fn f05_unavailable_custom_font_falls_back_to_recommended_and_records_missing_name() {
        let installed = list(&["Noto Sans SC", "Segoe UI", "Microsoft YaHei UI", "Consolas"]);
        let r = resolve_with(
            &FontChoice::Family("MyDeletedFont".into()),
            &installed,
            Platform::Windows,
        );
        assert_eq!(r.unavailable.as_deref(), Some("MyDeletedFont"));
        assert!(r.custom_active.is_none());
        assert_eq!(r.ui, ["Segoe UI", "Noto Sans SC", "Microsoft YaHei UI"]);
        assert_eq!(r.active_summary(), "Segoe UI · Noto Sans SC");
    }

    #[test]
    fn cross_platform_macos_mapping_follows_the_same_rules() {
        let installed = list(&["Inter", "SF Pro", "PingFang SC", "SF Mono", "Menlo"]);
        let rec = resolve_with(&FontChoice::Recommended, &installed, Platform::MacOs);
        assert_eq!(rec.ui, ["Inter", "SF Pro", "PingFang SC"]);
        assert_eq!(rec.mono, ["SF Mono", "Menlo"]);

        let sys = resolve_with(&FontChoice::System, &installed, Platform::MacOs);
        assert_eq!(sys.ui, ["SF Pro", "PingFang SC"]);
    }

    #[test]
    fn filter_families_drops_empty_internal_control_and_overlong_names_and_deduplicates() {
        let overlong = "A".repeat(MAX_FAMILY_CHARS + 1);
        let filtered = filter_families([
            "",
            "   ",
            ".SF NS",
            "@SimSun",
            "Bad\nName",
            overlong.as_str(),
            "Segoe-UI",
            "Segoe UI",
            "arial",
            "SimSun",
        ]);
        assert_eq!(filtered, ["arial", "Segoe UI", "SimSun"]);
    }

    #[test]
    fn f10_repository_contains_no_bundled_font_files() {
        const FORBIDDEN: &[&str] = &["ttf", "otf", "ttc", "otc", "woff", "woff2", "eot"];
        fn scan(dir: &std::path::Path) {
            for entry in std::fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    if let Some(name) = path.file_name().and_then(|n| n.to_str())
                        && matches!(name, ".git" | "target")
                    {
                        continue;
                    }
                    scan(&path);
                } else if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
                    assert!(
                        !FORBIDDEN.iter().any(|f| ext.eq_ignore_ascii_case(f)),
                        "forbidden font file in repository: {}",
                        path.display()
                    );
                }
            }
        }
        scan(std::path::Path::new(env!("CARGO_MANIFEST_DIR")));
    }
}
