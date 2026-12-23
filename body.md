## Summary

GPUI keeps every decoded frame of a GIF or WebP animation in memory as whole pixels, for as long as the image is loaded. A 1.9 MB GIF of a terminal session (928x616, 477 frames) takes 1040 MiB. A sticker of 512x512 pixels with 20 frames takes 20 MiB, and a chat or a picker can show many of them.

This change keeps the frames in a smaller form and expands one when it is uploaded to the atlas. The GIF above takes 20 MiB now, and the stickers take 1.3 to 2.8 MiB. The pixels that are drawn stay the same.

How it works (`crates/gpui/src/assets/compact_frames.rs`):

- Frames are split into blocks of 16x16 pixels. A block that has the same pixels as in the previous frame, or as any stored block, is stored once.
- Other blocks store one palette index per pixel. Blocks of a frame share a palette while it has room. A block with too many colors for that to save memory stores whole pixels.
- Every frame lists all of its blocks. Any frame can be read without the ones before it, so there are no key frames.
- Frames are compacted while they are decoded, on the same thread. Only the last one is held as whole pixels, so the peak while decoding is lower too.

What changes for applications:

- No public signature changes. `RenderImage::as_bytes` still returns a slice. For an animation it expands the frame on the first call and keeps those pixels until the image is dropped. GPUI itself doesn't call it to paint any more.
- `RenderImage::new` and `RenderImage::from_frames` keep the frames as they are given, because they may run on the main thread. Still images don't change either.

The costs:

- Decoding takes up to 48% longer for animations with many colors, and gets faster where most blocks repeat.
- Expanding a frame takes about 0.15 ms for 500x500 pixels. It happens on each upload: once per frame for most animations, and in every loop for those over 64 MiB, which don't stay in the atlas.

### Benchmark

Linux, 4 cores, software GPU (lavapipe). "Before" is 3712f2b and "after" is 1e554d2, this change on top of it. I rebased the branch onto 7f73dec since, because `BgraImage::keep_premultiplied` touched the same lines. The compact frames are the same code. I measured four of the files again on the rebased commit 5a271d3, and the memory they hold and need at the peak didn't change.

Memory held by the decoded animation, peak memory while decoding, and decoding time. Medians of three runs in turns:

| File | Size, frames | Held before | Held after | Peak before | Peak after | Decoding before | Decoding after |
|---|---|---:|---:|---:|---:|---:|---:|
| lazygit-example.gif | 928x616, 477 | 1040.2 MiB | 20.4 MiB | 1043.7 MiB | 37.5 MiB | 1638 ms | 1419 ms |
| gifplayer-muybridge.gif | 472x298, 380 | 203.9 MiB | 2.1 MiB | 204.6 MiB | 4.6 MiB | 200 ms | 166 ms |
| sample_big.gif | 1000x175, 259 | 172.9 MiB | 50.7 MiB | 173.8 MiB | 56.7 MiB | 250 ms | 371 ms |
| staging.gif | 1000x616, 70 | 164.5 MiB | 3.0 MiB | 169.8 MiB | 13.7 MiB | 288 ms | 249 ms |
| stage_lines-compressed.gif | 1140x828, 35 | 126.0 MiB | 4.5 MiB | 133.8 MiB | 19.9 MiB | 248 ms | 223 ms |
| filter.gif | 1140x828, 21 | 75.6 MiB | 6.7 MiB | 80.2 MiB | 19.7 MiB | 149 ms | 134 ms |
| black-cat-typing.gif | 500x500, 25 | 23.8 MiB | 6.5 MiB | 25.1 MiB | 10.5 MiB | 76 ms | 88 ms |
| 01_SendingLove.webp | 512x512, 20 | 20.0 MiB | 1.3 MiB | 21.6 MiB | 5.1 MiB | 15 ms | 15 ms |
| 03_Heart.webp | 512x512, 20 | 20.0 MiB | 2.0 MiB | 21.6 MiB | 5.7 MiB | 19 ms | 21 ms |
| 17_WashingHands.webp | 512x512, 20 | 20.0 MiB | 2.8 MiB | 21.8 MiB | 6.9 MiB | 24 ms | 26 ms |
| iss634.gif | 245x245, 42 | 9.6 MiB | 1.1 MiB | 10.1 MiB | 2.2 MiB | 20 ms | 23 ms |
| chi.gif | 320x240, 31 | 9.1 MiB | 0.1 MiB | 9.5 MiB | 1.2 MiB | 12 ms | 12 ms |
| moon_impact.gif | 116x100, 14 | 0.6 MiB | 0.1 MiB | 0.7 MiB | 0.4 MiB | 1.9 ms | 2.2 ms |

`black-cat-typing.gif` is in this repository. The others come from the public repositories WhatsApp/stickers, jesseduffield/lazygit, image-rs/image-gif and python-pillow/Pillow.

A window that plays the files, measured for 15 seconds after they were loaded. The last row is one run, the others are the mean of two:

| Files | Process memory before | After | Main thread before | After |
|---|---:|---:|---:|---:|
| lazygit-example.gif | 1176 MiB | 168 MiB | 5.7% of a core | 7.1% |
| sample_big.gif | 302 MiB | 183 MiB | 1.7% | 2.2% |
| filter.gif | 216 MiB | 158 MiB | 0.9% | 0.9% |
| black-cat-typing.gif, chi.gif, iss634.gif and the three stickers together | 312 MiB | 236 MiB | 5.9% | 6.5% |

The atlas isn't affected and is part of these numbers. With software drawing its textures are in the memory of the process.

The new benchmark `animated_image`, three runs in turns:

| | Before | After |
|---|---|---|
| `decode_animation` | 77.0 / 76.4 / 76.0 ms | 88.1 / 86.2 / 89.2 ms |
| `upload_next_animation_frame`, whole frame | 10.29 / 10.25 / 10.29 ms | 10.32 / 10.05 / 10.48 ms |
| `upload_next_animation_frame`, "window draw" p50 | 0.41 / 0.40 / 0.42 ms | 0.53 / 0.52 / 0.55 ms |

Photographic animations save less, because their blocks have many colors. For noise, which can't be compacted, the frames take 2% more than their pixels.

An image from the network could be built to make storing slow: with colors that share a slot of the palette's hash table, or with blocks that share a bucket of the block map. Both are bounded. Such files took about 3 ns per pixel to store in my test, like normal ones.

## Testing

I opened a window with `black-cat-typing.gif` in an X11 session (Xvfb and Openbox) and took 90 screenshots while it played, before and after this change. Both sets have the same 25 different pictures, one for each frame. The window was active, because GPUI pauses animations in inactive windows.

To repeat the measurements: `cargo bench -p gpui_platform --features bench-support,x11 --bench animated_image`. It also prints the memory that the decoded animation holds. To look at it, run the `gif_viewer` example.

- Tested on: Linux, X11, wgpu with Mesa's software Vulkan driver (lavapipe).
- Not tested on: macOS, Windows, Wayland, the web and a real GPU, because I had none of them in this environment. The change is in code that all platforms share. The wasm32 build was checked.
- Automated tests run: on 5a271d3, `cargo test -p gpui` (1950 passed), the tests of `gpui_renderer_wgpu` and `gpui_platform_linux` (593 passed), `cargo clippy` for the workspace with all targets, `gpui` without default features, the wasm32 check of `gpui_platform_web`, and `./script/release-notes check`.
- New tests: the frames read back unchanged for many sizes and numbers of colors, and in any order. Blocks are stored once. Different blocks with the same hash stay apart. `decoded_gif_frames_match_the_decoders_output` compares with the frames of the `image` crate, and `painting_a_decoded_animation_doesnt_keep_its_expanded_frames` checks that painting doesn't fill the memory again.
- Not covered by a test: the time for images that were made to be slow. I measured it by hand.
- Failures that also occur on an unmodified `telegram`: `cargo clippy` reports `result_large_err` for a test in `crates/gpui/src/assets/image.rs:319`. 7f73dec without this change has the same error. On 3712f2b clippy passed with this change.

## Self-review

- [x] I've reviewed my diff for quality, security, reliability, and performance.
- [x] Tests cover the new or changed behavior.
- [x] I've added a [release note fragment](https://github.com/TelegramMessenger/gpui/blob/telegram/release_notes/README.md), or none is needed.
- [x] The fragment includes migration steps for nontrivial upgrades, or none are needed.
