use simple_draw_sdk::*;

// Called repeatedly while you drag. Whatever you draw on the canvas shows up right away.
//
//   canvas.start(), canvas.end()  where the drag started, where it is now
//   canvas.path                   every point visited so far
//   canvas.stroke, canvas.fill, canvas.width  colors and width chosen in the panel
fn draw(canvas: &mut Canvas) {
    // Rainbow brush: draw each piece of the path in a different color.
    let path = canvas.path.clone();
    let width = canvas.width * 3.0;
    for (i, piece) in path.windows(2).enumerate() {
        canvas
            .line(piece.to_vec())
            .stroke(rainbow(i as f32 / 60.0))
            .width(width);
    }
}

simple_draw_sdk::extension!(draw);
