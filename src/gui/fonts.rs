//! The fonts of the system, listed by family and found by name, and those the
//! window draws with. egui draws a font it is handed the bytes of, and knows
//! nothing of the ones installed: the fontdb crate looks for them, where each
//! system keeps them.
//!
//! Design: `doc/architettura-editor.typ, <gui-font>`.
use eframe::egui::{FontData, FontDefinitions, FontFamily};
use fontdb::{Database, Family, Query};
use rsedit_core::FontFamily as SystemFamily;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

/// The fonts of the system known to have what a monospace font lacks, kind
/// by kind -- CJK, then symbols -- each with the files it may be in, in
/// order. Only fonts of monochrome glyphs, the only ones egui draws.
#[cfg(all(unix, not(target_os = "macos")))]
const SYSTEM_FONTS: &[&[&str]] = &[
    &[
        "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/google-noto-cjk/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/truetype/wqy/wqy-microhei.ttc",
        "/usr/share/fonts/wenquanyi/wqy-microhei/wqy-microhei.ttc",
    ],
    &[
        "/usr/share/fonts/truetype/noto/NotoSansSymbols2-Regular.ttf",
        "/usr/share/fonts/noto/NotoSansSymbols2-Regular.ttf",
        "/usr/share/fonts/google-noto/NotoSansSymbols2-Regular.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
        "/usr/share/fonts/TTF/DejaVuSans.ttf",
        "/usr/share/fonts/dejavu-sans-fonts/DejaVuSans.ttf",
    ],
];
#[cfg(target_os = "macos")]
const SYSTEM_FONTS: &[&[&str]] = &[
    &[
        "/System/Library/Fonts/Hiragino Sans GB.ttc",
        "/System/Library/Fonts/STHeiti Medium.ttc",
    ],
    &["/System/Library/Fonts/AppleSDGothicNeo.ttc"],
    &["/System/Library/Fonts/Apple Symbols.ttf"],
];
#[cfg(windows)]
const SYSTEM_FONTS: &[&[&str]] = &[
    &[
        r"C:\Windows\Fonts\msyh.ttc",
        r"C:\Windows\Fonts\msgothic.ttc",
        r"C:\Windows\Fonts\simsun.ttc",
    ],
    &[r"C:\Windows\Fonts\malgun.ttf"],
    &[r"C:\Windows\Fonts\seguisym.ttf"],
];
#[cfg(not(any(unix, windows)))]
const SYSTEM_FONTS: &[&[&str]] = &[];

/// Noto Sans Symbols 2, in the executable: the check marks, control pictures,
/// arrows and shapes that neither the fonts above nor egui's own may have,
/// whatever the system has installed. Its licence is beside it.
static SYMBOLS: &[u8] = include_bytes!("../../fonts/NotoSansSymbols2-Regular.ttf");

/// Returns the fallback fonts, in their order: FILES, as `--fallback-font`
/// gave them, then of each kind of SYSTEM the first file EXISTS finds.
pub(super) fn fallback_paths(
    files: &[PathBuf],
    system: &[&[&str]],
    exists: impl Fn(&Path) -> bool,
) -> Vec<PathBuf> {
    let found = system
        .iter()
        .filter_map(|kind| kind.iter().map(Path::new).find(|path| exists(path)));
    files
        .iter()
        .cloned()
        .chain(found.map(Path::to_path_buf))
        .collect()
}

/// Returns the fonts the window falls back on where its own has no glyph:
/// FILES, then the system's for CJK and symbols. A file of FILES that cannot
/// be read is an error; one of the system's, one font less.
pub(super) fn fallback_fonts(files: &[PathBuf]) -> std::io::Result<Vec<Arc<FontData>>> {
    let mut fonts = Vec::new();
    for path in fallback_paths(files, SYSTEM_FONTS, Path::exists) {
        match std::fs::read(&path) {
            Ok(bytes) => fonts.push(Arc::new(FontData::from_owned(bytes))),
            Err(error) if files.contains(&path) => return Err(error),
            Err(_) => {}
        }
    }
    Ok(fonts)
}

/// Returns egui's fonts with MAIN first among the monospace ones, when there
/// is one, and FALLBACKS after it, or after egui's first, in their order and
/// before egui's others; FALLBACKS also after the proportional ones, for the
/// menus. SYMBOLS is last in both, so that it draws only what no other font
/// has.
pub(super) fn font_definitions(
    main: Option<FontData>,
    fallbacks: &[Arc<FontData>],
) -> FontDefinitions {
    let mut fonts = FontDefinitions::default();
    let monospace = fonts.families.entry(FontFamily::Monospace).or_default();
    if let Some(main) = main {
        fonts.font_data.insert("user-mono".into(), main.into());
        monospace.insert(0, "user-mono".into());
    }
    let after = monospace.len().min(1);
    let mut names = Vec::new();
    for (index, font) in fallbacks.iter().enumerate() {
        let name = format!("fallback-{index}");
        fonts.font_data.insert(name.clone(), font.clone());
        monospace.insert(after + index, name.clone());
        names.push(name);
    }
    fonts
        .families
        .entry(FontFamily::Proportional)
        .or_default()
        .extend(names);
    fonts
        .font_data
        .insert("symbols".into(), FontData::from_static(SYMBOLS).into());
    for family in fonts.families.values_mut() {
        family.push("symbols".into());
    }
    fonts
}

/// Returns the fonts of the system, looked for at the first call: only their
/// names and where they are, not the fonts themselves.
fn system() -> &'static Database {
    static SYSTEM: OnceLock<Database> = OnceLock::new();
    SYSTEM.get_or_init(|| {
        let mut fonts = Database::new();
        fonts.load_system_fonts();
        fonts
    })
}

/// Returns the families of FONTS, sorted by name, each once: monospaced when
/// one of its faces is.
fn families_of(fonts: &Database) -> Vec<SystemFamily> {
    let mut families = BTreeMap::new();
    for face in fonts.faces() {
        // The first name is the English one, when the font has it.
        if let Some((name, _)) = face.families.first() {
            *families.entry(name.clone()).or_insert(false) |= face.monospaced;
        }
    }
    families
        .into_iter()
        .map(|(name, monospaced)| SystemFamily { name, monospaced })
        .collect()
}

/// Returns the families of the system: what `font-family-list` lists.
pub fn system_families() -> Vec<SystemFamily> {
    families_of(system())
}

/// Returns the font BYTES holds at INDEX, unless it is one egui cannot read:
/// egui panics on such a font when it is given to it, and the editor would go
/// down with the text not saved.
fn readable(bytes: Vec<u8>, index: u32) -> Option<FontData> {
    ttf_parser::Face::parse(&bytes, index).ok()?;
    let mut font = FontData::from_owned(bytes);
    font.index = index;
    Some(font)
}

/// Returns the font NAMED names in FONTS: the regular face of the family of
/// that name, in any case, in any of the languages the font gives it in; or
/// else what is in the file of that path, a leading `~` being the home
/// directory. `None` when there is neither, or egui cannot read it.
fn find_in(fonts: &Database, named: &str) -> Option<FontData> {
    let wanted = named.trim().to_lowercase();
    let family = fonts
        .faces()
        .flat_map(|face| &face.families)
        .find(|(name, _)| name.to_lowercase() == wanted)
        .map(|(name, _)| name.as_str());
    if let Some(family) = family {
        // The regular face, or the nearest to it the family has.
        let face = fonts.query(&Query {
            families: &[Family::Name(family)],
            ..Query::default()
        })?;
        return fonts
            .with_face_data(face, |bytes, index| readable(bytes.to_vec(), index))
            .flatten();
    }
    let path = match named.strip_prefix("~/") {
        Some(rest) => std::env::home_dir()?.join(rest),
        None => PathBuf::from(named),
    };
    // A path, and not a name that is a file's in the directory the editor
    // was started in.
    path.is_absolute()
        .then(|| std::fs::read(path).ok())
        .flatten()
        .and_then(|bytes| readable(bytes, 0))
}

/// Returns the first font of the system that FAMILIES, names or paths, names;
/// `None` when there is none of them.
pub(super) fn find(families: &[String]) -> Option<FontData> {
    families.iter().find_map(|named| find_in(system(), named))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A database with one family of two faces, egui's own monospace font
    /// under a name of its own, as a system would have it.
    fn fonts() -> (Database, String) {
        let own = FontDefinitions::default();
        let mut fonts = Database::new();
        for name in &own.families[&FontFamily::Monospace][..1] {
            fonts.load_font_data(own.font_data[name].font.to_vec());
        }
        let family = fonts.faces().next().expect("a face").families[0].0.clone();
        (fonts, family)
    }

    #[test]
    fn a_family_is_listed_once_and_found_in_any_case() {
        let (mut fonts, family) = fonts();
        let again = fonts
            .with_face_data(fonts.faces().next().expect("a face").id, |bytes, _| {
                bytes.to_vec()
            })
            .expect("its bytes");
        fonts.load_font_data(again.clone());
        let listed = families_of(&fonts);
        assert_eq!(listed.len(), 1, "{listed:?}");
        assert_eq!(listed[0].name, family);
        assert!(listed[0].monospaced);
        let found = find_in(&fonts, &format!(" {} ", family.to_uppercase()));
        assert_eq!(found.expect("found").font.as_ref(), again.as_slice());
        assert!(find_in(&fonts, "No Such Font").is_none());
    }

    #[test]
    fn a_file_that_is_no_font_is_not_handed_to_egui() {
        let (fonts, family) = fonts();
        let dir = std::env::temp_dir().join(format!("rsedit-fonts-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("a directory");
        let (good, bad) = (dir.join("good.ttf"), dir.join("bad.ttf"));
        let bytes = find_in(&fonts, &family).expect("found").font.to_vec();
        std::fs::write(&good, &bytes).expect("written");
        std::fs::write(&bad, b"not a font").expect("written");
        let find = |path: &Path| find_in(&fonts, path.to_str().expect("UTF-8"));
        let found = find(&good).is_some_and(|font| font.font.as_ref() == bytes.as_slice());
        let refused = find(&bad).is_none() && find(&dir.join("none.ttf")).is_none();
        std::fs::remove_dir_all(&dir).expect("removed");
        assert!(found && refused, "{found} {refused}");
    }
}
