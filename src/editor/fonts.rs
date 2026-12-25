//! The system fonts: the list of families and styles a text can pick from, and the font file that
//! draws a [`FontSpec`], with a named fallback when the family is missing.

use std::collections::{BTreeMap, HashMap};
use std::sync::Mutex;

use anyhow::{Context, Result, anyhow};
use fontdb::{Database, Family, ID, Query, Style, Weight};
use harfrust::Tag;
use harfrust::font::Font;

use super::annotation::FontSpec;

/// Families tried, in order, when a text's family is missing: common sans-serif faces of Linux
/// desktops. When none is installed, any installed face is used.
const FALLBACKS: &[&str] = &["Noto Sans", "DejaVu Sans", "Liberation Sans", "Cantarell"];

/// The weight from which a face counts as bold.
const BOLD: u16 = 600;

/// A family and the styles the system has of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FontFamily {
    pub name: String,
    pub styles: Vec<FontStyle>,
}

/// One face of a family.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct FontStyle {
    /// 100 (thin) to 900 (black); 400 is regular, 700 bold.
    pub weight: u16,
    pub italic: bool,
}

/// The face chosen to draw a text.
#[derive(Clone)]
pub struct Face {
    pub font: Font,
    /// The family the face belongs to.
    pub family: String,
    /// Whether the face itself is bold; when the text asks for bold and it is not, the text is
    /// made bold by the renderer.
    pub bold: bool,
    /// Whether the face itself is italic or oblique.
    pub italic: bool,
    /// Set when the text's own family is missing and this one stands in for it.
    pub fallback: Option<Fallback>,
}

/// What the editor should tell the user about how a text was drawn.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FontNote {
    /// The text's family is missing; another one draws it.
    Fallback(Fallback),
    /// The face drawing the text has no glyph for these letters; they show as empty boxes.
    Missing { family: String, chars: String },
}

/// A text drawn in another family than it asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fallback {
    pub wanted: String,
    pub used: String,
}

/// The font database. Loading it reads every font file's names, so make one and keep it.
pub struct Fonts {
    db: Database,
    /// Parsed font files by face, so a face's file is read once.
    loaded: Mutex<HashMap<ID, Font>>,
}

impl Fonts {
    /// The fonts installed on the system, found the way fontconfig finds them.
    pub fn system() -> Self {
        let mut db = Database::new();
        db.load_system_fonts();
        Self::of(db)
    }

    /// The fonts of `db`.
    fn of(db: Database) -> Self {
        Self {
            db,
            loaded: Mutex::new(HashMap::new()),
        }
    }

    /// Every family with its styles, by name.
    pub fn families(&self) -> Vec<FontFamily> {
        let mut families: BTreeMap<String, Vec<FontStyle>> = BTreeMap::new();
        for face in self.db.faces() {
            let Some((name, _)) = face.families.first() else {
                continue;
            };
            let style = FontStyle {
                weight: face.weight.0,
                italic: face.style != Style::Normal,
            };
            families.entry(name.clone()).or_default().push(style);
        }
        families
            .into_iter()
            .map(|(name, mut styles)| {
                styles.sort();
                styles.dedup();
                FontFamily { name, styles }
            })
            .collect()
    }

    /// The face that draws `spec`: its family's face nearest to the asked weight and slant, or
    /// a fallback family's when the system has no such family. Fails only when the system has no
    /// usable font at all.
    pub fn face(&self, spec: &FontSpec) -> Result<Face> {
        if let Some(id) = self.query(&[Family::Name(&spec.family)], spec) {
            return self.face_of(id, spec, None);
        }
        let fallbacks: Vec<Family> = FALLBACKS.iter().map(|name| Family::Name(name)).collect();
        let fallback = self
            .query(&fallbacks, spec)
            .or_else(|| self.db.faces().next().map(|face| face.id))
            .ok_or_else(|| anyhow!("no fonts are installed"))?;
        let used = self.family_of(fallback);
        self.face_of(
            fallback,
            spec,
            Some(Fallback {
                wanted: spec.family.clone(),
                used,
            }),
        )
    }

    /// The face of the first of `families` the system has, nearest to the weight and slant of
    /// `spec`.
    fn query(&self, families: &[Family], spec: &FontSpec) -> Option<ID> {
        self.db.query(&Query {
            families,
            weight: if spec.bold {
                Weight::BOLD
            } else {
                Weight::NORMAL
            },
            style: if spec.italic {
                Style::Italic
            } else {
                Style::Normal
            },
            ..Query::default()
        })
    }

    /// The family name of face `id`, or its PostScript name when it has none.
    fn family_of(&self, id: ID) -> String {
        let Some(face) = self.db.face(id) else {
            return String::new();
        };
        let family = face.families.first().map(|(name, _)| name);
        family.unwrap_or(&face.post_script_name).clone()
    }

    /// The face `id` for `spec`; a variable face asked for bold is set to its bold weight.
    fn face_of(&self, id: ID, spec: &FontSpec, fallback: Option<Fallback>) -> Result<Face> {
        let info = self.db.face(id).context("the font database lost a face")?;
        let mut font = self.load(id)?;
        let mut bold = info.weight.0 >= BOLD;
        let weight = font.axes().get_by_tag(Tag::new(b"wght"));
        if spec.bold && !bold && weight.is_some_and(|axis| axis.max_value() >= f32::from(BOLD)) {
            font = font
                .instance_builder()
                .variations([(Tag::new(b"wght"), f32::from(Weight::BOLD.0))])
                .build();
            bold = true;
        }
        Ok(Face {
            font,
            family: self.family_of(id),
            bold,
            italic: info.style != Style::Normal,
            fallback,
        })
    }

    fn load(&self, id: ID) -> Result<Font> {
        let mut loaded = self
            .loaded
            .lock()
            .map_err(|_| anyhow!("a thread panicked while loading a font"))?;
        if let Some(font) = loaded.get(&id) {
            return Ok(font.clone());
        }
        let font = self
            .db
            .with_face_data(id, |data, index| Font::new(data.to_vec(), index))
            .flatten()
            .with_context(|| format!("cannot read the font file of {}", self.family_of(id)))?;
        loaded.insert(id, font.clone());
        Ok(font)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editor::fixtures::{family, fonts, text};

    fn spec(family: &str) -> FontSpec {
        text("a", family, 20.0).font
    }

    #[test]
    fn families_are_sorted_and_each_style_is_listed_once() {
        let families = fonts().families();
        assert!(!families.is_empty());
        assert!(families.windows(2).all(|pair| pair[0].name < pair[1].name));
        for family in &families {
            assert!(!family.styles.is_empty(), "{}", family.name);
            assert!(
                family.styles.windows(2).all(|pair| pair[0] < pair[1]),
                "{}",
                family.name
            );
        }
    }

    #[test]
    fn an_installed_family_draws_itself() -> Result<()> {
        let face = fonts().face(&spec(&family()))?;
        assert_eq!(face.family, family());
        assert_eq!(face.fallback, None);
        Ok(())
    }

    #[test]
    fn a_missing_family_falls_back_and_says_so() -> Result<()> {
        let face = fonts().face(&spec("No Such Family pv_scatto"))?;
        let fallback = face
            .fallback
            .ok_or_else(|| anyhow!("no fallback reported"))?;
        assert_eq!(fallback.wanted, "No Such Family pv_scatto");
        assert_eq!(fallback.used, face.family);
        assert!(!fallback.used.is_empty());
        Ok(())
    }

    #[test]
    fn bold_and_italic_pick_such_a_face_when_the_family_has_one() -> Result<()> {
        let families = fonts().families();
        let with = |bold: bool, italic: bool| {
            families.iter().find(|family| {
                family
                    .styles
                    .iter()
                    .any(|s| (s.weight >= BOLD) == bold && s.italic == italic)
                    && family.styles.iter().any(|s| s.weight < BOLD && !s.italic)
            })
        };
        let family = with(true, false).ok_or_else(|| anyhow!("no family with a bold face"))?;
        let mut bold = spec(&family.name);
        bold.bold = true;
        assert!(fonts().face(&bold)?.bold, "{}", family.name);
        assert!(!fonts().face(&spec(&family.name))?.bold, "{}", family.name);
        if let Some(family) = with(false, true) {
            let mut italic = spec(&family.name);
            italic.italic = true;
            assert!(fonts().face(&italic)?.italic, "{}", family.name);
            assert!(
                !fonts().face(&spec(&family.name))?.italic,
                "{}",
                family.name
            );
        }
        Ok(())
    }

    #[test]
    fn with_no_fonts_at_all_a_face_is_an_error() {
        let error = Fonts::of(Database::new()).face(&spec("Any")).err();
        assert_eq!(
            error.map(|e| e.to_string()).as_deref(),
            Some("no fonts are installed")
        );
    }
}
