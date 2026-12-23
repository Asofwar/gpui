use super::{ScenePart, Scissor, clamp_wgpu_scissor, is_opaque_solid_quad, kept_frame::uncovered};
use gpui::{
    AtlasChanges, Bounds, DevicePixels, FrameTarget, PolychromeSprite, PrimitiveBatch, Quad,
    ScaledPixels, Scene, Size, size,
};
use smallvec::SmallVec;

/// How many of a scene's first primitives are compared.
const MAX_LAYERS: usize = 8;

/// A layer is worth keeping if it covers at least this share of a window.
const MIN_SHARE: f32 = 0.25;

/// Layers are kept once about this many windows full of them were drawn again.
const MIN_REDRAWN: f64 = 1.5;

/// How much of what was drawn again up to a frame still counts in the next one, so that small
/// changes never add up to [`MIN_REDRAWN`].
const REDRAWN_DECAY: f64 = 0.9;

/// One of the first primitives of a scene, in the order in which they are drawn.
#[derive(Clone, Copy, PartialEq)]
enum Layer {
    Quad(Quad),
    Sprite(PolychromeSprite),
}

impl Layer {
    /// Whether shading the layer costs more than copying the whole window.
    fn is_costly(&self, window: Size<ScaledPixels>) -> bool {
        let area = match self {
            Self::Quad(quad) if is_opaque_solid_quad(quad) => return false,
            Self::Quad(quad) => quad.bounds.intersect(&quad.content_mask.bounds),
            Self::Sprite(sprite) => sprite.bounds.intersect(&sprite.content_mask.bounds),
        };
        let pixels = |size: Size<ScaledPixels>| size.width.as_f32() * size.height.as_f32();
        !area.is_empty() && pixels(area.size) >= MIN_SHARE * pixels(window)
    }

    fn is_repainted(&self, atlas: &AtlasChanges) -> bool {
        match self {
            Self::Quad(_) => false,
            Self::Sprite(sprite) => atlas.touches(&sprite.tile),
        }
    }
}

fn first_layers(scene: &Scene) -> SmallVec<[Layer; MAX_LAYERS]> {
    let mut layers = SmallVec::new();
    for batch in scene.batches() {
        let room = MAX_LAYERS - layers.len();
        match batch {
            PrimitiveBatch::Quads(range) => layers.extend(
                scene.quads[range]
                    .iter()
                    .take(room)
                    .copied()
                    .map(Layer::Quad),
            ),
            PrimitiveBatch::PolychromeSprites { range, .. } => layers.extend(
                scene.polychrome_sprites[range]
                    .iter()
                    .take(room)
                    .copied()
                    .map(Layer::Sprite),
            ),
            PrimitiveBatch::Shadows(_)
            | PrimitiveBatch::Paths(_)
            | PrimitiveBatch::Underlines(_)
            | PrimitiveBatch::MonochromeSprites { .. }
            | PrimitiveBatch::SubpixelSprites { .. }
            | PrimitiveBatch::Customs(_)
            | PrimitiveBatch::Surfaces(_)
            | PrimitiveBatch::NativeViews(_) => break,
        }
        if layers.len() == MAX_LAYERS {
            break;
        }
    }
    layers
}

/// The first layers of a scene in a texture of the window's size.
pub(super) struct KeptLayers {
    pub(super) texture: wgpu::Texture,
    pub(super) view: wgpu::TextureView,
    /// Whether they aren't drawn yet.
    pub(super) is_new: bool,
    quads: usize,
    polychrome_sprites: usize,
    batches: usize,
}

impl KeptLayers {
    /// Makes room for the first `count` layers of `scene`.
    pub(super) fn new(
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        size: wgpu::Extent3d,
        scene: &Scene,
        count: usize,
    ) -> Self {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("kept_layers"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let (mut quads, mut polychrome_sprites, mut batches) = (0, 0, 0);
        for batch in scene.batches() {
            let room = count - quads - polychrome_sprites;
            if room == 0 {
                break;
            }
            if let PrimitiveBatch::Quads(range) = batch {
                quads += range.len().min(room);
            } else if let PrimitiveBatch::PolychromeSprites { range, .. } = batch {
                polychrome_sprites += range.len().min(room);
            }
            batches += 1;
        }
        Self {
            texture,
            view,
            is_new: true,
            quads,
            polychrome_sprites,
            batches,
        }
    }

    fn count(&self) -> usize {
        self.quads + self.polychrome_sprites
    }

    pub(super) fn part(&self) -> ScenePart {
        ScenePart {
            has_below: false,
            quads: 0..self.quads,
            polychrome_sprites: 0..self.polychrome_sprites,
            batches: self.batches,
        }
    }

    pub(super) fn part_above(&self, scene: &Scene) -> ScenePart {
        ScenePart {
            has_below: true,
            quads: self.quads..scene.quads.len(),
            polychrome_sprites: self.polychrome_sprites..scene.polychrome_sprites.len(),
            batches: usize::MAX,
        }
    }

    pub(super) fn copy_to(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::Texture,
        scissor: Option<Scissor>,
    ) {
        let whole = target.size();
        let (x, y, width, height) = scissor.unwrap_or((0, 0, whole.width, whole.height));
        let origin = wgpu::Origin3d { x, y, z: 0 };
        encoder.copy_texture_to_texture(
            wgpu::TexelCopyTextureInfo {
                origin,
                ..self.texture.as_image_copy()
            },
            wgpu::TexelCopyTextureInfo {
                origin,
                ..target.as_image_copy()
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
    }
}

/// Finds the layers at the bottom of a window that stay the same while the rest of it moves,
/// like a wallpaper.
///
/// Without a GPU, copying a pixel is many times cheaper than shading it.
#[derive(Default)]
pub(super) struct StillLayers {
    target: Option<FrameTarget>,
    last: SmallVec<[Layer; MAX_LAYERS]>,
    /// How many of the first layers are worth keeping.
    count: usize,
    /// How much of them was drawn again until they were kept, as a share of the window.
    redrawn: f64,
    pub(super) kept: Option<KeptLayers>,
}

impl StillLayers {
    /// Records `scene` as the next frame, which changes `regions` of the window, and returns how
    /// many of its first layers to keep.
    pub(super) fn advance(
        &mut self,
        scene: &Scene,
        atlas: &AtlasChanges,
        target: FrameTarget,
        regions: &[Bounds<DevicePixels>],
    ) -> usize {
        let layers = first_layers(scene);
        let same = if self.target == Some(target) {
            layers
                .iter()
                .zip(&self.last)
                .take_while(|(layer, last)| layer == last && !layer.is_repainted(atlas))
                .count()
        } else {
            0
        };
        self.last = layers;
        self.target = Some(target);

        let window = size(
            ScaledPixels::from(target.width as f32),
            ScaledPixels::from(target.height as f32),
        );
        let mut count = self.last[..same]
            .iter()
            .rposition(|layer| layer.is_costly(window))
            .map_or(0, |last| last + 1);
        let quads = self.last[..count]
            .iter()
            .filter(|layer| matches!(layer, Layer::Quad(_)))
            .count();
        // Where an opaque quad hides the layers, the depth test already skips them.
        let visible_share = |scissor| {
            let visible = uncovered(&scene.quads[quads..], scissor)
                .iter()
                .map(|(_, _, width, height)| f64::from(*width) * f64::from(*height))
                .sum::<f64>();
            visible / (f64::from(target.width) * f64::from(target.height))
        };
        if count > 0 && visible_share((0, 0, target.width, target.height)) == 0.0 {
            count = 0;
        }

        self.kept.take_if(|kept| kept.count() > count);
        let kept = self.kept.as_ref().map_or(0, KeptLayers::count);
        if count != self.count {
            self.count = count;
            self.redrawn = 0.0;
        }
        if count == kept {
            return count;
        }
        let window = Size {
            width: DevicePixels(target.width as i32),
            height: DevicePixels(target.height as i32),
        };
        self.redrawn = self.redrawn * REDRAWN_DECAY
            + regions
                .iter()
                .filter_map(|region| clamp_wgpu_scissor(*region, window))
                .map(visible_share)
                .sum::<f64>();
        if self.redrawn >= MIN_REDRAWN {
            count
        } else {
            kept
        }
    }

    /// Takes the texture for the first `count` layers, so that the frame after a failure starts
    /// over.
    pub(super) fn take(&mut self, count: usize) -> Option<KeptLayers> {
        self.kept.take().filter(|kept| kept.count() == count)
    }
}
