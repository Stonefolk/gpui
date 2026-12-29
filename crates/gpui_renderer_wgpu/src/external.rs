//! A GPUI image whose pixels already live on the renderer's device.
//! The atlas owns the slot. The window builder takes a handle to it once,
//! on the same thread that created the renderer.
use crate::{WgpuContext, WgpuTextureInfo};
use gpui::{
    AtlasKey, AtlasTextureId, AtlasTextureKind, AtlasTile, Bounds, DevicePixels, ImageId, TileId,
    size,
};
use std::{
    cell::{Cell, RefCell},
    rc::{Rc, Weak},
};

thread_local! {
    static OPENING: Cell<Weak<ExternalImage>> = const { Cell::new(Weak::new()) };
}

// Normal atlas textures use consecutive indices starting at zero.
const SLOT: AtlasTextureId = AtlasTextureId {
    index: u32::MAX,
    kind: AtlasTextureKind::Polychrome,
};

pub struct ExternalImage {
    #[cfg(not(windows))]
    pub context: WgpuContext,
    #[cfg(windows)]
    pub context: RefCell<WgpuContext>,
    frame: RefCell<Option<(ImageId, WgpuTextureInfo)>>,
}

impl ExternalImage {
    pub fn new(context: WgpuContext) -> Rc<Self> {
        let image = Rc::new(Self {
            #[cfg(not(windows))]
            context,
            #[cfg(windows)]
            context: RefCell::new(context),
            frame: RefCell::default(),
        });
        OPENING.set(Rc::downgrade(&image));
        image
    }

    #[cfg(windows)]
    pub(crate) fn reset(&self, context: WgpuContext) {
        self.frame.take();
        self.context.replace(context);
    }

    pub fn take() -> Option<Rc<Self>> {
        OPENING.take().upgrade()
    }

    /// GPUI's polychrome shader expects sRGB bytes in an unorm texture.
    /// Sample the same allocation through a compatible view, only recreated on resize.
    pub fn bind(&self, id: ImageId, texture: &wgpu::Texture) {
        let mut slot = self.frame.borrow_mut();
        if let Some((previous, info)) = slot.as_ref()
            && *previous == id
            && info.view.texture() == texture
        {
            return;
        }
        let generation = slot.as_ref().map_or(1, |(_, info)| info.generation + 1);
        let view = texture.create_view(&wgpu::TextureViewDescriptor {
            format: Some(wgpu::TextureFormat::Rgba8Unorm),
            ..Default::default()
        });
        *slot = Some((id, WgpuTextureInfo { view, generation }));
    }

    pub fn tile(&self, key: &AtlasKey) -> Option<AtlasTile> {
        let AtlasKey::Image(params) = key else {
            return None;
        };
        let slot = self.frame.borrow();
        let (id, info) = slot.as_ref()?;
        if params.image_id != *id {
            return None;
        }
        let texture = info.view.texture();
        Some(AtlasTile {
            texture_id: SLOT,
            tile_id: TileId(0),
            padding: 0,
            bounds: Bounds::new(
                Default::default(),
                size(
                    DevicePixels(texture.width() as i32),
                    DevicePixels(texture.height() as i32),
                ),
            ),
        })
    }

    pub fn texture(&self, id: AtlasTextureId) -> Option<WgpuTextureInfo> {
        if id != SLOT {
            return None;
        }
        let slot = self.frame.borrow();
        let (_, info) = slot.as_ref()?;
        Some(WgpuTextureInfo {
            view: info.view.clone(),
            generation: info.generation,
        })
    }
}
