//! Decoded animation frames in less memory than their pixels take.
//!
//! Frames are split into square blocks. A block with the same pixels as a stored one, usually the
//! same place in the previous frame, only refers to it. Other blocks store one palette index per
//! pixel, or whole pixels if they have too many colors for that to save memory. Every frame lists
//! all of its blocks, so reading a frame doesn't depend on the ones before it.

use super::{ImageData, ImageFrame};
use crate::{DevicePixels, Result, Size, hash};
use smallvec::smallvec;
use std::{borrow::Cow, collections::HashMap, sync::OnceLock, time::Duration};

/// Side of the blocks. The colors of a block of this size always fit into one palette.
const BLOCK_SIDE: usize = 16;

/// The frames of an animation, which all have the same size.
#[derive(Default)]
pub(super) struct CompactFrames {
    size: Size<DevicePixels>,
    frames: Vec<CompactFrame>,
    /// Indices into `blocks`: every block of the first frame in row-major order, then of the next.
    frame_blocks: Vec<u32>,
    blocks: Vec<Block>,
}

/// A frame and the contents of the blocks that no earlier frame has. One buffer for the blocks of
/// all frames would need up to three times its size while it grows.
struct CompactFrame {
    delay: Duration,
    /// The palettes one after another.
    colors: Vec<[u8; 4]>,
    /// The palette indices or pixels of the blocks one after another.
    data: Vec<u8>,
    /// The pixels, once [`CompactFrames::as_bytes`] has lent them out.
    expanded: OnceLock<Vec<u8>>,
}

struct Block {
    /// The frame that has the contents of the block.
    frame: u32,
    /// Where the block starts in `data`.
    data_start: u32,
    /// Where its palette starts in `colors`, unless the block stores whole pixels.
    palette_start: Option<u32>,
}

/// The place of a block in a frame. Blocks at the right and bottom edges can be smaller.
struct BlockArea {
    /// The index of the first pixel in the frame.
    start: usize,
    columns: usize,
    rows: usize,
}

impl BlockArea {
    /// The areas of all blocks of a frame in row-major order.
    fn all(size: Size<DevicePixels>) -> impl Iterator<Item = Self> {
        let (width, height) = (size.width.0 as usize, size.height.0 as usize);
        (0..height).step_by(BLOCK_SIDE).flat_map(move |y| {
            (0..width).step_by(BLOCK_SIDE).map(move |x| Self {
                start: y * width + x,
                columns: BLOCK_SIDE.min(width - x),
                rows: BLOCK_SIDE.min(height - y),
            })
        })
    }
}

impl CompactFrames {
    pub(super) fn size(&self) -> Size<DevicePixels> {
        self.size
    }

    pub(super) fn len(&self) -> usize {
        self.frames.len()
    }

    pub(super) fn delay(&self, frame_index: usize) -> Option<Duration> {
        self.frames.get(frame_index).map(|frame| frame.delay)
    }

    /// The pixels of a frame, without keeping them.
    pub(super) fn pixels(&self, frame_index: usize) -> Option<Cow<'_, [u8]>> {
        let frame = self.frames.get(frame_index)?;
        Some(match frame.expanded.get() {
            Some(pixels) => Cow::Borrowed(pixels),
            None => Cow::Owned(self.expand(frame_index)),
        })
    }

    /// The pixels of a frame, which stay in memory after the first call.
    pub(super) fn as_bytes(&self, frame_index: usize) -> Option<&[u8]> {
        let frame = self.frames.get(frame_index)?;
        Some(frame.expanded.get_or_init(|| self.expand(frame_index)))
    }

    fn expand(&self, frame_index: usize) -> Vec<u8> {
        let width = self.size.width.0 as usize;
        let mut pixels = vec![[0; 4]; width * self.size.height.0 as usize];
        let block_count = self.frame_blocks.len() / self.frames.len();
        let blocks = &self.frame_blocks[frame_index * block_count..][..block_count];
        for (area, &block) in BlockArea::all(self.size).zip(blocks) {
            let rows = pixels[area.start..].chunks_mut(width).take(area.rows);
            self.read_block(block, rows.map(|row| &mut row[..area.columns]));
        }
        pixels.into_flattened()
    }

    /// Fills `rows`, which must have the size of the block, with its pixels.
    fn read_block<'a>(&self, block: u32, rows: impl Iterator<Item = &'a mut [[u8; 4]]>) {
        let Block {
            frame,
            data_start,
            palette_start,
        } = self.blocks[block as usize];
        let frame = &self.frames[frame as usize];
        let mut data = &frame.data[data_start as usize..];
        let palette = palette_start.map(|start| &frame.colors[start as usize..]);
        for row in rows {
            let stored;
            if let Some(palette) = palette {
                (stored, data) = data.split_at(row.len());
                for (pixel, &index) in row.iter_mut().zip(stored) {
                    *pixel = palette[usize::from(index)];
                }
            } else {
                (stored, data) = data.split_at(row.len() * 4);
                row.as_flattened_mut().copy_from_slice(stored);
            }
        }
    }

    #[cfg(test)]
    fn stored_bytes(&self) -> usize {
        let Self {
            size: _,
            frames,
            frame_blocks,
            blocks,
        } = self;
        let buffers = frames.iter().map(|frame| {
            let expanded = frame.expanded.get().map_or(0, Vec::capacity);
            frame.colors.capacity() * size_of::<[u8; 4]>() + frame.data.capacity() + expanded
        });
        frames.capacity() * size_of::<CompactFrame>()
            + buffers.sum::<usize>()
            + frame_blocks.capacity() * size_of::<u32>()
            + blocks.capacity() * size_of::<Block>()
    }
}

/// Stores frames as they are decoded, so that only the last one is held uncompressed.
#[derive(Default)]
pub(super) struct CompactFramesBuilder {
    compact: CompactFrames,
    /// The last frame. It is already in `compact` unless it is the only one.
    last: Option<ImageFrame>,
    /// Stored blocks of the full size by the hash of their pixels. The map has a randomly seeded
    /// hasher, so that an image can't be made to fill a single bucket.
    full_blocks: HashMap<u64, u32>,
    /// The palette that new blocks add their colors to, at the end of the `colors` of the
    /// frame being stored.
    palette: Palette,
    /// The pixels of the block being stored.
    block: Vec<[u8; 4]>,
}

/// Up to 256 different colors.
struct Palette {
    colors: Vec<[u8; 4]>,
    /// A hash table with linear probing: the position of a color in `colors` plus one, or zero.
    slots: [u16; PALETTE_SLOTS + MAX_PROBES],
}

const MAX_PALETTE_COLORS: usize = 256;
/// Many more slots than colors, so that most lookups need a single probe.
const PALETTE_SLOTS: usize = 4096;
/// Only colors that were chosen for it share so many slots. They must not slow down decoding.
const MAX_PROBES: usize = 16;

impl Default for Palette {
    fn default() -> Self {
        Self {
            colors: Vec::with_capacity(MAX_PALETTE_COLORS),
            slots: [0; PALETTE_SLOTS + MAX_PROBES],
        }
    }
}

impl Palette {
    fn clear(&mut self) {
        self.colors.clear();
        self.slots.fill(0);
    }

    /// The slot where the search for a color starts.
    fn first_slot(color: [u8; 4]) -> usize {
        // The high bits of the product depend on every channel.
        let hash = u32::from_ne_bytes(color).wrapping_mul(0x9E37_79B9);
        (hash >> (u32::BITS - PALETTE_SLOTS.ilog2())) as usize
    }

    /// The index of a color, which is added if it is new. Returns `None` if there is no room.
    fn index(&mut self, color: [u8; 4]) -> Option<u8> {
        for slot in &mut self.slots[Self::first_slot(color)..][..MAX_PROBES] {
            match *slot {
                0 if self.colors.len() == MAX_PALETTE_COLORS => return None,
                0 => {
                    self.colors.push(color);
                    *slot = self.colors.len() as u16;
                    return Some((*slot - 1) as u8);
                }
                position if self.colors[usize::from(position) - 1] == color => {
                    return Some((position - 1) as u8);
                }
                _ => {}
            }
        }
        None
    }
}

impl CompactFramesBuilder {
    pub(super) fn push(&mut self, frame: ImageFrame) -> Result<()> {
        if let Some(previous) = self.last.take() {
            anyhow::ensure!(
                previous.size() == frame.size(),
                "animation frames have different sizes"
            );
            if self.compact.frames.is_empty() {
                self.compact.size = previous.size();
                self.store_frame(&previous, None)?;
            }
            self.store_frame(&frame, Some(&previous))?;
        }
        self.last = Some(frame);
        Ok(())
    }

    /// Returns `None` if there are no frames.
    pub(super) fn finish(self) -> Option<ImageData> {
        let last = self.last?;
        if self.compact.frames.is_empty() {
            return Some(ImageData::Frames(smallvec![last]));
        }
        let mut compact = self.compact;
        compact.frames.shrink_to_fit();
        compact.frame_blocks.shrink_to_fit();
        compact.blocks.shrink_to_fit();
        Some(ImageData::Animation(Box::new(compact)))
    }

    fn store_frame(&mut self, frame: &ImageFrame, previous: Option<&ImageFrame>) -> Result<()> {
        let width = self.compact.size.width.0 as usize;
        let pixels = frame.image.pixels();
        let previous = previous.map(|previous| {
            let blocks = self.compact.frame_blocks.len() / self.compact.frames.len();
            let first_block = self.compact.frame_blocks.len() - blocks;
            (previous.image.pixels(), first_block)
        });
        self.palette.clear();
        self.compact.frames.push(CompactFrame {
            delay: frame.delay,
            colors: Vec::new(),
            data: Vec::new(),
            expanded: OnceLock::new(),
        });
        for (index, area) in BlockArea::all(self.compact.size).enumerate() {
            let rows = (0..area.rows).map(|row| {
                let start = area.start + row * width;
                start..start + area.columns
            });
            let block = match previous {
                Some((previous, first_block))
                    if rows.clone().all(|row| pixels[row.clone()] == previous[row]) =>
                {
                    self.compact.frame_blocks[first_block + index]
                }
                _ => {
                    self.block.clear();
                    for row in rows {
                        self.block.extend_from_slice(&pixels[row]);
                    }
                    self.store_block()?
                }
            };
            self.compact.frame_blocks.push(block);
        }
        if let Some(frame) = self.compact.frames.last_mut() {
            frame.colors.shrink_to_fit();
            frame.data.shrink_to_fit();
        }
        Ok(())
    }

    /// Returns the index of a block with the pixels in `self.block`.
    fn store_block(&mut self) -> Result<u32> {
        let Self {
            compact,
            last: _,
            full_blocks,
            palette,
            block: pixels,
        } = self;
        let new_block = u32::try_from(compact.blocks.len())?;
        if pixels.len() == BLOCK_SIDE * BLOCK_SIDE {
            let hash = hash(&pixels.as_flattened());
            if let Some(&block) = full_blocks.get(&hash) {
                let mut stored = [[0; 4]; BLOCK_SIDE * BLOCK_SIDE];
                compact.read_block(block, stored.chunks_mut(BLOCK_SIDE));
                if stored[..] == pixels[..] {
                    return Ok(block);
                }
            }
            full_blocks.insert(hash, new_block);
        }

        let frame_index = compact.frames.len() - 1;
        let CompactFrame { colors, data, .. } = &mut compact.frames[frame_index];
        let data_start = data.len();
        // Continue the last palette, or else start another one.
        let palette_start = loop {
            let old_colors = palette.colors.len();
            data.extend(pixels.iter().map_while(|&pixel| palette.index(pixel)));
            let new_colors = palette.colors.len() - old_colors;
            let is_complete = data.len() - data_start == pixels.len();
            // An index saves three of the four bytes of a pixel, but every new color takes four.
            if is_complete && new_colors * 4 < pixels.len() * 3 {
                let palette_start = u32::try_from(colors.len() - old_colors)?;
                colors.extend(&palette.colors[old_colors..]);
                break Some(palette_start);
            }
            data.truncate(data_start);
            palette.clear();
            if old_colors == 0 {
                data.extend(pixels.as_flattened());
                break None;
            }
        };
        compact.blocks.push(Block {
            frame: u32::try_from(frame_index)?,
            data_start: u32::try_from(data_start)?,
            palette_start,
        });
        Ok(new_block)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rand::{Rng as _, SeedableRng as _, rngs::StdRng};

    type Pixels = Vec<[u8; 4]>;

    fn frame(width: usize, pixels: &[[u8; 4]], delay: u64) -> ImageFrame {
        ImageFrame::from_bgra(
            width as u32,
            (pixels.len() / width) as u32,
            pixels.as_flattened().to_vec(),
            Duration::from_millis(delay),
        )
        .unwrap()
    }

    fn compact(width: usize, frames: &[Pixels]) -> Box<CompactFrames> {
        let mut builder = CompactFramesBuilder::default();
        for (index, pixels) in frames.iter().enumerate() {
            builder.push(frame(width, pixels, index as u64)).unwrap();
        }
        let Some(ImageData::Animation(frames)) = builder.finish() else {
            panic!("expected an animation");
        };
        frames
    }

    /// Asserts that every frame reads back unchanged, in an order playback doesn't use.
    #[track_caller]
    fn assert_lossless(width: usize, frames: &[Pixels]) -> Box<CompactFrames> {
        let compact = compact(width, frames);
        assert_eq!(compact.len(), frames.len());
        for (index, pixels) in frames.iter().enumerate().rev() {
            assert_eq!(
                compact.pixels(index).unwrap(),
                pixels.as_flattened(),
                "frame {index} of width {width}"
            );
            assert_eq!(compact.delay(index).unwrap().as_millis(), index as u128);
        }
        assert!(compact.pixels(frames.len()).is_none());
        assert!(compact.as_bytes(frames.len()).is_none());
        assert!(compact.delay(frames.len()).is_none());
        compact
    }

    /// `colors` opaque colors that no other `seed` shares.
    fn random_pixels(rng: &mut StdRng, seed: u8, colors: u16, len: usize) -> Pixels {
        (0..len)
            .map(|_| {
                let [low, high] = rng.random_range(0..colors).to_le_bytes();
                [low, high, seed, 255]
            })
            .collect()
    }

    #[test]
    fn frames_of_any_size_and_color_count_read_back_unchanged() {
        let mut rng = StdRng::seed_from_u64(0);
        for (width, height) in [(1, 1), (16, 16), (15, 17), (33, 5), (40, 64)] {
            for colors in [1, 2, 200, 256, 257, 5000] {
                let mut frames = Vec::new();
                for seed in 0..4 {
                    let pixels = random_pixels(&mut rng, seed, colors, width * height);
                    // Every other frame changes only some pixels of the one before it.
                    frames.push(pixels.clone());
                    let mut partial = pixels;
                    for _ in 0..width.min(3) {
                        let index = rng.random_range(0..partial.len());
                        partial[index] = [seed, 1, 2, 3];
                    }
                    frames.push(partial);
                }
                assert_lossless(width, &frames);
            }
        }
    }

    #[test]
    fn hidden_colors_of_transparent_pixels_are_kept() {
        let frames = [vec![[1, 2, 3, 0]; 20], vec![[0, 0, 0, 0]; 20]];
        assert_lossless(20, &frames);
    }

    /// How much each frame after the first two adds to what those take.
    fn bytes_per_repeated_frame(width: usize, frames: &[Pixels]) -> usize {
        let once = assert_lossless(width, &frames[..2]).stored_bytes();
        let all = assert_lossless(width, frames).stored_bytes();
        (all - once) / (frames.len() - 2)
    }

    #[test]
    fn unchanged_blocks_are_stored_once() {
        let mut rng = StdRng::seed_from_u64(0);
        // The blocks at the edges are smaller than the others.
        let frame = random_pixels(&mut rng, 0, 100, 70 * 70);
        let added = bytes_per_repeated_frame(70, &vec![frame; 45]);
        assert!(added <= 200, "{added} bytes per frame");
    }

    #[test]
    fn blocks_of_earlier_frames_are_stored_once() {
        let mut rng = StdRng::seed_from_u64(0);
        let first = random_pixels(&mut rng, 0, 100, 64 * 64);
        let second = random_pixels(&mut rng, 1, 100, 64 * 64);
        let added = bytes_per_repeated_frame(64, &vec![[first, second]; 20].concat());
        assert!(added <= 200, "{added} bytes per frame");
    }

    #[test]
    fn different_blocks_with_the_same_hash_are_stored_separately() {
        let frames = [1, 2, 3].map(|blue| vec![[blue, 0, 0, 255]; BLOCK_SIDE * BLOCK_SIDE]);
        let mut builder = CompactFramesBuilder::default();
        builder.push(frame(BLOCK_SIDE, &frames[0], 0)).unwrap();
        for pixels in &frames[1..] {
            // Pretend that the only block of the first frame has the same hash.
            let hash = hash(&pixels.as_flattened());
            builder.full_blocks.insert(hash, 0);
            builder.push(frame(BLOCK_SIDE, pixels, 0)).unwrap();
        }
        let Some(ImageData::Animation(compact)) = builder.finish() else {
            panic!("expected an animation");
        };
        for (index, pixels) in frames.iter().enumerate() {
            assert_eq!(compact.pixels(index).unwrap(), pixels.as_flattened());
        }
    }

    #[test]
    fn frames_of_few_colors_take_about_a_byte_per_pixel() {
        let mut rng = StdRng::seed_from_u64(0);
        let frames: Vec<_> = (0..4)
            .map(|seed| random_pixels(&mut rng, seed, 256, 160 * 160))
            .collect();
        let bytes = assert_lossless(160, &frames).stored_bytes();
        let pixels = 4 * 160 * 160;
        assert!((pixels..pixels * 5 / 4).contains(&bytes), "{bytes} bytes");
    }

    #[test]
    fn colors_that_dont_fit_the_last_palette_start_another() {
        // Three different blocks below each other. The last two have the same colors.
        let blocks = [(0, 0), (1, 0), (1, 1)].map(|(seed, first)| {
            let colors = (0..150).map(move |color| [color, 0, seed, 255]);
            colors.cycle().skip(first).take(BLOCK_SIDE * BLOCK_SIDE)
        });
        let frame: Pixels = blocks.into_iter().flatten().collect();
        let compact = assert_lossless(BLOCK_SIDE, &[frame.clone(), frame]);
        let palettes = compact.blocks.iter().map(|block| block.palette_start);
        assert!(palettes.eq([Some(0), Some(150), Some(150)]));
    }

    #[test]
    fn colors_that_share_a_slot_have_different_indices() {
        let mut colors = (0..=u32::MAX)
            .map(u32::to_ne_bytes)
            .filter(|color| Palette::first_slot(*color) == PALETTE_SLOTS - 1);
        let palette_colors: Vec<_> = colors.by_ref().take(MAX_PROBES).collect();
        let mut palette = Palette::default();
        for _ in 0..2 {
            for (index, &color) in palette_colors.iter().enumerate() {
                assert_eq!(palette.index(color), Some(index as u8));
            }
        }
        assert_eq!(palette.index(colors.next().unwrap()), None);
    }

    #[test]
    fn frames_of_many_colors_take_no_more_than_their_pixels() {
        let mut rng = StdRng::seed_from_u64(0);
        let frames: Vec<_> = (0..4)
            .map(|seed| random_pixels(&mut rng, seed, u16::MAX, 160 * 160))
            .collect();
        let compact = assert_lossless(160, &frames);
        let bytes = compact.stored_bytes();
        let frame_bytes = 160 * 160 * 4;
        assert!(bytes <= 4 * frame_bytes * 103 / 100, "{bytes} bytes");
        // No buffer grows with the number of frames.
        assert!(
            compact
                .frames
                .iter()
                .all(|frame| frame.data.capacity() <= frame_bytes)
        );
    }

    #[test]
    fn only_as_bytes_keeps_the_expanded_pixels() {
        let frames = [vec![[1, 2, 3, 255]; 40], vec![[4, 5, 6, 255]; 40]];
        let compact = compact(8, &frames);
        let before = compact.stored_bytes();
        assert!(matches!(compact.pixels(1), Some(Cow::Owned(_))));
        assert_eq!(compact.stored_bytes(), before);

        let kept = compact.as_bytes(1).unwrap();
        assert_eq!(kept, frames[1].as_flattened());
        assert_eq!(compact.as_bytes(1).unwrap().as_ptr(), kept.as_ptr());
        assert!(
            matches!(compact.pixels(1), Some(Cow::Borrowed(pixels)) if pixels.as_ptr() == kept.as_ptr())
        );
        assert_eq!(compact.stored_bytes(), before + 160);
    }

    #[test]
    fn a_single_frame_keeps_its_buffer() {
        let frame = frame(4, &[[1, 2, 3, 4]; 8], 70);
        let pixels = frame.as_bytes().as_ptr();
        let mut builder = CompactFramesBuilder::default();
        builder.push(frame).unwrap();
        let Some(ImageData::Frames(frames)) = builder.finish() else {
            panic!("expected a still image");
        };
        assert_eq!(frames.len(), 1);
        assert_eq!(frames[0].as_bytes().as_ptr(), pixels);
        assert_eq!(frames[0].delay, Duration::from_millis(70));
    }

    #[test]
    fn frames_of_another_size_are_rejected() {
        let mut builder = CompactFramesBuilder::default();
        builder.push(frame(4, &[[0; 4]; 8], 0)).unwrap();
        assert!(builder.push(frame(2, &[[0; 4]; 8], 0)).is_err());
    }
}
