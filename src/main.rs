#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use eframe::egui::{self, vec2, Align2, Color32, FontId, Key, Pos2, Rect, RichText, Sense, Stroke, Vec2};
use simple_draw::{ext, fonts, picture, render::{self, Doc, H, W}};
use std::{path::PathBuf, time::SystemTime};
use simple_draw_sdk::{pt, Canvas, Color, Node, Object, Point, Shape};

const ACCENT: Color32 = Color32::from_rgb(196, 71, 38);
const LOGO: &[u8] = include_bytes!("../assets/logo.png");
const CMD: &str = if cfg!(target_os = "macos") { "Cmd" } else { "Ctrl" };

/// Interface colors for light and dark mode
struct Look { ink: Color32, panel: Color32, desk: Color32, hover: Color32, border: Color32 }
const LIGHT: Look = Look {
    ink: Color32::from_rgb(38, 36, 34),
    panel: Color32::from_rgb(250, 249, 247),
    desk: Color32::from_rgb(226, 224, 220),
    hover: Color32::from_gray(228),
    border: Color32::from_gray(200),
};
const DARK: Look = Look {
    ink: Color32::from_rgb(232, 229, 225),
    panel: Color32::from_rgb(38, 37, 35),
    desk: Color32::from_rgb(24, 23, 22),
    hover: Color32::from_gray(62),
    border: Color32::from_gray(92),
};
fn look(ctx: &egui::Context) -> Look {
    if ctx.theme() == egui::Theme::Dark { DARK } else { LIGHT }
}
const PALETTE: [[u8; 3]; 18] = [
    [0, 0, 0], [90, 90, 90], [160, 160, 160], [215, 215, 215], [255, 255, 255], [121, 85, 61],
    [214, 40, 40], [244, 120, 32], [252, 196, 25], [250, 235, 120], [130, 200, 60], [32, 140, 80],
    [20, 160, 160], [70, 170, 235], [40, 90, 210], [110, 70, 200], [200, 70, 180], [255, 160, 180],
];

#[derive(Clone, Copy, PartialEq, Debug)]
enum Tool { Select, Brush, Pen, Paint, Rect, Triangle, Ellipse, Polygon, Arrow, Text, Image, Ext(usize) }

const TOOLS: [(Tool, &str, Key, &str); 11] = [
    (Tool::Select, "Select", Key::V, "Click to select, drag to move, drag the corner dot to resize. Double-click text to edit it"),
    (Tool::Brush, "Brush", Key::B, "Drag to draw freely"),
    (Tool::Pen, "Pen", Key::P, "Click for straight lines, click and drag for curves. Click the first point to close, press Enter or double-click to finish"),
    (Tool::Paint, "Paint", Key::G, "Click the area you want to fill"),
    (Tool::Rect, "Rectangle", Key::R, "Drag to draw. Hold Shift for a square"),
    (Tool::Triangle, "Triangle", Key::Y, "Drag to draw. Hold Shift for equal width and height"),
    (Tool::Ellipse, "Ellipse", Key::O, "Drag to draw. Hold Shift for a circle"),
    (Tool::Polygon, "Polygon", Key::H, "Drag to draw. Set the number of sides on the right"),
    (Tool::Arrow, "Arrow", Key::A, "Drag to draw. Hold Shift to snap to 45°"),
    (Tool::Text, "Text", Key::T, "Click where you want to type. Click elsewhere to finish"),
    (Tool::Image, "Image", Key::I, "Choose a photo. You can also drop one on the window or paste it"),
];

/// A color that can be turned on or off
#[derive(Clone, Copy)]
struct Slot { on: bool, color: Color }
impl Slot {
    fn get(self) -> Option<Color> { self.on.then_some(self.color) }
}

/// What happens while the mouse button is held
enum Drag {
    None,
    /// Drawing a new object (points visited so far)
    Draw(Vec<Point>),
    PenHandle,
    Move { from: Point, original: Object },
    Resize { a: Point, b: Point, original: Object },
}

#[derive(Clone)]
enum Ask { Delete(String), Build(String) }

struct App {
    doc: Doc,
    /// Last recorded state. If doc differs from it on release, it goes on the undo list
    saved: Doc,
    undo: Vec<Doc>,
    redo: Vec<Doc>,
    tool: Tool,
    stroke: Slot,
    fill: Slot,
    paint: Color,
    fill_active: bool,
    width: f32,
    text_size: f32,
    sides: u32,
    selected: Option<usize>,
    editing: Option<usize>,
    pen: Vec<Node>,
    drag: Drag,
    preview: Vec<Object>,
    texture: Option<egui::TextureHandle>,
    drawn: Option<(Doc, Vec<Object>, f32)>,
    exts: ext::Extensions,
    new_ext: String,
    link: String,
    /// Waiting for a yes or no
    ask: Option<Ask>,
    /// The open file and when it was last written, to notice changes made by `sd`
    file: Option<(PathBuf, Option<SystemTime>)>,
    font_version: Option<u64>,
    message: String,
    error: String,
}

impl App {
    fn new(cc: &eframe::CreationContext) -> Self {
        // Until the user picks a mode, follow the computer's setting
        cc.egui_ctx.set_theme(match std::fs::read_to_string(theme_file()).as_deref() {
            Ok("dark") => egui::ThemePreference::Dark,
            Ok("light") => egui::ThemePreference::Light,
            _ => egui::ThemePreference::System,
        });
        for (theme, look) in [(egui::Theme::Light, LIGHT), (egui::Theme::Dark, DARK)] { cc.egui_ctx.style_mut_of(theme, |s| {
            s.spacing.item_spacing = vec2(8.0, 8.0);
            s.spacing.button_padding = vec2(10.0, 6.0);
            s.spacing.slider_width = 130.0;
            s.visuals.selection.bg_fill = ACCENT;
            s.visuals.selection.stroke = Stroke::new(1.0, Color32::WHITE);
            let w = &mut s.visuals.widgets;
            for v in [&mut w.noninteractive, &mut w.inactive, &mut w.hovered, &mut w.active, &mut w.open] { v.fg_stroke.color = look.ink }
            w.inactive.bg_stroke = Stroke::new(1.0, look.border);
            s.visuals.window_fill = look.panel;
            s.visuals.panel_fill = look.panel;
        }) }
        let mut app = Self {
            doc: Doc::default(),
            saved: Doc::default(),
            undo: vec![],
            redo: vec![],
            tool: Tool::Brush,
            stroke: Slot { on: true, color: [0, 0, 0, 255] },
            fill: Slot { on: false, color: [252, 196, 25, 255] },
            paint: [252, 196, 25, 255],
            fill_active: false,
            width: 4.0,
            text_size: 48.0,
            sides: 6,
            selected: None,
            editing: None,
            pen: vec![],
            drag: Drag::None,
            preview: vec![],
            texture: None,
            drawn: None,
            exts: ext::Extensions::new(ext::data_dir()),
            new_ext: String::new(),
            link: String::new(),
            ask: None,
            file: None,
            font_version: None,
            message: String::new(),
            error: String::new(),
        };
        if let Some(p) = std::env::args_os().nth(1) { app.open(p.into()) }
        app
    }

    fn object(&self, shape: Shape) -> Object {
        Object { shape, stroke: self.stroke.get(), fill: self.fill.get(), width: self.width }
    }

    fn set_tool(&mut self, t: Tool) {
        self.finish_pen(false);
        self.finish_text();
        if t == Tool::Image { return self.choose_image() }
        self.tool = t;
        // Selecting an object without colors must not make the next shape invisible
        if !self.stroke.on && !self.fill.on { self.stroke.on = true }
        self.selected = None;
        self.drag = Drag::None;
        self.preview.clear();
        self.message.clear();
    }

    fn choose_image(&mut self) {
        if let Some(p) = rfd::FileDialog::new().add_filter("Photo", &picture::TYPES).pick_file() {
            self.add_image(picture::load(&p), pt(W / 2.0, H / 2.0));
        }
    }

    fn add_image(&mut self, img: Result<image::DynamicImage, String>, center: Point) {
        match img.and_then(|i| picture::object(i, center, true, None)) {
            Ok(o) => {
                self.set_tool(Tool::Select);
                self.doc.objects.push(o);
                self.select(Some(self.doc.objects.len() - 1));
            }
            Err(e) => self.message = e,
        }
    }

    /// Files dropped on the window and pictures pasted from the clipboard
    fn dropped_and_pasted(&mut self, ctx: &egui::Context, at: Point) {
        let (files, pasted) = ctx.input(|i| {
            let files: Vec<PathBuf> = i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).collect();
            let pasted = i.events.iter().find_map(|e| match e { egui::Event::PasteImage(c) => Some(c.clone()), _ => None });
            (files, pasted)
        });
        for p in files {
            if picture::is_picture(&p) { self.add_image(picture::load(&p), at) }
            else if p.extension().is_some_and(|e| e == "sdraw" || e == "rcanvas") { self.open(p) }
            else { self.message = format!("{} is not a photo or drawing", p.display()) }
        }
        if let Some(c) = pasted.filter(|_| self.editing.is_none()) {
            let rgba = c.pixels().iter().flat_map(|p| p.to_srgba_unmultiplied()).collect();
            let img = image::RgbaImage::from_raw(c.resolution()[0] as u32, c.resolution()[1] as u32, rgba).ok_or("Could not paste that picture".to_string());
            self.add_image(img.map(Into::into), pt(W / 2.0, H / 2.0));
        }
    }

    fn finish_pen(&mut self, closed: bool) {
        let nodes = std::mem::take(&mut self.pen);
        if nodes.len() > 1 {
            let o = self.object(Shape::Path { nodes, closed });
            self.doc.objects.push(o);
        }
        self.preview.clear();
        self.drag = Drag::None;
    }

    fn finish_text(&mut self) {
        if let Some(i) = self.editing.take() {
            let empty = matches!(&self.doc.objects[i].shape, Shape::Text { text, .. } if text.trim().is_empty());
            if empty {
                self.doc.objects.remove(i);
                self.selected = None;
            }
        }
    }

    fn step(&mut self, back: bool) {
        if self.pen.pop().is_some() { return }
        self.finish_text();
        self.commit();
        let (from, to) = if back { (&mut self.undo, &mut self.redo) } else { (&mut self.redo, &mut self.undo) };
        if let Some(d) = from.pop() {
            to.push(std::mem::replace(&mut self.doc, d));
            self.saved = self.doc.clone();
            self.selected = None;
        }
    }

    fn commit(&mut self) {
        if self.doc != self.saved {
            self.undo.push(std::mem::replace(&mut self.saved, self.doc.clone()));
            if self.undo.len() > 200 { self.undo.remove(0); }
            self.redo.clear();
        }
    }

    /// Apply color and width changes to the selected object
    fn apply_style(&mut self) {
        let (s, f, w, size, n) = (self.stroke.get(), self.fill.get(), self.width, self.text_size, self.sides);
        if let Some(o) = self.selected.and_then(|i| self.doc.objects.get_mut(i)) {
            match &mut o.shape {
                Shape::Text { size: z, .. } => { *z = size; o.stroke = Some(self.stroke.color); return }
                Shape::Brush(_) | Shape::Arrow(..) => { o.stroke = Some(self.stroke.color); o.width = w; return }
                Shape::Polygon(_, _, k) if *k != 3 => *k = n,
                _ => {}
            }
            (o.stroke, o.fill, o.width) = (s, f, w);
        }
    }

    fn select(&mut self, i: Option<usize>) {
        self.selected = i;
        if let Some(o) = i.map(|i| &self.doc.objects[i]) {
            // Show the selected object's values in the panel
            self.stroke.on = o.stroke.is_some();
            self.fill.on = o.fill.is_some();
            self.stroke.color = o.stroke.unwrap_or(self.stroke.color);
            self.fill.color = o.fill.unwrap_or(self.fill.color);
            match &o.shape {
                Shape::Text { size, .. } => self.text_size = *size,
                Shape::Polygon(_, _, n) if *n != 3 => self.sides = *n,
                Shape::Area(_) => self.fill_active = true,
                _ => {}
            }
            if !matches!(o.shape, Shape::Text { .. }) { self.width = o.width }
        }
    }

    // ───────────── Files ─────────────

    fn open(&mut self, p: PathBuf) {
        match Doc::load(&p) {
            Ok(d) => {
                self.doc = d;
                self.selected = None;
                self.message = format!("Opened {}", p.display());
                self.file = Some((p.clone(), written(&p)));
            }
            Err(e) => self.message = e,
        }
    }

    fn file(&mut self, what: &str) {
        self.finish_pen(false);
        self.finish_text();
        let (label, exts) = match what { "png" => ("PNG image", vec!["png"]), "svg" => ("SVG image", vec!["svg"]), _ => ("Simple Draw file", vec!["sdraw", "rcanvas"]) };
        let ext = exts[0];
        let dlg = rfd::FileDialog::new().add_filter(label, &exts);
        if what == "open" {
            if let Some(p) = dlg.pick_file() { self.open(p) }
            return;
        }
        let current = self.file.as_ref().map(|f| f.0.clone());
        let name = current.as_ref().and_then(|p| p.file_stem()).map_or("drawing".into(), |s| s.to_string_lossy().into_owned());
        let p = match current.filter(|_| what == "save") {
            Some(p) => p,
            None => {
                let Some(mut p) = dlg.set_file_name(format!("{name}.{ext}")).save_file() else { return };
                if p.extension().is_none() { p.set_extension(ext); }
                p
            }
        };
        self.message = match self.doc.save(&p, 2.0) {
            Ok(()) => {
                if what.starts_with("save") { self.file = Some((p.clone(), written(&p))) }
                format!("Saved: {}", p.display())
            }
            Err(e) => e,
        };
    }

    /// Show changes that another program, such as `sd`, made to the open file
    fn watch(&mut self, ctx: &egui::Context) {
        let Some((p, seen)) = &mut self.file else { return };
        ctx.request_repaint_after(std::time::Duration::from_millis(300));
        if self.editing.is_some() || !self.pen.is_empty() || ctx.input(|i| i.pointer.any_down()) { return }
        let now = written(p);
        if now.is_none() || now == *seen { return }
        *seen = now;
        if let Ok(d) = Doc::load(p) {
            if d != self.doc {
                self.commit();
                self.doc = d;
                self.selected = None;
                self.message = "Updated from the file. Undo brings back what you had".into();
            }
        }
    }

    // ───────────── Panels ─────────────

    fn top_bar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            if ui.button("Open").clicked() { self.file("open") }
            if ui.button("Save").on_hover_text(format!("{CMD}+S")).clicked() { self.file("save") }
            if ui.button("Save as").clicked() { self.file("save as") }
            if ui.button("Export PNG").clicked() { self.file("png") }
            if ui.button("Export SVG").clicked() { self.file("svg") }
            ui.separator();
            let changed = self.doc != self.saved || !self.pen.is_empty();
            if ui.add_enabled(changed || !self.undo.is_empty(), egui::Button::new("Undo")).on_hover_text(format!("{CMD}+Z")).clicked() { self.step(true) }
            if ui.add_enabled(!self.redo.is_empty(), egui::Button::new("Redo")).on_hover_text(format!("{CMD}+Shift+Z")).clicked() { self.step(false) }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let dark = ui.ctx().theme() == egui::Theme::Dark;
                if ui.button(if dark { "Light mode" } else { "Dark mode" }).clicked() {
                    let (theme, name) = if dark { (egui::Theme::Light, "light") } else { (egui::Theme::Dark, "dark") };
                    ui.ctx().set_theme(theme);
                    if let Err(e) = std::fs::write(theme_file(), name) { self.message = format!("Could not remember the mode: {e}") }
                }
            });
        });
    }

    fn tool_bar(&mut self, ui: &mut egui::Ui) {
        let look = look(ui.ctx());
        egui::Grid::new("tools").spacing(vec2(4.0, 4.0)).show(ui, |ui| {
            for (i, (t, name, key, _)) in TOOLS.iter().enumerate() {
                let (r, resp) = ui.allocate_exact_size(vec2(62.0, 56.0), Sense::click());
                let on = self.tool == *t;
                let bg = if on { ACCENT } else if resp.hovered() { look.hover } else { Color32::TRANSPARENT };
                let fg = if on { Color32::WHITE } else { look.ink };
                ui.painter().rect_filled(r, 6.0, bg);
                icon(ui.painter(), r.center_top() + vec2(0.0, 21.0), *t, fg);
                ui.painter().text(r.center_bottom() - vec2(0.0, 12.0), Align2::CENTER_CENTER, name, FontId::proportional(12.0), fg);
                if resp.on_hover_text(format!("Shortcut: {}", key.name())).clicked() { self.set_tool(*t) }
                if i % 2 == 1 { ui.end_row() }
            }
        });
    }

    fn style_panel(&mut self, ui: &mut egui::Ui) {
        // Show only the controls that apply to the current tool or selection
        let shape = self.selected.and_then(|i| self.doc.objects.get(i)).map(|o| &o.shape);
        let is = |t: Tool| shape.is_none() && self.tool == t;
        let text = matches!(shape, Some(Shape::Text { .. })) || is(Tool::Text);
        let line = matches!(shape, Some(Shape::Brush(_) | Shape::Arrow(..))) || is(Tool::Brush) || is(Tool::Arrow);
        let poly = matches!(shape, Some(Shape::Polygon(_, _, n)) if *n != 3) || is(Tool::Polygon);
        let image = matches!(shape, Some(Shape::Image { .. }));
        if image { self.fill_active = false }
        let paint = is(Tool::Paint);
        let before = (self.stroke.get(), self.fill.get(), self.width, self.text_size, self.sides);

        if is(Tool::Select) {
            ui.label("Click an object to select it and change its color.");
            ui.label(RichText::new("Background").strong());
            color_button(ui, &mut self.doc.background, true);
            return;
        }
        ui.label(RichText::new("Color").strong());
        let current: &mut Color = if paint {
            color_button(ui, &mut self.paint, true);
            &mut self.paint
        } else if text || line {
            self.stroke.on = true;
            color_button(ui, &mut self.stroke.color, true);
            &mut self.stroke.color
        } else {
            for (slot, name, is_fill) in [(&mut self.stroke, "Line", false), (&mut self.fill, "Fill", true)] {
                // A photo can have a border but no fill
                if image && is_fill { continue }
                ui.horizontal(|ui| {
                    if ui.selectable_label(self.fill_active == is_fill, name).clicked() { self.fill_active = is_fill }
                    if color_button(ui, &mut slot.color, slot.on) { slot.on = true; self.fill_active = is_fill }
                    let mut none = !slot.on;
                    if ui.checkbox(&mut none, "None").changed() { slot.on = !none }
                });
            }
            if self.fill_active { &mut self.fill.color } else { &mut self.stroke.color }
        };
        let mut picked = false;
        ui.spacing_mut().item_spacing = vec2(5.0, 5.0);
        for row in PALETTE.chunks(6) {
            ui.horizontal(|ui| for c in row {
                let (r, resp) = ui.allocate_exact_size(vec2(29.0, 24.0), Sense::click());
                ui.painter().rect_filled(r, 4.0, Color32::from_rgb(c[0], c[1], c[2]));
                let on = current[..3] == c[..];
                let s = if on || resp.hovered() { Stroke::new(2.0, ACCENT) } else { Stroke::new(1.0, look(ui.ctx()).border) };
                ui.painter().rect_stroke(r, 4.0, s, egui::StrokeKind::Inside);
                if resp.clicked() { *current = [c[0], c[1], c[2], 255]; picked = true }
            });
        }
        if picked && !(paint || text || line) {
            if self.fill_active { self.fill.on = true } else { self.stroke.on = true }
        }
        ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
        if !paint { ui.add_space(8.0) }
        if text {
            ui.label(RichText::new("Text size").strong());
            ui.add(egui::Slider::new(&mut self.text_size, 8.0..=300.0).max_decimals(0));
        } else if !paint {
            ui.label(RichText::new("Width").strong());
            ui.add(egui::Slider::new(&mut self.width, 1.0..=80.0).logarithmic(true).max_decimals(0));
        }
        if poly {
            ui.label(RichText::new("Sides").strong());
            ui.add(egui::Slider::new(&mut self.sides, 4..=12));
        }
        if before != (self.stroke.get(), self.fill.get(), self.width, self.text_size, self.sides) { self.apply_style() }

        if let Some(i) = self.selected.filter(|_| self.editing.is_none()) {
            ui.add_space(8.0);
            ui.label(RichText::new("Selected object").strong());
            let last = self.doc.objects.len() - 1;
            ui.horizontal(|ui| {
                if ui.add_enabled(i < last, egui::Button::new("Bring to front")).clicked() {
                    let o = self.doc.objects.remove(i);
                    self.doc.objects.push(o);
                    self.selected = Some(last);
                }
                if ui.add_enabled(i > 0, egui::Button::new("Send to back")).clicked() {
                    let o = self.doc.objects.remove(i);
                    self.doc.objects.insert(0, o);
                    self.selected = Some(0);
                }
            });
            if ui.button("Delete").on_hover_text("Delete").clicked() { self.delete() }
        }
    }

    fn ext_panel(&mut self, ui: &mut egui::Ui) {
        ui.label(RichText::new("Extensions").strong());
        let busy = self.exts.busy();
        let (mut use_, mut build) = (None, None);
        for (i, e) in self.exts.list.iter().enumerate() {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 5.0;
                let label = egui::Button::selectable(self.tool == Tool::Ext(i), e.name.as_str()).truncate();
                let tip = if e.has_code { "Build it first" } else { "All text can use these fonts" };
                if ui.add_enabled_ui(e.ready(), |ui| ui.add_sized([112.0, 28.0], label)).inner
                    .on_hover_text(e.name.as_str()).on_disabled_hover_text(format!("{}\n{tip}", e.name)).clicked() { use_ = Some(i) }
                ui.spacing_mut().button_padding.x = 7.0;
                if e.has_code {
                    if ui.button("Code").on_hover_text("Open the Rust code").clicked() { ext::open(&e.dir.join("src/lib.rs")) }
                    if ui.add_enabled(busy.is_none(), egui::Button::new("Build")).clicked() { build = Some(i) }
                } else {
                    ui.add_sized([96.0, 28.0], egui::Label::new("Fonts"));
                }
                if ui.add_enabled(busy.is_none(), egui::Button::new("Delete")).clicked() { self.ask = Some(Ask::Delete(e.name.clone())) }
            });
        }
        if let Some(i) = use_ { self.set_tool(Tool::Ext(i)) }
        if let Some(i) = build {
            if self.exts.list[i].untrusted { self.ask = Some(Ask::Build(self.exts.list[i].name.clone())) } else { self.build(i, ui.ctx()) }
        }
        if let Some(what) = busy {
            ui.horizontal(|ui| { ui.spinner(); ui.label(what) });
        }

        let row = |ui: &mut egui::Ui, text: &mut String, hint: &str, button: &str| {
            ui.horizontal(|ui| {
                let r = ui.add(egui::TextEdit::singleline(text).hint_text(hint).desired_width(170.0));
                let enter = r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                let ready = busy.is_none() && !text.trim().is_empty();
                ui.add_enabled(ready, egui::Button::new(button)).clicked() || (enter && ready)
            }).inner
        };
        ui.add_space(6.0);
        ui.label(RichText::new("Make your own").strong());
        if row(ui, &mut self.new_ext, "my-extension", "Create") {
            self.set_tool(Tool::Select);
            self.message = match self.exts.create(self.new_ext.trim()) {
                Ok(()) => {
                    if let Ok(i) = self.exts.find(self.new_ext.trim()) { ext::open(&self.exts.list[i].dir.join("src/lib.rs")) }
                    self.new_ext.clear();
                    "Created. Edit the code, then click Build".into()
                }
                Err(e) => e,
            };
        }
        ui.add_space(6.0);
        ui.label(RichText::new("Import").strong());
        let mut source = None;
        ui.add_enabled_ui(busy.is_none(), |ui| ui.horizontal(|ui| {
            if ui.button("Folder").on_hover_text("An extension folder on this computer").clicked() {
                source = rfd::FileDialog::new().pick_folder().map(|p| p.to_string_lossy().into_owned());
            }
            if ui.button("ZIP or font").on_hover_text("A .zip with an extension, or a .ttf / .otf font").clicked() {
                source = rfd::FileDialog::new().add_filter("ZIP or font", &["zip", "ttf", "otf", "ttc"]).pick_file().map(|p| p.to_string_lossy().into_owned());
            }
        }));
        if row(ui, &mut self.link, "https://github.com/...", "Import") { source = Some(std::mem::take(&mut self.link)) }
        if let Some(s) = source {
            let ctx = ui.ctx().clone();
            self.set_tool(Tool::Select);
            self.exts.start_import(s, move || ctx.request_repaint());
        }
    }

    fn build(&mut self, i: usize, ctx: &egui::Context) {
        let ctx = ctx.clone();
        self.set_tool(Tool::Select);
        self.exts.start_build(i, move || ctx.request_repaint());
    }

    fn ask_window(&mut self, ctx: &egui::Context) {
        let Some(ask) = self.ask.clone() else { return };
        let (title, text, yes) = match &ask {
            Ask::Delete(n) => (format!("Delete {n}?"), "This deletes its files, including any code you wrote. It cannot be undone.", "Delete"),
            Ask::Build(n) => (format!("Build {n}?"), "This extension was imported. Building it can run its author's code on your computer, so only build extensions you trust.", "Build"),
        };
        let r = egui::Modal::new(egui::Id::unique("ask")).frame(egui::Frame::popup(&ctx.global_style()).inner_margin(18.0)).show(ctx, |ui| {
            ui.set_width(340.0);
            ui.label(RichText::new(title).size(17.0).strong());
            ui.label(text);
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                let no = ui.button("Cancel").clicked();
                (ui.button(yes).clicked(), no)
            }).inner
        });
        let (yes, no) = r.inner;
        if yes {
            match ask {
                Ask::Delete(n) => {
                    self.set_tool(Tool::Select);
                    self.message = self.exts.delete(&n).map_or_else(|e| e, |_| format!("Deleted {n}"));
                }
                Ask::Build(n) => if let Ok(i) = self.exts.find(&n) { self.build(i, ctx) },
            }
        }
        if yes || no || r.should_close() { self.ask = None }
    }

    fn delete(&mut self) {
        if let Some(i) = self.selected.take() { self.doc.objects.remove(i); }
    }

    fn shortcuts(&mut self, ctx: &egui::Context) {
        if self.ask.is_some() || self.editing.is_some() || ctx.egui_wants_keyboard_input() || !matches!(self.drag, Drag::None) { return }
        let (cmd, shift) = ctx.input(|i| (i.modifiers.command, i.modifiers.shift));
        let key = |k| ctx.input(|i| i.key_pressed(k));
        if cmd {
            if key(Key::Z) { self.step(!shift) }
            if key(Key::Y) { self.step(false) }
            if key(Key::S) { self.file(if shift { "save as" } else { "save" }) }
            if key(Key::O) { self.file("open") }
            return;
        }
        for (t, _, k, _) in TOOLS { if key(k) { self.set_tool(t) } }
        if key(Key::Delete) || key(Key::Backspace) {
            if self.pen.pop().is_none() { self.delete() }
        }
        if key(Key::Enter) { self.finish_pen(false) }
        if key(Key::Escape) { self.pen.clear(); self.preview.clear(); self.selected = None }
    }

    // ───────────── Canvas ─────────────

    fn canvas(&mut self, ui: &mut egui::Ui) {
        let area = ui.available_rect_before_wrap();
        let scale = ((area.width() - 48.0) / W).min((area.height() - 48.0) / H).max(0.1);
        let ppp = ui.ctx().pixels_per_point();
        // Align to whole pixels so lines stay sharp
        let min = area.center() - vec2(W, H) * scale / 2.0;
        let page = Rect::from_min_size(Pos2::new((min.x * ppp).round() / ppp, (min.y * ppp).round() / ppp), vec2(W, H) * scale);
        let to_doc = |p: Pos2| pt((p.x - page.min.x) / scale, (p.y - page.min.y) / scale);
        let to_screen = |p: Point| page.min + vec2(p.x, p.y) * scale;
        let drop = ui.ctx().input(|i| i.pointer.latest_pos()).filter(|p| page.contains(*p)).map_or(pt(W / 2.0, H / 2.0), to_doc);
        self.dropped_and_pasted(ui.ctx(), drop);
        let resp = ui.interact(area, ui.scope_id().with("canvas"), Sense::click_and_drag());
        self.mouse(ui, &resp, to_doc, scale);

        // Redraw only when something changed
        let mut doc = self.doc.clone();
        if let Some(i) = self.editing { doc.objects.remove(i); }
        if self.drawn.as_ref().is_none_or(|d| d.0 != doc || d.1 != self.preview || d.2 != scale * ppp) {
            let mut pm = render::render(&doc, scale * ppp);
            for o in &self.preview {
                render::draw(&mut pm, o, tiny_skia::Transform::from_scale(scale * ppp, scale * ppp));
            }
            let img = egui::ColorImage::from_rgba_premultiplied([pm.width() as usize, pm.height() as usize], pm.data());
            match &mut self.texture {
                Some(t) => t.set(img, egui::TextureOptions::LINEAR),
                None => self.texture = Some(ui.ctx().load_texture("canvas", img, egui::TextureOptions::LINEAR)),
            }
            self.drawn = Some((doc, self.preview.clone(), scale * ppp));
        }
        let p = ui.painter_at(area);
        p.rect_filled(page.expand(1.0), 0.0, look(ui.ctx()).border);
        p.rect_filled(page, 0.0, Color32::WHITE);
        if let Some(t) = &self.texture {
            p.image(t.id(), page, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
        }

        // Selection box
        if let Some(o) = self.selected.filter(|_| self.editing.is_none()).and_then(|i| self.doc.objects.get(i)) {
            let (a, b) = render::bounds(o);
            let r = Rect::from_min_max(to_screen(a), to_screen(b)).expand(4.0);
            p.rect_stroke(r, 0.0, Stroke::new(1.5, ACCENT), egui::StrokeKind::Middle);
            p.circle(r.max, 6.0, Color32::WHITE, Stroke::new(2.0, ACCENT));
        }
        // Pen points and handles
        for (i, n) in self.pen.iter().enumerate() {
            if i + 1 == self.pen.len() && n.after != n.at {
                p.line_segment([to_screen(n.before), to_screen(n.after)], Stroke::new(1.0, ACCENT));
                for h in [n.before, n.after] { p.circle_filled(to_screen(h), 3.5, ACCENT); }
            }
            p.rect(Rect::from_center_size(to_screen(n.at), Vec2::splat(8.0)), 0.0, Color32::WHITE, Stroke::new(1.5, ACCENT), egui::StrokeKind::Middle);
        }
        self.text_editor(ui, to_screen, scale);
    }

    fn text_editor(&mut self, ui: &mut egui::Ui, to_screen: impl Fn(Point) -> Pos2, scale: f32) {
        let Some(o) = self.editing.and_then(|i| self.doc.objects.get_mut(i)) else { return };
        let (_, b) = render::bounds(o);
        let c = o.stroke.unwrap_or([0, 0, 0, 255]);
        let Shape::Text { at, text, size } = &mut o.shape else { return };
        let pos = to_screen(*at);
        let r = Rect::from_min_max(pos, to_screen(b)).expand2(vec2(*size * scale, 0.0));
        let r = Rect::from_min_size(pos, vec2(r.width().max(60.0), r.height()));
        let edit = egui::TextEdit::multiline(text)
            .id(egui::Id::unique("canvas-text"))
            .font(FontId::proportional(*size * scale))
            .text_color(Color32::from_rgba_unmultiplied(c[0], c[1], c[2], c[3]))
            .frame(egui::Frame::NONE)
            .margin(0.0)
            .desired_rows(1)
            .desired_width(f32::INFINITY);
        ui.painter().rect_stroke(r.expand(3.0), 0.0, Stroke::new(1.0, ACCENT), egui::StrokeKind::Outside);
        let resp = ui.scope_builder(egui::UiBuilder::new().max_rect(r), |ui| edit.show(ui).response.response.clone()).inner;
        if ui.ctx().memory(|m| m.focused().is_none()) { resp.request_focus() }
        if ui.input(|i| i.key_pressed(Key::Escape)) { self.finish_text() }
    }

    fn mouse(&mut self, ui: &egui::Ui, resp: &egui::Response, to_doc: impl Fn(Pos2) -> Point, scale: f32) {
        let ctx = ui.ctx();
        let Some(pos) = ctx.input(|i| i.pointer.latest_pos()) else { return };
        let p = to_doc(pos);
        let pressed = resp.contains_pointer() && ctx.input(|i| i.pointer.primary_pressed());
        let released = ctx.input(|i| i.pointer.primary_released());
        let shift = ctx.input(|i| i.modifiers.shift);
        if resp.contains_pointer() {
            ctx.set_cursor_icon(match self.tool { Tool::Select => egui::CursorIcon::Default, Tool::Text => egui::CursorIcon::Text, _ => egui::CursorIcon::Crosshair });
        }

        if pressed {
            if self.editing.is_some() {
                // Clicking outside the text only ends editing
                self.finish_text();
                self.selected = None;
                return;
            }
            self.press(p, scale, resp.double_clicked() || ctx.input(|i| i.pointer.button_double_clicked(egui::PointerButton::Primary)));
        }
        if self.tool == Tool::Select && resp.double_clicked() {
            if let Some(i) = render::hit(&self.doc, p).filter(|&i| matches!(self.doc.objects[i].shape, Shape::Text { .. })) {
                self.drag = Drag::None;
                self.select(Some(i));
                self.editing = Some(i);
                return;
            }
        }

        match &mut self.drag {
            Drag::Draw(path) => {
                // Use every movement within the frame so fast strokes stay smooth
                let moves: Vec<Point> = ctx.input(|i| i.events.iter().filter_map(|e| match e { egui::Event::PointerMoved(p) => Some(to_doc(*p)), _ => None }).collect());
                for m in moves { if path.last().is_none_or(|l| l.distance(m) > 1.0) { path.push(m) } }
                let path = path.clone();
                self.preview = self.make(&path, p, shift);
            }
            Drag::PenHandle => {
                if let Some(n) = self.pen.last_mut() {
                    if n.at.distance(p) * scale > 4.0 {
                        n.after = p;
                        n.before = pt(2.0 * n.at.x - p.x, 2.0 * n.at.y - p.y);
                    }
                }
            }
            Drag::Move { from, original } => {
                let (dx, dy) = (p.x - from.x, p.y - from.y);
                let mut o = original.clone();
                o.map(|q| pt(q.x + dx, q.y + dy));
                if let Some(i) = self.selected { self.doc.objects[i] = o }
            }
            Drag::Resize { a, b, original } => {
                let (a, b) = (*a, *b);
                let mut o = original.clone();
                let f = |lo: f32, hi: f32, now: f32| if hi - lo < 1.0 { 1.0 } else { ((now - lo) / (hi - lo)).max(0.02) };
                let (mut sx, mut sy) = (f(a.x, b.x, p.x), f(a.y, b.y, p.y));
                if shift || matches!(o.shape, Shape::Text { .. } | Shape::Image { .. }) { sx = sx.max(sy); sy = sx }
                o.map(|q| pt(a.x + (q.x - a.x) * sx, a.y + (q.y - a.y) * sy));
                if let Shape::Text { size, .. } = &mut o.shape { *size = (*size * sx).max(4.0); self.text_size = *size }
                if let Some(i) = self.selected { self.doc.objects[i] = o }
            }
            Drag::None => {}
        }
        if self.tool == Tool::Pen {
            // The curve so far plus the next segment to the mouse
            let mut nodes = self.pen.clone();
            if !nodes.is_empty() {
                if matches!(self.drag, Drag::None) { nodes.push(Node { at: p, before: p, after: p }) }
                self.preview = vec![self.object(Shape::Path { nodes, closed: false })];
                if self.preview[0].stroke.is_none() && self.preview[0].fill.is_none() { self.preview[0].stroke = Some([196, 71, 38, 255]) }
            } else { self.preview.clear() }
        }
        if released {
            if let Drag::Draw(_) = self.drag { self.doc.objects.append(&mut self.preview) }
            self.drag = Drag::None;
        }
    }

    fn press(&mut self, p: Point, scale: f32, double: bool) {
        match self.tool {
            Tool::Select => {
                if let Some(o) = self.selected.and_then(|i| self.doc.objects.get(i)) {
                    let (a, b) = render::bounds(o);
                    if pt(b.x + 4.0 / scale, b.y + 4.0 / scale).distance(p) * scale < 12.0 {
                        self.drag = Drag::Resize { a, b, original: o.clone() };
                        return;
                    }
                }
                let i = render::hit(&self.doc, p);
                self.select(i);
                if let Some(i) = i { self.drag = Drag::Move { from: p, original: self.doc.objects[i].clone() } }
            }
            Tool::Paint => render::paint(&mut self.doc, p, self.paint),
            Tool::Text => {
                let line = fonts::line_height(self.text_size);
                let mut o = self.object(Shape::Text { at: pt(p.x, p.y - line / 2.0), text: String::new(), size: self.text_size });
                o.stroke = Some(self.stroke.color);
                self.doc.objects.push(o);
                self.selected = Some(self.doc.objects.len() - 1);
                self.editing = self.selected;
            }
            Tool::Pen => {
                let near = |n: &Node| n.at.distance(p) * scale < 8.0;
                if self.pen.len() > 1 && near(&self.pen[0]) { return self.finish_pen(true) }
                if self.pen.last().is_some_and(near) {
                    if double || self.pen.len() > 1 { self.finish_pen(false) }
                    return;
                }
                self.pen.push(Node { at: p, before: p, after: p });
                self.drag = Drag::PenHandle;
            }
            _ => self.drag = Drag::Draw(vec![p]),
        }
    }

    /// Objects produced by a drag
    fn make(&mut self, path: &[Point], end: Point, shift: bool) -> Vec<Object> {
        let a = path[0];
        let (mut dx, mut dy) = (end.x - a.x, end.y - a.y);
        if self.tool == Tool::Brush {
            let mut o = self.object(Shape::Brush(path.to_vec()));
            o.stroke = Some(self.stroke.color);
            return vec![o];
        }
        if let Tool::Ext(i) = self.tool {
            let input = Canvas {
                start: Some(a), end: Some(end), path: path.to_vec(),
                stroke: self.stroke.get(), fill: self.fill.get(), width: self.width, objects: vec![],
            };
            return match self.exts.list.get(i).map_or(Err("Extension not found".into()), |e| e.run(&input)) {
                Ok(o) => o,
                Err(e) => { self.message = e; self.drag = Drag::None; vec![] }
            };
        }
        if a.distance(end) < 3.0 { return vec![] }
        if shift && self.tool == Tool::Arrow {
            let step = std::f32::consts::FRAC_PI_4;
            let (t, r) = ((dy.atan2(dx) / step).round() * step, dx.hypot(dy));
            (dx, dy) = (r * t.cos(), r * t.sin());
        } else if shift {
            let m = dx.abs().max(dy.abs());
            (dx, dy) = (m.copysign(dx), m.copysign(dy));
        }
        let e = pt(a.x + dx, a.y + dy);
        // Keep shapes upright whichever way the user drags
        let (lo, hi) = (pt(a.x.min(e.x), a.y.min(e.y)), pt(a.x.max(e.x), a.y.max(e.y)));
        let mut o = self.object(match self.tool {
            Tool::Rect => Shape::Rect(lo, hi),
            Tool::Triangle => Shape::Polygon(lo, hi, 3),
            Tool::Ellipse => Shape::Ellipse(lo, hi),
            Tool::Polygon => Shape::Polygon(lo, hi, self.sides),
            _ => Shape::Arrow(a, e),
        });
        if self.tool == Tool::Arrow { o.stroke = Some(self.stroke.color) }
        vec![o]
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        match self.exts.poll() {
            Some(r) => {
                // The list may have changed order
                if matches!(self.tool, Tool::Ext(_)) { self.set_tool(Tool::Select) }
                match r { Ok(m) => self.message = m, Err(e) => self.error = e }
            }
            None => {}
        }
        // Text boxes use the same fonts as the canvas
        if self.font_version != Some(fonts::version()) {
            self.font_version = Some(fonts::version());
            set_fonts(&ctx);
        }
        self.watch(&ctx);
        self.shortcuts(&ctx);

        let panel = egui::Frame::new().fill(look(&ctx).panel).inner_margin(10.0);
        egui::Panel::top("top").frame(panel).show(ui, |ui| self.top_bar(ui));
        egui::Panel::bottom("hint").frame(panel).show(ui, |ui| {
            let tip = match self.tool {
                Tool::Ext(_) => "Drag on the canvas and the extension draws",
                t => TOOLS.iter().find(|x| x.0 == t).unwrap().3,
            };
            ui.label(if self.message.is_empty() { tip } else { &self.message });
        });
        egui::Panel::left("tools").frame(panel).resizable(false).exact_size(150.0).show(ui, |ui| self.tool_bar(ui));
        egui::Panel::right("style").frame(panel).resizable(false).exact_size(292.0).show(ui, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| {
                self.style_panel(ui);
                ui.add_space(8.0);
                ui.separator();
                self.ext_panel(ui);
            });
        });
        egui::CentralPanel::default().frame(egui::Frame::new().fill(look(&ctx).desk)).show(ui, |ui| self.canvas(ui));

        if !self.error.is_empty() {
            let mut open = true;
            egui::Window::new("Something went wrong").open(&mut open).default_size([680.0, 360.0]).show(&ctx, |ui| {
                egui::ScrollArea::both().show(ui, |ui| {
                    ui.add(egui::Label::new(RichText::new(&self.error).monospace()).selectable(true).extend());
                });
            });
            if !open { self.error.clear() }
        }

        self.ask_window(&ctx);

        // Record an undo step on release (a whole drag or text edit counts as one)
        if self.editing.is_none() && !ctx.input(|i| i.pointer.any_down()) { self.commit() }
    }
}

/// Button that opens the color picker
fn color_button(ui: &mut egui::Ui, c: &mut Color, on: bool) -> bool {
    let mut v = Color32::from_rgba_unmultiplied(c[0], c[1], c[2], c[3]);
    let r = ui.scope(|ui| {
        ui.spacing_mut().interact_size = vec2(56.0, 26.0);
        if !on { ui.set_opacity(0.35) }
        ui.color_edit_button_srgba(&mut v).on_hover_text("Click to pick any color")
    }).inner;
    if r.changed() { *c = v.to_srgba_unmultiplied() }
    r.changed()
}

fn theme_file() -> PathBuf {
    ext::data_dir().join("theme")
}

fn written(p: &std::path::Path) -> Option<SystemTime> {
    std::fs::metadata(p).and_then(|m| m.modified()).ok()
}

fn icon(p: &egui::Painter, c: Pos2, tool: Tool, color: Color32) {
    let s = Stroke::new(1.8, color);
    let at = |x: f32, y: f32| c + vec2(x, y);
    let line = |pts: &[(f32, f32)]| { p.line(pts.iter().map(|q| at(q.0, q.1)).collect(), s); };
    match tool {
        Tool::Select => line(&[(-5., -9.), (-5., 6.), (-1., 2.), (3., 9.), (5.5, 7.5), (2., 1.), (7., 1.), (-5., -9.)]),
        Tool::Brush => line(&[(-10., 5.), (-7., -2.), (-3., -5.), (-1., 0.), (0., 5.), (4., 4.), (7., -2.), (10., -7.)]),
        Tool::Pen => {
            let curve: Vec<_> = (0..=16).map(|i| { let t = i as f32 / 16.0 * std::f32::consts::PI; (-8.0 * t.cos(), 6.0 - 12.0 * t.sin()) }).collect();
            line(&curve);
            for x in [-8.0, 8.0] { p.rect_filled(Rect::from_center_size(at(x, 6.), Vec2::splat(6.0)), 0.0, color); }
        }
        Tool::Paint => {
            line(&[(-9., 1.), (0., -8.), (7., -1.), (-2., 8.), (-9., 1.), (7., -1.)]);
            p.circle_filled(at(9., 6.), 2.5, color);
        }
        Tool::Rect => line(&[(-9., -7.), (9., -7.), (9., 7.), (-9., 7.), (-9., -7.5)]),
        Tool::Triangle => line(&[(0., -8.), (9., 7.), (-9., 7.), (0., -8.)]),
        Tool::Ellipse => { p.circle_stroke(c, 8.5, s); }
        Tool::Polygon => line(&[(-5., -8.), (5., -8.), (10., 0.), (5., 8.), (-5., 8.), (-10., 0.), (-5., -8.)]),
        Tool::Arrow => { line(&[(-8., 8.), (8., -8.)]); line(&[(-1., -8.), (8., -8.), (8., 1.)]) }
        Tool::Text => { line(&[(-7., -5.), (-7., -8.), (7., -8.), (7., -5.)]); line(&[(0., -8.), (0., 8.)]); line(&[(-3., 8.), (3., 8.)]) }
        Tool::Image => {
            line(&[(-9., -7.), (9., -7.), (9., 7.), (-9., 7.), (-9., -7.5)]);
            line(&[(-8., 5.), (-3., -1.), (1., 3.), (4., 0.), (8., 4.)]);
            p.circle_filled(at(4., -3.5), 1.8, color);
        }
        Tool::Ext(_) => {}
    }
}

fn set_fonts(ctx: &egui::Context) {
    let mut defs = egui::FontDefinitions::default();
    let mut names = vec![];
    for (i, f) in fonts::list().iter().enumerate() {
        let mut data = egui::FontData::from_owned(f.data.clone());
        data.index = f.index;
        names.push(format!("sd{i}"));
        defs.font_data.insert(names[i].clone(), data.into());
    }
    defs.families.get_mut(&egui::FontFamily::Monospace).unwrap().extend(names.clone());
    let main = defs.families.get_mut(&egui::FontFamily::Proportional).unwrap();
    main.splice(0..0, names);
    ctx.set_fonts(defs);
}

fn logo() -> egui::IconData {
    eframe::icon_data::from_png_bytes(LOGO).expect("logo.png is valid")
}

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_icon(logo())
            .with_app_id("simple-draw").with_inner_size([1280.0, 800.0]).with_min_inner_size([900.0, 600.0]),
        ..Default::default()
    };
    eframe::run_native("Simple Draw", options, Box::new(|cc| Ok(Box::new(App::new(cc)))))
}
