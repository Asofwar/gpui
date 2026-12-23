## Summary

While a screen reader or another assistive technology is connected, GPUI renders every cached view of a window again in every frame. A clock, a caret or one new message makes the whole window pay for a full render. Commit 363a4fd9 turned reuse off for this case because the accessibility tree is rebuilt in every frame, and a reused view would be missing from it.

This change lets a cached view keep its accessibility nodes, so it is reused with assistive technology connected just as it is without.

How it works:

- A finished node now belongs to the `FrameRecord` it was prepainted in, as hitboxes and listeners already do. Its bounds, hitbox, focus handle and action listeners are stored with it instead of in per-window maps.
- Reusing a view reserves the ids of its nodes and connects its outermost nodes to the node that is open around it. Deferred draws of the view, such as an open menu, are handled the same way.
- A view is rendered again if its nodes could be different now: the window's focus changed, a focused node appeared or disappeared around the view, assistive technology connected or disconnected, or one of its node ids was taken by another element.
- If the focus moves after a view was reused and before its deferred draws are, the frame leaves the old focus out and one more frame is drawn.

The platform adapters still get the whole tree in every frame, with the same content as before. Sending only the changed nodes would be a separate change.

No public API changes, apart from an option for the randomized element tree fixture behind `bench-support`. `on_a11y_action` works as before, also when it is called between frames.

### Benchmark

The new `accessible_views` benchmark draws a window of cached panes (each a list of rows with a button) and changes one small status view per frame. The same benchmark file was built on both revisions.

Linux, software GPU, two runs of each revision in turn. Median (p50) time of "window draw" per frame:

| Panes x rows | Assistive technology | Before, run 1 / 2 | After, run 1 / 2 |
|---|---|---|---|
| 4 x 15 | on | 1.458 / 1.460 ms | 0.506 / 0.491 ms |
| 16 x 15 | on | 4.878 / 4.923 ms | 0.991 / 1.036 ms |
| 16 x 30 | on | 12.419 / 14.131 ms | 1.370 / 1.347 ms |
| 4 x 15 | off | 0.359 / 0.352 ms | 0.400 / 0.427 ms |
| 16 x 15 | off | 0.565 / 0.552 ms | 0.625 / 0.527 ms |
| 16 x 30 | off | 0.613 / 0.560 ms | 0.574 / 0.599 ms |

Mean time and median allocations per frame, run 1:

| Panes x rows | Assistive technology | Mean before | Mean after | Allocations before | Allocations after |
|---|---|---|---|---|---|
| 4 x 15 | on | 1.921 ms | 0.722 ms | 969 | 531 |
| 16 x 15 | on | 5.851 ms | 1.187 ms | 3430 | 1671 |
| 16 x 30 | on | 13.555 ms | 1.691 ms | 6568 | 3111 |
| 4 x 15 | off | 0.494 ms | 0.609 ms | 146 | 146 |
| 16 x 15 | off | 0.830 ms | 0.843 ms | 167 | 167 |
| 16 x 30 | off | 0.908 ms | 0.733 ms | 168 | 168 |

With assistive technology off, the smallest window was 0.04 to 0.08 ms slower in both runs. The larger ones went both ways and the allocations are the same, so I can't tell whether that is noise. Without assistive technology the change adds one comparison per view and a few checks that return at once.

"Window draw" is the time GPUI needs to build one frame. The benchmark also checks that the accessibility tree of a frame with reused views equals the tree of a full render.

Limits: this ran in a Linux cloud container with 4 cores and Mesa's software Vulkan driver, so I report the frame-building time and not the time of a whole frame. The benchmark platform has no accessibility adapter, so the adapter's own work on the tree is not included. That work is the same before and after.

## Testing

I opened a window with two cached panels, a deferred element and a counter that changes 20 times per second, in an X11 session (Xvfb and Openbox) with the AT-SPI bus running. An AT-SPI client read the tree, clicked buttons in the cached panels, moved the focus between them, and turned accessibility off and on again. I ran the same script on this change and on 0033d13e, the unmodified branch from before my rebase:

- The trees, the results of the actions and the events were the same, apart from the counter's value.
- During 140 changes of the counter, the panels were rendered 145 times before and 8 times after.

To repeat the measurement: `cargo bench -p gpui_platform --features bench-support --bench accessible_views`.

- Tested on: Linux, X11 (Xvfb), wgpu with Mesa's software Vulkan driver (lavapipe), AT-SPI.
- Not tested on: macOS, Windows, Wayland and a real GPU, because I had none of them in this environment. I also did not listen to a screen reader such as Orca, NVDA or VoiceOver. The changed code is shared by all platforms and the adapters are unchanged.
- Automated tests run: `cargo test -p gpui --lib` on the rebased commit (1831 passed, 3 ignored that were ignored before), `cargo fmt --check` for both changed crates, `cargo clippy` for `gpui` and `gpui_platform` with all targets and features, the wasm32 check of `gpui_platform_web` with `-D warnings`, and `./script/release-notes check`.
- New tests: random element trees with accessibility nodes are compared with a full render after every change, including the tree, bounds, hitboxes, focus and listeners. Separate tests cover actions on reused views, focus moves during a draw, deferred menus, the active descendant, connecting and disconnecting, rollback and duplicate ids. I broke the new code in more than 20 places by hand, and each break made at least one test fail. I did this before the rebase onto the current branch and did not repeat it after. The test for duplicate ids in a window (`cached_view_shown_twice_has_one_node`) runs only without debug assertions, so CI skips it. I ran it before the rebase, and a unit test covers the same rule in debug builds.
- `nested_rollbacks_restore_each_focus_mapping_in_reverse_order` was removed, because the focus map it checked no longer exists. `rollback_removes_the_nodes_of_a_reused_view` covers rollback of the new storage.
- Not covered by a test: the platform adapters.
- Failures that also occur on an unmodified `telegram` branch: none in the commands above.

## Self-review

- [x] I've reviewed my diff for quality, security, reliability, and performance.
- [x] Tests cover the new or changed behavior.
- [x] I've added a [release note fragment](https://github.com/zed-industries/gpui/blob/main/release_notes/README.md), or none is needed.
- [x] The fragment includes migration steps for nontrivial upgrades, or none are needed.
