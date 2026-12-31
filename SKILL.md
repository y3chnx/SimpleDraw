---
name: simple-draw
description: Draw, edit and export Simple Draw (.sdraw) files with the sd command line tool, and write Rust extensions (custom brushes and shapes) for it. Use for sd, SimpleDraw, .sdraw files or Simple Draw extensions.
---

# Simple Draw

Simple Draw is a small desktop drawing app. `sd` is its command line tool: it draws into `.sdraw` files, exports PNG and SVG, and builds and runs extensions. An extension is one Rust function, compiled to WebAssembly, that draws along a mouse drag.

- To make or change a drawing, read "Drawing with sd".
- To make a brush or shape tool, read "Writing an extension".

## Setup

Check with `sd help`. If `sd` is missing, install it from source (this installs both `simple-draw`, the app, and `sd`):

```bash
git clone https://github.com/y3chnx/SimpleDraw
cd SimpleDraw && ./install.sh    # installs Rust too if it is missing
```

On Windows, install Rust and run `cargo install --path . --force` instead. If `sd` is still not found, add `~/.cargo/bin` to PATH.

# Drawing with sd

The canvas is always **1280 x 800**, with 0,0 at the top left and y going down. Points are written `x,y` with no space.

## Workflow

1. `sd new FILE.sdraw`. It fails if the file exists; ask before replacing someone's drawing.
2. Plan coordinates, then draw from back to front. Each new object goes on top.
3. Run `sd list FILE` to check positions and get object numbers.
4. Run `sd export FILE check.png --scale 1` and **look at the picture**. Fix overlaps, clipped text and bad spacing, then export again.
5. Export the final file, and keep the `.sdraw` so it can still be edited.

```bash
sd new card.sdraw --background '#f4f1ea'
sd rect card.sdraw 140,200 540,600 --fill '#285ad2' --stroke none
sd ellipse card.sdraw 740,200 1140,600 --fill yellow --width 6
sd arrow card.sdraw 560,400 720,400 --stroke red --width 8
sd text card.sdraw 140,80 'From square to circle' --size 64
sd list card.sdraw
sd export card.sdraw card.png
```

## Commands

Files:

| Command | Notes |
|---|---|
| `sd new FILE [--background COLOR]` | White by default |
| `sd open FILE` | Opens it in the app |
| `sd list FILE` | Background, then each object's number, type, box and style |
| `sd export FILE OUT.png [--scale 2]` | Scale 0.1 to 8. The default, 2, gives 2560 x 1600 |
| `sd export FILE OUT.svg` | Text becomes outlines |

Drawing. Options are `--stroke COLOR` (default black), `--fill COLOR` (default none) and `--width N` (default 4), except where noted:

| Command | Notes |
|---|---|
| `sd rect FILE X,Y X,Y` | Two opposite corners, in any order |
| `sd ellipse FILE X,Y X,Y` | Corners of the box around it |
| `sd triangle FILE X,Y X,Y` | Points up, fills the box |
| `sd polygon FILE X,Y X,Y [--sides 6]` | 3 to 100 sides, stretched to fill the box |
| `sd arrow FILE X,Y X,Y` | From, to. Only `--stroke` and `--width` |
| `sd brush FILE X,Y X,Y ...` | Smoothed freehand line, never filled |
| `sd pen FILE X,Y X,Y ... [--closed]` | Straight segments, or curves with handles |
| `sd text FILE X,Y 'TEXT' [--size 48]` | Only `--stroke` (the text color) and `--size` |
| `sd image FILE PICTURE [X,Y] [--size WIDTH]` | png, jpg, webp, gif, bmp; heic on a Mac. Only `--size`. Centered if there is no X,Y |
| `sd paint FILE X,Y --fill COLOR` | Bucket fill |
| `sd background FILE COLOR` | |

Editing. N is the number from `sd list`:

| Command | Notes |
|---|---|
| `sd edit FILE N [--stroke --fill --width --size --sides --text]` | Changes only what you pass |
| `sd move FILE N DX,DY` | Relative, for example `-10,25` |
| `sd resize FILE N FACTOR` | Around the object's center. 0.5 halves it |
| `sd front FILE N`, `sd back FILE N` | Above or below everything |
| `sd delete FILE N` | No undo from the command line |

Colors: black white gray red orange yellow green teal blue purple pink brown, `#rgb`, `#rrggbb`, `#rrggbbaa` (last two digits are opacity), or `none`. **Quote `#` colors**, because an unquoted `#` starts a shell comment.

## Details that matter

- **Numbers shift.** They are positions from back to front, so `delete`, `front`, `back` and `paint` can renumber objects. Run `sd list` again afterwards. When deleting several, start with the highest number.
- **No outline** is `--stroke none`. Do not use it on lines, arrows or text, since it makes them invisible.
- **Curves:** `X,Y:HX,HY` gives a pen point the handle HX,HY for the curve leaving it. The arriving side mirrors it. Example: `sd pen f.sdraw 100,600:200,500 400,600:500,700 700,600`.
- **Straight lines:** use `pen` with two points. `brush` rounds off corners.
- **Text** starts at its top left corner and does not wrap. `\n` starts a new line, and each line is about 1.25 x size tall. To center it, draw it, read its box from `sd list`, then `sd move` it. Any language works if a font on the computer covers it.
- **Text starting with `--`:** put options first, then `--`: `sd text f.sdraw 90,90 --size 30 -- '--flag'`.
- **paint** colors a closed shape's own fill when the area is that whole shape. Otherwise it adds a separate `area` object that will not follow if you move things later. Prefer `--fill` and `background`, and paint last.
- **One command at a time.** Each command rewrites the file, so parallel commands on one file lose changes.
- **App open at the same time:** it shows changes from `sd` right away, but `sd` cannot see unsaved changes made in the app. Ask the user to save first.
- **Errors** go to stderr as `sd: ...` with exit code 1. In scripts, use `set -e`.

For many objects, write a shell loop, or generate the file directly. It is JSON:

```json
{"background":[255,255,255,255],"objects":[
  {"shape":{"Rect":[{"x":100.0,"y":100.0},{"x":400.0,"y":300.0}]},"stroke":[0,0,0,255],"fill":null,"width":4.0},
  {"shape":{"Text":{"at":{"x":120.0,"y":120.0},"text":"Hi","size":48.0}},"stroke":[0,0,0,255],"fill":null,"width":4.0}
]}
```

The other shapes follow the `Shape` enum below. Check the result with `sd list`.

# Writing an extension

## Workflow

```bash
sd ext new my-brush        # prints the path of its src/lib.rs
# edit that file
sd ext build my-brush      # the first build is slow and may need the internet
sd new test.sdraw
sd ext run my-brush test.sdraw 100,400 600,200 1100,400 --stroke blue --width 6
sd export test.sdraw test.png --scale 1    # look at it
```

Names start with a lowercase letter and use only a-z, 0-9 and `-`. Use the path that `sd ext new` or `sd ext list` prints. Rebuild after every edit. If the app is already running, restart it to load a build made with `sd`.

`sd ext list` shows `ready`, `not built` or `fonts`. A failed build keeps the previous version, so `ready` does not prove the last build worked; check the build's output.

## The code

Keep this frame. `draw` gets the whole drag and adds objects:

```rust
use simple_draw_sdk::*;

fn draw(canvas: &mut Canvas) {
    canvas.rect(canvas.start(), canvas.end()).fill([255, 200, 40, 255]);
}

simple_draw_sdk::extension!(draw);
```

In the app, `draw` runs again on every mouse move with the drag so far, and the new result **replaces** the last one. So:

- Draw everything from the input each time. Nothing carries over between calls.
- Give the same output for the same input, or the preview flickers. For randomness, use a fixed seed.
- Handle tiny drags: at first, start and end are the same point and `path` may hold one point.

## API

Input:

| | |
|---|---|
| `canvas.start()`, `canvas.end()` | `Point`: where the drag started, and where it is now |
| `canvas.path` | `Vec<Point>`: every point visited |
| `canvas.stroke`, `canvas.fill` | `Option<Color>` chosen by the user. `None` means off |
| `canvas.width` | `f32` line width |

An extension cannot see existing objects, files, the network or the clock.

Drawing. Every shape starts with the user's stroke, fill and width:

| | |
|---|---|
| `canvas.line(points)` | Smoothed freehand line |
| `canvas.rect(a, b)` | |
| `canvas.circle(center, radius)` | |
| `canvas.polygon(a, b, sides)` | Fills the box from a to b |
| `canvas.arrow(a, b)` | |
| `canvas.text(at, "text", size)` | `at` is the top left. The color is the stroke |
| `canvas.area(points)` | Closed shape with straight sides. Best for custom shapes |
| `canvas.add(shape)` | Any `Shape` |

Chain after any of them: `.stroke(color)` `.fill(color)` `.width(w)` `.no_stroke()` `.no_fill()`.

Helpers: `pt(x, y)`, `a.distance(b)`, `rainbow(0.0 to 1.0)`. `Color` is `[u8; 4]`: red, green, blue, opacity.

```rust
enum Shape {
    Brush(Vec<Point>),
    Path { nodes: Vec<Node>, closed: bool },   // Node { at, before, after }: a point and its curve handles
    Rect(Point, Point),
    Ellipse(Point, Point),
    Polygon(Point, Point, u32),
    Arrow(Point, Point),
    Text { at: Point, text: String, size: f32 },
    Image { a: Point, b: Point, data: Arc<String> },   // PNG or JPEG in base64
    Area(Vec<Vec<Point>>),                     // several outlines; overlaps become holes
}
```

## Example: brush that follows the path

Points are uneven (they depend on mouse speed), so measure distance instead of drawing once per point:

```rust
use simple_draw_sdk::*;

// Dots at an even distance along the path, whatever the mouse speed.
fn draw(canvas: &mut Canvas) {
    let path = canvas.path.clone();
    let color = canvas.stroke.unwrap_or([0, 0, 0, 255]);
    let radius = canvas.width.max(1.0);
    let gap = radius * 4.0;
    let mut next = 0.0; // distance left until the next dot
    for w in path.windows(2) {
        let len = w[0].distance(w[1]);
        while next < len {
            let t = next / len;
            let c = pt(w[0].x + (w[1].x - w[0].x) * t, w[0].y + (w[1].y - w[0].y) * t);
            canvas.circle(c, radius).fill(color).no_stroke();
            next += gap;
        }
        next -= len;
    }
}

simple_draw_sdk::extension!(draw);
```

## Example: shape sized by the drag

Sort the corners so it works in every drag direction, and skip drags that are too small:

```rust
use simple_draw_sdk::*;

// A speech bubble as big as the drag.
fn draw(canvas: &mut Canvas) {
    let (s, e) = (canvas.start(), canvas.end());
    let (a, b) = (pt(s.x.min(e.x), s.y.min(e.y)), pt(s.x.max(e.x), s.y.max(e.y)));
    let (w, h) = (b.x - a.x, b.y - a.y);
    if w < 4.0 || h < 4.0 { return }

    let r = w.min(h) * 0.2;
    // Rounded corners: (center, starting angle in quarter turns)
    let corners = [(pt(b.x - r, a.y + r), 3.0), (pt(b.x - r, b.y - r), 0.0), (pt(a.x + r, b.y - r), 1.0), (pt(a.x + r, a.y + r), 2.0)];
    let mut points = vec![];
    for (i, (c, quarter)) in corners.into_iter().enumerate() {
        for step in 0..=8 {
            let t = (quarter + step as f32 / 8.0) * std::f32::consts::FRAC_PI_2;
            points.push(pt(c.x + r * t.cos(), c.y + r * t.sin()));
        }
        if i == 1 {
            // The tail, on the bottom edge
            points.extend([pt(a.x + w * 0.45, b.y), pt(a.x + w * 0.2, b.y + h * 0.3), pt(a.x + w * 0.28, b.y)]);
        }
    }
    let fill = canvas.fill.unwrap_or([255, 255, 255, 255]);
    canvas.area(points).fill(fill);
}

simple_draw_sdk::extension!(draw);
```

## Repeatable randomness

```rust
fn random(seed: &mut u32) -> f32 {   // 0.0 to 1.0. Start with: let mut seed = 0x9E3779B9;
    *seed ^= *seed << 13;
    *seed ^= *seed >> 17;
    *seed ^= *seed << 5;
    *seed as f32 / u32::MAX as f32
}
```

## Testing

`sd ext run` needs at least two points. It adds points in between, up to 8 pixels apart, so brushes act much as they do with a mouse. Try a single short drag, a long bent path, a drag up and to the left, and `--stroke none`.

Each run adds its objects separately, with no group. Use one `area` or `line` instead of many small pieces when you can: it is faster and easier to move.

## Problems

| Message | Cause and fix |
|---|---|
| `cannot use canvas.width because it was mutably borrowed` | Copy it first: `let width = canvas.width;`, then `.width(width * 2.0)`. For `canvas.path`, use `.clone()` |
| `can't find crate for std` | Run `rustup target add wasm32-unknown-unknown` |
| `Could not run cargo` | Install Rust from https://rustup.rs |
| `build it first` | It is not built, or the build failed |
| `all fuel consumed by WebAssembly` | Endless loop or too much work. Check that loop steps are above zero, and draw fewer objects. Memory is limited to 256 MB |
| `wasm unreachable instruction executed` | The code panicked: index out of range, `unwrap()` on `None`, and so on |
| `invalid type: null, expected f32` | A coordinate is NaN or infinite, usually from dividing by a zero distance |

## Fonts, sharing and importing

- **Fonts:** put `.ttf` or `.otf` files in a `fonts` folder next to `src`. They cover characters the built-in font lacks; they do not replace it, and there is no way to choose a font per text.
- **Sharing:** publish the extension folder (`Cargo.toml`, `src/lib.rs`, and `extension.wasm` so others need not build it). One repository can hold several extensions.
- **Importing:** `sd ext import` takes a folder, a `.zip`, a font file, or an `https://` git link, including GitHub links to a folder (`.../tree/main/my-brush`). To replace an installed one, delete it first.
- **Imported code needs trust.** Building it can run its author's code on this computer, so `sd ext build NAME` refuses until `--trust` is added. Do not add `--trust` on your own: read the source, `Cargo.toml` and any `build.rs`, tell the user what you found, and let them decide.
- **`sd ext delete NAME` erases the source code too**, without asking. Confirm with the user first.
- Leave the `sdk` folder beside `extensions` alone. Simple Draw rewrites it each time it starts.
