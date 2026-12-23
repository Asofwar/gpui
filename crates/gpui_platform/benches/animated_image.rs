use std::{
    hint::black_box,
    sync::{Arc, Once},
    time::Duration,
};

use bench_metrics::allocation_stats;
use gpui::{
    BenchAppContext, Bounds, Context, Corners, DefaultImageDecoder, ImageDecodeLimits,
    ImageDecoder as _, IntoElement, Point, Render, RenderImage, Styled, Window, canvas, px, size,
};

const GIF: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../gpui/examples/image/black-cat-typing.gif"
);

fn decode(gif: &[u8]) -> Arc<RenderImage> {
    let image = DefaultImageDecoder
        .decode(gif, None, ImageDecodeLimits::default())
        .expect("decode the GIF")
        .expect("recognize the GIF");
    Arc::new(image)
}

fn live_bytes() -> i64 {
    allocation_stats().expect("count allocations").live_bytes()
}

fn print_held_memory(gif: &[u8]) {
    let before = live_bytes();
    let image = decode(gif);
    let held = live_bytes() - before;
    let size = image.size(0);
    eprintln!(
        "{} frames of {}x{} hold {:.2} MiB",
        image.frame_count(),
        size.width.0,
        size.height.0,
        held as f64 / (1024. * 1024.)
    );
}

/// Also prints how much memory the decoded animation holds.
#[gpui::bench]
fn decode_animation(cx: &mut BenchAppContext) {
    assert!(!cfg!(debug_assertions), "use cargo bench");
    let gif = std::fs::read(GIF).expect("read the GIF");
    // Criterion calls this function for the warm-up and for every sample.
    static PRINT: Once = Once::new();
    PRINT.call_once(|| print_held_memory(&gif));
    cx.bench_iter(|_| {
        black_box(decode(black_box(&gif)));
    });
}

struct Animation {
    image: Arc<RenderImage>,
    frame_index: usize,
}

impl Render for Animation {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let Self { image, frame_index } = self;
        let (image, frame_index) = (image.clone(), *frame_index);
        canvas(
            |_, _, _| (),
            move |_, _, window, _| {
                let bounds = Bounds::new(Point::default(), size(px(500.), px(500.)));
                window
                    .paint_image(
                        bounds,
                        bounds,
                        Corners::default(),
                        image,
                        frame_index,
                        false,
                    )
                    .expect("paint the frame");
            },
        )
        .size_full()
    }
}

/// Draws the next frame when it isn't in the atlas, as in the first loop of an animation and
/// in every loop of one that is too large to stay there.
#[gpui::bench]
fn upload_next_animation_frame(cx: &mut BenchAppContext) {
    assert!(!cfg!(debug_assertions), "use cargo bench");
    let image = decode(&std::fs::read(GIF).expect("read the GIF"));
    let mut window = cx.add_empty_window();
    window.simulate_resize(size(px(500.), px(500.)));
    let view = window.update(|window, cx| {
        window.replace_root(cx, |_, _| Animation {
            image,
            frame_index: 0,
        })
    });
    cx.run_until_idle();
    cx.bench_renderer(view, |view, window, cx| {
        window
            .drop_image(view.image.clone())
            .expect("drop old frames");
        view.frame_index = (view.frame_index + 1) % view.image.frame_count();
        cx.notify();
    });
    window.update(|window, _| {
        let counts = window.rendered_scene().primitive_counts();
        assert_eq!(counts.polychrome_sprites, 1);
    });
}

gpui::bench_group! {
    name = benches;
    config = criterion::Criterion::default()
        .sample_size(20)
        .warm_up_time(Duration::from_millis(400))
        .measurement_time(Duration::from_secs(3))
        .without_plots();
    targets = decode_animation, upload_next_animation_frame
}
gpui::bench_main!(benches);
