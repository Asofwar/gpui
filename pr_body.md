## Summary

On X11, a window stops drawing while the mouse moves faster than the app handles its moves. Timers and tasks on the main thread stop as well. They all go on only when the mouse rests and the moves that piled up are worked off.

`X11Client::process_x11_events` handled events until none were left. If the next move arrives while the app still handles the last one, that never happens, and the event loop doesn't get to the frame timer. With a mouse that reports 1000 times per second this takes a handler of 1 ms, with one that reports 8000 times per second only 0.125 ms. #729 fixed the same problem on Windows.

What changes:

- Each turn of the event loop handles the events that are waiting when it starts, and leaves the later ones to the next turn. Frames, timers and tasks get their turn in between.
- If handling the pointer moves that wait in a row takes longer than 2 ms, only the last of them is handled from then on. Without this, frames would be drawn, but the app would fall further and further behind the pointer. An app that keeps up with the mouse still gets every move, also those that piled up during a short pause such as a slow frame. A line drawn with the mouse keeps its points there. Moves that also scroll are never skipped, and clicks and keys keep their place between the moves.
- A handler that waits for a reply from the X server also reads the events before it, which then no longer wake the loop. `process_x11_events` now looks for such an event when it is done, keeps it in `waiting_event` and wakes the loop with a ping.

Most of the diff in `process_x11_events` is indentation, because the outer loop is gone. It is easier to read without whitespace changes.

### Measurements

A window of 600 x 400 with an animation that asks for a frame all the time, and a grid of small elements with a hover style and a mouse move listener. A second program moves the pointer inside the window through XTEST at a fixed rate. Release builds of this commit and its parent, three runs of each in turn. The numbers are the range over full seconds in which the pointer moved.

| Window | Mouse | Frames per second before | after | Longest gap between frames before | after |
|---|---|---|---|---|---|
| 2000 elements, handlers do nothing | 8000 Hz | 30 to 56 | 61 to 63 | 49 ms | 29 ms |
| 200 elements, handler works for 1.5 ms | 1000 Hz | 0 | 51 to 57 | until the mouse stops | 30 ms |
| 200 elements, handler works for 0.2 ms | 8000 Hz | 0 | 62 to 63 | until the mouse stops | 22 ms |

In the last two rows the window drew nothing during the 3 seconds in which the mouse moved.

With 200 elements and handlers that do nothing, both revisions draw 62 to 63 frames per second, handle every move and need the same time on the main thread (12% of a core at 1000 Hz, 19 to 21% at 8000 Hz).

The 2 ms are a compromise. With 4 ms the last two rows only reach 32 to 37 frames per second, because one turn of the event loop can handle events up to three times. A smaller limit would skip moves after shorter pauses.

Limits: this ran on Xvfb in a Linux container with 4 cores and Mesa's software Vulkan driver, not with a real mouse and GPU. The handler's 1.5 and 0.2 ms are busy loops that stand in for an app's own work, such as updating a selection or a drag.

## Testing

- Tested on: Linux, X11 (Xvfb without a window manager and with Openbox), wgpu with Mesa's software Vulkan driver (lavapipe).
- Not tested on: a real X server with a physical mouse, a pen or a touchpad, and FreeBSD, because I had none of them in this environment. Other platforms and Wayland are not affected.
- Automated tests run: `.github/scripts/linux-window-tests.sh x11` (including the cases for a managed desktop), `cargo test -p gpui_platform_linux --lib`, `cargo clippy -p gpui_platform_linux --all-targets -- --deny warnings`, `cargo fmt -p gpui_platform_linux --check` and `./script/release-notes check`. All passed.
- New tests:
  - `check_frames_while_pointer_moves` moves the pointer twice in every move handler and expects 12 frames meanwhile. It is part of `isolated_display_input_and_clipboard`, which CI runs.
  - `events_read_by_a_handler_wake_the_loop` covers the ping. It needs an X11 display, so like the other cases of that kind it is ignored by default and CI doesn't run it.
  - `only_a_move_without_scrolling_is_superseded_by_the_next_one` covers which moves can be skipped.

  I put the old loop back and took out the skipping, the check for scrolling and the ping, one at a time. Each time one of these tests failed.
- Not covered by a test: the 2 ms themselves. How many moves an app gets before the skipping starts depends on the speed of the machine.
- To repeat it: run the script above, or run any example on X11 with a mouse move listener that works for 2 ms and move the mouse.
- Failures that also occur on an unmodified `telegram` branch: none.

## Self-review

- [x] I've reviewed my diff for quality, security, reliability, and performance.
- [x] Tests cover the new or changed behavior.
- [x] I've added a [release note fragment](https://github.com/zed-industries/gpui/blob/main/release_notes/README.md), or none is needed.
- [x] The fragment includes migration steps for nontrivial upgrades, or none are needed.
