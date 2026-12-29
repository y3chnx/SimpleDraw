//! `sd`: draw, edit and export Simple Draw files from the command line.
use simple_draw::{ext, picture, render::{self, Doc, H, W}};
use simple_draw_sdk::{pt, Canvas, Color, Node, Object, Point, Shape};
use std::{collections::HashMap, path::{Path, PathBuf}, process::ExitCode};

const HELP: &str = "\
sd - Simple Draw from the command line

The canvas is 1280 x 800. Points are x,y with 0,0 at the top left.
If the file is open in the app, changes show up there right away.

FILES
  sd new FILE [--background COLOR]     Create an empty drawing (.sdraw)
  sd open FILE                         Open it in the app
  sd list FILE                         Show the objects and their numbers
  sd export FILE OUT.png|OUT.svg [--scale 2]

DRAW   options: --stroke COLOR  --fill COLOR  --width N
  sd brush FILE X,Y X,Y ...            Freehand line
  sd pen FILE X,Y X,Y ... [--closed]   Curve; X,Y:HX,HY adds a curve handle
  sd rect | ellipse | triangle FILE X,Y X,Y
  sd polygon FILE X,Y X,Y [--sides 6]
  sd arrow FILE X,Y X,Y
  sd text FILE X,Y \"Hello\" [--size 48]  Text color is --stroke
  sd image FILE PICTURE [X,Y] [--size WIDTH]
                                          Photo (png jpg webp gif bmp, heic on a Mac)
  sd paint FILE X,Y --fill COLOR       Fill the area at a point
  sd background FILE COLOR

EDIT   N is the number shown by list
  sd edit FILE N [--stroke --fill --width --size --sides --text]
  sd move FILE N DX,DY
  sd resize FILE N FACTOR
  sd front | back | delete FILE N

EXTENSIONS
  sd ext list
  sd ext new NAME                      Create one and print where its code is
  sd ext import FOLDER | FILE.zip | FONT.ttf | https://github.com/...
  sd ext build NAME [--trust]          --trust is needed once for imported ones
  sd ext run NAME FILE X,Y X,Y ...     Draw with it along these points
  sd ext delete NAME                   Deletes its code too

COLOR is a name (black white gray red orange yellow green teal blue purple pink
brown), #rgb, #rrggbb, #rrggbbaa, or none.
";

type Res<T> = Result<T, String>;

struct Args {
    words: Vec<String>,
    options: HashMap<String, String>,
}

impl Args {
    fn parse(raw: impl Iterator<Item = String>) -> Res<Args> {
        let (mut words, mut options) = (vec![], HashMap::new());
        let mut raw = raw;
        while let Some(a) = raw.next() {
            let Some(name) = a.strip_prefix("--") else { words.push(a); continue };
            if name.is_empty() { words.extend(raw.by_ref()); break }
            let (name, value) = match name.split_once('=') {
                Some((n, v)) => (n, v.to_string()),
                None if ["closed", "trust", "help"].contains(&name) => (name, String::new()),
                None => (name, raw.next().ok_or(format!("--{name} needs a value"))?),
            };
            options.insert(name.to_string(), value);
        }
        Ok(Args { words, options })
    }

    fn word(&self, i: usize, what: &str) -> Res<&str> {
        self.words.get(i).map(|s| s.as_str()).ok_or(format!("Missing {what}. See: sd help"))
    }

    /// Fail on too many words or options that this command does not have
    fn check(&self, words: usize, options: &[&str]) -> Res<()> {
        if let Some(w) = self.words.get(words) { return Err(format!("Did not expect '{w}'. Put text with spaces in quotes")) }
        match self.options.keys().find(|k| !options.contains(&k.as_str())) {
            Some(k) => Err(format!("{} has no option --{k}", self.words[0])),
            None => Ok(()),
        }
    }

    fn number(&self, name: &str, default: f32, min: f32, max: f32) -> Res<f32> {
        self.options.get(name).map_or(Ok(default), |v| number(v, name, min, max))
    }

    fn color(&self, name: &str, default: Option<Color>) -> Res<Option<Color>> {
        self.options.get(name).map_or(Ok(default), |v| color(v))
    }

    fn points(&self, from: usize) -> Res<Vec<Point>> {
        self.words.get(from..).unwrap_or(&[]).iter().map(|w| point(w)).collect()
    }
}

fn number(s: &str, what: &str, min: f32, max: f32) -> Res<f32> {
    s.parse().ok().filter(|n| (min..=max).contains(n)).ok_or(format!("{what} must be a number from {min} to {max}, not '{s}'"))
}

fn point(s: &str) -> Res<Point> {
    let parse = || {
        let (x, y) = s.split_once(',')?;
        let p = pt(x.trim().parse().ok()?, y.trim().parse().ok()?);
        (p.x.abs() < 1e5 && p.y.abs() < 1e5).then_some(p)
    };
    parse().ok_or(format!("'{s}' is not a point. Write it as x,y"))
}

fn color(s: &str) -> Res<Option<Color>> {
    let named = [
        ("black", "000000"), ("white", "ffffff"), ("gray", "a0a0a0"), ("red", "d62828"), ("orange", "f47820"), ("yellow", "fcc419"),
        ("green", "208c50"), ("teal", "14a0a0"), ("blue", "285ad2"), ("purple", "6e46c8"), ("pink", "ffa0b4"), ("brown", "79553d"),
    ];
    if s == "none" { return Ok(None) }
    let hex = named.iter().find(|n| n.0 == s.to_lowercase()).map_or(s.trim_start_matches('#'), |n| n.1);
    let hex: String = if hex.len() == 3 { hex.chars().flat_map(|c| [c, c]).collect() } else { hex.into() };
    let bad = || format!("'{s}' is not a color. Use a name like red, or #rrggbb");
    if !hex.is_ascii() || ![6, 8].contains(&hex.len()) { return Err(bad()) }
    let part = |i: usize| hex.get(i..i + 2).map_or(Ok(255), |h| u8::from_str_radix(h, 16).map_err(|_| bad()));
    Ok(Some([part(0)?, part(2)?, part(4)?, part(6)?]))
}

fn show_color(c: Option<Color>) -> String {
    match c {
        None => "none".into(),
        Some([r, g, b, 255]) => format!("#{r:02x}{g:02x}{b:02x}"),
        Some([r, g, b, a]) => format!("#{r:02x}{g:02x}{b:02x}{a:02x}"),
    }
}

fn main() -> ExitCode {
    match Args::parse(std::env::args().skip(1)).and_then(|a| run(&a)) {
        Ok(m) => {
            if !m.is_empty() { println!("{}", m.trim_end()) }
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("sd: {}", e.trim_end());
            ExitCode::FAILURE
        }
    }
}

fn run(a: &Args) -> Res<String> {
    let cmd = a.words.first().map_or("help", |s| s.as_str());
    if cmd == "help" || a.options.contains_key("help") { return Ok(HELP.into()) }
    if cmd == "ext" { return extension(a) }
    const COMMANDS: [&str; 21] = [
        "new", "open", "list", "export", "brush", "pen", "rect", "ellipse", "triangle", "polygon", "arrow", "text", "image", "paint",
        "background", "edit", "move", "resize", "front", "back", "delete",
    ];
    if !COMMANDS.contains(&cmd) { return Err(format!("There is no command '{cmd}'. See: sd help")) }
    let file = PathBuf::from(a.word(1, "FILE")?);

    if cmd == "new" {
        a.check(2, &["background"])?;
        if file.exists() { return Err(format!("{} already exists", file.display())) }
        let background = a.color("background", Some([255; 4]))?.ok_or("The background needs a color")?;
        Doc { background, ..Default::default() }.save(&file, 1.0)?;
        return Ok(format!("Created {}", file.display()));
    }
    let mut doc = Doc::load(&file)?;
    let drawing = ["stroke", "fill", "width"];
    let with = |more: &[&'static str]| [&drawing[..], more].concat();
    let new = |shape: Shape| -> Res<Object> {
        Ok(Object { shape, stroke: a.color("stroke", Some([0, 0, 0, 255]))?, fill: a.color("fill", None)?, width: a.number("width", 4.0, 0.0, 1000.0)? })
    };
    let two = || -> Res<(Point, Point)> {
        let (p, q) = (point(a.word(2, "the first X,Y")?)?, point(a.word(3, "the second X,Y")?)?);
        Ok((p, q))
    };
    let sorted = |(p, q): (Point, Point)| (pt(p.x.min(q.x), p.y.min(q.y)), pt(p.x.max(q.x), p.y.max(q.y)));
    let count = doc.objects.len();
    // Turns the N argument into an index
    let nth = || -> Res<usize> {
        let w = a.word(2, "object number N")?;
        w.parse::<usize>().ok().filter(|n| (1..=count).contains(n)).map(|n| n - 1)
            .ok_or(if count == 0 { "The drawing is empty".into() } else { format!("There is no object {w}. Numbers go from 1 to {count}") })
    };

    match cmd {
        "open" => {
            a.check(2, &[])?;
            let app = std::env::current_exe().map_err(|e| e.to_string())?.with_file_name(format!("simple-draw{}", std::env::consts::EXE_SUFFIX));
            let file = std::fs::canonicalize(&file).map_err(|e| e.to_string())?;
            std::process::Command::new(&app).arg(file).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null())
                .spawn().map_err(|e| format!("Could not start {}: {e}", app.display()))?;
            return Ok(String::new());
        }
        "list" => {
            a.check(2, &[])?;
            return Ok(list(&doc));
        }
        "export" => {
            a.check(3, &["scale"])?;
            let out = Path::new(a.word(2, "OUT.png or OUT.svg")?);
            if !out.extension().is_some_and(|e| e.eq_ignore_ascii_case("png") || e.eq_ignore_ascii_case("svg")) {
                return Err("The exported file must end in .png or .svg".into());
            }
            doc.save(out, a.number("scale", 2.0, 0.1, 8.0)?)?;
            return Ok(format!("Exported {}", out.display()));
        }
        "brush" => {
            a.check(usize::MAX, &drawing)?;
            let p = a.points(2)?;
            if p.is_empty() { return Err("brush needs at least one X,Y".into()) }
            doc.objects.push(new(Shape::Brush(p))?);
        }
        "pen" => {
            a.check(usize::MAX, &with(&["closed"]))?;
            let nodes: Vec<Node> = a.words[2..].iter().map(|w| {
                let (at, h) = w.split_once(':').map_or((w.as_str(), None), |(p, h)| (p, Some(h)));
                let at = point(at)?;
                let after = h.map_or(Ok(at), point)?;
                Ok(Node { at, after, before: pt(2.0 * at.x - after.x, 2.0 * at.y - after.y) })
            }).collect::<Res<_>>()?;
            if nodes.len() < 2 { return Err("pen needs at least two points".into()) }
            doc.objects.push(new(Shape::Path { nodes, closed: a.options.contains_key("closed") })?);
        }
        "rect" | "ellipse" | "triangle" | "polygon" => {
            a.check(4, &if cmd == "polygon" { with(&["sides"]) } else { with(&[]) })?;
            let (p, q) = sorted(two()?);
            let sides = a.number("sides", 6.0, 3.0, 100.0)? as u32;
            doc.objects.push(new(match cmd {
                "rect" => Shape::Rect(p, q),
                "ellipse" => Shape::Ellipse(p, q),
                "triangle" => Shape::Polygon(p, q, 3),
                _ => Shape::Polygon(p, q, sides),
            })?);
        }
        "arrow" => {
            a.check(4, &["stroke", "width"])?;
            let (p, q) = two()?;
            doc.objects.push(new(Shape::Arrow(p, q))?);
        }
        "text" => {
            a.check(4, &["stroke", "size"])?;
            let (at, text) = (point(a.word(2, "X,Y")?)?, a.word(3, "the text")?.replace("\\n", "\n"));
            doc.objects.push(new(Shape::Text { at, text, size: a.number("size", 48.0, 1.0, 2000.0)? })?);
        }
        "image" => {
            a.check(4, &["size"])?;
            let img = picture::load(Path::new(a.word(2, "PICTURE")?))?;
            let at = a.words.get(3).map(|w| point(w)).transpose()?;
            let size = a.options.get("size").map(|s| number(s, "size", 1.0, 10000.0)).transpose()?;
            doc.objects.push(picture::object(img, at.unwrap_or(pt(W / 2.0, H / 2.0)), at.is_none(), size)?);
        }
        "paint" => {
            a.check(3, &["fill"])?;
            let p = point(a.word(2, "X,Y")?)?;
            if !(0.0..W).contains(&p.x) || !(0.0..H).contains(&p.y) { return Err(format!("{},{} is outside the canvas", p.x, p.y)) }
            let c = a.color("fill", None)?.ok_or("paint needs a color, for example --fill red")?;
            render::paint(&mut doc, p, c);
        }
        "background" => {
            a.check(3, &[])?;
            doc.background = color(a.word(2, "COLOR")?)?.ok_or("The background needs a color")?;
        }
        "edit" => {
            a.check(3, &with(&["size", "sides", "text"]))?;
            let i = nth()?;
            if a.options.is_empty() { return Err("Nothing to change. Add an option such as --fill red".into()) }
            let o = &mut doc.objects[i];
            o.stroke = a.color("stroke", o.stroke)?;
            o.fill = a.color("fill", o.fill)?;
            o.width = a.number("width", o.width, 0.0, 1000.0)?;
            match &mut o.shape {
                Shape::Text { text, size, .. } => {
                    *size = a.number("size", *size, 1.0, 2000.0)?;
                    if let Some(t) = a.options.get("text") { *text = t.replace("\\n", "\n") }
                }
                _ if a.options.contains_key("text") || a.options.contains_key("size") => return Err(format!("Object {} is not text", i + 1)),
                Shape::Polygon(_, _, n) => *n = a.number("sides", *n as f32, 3.0, 100.0)? as u32,
                _ if a.options.contains_key("sides") => return Err(format!("Object {} is not a polygon", i + 1)),
                _ => {}
            }
        }
        "move" => {
            a.check(4, &[])?;
            let (i, d) = (nth()?, point(a.word(3, "DX,DY")?)?);
            doc.objects[i].map(|p| pt(p.x + d.x, p.y + d.y));
        }
        "resize" => {
            a.check(4, &[])?;
            let (i, k) = (nth()?, number(a.word(3, "FACTOR")?, "FACTOR", 0.01, 100.0)?);
            let o = &mut doc.objects[i];
            let (c, _) = render::bounds(o);
            o.map(|p| pt(c.x + (p.x - c.x) * k, c.y + (p.y - c.y) * k));
            if let Shape::Text { size, .. } = &mut o.shape { *size *= k }
        }
        _ => {
            a.check(3, &[])?;
            let i = nth()?;
            let o = doc.objects.remove(i);
            match cmd { "front" => doc.objects.push(o), "back" => doc.objects.insert(0, o), _ => {} }
        }
    }
    doc.save(&file, 1.0)?;
    Ok(if doc.objects.len() == count + 1 && !["paint"].contains(&cmd) { format!("Added object {}", count + 1) } else { String::new() })
}

fn list(doc: &Doc) -> String {
    let mut s = format!("background {}\n", show_color(Some(doc.background)));
    for (i, o) in doc.objects.iter().enumerate() {
        let (a, b) = render::bounds(o);
        let kind = match &o.shape {
            Shape::Brush(_) => "brush".into(),
            Shape::Path { .. } => "pen".into(),
            Shape::Rect(..) => "rect".into(),
            Shape::Ellipse(..) => "ellipse".into(),
            Shape::Polygon(_, _, 3) => "triangle".into(),
            Shape::Polygon(_, _, n) => format!("polygon({n})"),
            Shape::Arrow(..) => "arrow".into(),
            Shape::Text { .. } => "text".to_string(),
            Shape::Image { .. } => "image".into(),
            Shape::Area(_) => "area".into(),
        };
        s += &format!(
            "{:>3}  {kind:<11} {:.0},{:.0} to {:.0},{:.0}  stroke {}  fill {}  width {}",
            i + 1, a.x, a.y, b.x, b.y, show_color(o.stroke), show_color(o.fill), o.width
        );
        if let Shape::Text { text, size, .. } = &o.shape { s += &format!("  size {size}  \"{}\"", text.replace('\n', "\\n")) }
        s.push('\n');
    }
    s
}

fn extension(a: &Args) -> Res<String> {
    let mut exts = ext::Extensions::new(ext::data_dir());
    let cmd = a.word(1, "what to do with extensions")?;
    match cmd {
        "list" => {
            a.check(2, &[])?;
            Ok(exts.list.iter().map(|e| {
                let state = if !e.has_code { "fonts" } else if e.ready() { "ready" } else { "not built" };
                format!("{:<24} {state:<10} {}\n", e.name, e.dir.display())
            }).collect())
        }
        "new" => {
            a.check(3, &[])?;
            let name = a.word(2, "NAME")?;
            exts.create(name)?;
            Ok(format!("{}\nEdit it, then run: sd ext build {name}", exts.list[exts.find(name)?].dir.join("src/lib.rs").display()))
        }
        "import" => {
            a.check(3, &[])?;
            exts.start_import(a.word(2, "a folder, file or link")?.into(), || {});
            exts.wait().map(|m| m.replace("click Build to use it", "build it to use it"))
        }
        "build" => {
            a.check(3, &["trust"])?;
            let name = a.word(2, "NAME")?;
            let i = exts.find(name)?;
            if !exts.list[i].has_code { return Err(format!("{name} only has fonts. There is nothing to build")) }
            if exts.list[i].untrusted && !a.options.contains_key("trust") {
                return Err(format!("{name} was imported. Building it can run its author's code on your computer.\nIf you trust it: sd ext build {name} --trust"));
            }
            eprintln!("Building {name}...");
            exts.start_build(i, || {});
            exts.wait().map(|_| format!("{name} is built"))
        }
        "run" => {
            a.check(usize::MAX, &["stroke", "fill", "width"])?;
            let i = exts.find(a.word(2, "NAME")?)?;
            let file = Path::new(a.word(3, "FILE")?);
            let mut doc = Doc::load(file)?;
            let path = a.points(4)?;
            if path.len() < 2 { return Err("An extension needs at least two points".into()) }
            // Add points in between, so brushes get about as many as from a real mouse drag
            let mut path: Vec<Point> = path.windows(2).flat_map(|w| {
                let n = (w[0].distance(w[1]) / 8.0).ceil().clamp(1.0, 1000.0);
                (0..n as usize).map(move |i| {
                    let t = i as f32 / n;
                    pt(w[0].x + (w[1].x - w[0].x) * t, w[0].y + (w[1].y - w[0].y) * t)
                })
            }).chain(path.last().copied()).collect();
            path.dedup();
            let objects = exts.list[i].run(&Canvas {
                start: path.first().copied(), end: path.last().copied(), path,
                stroke: a.color("stroke", Some([0, 0, 0, 255]))?, fill: a.color("fill", None)?,
                width: a.number("width", 4.0, 0.0, 1000.0)?, objects: vec![],
            })?;
            let n = objects.len();
            doc.objects.extend(objects);
            doc.save(file, 1.0)?;
            Ok(format!("Added {n} object(s)"))
        }
        "delete" => {
            a.check(3, &[])?;
            exts.delete(a.word(2, "NAME")?).map(|_| String::new())
        }
        _ => Err(format!("There is no command 'ext {cmd}'. See: sd help")),
    }
}
