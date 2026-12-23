use std::borrow::Cow;

use criterion::{Criterion, criterion_group, criterion_main};
use gpui::{GlyphId, PlatformTextSystem, RenderGlyphParams, SUBPIXEL_VARIANTS_X, font, point, px};
use gpui_renderer_wgpu::CosmicTextSystem;

const LILEX: &[u8] = include_bytes!("../../../assets/fonts/lilex/Lilex-Regular.ttf");
const IBM_PLEX: &[u8] =
    include_bytes!("../../../assets/fonts/ibm-plex-sans/IBMPlexSans-Regular.ttf");

/// Draws the letters, digits and punctuation of ASCII at a font size that wasn't used before.
fn bench_rasterize_glyphs(c: &mut Criterion) {
    let system = CosmicTextSystem::new_without_system_fonts("Lilex");
    system
        .add_fonts(vec![Cow::Borrowed(LILEX), Cow::Borrowed(IBM_PLEX)])
        .unwrap();

    let mut group = c.benchmark_group("rasterize_glyphs");
    for family in ["Lilex", "IBM Plex Sans"] {
        let font_id = system.font_id(&font(family)).unwrap();
        let glyphs: Vec<GlyphId> = ('!'..='~')
            .map(|character| system.glyph_for_char(font_id, character).unwrap())
            .collect();
        // One variant shows what a glyph costs whose outline isn't needed again.
        for variants in [1, SUBPIXEL_VARIANTS_X] {
            let mut step = 0;
            group.bench_function(format!("{family}/{variants} variants"), |b| {
                b.iter(|| {
                    step += 1;
                    let font_size = px(12.0 + (step % 4096) as f32 / 1024.0);
                    for subpixel_x in 0..variants {
                        for &glyph_id in &glyphs {
                            let params = RenderGlyphParams {
                                font_id,
                                glyph_id,
                                font_size,
                                subpixel_variant: point(subpixel_x, 0),
                                scale_factor: 1.0,
                                is_emoji: false,
                                subpixel_rendering: false,
                                dilation: 0,
                            };
                            let bounds = system.glyph_raster_bounds(&params).unwrap();
                            system.rasterize_glyph(&params, bounds).unwrap();
                        }
                    }
                })
            });
        }
    }
    group.finish();
}

criterion_group!(benches, bench_rasterize_glyphs);
criterion_main!(benches);
