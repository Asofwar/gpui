## Summary

On X11, a window stops drawing while the mouse moves or scrolls faster than the app handles it. Timers and tasks on the main thread stop as well. They all go on only when the mouse rests and the events that piled up are worked off.

`X11Client::process_x11_events` handled events until none were left. If the next move arrives while the app still handles the last one, that never happens, and the event loop doesn't get to the frame timer. With a mouse that reports 1000 times per second this takes a handler of 1 ms, with one that reports 8000 times per second only 0.125 ms. #729 fixed the same problem on Windows.

What changes:

- Each turn of the event loop handles the waiting events for a limited time and leaves the rest, and those that arrive meanwhile, to the next turn. Frames, timers and tasks get their turn in between. The limit is 2 ms, or as long as the frames before took. Otherwise an app with slow frames would fall behind with scrolling that it is fast enough for.
- If handling the pointer moves that wait in a row takes longer than 2 ms, all but the last are skipped. Without this, frames would be drawn, but the app would fall further and further behind the pointer. An app that keeps up with the mouse still gets every move, also those that piled up during a short pause such as a slow frame. A line drawn with the mouse keeps its points there. Moves that also scroll are never skipped, and clicks and keys keep their place between the moves.
- Code that waits for a reply from the X server also reads the events before it, which then no longer wake the loop. For this reason events were also handled after each runnable and each frame. A handler that starts a task for each move kept the loop busy that way. Now these places only read the events into `waiting_events`, and a ping wakes the loop, which handles them in its next turn.

`process_x11_events` is split for this: `read_events` has the part that reads and matches events, unchanged except for its indentation.

### Measurements

A window of 600 x 400 with an animation that asks for a frame all the time, and a grid of small elements with a hover style and a listener for mouse moves or scrolling. A second program moves the pointer inside the window, or turns the wheel, through XTEST at a fixed rate. Release builds of this branch and of `telegram` at 32c35f9e, three runs of each in turn. The numbers are the range over full seconds in which the mouse was in use.

| Window | Mouse | Frames per second before | after | Longest gap between frames before | after |
|---|---|---|---|---|---|
| 2000 elements, handlers do nothing | moves at 8000 Hz | 36 to 62 | 62 to 63 | 48 ms | 19 ms |
| 200 elements, handler works for 1.5 ms | moves at 1000 Hz | 0 | 62 to 63 | until the mouse stops | 20 ms |
| the same, handler also starts a task | moves at 1000 Hz | 0 | 62 to 63 | until the mouse stops | 21 ms |
| 200 elements, handler works for 0.2 ms | moves at 8000 Hz | 0 | 62 to 63 | until the mouse stops | 19 ms |
| 200 elements, handler works for 1.5 ms | scrolls at 1000 Hz | 0 | 62 to 63 | until the mouse stops | 23 ms |

In the last four rows the window drew nothing during the 3 seconds in which the mouse was in use.

Where the app was fast enough before, nothing gets slower:

- With 200 elements and handlers that do nothing, both revisions draw 62 to 63 frames per second, handle every move and need the same time on the main thread (10 to 11% of a core at 1000 Hz, 18 to 19% at 8000 Hz).
- With 10,000 elements, frames of about 50 ms and a scroll handler that works for 2.5 ms, both handle all of 140 scroll events per second. This branch draws 15 to 17 frames per second meanwhile, `telegram` 13 to 15.

Limits: this ran on Xvfb in a Linux container with 4 cores and Mesa's software Vulkan driver, not with a real mouse and GPU. The handler's 1.5 and 0.2 ms are busy loops that stand in for an app's own work, such as updating a selection or a drag. Scrolling isn't skipped, so an app that is slower than the wheel still has to catch up afterwards, but it draws meanwhile.

## Testing

- Tested on: Linux, X11 (Xvfb without a window manager and with Openbox), wgpu with Mesa's software Vulkan driver (lavapipe).
- Not tested on: a real X server with a physical mouse, a pen or a touchpad, and FreeBSD, because I had none of them in this environment. Other platforms and Wayland are not affected.
- Automated tests run: `.github/scripts/linux-window-tests.sh x11` (including the cases for a managed desktop), `cargo test -p gpui_platform_linux --lib`, `cargo clippy -p gpui_platform_linux --all-targets -- --deny warnings`, `cargo fmt -p gpui_platform_linux --check` and `./script/release-notes check`. All passed.
- New tests:
  - `check_frames_while_events_arrive` sends two more events while the app handles one, and the handler starts a task. It expects 12 frames meanwhile, and that the last move isn't late. It does this with pointer moves and with events that can't be skipped. `check_events_after_slow_frame` expects that events which waited for a slow frame are handled before the next one. Both are part of `isolated_display_input_and_clipboard`, which CI runs.
  - `events_read_by_a_handler_wake_the_loop` covers the ping. It needs an X11 display, so like the other cases of that kind it is ignored by default and CI doesn't run it.
  - `only_a_move_without_scrolling_is_superseded_by_the_next_one` covers which moves can be skipped.

  I took out the skipping, the limit of a turn, its extension after slow frames, the check for scrolling and the ping, and handled events after each runnable again, one at a time. Each time one of these tests failed.
- By hand: the same key pressed again 12 ms after its release while a mouse handler runs, because events are now left waiting more often. As before, 1 to 3 of 20 presses count as repeats.
- Not covered by a test: the 2 ms themselves, and the quick key presses above. How many moves an app gets before the skipping starts depends on the speed of the machine.
- To repeat it: run the script above, or run any example on X11 with a mouse move listener that works for 2 ms and move the mouse.
- Failures that also occur on an unmodified `telegram` branch: none.

## Self-review

- [x] I've reviewed my diff for quality, security, reliability, and performance.
- [x] Tests cover the new or changed behavior.
- [x] I've added a [release note fragment](https://github.com/zed-industries/gpui/blob/main/release_notes/README.md), or none is needed.
- [x] The fragment includes migration steps for nontrivial upgrades, or none are needed.
