use std::rc::Rc;

use anyhow::Result;
use gpui::{DevicePixels, GpuSpecs, PlatformAtlas, Scene, Size, WindowBackgroundAppearance};
use windows::Win32::Foundation::HWND;

use crate::wrapper::SafeHwnd;
use gpui_renderer_wgpu::{GpuContext, WgpuRenderer, WgpuSurfaceConfig};
use raw_window_handle as rwh;

#[cfg(feature = "d3d11")]
pub(crate) use gpui_renderer_d3d11::D3D11Session as GraphicsSession;

impl rwh::HasWindowHandle for SafeHwnd {
    fn window_handle(&self) -> Result<rwh::WindowHandle<'_>, rwh::HandleError> {
        let hwnd = std::num::NonZeroIsize::new(self.as_raw().0 as isize)
            .ok_or(rwh::HandleError::Unavailable)?;
        let raw = rwh::Win32WindowHandle::new(hwnd);
        Ok(unsafe { rwh::WindowHandle::borrow_raw(raw.into()) })
    }
}

impl rwh::HasDisplayHandle for SafeHwnd {
    fn display_handle(&self) -> Result<rwh::DisplayHandle<'_>, rwh::HandleError> {
        Ok(rwh::DisplayHandle::windows())
    }
}

/// Hidden Win32 tests use the real window procedure without creating a swap chain.
#[derive(Clone)]
pub(crate) enum WindowGraphics {
    Wgpu(GpuContext),
    #[cfg(feature = "d3d11")]
    D3D11(GraphicsSession),
    #[cfg(test)]
    Unrendered,
}

impl WindowGraphics {
    pub(crate) fn uses_direct_composition(&self) -> bool {
        match *self {
            Self::Wgpu(_) => false,
            #[cfg(feature = "d3d11")]
            Self::D3D11(ref session) => session.uses_direct_composition(),
            #[cfg(test)]
            Self::Unrendered => false,
        }
    }

    pub(crate) fn create_renderer(&self, _hwnd: HWND) -> Result<GraphicsRenderer> {
        match *self {
            #[cfg(feature = "d3d11")]
            Self::D3D11(ref session) => {
                let params = crate::direct_write::system_font_rendering_params();
                Ok(GraphicsRenderer::D3D11(
                    session.create_renderer(_hwnd, params.into())?,
                ))
            }
            Self::Wgpu(ref context) => {
                let mut rect = windows::Win32::Foundation::RECT::default();
                unsafe {
                    windows::Win32::UI::WindowsAndMessaging::GetClientRect(_hwnd, &mut rect)?
                };
                let config = WgpuSurfaceConfig {
                    size: gpui::size(
                        DevicePixels(rect.right.max(1)),
                        DevicePixels(rect.bottom.max(1)),
                    ),
                    transparent: false,
                    preferred_present_mode: None,
                };
                let renderer =
                    WgpuRenderer::new(context.clone(), &SafeHwnd::from(_hwnd), config, None)?;
                Ok(GraphicsRenderer::Wgpu(Box::new(renderer)))
            }
            #[cfg(test)]
            Self::Unrendered => Ok(GraphicsRenderer::Unrendered),
        }
    }
}

pub(crate) enum GraphicsRenderer {
    Wgpu(Box<WgpuRenderer>),
    #[cfg(feature = "d3d11")]
    D3D11(gpui_renderer_d3d11::D3D11Renderer),
    #[cfg(test)]
    Unrendered,
}

impl GraphicsRenderer {
    #[cfg(feature = "d3d11")]
    pub(crate) fn recover(&mut self, session: &GraphicsSession) -> Option<Result<()>> {
        match self {
            Self::Wgpu(_) => None,
            Self::D3D11(renderer) => Some(session.recover_renderer(renderer)),
            #[cfg(test)]
            Self::Unrendered => None,
        }
    }

    pub(crate) fn mark_drawable(&mut self) {
        match *self {
            #[cfg(feature = "d3d11")]
            Self::D3D11(ref mut renderer) => renderer.mark_drawable(),
            Self::Wgpu(_) => {}
            #[cfg(test)]
            Self::Unrendered => {}
        }
    }

    pub(crate) fn resize(&mut self, _size: Size<DevicePixels>) {
        match *self {
            #[cfg(feature = "d3d11")]
            Self::D3D11(ref mut renderer) => renderer.resize(_size),
            Self::Wgpu(ref mut renderer) => renderer.update_drawable_size(_size),
            #[cfg(test)]
            Self::Unrendered => {}
        }
    }

    pub(crate) fn draw(
        &mut self,
        hwnd: HWND,
        scene: &Scene,
        _background: WindowBackgroundAppearance,
    ) -> Result<bool> {
        match *self {
            Self::Wgpu(ref mut renderer) => {
                if renderer.device_lost() {
                    renderer.recover(&SafeHwnd::from(hwnd))?;
                    return Ok(false);
                }
                Ok(renderer.draw(scene))
            }
            #[cfg(feature = "d3d11")]
            Self::D3D11(ref mut renderer) => renderer.draw(scene, _background).map(|_| true),
            #[cfg(test)]
            Self::Unrendered => Ok(true),
        }
    }

    #[cfg(feature = "test-support")]
    pub(crate) fn render_to_image(
        &mut self,
        _scene: &Scene,
        _background: WindowBackgroundAppearance,
    ) -> Result<gpui::BgraImage> {
        match *self {
            #[cfg(feature = "d3d11")]
            Self::D3D11(ref mut renderer) => renderer.render_to_image(_scene, _background),
            Self::Wgpu(ref mut renderer) => renderer.render_to_image(_scene, _background),
            #[cfg(test)]
            Self::Unrendered => anyhow::bail!("Cannot capture an unrendered test window"),
        }
    }

    pub(crate) fn sprite_atlas(&self) -> Rc<dyn PlatformAtlas> {
        match *self {
            #[cfg(feature = "d3d11")]
            Self::D3D11(ref renderer) => renderer.sprite_atlas(),
            Self::Wgpu(ref renderer) => renderer.sprite_atlas().clone(),
            #[cfg(test)]
            Self::Unrendered => Rc::new(gpui::HeadlessAtlas::default()),
        }
    }

    pub(crate) fn gpu_specs(&self) -> Option<GpuSpecs> {
        match *self {
            #[cfg(feature = "d3d11")]
            Self::D3D11(ref renderer) => gpui_util::ResultExt::log_err(renderer.gpu_specs()),
            Self::Wgpu(ref renderer) => renderer.gpu_specs(),
            #[cfg(test)]
            Self::Unrendered => None,
        }
    }
}
