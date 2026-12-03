//! OpenGL ES 2.0 / 3.0 state machine, object tables, and `wgpu` draw-call recorder.

use crate::shader::{compile_glsl_es_to_wgsl, compile_glsl_es_with_hints, CompiledShader, GlslStage};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use zydra_types::{ZydraError, ZydraResult};

/// Standard OpenGL ES 2.0 / 3.0 enum constants.
pub mod gl {
    pub const NO_ERROR: u32 = 0x0000;
    pub const INVALID_ENUM: u32 = 0x0500;
    pub const INVALID_VALUE: u32 = 0x0501;
    pub const INVALID_OPERATION: u32 = 0x0502;
    pub const INVALID_FRAMEBUFFER_OPERATION: u32 = 0x0506;

    // Clear masks
    pub const DEPTH_BUFFER_BIT: u32 = 0x0100;
    pub const STENCIL_BUFFER_BIT: u32 = 0x0400;
    pub const COLOR_BUFFER_BIT: u32 = 0x4000;

    // Primitive draw modes
    pub const POINTS: u32 = 0x0000;
    pub const LINES: u32 = 0x0001;
    pub const LINE_LOOP: u32 = 0x0002;
    pub const LINE_STRIP: u32 = 0x0003;
    pub const TRIANGLES: u32 = 0x0004;
    pub const TRIANGLE_STRIP: u32 = 0x0005;
    pub const TRIANGLE_FAN: u32 = 0x0006;

    // Data types
    pub const BYTE: u32 = 0x1400;
    pub const UNSIGNED_BYTE: u32 = 0x1401;
    pub const SHORT: u32 = 0x1402;
    pub const UNSIGNED_SHORT: u32 = 0x1403;
    pub const INT: u32 = 0x1404;
    pub const UNSIGNED_INT: u32 = 0x1405;
    pub const FLOAT: u32 = 0x1406;

    // Buffer targets & usage
    pub const ARRAY_BUFFER: u32 = 0x8892;
    pub const ELEMENT_ARRAY_BUFFER: u32 = 0x8893;
    pub const UNIFORM_BUFFER: u32 = 0x8A11;
    pub const STATIC_DRAW: u32 = 0x88E4;
    pub const DYNAMIC_DRAW: u32 = 0x88E8;
    pub const STREAM_DRAW: u32 = 0x88E0;

    // Shaders
    pub const FRAGMENT_SHADER: u32 = 0x8B30;
    pub const VERTEX_SHADER: u32 = 0x8B31;
    pub const COMPUTE_SHADER: u32 = 0x91B9;

    // Textures
    pub const TEXTURE_2D: u32 = 0x0DE1;
    pub const TEXTURE_CUBE_MAP: u32 = 0x8513;
    pub const TEXTURE0: u32 = 0x84C0;
    pub const RGBA: u32 = 0x1908;
    pub const RGB: u32 = 0x1907;
    pub const TEXTURE_MIN_FILTER: u32 = 0x2801;
    pub const TEXTURE_MAG_FILTER: u32 = 0x2800;
    pub const TEXTURE_WRAP_S: u32 = 0x2802;
    pub const TEXTURE_WRAP_T: u32 = 0x2803;
    pub const NEAREST: i32 = 0x2600;
    pub const LINEAR: i32 = 0x2601;
    pub const CLAMP_TO_EDGE: i32 = 0x812F;
    pub const REPEAT: i32 = 0x2901;

    // Framebuffers
    pub const FRAMEBUFFER: u32 = 0x8D40;
    pub const COLOR_ATTACHMENT0: u32 = 0x8CE0;
    pub const DEPTH_ATTACHMENT: u32 = 0x8D00;
    pub const FRAMEBUFFER_COMPLETE: u32 = 0x8CD5;
    pub const FRAMEBUFFER_INCOMPLETE_ATTACHMENT: u32 = 0x8CD6;

    // Capabilities & Blend
    pub const BLEND: u32 = 0x0BE2;
    pub const CULL_FACE: u32 = 0x0B44;
    pub const DEPTH_TEST: u32 = 0x0B71;
    pub const SCISSOR_TEST: u32 = 0x0C11;
    pub const SRC_ALPHA: u32 = 0x0302;
    pub const ONE_MINUS_SRC_ALPHA: u32 = 0x0303;
    pub const ONE: u32 = 1;
    pub const ZERO: u32 = 0;
}

/// GPU buffer object stored in [`GlesContext`].
#[derive(Debug, Clone)]
pub struct GlBuffer {
    pub id: u32,
    pub target: u32,
    pub usage: u32,
    pub data: Vec<u8>,
}

/// Shader object storing GLSL ES source and compiled WGSL output.
#[derive(Debug, Clone)]
pub struct GlShader {
    pub id: u32,
    pub stage: GlslStage,
    pub source: String,
    pub compiled: Option<CompiledShader>,
    pub compile_status: bool,
    pub info_log: String,
}

/// Typed GLES uniform value bound to a linked program.
#[derive(Debug, Clone, PartialEq)]
pub enum UniformValue {
    Int(i32),
    Float(f32),
    Vec2([f32; 2]),
    Vec3([f32; 3]),
    Vec4([f32; 4]),
    Mat4([f32; 16]),
}

/// Linked OpenGL ES shader program containing validated Vertex + Fragment WGSL ready for `wgpu`.
#[derive(Debug, Clone)]
pub struct GlProgram {
    pub id: u32,
    pub attached_shaders: Vec<u32>,
    pub link_status: bool,
    pub info_log: String,
    pub vertex_shader: Option<CompiledShader>,
    pub fragment_shader: Option<CompiledShader>,
    pub attrib_locations: BTreeMap<String, u32>,
    pub uniform_locations: BTreeMap<String, i32>,
    pub uniform_values: BTreeMap<i32, UniformValue>,
}

impl GlProgram {
    pub fn vertex_wgsl(&self) -> Option<&str> {
        self.vertex_shader.as_ref().map(|s| s.wgsl.as_str())
    }

    pub fn fragment_wgsl(&self) -> Option<&str> {
        self.fragment_shader.as_ref().map(|s| s.wgsl.as_str())
    }
}

/// Texture object in the GLES state table.
#[derive(Debug, Clone)]
pub struct GlTexture {
    pub id: u32,
    pub target: u32,
    pub width: u32,
    pub height: u32,
    pub internal_format: u32,
    pub pixels: Vec<u8>,
    pub parameters: BTreeMap<u32, i32>,
}

/// Framebuffer object (FBO) supporting offscreen render targets.
#[derive(Debug, Clone)]
pub struct GlFramebuffer {
    pub id: u32,
    pub color_attachment0: Option<u32>,
    pub depth_attachment: Option<u32>,
}

/// Per-attribute vertex buffer binding state (`glVertexAttribPointer`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VertexAttribState {
    pub index: u32,
    pub enabled: bool,
    pub size: i32,
    pub data_type: u32,
    pub normalized: bool,
    pub stride: i32,
    pub offset: usize,
    pub array_buffer_id: u32,
}

/// Vertex Array Object (VAO) encapsulating attribute pointers and element buffer binding.
#[derive(Debug, Clone, Default)]
pub struct GlVertexArray {
    pub id: u32,
    pub attributes: BTreeMap<u32, VertexAttribState>,
    pub element_array_buffer: u32,
}

/// Viewport / scissor rectangle in framebuffer coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GlViewport {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

/// Recorded GLES command ready for dispatch onto a `wgpu` Metal render pass.
#[derive(Debug, Clone, PartialEq)]
pub enum RecordedDrawCall {
    Clear {
        mask: u32,
        color: [f32; 4],
        depth: f32,
        framebuffer: u32,
        viewport: GlViewport,
    },
    DrawArrays {
        mode: u32,
        first: i32,
        count: i32,
        program: u32,
        framebuffer: u32,
        viewport: GlViewport,
        vao: u32,
        enabled_attributes: Vec<VertexAttribState>,
        blend_enabled: bool,
        depth_test_enabled: bool,
    },
    DrawElements {
        mode: u32,
        count: i32,
        index_type: u32,
        offset: usize,
        program: u32,
        framebuffer: u32,
        element_buffer: u32,
        viewport: GlViewport,
        vao: u32,
        enabled_attributes: Vec<VertexAttribState>,
        blend_enabled: bool,
        depth_test_enabled: bool,
    },
}

/// Pure-Rust OpenGL ES 2.0 / 3.0 context state machine.
#[derive(Debug)]
pub struct GlesContext {
    pub client_version: u32,
    next_id: u32,
    last_error: u32,

    // Object tables
    pub buffers: HashMap<u32, GlBuffer>,
    pub shaders: HashMap<u32, GlShader>,
    pub programs: HashMap<u32, GlProgram>,
    pub textures: HashMap<u32, GlTexture>,
    pub framebuffers: HashMap<u32, GlFramebuffer>,
    pub vaos: HashMap<u32, GlVertexArray>,

    // Current bindings
    pub bound_array_buffer: u32,
    pub bound_uniform_buffer: u32,
    pub bound_program: u32,
    pub bound_framebuffer: u32,
    pub bound_vao: u32,
    pub active_texture_unit: u32,
    pub bound_textures_2d: BTreeMap<u32, u32>,

    // Pipeline & rasterizer state
    pub viewport: GlViewport,
    pub scissor: GlViewport,
    pub clear_color: [f32; 4],
    pub clear_depth: f32,
    pub enabled_caps: BTreeSet<u32>,
    pub blend_src: u32,
    pub blend_dst: u32,

    // Recorded draw stream ready to submit to `wgpu` Metal
    recorded_draws: Vec<RecordedDrawCall>,
}

impl Default for GlesContext {
    fn default() -> Self {
        Self::new(3)
    }
}

impl GlesContext {
    pub fn new(client_version: u32) -> Self {
        let mut vaos = HashMap::new();
        // Default VAO 0 (GLES 2.0 compatibility)
        vaos.insert(0, GlVertexArray::default());

        Self {
            client_version,
            next_id: 1,
            last_error: gl::NO_ERROR,
            buffers: HashMap::new(),
            shaders: HashMap::new(),
            programs: HashMap::new(),
            textures: HashMap::new(),
            framebuffers: HashMap::new(),
            vaos,
            bound_array_buffer: 0,
            bound_uniform_buffer: 0,
            bound_program: 0,
            bound_framebuffer: 0,
            bound_vao: 0,
            active_texture_unit: 0,
            bound_textures_2d: BTreeMap::new(),
            viewport: GlViewport {
                x: 0,
                y: 0,
                width: 0,
                height: 0,
            },
            scissor: GlViewport {
                x: 0,
                y: 0,
                width: 0,
                height: 0,
            },
            clear_color: [0.0, 0.0, 0.0, 0.0],
            clear_depth: 1.0,
            enabled_caps: BTreeSet::new(),
            blend_src: gl::ONE,
            blend_dst: gl::ZERO,
            recorded_draws: Vec::new(),
        }
    }

    fn alloc_id(&mut self) -> u32 {
        let id = self.next_id;
        self.next_id = self.next_id.wrapping_add(1).max(1);
        id
    }

    /// Return and clear the current GLES error flag (`glGetError`).
    pub fn get_error(&mut self) -> u32 {
        let err = self.last_error;
        self.last_error = gl::NO_ERROR;
        err
    }

    fn set_error(&mut self, err: u32) {
        if self.last_error == gl::NO_ERROR {
            self.last_error = err;
        }
    }

    // -------------------------------------------------------------------------
    // Buffers
    // -------------------------------------------------------------------------

    pub fn gen_buffers(&mut self, count: usize) -> Vec<u32> {
        let mut ids = Vec::with_capacity(count);
        for _ in 0..count {
            let id = self.alloc_id();
            self.buffers.insert(
                id,
                GlBuffer {
                    id,
                    target: 0,
                    usage: gl::STATIC_DRAW,
                    data: Vec::new(),
                },
            );
            ids.push(id);
        }
        ids
    }

    pub fn delete_buffers(&mut self, ids: &[u32]) {
        for &id in ids {
            self.buffers.remove(&id);
            if self.bound_array_buffer == id {
                self.bound_array_buffer = 0;
            }
            if self.bound_uniform_buffer == id {
                self.bound_uniform_buffer = 0;
            }
            if let Some(vao) = self.vaos.get_mut(&self.bound_vao) {
                if vao.element_array_buffer == id {
                    vao.element_array_buffer = 0;
                }
            }
        }
    }

    pub fn bind_buffer(&mut self, target: u32, buffer: u32) -> ZydraResult<()> {
        if buffer != 0 && !self.buffers.contains_key(&buffer) {
            self.buffers.insert(
                buffer,
                GlBuffer {
                    id: buffer,
                    target,
                    usage: gl::STATIC_DRAW,
                    data: Vec::new(),
                },
            );
        }
        match target {
            gl::ARRAY_BUFFER => self.bound_array_buffer = buffer,
            gl::ELEMENT_ARRAY_BUFFER => {
                if let Some(vao) = self.vaos.get_mut(&self.bound_vao) {
                    vao.element_array_buffer = buffer;
                }
            }
            gl::UNIFORM_BUFFER => self.bound_uniform_buffer = buffer,
            _ => {
                self.set_error(gl::INVALID_ENUM);
                return Err(ZydraError::Usage(format!(
                    "unsupported GL buffer target 0x{target:x}"
                )));
            }
        }
        if let Some(buf) = self.buffers.get_mut(&buffer) {
            buf.target = target;
        }
        Ok(())
    }

    pub fn buffer_data(&mut self, target: u32, data: &[u8], usage: u32) -> ZydraResult<()> {
        let id = self.current_buffer_for_target(target)?;
        if id == 0 {
            self.set_error(gl::INVALID_OPERATION);
            return Err(ZydraError::Runtime(format!(
                "no buffer bound to target 0x{target:x}"
            )));
        }
        let buf = self
            .buffers
            .get_mut(&id)
            .ok_or_else(|| ZydraError::NotFound(format!("GL buffer {id}")))?;
        buf.target = target;
        buf.usage = usage;
        buf.data.clear();
        buf.data.extend_from_slice(data);
        Ok(())
    }

    pub fn buffer_sub_data(&mut self, target: u32, offset: usize, data: &[u8]) -> ZydraResult<()> {
        let id = self.current_buffer_for_target(target)?;
        if id == 0 {
            self.set_error(gl::INVALID_OPERATION);
            return Err(ZydraError::Runtime(format!(
                "no buffer bound to target 0x{target:x}"
            )));
        }
        let end = offset
            .checked_add(data.len())
            .ok_or_else(|| ZydraError::Usage("buffer_sub_data overflow".into()))?;
        let current_len = self
            .buffers
            .get(&id)
            .ok_or_else(|| ZydraError::NotFound(format!("GL buffer {id}")))?
            .data
            .len();
        if end > current_len {
            self.set_error(gl::INVALID_VALUE);
            return Err(ZydraError::Usage(format!(
                "buffer_sub_data range {offset}..{end} exceeds buffer size {current_len}"
            )));
        }
        let buf = self
            .buffers
            .get_mut(&id)
            .ok_or_else(|| ZydraError::NotFound(format!("GL buffer {id}")))?;
        buf.data[offset..end].copy_from_slice(data);
        Ok(())
    }

    fn current_buffer_for_target(&mut self, target: u32) -> ZydraResult<u32> {
        match target {
            gl::ARRAY_BUFFER => Ok(self.bound_array_buffer),
            gl::ELEMENT_ARRAY_BUFFER => Ok(self
                .vaos
                .get(&self.bound_vao)
                .map(|v| v.element_array_buffer)
                .unwrap_or(0)),
            gl::UNIFORM_BUFFER => Ok(self.bound_uniform_buffer),
            _ => {
                self.set_error(gl::INVALID_ENUM);
                Err(ZydraError::Usage(format!(
                    "unsupported GL buffer target 0x{target:x}"
                )))
            }
        }
    }

    // -------------------------------------------------------------------------
    // Shaders & Programs (real GLSL ES -> WGSL via `naga`)
    // -------------------------------------------------------------------------

    pub fn create_shader(&mut self, shader_type: u32) -> ZydraResult<u32> {
        let stage = match shader_type {
            gl::VERTEX_SHADER => GlslStage::Vertex,
            gl::FRAGMENT_SHADER => GlslStage::Fragment,
            gl::COMPUTE_SHADER => GlslStage::Compute,
            _ => {
                self.set_error(gl::INVALID_ENUM);
                return Err(ZydraError::Usage(format!(
                    "unsupported GL shader type 0x{shader_type:x}"
                )));
            }
        };
        let id = self.alloc_id();
        self.shaders.insert(
            id,
            GlShader {
                id,
                stage,
                source: String::new(),
                compiled: None,
                compile_status: false,
                info_log: String::new(),
            },
        );
        Ok(id)
    }

    pub fn shader_source(&mut self, shader_id: u32, source: impl Into<String>) -> ZydraResult<()> {
        let shader = self
            .shaders
            .get_mut(&shader_id)
            .ok_or_else(|| ZydraError::NotFound(format!("GL shader {shader_id}")))?;
        shader.source = source.into();
        shader.compiled = None;
        shader.compile_status = false;
        shader.info_log.clear();
        Ok(())
    }

    /// Compile the attached GLSL ES source to validated WGSL via `naga`.
    pub fn compile_shader(&mut self, shader_id: u32) -> ZydraResult<()> {
        let shader = self
            .shaders
            .get_mut(&shader_id)
            .ok_or_else(|| ZydraError::NotFound(format!("GL shader {shader_id}")))?;
        match compile_glsl_es_to_wgsl(shader.stage, &shader.source) {
            Ok(compiled) => {
                shader.compiled = Some(compiled);
                shader.compile_status = true;
                shader.info_log.clear();
                Ok(())
            }
            Err(err) => {
                shader.compiled = None;
                shader.compile_status = false;
                shader.info_log = err.to_string();
                Err(err)
            }
        }
    }

    pub fn get_shader_compile_status(&self, shader_id: u32) -> bool {
        self.shaders
            .get(&shader_id)
            .map(|s| s.compile_status)
            .unwrap_or(false)
    }

    pub fn get_shader_info_log(&self, shader_id: u32) -> &str {
        self.shaders
            .get(&shader_id)
            .map(|s| s.info_log.as_str())
            .unwrap_or("")
    }

    pub fn get_shader_wgsl(&self, shader_id: u32) -> Option<&str> {
        self.shaders
            .get(&shader_id)
            .and_then(|s| s.compiled.as_ref())
            .map(|c| c.wgsl.as_str())
    }

    pub fn delete_shader(&mut self, shader_id: u32) {
        self.shaders.remove(&shader_id);
    }

    pub fn create_program(&mut self) -> u32 {
        let id = self.alloc_id();
        self.programs.insert(
            id,
            GlProgram {
                id,
                attached_shaders: Vec::new(),
                link_status: false,
                info_log: String::new(),
                vertex_shader: None,
                fragment_shader: None,
                attrib_locations: BTreeMap::new(),
                uniform_locations: BTreeMap::new(),
                uniform_values: BTreeMap::new(),
            },
        );
        id
    }

    pub fn attach_shader(&mut self, program_id: u32, shader_id: u32) -> ZydraResult<()> {
        if !self.shaders.contains_key(&shader_id) {
            self.set_error(gl::INVALID_VALUE);
            return Err(ZydraError::NotFound(format!("GL shader {shader_id}")));
        }
        let program = self
            .programs
            .get_mut(&program_id)
            .ok_or_else(|| ZydraError::NotFound(format!("GL program {program_id}")))?;
        if !program.attached_shaders.contains(&shader_id) {
            program.attached_shaders.push(shader_id);
        }
        Ok(())
    }

    pub fn detach_shader(&mut self, program_id: u32, shader_id: u32) {
        if let Some(program) = self.programs.get_mut(&program_id) {
            program.attached_shaders.retain(|&id| id != shader_id);
        }
    }

    /// Link attached vertex & fragment shaders, matching varying locations between stages
    /// and producing a validated WGSL shader pair ready for `wgpu` Metal.
    pub fn link_program(&mut self, program_id: u32) -> ZydraResult<()> {
        let attached = self
            .programs
            .get(&program_id)
            .ok_or_else(|| ZydraError::NotFound(format!("GL program {program_id}")))?
            .attached_shaders
            .clone();

        let mut vert_shader: Option<GlShader> = None;
        let mut frag_shader: Option<GlShader> = None;
        for sid in attached {
            if let Some(s) = self.shaders.get(&sid) {
                match s.stage {
                    GlslStage::Vertex => vert_shader = Some(s.clone()),
                    GlslStage::Fragment => frag_shader = Some(s.clone()),
                    GlslStage::Compute => {}
                }
            }
        }

        let (Some(vs), Some(fs)) = (vert_shader, frag_shader) else {
            if let Some(p) = self.programs.get_mut(&program_id) {
                p.link_status = false;
                p.info_log = "program requires both a vertex and a fragment shader".into();
            }
            return Err(ZydraError::Runtime(
                "glLinkProgram requires both vertex and fragment shaders".into(),
            ));
        };

        let compiled_vs = match vs.compiled {
            Some(c) => c,
            None => compile_glsl_es_to_wgsl(GlslStage::Vertex, &vs.source)?,
        };

        // Pass vertex output varying locations as hints to fragment shader inputs so
        // inter-stage `@location(N)` bindings match across vertex -> fragment in WGSL.
        let mut varying_hints: HashMap<String, u32> = HashMap::new();
        for out_var in &compiled_vs.reflection.outputs {
            varying_hints.insert(out_var.name.clone(), out_var.location);
        }
        let compiled_fs =
            compile_glsl_es_with_hints(GlslStage::Fragment, &fs.source, Some(&varying_hints))?;

        let mut attrib_locations = BTreeMap::new();
        for inp in &compiled_vs.reflection.inputs {
            attrib_locations.insert(inp.name.clone(), inp.location);
        }

        let mut uniform_locations = BTreeMap::new();
        let mut next_u_loc = 0i32;
        for u_name in compiled_vs
            .reflection
            .default_uniform_names
            .iter()
            .chain(compiled_fs.reflection.default_uniform_names.iter())
            .chain(compiled_vs.reflection.sampler_names.iter())
            .chain(compiled_fs.reflection.sampler_names.iter())
        {
            if !uniform_locations.contains_key(u_name) {
                uniform_locations.insert(u_name.clone(), next_u_loc);
                next_u_loc += 1;
            }
        }
        for res in compiled_vs
            .reflection
            .resources
            .iter()
            .chain(compiled_fs.reflection.resources.iter())
        {
            if !uniform_locations.contains_key(&res.name) {
                uniform_locations.insert(res.name.clone(), next_u_loc);
                next_u_loc += 1;
            }
        }

        let program = self
            .programs
            .get_mut(&program_id)
            .ok_or_else(|| ZydraError::NotFound(format!("GL program {program_id}")))?;
        program.vertex_shader = Some(compiled_vs);
        program.fragment_shader = Some(compiled_fs);
        program.attrib_locations = attrib_locations;
        program.uniform_locations = uniform_locations;
        program.link_status = true;
        program.info_log.clear();
        Ok(())
    }

    pub fn use_program(&mut self, program_id: u32) -> ZydraResult<()> {
        if program_id != 0 {
            let prog = self
                .programs
                .get(&program_id)
                .ok_or_else(|| ZydraError::NotFound(format!("GL program {program_id}")))?;
            if !prog.link_status {
                self.set_error(gl::INVALID_OPERATION);
                return Err(ZydraError::Runtime(format!(
                    "GL program {program_id} is not linked"
                )));
            }
        }
        self.bound_program = program_id;
        Ok(())
    }

    pub fn delete_program(&mut self, program_id: u32) {
        self.programs.remove(&program_id);
        if self.bound_program == program_id {
            self.bound_program = 0;
        }
    }

    pub fn get_program_link_status(&self, program_id: u32) -> bool {
        self.programs
            .get(&program_id)
            .map(|p| p.link_status)
            .unwrap_or(false)
    }

    pub fn get_attrib_location(&self, program_id: u32, name: &str) -> i32 {
        self.programs
            .get(&program_id)
            .and_then(|p| p.attrib_locations.get(name))
            .map(|&loc| loc as i32)
            .unwrap_or(-1)
    }

    pub fn get_uniform_location(&self, program_id: u32, name: &str) -> i32 {
        self.programs
            .get(&program_id)
            .and_then(|p| p.uniform_locations.get(name))
            .copied()
            .unwrap_or(-1)
    }

    pub fn set_uniform(&mut self, location: i32, value: UniformValue) -> ZydraResult<()> {
        if location < 0 {
            return Ok(());
        }
        if self.bound_program == 0 {
            self.set_error(gl::INVALID_OPERATION);
            return Err(ZydraError::Runtime("no active GL program for uniform update".into()));
        }
        if let Some(prog) = self.programs.get_mut(&self.bound_program) {
            prog.uniform_values.insert(location, value);
        }
        Ok(())
    }

    pub fn uniform_1i(&mut self, location: i32, v0: i32) -> ZydraResult<()> {
        self.set_uniform(location, UniformValue::Int(v0))
    }

    pub fn uniform_1f(&mut self, location: i32, v0: f32) -> ZydraResult<()> {
        self.set_uniform(location, UniformValue::Float(v0))
    }

    pub fn uniform_2f(&mut self, location: i32, v0: f32, v1: f32) -> ZydraResult<()> {
        self.set_uniform(location, UniformValue::Vec2([v0, v1]))
    }

    pub fn uniform_3f(&mut self, location: i32, v0: f32, v1: f32, v2: f32) -> ZydraResult<()> {
        self.set_uniform(location, UniformValue::Vec3([v0, v1, v2]))
    }

    pub fn uniform_4f(
        &mut self,
        location: i32,
        v0: f32,
        v1: f32,
        v2: f32,
        v3: f32,
    ) -> ZydraResult<()> {
        self.set_uniform(location, UniformValue::Vec4([v0, v1, v2, v3]))
    }

    pub fn uniform_matrix_4fv(&mut self, location: i32, matrix: [f32; 16]) -> ZydraResult<()> {
        self.set_uniform(location, UniformValue::Mat4(matrix))
    }

    /// Create native `wgpu::ShaderModule`s from a linked GLES program's compiled WGSL,
    /// ready for Metal render pipeline construction.
    pub fn create_wgpu_shader_modules(
        &self,
        device: &wgpu::Device,
        program_id: u32,
    ) -> ZydraResult<(wgpu::ShaderModule, wgpu::ShaderModule)> {
        let prog = self
            .programs
            .get(&program_id)
            .ok_or_else(|| ZydraError::NotFound(format!("GL program {program_id}")))?;
        let vs_wgsl = prog
            .vertex_wgsl()
            .ok_or_else(|| ZydraError::Runtime("program missing compiled vertex WGSL".into()))?;
        let fs_wgsl = prog
            .fragment_wgsl()
            .ok_or_else(|| ZydraError::Runtime("program missing compiled fragment WGSL".into()))?;

        let vs_mod = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("zydra-gles-vs"),
            source: wgpu::ShaderSource::Wgsl(vs_wgsl.into()),
        });
        let fs_mod = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("zydra-gles-fs"),
            source: wgpu::ShaderSource::Wgsl(fs_wgsl.into()),
        });
        Ok((vs_mod, fs_mod))
    }

    // -------------------------------------------------------------------------
    // Textures & Framebuffers
    // -------------------------------------------------------------------------

    pub fn gen_textures(&mut self, count: usize) -> Vec<u32> {
        let mut ids = Vec::with_capacity(count);
        for _ in 0..count {
            let id = self.alloc_id();
            self.textures.insert(
                id,
                GlTexture {
                    id,
                    target: gl::TEXTURE_2D,
                    width: 0,
                    height: 0,
                    internal_format: gl::RGBA,
                    pixels: Vec::new(),
                    parameters: BTreeMap::new(),
                },
            );
            ids.push(id);
        }
        ids
    }

    pub fn delete_textures(&mut self, ids: &[u32]) {
        for &id in ids {
            self.textures.remove(&id);
            self.bound_textures_2d.retain(|_, v| *v != id);
        }
    }

    pub fn active_texture(&mut self, unit_enum: u32) {
        self.active_texture_unit = unit_enum.saturating_sub(gl::TEXTURE0);
    }

    pub fn bind_texture(&mut self, target: u32, texture_id: u32) -> ZydraResult<()> {
        if target != gl::TEXTURE_2D && target != gl::TEXTURE_CUBE_MAP {
            self.set_error(gl::INVALID_ENUM);
            return Err(ZydraError::Usage(format!(
                "unsupported GL texture target 0x{target:x}"
            )));
        }
        if texture_id != 0 {
            self.textures.entry(texture_id).or_insert_with(|| GlTexture {
                id: texture_id,
                target,
                width: 0,
                height: 0,
                internal_format: gl::RGBA,
                pixels: Vec::new(),
                parameters: BTreeMap::new(),
            });
        }
        self.bound_textures_2d
            .insert(self.active_texture_unit, texture_id);
        Ok(())
    }

    pub fn tex_image_2d(
        &mut self,
        target: u32,
        internal_format: u32,
        width: u32,
        height: u32,
        pixels: Option<&[u8]>,
    ) -> ZydraResult<()> {
        let tex_id = *self
            .bound_textures_2d
            .get(&self.active_texture_unit)
            .unwrap_or(&0);
        if tex_id == 0 {
            self.set_error(gl::INVALID_OPERATION);
            return Err(ZydraError::Runtime("no texture bound".into()));
        }
        let tex = self
            .textures
            .get_mut(&tex_id)
            .ok_or_else(|| ZydraError::NotFound(format!("GL texture {tex_id}")))?;
        tex.target = target;
        tex.internal_format = internal_format;
        tex.width = width;
        tex.height = height;
        let bpp = if internal_format == gl::RGB { 3 } else { 4 };
        let byte_len = (width as usize) * (height as usize) * bpp;
        tex.pixels = match pixels {
            Some(data) => data.to_vec(),
            None => vec![0u8; byte_len],
        };
        Ok(())
    }

    pub fn tex_parameter_i(&mut self, pname: u32, param: i32) {
        let tex_id = *self
            .bound_textures_2d
            .get(&self.active_texture_unit)
            .unwrap_or(&0);
        if let Some(tex) = self.textures.get_mut(&tex_id) {
            tex.parameters.insert(pname, param);
        }
    }

    pub fn gen_framebuffers(&mut self, count: usize) -> Vec<u32> {
        let mut ids = Vec::with_capacity(count);
        for _ in 0..count {
            let id = self.alloc_id();
            self.framebuffers.insert(
                id,
                GlFramebuffer {
                    id,
                    color_attachment0: None,
                    depth_attachment: None,
                },
            );
            ids.push(id);
        }
        ids
    }

    pub fn delete_framebuffers(&mut self, ids: &[u32]) {
        for &id in ids {
            self.framebuffers.remove(&id);
            if self.bound_framebuffer == id {
                self.bound_framebuffer = 0;
            }
        }
    }

    pub fn bind_framebuffer(&mut self, target: u32, framebuffer_id: u32) -> ZydraResult<()> {
        if target != gl::FRAMEBUFFER {
            self.set_error(gl::INVALID_ENUM);
            return Err(ZydraError::Usage(format!(
                "unsupported GL framebuffer target 0x{target:x}"
            )));
        }
        self.bound_framebuffer = framebuffer_id;
        Ok(())
    }

    pub fn framebuffer_texture_2d(
        &mut self,
        attachment: u32,
        texture_id: u32,
    ) -> ZydraResult<()> {
        if self.bound_framebuffer == 0 {
            self.set_error(gl::INVALID_OPERATION);
            return Err(ZydraError::Runtime(
                "cannot attach texture to default framebuffer 0".into(),
            ));
        }
        let fb = self
            .framebuffers
            .get_mut(&self.bound_framebuffer)
            .ok_or_else(|| ZydraError::NotFound(format!("GL framebuffer {}", self.bound_framebuffer)))?;
        match attachment {
            gl::COLOR_ATTACHMENT0 => fb.color_attachment0 = (texture_id != 0).then_some(texture_id),
            gl::DEPTH_ATTACHMENT => fb.depth_attachment = (texture_id != 0).then_some(texture_id),
            _ => {
                self.set_error(gl::INVALID_ENUM);
                return Err(ZydraError::Usage(format!(
                    "unsupported framebuffer attachment 0x{attachment:x}"
                )));
            }
        }
        Ok(())
    }

    pub fn check_framebuffer_status(&self) -> u32 {
        if self.bound_framebuffer == 0 {
            return gl::FRAMEBUFFER_COMPLETE;
        }
        match self.framebuffers.get(&self.bound_framebuffer) {
            Some(fb) => {
                if let Some(tex_id) = fb.color_attachment0 {
                    if let Some(tex) = self.textures.get(&tex_id) {
                        if tex.width > 0 && tex.height > 0 {
                            return gl::FRAMEBUFFER_COMPLETE;
                        }
                    }
                }
                gl::FRAMEBUFFER_INCOMPLETE_ATTACHMENT
            }
            None => gl::FRAMEBUFFER_INCOMPLETE_ATTACHMENT,
        }
    }

    // -------------------------------------------------------------------------
    // Vertex Arrays & Attributes
    // -------------------------------------------------------------------------

    pub fn gen_vertex_arrays(&mut self, count: usize) -> Vec<u32> {
        let mut ids = Vec::with_capacity(count);
        for _ in 0..count {
            let id = self.alloc_id();
            self.vaos.insert(
                id,
                GlVertexArray {
                    id,
                    attributes: BTreeMap::new(),
                    element_array_buffer: 0,
                },
            );
            ids.push(id);
        }
        ids
    }

    pub fn delete_vertex_arrays(&mut self, ids: &[u32]) {
        for &id in ids {
            if id != 0 {
                self.vaos.remove(&id);
                if self.bound_vao == id {
                    self.bound_vao = 0;
                }
            }
        }
    }

    pub fn bind_vertex_array(&mut self, vao_id: u32) -> ZydraResult<()> {
        if !self.vaos.contains_key(&vao_id) {
            self.set_error(gl::INVALID_OPERATION);
            return Err(ZydraError::NotFound(format!("GL VAO {vao_id}")));
        }
        self.bound_vao = vao_id;
        Ok(())
    }

    pub fn enable_vertex_attrib_array(&mut self, index: u32) {
        if let Some(vao) = self.vaos.get_mut(&self.bound_vao) {
            let entry = vao.attributes.entry(index).or_insert(VertexAttribState {
                index,
                enabled: true,
                size: 4,
                data_type: gl::FLOAT,
                normalized: false,
                stride: 0,
                offset: 0,
                array_buffer_id: self.bound_array_buffer,
            });
            entry.enabled = true;
        }
    }

    pub fn disable_vertex_attrib_array(&mut self, index: u32) {
        if let Some(vao) = self.vaos.get_mut(&self.bound_vao) {
            if let Some(attr) = vao.attributes.get_mut(&index) {
                attr.enabled = false;
            }
        }
    }

    pub fn vertex_attrib_pointer(
        &mut self,
        index: u32,
        size: i32,
        data_type: u32,
        normalized: bool,
        stride: i32,
        offset: usize,
    ) {
        if let Some(vao) = self.vaos.get_mut(&self.bound_vao) {
            let enabled = vao.attributes.get(&index).map(|a| a.enabled).unwrap_or(false);
            vao.attributes.insert(
                index,
                VertexAttribState {
                    index,
                    enabled,
                    size,
                    data_type,
                    normalized,
                    stride,
                    offset,
                    array_buffer_id: self.bound_array_buffer,
                },
            );
        }
    }

    // -------------------------------------------------------------------------
    // Pipeline State & Draw Recording
    // -------------------------------------------------------------------------

    pub fn viewport(&mut self, x: i32, y: i32, width: u32, height: u32) {
        self.viewport = GlViewport {
            x,
            y,
            width,
            height,
        };
    }

    pub fn scissor(&mut self, x: i32, y: i32, width: u32, height: u32) {
        self.scissor = GlViewport {
            x,
            y,
            width,
            height,
        };
    }

    pub fn clear_color(&mut self, r: f32, g: f32, b: f32, a: f32) {
        self.clear_color = [r, g, b, a];
    }

    pub fn clear_depth(&mut self, depth: f32) {
        self.clear_depth = depth.clamp(0.0, 1.0);
    }

    pub fn enable(&mut self, cap: u32) {
        self.enabled_caps.insert(cap);
    }

    pub fn disable(&mut self, cap: u32) {
        self.enabled_caps.remove(&cap);
    }

    pub fn is_enabled(&self, cap: u32) -> bool {
        self.enabled_caps.contains(&cap)
    }

    pub fn blend_func(&mut self, src: u32, dst: u32) {
        self.blend_src = src;
        self.blend_dst = dst;
    }

    pub fn clear(&mut self, mask: u32) {
        self.recorded_draws.push(RecordedDrawCall::Clear {
            mask,
            color: self.clear_color,
            depth: self.clear_depth,
            framebuffer: self.bound_framebuffer,
            viewport: self.viewport,
        });
    }

    pub fn draw_arrays(&mut self, mode: u32, first: i32, count: i32) -> ZydraResult<()> {
        if count < 0 || first < 0 {
            self.set_error(gl::INVALID_VALUE);
            return Err(ZydraError::Usage("negative draw_arrays range".into()));
        }
        if self.bound_program == 0 {
            self.set_error(gl::INVALID_OPERATION);
            return Err(ZydraError::Runtime("draw_arrays called with no active program".into()));
        }
        let enabled_attributes = self.snapshot_enabled_attributes();
        self.recorded_draws.push(RecordedDrawCall::DrawArrays {
            mode,
            first,
            count,
            program: self.bound_program,
            framebuffer: self.bound_framebuffer,
            viewport: self.viewport,
            vao: self.bound_vao,
            enabled_attributes,
            blend_enabled: self.is_enabled(gl::BLEND),
            depth_test_enabled: self.is_enabled(gl::DEPTH_TEST),
        });
        Ok(())
    }

    pub fn draw_elements(
        &mut self,
        mode: u32,
        count: i32,
        index_type: u32,
        offset: usize,
    ) -> ZydraResult<()> {
        if count < 0 {
            self.set_error(gl::INVALID_VALUE);
            return Err(ZydraError::Usage("negative draw_elements count".into()));
        }
        if self.bound_program == 0 {
            self.set_error(gl::INVALID_OPERATION);
            return Err(ZydraError::Runtime(
                "draw_elements called with no active program".into(),
            ));
        }
        let element_buffer = self
            .vaos
            .get(&self.bound_vao)
            .map(|v| v.element_array_buffer)
            .unwrap_or(0);
        let enabled_attributes = self.snapshot_enabled_attributes();
        self.recorded_draws.push(RecordedDrawCall::DrawElements {
            mode,
            count,
            index_type,
            offset,
            program: self.bound_program,
            framebuffer: self.bound_framebuffer,
            element_buffer,
            viewport: self.viewport,
            vao: self.bound_vao,
            enabled_attributes,
            blend_enabled: self.is_enabled(gl::BLEND),
            depth_test_enabled: self.is_enabled(gl::DEPTH_TEST),
        });
        Ok(())
    }

    pub fn recorded_draws(&self) -> &[RecordedDrawCall] {
        &self.recorded_draws
    }

    /// Drain all recorded GLES draw calls (typically invoked by `eglSwapBuffers`).
    pub fn take_recorded_draws(&mut self) -> Vec<RecordedDrawCall> {
        std::mem::take(&mut self.recorded_draws)
    }

    fn snapshot_enabled_attributes(&self) -> Vec<VertexAttribState> {
        self.vaos
            .get(&self.bound_vao)
            .map(|vao| {
                vao.attributes
                    .values()
                    .copied()
                    .filter(|a| a.enabled)
                    .collect()
            })
            .unwrap_or_default()
    }
}
