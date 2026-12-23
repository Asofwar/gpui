## Summary

On Wayland, a window stops drawing while the mouse moves or scrolls faster than the app handles it, and after 1 to 3 seconds the application closes. With a mouse that reports 1000 times per second this takes a handler of 1.5 ms, with one that reports 8000 times per second only 0.2 ms.

A turn of the event loop reads up to 4096 bytes from the compositor, which is about 146 moves, and called the handler for each of them. The compositor sends `wl_surface.frame` callbacks through the same connection, so the next frame waited until all moves before it were handled. Meanwhile more moves arrived than were read. Once the socket and the compositor's buffer were full, the compositor disconnected the client, and GPUI exits then. #1412 is about the same mouse on X11, where the application keeps running but doesn't draw.

What changes:

- Each turn still reads and dispatches everything, because events that are left unread are what fills the socket. But once pointer moves and scrolling have taken 2 ms of a turn, the rest of them is merged into one event. An app that keeps up with the mouse still gets every event.
- Of moves, the last one stays. Scroll distances are added up, so no scrolling gets lost. This only happens for the same unit and phase and along the same axes. A change of direction or axis starts a new event, because an app can clamp each event at the end of its content or pick one axis for it.
- The merged event is handled before anything that has to come after it (buttons, keys, modifiers, text input, pinching, entering and leaving, the loss of the seat's pointer or keyboard, and the next frame), and otherwise at the end of the turn.

### Measurements

A window of 600 x 400 with an animation that asks for a frame all the time, and a grid of small elements with a hover style and a listener for mouse moves or scrolling. A second program moves the pointer inside the window, or turns the wheel, through `wlr-virtual-pointer` at a fixed rate for 4 seconds. Release builds of this branch and of `telegram` at 32c35f9e, three runs of `telegram` and six of this branch, which never closed. The numbers are the range over the full seconds in which the mouse was in use.

| Window | Mouse | Before | Frames per second after | Longest gap between frames after |
|---|---|---|---|---|
| 200 elements, handler works for 1.5 ms | moves at 1000 Hz | 1 to 2 frames per second, closed within 3 seconds | 46 to 60 | 53 ms |
| 200 elements, handler works for 0.2 ms | moves at 8000 Hz | closed within 1 second | 59 to 61 | 23 ms |
| 200 elements, handler works for 1.5 ms | scrolls at 1000 Hz | closed within 2 seconds | 18 to 20 | 55 ms |
| 2000 elements, handlers do nothing | moves at 8000 Hz | 27 to 42 frames per second, gaps of up to 54 ms | 58 to 61 | 33 ms |

This compositor draws a window that is animated at about 27 frames per second while the pointer rests, and at up to 60 while it moves, with both revisions. So 27 is the most that scrolling could reach here.

Where the app was fast enough before, nothing changes. With 200 elements and handlers that do nothing, both revisions handle every move, draw 50 to 61 frames per second and need the same time on the main thread (11 to 13% of a core at 1000 Hz, 21 to 23% at 8000 Hz).

Limits:

- This ran in a Linux container with 4 cores, on Sway without a display and with Mesa's software Vulkan driver, not with a real mouse and GPU. The handler's 1.5 and 0.2 ms are busy loops that stand in for an app's own work, such as updating a selection or a drag.
- Moves and scrolling that alternate are not merged with each other, so their order stays as it was. Neither are files dragged over the window from another application, nor pinching. These behave as before.

## Testing

- Tested on: Linux, Wayland (Sway 1.9 with its headless backend), wgpu with Mesa's software Vulkan driver (lavapipe).
- Not tested on: other compositors, a physical mouse or touchpad, and FreeBSD, because I had none of them in this environment. X11 and other platforms are not affected.
- Automated tests run: `cargo test -p gpui_platform_linux --lib`, `.github/scripts/linux-window-tests.sh x11`, `cargo clippy -p gpui_platform_linux --all-targets -- --deny warnings`, `cargo fmt -p gpui_platform_linux --check` and `./script/release-notes check`. All passed. Of `.github/scripts/linux-window-tests.sh wayland`, the `native` and `lifecycle` tests passed. For its last test see below.
- New tests, which need no display and run in CI:
  - `a_busy_app_only_gets_the_newest_moves_and_scrolling` sends events that piled up over the test connection. It expects that a busy app gets at most three moves of 30 and the last one before a button, a modifier, a pinch, a frame, leaving the window or unplugging the mouse, that the scroll distance adds up, and that an app that keeps up gets every move.
  - `scrolling_is_only_merged_in_the_same_direction_and_unit` covers which events can be merged.

  I took out or changed each part one at a time (the limit and its reset, every one of these flushes, the sum, and the checks for direction, axis and phase). Each time one of these tests failed.
- Not covered by a test: the flush before text input, and the 2 ms themselves.
- To repeat it: run any example on Wayland with a mouse move listener that works for 2 ms and keep moving the mouse.
- Failures that also occur on an unmodified `telegram` branch: `isolated_display_input_and_clipboard` on Wayland times out in my container, with and without this change.

## Self-review

- [x] I've reviewed my diff for quality, security, reliability, and performance.
- [x] Tests cover the new or changed behavior.
- [x] I've added a [release note fragment](https://github.com/zed-industries/gpui/blob/main/release_notes/README.md), or none is needed.
- [x] The fragment includes migration steps for nontrivial upgrades, or none are needed.
