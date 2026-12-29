//! Drawing engine: the screen, PNG, SVG and paint tool all use `parts()`.
use crate::{fonts, picture};
use simple_draw_sdk::*;
use serde::{Deserialize, Serialize};
use tiny_skia as sk;

pub const W: f32 = 1280.0;
pub const H: f32 = 800.0;

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Doc {
    pub background: Color,
    pub objects: Vec<Object>,
}

impl Default for Doc {
    fn default() -> Self {
        Doc { background: [255; 4], objects: vec![] }
    }
}

impl Doc {
    pub fn load(p: &std::path::Path) -> Result<Doc, String> {
        let data = std::fs::read(p).map_err(|e| format!("Could not open {}: {e}", p.display()))?;
        serde_json::from_slice(&data).map_err(|e| format!("{} is not a Simple Draw file: {e}", p.display()))
    }

    /// Writes .png, .svg or a Simple Draw file, depending on the name
    pub fn save(&self, p: &std::path::Path, scale: f32) -> Result<(), String> {
        let data = match p.extension().and_then(|e| e.to_str()).map(|e| e.to_lowercase()).as_deref() {
            Some("png") => render(self, scale).encode_png().map_err(|e| e.to_string())?,
            Some("svg") => svg(self).into_bytes(),
            _ => serde_json::to_vec(self).map_err(|e| e.to_string())?,
        };
        // Write next to the file first, so the app never sees a half-written one
        let mut tmp = p.as_os_str().to_owned();
        tmp.push(".tmp");
        std::fs::write(&tmp, data).and_then(|_| std::fs::rename(&tmp, p)).map_err(|e| format!("Could not save {}: {e}", p.display()))
    }
}

struct Part {
    path: sk::Path,
    fill: Option<Color>,
    stroke: Option<Color>,
    width: f32,
}

fn polyline(b: &mut sk::PathBuilder, p: &[Point]) {
    for (i, p) in p.iter().enumerate() {
        if i == 0 { b.move_to(p.x, p.y) } else { b.line_to(p.x, p.y) }
    }
}

fn polygon(a: Point, c: Point, sides: u32) -> Vec<Point> {
    let raw: Vec<Point> = (0..sides.max(3))
        .map(|i| {
            // Point up for odd sides, flat top for even sides
            let turn = if sides % 2 == 0 { 0.5 } else { 0.0 };
            let t = (i as f32 + turn) / sides.max(3) as f32 * std::f32::consts::TAU;
            pt(t.sin(), -t.cos())
        })
        .collect();
    let (lo, hi) = extent(&raw);
    raw.iter()
        .map(|p| pt(a.x + (p.x - lo.x) / (hi.x - lo.x) * (c.x - a.x), a.y + (p.y - lo.y) / (hi.y - lo.y) * (c.y - a.y)))
        .collect()
}

fn extent(p: &[Point]) -> (Point, Point) {
    p.iter().fold((pt(f32::MAX, f32::MAX), pt(f32::MIN, f32::MIN)), |(l, h), p| {
        (pt(l.x.min(p.x), l.y.min(p.y)), pt(h.x.max(p.x), h.y.max(p.y)))
    })
}

fn parts(o: &Object) -> Vec<Part> {
    let mut b = sk::PathBuilder::new();
    let (mut fill, mut stroke, mut out) = (o.fill, o.stroke, vec![]);
    match &o.shape {
        Shape::Brush(p) => {
            fill = None;
            if let Some(p0) = p.first() {
                // Smooth curves between points
                b.move_to(p0.x, p0.y);
                for w in p.windows(2) {
                    b.quad_to(w[0].x, w[0].y, (w[0].x + w[1].x) / 2.0, (w[0].y + w[1].y) / 2.0);
                }
                let l = p[p.len() - 1];
                b.line_to(l.x + if p.len() == 1 { 0.01 } else { 0.0 }, l.y);
            }
        }
        Shape::Path { nodes, closed } => {
            if let Some(n) = nodes.first() {
                b.move_to(n.at.x, n.at.y);
                let next = nodes.iter().skip(1).chain(nodes.first().filter(|_| *closed));
                for (p, n) in nodes.iter().zip(next) {
                    b.cubic_to(p.after.x, p.after.y, n.before.x, n.before.y, n.at.x, n.at.y);
                }
                if *closed { b.close() }
            }
        }
        // The picture itself is drawn separately; this is its optional border
        Shape::Image { a: p, b: q, .. } => {
            fill = None;
            polyline(&mut b, &[*p, pt(q.x, p.y), *q, pt(p.x, q.y)]);
            b.close();
        }
        Shape::Rect(p, q) => {
            polyline(&mut b, &[*p, pt(q.x, p.y), *q, pt(p.x, q.y)]);
            b.close();
        }
        Shape::Ellipse(p, q) => {
            let (l, h) = extent(&[*p, *q]);
            if let Some(r) = sk::Rect::from_ltrb(l.x, l.y, h.x, h.y) { b.push_oval(r) }
        }
        Shape::Polygon(p, q, n) => {
            polyline(&mut b, &polygon(*p, *q, *n));
            b.close();
        }
        Shape::Arrow(p, q) => {
            fill = None;
            let d = p.distance(*q).max(0.01);
            let (ux, uy) = ((q.x - p.x) / d, (q.y - p.y) / d);
            let head = (o.width * 4.0 + 6.0).min(d);
            let base = pt(q.x - ux * head, q.y - uy * head);
            let s = head * 0.5;
            let mut h = sk::PathBuilder::new();
            polyline(&mut h, &[*q, pt(base.x - uy * s, base.y + ux * s), pt(base.x + uy * s, base.y - ux * s)]);
            h.close();
            if let Some(path) = h.finish() { out.push(Part { path, fill: o.stroke, stroke: None, width: 0.0 }) }
            // End the line inside the arrowhead
            polyline(&mut b, &[*p, pt(base.x + ux * head * 0.2, base.y + uy * head * 0.2)]);
        }
        Shape::Text { at, text: t, size } => {
            fonts::layout(&mut b, at.x, at.y, t, *size);
            (fill, stroke) = (o.stroke, None);
        }
        Shape::Area(c) => {
            for c in c {
                polyline(&mut b, c);
                b.close();
            }
        }
    }
    if let Some(path) = b.finish() { out.push(Part { path, fill, stroke, width: o.width }) }
    out
}

/// Selection box
pub fn bounds(o: &Object) -> (Point, Point) {
    if let Shape::Text { at, text: t, size } = &o.shape {
        let (w, h) = fonts::layout(&mut sk::PathBuilder::new(), at.x, at.y, t, *size);
        return (*at, pt(at.x + w, at.y + h));
    }
    let b: Vec<Point> = parts(o)
        .iter()
        .filter_map(|p| p.path.compute_tight_bounds())
        .flat_map(|r| [pt(r.left(), r.top()), pt(r.right(), r.bottom())])
        .collect();
    if b.is_empty() { (pt(0.0, 0.0), pt(0.0, 0.0)) } else { extent(&b) }
}

pub fn draw(pm: &mut sk::Pixmap, o: &Object, t: sk::Transform) {
    let paint = |c: Color| {
        let mut p = sk::Paint { anti_alias: true, ..Default::default() };
        p.set_color_rgba8(c[0], c[1], c[2], c[3]);
        p
    };
    if let Shape::Image { a, b, data } = &o.shape { picture::draw(pm, *a, *b, data, t) }
    for p in parts(o) {
        if let Some(c) = p.fill {
            let rule = if matches!(o.shape, Shape::Area(_)) { sk::FillRule::EvenOdd } else { sk::FillRule::Winding };
            pm.fill_path(&p.path, &paint(c), rule, t, None);
        }
        if let Some(c) = p.stroke.filter(|_| p.width > 0.0) {
            let sharp = matches!(o.shape, Shape::Rect(..) | Shape::Polygon(..) | Shape::Image { .. });
            let s = sk::Stroke {
                width: p.width,
                line_cap: sk::LineCap::Round,
                line_join: if sharp { sk::LineJoin::Miter } else { sk::LineJoin::Round },
                ..Default::default()
            };
            pm.stroke_path(&p.path, &paint(c), &s, t, None);
        }
    }
}

pub fn render(doc: &Doc, scale: f32) -> sk::Pixmap {
    let mut pm = sk::Pixmap::new((W * scale).round().max(1.0) as u32, (H * scale).round().max(1.0) as u32).unwrap();
    let c = doc.background;
    pm.fill(sk::Color::from_rgba8(c[0], c[1], c[2], c[3]));
    for o in &doc.objects {
        draw(&mut pm, o, sk::Transform::from_scale(scale, scale));
    }
    pm
}

/// Whether the object is actually painted at this point (`r` is the tolerance in pixels)
fn painted(o: &Object, p: Point, r: u32) -> bool {
    let n = r * 2 + 1;
    let mut pm = sk::Pixmap::new(n, n).unwrap();
    draw(&mut pm, o, sk::Transform::from_translate(r as f32 + 0.5 - p.x, r as f32 + 0.5 - p.y));
    pm.pixels().iter().any(|p| p.alpha() > 40)
}

/// Topmost object at the click. Also matches inside empty shapes and between letters
pub fn hit(doc: &Doc, p: Point) -> Option<usize> {
    let all = || (0..doc.objects.len()).rev();
    all().find(|&i| painted(&doc.objects[i], p, 4)).or_else(|| {
        all().find(|&i| {
            let o = &doc.objects[i];
            let (a, b) = bounds(o);
            let inside = p.x >= a.x && p.y >= a.y && p.x <= b.x && p.y <= b.y;
            inside && (matches!(o.shape, Shape::Text { .. } | Shape::Image { .. }) || (closed(o) && painted(&solid(o), p, 0)))
        })
    })
}

fn closed(o: &Object) -> bool {
    matches!(
        o.shape,
        Shape::Rect(..) | Shape::Ellipse(..) | Shape::Polygon(..) | Shape::Area(_) | Shape::Path { closed: true, .. }
    )
}

fn solid(o: &Object) -> Object {
    Object { fill: Some([255, 0, 0, 255]), stroke: o.stroke.map(|_| [0, 0, 255, 255]), ..o.clone() }
}

// ───────────── Paint ─────────────

/// Fills the connected area of the same color
pub fn paint(doc: &mut Doc, at: Point, color: Color) {
    const S: f32 = 2.0; // render at double size for accurate edges
    let pm = render(doc, S);
    let (w, h) = (pm.width() as i32, pm.height() as i32);
    let (x0, y0) = ((at.x * S) as i32, (at.y * S) as i32);
    if x0 < 0 || y0 < 0 || x0 >= w || y0 >= h { return }
    let px = pm.pixels();
    let base = px[(y0 * w + x0) as usize];
    let same = |i: usize| {
        let p = px[i];
        let d = |a: u8, b: u8| (a as i32 - b as i32).abs();
        d(p.red(), base.red()).max(d(p.green(), base.green())).max(d(p.blue(), base.blue())) <= 40
    };
    let mut region = vec![false; (w * h) as usize];
    let mut stack = vec![(x0, y0)];
    while let Some((x, y)) = stack.pop() {
        let i = (y * w + x) as usize;
        if region[i] || !same(i) { continue }
        region[i] = true;
        if x > 0 { stack.push((x - 1, y)) }
        if y > 0 { stack.push((x, y - 1)) }
        if x + 1 < w { stack.push((x + 1, y)) }
        if y + 1 < h { stack.push((x, y + 1)) }
    }
    if region.iter().all(|r| *r) && doc.objects.is_empty() {
        doc.background = color;
        return;
    }

    // If the area is the whole inside of one shape, set that shape's fill (it then moves with the shape)
    for i in (0..doc.objects.len()).rev() {
        let o = &doc.objects[i];
        if closed(o) && painted(&solid(o), at, 0) {
            let mut m = sk::Pixmap::new(w as u32, h as u32).unwrap();
            draw(&mut m, &solid(o), sk::Transform::from_scale(S, S));
            let inside: Vec<bool> = m.pixels().iter().map(|p| p.red() > 250).collect();
            let touched: Vec<bool> = m.pixels().iter().map(|p| p.alpha() > 0).collect();
            let core = invert(&grow(&invert(&inside), w, h, 4));
            let area = core.iter().filter(|c| **c).count();
            let missed = core.iter().zip(&region).filter(|(c, r)| **c && !**r).count();
            let spilled = region.iter().zip(&touched).filter(|(r, t)| **r && !**t).count();
            if area > 0 && missed * 200 <= area && spilled * 200 <= area {
                doc.objects[i].fill = Some(color);
                return;
            }
        }
    }

    // Otherwise turn the area into a new object just above whatever was visible there.
    // It is grown slightly so it tucks under the lines above and leaves no gap
    let below = (0..doc.objects.len()).rev().find(|&i| painted(&doc.objects[i], at, 0));
    let shape = Shape::Area(trace(&grow(&region, w, h, 2), w, h, S));
    doc.objects.insert(below.map_or(0, |i| i + 1), Object { shape, stroke: None, fill: Some(color), width: 0.0 });
}

fn invert(m: &[bool]) -> Vec<bool> {
    m.iter().map(|b| !b).collect()
}

fn grow(m: &[bool], w: i32, h: i32, r: i32) -> Vec<bool> {
    let mut out = m.to_vec();
    let disc: Vec<(i32, i32)> =
        (-r..=r).flat_map(|y| (-r..=r).map(move |x| (x, y))).filter(|(x, y)| x * x + y * y <= r * r + 1).collect();
    for y in 0..h {
        for x in 0..w {
            if !m[(y * w + x) as usize] { continue }
            let get = |x: i32, y: i32| x < 0 || y < 0 || x >= w || y >= h || m[(y * w + x) as usize];
            if get(x - 1, y) && get(x + 1, y) && get(x, y - 1) && get(x, y + 1) { continue }
            for (dx, dy) in &disc {
                let (a, b) = (x + dx, y + dy);
                if a >= 0 && b >= 0 && a < w && b < h { out[(b * w + a) as usize] = true }
            }
        }
    }
    out
}

/// Follows the border of the filled pixels to get vector outlines
fn trace(m: &[bool], w: i32, h: i32, scale: f32) -> Vec<Vec<Point>> {
    let get = |x: i32, y: i32| x >= 0 && y >= 0 && x < w && y < h && m[(y * w + x) as usize];
    // Directions: 0 right, 1 down, 2 left, 3 up. The inside is always on the right
    const D: [(i32, i32); 4] = [(1, 0), (0, 1), (-1, 0), (0, -1)];
    let edge = |x: i32, y: i32, d: usize| match d {
        0 => get(x, y) && !get(x, y - 1),
        1 => get(x - 1, y) && !get(x, y),
        2 => get(x - 1, y - 1) && !get(x - 1, y),
        _ => get(x, y - 1) && !get(x - 1, y - 1),
    };
    let mut seen = vec![false; (w * h) as usize];
    let mut out = vec![];
    for y in 0..h {
        for x in 0..w {
            if seen[(y * w + x) as usize] || !edge(x, y, 0) { continue }
            let (mut cx, mut cy, mut d, mut line) = (x, y, 0usize, vec![]);
            loop {
                if d == 0 { seen[(cy * w + cx) as usize] = true }
                line.push(pt((cx as f32 + D[d].0 as f32 / 2.0) / scale, (cy as f32 + D[d].1 as f32 / 2.0) / scale));
                (cx, cy) = (cx + D[d].0, cy + D[d].1);
                d = [(d + 1) % 4, d, (d + 3) % 4].into_iter().find(|&d| edge(cx, cy, d)).unwrap();
                if (cx, cy, d) == (x, y, 0) { break }
            }
            let half = line.len() / 2;
            let mut simple = simplify(&line[..=half], 0.3);
            simple.pop();
            simple.extend(simplify(&line[half..], 0.3));
            out.push(simple);
        }
    }
    out
}

/// Drops points that are nearly on a straight line (Douglas–Peucker)
fn simplify(p: &[Point], eps: f32) -> Vec<Point> {
    let mut keep = vec![false; p.len()];
    keep[0] = true;
    keep[p.len() - 1] = true;
    let mut stack = vec![(0, p.len() - 1)];
    while let Some((a, b)) = stack.pop() {
        let (dx, dy, len) = (p[b].x - p[a].x, p[b].y - p[a].y, p[a].distance(p[b]));
        let far = (a + 1..b)
            .map(|i| {
                let q = p[i];
                let d = if len < 1e-6 { q.distance(p[a]) } else { ((q.x - p[a].x) * dy - (q.y - p[a].y) * dx).abs() / len };
                (i, d)
            })
            .max_by(|a, b| a.1.total_cmp(&b.1));
        if let Some((i, d)) = far.filter(|f| f.1 > eps) {
            debug_assert!(d > eps);
            keep[i] = true;
            stack.extend([(a, i), (i, b)]);
        }
    }
    p.iter().zip(keep).filter(|(_, k)| *k).map(|(p, _)| *p).collect()
}

// ───────────── SVG ─────────────

pub fn svg(doc: &Doc) -> String {
    let attr = |name: &str, c: Option<Color>| match c {
        Some(c) => format!(r##" {name}="#{:02x}{:02x}{:02x}" {name}-opacity="{:.3}""##, c[0], c[1], c[2], c[3] as f32 / 255.0),
        None => format!(r#" {name}="none""#),
    };
    let mut s = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {W} {H}\">\n<rect width=\"100%\" height=\"100%\"{}/>\n",
        attr("fill", Some(doc.background))
    );
    for o in &doc.objects {
        if let Shape::Image { a, b, data } = &o.shape {
            s += &format!(
                "<image x=\"{:.2}\" y=\"{:.2}\" width=\"{:.2}\" height=\"{:.2}\" preserveAspectRatio=\"none\" href=\"data:{};base64,{data}\"/>\n",
                a.x, a.y, b.x - a.x, b.y - a.y, picture::mime(data)
            );
        }
        for p in parts(o) {
            let mut d = String::new();
            for seg in p.path.segments() {
                use sk::PathSegment::*;
                d += &match seg {
                    MoveTo(a) => format!("M{:.2} {:.2}", a.x, a.y),
                    LineTo(a) => format!("L{:.2} {:.2}", a.x, a.y),
                    QuadTo(a, b) => format!("Q{:.2} {:.2} {:.2} {:.2}", a.x, a.y, b.x, b.y),
                    CubicTo(a, b, c) => format!("C{:.2} {:.2} {:.2} {:.2} {:.2} {:.2}", a.x, a.y, b.x, b.y, c.x, c.y),
                    Close => "Z".into(),
                };
            }
            let rule = if matches!(o.shape, Shape::Area(_)) { r#" fill-rule="evenodd""# } else { "" };
            let join = if matches!(o.shape, Shape::Rect(..) | Shape::Polygon(..) | Shape::Image { .. }) { "miter" } else { "round" };
            s += &format!(
                "<path d=\"{d}\"{}{}{rule} stroke-width=\"{}\" stroke-linecap=\"round\" stroke-linejoin=\"{join}\"/>\n",
                attr("fill", p.fill), attr("stroke", p.stroke.filter(|_| p.width > 0.0)), p.width
            );
        }
    }
    s + "</svg>\n"
}

#[cfg(test)]
mod tests {
    use super::*;
    fn obj(shape: Shape) -> Object {
        Object { shape, stroke: Some([0, 0, 0, 255]), fill: None, width: 4.0 }
    }
    const RED: Color = [255, 0, 0, 255];
    fn at(d: &Doc, x: u32, y: u32) -> [u8; 3] {
        let p = render(d, 1.0).pixel(x, y).unwrap();
        [p.red(), p.green(), p.blue()]
    }

    #[test]
    fn paint_whole_shape_sets_its_fill() {
        for s in [Shape::Rect(pt(100., 100.), pt(300., 300.)), Shape::Ellipse(pt(300., 300.), pt(100., 100.)), Shape::Polygon(pt(100., 100.), pt(300., 300.), 3)] {
            let mut d = Doc { objects: vec![obj(s)], ..Default::default() };
            paint(&mut d, pt(200., 220.), RED);
            assert_eq!(d.objects.len(), 1);
            assert_eq!(d.objects[0].fill, Some(RED));
            paint(&mut d, pt(200., 220.), [0, 255, 0, 255]);
            assert_eq!(d.objects[0].fill, Some([0, 255, 0, 255]));
        }
    }
    #[test]
    fn paint_only_the_clicked_part() {
        let mut d = Doc { objects: vec![obj(Shape::Rect(pt(100., 100.), pt(300., 300.))), obj(Shape::Brush(vec![pt(200., 50.), pt(200., 350.)]))], ..Default::default() };
        paint(&mut d, pt(150., 200.), RED);
        assert_eq!(at(&d, 150, 200), [255, 0, 0]);
        assert_eq!(at(&d, 250, 200), [255, 255, 255]);
        assert_eq!(at(&d, 50, 200), [255, 255, 255]);
        assert_eq!(at(&d, 200, 200), [0, 0, 0]); // the line is untouched
        // painting again with another color works
        paint(&mut d, pt(150., 200.), [0, 0, 255, 255]);
        assert_eq!(at(&d, 150, 200), [0, 0, 255]);
    }
    #[test]
    fn paint_background_keeps_holes() {
        let mut d = Doc::default();
        paint(&mut d, pt(5., 5.), [0, 0, 255, 255]);
        assert_eq!(d.background, [0, 0, 255, 255]);
        d.objects.push(obj(Shape::Ellipse(pt(100., 100.), pt(300., 300.))));
        paint(&mut d, pt(5., 5.), RED);
        assert_eq!(at(&d, 700, 700), [255, 0, 0]);
        assert_eq!(at(&d, 200, 200), [0, 0, 255]);
    }
    #[test]
    fn hollow_shapes_can_be_picked_from_inside() {
        let d = Doc { objects: vec![obj(Shape::Rect(pt(100., 100.), pt(300., 300.)))], ..Default::default() };
        assert_eq!(hit(&d, pt(200., 200.)), Some(0));
        assert_eq!(hit(&d, pt(400., 200.)), None);
    }
    #[test]
    fn project_and_svg_export() {
        let mut d = Doc { objects: vec![obj(Shape::Text { at: pt(50., 50.), text: "\u{d55c}\u{ae00} test".into(), size: 60.0 }), obj(Shape::Arrow(pt(50., 200.), pt(300., 260.)))], ..Default::default() };
        paint(&mut d, pt(700., 700.), RED);
        assert!(serde_json::from_slice::<Doc>(&serde_json::to_vec(&d).unwrap()).unwrap() == d);
        let s = svg(&d);
        assert!(s.contains("fill-rule=\"evenodd\"") && !s.contains("NaN"));
        std::fs::write(std::env::temp_dir().join("simple-draw-test.svg"), s).unwrap();
        std::fs::write(std::env::temp_dir().join("simple-draw-test.png"), render(&d, 1.0).encode_png().unwrap()).unwrap();
    }

    #[test]
    fn other_languages_have_glyphs() {
        let width = |t: &str| fonts::layout(&mut sk::PathBuilder::new(), 0.0, 0.0, t, 50.0).0;
        // Arabic letters join up, so a word is narrower than its letters written apart
        assert!(width("\u{645}\u{62d}\u{645}\u{62f}") < ["\u{645}", "\u{62d}", "\u{645}", "\u{62f}"].iter().map(|c| width(c)).sum::<f32>());
        let d = Doc { objects: vec![Object { width: 0.0, ..obj(Shape::Text { at: pt(40., 40.), size: 60.0, text:
            "English \u{d55c}\u{ad6d}\u{c5b4} \u{65e5}\u{672c}\u{8a9e} \u{4e2d}\u{6587}\n\u{645}\u{631}\u{62d}\u{628}\u{627} Hello 123 \u{5e9}\u{5dc}\u{5d5}\u{5dd}\n\u{928}\u{92e}\u{938}\u{94d}\u{924}\u{947} \u{e2a}\u{e27}\u{e31}\u{e2a}\u{e14}\u{e35} \u{41f}\u{440}\u{438}\u{432}\u{435}\u{442} \u{1f600}".into() }) }], ..Default::default() };
        d.save(&std::env::temp_dir().join("simple-draw-languages.png"), 1.0).unwrap();
    }

    #[test]
    fn pictures_keep_colors_and_transparency() {
        let mut img = image::RgbaImage::from_pixel(4000, 2000, image::Rgba([0, 0, 255, 255]));
        let photo = picture::object(img.clone().into(), pt(100., 100.), false, Some(400.0)).unwrap();
        assert_eq!(bounds(&photo), (pt(100., 100.), pt(500., 300.)));
        img.put_pixel(0, 0, image::Rgba([0, 0, 0, 0]));
        for x in 0..2000 { for y in 0..2000 { img.put_pixel(x, y, image::Rgba([0, 0, 0, 0])) } }
        let see_through = picture::object(img.into(), pt(640., 600.), true, Some(400.0)).unwrap();
        let mut d = Doc { background: [255, 0, 0, 255], objects: vec![photo, see_through] };
        let blue = at(&d, 300, 200);
        assert!(blue[2] > 250 && blue[0] < 5, "{blue:?}");
        assert_eq!(at(&d, 500, 600), [255, 0, 0]);
        assert_eq!(at(&d, 760, 600), [0, 0, 255]);
        assert_eq!(hit(&d, pt(500., 600.)), Some(1));
        assert!(serde_json::from_slice::<Doc>(&serde_json::to_vec(&d).unwrap()).unwrap() == d);
        let s = svg(&d);
        assert!(s.contains("data:image/jpeg;base64,") && s.contains("data:image/png;base64,"));
        d.objects[0].map(|p| pt(p.x + 100., p.y));
        assert_eq!(at(&d, 150, 200), [255, 0, 0]);
    }
}
