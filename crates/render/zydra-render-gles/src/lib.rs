//! Pure-Rust OpenGL ES 2.0/3.0 & EGL 1.5 translation layer (`zydra-render-gles`) for Zydra.
//!
//! Translates Android OpenGL ES shaders and draw calls into validated WGSL and
//! `wgpu`-ready render commands targeting macOS Metal:
//! - [`shader`]: Real GLSL ES (100 / 300 es / 310 es) -> WGSL compiler powered by `naga`.
//! - [`egl`]: Full EGL 1.5 display, config, window/pbuffer surface, and context lifecycle.
//! - [`gles`]: OpenGL ES 2.0/3.0 object tables (buffers, shaders, programs, textures,
//!   framebuffers, VAOs), state machine, and draw-call recorder.

pub mod egl;
pub mod gles;
pub mod shader;

pub use egl::{
    egl_consts, EglConfig, EglConfigAttribs, EglContextHandle, EglDisplay, EglError, EglSurface,
    EglSurfaceHandle, EglSurfaceKind, SwappedFrame,
};
pub use gles::{
    gl, GlBuffer, GlFramebuffer, GlProgram, GlShader, GlTexture, GlVertexArray, GlViewport,
    GlesContext, RecordedDrawCall, UniformValue, VertexAttribState,
};
pub use shader::{
    compile_glsl_es_to_wgsl, compile_glsl_es_with_hints, preprocess_glsl_es, CompiledShader,
    GlslProfile, GlslStage, NormalizedGlsl, ShaderIoVar, ShaderReflection, ShaderResourceBinding,
};

#[cfg(test)]
mod tests {
    use super::*;

    const VERTEX_SHADER_ES300: &str = r#"#version 300 es
precision highp float;

layout(location = 0) in vec3 aPos;
layout(location = 1) in vec2 aUv;

uniform mat4 uMvp;
out vec2 vUv;

void main() {
    vUv = aUv;
    gl_Position = uMvp * vec4(aPos, 1.0);
}
"#;

    const FRAGMENT_SHADER_ES300: &str = r#"#version 300 es
precision mediump float;

in vec2 vUv;
uniform vec4 uTint;
uniform sampler2D uAlbedo;

out vec4 fragColor;

void main() {
    vec4 sampled = texture(uAlbedo, vUv);
    fragColor = sampled * uTint;
}
"#;

    const VERTEX_SHADER_ES310: &str = r#"#version 310 es
layout(location = 0) in vec2 aPos;
layout(location = 0) out vec2 vCoord;

void main() {
    vCoord = aPos * 0.5 + vec2(0.5, 0.5);
    gl_Position = vec4(aPos, 0.0, 1.0);
}
"#;

    const FRAGMENT_SHADER_ES310: &str = r#"#version 310 es
precision highp float;

layout(location = 0) in vec2 vCoord;
layout(location = 0) out vec4 oColor;

void main() {
    oColor = vec4(vCoord.x, vCoord.y, 0.25, 1.0);
}
"#;

    const VERTEX_SHADER_ES100: &str = r#"#version 100
attribute vec2 aPosition;
attribute vec2 aTexCoord;
varying vec2 vTexCoord;

void main() {
    vTexCoord = aTexCoord;
    gl_Position = vec4(aPosition, 0.0, 1.0);
}
"#;

    const FRAGMENT_SHADER_ES100: &str = r#"#version 100
precision mediump float;
varying vec2 vTexCoord;
uniform sampler2D uTex;

void main() {
    gl_FragColor = texture2D(uTex, vTexCoord);
}
"#;

    #[test]
    fn compiles_glsl_es300_vertex_and_fragment_to_validated_wgsl() {
        let vs = compile_glsl_es_to_wgsl(GlslStage::Vertex, VERTEX_SHADER_ES300)
            .expect("compile GLSL ES 300 vertex shader");
        assert_eq!(vs.reflection.source_profile, GlslProfile::Es300);
        assert!(vs.wgsl.contains("@vertex"), "WGSL missing @vertex:\n{}", vs.wgsl);
        assert!(
            vs.wgsl.contains("@builtin(position)"),
            "WGSL missing @builtin(position):\n{}",
            vs.wgsl
        );
        assert!(
            vs.reflection.default_uniform_names.contains(&"uMvp".to_string()),
            "expected uMvp in default uniform block"
        );

        let fs = compile_glsl_es_to_wgsl(GlslStage::Fragment, FRAGMENT_SHADER_ES300)
            .expect("compile GLSL ES 300 fragment shader");
        assert_eq!(fs.reflection.source_profile, GlslProfile::Es300);
        assert!(
            fs.wgsl.contains("@fragment"),
            "WGSL missing @fragment:\n{}",
            fs.wgsl
        );
        assert!(
            fs.wgsl.contains("textureSample"),
            "WGSL missing textureSample:\n{}",
            fs.wgsl
        );
        assert!(fs.reflection.default_uniform_names.contains(&"uTint".to_string()));
        assert!(fs.reflection.sampler_names.contains(&"uAlbedo".to_string()));
    }

    #[test]
    fn compiles_glsl_es310_and_legacy_es100_to_wgsl() {
        let vs310 = compile_glsl_es_to_wgsl(GlslStage::Vertex, VERTEX_SHADER_ES310)
            .expect("compile ES 310 vertex");
        let fs310 = compile_glsl_es_to_wgsl(GlslStage::Fragment, FRAGMENT_SHADER_ES310)
            .expect("compile ES 310 fragment");
        assert_eq!(vs310.reflection.source_profile, GlslProfile::Es310);
        assert_eq!(fs310.reflection.source_profile, GlslProfile::Es310);
        assert!(vs310.wgsl.contains("@vertex"));
        assert!(fs310.wgsl.contains("@fragment"));

        let vs100 = compile_glsl_es_to_wgsl(GlslStage::Vertex, VERTEX_SHADER_ES100)
            .expect("compile ES 100 vertex");
        let fs100 = compile_glsl_es_to_wgsl(GlslStage::Fragment, FRAGMENT_SHADER_ES100)
            .expect("compile ES 100 fragment");
        assert_eq!(vs100.reflection.source_profile, GlslProfile::Es100);
        assert_eq!(fs100.reflection.source_profile, GlslProfile::Es100);
        assert!(vs100.wgsl.contains("@vertex"));
        assert!(fs100.wgsl.contains("@fragment"));
        assert!(fs100.wgsl.contains("textureSample"));
    }

    #[test]
    fn invalid_glsl_returns_clean_error() {
        let bad = "#version 300 es\nvoid main() { vec4 x = unknown_symbol(1, 2, 3); }";
        let err = compile_glsl_es_to_wgsl(GlslStage::Fragment, bad).unwrap_err();
        assert!(
            err.to_string().contains("GLSL ES parse error"),
            "unexpected error: {err}"
        );
    }

    #[test]
    fn links_gles_program_manages_objects_and_records_draws() {
        let mut ctx = GlesContext::new(3);

        // Compile vertex & fragment shaders
        let vs_id = ctx.create_shader(gl::VERTEX_SHADER).expect("create vs");
        ctx.shader_source(vs_id, VERTEX_SHADER_ES300).unwrap();
        ctx.compile_shader(vs_id).expect("compile vs");
        assert!(ctx.get_shader_compile_status(vs_id));
        assert!(ctx.get_shader_wgsl(vs_id).unwrap().contains("@vertex"));

        let fs_id = ctx.create_shader(gl::FRAGMENT_SHADER).expect("create fs");
        ctx.shader_source(fs_id, FRAGMENT_SHADER_ES300).unwrap();
        ctx.compile_shader(fs_id).expect("compile fs");
        assert!(ctx.get_shader_compile_status(fs_id));

        // Create & link program
        let prog_id = ctx.create_program();
        ctx.attach_shader(prog_id, vs_id).unwrap();
        ctx.attach_shader(prog_id, fs_id).unwrap();
        ctx.link_program(prog_id).expect("link program");
        assert!(ctx.get_program_link_status(prog_id));
        ctx.use_program(prog_id).unwrap();

        let pos_loc = ctx.get_attrib_location(prog_id, "aPos");
        let uv_loc = ctx.get_attrib_location(prog_id, "aUv");
        assert_eq!(pos_loc, 0);
        assert_eq!(uv_loc, 1);

        let mvp_loc = ctx.get_uniform_location(prog_id, "uMvp");
        let tint_loc = ctx.get_uniform_location(prog_id, "uTint");
        let albedo_loc = ctx.get_uniform_location(prog_id, "uAlbedo");
        assert!(mvp_loc >= 0);
        assert!(tint_loc >= 0);
        assert!(albedo_loc >= 0);
        ctx.uniform_4f(tint_loc, 1.0, 0.8, 0.6, 1.0).unwrap();
        ctx.uniform_1i(albedo_loc, 0).unwrap();

        // Create VAO, VBO, IBO, Texture, and FBO
        let vaos = ctx.gen_vertex_arrays(1);
        ctx.bind_vertex_array(vaos[0]).unwrap();
        let bufs = ctx.gen_buffers(2);
        ctx.bind_buffer(gl::ARRAY_BUFFER, bufs[0]).unwrap();
        ctx.buffer_data(gl::ARRAY_BUFFER, &[0u8; 64], gl::STATIC_DRAW)
            .unwrap();
        ctx.enable_vertex_attrib_array(0);
        ctx.vertex_attrib_pointer(0, 3, gl::FLOAT, false, 20, 0);

        ctx.bind_buffer(gl::ELEMENT_ARRAY_BUFFER, bufs[1]).unwrap();
        ctx.buffer_data(gl::ELEMENT_ARRAY_BUFFER, &[0u8; 12], gl::STATIC_DRAW)
            .unwrap();

        let texs = ctx.gen_textures(1);
        ctx.active_texture(gl::TEXTURE0);
        ctx.bind_texture(gl::TEXTURE_2D, texs[0]).unwrap();
        ctx.tex_image_2d(gl::TEXTURE_2D, gl::RGBA, 64, 64, None)
            .unwrap();
        ctx.tex_parameter_i(gl::TEXTURE_MIN_FILTER, gl::LINEAR);

        let fbos = ctx.gen_framebuffers(1);
        ctx.bind_framebuffer(gl::FRAMEBUFFER, fbos[0]).unwrap();
        ctx.framebuffer_texture_2d(gl::COLOR_ATTACHMENT0, texs[0])
            .unwrap();
        assert_eq!(ctx.check_framebuffer_status(), gl::FRAMEBUFFER_COMPLETE);

        // Record viewport, clear, draw_arrays, draw_elements
        ctx.viewport(0, 0, 64, 64);
        ctx.enable(gl::BLEND);
        ctx.blend_func(gl::SRC_ALPHA, gl::ONE_MINUS_SRC_ALPHA);
        ctx.clear_color(0.1, 0.2, 0.3, 1.0);
        ctx.clear(gl::COLOR_BUFFER_BIT);
        ctx.draw_arrays(gl::TRIANGLES, 0, 3).unwrap();
        ctx.draw_elements(gl::TRIANGLES, 6, gl::UNSIGNED_SHORT, 0)
            .unwrap();

        assert_eq!(ctx.get_error(), gl::NO_ERROR);
        assert_eq!(ctx.recorded_draws().len(), 3);
    }

    #[test]
    fn egl_display_surface_and_context_full_lifecycle() {
        let mut display = EglDisplay::new();
        assert!(!display.is_initialized());

        // Operations before eglInitialize fail cleanly with EGL_NOT_INITIALIZED.
        let err = display
            .egl_choose_config(&EglConfigAttribs::default())
            .unwrap_err();
        assert_eq!(err, EglError::NotInitialized);
        assert_eq!(display.egl_get_error(), egl_consts::EGL_NOT_INITIALIZED);

        let (major, minor) = display.egl_initialize().expect("eglInitialize");
        assert_eq!((major, minor), (1, 5));
        assert!(display.is_initialized());

        let config = display
            .egl_choose_config(&EglConfigAttribs::default())
            .expect("eglChooseConfig");
        let ctx_handle = display
            .egl_create_context(config, 3, None)
            .expect("eglCreateContext");
        let surf_handle = display
            .egl_create_window_surface(config, 1080, 2400, 0xCAFE_BABE)
            .expect("eglCreateWindowSurface");

        display
            .egl_make_current(Some(surf_handle), Some(surf_handle), Some(ctx_handle))
            .expect("eglMakeCurrent");

        // Verify initial viewport was set from window surface dimensions.
        let gles = display.current_context_mut().expect("current context");
        assert_eq!(
            gles.viewport,
            GlViewport {
                x: 0,
                y: 0,
                width: 1080,
                height: 2400,
            }
        );

        let vs = gles.create_shader(gl::VERTEX_SHADER).unwrap();
        gles.shader_source(vs, VERTEX_SHADER_ES310).unwrap();
        gles.compile_shader(vs).unwrap();
        let fs = gles.create_shader(gl::FRAGMENT_SHADER).unwrap();
        gles.shader_source(fs, FRAGMENT_SHADER_ES310).unwrap();
        gles.compile_shader(fs).unwrap();
        let prog = gles.create_program();
        gles.attach_shader(prog, vs).unwrap();
        gles.attach_shader(prog, fs).unwrap();
        gles.link_program(prog).unwrap();
        gles.use_program(prog).unwrap();
        gles.clear_color(0.0, 0.0, 0.0, 1.0);
        gles.clear(gl::COLOR_BUFFER_BIT);
        gles.draw_arrays(gl::TRIANGLES, 0, 3).unwrap();

        let swapped = display
            .egl_swap_buffers(surf_handle)
            .expect("eglSwapBuffers");
        assert_eq!(swapped.frame_number, 1);
        assert_eq!((swapped.width, swapped.height), (1080, 2400));
        assert_eq!(swapped.draw_calls.len(), 2);
        // Draw queue was drained on swap.
        assert!(display.current_context().unwrap().recorded_draws().is_empty());

        // Release current, destroy surface & context, terminate display.
        display.egl_make_current(None, None, None).unwrap();
        assert!(display.current_context().is_none());
        display.egl_destroy_surface(surf_handle).unwrap();
        display.egl_destroy_context(ctx_handle).unwrap();
        display.egl_terminate();
        assert!(!display.is_initialized());
    }
}
