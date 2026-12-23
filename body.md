## Summary

On macOS, a line made of several font runs is put together from runs shaped for earlier lines, but only when the whole line is ASCII. One `é`, `«` or Cyrillic letter sent the whole line back to Core Text every time. This change reuses shaped runs for Latin with diacritics, Greek, Cyrillic and common punctuation as well, so chat messages and highlighted text in those scripts lay out as fast as English ones.

- A new `is_simple` check lists the characters that always read left to right and never join or combine with their neighbors. Combining marks, soft hyphens, joiners, line separators, Hebrew, Arabic, ideographs and emoji are left out: such a line is still shaped whole, as before.
- Runs that need a fallback font are still left to the whole line.
- ASCII lines keep the check they had.

`layout_line` on an M1, Criterion estimate, three alternating runs of both versions, median shown:

| `styled_line` case | Before | After | Time | Instructions |
|---|---|---|---|---|
| `cyrillic` (8 runs of `привет, `) | 21.60 µs | 0.591 µs | -97.3% | -96.6% |
| `accented` (8 runs of `déjà vu `) | 26.26 µs | 0.588 µs | -97.8% | -97.3% |
| `mixed-fonts` (ASCII) | 4.054 µs | 3.861 µs | -4.7% | -2.0% |
| `short` (ASCII) | 560 ns | 558 ns | -0.5% | -0.8% |
| `decorated` (ASCII, 400 runs) | 15.39 µs | 15.33 µs | -0.4% | -1.4% |
| `single` (ASCII, one run) | 4.424 µs | 4.395 µs | -0.7% | -0.2% |
| `mixed-scripts` (Arabic, Chinese, emoji) | 1.512 ms | 1.510 ms | -0.2% | -0.1% |

The first two cases also allocate 2 times per line instead of 6.

These are lines whose runs were shaped before. The first time a run appears it still goes through Core Text.

The two new cases are added to the `line_layout` benchmark. "Before" is the parent commit with only those cases added.

## Testing

- Tested on: macOS 27, Apple M1.
- Not tested on: Intel Macs and iOS. The change isn't used by other platforms. I measured line layout only, not frames of a real window.
- Automated tests run: `cargo test -p gpui_platform_apple --lib --features font-kit`, 31 passed. `test_layout_line_shapes_repeated_runs_like_the_whole_line` now also mixes Cyrillic, Greek, accented letters and punctuation into its 2,000 random lines and compares glyphs, positions, indices and widths with the same line shaped whole. `test_only_runs_of_simple_text_are_shaped_on_their_own` checks which text is reused and which isn't. It fails when reuse is limited to ASCII again (tried on the commit before the last cleanup).
- Not covered by a test: the speed itself.
- Failures that also occur on an unmodified `main`, if any: none seen.

How to repeat: `cargo bench -p gpui_platform --features bench-support --bench line_layout -- styled_line`

## Self-review

- [x] I've reviewed my diff for quality, security, reliability, and performance.
- [x] Tests cover the new or changed behavior.
- [x] I've added a [release note fragment](https://github.com/zed-industries/gpui/blob/main/release_notes/README.md), or none is needed.
- [x] The fragment includes migration steps for nontrivial upgrades, or none are needed.
