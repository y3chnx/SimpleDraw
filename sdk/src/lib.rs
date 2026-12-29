//! Simple Draw SDK: types shared by the app and its extensions.
//!
//! An extension is a single `draw(&mut Canvas)` function.
//! It is called repeatedly while the user drags, and what it draws is previewed live.
use serde::{Deserialize, Serialize};

pub type Color = [u8; 4]; // red, green, blue, opacity

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Point {
    pub x: f32,
    pub y: f32,
}

pub fn pt(x: f32, y: f32) -> Point {
    Point { x, y }
}

impl Point {
    pub fn distance(self, o: Point) -> f32 {
        (self.x - o.x).hypot(self.y - o.y)
    }
}

/// A pen point. `before`/`after` are the curve handle positions.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Node {
    pub at: Point,
    pub before: Point,
    pub after: Point,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Shape {
    /// A freehand line
    Brush(Vec<Point>),
    /// A Bezier curve drawn with the pen
    Path { nodes: Vec<Node>, closed: bool },
    Rect(Point, Point),
    Ellipse(Point, Point),
    /// A polygon stretched to fill the box between two points
    Polygon(Point, Point, u32),
    Arrow(Point, Point),
    Text { at: Point, text: String, size: f32 },
    /// A photo stretched between two points. `data` is a PNG or JPEG file in base64
    Image { a: Point, b: Point, data: std::sync::Arc<String> },
    /// An area made of several outlines (created by the paint tool)
    Area(Vec<Vec<Point>>),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Object {
    pub shape: Shape,
    /// Line color (text color for text). None means no line
    pub stroke: Option<Color>,
    /// Fill color. None means empty
    pub fill: Option<Color>,
    pub width: f32,
}

impl Object {
    pub fn stroke(&mut self, c: Color) -> &mut Self {
        self.stroke = Some(c);
        self
    }
    pub fn fill(&mut self, c: Color) -> &mut Self {
        self.fill = Some(c);
        self
    }
    pub fn no_stroke(&mut self) -> &mut Self {
        self.stroke = None;
        self
    }
    pub fn no_fill(&mut self) -> &mut Self {
        self.fill = None;
        self
    }
    pub fn width(&mut self, w: f32) -> &mut Self {
        self.width = w;
        self
    }

    /// Applies `f` to every point
    pub fn map(&mut self, f: impl Fn(Point) -> Point) {
        match &mut self.shape {
            Shape::Brush(p) => p.iter_mut().for_each(|p| *p = f(*p)),
            Shape::Path { nodes, .. } => {
                for n in nodes {
                    *n = Node { at: f(n.at), before: f(n.before), after: f(n.after) };
                }
            }
            Shape::Rect(a, b) | Shape::Ellipse(a, b) | Shape::Polygon(a, b, _) | Shape::Arrow(a, b) | Shape::Image { a, b, .. } => {
                *a = f(*a);
                *b = f(*b);
            }
            Shape::Text { at, .. } => *at = f(*at),
            Shape::Area(c) => c.iter_mut().flatten().for_each(|p| *p = f(*p)),
        }
    }
}

/// The input the app gives an extension, and the surface it draws on.
#[derive(Default, Serialize, Deserialize)]
pub struct Canvas {
    /// Where the drag started and where it is now
    pub start: Option<Point>,
    pub end: Option<Point>,
    /// Every point visited during the drag
    pub path: Vec<Point>,
    /// Line color / fill color / width chosen in the panel
    pub stroke: Option<Color>,
    pub fill: Option<Color>,
    pub width: f32,
    pub objects: Vec<Object>,
}

impl Canvas {
    pub fn start(&self) -> Point {
        self.start.unwrap_or(pt(0.0, 0.0))
    }
    pub fn end(&self) -> Point {
        self.end.unwrap_or(pt(0.0, 0.0))
    }
    /// Adds a shape. Colors and width start from the panel; change them with `.fill(..)` etc.
    pub fn add(&mut self, shape: Shape) -> &mut Object {
        self.objects.push(Object { shape, stroke: self.stroke, fill: self.fill, width: self.width });
        self.objects.last_mut().unwrap()
    }
    pub fn line(&mut self, points: Vec<Point>) -> &mut Object {
        self.add(Shape::Brush(points))
    }
    pub fn rect(&mut self, a: Point, b: Point) -> &mut Object {
        self.add(Shape::Rect(a, b))
    }
    pub fn circle(&mut self, c: Point, r: f32) -> &mut Object {
        self.add(Shape::Ellipse(pt(c.x - r, c.y - r), pt(c.x + r, c.y + r)))
    }
    pub fn polygon(&mut self, a: Point, b: Point, sides: u32) -> &mut Object {
        self.add(Shape::Polygon(a, b, sides))
    }
    pub fn arrow(&mut self, a: Point, b: Point) -> &mut Object {
        self.add(Shape::Arrow(a, b))
    }
    pub fn text(&mut self, at: Point, text: &str, size: f32) -> &mut Object {
        self.add(Shape::Text { at, text: text.into(), size })
    }
    /// A closed area joining the points
    pub fn area(&mut self, points: Vec<Point>) -> &mut Object {
        self.add(Shape::Area(vec![points]))
    }
}

/// Picks a color from the color wheel. `hue` is 0.0 to 1.0
pub fn rainbow(hue: f32) -> Color {
    let f = |n: f32| {
        let k = (n + hue.rem_euclid(1.0) * 6.0) % 6.0;
        ((1.0 - k.min(4.0 - k).clamp(0.0, 1.0)) * 255.0) as u8
    };
    [f(5.0), f(3.0), f(1.0), 255]
}

/// Registers the extension: `simple_draw_sdk::extension!(draw);`
#[macro_export]
macro_rules! extension {
    ($draw:path) => {
        #[no_mangle]
        pub extern "C" fn rc_alloc(len: u32) -> *mut u8 {
            Box::leak(vec![0u8; len as usize].into_boxed_slice()).as_mut_ptr()
        }
        #[no_mangle]
        pub extern "C" fn rc_draw(ptr: *mut u8, len: u32) -> u64 {
            let input = unsafe { std::slice::from_raw_parts(ptr, len as usize) };
            let out = $crate::run(input, $draw).leak();
            ((out.as_ptr() as usize as u64) << 32) | out.len() as u64
        }
    };
}

#[doc(hidden)]
pub fn run(input: &[u8], draw: fn(&mut Canvas)) -> Vec<u8> {
    let mut canvas: Canvas = serde_json::from_slice(input).expect("could not read the input");
    draw(&mut canvas);
    serde_json::to_vec(&canvas.objects).expect("could not write the result")
}
