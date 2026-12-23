## Summary

Follow-up to #1362. While assistive technology is connected, GPUI still copied the accessibility nodes of the whole window in every frame, and AccessKit's platform adapter compared each of them with the one it had. For a window with 978 nodes, that took about 1.1 ms per frame, even if only a clock changed.

A frame now only sends the nodes of views that rendered again, plus the root node. A frame with a screen reader connected then costs about as much as one without.

How it works:

- Each `FrameRecord` with accessibility nodes notes the frame it was prepainted in. The update holds the nodes that were prepainted after the last update the adapter took. If the adapter skipped an update, the next one makes up for it.
- Removed and moved nodes need nothing extra. Their old and new parents were rendered in this frame, so the update has their new lists of children.
- An adapter starts over with an empty window each time it is activated. GPUI counts the activations and sends the whole tree after each one. On Linux, the adapter is activated on another thread. The count is read while the adapter holds its lock, so an activation between two updates can't be missed.
- For this, `PlatformWindow::a11y_tree_update` now takes a function that builds the update, and the platforms pass it to `update_if_active`. This breaks custom platform implementations, so there is a release note in `breaking/`.

The debug capture behind `debug_a11y_tree_json` still collects the whole tree. It is on by default in debug builds only.

AccessKit panics if an update names a node it doesn't have, so the tests now check for this: the test window applies each update to a real `accesskit_consumer` tree, the one the platform adapters use. The randomized tests and the tests for cached views compare that tree with the whole tree after each frame. `accesskit_consumer` was in `Cargo.lock` already. It is a dev-dependency, and an optional one for `bench-support`.

### Benchmark

`accessible_views` draws a window of cached panes (each a list of rows with a button) and changes one small status view per frame. It now also updates an `accesskit_consumer` tree, because half of the cost was there. "Before" is #1362 with the same change to the benchmark window.

Linux, software GPU, two runs of each revision in turn. Median (p50) time of "window draw" per frame:

| Panes x rows | Assistive technology | Before, run 1 / 2 | After, run 1 / 2 |
|---|---|---|---|
| 4 x 15 | on | 0.459 / 0.490 ms | 0.333 / 0.336 ms |
| 16 x 15 | on | 1.074 / 1.090 ms | 0.536 / 0.553 ms |
| 16 x 30 | on | 1.673 / 1.666 ms | 0.626 / 0.603 ms |
| 4 x 15 | off | 0.294 / 0.302 ms | 0.294 / 0.301 ms |
| 16 x 15 | off | 0.460 / 0.489 ms | 0.476 / 0.478 ms |
| 16 x 30 | off | 0.503 / 0.521 ms | 0.554 / 0.547 ms |

Mean time and median allocations per frame, run 1:

| Panes x rows | Assistive technology | Mean before | Mean after | Allocations before | Allocations after |
|---|---|---|---|---|---|
| 4 x 15 | on | 0.644 ms | 0.579 ms | 538 | 163 |
| 16 x 15 | on | 1.275 ms | 0.696 ms | 1681 | 189 |
| 16 x 30 | on | 1.962 ms | 0.793 ms | 3122 | 189 |
| 4 x 15 | off | 0.482 ms | 0.442 ms | 146 | 146 |
| 16 x 15 | off | 0.644 ms | 0.598 ms | 167 | 167 |
| 16 x 30 | off | 0.710 ms | 0.665 ms | 168 | 168 |

With assistive technology off, the median of the largest window was 0.03 to 0.05 ms higher in both runs, while its mean was lower in both. The allocations are the same and the changed code doesn't run in that case, so I take it for noise.

A frame that renders every view, such as one after a resize, sends all nodes as before and gains nothing.

Limits: this ran in a Linux cloud container with 4 cores and Mesa's software Vulkan driver, so I report the frame-building time and not the time of a whole frame. The benchmark leaves out what an adapter tells the system about the changes.

## Testing

I opened a window with two cached panels, a deferred element and a counter that changes 20 times per second, in an X11 session (Xvfb and Openbox) with the AT-SPI bus running. An AT-SPI client read the tree, clicked buttons in the cached panels, moved the focus between them, and turned accessibility off and on again. The trees, the results of the actions and the events were the same as with #1362, apart from the counter's value.

To repeat the measurement: `cargo bench -p gpui_platform --features bench-support --bench accessible_views`.

- Tested on: Linux, X11 (Xvfb), wgpu with Mesa's software Vulkan driver (lavapipe), AT-SPI.
- Not tested on: macOS, Windows, Wayland and a real GPU, because I had none of them in this environment. The Windows crate passes `cargo clippy` for `x86_64-pc-windows-msvc`. The macOS crate was not compiled. Its change is the same two lines as on the other platforms. I also did not listen to a screen reader such as Orca, NVDA or VoiceOver.
- Automated tests run: `cargo test -p gpui --lib` (1833 passed, 3 ignored that were ignored before), `cargo fmt --check` for the changed crates, `cargo clippy` for `gpui` and `gpui_platform` with all targets and features, the wasm32 check of `gpui_platform_web` with `-D warnings`, and `./script/release-notes check`.
- New tests: `adapter_is_given_the_nodes_that_changed` counts the nodes sent when views change, appear and disappear and when the adapter is activated again. `adapter_catches_up_after_it_did_not_take_an_update` covers skipped updates.
- Not covered by a test: the platform adapters themselves, and an activation on another thread during a frame.
- Failures that also occur on an unmodified `telegram` branch: none in the commands above.

## Self-review

- [x] I've reviewed my diff for quality, security, reliability, and performance.
- [x] Tests cover the new or changed behavior.
- [x] I've added a [release note fragment](https://github.com/zed-industries/gpui/blob/main/release_notes/README.md), or none is needed.
- [x] The fragment includes migration steps for nontrivial upgrades, or none are needed.
