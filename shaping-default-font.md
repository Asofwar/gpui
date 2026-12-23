## Summary

On Linux and the web, cosmic-text shapes a line word by word and GPUI keeps the shaped words, so a new line of known words is mostly lookups in that cache. `CosmicTextSystem` made these lookups more expensive than they have to be. It gave every line the default attributes of cosmic-text (sans-serif, weight 400) and then added the real font as a span, so all real text differed from the default:

- The key of a cached word holds the default attributes and every span that differs from them. Each lookup cloned, hashed and compared a second set of attributes, and each stored word kept a list with room for four of them.
- A word that isn't ASCII is shaped from the default attributes on. As its first letter never had them, cosmic-text first looked up an empty word. That was one more lookup for every Cyrillic, accented or CJK word.

Now the font that most of the line is in gives the default attributes, and a span that says the same for the whole line is left out. The longest font wins, not the first, so a message with a bold name shares its other words with plain messages. Lines that font runs don't cover completely keep the old default, because their tail depends on it.

**Measured** on Linux x86_64 (four virtual processors), release build without LTO, this branch against its base. 200 lines of nine words from a vocabulary of 600, `layout_line` called directly, so that nothing comes from `LineLayoutCache`. Instructions are from Callgrind, time is the fastest of eight runs per side, taken in turns:

| Line | Time before | Time after | | Instructions |
| --- | ---: | ---: | ---: | ---: |
| Latin | 12.2 µs | 10.5 µs | −14% | −17% |
| Latin, first word bold | 12.6 µs | 11.5 µs | −9% | −7% |
| Accented | 21.6 µs | 17.7 µs | −18% | |
| Cyrillic | 20.1 µs | 16.2 µs | −19% | −18% |
| Hebrew | 29.5 µs | 25.5 µs | −13% | −12% |

The machine is shared. The existing `layout_line` bench varied by more than 30% between runs here, so I left it out, although its fastest runs were lower with this change in all three cases.

Heap held by the text system after 100,000 distinct random words, highest value on the way:

| Words | Before | After | |
| --- | ---: | ---: | ---: |
| Latin | 13.1 MB | 8.3 MB | −36% |
| Cyrillic | 8.6 MB | 6.0 MB | −30% |

Limits:

- This is the cost of laying out a line that isn't in `LineLayoutCache`. A frame that only repeats known lines doesn't change.
- It is a small part of a whole frame. In a LoomDesktop window full of text that I resized 40 times, processor time per run was between 1.9 and 2.4 s on both sides, with no difference that stands out from that noise.
- macOS and Windows use their own text systems.

No public API changes.

## Testing

- Tested on: Linux x86_64. 40,000 random lines gave the same `LineLayout` before and after, with and without system fonts. They mix Latin, Cyrillic, CJK, Hebrew, Arabic, Devanagari, Thai, emoji sequences, combining marks, direction overrides and separators, and change between six fonts, two of them with fallbacks, at random places, also inside words. This comparison is a throwaway program and not part of the PR. It found a mistake in my first version, which lost the font of a part of a word. `a_word_in_two_fonts_keeps_both` now covers that.
- LoomDesktop in an X11 window (Xvfb, llvmpipe) with English, Russian, French, Hebrew and Japanese paragraphs and emoji: screenshots before and after are identical at two window widths.
- Not tested on: Wayland and the web. They use the same code. macOS and Windows don't use it.
- Automated tests run: `cargo test -p gpui_renderer_wgpu --lib` (225 passed), Clippy for `gpui_renderer_wgpu` with `-D warnings`, `./script/release-notes check`, `./script/check-todos`.
- New tests: a line with another font shares the words of its main font, whether that comes first, last or in two parts; a word in two fonts keeps both. I broke the change in four ways on purpose, and each time at least one test failed.
- Not covered by a test: the empty lookup that is gone. Only the measurements show it.
- Failures that also occur on an unmodified `telegram`, if any: none seen.

## Self-review

- [x] I've reviewed my diff for quality, security, reliability, and performance.
- [x] Tests cover the new or changed behavior.
- [x] I've added a [release note fragment](https://github.com/zed-industries/gpui/blob/main/release_notes/README.md), or none is needed.
- [x] The fragment includes migration steps for nontrivial upgrades, or none are needed.
