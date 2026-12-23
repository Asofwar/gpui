## Summary

On Windows, a line with several font runs, such as highlighted code, is shaped whole by DirectWrite whenever any part of it is new. Typing one word, scrolling to a line made of known words or stepping through font sizes shapes all of its text again. In `realistic_ui` this is 25% of the main thread's time while typing, 27% while scrolling the editor and 64% while zooming the font.

Now the text system keeps the shaped runs of ASCII lines and puts new lines together from them. Only the part from the first to the last run that was not seen before goes to DirectWrite. #710 did this for macOS and #37 for the wgpu renderer.

The result is the same as shaping the whole line. The line is already laid out with alternating font sizes so that ligatures and kerning don't cross runs, and ASCII text needs no reordering. These lines are still shaped whole:

- lines with one font run, with empty runs, with characters outside of printable ASCII (tabs too) or longer than 4 KiB,
- lines with a character that its font lacks, because the choice of a fallback font is up to the whole line.

Digits, punctuation and spaces take the script of the letters around them, and a font can have other glyphs for that script. Of 186 installed fonts I tried, Source Han Sans JP does this for digits and Sans Serif Collection for the space. So the cache keeps runs of lines with and without letters apart, and a new run without letters is shaped together with one that has them.

The cache holds up to 32 KiB of text and is cleared when it is full.

### Measurements

`cargo bench -p gpui_platform --features bench-support --bench realistic_ui` on Windows 11, `telegram` at 7f73dec9 and this branch in turn, five runs each, `BENCH_MEASUREMENT=foreground-cycles`. Million cycles of the main thread per frame, median and range of the five results:

| Scenario | Before | After | Change |
|---|---|---|---|
| `typing` | 2.97 (2.96 to 2.99) | 2.12 (2.10 to 2.19) | -29% |
| `editor-scroll` | 3.42 (3.34 to 3.46) | 2.68 (2.62 to 2.73) | -22% |
| `font-zoom` | 30.1 (30.0 to 30.3) | 8.87 (8.71 to 8.95) | -71% |

Time to draw a frame in one more run of each:

| Scenario | Median before | Median after | p95 before | p95 after |
|---|---|---|---|---|
| `typing` | 0.81 ms | 0.56 ms | 1.00 ms | 0.80 ms |
| `editor-scroll` | 0.96 ms | 0.73 ms | 1.18 ms | 0.96 ms |
| `font-zoom` | 8.93 ms | 2.19 ms | 12.5 ms | 5.71 ms |

The p99 of `editor-scroll` was 1.45 ms before and 1.63 ms after in that run. In four more pairs of runs it was 1.58 to 1.95 ms before and 1.25 to 1.44 ms after.

The other scenarios (`full-refresh`, `cursor-blink`, `project-panel-navigation`, `agent-streaming`, `hover`, `window-resize`) were run once each and were between 7% faster and 1% slower.

A single line of 12 runs, measured with a temporary benchmark that is not part of this PR, in thousand cycles:

| Line | Before | After |
|---|---|---|
| one of 12 runs is new | 145 | 22.6 |
| all 12 runs are new | 139 to 140 | 145 to 147 (4% slower) |
| all 30 runs are new | 326 to 327 | 338 to 340 (4% slower) |

Limits: the computer was not idle, another program used about one core during the runs. Windows offers no instruction counts, so these are cycles.

## Testing

- Tested on: Windows 11.
- Not tested on: other platforms. The change is only in `gpui_platform_windows`.
- Automated tests run: `cargo test -p gpui_platform_windows --lib` (on a desktop that is not shown), `cargo clippy -p gpui_platform_windows --all-targets -- -D warnings`, `rustfmt` on the changed file and `./script/release-notes check`. All passed except for the three failures below.
- New tests: `repeated_runs_are_laid_out_like_the_whole_line` compares 4,000 random lines in five fonts, one of which lacks most characters, with the line shaped whole: glyphs, fonts, indices, ascent and descent are equal, positions and width differ by less than 0.001 px. The others check that runs are reused, that the cache is bounded, that runs without letters are shaped next to letters, and that runs are still reused after the same font was added many times.
- I broke the change in 12 places, one at a time, and each time at least one test failed.
- Not covered by a test: the time saved.
- Failures that also occur on an unmodified `telegram` branch: `window::tests::a_scene_the_window_shows_is_not_presented_again`, `platform::tests::recent_documents_accept_canonicalized_paths` and `platform::tests::open_with_system_accepts_a_relative_path_with_forward_slashes`. I saw them only on the desktop that is not shown, with the build folder on another drive, and didn't run them on a visible one.

#1348 and #1452 change the same file. The cache only covers ASCII text whose own font has all the characters, so it doesn't change what they do, but whichever lands second needs a rebase.

## Self-review

- [x] I've reviewed my diff for quality, security, reliability, and performance.
- [x] Tests cover the new or changed behavior.
- [x] I've added a [release note fragment](https://github.com/zed-industries/gpui/blob/main/release_notes/README.md), or none is needed.
- [x] The fragment includes migration steps for nontrivial upgrades, or none are needed.
