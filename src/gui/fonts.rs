//! The fonts of the system, listed by family and found by name, and those the
//! window draws with. egui looks by itself for an installed font that has a
//! character its own have not, but not for one of a given name: the fontique
//! crate, which it does that with, is asked for it here.
//!
//! Design: `doc/architettura-editor.typ, <gui-font>`.
use eframe::egui::{self, FontData, FontDefinitions, FontFamily, FontId};
use fontique::{
    Blob, Collection, CollectionOptions, FamilyInfo, FontInfo, FontStyle, FontWeight, FontWidth,
};
use rsedit_core::FontFamily as SystemFamily;
use skrifa::MetadataProvider;
use std::path::PathBuf;
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, PoisonError};

/// Noto Sans Symbols 2, in the executable: the check marks, control pictures,
/// arrows and shapes that egui's own fonts have not, whatever the system has
/// installed. Its licence is beside it.
static SYMBOLS: &[u8] = include_bytes!("../../fonts/NotoSansSymbols2-Regular.ttf");

/// Returns the fonts of FILES, as `--fallback-font` gave them, which the window
/// falls back on first where its own has no glyph. Where they have none either,
/// nor egui's, egui looks for one among the system's.
pub(super) fn fallback_fonts(files: &[PathBuf]) -> std::io::Result<Vec<Arc<FontData>>> {
    files
        .iter()
        .map(|path| Ok(Arc::new(FontData::from_owned(std::fs::read(path)?))))
        .collect()
}

/// The faces of a family besides its regular one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Variant {
    Bold,
    Italic,
    BoldItalic,
}

impl Variant {
    pub(super) const ALL: [Self; 3] = [Self::Bold, Self::Italic, Self::BoldItalic];

    /// Returns egui's name for the fonts text in this face is drawn with.
    pub(super) fn family(self) -> FontFamily {
        // Made once: one is asked for at every character drawn.
        static FAMILIES: LazyLock<[FontFamily; 3]> = LazyLock::new(|| {
            ["mono-bold", "mono-italic", "mono-bold-italic"]
                .map(|name| FontFamily::Name(name.into()))
        });
        FAMILIES[self as usize].clone()
    }
}

/// The font the window's text is drawn with: its regular face, and those of
/// [`Variant::ALL`] its family has, in that order.
pub(super) struct MainFont {
    pub(super) regular: FontData,
    pub(super) variants: [Option<FontData>; 3],
}

impl MainFont {
    /// Returns the font of a file, BYTES, with the other faces that its
    /// family has among the fonts of the system.
    pub(super) fn from_file(bytes: Vec<u8>) -> Self {
        Self::beside(&mut system(), FontData::from_owned(bytes))
    }

    /// Returns REGULAR with the other faces that its family has in FONTS.
    fn beside(fonts: &mut Collection, regular: FontData) -> Self {
        let mut own = no_fonts();
        let family = own
            .register_fonts(Blob::new(regular.font.clone()), None)
            .into_iter()
            .find(|(_, faces)| faces.iter().any(|face| face.index() == regular.index))
            .and_then(|(family, _)| own.family_name(family))
            .and_then(|family| fonts.family_by_name(family));
        Self {
            variants: Variant::ALL.map(|variant| variant_in(family.as_ref()?, variant)),
            regular,
        }
    }
}

/// How the window's text is drawn: the size, and which faces the font egui
/// draws it with has of its own. Those it has not are made out of another.
#[derive(Clone, Debug)]
pub(super) struct TextFont {
    size: f32,
    own: [bool; 3],
}

/// The face a piece of text is drawn in, and what its font leaves to do.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct TextFace {
    pub(super) id: FontId,
    /// To be drawn twice, the font having no bold.
    pub(super) embolden: bool,
    /// To be slanted, the font having no italic.
    pub(super) slant: bool,
}

impl TextFont {
    /// Returns the font CTX draws the text with now, at SIZE. Asked of egui,
    /// and not kept from when its fonts were set: they change at its next
    /// pass, and egui panics when it is asked for a family it has not.
    pub(super) fn of(ctx: &egui::Context, size: f32) -> Self {
        let own = ctx.fonts(|fonts| {
            let families = &fonts.definitions().families;
            Variant::ALL.map(|variant| families.contains_key(&variant.family()))
        });
        Self { size, own }
    }

    pub(super) fn size(&self) -> f32 {
        self.size
    }

    /// Returns this font SCALE times as large.
    pub(super) fn scaled(&self, scale: f32) -> Self {
        Self {
            size: self.size * scale,
            ..self.clone()
        }
    }

    /// Returns the regular face.
    pub(super) fn regular(&self) -> FontId {
        FontId::monospace(self.size)
    }

    /// Returns the face for text that is BOLD and ITALIC, or the nearest to
    /// it that the font has.
    pub(super) fn face(&self, bold: bool, italic: bool) -> TextFace {
        let has = |variant: Variant| self.own[variant as usize];
        let (variant, embolden, slant) = match (bold, italic) {
            (true, true) if has(Variant::BoldItalic) => (Some(Variant::BoldItalic), false, false),
            (true, _) if has(Variant::Bold) => (Some(Variant::Bold), false, italic),
            (_, true) if has(Variant::Italic) => (Some(Variant::Italic), bold, false),
            _ => (None, bold, italic),
        };
        TextFace {
            id: FontId::new(
                self.size,
                variant.map_or(FontFamily::Monospace, Variant::family),
            ),
            embolden,
            slant,
        }
    }
}

/// Returns egui's fonts with MAIN first among the monospace ones, when there
/// is one, and FALLBACKS after it, or after egui's first, in their order and
/// before egui's others; FALLBACKS also after the proportional ones, for the
/// menus. SYMBOLS is last in both, so that it draws only what no other font
/// has. Each other face MAIN has is first in a family of its own, before the
/// monospace ones; one it has not has no family.
pub(super) fn font_definitions(
    main: Option<MainFont>,
    fallbacks: &[Arc<FontData>],
) -> FontDefinitions {
    let mut fonts = FontDefinitions::default();
    let monospace = fonts.families.entry(FontFamily::Monospace).or_default();
    let mut variants = [None, None, None];
    if let Some(main) = main {
        variants = main.variants;
        fonts
            .font_data
            .insert("user-mono".into(), main.regular.into());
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
    for (variant, data) in Variant::ALL.into_iter().zip(variants) {
        let Some(data) = data else { continue };
        let name = format!("user-{variant:?}");
        let mut family = vec![name.clone()];
        family.extend(fonts.families[&FontFamily::Monospace].iter().cloned());
        fonts.font_data.insert(name, data.into());
        fonts.families.insert(variant.family(), family);
    }
    fonts
}

/// Returns the fonts of the system, looked for at the first call: only their
/// names and where they are, not the fonts themselves.
fn system() -> MutexGuard<'static, Collection> {
    static SYSTEM: LazyLock<Mutex<Collection>> =
        LazyLock::new(|| Mutex::new(Collection::new(CollectionOptions::default())));
    SYSTEM.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Returns a collection of no font, for those that are registered in it.
fn no_fonts() -> Collection {
    Collection::new(CollectionOptions {
        system_fonts: false,
        ..CollectionOptions::default()
    })
}

/// Returns whether the characters of FACE are all as wide, as it says itself.
fn monospaced(face: &FontInfo) -> bool {
    face.load(None).is_some_and(|bytes| {
        skrifa::FontRef::from_index(bytes.as_ref(), face.index()).is_ok_and(|font| {
            font.metrics(
                skrifa::instance::Size::unscaled(),
                skrifa::instance::LocationRef::default(),
            )
            .is_monospace
        })
    })
}

/// Returns the families of FONTS, sorted by name, each once: monospaced when
/// one of its faces is.
fn families_of(fonts: &mut Collection) -> Vec<SystemFamily> {
    let ids: Vec<_> = fonts.family_ids().collect();
    let mut families: Vec<_> = ids
        .into_iter()
        .filter_map(|id| fonts.family(id))
        .map(|family| SystemFamily {
            name: family.name().to_owned(),
            monospaced: family.fonts().iter().any(monospaced),
        })
        .collect();
    families.sort_by(|a, b| a.name.cmp(&b.name));
    families
}

/// Returns the families of the system: what `font-family-list` lists.
pub fn system_families() -> Vec<SystemFamily> {
    families_of(&mut system())
}

/// Returns FACE as egui takes it, its file mapped in memory and not copied.
/// One egui cannot read is never a face: fontique has read it before.
fn data(face: &FontInfo) -> Option<FontData> {
    let (bytes, _) = face.load(None)?.into_raw_parts();
    Some(FontData::from_blob(bytes, face.index()))
}

/// Returns the face VARIANT of FAMILY; `None` when it has none: the nearest
/// to it would be the regular one, or one half-way.
fn variant_in(family: &FamilyInfo, variant: Variant) -> Option<FontData> {
    let bold = variant != Variant::Italic;
    let italic = variant != Variant::Bold;
    let (weight, style) = (
        if bold {
            FontWeight::BOLD
        } else {
            FontWeight::NORMAL
        },
        if italic {
            FontStyle::Italic
        } else {
            FontStyle::Normal
        },
    );
    let face = family.match_font(FontWidth::NORMAL, style, weight, false)?;
    let found = (
        face.weight() >= FontWeight::SEMI_BOLD,
        face.style() != FontStyle::Normal,
    );
    (found == (bold, italic)).then(|| data(face))?
}

/// Returns the font NAMED names in FONTS: the regular face of the family of
/// that name, in any case, in any of the languages the font gives it in; or
/// else what is in the file of that path, a leading `~` being the home
/// directory; with the other faces of its family that FONTS has. `None` when
/// there is neither, or egui cannot read it.
fn find_in(fonts: &mut Collection, named: &str) -> Option<MainFont> {
    if let Some(family) = fonts.family_by_name(named.trim()) {
        return Some(MainFont {
            // The regular face, or the nearest to it the family has.
            regular: data(family.default_font()?)?,
            variants: Variant::ALL.map(|variant| variant_in(&family, variant)),
        });
    }
    let path = match named.strip_prefix("~/") {
        Some(rest) => std::env::home_dir()?.join(rest),
        None => PathBuf::from(named),
    };
    // A path, and not a name that is a file's in the directory the editor
    // was started in.
    let bytes = path
        .is_absolute()
        .then(|| std::fs::read(path).ok())
        .flatten()?;
    // egui panics on a file that is no font when it is given to it, and the
    // editor would go down with the text not saved.
    skrifa::FontRef::from_index(&bytes, 0).ok()?;
    Some(MainFont::beside(fonts, FontData::from_owned(bytes)))
}

/// Returns the first font of the system that FAMILIES, names or paths, names;
/// `None` when there is none of them.
pub(super) fn find(families: &[String]) -> Option<MainFont> {
    families
        .iter()
        .find_map(|named| find_in(&mut system(), named))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    /// Returns the fonts FILES hold, as a system would have them.
    fn collection(files: impl IntoIterator<Item = Vec<u8>>) -> Collection {
        let mut fonts = no_fonts();
        for bytes in files {
            fonts.register_fonts(Blob::new(Arc::new(bytes)), None);
        }
        fonts
    }

    /// Returns egui's own monospace font, and the name of its family.
    fn a_font() -> (Vec<u8>, String) {
        let own = FontDefinitions::default();
        let name = &own.families[&FontFamily::Monospace][0];
        let bytes = own.font_data[name].bytes().to_vec();
        let mut fonts = collection([bytes.clone()]);
        let family = fonts.family_names().next().expect("a family").to_owned();
        (bytes, family)
    }

    #[test]
    fn a_family_is_listed_once_and_found_in_any_case() {
        let (bytes, family) = a_font();
        let mut fonts = collection([bytes.clone(), styled(&bytes, true, false)]);
        let listed = families_of(&mut fonts);
        assert_eq!(listed.len(), 1, "{listed:?}");
        assert_eq!(listed[0].name, family);
        assert!(listed[0].monospaced);
        let found = find_in(&mut fonts, &format!(" {} ", family.to_uppercase()));
        assert!(found.expect("found").regular.bytes() == bytes);
        assert!(find_in(&mut fonts, "No Such Font").is_none());
    }

    #[test]
    fn a_proportional_family_is_listed_as_one() {
        let own = FontDefinitions::default();
        let name = &own.families[&FontFamily::Proportional][0];
        let mut fonts = collection([own.font_data[name].bytes().to_vec()]);
        let listed = families_of(&mut fonts);
        assert_eq!(listed.len(), 1, "{listed:?}");
        assert!(!listed[0].monospaced);
    }

    /// Returns BYTES, a font, as one that says it is BOLD and ITALIC: in its
    /// table `OS/2`.
    fn styled(bytes: &[u8], bold: bool, italic: bool) -> Vec<u8> {
        let mut bytes = bytes.to_vec();
        let record = bytes
            .windows(4)
            .position(|tag| tag == b"OS/2")
            .expect("the table");
        let at = u32::from_be_bytes(bytes[record + 8..record + 12].try_into().unwrap()) as usize;
        let weight: u16 = if bold { 700 } else { 400 };
        bytes[at + 4..at + 6].copy_from_slice(&weight.to_be_bytes());
        bytes[at + 63] = (bytes[at + 63] & !1) | u8::from(italic);
        bytes
    }

    #[test]
    fn a_family_brings_the_faces_it_has_and_no_other() {
        let (bytes, family) = a_font();
        let has = |faces: &[(bool, bool)]| {
            let mut fonts = collection(
                faces
                    .iter()
                    .map(|(bold, italic)| styled(&bytes, *bold, *italic)),
            );
            let by_name = find_in(&mut fonts, &family).expect("found");
            // A file of the family brings them as its name does.
            let beside = MainFont::beside(&mut fonts, FontData::from_owned(bytes.clone()));
            let there = |font: &MainFont| font.variants.each_ref().map(Option::is_some);
            assert_eq!(there(&by_name), there(&beside));
            there(&by_name)
        };
        let (plain, bold, italic, both) =
            ((false, false), (true, false), (false, true), (true, true));
        assert_eq!(has(&[plain]), [false; 3]);
        assert_eq!(has(&[plain, bold]), [true, false, false]);
        assert_eq!(has(&[plain, italic]), [false, true, false]);
        assert_eq!(has(&[plain, bold, italic, both]), [true; 3]);

        let mut all = collection([bytes.clone(), styled(&bytes, true, false)]);
        let found = find_in(&mut all, &family).expect("found");
        let given = found.variants[0].as_ref().expect("the bold");
        assert!(given.bytes() == styled(&bytes, true, false));
    }

    #[test]
    fn a_file_that_is_no_font_is_not_handed_to_egui() {
        let (bytes, _) = a_font();
        let dir = std::env::temp_dir().join(format!("rsedit-fonts-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("a directory");
        let (good, bad) = (dir.join("good.ttf"), dir.join("bad.ttf"));
        std::fs::write(&good, &bytes).expect("written");
        std::fs::write(&bad, b"not a font").expect("written");
        let mut fonts = no_fonts();
        let mut find = |path: &Path| find_in(&mut fonts, path.to_str().expect("UTF-8"));
        let found = find(&good).is_some_and(|font| font.regular.bytes() == bytes);
        let refused = find(&bad).is_none() && find(&dir.join("none.ttf")).is_none();
        std::fs::remove_dir_all(&dir).expect("removed");
        assert!(found && refused, "{found} {refused}");
    }
}
