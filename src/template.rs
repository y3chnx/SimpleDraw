use simple_draw_sdk::*;

// Called repeatedly while you drag. Whatever you draw on the canvas shows up right away.
//
//   canvas.start(), canvas.end()  where the drag started, where it is now
//   canvas.path                   every point visited so far
//   canvas.stroke, canvas.fill, canvas.width  colors and width chosen in the panel
//
//   canvas.line(points)  rect(a, b)  circle(center, radius)  polygon(a, b, sides)
//   canvas.arrow(a, b)  text(position, "text", size)  area(points)
//   Add .stroke(color) .fill(color) .width(w) .no_stroke() .no_fill() after any of them
//   A color is [red, green, blue, opacity] (0 to 255) or rainbow(0.0 to 1.0)
//
//   Put .ttf or .otf files in a "fonts" folder next to "src" and all text can use them.
fn draw(canvas: &mut Canvas) {
    // Example: a star as big as the drag
    let center = canvas.start();
    let radius = center.distance(canvas.end());
    let points = (0..10)
        .map(|i| {
            let r = if i % 2 == 0 { radius } else { radius * 0.45 };
            let angle = i as f32 * std::f32::consts::PI / 5.0;
            pt(center.x + r * angle.sin(), center.y - r * angle.cos())
        })
        .collect();
    canvas.area(points).fill([255, 200, 40, 255]);
}

simple_draw_sdk::extension!(draw);
