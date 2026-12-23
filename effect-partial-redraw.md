## Summary

On a Linux machine without a GPU, a window redraws only what changed since its last frame (#637). A single backdrop effect in the scene switched that off. In a chat with a glass header, a caret, a spinner or one new letter made llvmpipe shade the whole window, glass and all. The frame after the last effect was drawn in full too.

The same rule cost time on machines with a GPU. The X11 and Wayland windows skip a frame that looks like the one on the screen, but never did so when the scene had an effect.

An effect can't change once it is painted. Besides that it depends only on the pixels below it, so both cases can be decided from the scene:

- `FrameDamage` and `PaintedFrame` compare effects by their content: bounds, clip, textures, steps, shaders and uniforms. Images count by address, and a weak reference keeps an address from being reused while a frame is remembered.
- `gpui_renderer_wgpu` grows each changed region to the whole bounds of every effect that it touches and that reads the frame. A blur can spread one pixel over everything that it draws, and it has to read the pixels below it, not the ones that it left there in the last frame. This repeats until nothing grows, because glass can lie on glass. An effect that doesn't read the frame is only clipped.
- Effects outside the changed regions don't run.
- Two neighbouring effects that share a pixel at a fractional edge now run one after the other. They used to run together, and then the second one didn't see what the first one drew there. With partial frames this would depend on what else was redrawn.

**Measured** in LoomDesktop (Loom bdb13fa built against this branch and against the commit below it, release), X11 (Xvfb), llvmpipe, four virtual processors. The window is 1200 × 800: a list, a glass header, a glass composer and a round glass button. Medians of three runs per side, in turns, processor time of the whole process per drawn frame:

| What changes | Before | After | |
| --- | ---: | ---: | ---: |
| A spinner in the list, next to the glass | 152 ms | 15 ms | −90% |
| A spinner in the glass header | 150 ms | 77 ms | −49% |
| Typing in the glass composer | 152 ms | 78 ms | −49% |

The spinner in the list went from 12.6 to 24.8 frames per second. In the other two rows most of what is left is the glass that has to be drawn again.

Without a window, `render_changes` alone on one llvmpipe thread, 1920 × 1080, 108 cards and three effects that invert what is below them (a header, a composer and a button). Processor time per frame over 200 frames, two runs per side:

| What changes | Before | After |
| --- | ---: | ---: |
| A caret away from the effects | 48 and 74 ms | 4.4 and 4.8 ms |
| A spinner under the button | 48 and 69 ms | 5.9 and 7.5 ms |
| A letter below the composer | 54 and 61 ms | 7.3 and 9.3 ms |
| The whole window | 27 and 35 ms | 28 and 35 ms |
| A caret, no effects in the window | 4.2 and 4.7 ms | 4.2 and 4.4 ms |

(In the fourth row one opaque quad covers all cards, so there is less to draw. The machine is shared, which is why the runs differ.)

As a control I ran nine of the standard LoomDesktop benches once per side. The only one that looked slower was `voice-playback`, by 15%. No effect is drawn there. Six runs per side on one llvmpipe thread, next to a copy of the old build, gave medians of 33.1 ms before, 33.5 ms after and 33.1 ms for the copy, so that was noise.

Limits:

- A change below an effect redraws all of that effect. If the effect covers the window, such as a blended wallpaper, there is nothing to gain.
- The kept frame takes four bytes per pixel, as it does in windows without effects.
- D3D11 and Metal: D3D11 draws no effects, so it now redraws only the changes in such scenes as well. Metal doesn't use this code.

No public API changes.

## Testing

To see it on a machine with a GPU, run an application that paints a backdrop effect with `VK_LOADER_DRIVERS_SELECT='*lvp*'`, so that wgpu only finds llvmpipe.

- Tested on: Linux x86_64 with llvmpipe, X11 (Xvfb), LoomDesktop. With a temporary check, every frame that was kept in two of the scenes above (typing, spinner in the header) was drawn a second time in full and compared byte by byte: 170 frames, 168 of them partial, no differences.
- Not tested on: Wayland, a real GPU, Windows, macOS and the web. The renderer code is the same for Wayland. The changes to `FrameDamage` and `PaintedFrame` are also used by the D3D11 renderer. I did not build or run it, so its tests in CI are the check for that.
- Automated tests run: `cargo test -p gpui_renderer_wgpu --lib` (203 passed), `cargo test -p gpui --lib --features test-support` (1737 passed; after a rebase, the 194 scene, effect and frame tests again), Clippy with `-D warnings`, `./script/release-notes check`, `./script/check-todos`.
- New tests: 400 random frames with overlapping, clipped and removed effects match full redraws byte for byte, and at least half of them are partial; only the effects that a change touches run; an effect doesn't read what a quad above it will hide; effects that share an edge pixel; an effect matches only with the same bounds, clip, image, uniforms, shader, blend, textures and steps; a dropped image doesn't lend its address to the next one. I broke seven parts of the change on purpose, and each time at least one of these tests failed.
- Not covered by a test: the skipped identical frame in a real X11 or Wayland window. Only the comparison behind it is tested.
- Failures that also occur on an unmodified `telegram`: with `--features test-support`, Clippy reports an unused `CompactSlotMap::values` in `crates/gpui/src/window.rs` and a redundant clone in `gpui_platform_linux`. I left both out of the run.

## Self-review

- [x] I've reviewed my diff for quality, security, reliability, and performance.
- [x] Tests cover the new or changed behavior.
- [x] I've added a [release note fragment](https://github.com/zed-industries/gpui/blob/main/release_notes/README.md), or none is needed.
- [x] The fragment includes migration steps for nontrivial upgrades, or none are needed.
