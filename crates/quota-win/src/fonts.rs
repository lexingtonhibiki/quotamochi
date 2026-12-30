use std::{
    env, io,
    path::{Path, PathBuf},
    ptr, slice,
    sync::OnceLock,
};

use windows_sys::Win32::{
    Foundation::{CloseHandle, GENERIC_READ, INVALID_HANDLE_VALUE},
    Storage::FileSystem::{CreateFileW, GetFileSizeEx, FILE_SHARE_READ, OPEN_EXISTING},
    System::Memory::{CreateFileMappingW, MapViewOfFile, FILE_MAP_READ, PAGE_READONLY},
};

/// Canonical language index order matching `quota_core::config::Language::to_u8()`.
pub const LANG_ZH_CN: u8 = 0;
pub const LANG_ZH_TW: u8 = 1;
pub const LANG_EN: u8 = 2;
pub const LANG_JA: u8 = 3;
pub const LANG_KO: u8 = 4;

/// A zero-copy memory-mapped Windows font face (read-only `MapViewOfFile`).
#[derive(Clone, Copy, Debug)]
pub struct MappedFont {
    pub name: &'static str,
    pub bytes: &'static [u8],
    pub index: u32,
}

/// Locale and dynamic cross-script demand descriptor for [`load_for`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct FontRequest {
    /// Language index (`0=zh-CN, 1=zh-TW, 2=en, 3=ja, 4=ko, 5=ru, 6=de, 7=fr, 8=es, 9=pt-BR`).
    pub lang_idx: u8,
    /// Dynamic labels contain Han ideographs (or fullwidth CJK punctuation).
    pub extra_han: bool,
    /// Dynamic labels contain Hiragana or Katakana.
    pub extra_kana: bool,
    /// Dynamic labels contain Hangul syllables or Jamo.
    pub extra_hangul: bool,
    /// Include `seguisym.ttf` as tail symbol fallback when requested.
    pub include_symbols: bool,
}

impl FontRequest {
    pub const fn for_language(lang_idx: u8) -> Self {
        Self {
            lang_idx,
            extra_han: false,
            extra_kana: false,
            extra_hangul: false,
            include_symbols: false,
        }
    }

    /// Scans visible dynamic text (such as account nicknames or credit-pool labels)
    /// and enables on-demand script fallbacks so mixed-script text never renders as tofu.
    pub fn with_scanned_text<'a>(mut self, texts: impl IntoIterator<Item = &'a str>) -> Self {
        for text in texts {
            let (han, kana, hangul) = scan_scripts(text);
            self.extra_han |= han;
            self.extra_kana |= kana;
            self.extra_hangul |= hangul;
            if self.extra_han && self.extra_kana && self.extra_hangul {
                break;
            }
        }
        self
    }

    pub const fn with_symbols(mut self, include: bool) -> Self {
        self.include_symbols = include;
        self
    }
}

/// Lazily mapped font faces for a specific locale and script demand.
///
/// Unrequested CJK font files are never opened or memory-mapped; Latin/Cyrillic
/// locales map only the ~2.6 MB core Windows UI fonts (`segoeui`, `seguisb`,
/// `bahnschrift`, `consola`).
#[derive(Clone, Debug)]
pub struct FontSet {
    pub segoe: Option<MappedFont>,
    pub segoe_semibold: Option<MappedFont>,
    pub bahnschrift: Option<MappedFont>,
    pub mono: Option<MappedFont>,
    /// Ordered locale + on-demand cross-script fallback faces (regular weight).
    pub fallbacks: Vec<MappedFont>,
    /// Ordered locale + on-demand cross-script fallback faces (semibold/bold weight).
    pub bold_fallbacks: Vec<MappedFont>,
    pub symbols: Option<MappedFont>,
}

/// Legacy compatibility struct kept while callers transition to [`load_for`].
pub struct Fonts {
    pub segoe: Option<&'static [u8]>,
    pub segoe_semibold: Option<&'static [u8]>,
    pub cjk_bold: Option<&'static [u8]>,
    pub bahnschrift: Option<&'static [u8]>,
    pub cjk: &'static [u8],
    pub cjk_index: u32,
    pub consolas: Option<&'static [u8]>,
}

/// Resolves the Windows Fonts directory dynamically from `%WINDIR%\Fonts`
/// (falling back to `C:\Windows\Fonts`).
pub fn fonts_dir() -> PathBuf {
    fonts_dir_from(env::var_os("WINDIR").as_deref())
}

fn fonts_dir_from(windir: Option<&std::ffi::OsStr>) -> PathBuf {
    windir
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"))
        .join("Fonts")
}

/// Scans `text` for `(has_han, has_kana, has_hangul)` in a single zero-allocation pass.
pub fn scan_scripts(text: &str) -> (bool, bool, bool) {
    let (mut han, mut kana, mut hangul) = (false, false, false);
    for ch in text.chars() {
        let code = ch as u32;
        if matches!(
            code,
            0x3040..=0x30FF | 0x31F0..=0x31FF | 0xFF65..=0xFF9F
        ) {
            kana = true;
        } else if matches!(
            code,
            0xAC00..=0xD7AF | 0x1100..=0x11FF | 0x3130..=0x318F | 0xA960..=0xA97F | 0xD7B0..=0xD7FF
        ) {
            hangul = true;
        } else if matches!(
            code,
            0x4E00..=0x9FFF
                | 0x3400..=0x4DBF
                | 0xF900..=0xFAFF
                | 0x20000..=0x2FA1F
                | 0x3000..=0x303F
                | 0xFF01..=0xFF60
        ) {
            han = true;
        }
        if han && kana && hangul {
            break;
        }
    }
    (han, kana, hangul)
}

/// Convenience wrapper for [`load_for`] taking raw language index and script flags.
pub fn load_for_locale(
    lang_idx: u8,
    extra_han: bool,
    extra_kana: bool,
    extra_hangul: bool,
) -> FontSet {
    load_for(FontRequest {
        lang_idx,
        extra_han,
        extra_kana,
        extra_hangul,
        include_symbols: false,
    })
}

/// Loads only the Windows fonts required by `request`.
///
/// Every font face is individually `OnceLock`-cached via read-only `MapViewOfFile`,
/// and missing system fonts (including `msyh.ttc` on stripped/non-CN SKUs) are
/// gracefully skipped rather than failing startup.
pub fn load_for(request: FontRequest) -> FontSet {
    let mut fallbacks = Vec::new();
    let mut bold_fallbacks = Vec::new();

    match request.lang_idx {
        LANG_ZH_CN => {
            push_unique(&mut fallbacks, zh_cn_regular());
            push_unique(&mut bold_fallbacks, zh_cn_bold());
            if request.extra_kana && fallbacks.is_empty() {
                push_unique(&mut fallbacks, ja_regular());
                push_unique(&mut bold_fallbacks, ja_semibold());
            }
            if request.extra_hangul {
                push_unique(&mut fallbacks, ko_regular());
                push_unique(&mut bold_fallbacks, ko_bold());
            }
        }
        LANG_ZH_TW => {
            push_unique(&mut fallbacks, zh_tw_regular());
            push_unique(&mut bold_fallbacks, zh_tw_bold());
            if request.extra_kana && fallbacks.is_empty() {
                push_unique(&mut fallbacks, ja_regular());
                push_unique(&mut bold_fallbacks, ja_semibold());
            }
            if request.extra_hangul {
                push_unique(&mut fallbacks, ko_regular());
                push_unique(&mut bold_fallbacks, ko_bold());
            }
        }
        LANG_JA => {
            push_unique(&mut fallbacks, ja_regular());
            push_unique(&mut bold_fallbacks, ja_semibold());
            if request.extra_han {
                push_unique(&mut fallbacks, zh_cn_regular());
                push_unique(&mut bold_fallbacks, zh_cn_bold());
            }
            if request.extra_hangul {
                push_unique(&mut fallbacks, ko_regular());
                push_unique(&mut bold_fallbacks, ko_bold());
            }
        }
        LANG_KO => {
            push_unique(&mut fallbacks, ko_regular());
            push_unique(&mut bold_fallbacks, ko_bold());
            if request.extra_han {
                push_unique(&mut fallbacks, zh_cn_regular());
                push_unique(&mut bold_fallbacks, zh_cn_bold());
            }
            if request.extra_kana {
                push_unique(&mut fallbacks, ja_regular());
                push_unique(&mut bold_fallbacks, ja_semibold());
            }
        }
        _ => {
            if request.extra_kana {
                push_unique(&mut fallbacks, ja_regular());
                push_unique(&mut bold_fallbacks, ja_semibold());
            }
            if request.extra_han {
                push_unique(&mut fallbacks, zh_cn_regular());
                push_unique(&mut bold_fallbacks, zh_cn_bold());
            }
            if request.extra_hangul {
                push_unique(&mut fallbacks, ko_regular());
                push_unique(&mut bold_fallbacks, ko_bold());
            }
        }
    }

    FontSet {
        segoe: segoe_regular(),
        segoe_semibold: segoe_semibold(),
        bahnschrift: bahnschrift(),
        mono: mono(),
        fallbacks,
        bold_fallbacks,
        symbols: request.include_symbols.then(symbols).flatten(),
    }
}

pub fn segoe_regular() -> Option<MappedFont> {
    static FONT: OnceLock<Option<MappedFont>> = OnceLock::new();
    *FONT.get_or_init(|| map_first(&[("Segoe UI", "segoeui.ttf", 0)]))
}

pub fn segoe_semibold() -> Option<MappedFont> {
    static FONT: OnceLock<Option<MappedFont>> = OnceLock::new();
    *FONT.get_or_init(|| {
        map_first(&[
            ("Segoe UI Semibold", "seguisb.ttf", 0),
            ("Segoe UI Bold", "segoeuib.ttf", 0),
        ])
    })
}

pub fn segoe_bold() -> Option<MappedFont> {
    static FONT: OnceLock<Option<MappedFont>> = OnceLock::new();
    *FONT.get_or_init(|| map_first(&[("Segoe UI Bold", "segoeuib.ttf", 0)]))
}

pub fn segoe_light() -> Option<MappedFont> {
    static FONT: OnceLock<Option<MappedFont>> = OnceLock::new();
    *FONT.get_or_init(|| map_first(&[("Segoe UI Light", "segoeuil.ttf", 0)]))
}

pub fn bahnschrift() -> Option<MappedFont> {
    static FONT: OnceLock<Option<MappedFont>> = OnceLock::new();
    *FONT.get_or_init(|| map_first(&[("Bahnschrift", "bahnschrift.ttf", 0)]))
}

pub fn mono() -> Option<MappedFont> {
    static FONT: OnceLock<Option<MappedFont>> = OnceLock::new();
    *FONT.get_or_init(|| {
        map_first(&[
            ("Cascadia Mono", "CascadiaMono.ttf", 0),
            ("Consolas", "consola.ttf", 0),
        ])
    })
}

pub fn zh_cn_regular() -> Option<MappedFont> {
    static FONT: OnceLock<Option<MappedFont>> = OnceLock::new();
    *FONT.get_or_init(|| {
        map_first(&[
            ("Microsoft YaHei UI", "msyh.ttc", 1),
            ("SimHei", "simhei.ttf", 0),
        ])
    })
}

pub fn zh_cn_bold() -> Option<MappedFont> {
    static FONT: OnceLock<Option<MappedFont>> = OnceLock::new();
    *FONT.get_or_init(|| map_first(&[("Microsoft YaHei UI Bold", "msyhbd.ttc", 1)]))
}

pub fn zh_tw_regular() -> Option<MappedFont> {
    static FONT: OnceLock<Option<MappedFont>> = OnceLock::new();
    *FONT.get_or_init(|| {
        map_first(&[("Microsoft JhengHei UI", "msjh.ttc", 1)]).or_else(zh_cn_regular)
    })
}

pub fn zh_tw_bold() -> Option<MappedFont> {
    static FONT: OnceLock<Option<MappedFont>> = OnceLock::new();
    *FONT.get_or_init(|| {
        map_first(&[("Microsoft JhengHei UI Bold", "msjhbd.ttc", 1)]).or_else(zh_cn_bold)
    })
}

pub fn ja_regular() -> Option<MappedFont> {
    static FONT: OnceLock<Option<MappedFont>> = OnceLock::new();
    *FONT.get_or_init(|| {
        map_first(&[
            ("Yu Gothic UI Regular", "YuGothM.ttc", 1),
            ("Yu Gothic UI Semilight", "YuGothR.ttc", 1),
            ("Meiryo", "meiryo.ttc", 0),
            ("MS UI Gothic", "msgothic.ttc", 1),
        ])
    })
}

pub fn ja_semibold() -> Option<MappedFont> {
    static FONT: OnceLock<Option<MappedFont>> = OnceLock::new();
    *FONT.get_or_init(|| {
        map_first(&[
            ("Yu Gothic UI Semibold", "YuGothB.ttc", 2),
            ("Yu Gothic UI Bold", "YuGothB.ttc", 1),
            ("Meiryo Bold", "meiryob.ttc", 0),
        ])
    })
}

pub fn ko_regular() -> Option<MappedFont> {
    static FONT: OnceLock<Option<MappedFont>> = OnceLock::new();
    *FONT.get_or_init(|| map_first(&[("Malgun Gothic", "malgun.ttf", 0)]))
}

pub fn ko_bold() -> Option<MappedFont> {
    static FONT: OnceLock<Option<MappedFont>> = OnceLock::new();
    *FONT.get_or_init(|| map_first(&[("Malgun Gothic Bold", "malgunbd.ttf", 0)]))
}

pub fn symbols() -> Option<MappedFont> {
    static FONT: OnceLock<Option<MappedFont>> = OnceLock::new();
    *FONT.get_or_init(|| map_first(&[("Segoe UI Symbol", "seguisym.ttf", 0)]))
}

/// Legacy compatibility entry point; new callers should use [`load_for`] or [`load_for_locale`].
pub fn load() -> io::Result<&'static Fonts> {
    static FONTS: OnceLock<io::Result<Fonts>> = OnceLock::new();
    FONTS
        .get_or_init(|| {
            let cjk = zh_cn_regular()
                .or_else(segoe_regular)
                .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "No Windows UI font found"))?;
            Ok(Fonts {
                cjk: cjk.bytes,
                cjk_index: cjk.index,
                segoe: segoe_regular().map(|f| f.bytes),
                segoe_semibold: segoe_semibold().map(|f| f.bytes),
                cjk_bold: zh_cn_bold().map(|f| f.bytes),
                bahnschrift: bahnschrift().map(|f| f.bytes),
                consolas: mono().map(|f| f.bytes),
            })
        })
        .as_ref()
        .map_err(|error| io::Error::from_raw_os_error(error.raw_os_error().unwrap_or(13)))
}

fn push_unique(list: &mut Vec<MappedFont>, font: Option<MappedFont>) {
    if let Some(font) = font {
        if !list.iter().any(|existing| existing.name == font.name) {
            list.push(font);
        }
    }
}

fn map_first(candidates: &[(&'static str, &str, u32)]) -> Option<MappedFont> {
    map_first_in(&fonts_dir(), candidates)
}

fn map_first_in(dir: &Path, candidates: &[(&'static str, &str, u32)]) -> Option<MappedFont> {
    for &(name, file_name, preferred_index) in candidates {
        let path = dir.join(file_name);
        if let Ok(bytes) = map(&path) {
            return Some(MappedFont {
                name,
                bytes,
                index: safe_face_index(bytes, preferred_index),
            });
        }
    }
    None
}

/// Validates a TTC face index against the TrueType Collection header (`ttcf`)
/// so a stripped or non-standard font file can never cause an out-of-range face index.
fn safe_face_index(bytes: &[u8], preferred_index: u32) -> u32 {
    if preferred_index == 0 {
        return 0;
    }
    if bytes.len() >= 12 && &bytes[..4] == b"ttcf" {
        let count = u32::from_be_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]);
        if preferred_index < count {
            return preferred_index;
        }
    }
    0
}

fn map(path: &Path) -> io::Result<&'static [u8]> {
    unsafe {
        let file = CreateFileW(
            crate::wide(path).as_ptr(),
            GENERIC_READ,
            FILE_SHARE_READ,
            ptr::null(),
            OPEN_EXISTING,
            0,
            ptr::null_mut(),
        );
        if file == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        let result = (|| {
            let mut size = 0;
            if GetFileSizeEx(file, &mut size) == 0 {
                return Err(io::Error::last_os_error());
            }
            if !(1..=isize::MAX as i64).contains(&size) {
                return Err(io::ErrorKind::InvalidData.into());
            }
            let mapping = CreateFileMappingW(file, ptr::null(), PAGE_READONLY, 0, 0, ptr::null());
            if mapping.is_null() {
                return Err(io::Error::last_os_error());
            }
            let address = MapViewOfFile(mapping, FILE_MAP_READ, 0, 0, 0).Value;
            if address.is_null() {
                let error = io::Error::last_os_error();
                CloseHandle(mapping);
                return Err(error);
            }
            // The read-only section handle and view stay live until process exit.
            Ok(slice::from_raw_parts(address.cast(), size as usize))
        })();
        CloseHandle(file);
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsStr;

    #[test]
    fn resolves_windir_dynamically_with_fallback() {
        assert_eq!(
            fonts_dir_from(Some(OsStr::new(r"D:\WinOS"))),
            PathBuf::from(r"D:\WinOS\Fonts")
        );
        assert_eq!(
            fonts_dir_from(Some(OsStr::new(""))),
            PathBuf::from(r"C:\Windows\Fonts")
        );
        assert_eq!(fonts_dir_from(None), PathBuf::from(r"C:\Windows\Fonts"));
        assert!(fonts_dir().is_dir());
    }

    #[test]
    fn latin_and_cyrillic_locales_map_only_core_ui_fonts_without_cjk() {
        for lang in [LANG_EN, 5, 6, 7, 8, 9] {
            let set = load_for_locale(lang, false, false, false);
            assert!(set.segoe.is_some());
            assert!(set.fallbacks.is_empty(), "lang {lang} should map 0 CJK fonts");
            assert!(set.bold_fallbacks.is_empty());
            assert!(set.symbols.is_none());
            let total_bytes: usize = [set.segoe, set.segoe_semibold, set.bahnschrift, set.mono]
                .into_iter()
                .flatten()
                .map(|f| f.bytes.len())
                .sum();
            assert!(
                total_bytes < 4 * 1024 * 1024,
                "core UI fonts should stay compact (~2.6 MB), got {total_bytes}"
            );
        }
    }

    #[test]
    fn cjk_locales_and_cross_script_scan_select_exact_faces() {
        assert_eq!(scan_scripts("Codex · 72% · Кириллица"), (false, false, false));
        assert_eq!(scan_scripts("工作账号"), (true, false, false));
        assert_eq!(scan_scripts("アカウント"), (false, true, false));
        assert_eq!(scan_scripts("한국어 계정"), (false, false, true));

        let dir = fonts_dir();
        let zh_cn = load_for_locale(LANG_ZH_CN, false, false, false);
        if dir.join("msyh.ttc").is_file() {
            assert_eq!(zh_cn.fallbacks[0].name, "Microsoft YaHei UI");
            assert_eq!(zh_cn.fallbacks[0].index, 1);
            assert_eq!(zh_cn.fallbacks.len(), 1);
        }

        let zh_tw = load_for_locale(LANG_ZH_TW, false, false, false);
        if dir.join("msjh.ttc").is_file() {
            assert_eq!(zh_tw.fallbacks[0].name, "Microsoft JhengHei UI");
            assert_eq!(zh_tw.fallbacks[0].index, 1);
            assert_eq!(zh_tw.fallbacks.len(), 1);
        }

        let ja = load_for_locale(LANG_JA, false, false, false);
        if dir.join("YuGothM.ttc").is_file() {
            assert_eq!(ja.fallbacks[0].name, "Yu Gothic UI Regular");
            assert_eq!(ja.fallbacks[0].index, 1);
            assert_eq!(ja.fallbacks.len(), 1);
            if dir.join("YuGothB.ttc").is_file() {
                assert_eq!(ja.bold_fallbacks[0].name, "Yu Gothic UI Semibold");
                assert_eq!(ja.bold_fallbacks[0].index, 2);
            }
        }

        let ko = load_for_locale(LANG_KO, false, false, false);
        if dir.join("malgun.ttf").is_file() {
            assert_eq!(ko.fallbacks[0].name, "Malgun Gothic");
            assert_eq!(ko.fallbacks[0].index, 0);
            assert_eq!(ko.fallbacks.len(), 1);
        }

        // Mixed-script account nicknames in English pull exact scripts on demand.
        let mixed = load_for(
            FontRequest::for_language(LANG_EN)
                .with_scanned_text(["Team Alpha", "东京ノード", "서울"])
                .with_symbols(true),
        );
        assert!(mixed.fallbacks.len() >= 2);
        if dir.join("seguisym.ttf").is_file() {
            assert!(mixed.symbols.is_some());
        }
    }

    #[test]
    fn missing_font_directory_never_panics_and_ttc_index_is_clamped() {
        let missing = Path::new(r"Z:\definitely-nonexistent-fonts-dir-qm");
        assert!(map_first_in(missing, &[("Missing", "msyh.ttc", 1)]).is_none());
        let fake_ttc_2 = [b't', b't', b'c', b'f', 0, 1, 0, 0, 0, 0, 0, 2];
        assert_eq!(safe_face_index(&fake_ttc_2, 1), 1);
        assert_eq!(safe_face_index(&fake_ttc_2, 2), 0);
        assert_eq!(safe_face_index(b"\x00\x01\x00\x00", 1), 0);
    }

    #[test]
    fn maps_windows_fonts_without_copying() {
        let yahei = fonts_dir().join("msyh.ttc").is_file();
        let fonts = load().unwrap();
        assert!(!fonts.cjk.is_empty());
        if yahei {
            assert_eq!(fonts.cjk_index, 1);
        }
        assert!(std::ptr::eq(fonts, load().unwrap()));
        for (name, bytes) in [
            ("segoeui.ttf", fonts.segoe),
            ("consola.ttf", fonts.consolas),
        ] {
            if fonts_dir().join(name).is_file() {
                assert!(!bytes.unwrap().is_empty());
            }
        }
    }
}
