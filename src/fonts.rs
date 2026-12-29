//! Text in any language: picks a font that has each character, then shapes it
//! (joins Arabic letters, stacks Hindi and Thai marks, handles right-to-left).
use rustybuzz::{Direction, Face, UnicodeBuffer};
use std::{collections::HashSet, path::PathBuf, sync::{Arc, LazyLock, RwLock}};
use tiny_skia::PathBuilder;
use ttf_parser::GlyphId;

pub const MAIN: &[u8] = include_bytes!("../assets/NanumGothic-Regular.ttf");

pub struct Font {
    pub name: String,
    pub data: Vec<u8>,
    pub index: u32,
}

impl Font {
    fn face(&self) -> Face<'_> {
        Face::from_slice(&self.data, self.index).unwrap()
    }
}

#[derive(Default)]
struct Fonts {
    /// The built-in font first, then fonts from extensions, then system fonts found on demand
    list: Vec<Arc<Font>>,
    extension_files: Vec<PathBuf>,
    /// Characters no font has, so we do not search again
    missing: HashSet<char>,
    version: u64,
}

static FONTS: LazyLock<RwLock<Fonts>> = LazyLock::new(|| {
    let mut f = Fonts::default();
    f.list = built_in();
    RwLock::new(f)
});
static SYSTEM: LazyLock<fontdb::Database> = LazyLock::new(|| {
    let mut db = fontdb::Database::new();
    db.load_system_fonts();
    db
});

fn built_in() -> Vec<Arc<Font>> {
    [("main", MAIN), ("emoji", epaint_default_fonts::NOTO_EMOJI_REGULAR)]
        .into_iter()
        .map(|(name, data)| Arc::new(Font { name: name.into(), data: data.to_vec(), index: 0 }))
        .collect()
}

/// Use the font files that extensions ship in their `fonts` folder
pub fn set_extension_fonts(files: Vec<PathBuf>) {
    let mut f = FONTS.write().unwrap();
    if f.extension_files == files { return }
    f.list = built_in();
    for p in &files {
        let Ok(data) = std::fs::read(p) else { continue };
        if Face::from_slice(&data, 0).is_none() { continue }
        f.list.push(Arc::new(Font { name: p.display().to_string(), data, index: 0 }));
    }
    f.extension_files = files;
    f.missing.clear();
    f.version += 1;
}

/// Goes up whenever the list of fonts changes
pub fn version() -> u64 {
    FONTS.read().unwrap().version
}

pub fn list() -> Vec<Arc<Font>> {
    FONTS.read().unwrap().list.clone()
}

/// Whether the font can really draw the character (some fonts only claim to)
fn has(face: &ttf_parser::Face, c: char) -> bool {
    struct Nothing;
    impl ttf_parser::OutlineBuilder for Nothing {
        fn move_to(&mut self, _: f32, _: f32) {}
        fn line_to(&mut self, _: f32, _: f32) {}
        fn quad_to(&mut self, _: f32, _: f32, _: f32, _: f32) {}
        fn curve_to(&mut self, _: f32, _: f32, _: f32, _: f32, _: f32, _: f32) {}
        fn close(&mut self) {}
    }
    face.glyph_index(c).is_some_and(|g| !c.is_alphanumeric() || face.outline_glyph(g, &mut Nothing).is_some())
}

/// Japanese mixes three scripts, so they count as one
fn script(c: char) -> unicode_script::Script {
    use unicode_script::{Script::*, UnicodeScript};
    match c.script() { Hiragana | Katakana | Bopomofo => Han, s => s }
}

/// Load system fonts for characters that no loaded font has
pub fn ensure(text: &str) {
    let mut need: Vec<char> = {
        let f = FONTS.read().unwrap();
        let faces: Vec<_> = f.list.iter().map(|x| x.face()).collect();
        let set: HashSet<char> = text.chars().filter(|c| !c.is_control() && !f.missing.contains(c)).collect();
        set.into_iter().filter(|c| !faces.iter().any(|x| has(x, *c))).collect()
    };
    while !need.is_empty() {
        // One script at a time, so each language gets a font made for it.
        // The best font covers the most characters; plain and well-known fonts win ties
        let group: Vec<char> = need.iter().copied().filter(|c| script(*c) == script(need[0])).collect();
        let score = |info: &fontdb::FaceInfo| {
            let name = info.families.first().map_or("", |f| f.0.as_str());
            if name.contains("LastResort") || name.contains("Last Resort") { return None }
            // Has nearly every character, but only as rough pixels
            let pixels = name.contains("Unifont");
            let covered = SYSTEM.with_face_data(info.id, |data, i| {
                let Ok(face) = ttf_parser::Face::parse(data, i) else { return 0 };
                group.iter().filter(|c| has(&face, **c)).count()
            })?;
            let known = ["Hiragino Sans", "PingFang", "Yu Gothic", "YaHei", "Geeza", "Thonburi", "Kohinoor", "Segoe UI", "Nirmala", "Leelawadee", "Noto Sans"];
            let regular = info.weight == fontdb::Weight::NORMAL && info.style == fontdb::Style::Normal && !info.monospaced;
            (covered > 0).then_some((!pixels, covered, known.iter().any(|k| name.contains(k)), regular))
        };
        let best = SYSTEM.faces().filter_map(|i| Some((score(i)?, i))).max_by_key(|x| x.0).map(|x| x.1);
        let mut f = FONTS.write().unwrap();
        let loaded = best.and_then(|i| SYSTEM.with_face_data(i.id, |data, index| {
            Face::from_slice(data, index)?;
            Some(Font { name: format!("{}-{index}", i.post_script_name), data: data.to_vec(), index })
        })?);
        let Some(font) = loaded else {
            f.missing.extend(&group);
            need.retain(|c| !group.contains(c));
            continue;
        };
        let face = font.face();
        need.retain(|c| !has(&face, *c));
        drop(face);
        f.list.push(Arc::new(font));
        f.version += 1;
    }
}

pub fn line_height(size: f32) -> f32 {
    let f = ttf_parser::Face::parse(MAIN, 0).unwrap();
    (f.ascender() - f.descender() + f.line_gap()) as f32 * size / f.units_per_em() as f32
}

struct Outline<'a>(&'a mut PathBuilder, f32, f32, f32);
impl ttf_parser::OutlineBuilder for Outline<'_> {
    fn move_to(&mut self, x: f32, y: f32) {
        self.0.move_to(self.1 + x * self.3, self.2 - y * self.3)
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.0.line_to(self.1 + x * self.3, self.2 - y * self.3)
    }
    fn quad_to(&mut self, a: f32, b: f32, x: f32, y: f32) {
        let s = self.3;
        self.0.quad_to(self.1 + a * s, self.2 - b * s, self.1 + x * s, self.2 - y * s)
    }
    fn curve_to(&mut self, a: f32, b: f32, c: f32, d: f32, x: f32, y: f32) {
        let (l, t, s) = (self.1, self.2, self.3);
        self.0.cubic_to(l + a * s, t - b * s, l + c * s, t - d * s, l + x * s, t - y * s)
    }
    fn close(&mut self) {
        self.0.close()
    }
}

/// Builds text outlines with the top-left corner at (x, y). Returns (width, height)
pub fn layout(b: &mut PathBuilder, x: f32, y: f32, text: &str, size: f32) -> (f32, f32) {
    ensure(text);
    let fonts = list();
    let faces: Vec<Face> = fonts.iter().map(|f| f.face()).collect();
    let ascent = faces[0].ascender() as f32 * size / faces[0].units_per_em() as f32;
    let line = line_height(size);
    let (mut width, mut lines) = (0f32, 0.0);
    for l in text.split('\n') {
        let (mut pen, base) = (x, y + lines * line + ascent);
        lines += 1.0;
        let bidi = unicode_bidi::BidiInfo::new(l, None);
        let Some(para) = bidi.paragraphs.first() else { continue };
        let (levels, runs) = bidi.visual_runs(para, para.range.clone());
        for run in runs {
            let rtl = levels[run.start].is_rtl();
            let mut parts = split_by_font(&l[run], &faces);
            if rtl { parts.reverse() }
            for (font, s) in parts {
                let face = &faces[font];
                let k = size / face.units_per_em() as f32;
                let mut buf = UnicodeBuffer::new();
                buf.push_str(s);
                buf.guess_segment_properties();
                buf.set_direction(if rtl { Direction::RightToLeft } else { Direction::LeftToRight });
                let out = rustybuzz::shape(face, &[], buf);
                for (g, p) in out.glyph_infos().iter().zip(out.glyph_positions()) {
                    let at = (pen + p.x_offset as f32 * k, base - p.y_offset as f32 * k);
                    face.outline_glyph(GlyphId(g.glyph_id as u16), &mut Outline(b, at.0, at.1, k));
                    pen += p.x_advance as f32 * k;
                }
            }
        }
        width = width.max(pen - x);
    }
    (width, lines * line)
}

fn split_by_font<'a>(s: &'a str, faces: &[Face]) -> Vec<(usize, &'a str)> {
    let mut out: Vec<(usize, &str)> = vec![];
    let mut start = 0;
    let mut current = None;
    for (i, c) in s.char_indices() {
        // Spaces, punctuation and combining marks stay with the font before them when it has them
        let stay = current.filter(|&f: &usize| !c.is_alphanumeric() && faces[f].glyph_index(c).is_some());
        let font = stay.or_else(|| faces.iter().position(|f| has(f, c))).or(current).unwrap_or(0);
        if let Some(f) = current.filter(|f| *f != font) {
            out.push((f, &s[start..i]));
            start = i;
        }
        current = Some(font);
    }
    if let Some(f) = current { out.push((f, &s[start..])) }
    out
}
