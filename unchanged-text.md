## Summary

GPUI keeps layout nodes between frames. To find out whether a node can stay as it is, every frame converts the element's whole style to Taffy's units and compares it with the stored one field by field. For text that work never finds anything: a text element always asks for the default style, and neither the rem size nor the scale factor changes that. In a table with 34 rows of 12 cells, about half of all nodes are such texts.

This change does less for text that stays the same:

- A text asks for the one shared default style, and the node remembers that it has it. When both are true, nothing is converted or compared. The flag is cleared where the window's root is stretched to the window, because that changes the stored style.
- Prepainting a text composed the full text style only to read the alignment. Now it looks up the alignment alone.
- Rounding to device pixels called `f32::ceil`. Without SSE4.1, which x86-64 builds don't assume, that is a call into the C library, and it took about 5% of the instructions of a frame. There the rounding now uses two conversions and a comparison. Other targets still use `ceil`.

#842 removed cached copies of the styles to save memory. This change keeps no copies, only one bit in a flag byte that the node already has.

**Measured** with `Window::draw` alone, without drawing by a renderer, with real text shaping, in a release build without LTO on an x86-64 processor. The lists scroll 12 px per frame. Time is the median of the medians of 12 runs, each of 600 frames, the two builds taking turns on one core. "Faster" counts the pairs of neighbouring runs in which the new build won. Instructions are from Callgrind over 22 frames, after 20 frames to warm up, and repeat almost exactly:

| Case | Before | After | Time | Faster | Instructions |
| --- | ---: | ---: | ---: | ---: | ---: |
| The table standing still | 2.03 ms | 1.79 ms | −12% | 12 of 12 | −10% |
| The table with an id on each row | 2.41 ms | 2.23 ms | −8% | 10 of 12 | −9% |
| `uniform_list`, 12 truncated cells per row, all different | 3.12 ms | 2.96 ms | −5% | 6 of 12 | −8% |
| `uniform_list`, lines of code | 0.97 ms | 0.92 ms | −5% | 12 of 12 | −7% |
| `list`, messages with a name and wrapped text | 0.33 ms | 0.32 ms | −1% | 8 of 12 | −5% |
| The table jumping 5,000 px per frame, so that every row is new | 9.71 ms | 9.43 ms | −3% | 9 of 12 | −3% |

The time of the third and the last two cases varies between runs by more than the gain, so for them only the instruction count is firm.

In a real window of the `data_table` example (X11 under Xvfb, llvmpipe) the main thread also hands the frame to the renderer, so the share is smaller: 11.3 ms per frame before and 11.0 ms after, the medians of five runs. The ranges overlap (11.1 to 11.5 ms and 10.9 to 11.7 ms).

Limits:

- Only text gets the shortcut. Other elements are still compared field by field.
- The rounding part helps x86-64 builds without SSE4.1. Other targets keep the old code there.
- LoomDesktop paints through a canvas and lays out few GPUI elements, so I don't expect a visible change there. I didn't measure it.

No public API changes.

## Testing

- Tested on: Linux x86_64, X11 (Xvfb, llvmpipe). I scrolled the `data_table` window down and back up with the wheel, before and after the change, with prices from a fixed seed. Screenshots at three positions are identical. All measurements are from 32c35f9e; the branch was then moved to 3712f2b5 without conflicts, and the automated tests ran there.
- Not tested on: Wayland, Windows, macOS and the web.
- Automated tests run: `cargo test -p gpui --lib --features test-support` (1852 passed), `layout_cache_matches_rebuilding_every_frame` and `cached_entities_match_rebuilding_layout` with `ITERATIONS=25`, Clippy for `gpui` with `-D warnings`, `./script/release-notes check`, `./script/check-todos`.
- New tests: a text and a styled element take turns in the same place, and a text that is the root of a window follows the window's size. The hit test for aligned text now also has an outer element with another alignment.
- I compared the new rounding with the old one for all 2^32 `f32` values in a separate program. The results have the same bits, and NaN stays NaN.
- I broke the change in five ways on purpose, and each time a test failed.
- Failures that also occur on an unmodified `telegram`, if any: none seen.

## Self-review

- [x] I've reviewed my diff for quality, security, reliability, and performance.
- [x] Tests cover the new or changed behavior.
- [x] I've added a [release note fragment](https://github.com/zed-industries/gpui/blob/main/release_notes/README.md), or none is needed.
- [x] The fragment includes migration steps for nontrivial upgrades, or none are needed.
