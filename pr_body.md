## Summary

While a window is dragged, GPUI draws all of its content again for each move, although nothing in the window changes. In the `data_table` example this takes the main thread about a third of a processor core while the window moves 240 times per second.

The platform's "moved" callback ran `bounds_changed`, which calls `Window::refresh`. That skips the view cache, so all views are rendered, laid out and painted. This is needed after a resize. After a move the last frame is still right, because content is drawn relative to the window.

Now a move only updates the window's bounds and runs the observers of `observe_window_bounds`. The window is still redrawn in full if:

- drawing read the window's position (`bounds`, `window_bounds`, `inner_window_bounds`) since the last full redraw,
- the pointer has another position in the window and drawing read it (`mouse_position`), or it is over other elements now. The second case keeps hover styles right when a window moves under a resting pointer,
- the window is on another display,
- more than the position changed. Linux also reports a window that was maximized in place as a move, and Windows a change of the frame.

The pointer is compared by what it is over and not only by its position, because on Windows the position is read live and runs a little ahead of the window during a fast drag.

#905 did the same for drags inside a window. #1106 skips presenting a frame that is the same as the last one, but the frame was still built first. This change saves building it.

### Measurements

`data_table` in a window of 1278 x 968, moved by a second program with `SetWindowPos` at a fixed rate. Release builds of this branch and of `telegram` at 3712f2b5, seven runs of 5 seconds each in turn, with no other builds running. Processor cycles from `QueryThreadCycleTime` and `QueryProcessCycleTime`, in millions per second, median and range:

| Window moves | | Before | After | Change |
|---|---|---|---|---|
| 60 per second | main thread | 340 (327 to 388) | 14.7 (12.4 to 15.9) | -96% |
| 60 per second | whole process | 402 (383 to 461) | 19.4 (16.4 to 21.0) | -95% |
| 240 per second | main thread | 1163 (981 to 1186) | 43.7 (39.0 to 49.0) | -96% |
| 240 per second | whole process | 1328 (1122 to 1364) | 52.6 (47.0 to 59.3) | -96% |
| none | whole process | 2.6 (2.3 to 4.0) | 2.9 (2.5 to 4.1) | within the spread |

Limits:

- The moves were synthetic, and the window was on a desktop that is not shown on screen. I didn't drag a window by hand.
- GPU time and the smoothness of the drag were not measured. The gain is processor time, which the main thread then has for other work.
- A window whose views read the window's or the pointer's position while they draw gains less or nothing.

### Behavior change

A view that shows the window's position without reading it while it draws, for example from a value that an observer stored earlier, was redrawn by the refresh. It must now call `cx.notify()` in `Context::observe_window_bounds`. The release note says so. No public API changed.

## Testing

- Tested on: Windows 11, Direct3D 11.
- Not tested on: macOS, Linux (X11 and Wayland) and the web, because I had none of them for this change. The change is in `gpui`, so it applies to them too. The tests below cover the rules on the test platform.
- Automated tests run: `cargo test -p gpui --lib`, `cargo test -p gpui_platform_windows --lib` (on a desktop that is not shown), `cargo clippy -p gpui --all-targets -- --deny warnings`, `cargo fmt -p gpui -- --check` and `./script/release-notes check`. All passed except for the two failures below.
- New tests: `moving_a_window_keeps_its_last_frame` fails without the change. `moving_a_window_redraws_content_that_shows_its_position` (also through a cached view), `moving_a_window_updates_hover_under_a_still_pointer` and `moving_a_window_redraws_it_when_more_than_its_position_changed` cover the cases that still have to redraw. I broke the change in 14 places, one at a time, and each time at least one test failed.
- Not covered by a test: the time saved, and a drag in a real window.
- To see it: count the calls of `render` in any example while you drag its window by the title bar.
- Failures that also occur on an unmodified `telegram` branch: `window::tests::a_scene_the_window_shows_is_not_presented_again` and `platform::tests::recent_documents_accept_canonicalized_paths` in `gpui_platform_windows`. I saw both only on the desktop that is not shown and didn't run them on a visible one.

## Self-review

- [x] I've reviewed my diff for quality, security, reliability, and performance.
- [x] Tests cover the new or changed behavior.
- [x] I've added a [release note fragment](https://github.com/zed-industries/gpui/blob/main/release_notes/README.md), or none is needed.
- [x] The fragment includes migration steps for nontrivial upgrades, or none are needed.
