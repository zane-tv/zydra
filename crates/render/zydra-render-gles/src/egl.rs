//! Pure-Rust EGL 1.5 display, config, surface, and context lifecycle state machine.

use crate::gles::{GlesContext, RecordedDrawCall};
use std::collections::HashMap;
use thiserror::Error;

/// Standard EGL constants.
pub mod egl_consts {
    pub const EGL_SUCCESS: u32 = 0x3000;
    pub const EGL_NOT_INITIALIZED: u32 = 0x3001;
    pub const EGL_BAD_ACCESS: u32 = 0x3002;
    pub const EGL_BAD_CONFIG: u32 = 0x3005;
    pub const EGL_BAD_CONTEXT: u32 = 0x3006;
    pub const EGL_BAD_CURRENT_SURFACE: u32 = 0x3007;
    pub const EGL_BAD_MATCH: u32 = 0x3009;
    pub const EGL_BAD_PARAMETER: u32 = 0x300C;
    pub const EGL_BAD_SURFACE: u32 = 0x300D;

    pub const EGL_OPENGL_ES2_BIT: u32 = 0x0004;
    pub const EGL_OPENGL_ES3_BIT: u32 = 0x0040;
    pub const EGL_WINDOW_BIT: u32 = 0x0004;
    pub const EGL_PBUFFER_BIT: u32 = 0x0001;
}

/// Structured EGL errors mirroring Khronos EGL error codes.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum EglError {
    #[error("EGL display is not initialized (EGL_NOT_INITIALIZED)")]
    NotInitialized,
    #[error("invalid EGL config {0} (EGL_BAD_CONFIG)")]
    BadConfig(u32),
    #[error("invalid EGL context {0:?} (EGL_BAD_CONTEXT)")]
    BadContext(EglContextHandle),
    #[error("invalid EGL surface {0:?} (EGL_BAD_SURFACE)")]
    BadSurface(EglSurfaceHandle),
    #[error("EGL argument mismatch: {0} (EGL_BAD_MATCH)")]
    BadMatch(String),
    #[error("invalid EGL parameter: {0} (EGL_BAD_PARAMETER)")]
    BadParameter(String),
}

impl EglError {
    pub fn egl_code(&self) -> u32 {
        match self {
            Self::NotInitialized => egl_consts::EGL_NOT_INITIALIZED,
            Self::BadConfig(_) => egl_consts::EGL_BAD_CONFIG,
            Self::BadContext(_) => egl_consts::EGL_BAD_CONTEXT,
            Self::BadSurface(_) => egl_consts::EGL_BAD_SURFACE,
            Self::BadMatch(_) => egl_consts::EGL_BAD_MATCH,
            Self::BadParameter(_) => egl_consts::EGL_BAD_PARAMETER,
        }
    }
}

/// Opaque handle to an EGL context (`EGLContext`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct EglContextHandle(pub u32);

/// Opaque handle to an EGL surface (`EGLSurface`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct EglSurfaceHandle(pub u32);

/// Requested framebuffer attributes passed to `eglChooseConfig`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EglConfigAttribs {
    pub red_size: u8,
    pub green_size: u8,
    pub blue_size: u8,
    pub alpha_size: u8,
    pub depth_size: u8,
    pub stencil_size: u8,
    pub renderable_type: u32,
    pub surface_type: u32,
}

impl Default for EglConfigAttribs {
    fn default() -> Self {
        Self {
            red_size: 8,
            green_size: 8,
            blue_size: 8,
            alpha_size: 8,
            depth_size: 24,
            stencil_size: 8,
            renderable_type: egl_consts::EGL_OPENGL_ES2_BIT | egl_consts::EGL_OPENGL_ES3_BIT,
            surface_type: egl_consts::EGL_WINDOW_BIT | egl_consts::EGL_PBUFFER_BIT,
        }
    }
}

/// Matched EGL framebuffer configuration (`EGLConfig`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EglConfig {
    pub id: u32,
    pub red_size: u8,
    pub green_size: u8,
    pub blue_size: u8,
    pub alpha_size: u8,
    pub depth_size: u8,
    pub stencil_size: u8,
    pub renderable_type: u32,
    pub surface_type: u32,
}

/// Backing kind of an EGL surface.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EglSurfaceKind {
    Window { native_window: u64 },
    Pbuffer,
}

/// State tracked for each allocated `EGLSurface`.
#[derive(Debug, Clone)]
pub struct EglSurface {
    pub handle: EglSurfaceHandle,
    pub config_id: u32,
    pub kind: EglSurfaceKind,
    pub width: u32,
    pub height: u32,
    pub swap_count: u64,
}

/// Payload produced by `eglSwapBuffers`, ready for presentation to `wgpu` Metal / `IOSurface`.
#[derive(Debug, Clone)]
pub struct SwappedFrame {
    pub surface: EglSurfaceHandle,
    pub frame_number: u64,
    pub width: u32,
    pub height: u32,
    pub draw_calls: Vec<RecordedDrawCall>,
}

struct ContextEntry {
    config_id: u32,
    share_group: Option<EglContextHandle>,
    gles: GlesContext,
    viewport_initialized: bool,
}

/// Pure-Rust EGL 1.5 Display managing configs, surfaces, and [`GlesContext`] instances.
pub struct EglDisplay {
    initialized: bool,
    major_version: i32,
    minor_version: i32,
    configs: Vec<EglConfig>,
    next_handle: u32,
    surfaces: HashMap<EglSurfaceHandle, EglSurface>,
    contexts: HashMap<EglContextHandle, ContextEntry>,
    current_context: Option<EglContextHandle>,
    current_draw_surface: Option<EglSurfaceHandle>,
    current_read_surface: Option<EglSurfaceHandle>,
    last_error: u32,
}

impl std::fmt::Debug for EglDisplay {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EglDisplay")
            .field("initialized", &self.initialized)
            .field("version", &(self.major_version, self.minor_version))
            .field("surface_count", &self.surfaces.len())
            .field("context_count", &self.contexts.len())
            .field("current_context", &self.current_context)
            .field("current_draw_surface", &self.current_draw_surface)
            .finish()
    }
}

impl Default for EglDisplay {
    fn default() -> Self {
        Self::new()
    }
}

impl EglDisplay {
    pub fn new() -> Self {
        Self {
            initialized: false,
            major_version: 1,
            minor_version: 5,
            configs: Vec::new(),
            next_handle: 1,
            surfaces: HashMap::new(),
            contexts: HashMap::new(),
            current_context: None,
            current_draw_surface: None,
            current_read_surface: None,
            last_error: egl_consts::EGL_SUCCESS,
        }
    }

    pub fn is_initialized(&self) -> bool {
        self.initialized
    }

    pub fn version(&self) -> (i32, i32) {
        (self.major_version, self.minor_version)
    }

    pub fn egl_get_error(&mut self) -> u32 {
        let code = self.last_error;
        self.last_error = egl_consts::EGL_SUCCESS;
        code
    }

    /// Initialize this EGL display (`eglInitialize`), returning `(major, minor)` = `(1, 5)`.
    pub fn egl_initialize(&mut self) -> Result<(i32, i32), EglError> {
        if !self.initialized {
            self.configs = vec![
                EglConfig {
                    id: 1,
                    red_size: 8,
                    green_size: 8,
                    blue_size: 8,
                    alpha_size: 8,
                    depth_size: 24,
                    stencil_size: 8,
                    renderable_type: egl_consts::EGL_OPENGL_ES2_BIT
                        | egl_consts::EGL_OPENGL_ES3_BIT,
                    surface_type: egl_consts::EGL_WINDOW_BIT | egl_consts::EGL_PBUFFER_BIT,
                },
                EglConfig {
                    id: 2,
                    red_size: 8,
                    green_size: 8,
                    blue_size: 8,
                    alpha_size: 0,
                    depth_size: 16,
                    stencil_size: 0,
                    renderable_type: egl_consts::EGL_OPENGL_ES2_BIT
                        | egl_consts::EGL_OPENGL_ES3_BIT,
                    surface_type: egl_consts::EGL_WINDOW_BIT | egl_consts::EGL_PBUFFER_BIT,
                },
            ];
            self.initialized = true;
        }
        self.last_error = egl_consts::EGL_SUCCESS;
        Ok((self.major_version, self.minor_version))
    }

    /// Terminate this EGL display and release all contexts and surfaces (`eglTerminate`).
    pub fn egl_terminate(&mut self) {
        self.surfaces.clear();
        self.contexts.clear();
        self.configs.clear();
        self.current_context = None;
        self.current_draw_surface = None;
        self.current_read_surface = None;
        self.initialized = false;
        self.last_error = egl_consts::EGL_SUCCESS;
    }

    /// Select the best matching [`EglConfig`] (`eglChooseConfig`).
    pub fn egl_choose_config(&mut self, req: &EglConfigAttribs) -> Result<EglConfig, EglError> {
        self.ensure_initialized()?;
        for cfg in &self.configs {
            let color_ok = cfg.red_size >= req.red_size
                && cfg.green_size >= req.green_size
                && cfg.blue_size >= req.blue_size
                && cfg.alpha_size >= req.alpha_size
                && cfg.depth_size >= req.depth_size
                && cfg.stencil_size >= req.stencil_size;
            let render_ok = (cfg.renderable_type & req.renderable_type) == req.renderable_type;
            let surface_ok = (cfg.surface_type & req.surface_type) == req.surface_type;
            if color_ok && render_ok && surface_ok {
                return Ok(*cfg);
            }
        }
        self.fail(EglError::BadConfig(0))
    }

    /// Create an OpenGL ES 2.0 or 3.0 context (`eglCreateContext`).
    pub fn egl_create_context(
        &mut self,
        config: EglConfig,
        client_version: u32,
        share_context: Option<EglContextHandle>,
    ) -> Result<EglContextHandle, EglError> {
        self.ensure_initialized()?;
        self.validate_config(config.id)?;
        if client_version != 2 && client_version != 3 {
            return self.fail(EglError::BadParameter(format!(
                "unsupported GLES client_version {client_version} (expected 2 or 3)"
            )));
        }
        if let Some(shared) = share_context {
            if !self.contexts.contains_key(&shared) {
                return self.fail(EglError::BadContext(shared));
            }
        }

        let handle = EglContextHandle(self.alloc_handle());
        self.contexts.insert(
            handle,
            ContextEntry {
                config_id: config.id,
                share_group: share_context,
                gles: GlesContext::new(client_version),
                viewport_initialized: false,
            },
        );
        Ok(handle)
    }

    /// Create a window surface (`eglCreateWindowSurface`).
    pub fn egl_create_window_surface(
        &mut self,
        config: EglConfig,
        width: u32,
        height: u32,
        native_window: u64,
    ) -> Result<EglSurfaceHandle, EglError> {
        self.ensure_initialized()?;
        self.validate_config(config.id)?;
        if width == 0 || height == 0 {
            return self.fail(EglError::BadParameter(format!(
                "window surface dimensions must be non-zero, got {width}x{height}"
            )));
        }
        let handle = EglSurfaceHandle(self.alloc_handle());
        self.surfaces.insert(
            handle,
            EglSurface {
                handle,
                config_id: config.id,
                kind: EglSurfaceKind::Window { native_window },
                width,
                height,
                swap_count: 0,
            },
        );
        Ok(handle)
    }

    /// Create an offscreen pbuffer surface (`eglCreatePbufferSurface`).
    pub fn egl_create_pbuffer_surface(
        &mut self,
        config: EglConfig,
        width: u32,
        height: u32,
    ) -> Result<EglSurfaceHandle, EglError> {
        self.ensure_initialized()?;
        self.validate_config(config.id)?;
        if width == 0 || height == 0 {
            return self.fail(EglError::BadParameter(format!(
                "pbuffer surface dimensions must be non-zero, got {width}x{height}"
            )));
        }
        let handle = EglSurfaceHandle(self.alloc_handle());
        self.surfaces.insert(
            handle,
            EglSurface {
                handle,
                config_id: config.id,
                kind: EglSurfaceKind::Pbuffer,
                width,
                height,
                swap_count: 0,
            },
        );
        Ok(handle)
    }

    /// Bind a context and draw/read surfaces as current (`eglMakeCurrent`).
    ///
    /// Pass `(None, None, None)` to release the current context.
    pub fn egl_make_current(
        &mut self,
        draw: Option<EglSurfaceHandle>,
        read: Option<EglSurfaceHandle>,
        context: Option<EglContextHandle>,
    ) -> Result<(), EglError> {
        self.ensure_initialized()?;
        match (draw, read, context) {
            (None, None, None) => {
                self.current_draw_surface = None;
                self.current_read_surface = None;
                self.current_context = None;
                Ok(())
            }
            (Some(draw_h), Some(read_h), Some(ctx_h)) => {
                let Some((draw_config_id, draw_width, draw_height)) = self
                    .surfaces
                    .get(&draw_h)
                    .map(|s| (s.config_id, s.width, s.height))
                else {
                    return self.fail(EglError::BadSurface(draw_h));
                };
                let Some(read_config_id) = self.surfaces.get(&read_h).map(|s| s.config_id) else {
                    return self.fail(EglError::BadSurface(read_h));
                };
                let Some(ctx_config_id) = self.contexts.get(&ctx_h).map(|c| c.config_id) else {
                    return self.fail(EglError::BadContext(ctx_h));
                };

                if draw_config_id != ctx_config_id || read_config_id != ctx_config_id {
                    return self.fail(EglError::BadMatch(
                        "surface config does not match context config".into(),
                    ));
                }

                // Per EGL spec, initial makeCurrent sets viewport to the draw surface dimensions.
                if let Some(ctx_entry) = self.contexts.get_mut(&ctx_h) {
                    if !ctx_entry.viewport_initialized {
                        ctx_entry.gles.viewport(0, 0, draw_width, draw_height);
                        ctx_entry.gles.scissor(0, 0, draw_width, draw_height);
                        ctx_entry.viewport_initialized = true;
                    }
                }

                self.current_draw_surface = Some(draw_h);
                self.current_read_surface = Some(read_h);
                self.current_context = Some(ctx_h);
                Ok(())
            }
            _ => self.fail(EglError::BadMatch(
                "eglMakeCurrent requires either all handles Some or all None".into(),
            )),
        }
    }

    /// Present the back buffer of `surface` (`eglSwapBuffers`), draining recorded GLES draw calls.
    pub fn egl_swap_buffers(
        &mut self,
        surface: EglSurfaceHandle,
    ) -> Result<SwappedFrame, EglError> {
        self.ensure_initialized()?;
        if !self.surfaces.contains_key(&surface) {
            return self.fail(EglError::BadSurface(surface));
        }

        let draw_calls = if self.current_draw_surface == Some(surface) {
            if let Some(ctx_h) = self.current_context {
                if let Some(entry) = self.contexts.get_mut(&ctx_h) {
                    entry.gles.take_recorded_draws()
                } else {
                    Vec::new()
                }
            } else {
                Vec::new()
            }
        } else {
            Vec::new()
        };

        let surf = self.surfaces.get_mut(&surface).expect("checked above");
        surf.swap_count += 1;

        Ok(SwappedFrame {
            surface,
            frame_number: surf.swap_count,
            width: surf.width,
            height: surf.height,
            draw_calls,
        })
    }

    pub fn egl_destroy_surface(&mut self, surface: EglSurfaceHandle) -> Result<(), EglError> {
        self.ensure_initialized()?;
        if self.surfaces.remove(&surface).is_none() {
            return self.fail(EglError::BadSurface(surface));
        }
        if self.current_draw_surface == Some(surface) {
            self.current_draw_surface = None;
        }
        if self.current_read_surface == Some(surface) {
            self.current_read_surface = None;
        }
        Ok(())
    }

    pub fn egl_destroy_context(&mut self, context: EglContextHandle) -> Result<(), EglError> {
        self.ensure_initialized()?;
        if self.contexts.remove(&context).is_none() {
            return self.fail(EglError::BadContext(context));
        }
        if self.current_context == Some(context) {
            self.current_context = None;
        }
        Ok(())
    }

    pub fn surface(&self, handle: EglSurfaceHandle) -> Option<&EglSurface> {
        self.surfaces.get(&handle)
    }

    pub fn current_context(&self) -> Option<&GlesContext> {
        self.current_context
            .and_then(|h| self.contexts.get(&h))
            .map(|e| &e.gles)
    }

    pub fn current_context_mut(&mut self) -> Option<&mut GlesContext> {
        self.current_context
            .and_then(|h| self.contexts.get_mut(&h))
            .map(|e| &mut e.gles)
    }

    pub fn context_share_group(&self, handle: EglContextHandle) -> Option<EglContextHandle> {
        self.contexts.get(&handle).and_then(|e| e.share_group)
    }

    fn alloc_handle(&mut self) -> u32 {
        let id = self.next_handle;
        self.next_handle = self.next_handle.wrapping_add(1).max(1);
        id
    }

    fn ensure_initialized(&mut self) -> Result<(), EglError> {
        if !self.initialized {
            return self.fail(EglError::NotInitialized);
        }
        Ok(())
    }

    fn validate_config(&mut self, config_id: u32) -> Result<(), EglError> {
        if self.configs.iter().any(|c| c.id == config_id) {
            Ok(())
        } else {
            self.fail(EglError::BadConfig(config_id))
        }
    }

    fn record_err(&mut self, err: EglError) -> EglError {
        self.last_error = err.egl_code();
        err
    }

    fn fail<T>(&mut self, err: EglError) -> Result<T, EglError> {
        Err(self.record_err(err))
    }
}
