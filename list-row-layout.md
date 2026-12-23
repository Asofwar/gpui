## Summary

GPUI keeps layout nodes between frames. An element without an id finds its node by its order below the closest ancestor with an id. In a list that means: once the first visible row scrolls out, every row below it gets the node of the row before it. The texts differ, so Taffy's cache is dropped for each of them, and all visible rows are laid out and measured again although only one of them is new. This happens on every frame that crosses a row boundary, in `uniform_list` and in `list`.

Now each row of a list is laid out in a scope of its own, named by the row's index. Rows that stay in view find their own nodes again, and only the rows that enter are measured. The index is part of the layout scope only. Element ids, element state and accessibility ids don't change. Below an element with an id the scope is the id path, as before, so rows with ids still keep their nodes when rows are added above them. A `RenderOnce` component also puts a name on the id path, but all rows of one type share that name. So a component without an id of its own stays in the scope of its row.

**Measured** in a window of the `data_table` example (X11 under Xvfb, llvmpipe, release build without LTO), whose rows are components without ids. The prices came from a fixed seed so that both builds show the same table. 150 wheel steps, one frame each, about 2.5 rows per step with 34 rows in view. Processor time of the main thread per frame, five runs each, taking turns:

| | Median | Range |
| --- | ---: | ---: |
| Before | 13.0 ms | 12.7 to 15.6 ms |
| After | 10.3 ms | 9.7 to 11.7 ms |

That is 21% less for the main thread. Here the software renderer's own threads take most of the total, and they have the same work as before.

Instructions per `Window::draw` from Callgrind over 22 frames, after 20 frames to warm up. The list scrolls 12 px per frame, with real text shaping and no drawing by a renderer:

| Case | Before | After | |
| --- | ---: | ---: | ---: |
| `uniform_list`, lines of code (the row of the `Scroll/uniform-list` bench) | 5.04 M | 4.11 M | −18% |
| `uniform_list`, 12 truncated cells per row, all different | 13.55 M | 10.90 M | −20% |
| `list`, messages with a name and wrapped text | 2.28 M | 2.07 M | −9% |
| The table with an id on each row | 10.97 M | 10.98 M | 0% |
| The table standing still | 10.65 M | 10.66 M | 0% |
| The table jumping 5,000 px per frame, so that every row is new | 34.00 M | 34.96 M | +3% |

Limits:

- When every row is new, such as while dragging a scrollbar through a long list, a frame costs about 3% more. The new rows can't take over nodes in place, they go through the list of free nodes.
- Measuring all rows of a `list` up front (`measure_all`) works as before.
- LoomDesktop paints through a canvas and uses neither list, so this doesn't change it. The gain is for applications that use GPUI's lists.

No public API changes.

## Testing

- Tested on: Linux x86_64, X11 (Xvfb, llvmpipe). I scrolled the `data_table` and `list_example` windows down and back up with the wheel, before and after the change. Screenshots at three positions of the table and five of the list are identical.
- Not tested on: Wayland, Windows, macOS and the web. The change is in shared layout code without platform parts.
- Automated tests run: `cargo test -p gpui --lib --features test-support` (1851 passed), `layout_cache_matches_rebuilding_every_frame` and `cached_entities_match_rebuilding_layout` with `ITERATIONS=25`, Clippy for `gpui` with `-D warnings`, `./script/release-notes check`, `./script/check-todos`.
- New tests: both lists scroll by parts of a row, by whole rows, back, and by more than the viewport. Only the rows that enter are measured, and the bounds are the same as in a window that rebuilds its layout every frame. This runs with plain rows, with components, and with components whose contents are laid out during prepaint. Another test checks that rows with ids are still measured once when rows are added above them.
- I broke the change in seven ways on purpose, and each time a test failed.
- Not covered by a test: the cost of a jump. Only the table above shows it.
- Failures that also occur on an unmodified `telegram`, if any: none seen.

## Self-review

- [x] I've reviewed my diff for quality, security, reliability, and performance.
- [x] Tests cover the new or changed behavior.
- [x] I've added a [release note fragment](https://github.com/zed-industries/gpui/blob/main/release_notes/README.md), or none is needed.
- [x] The fragment includes migration steps for nontrivial upgrades, or none are needed.
