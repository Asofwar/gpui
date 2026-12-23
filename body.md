## Summary

On Linux, GPUI draws each glyph at up to four subpixel positions. `CosmicTextSystem` scaled and hinted the glyph's outline again for each of them, although the position only matters when the outline is drawn. Hinting runs a small program of the font for every glyph and takes longer than drawing it. When the font size of an editor changes, it took about 19% of the time spent building a frame.

The rasterizer now keeps the hinted outlines of up to 896 glyphs and draws all subpixel positions, grayscale and subpixel antialiased, from the same outline. The bitmaps are the same as before, byte for byte.

How it works:

- The key is the font, the glyph and the size in device pixels, which is all that the hinted outline depends on.
- When 896 outlines are kept, they are all dropped, like the other glyph caches do. For Latin text they take about 300 KB: 64 KB for the table and about 250 bytes per outline. Outlines of Chinese or Japanese glyphs are larger.
- `rasterize_glyph` also uses the kept outlines if the bounds of the glyph were known already, for example when a second window draws the same text. Before, it hinted each position again there too. If the outline isn't kept any more, it is measured again, so text outlines are now hinted in one place only. `render_glyph_image_into` was left with emoji only, and I renamed it.

This also applies to the web backend when it uses `CosmicTextSystem`. macOS and Windows have their own text systems and don't change.

### Benchmark

Linux, 4 cores, software GPU. Both revisions were run in turn on 32c35f9.

`realistic_ui`, scenario `font-zoom`: the font size of a code editor window changes in every frame. "window draw", four runs each:

| | Mean | p50 | p90 | p95 |
|---|---|---|---|---|
| Before | 25.9 / 22.8 / 29.2 / 24.6 ms | 21.7 / 20.1 / 26.7 / 20.6 ms | 43.4 / 38.7 / 55.1 / 47.5 ms | 62.2 / 53.0 / 60.8 / 59.0 ms |
| After | 18.3 / 21.3 / 18.2 / 18.3 ms | 16.9 / 19.5 / 16.5 / 16.9 ms | 28.2 / 31.0 / 27.5 / 27.5 ms | 30.7 / 38.0 / 29.6 / 30.1 ms |

The new benchmark `rasterize_glyphs` draws the 94 visible ASCII characters at a size that wasn't used before. Three runs each:

| Font, subpixel positions | Before | After |
|---|---|---|
| Lilex, 4 | 9.83 / 14.90 / 10.55 ms | 5.28 / 4.44 / 3.96 ms |
| IBM Plex Sans, 4 | 2.52 / 2.23 / 2.47 ms | 1.61 / 1.56 / 1.71 ms |
| Lilex, 1 | 2.83 / 3.03 / 4.15 ms | 2.83 / 4.86 / 3.38 ms |
| IBM Plex Sans, 1 | 0.75 / 0.71 / 0.77 ms | 0.75 / 0.76 / 0.58 ms |

The rows with one position show what a glyph costs whose outline is never used again. The machine is noisy, but I see no added cost there.

The other `realistic_ui` scenarios draw few new glyphs, so I expected no change. p50 of "window draw", two runs each:

| Scenario | Before | After |
|---|---|---|
| full-refresh | 5.94 / 6.68 ms | 6.05 / 6.10 ms |
| cursor-blink | 2.91 / 2.75 ms | 2.60 / 2.76 ms |
| typing | 4.05 / 4.24 ms | 3.92 / 3.79 ms |
| editor-scroll | 4.36 / 4.77 ms | 4.37 / 4.35 ms |
| project-panel-navigation | 2.30 / 2.14 ms | 2.11 / 2.08 ms |
| agent-streaming | 1.76 / 1.75 ms | 1.57 / 1.72 ms |
| hover | 1.94 / 1.95 ms | 2.00 / 1.97 ms |
| window-resize | 7.94 / 7.95 ms | 9.03 / 9.17 ms |

`window-resize` looked slower, so I ran it ten more times for each revision in turn. The median of those p50 values is 8.23 ms before and 8.24 ms after (7.68 to 9.59 and 7.43 to 9.09), so I take the difference for noise.

## Testing

I opened a window with 24 lines of text in an X11 session (Xvfb and Openbox): Latin, Cyrillic, Japanese and emoji in several installed fonts, regular, bold and italic. It changed the font size 24 times. Screenshots taken at the end, before and after this change, have no differing pixel.

To repeat the measurements: `cargo bench -p gpui_platform --features bench-support --bench realistic_ui -- font-zoom` and `cargo bench -p gpui_renderer_wgpu --bench rasterize_glyphs`.

- Tested on: Linux, X11 (Xvfb), wgpu with Mesa's software Vulkan driver (lavapipe), display scale 1.
- Not tested on: Wayland, the web and a real GPU, because I had none of them in this environment. The text system doesn't depend on the display server or the GPU.
- Automated tests run: `cargo test -p gpui_renderer_wgpu --lib` (225 passed), `cargo clippy` for `gpui_renderer_wgpu` with all targets and features, the wasm32 check of `gpui_platform_web` with `-D warnings`, `cargo fmt --check` for the crate, and `./script/release-notes check`.
- New tests: `subpixel_variants_of_a_glyph_are_drawn_from_one_outline` swaps the font after the first variant, so an outline that is scaled again would look different. `glyphs_are_drawn_correctly_after_their_outlines_were_dropped` draws more glyphs than are kept and compares bounds and bitmaps. The existing `outline_raster_bounds_and_bitmaps_match_swash_render` compares all variants with Swash's own renderer.
- Not covered by a test: fonts with embedded bitmaps for some sizes. For those the bitmap is looked up first, as before.
- Failures that also occur on an unmodified `telegram`: none seen.

## Self-review

- [x] I've reviewed my diff for quality, security, reliability, and performance.
- [x] Tests cover the new or changed behavior.
- [x] I've added a [release note fragment](https://github.com/TelegramMessenger/gpui/blob/telegram/release_notes/README.md), or none is needed.
- [x] The fragment includes migration steps for nontrivial upgrades, or none are needed.
