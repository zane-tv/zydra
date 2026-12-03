//! Real GLSL ES (1.00 / 3.00 / 3.10) -> WGSL shader compiler powered by `naga`.
//!
//! Because `naga::front::glsl` implements Vulkan GLSL 440/450/460 core semantics,
//! this module first performs a deterministic GLSL ES normalization pass:
//! - Upgrades `#version 100`, `#version 300 es`, and `#version 310 es` to `#version 450 core`.
//! - Converts legacy GLES 2.0 `attribute`, `varying`, `gl_FragColor`, and `texture2D` constructs.
//! - Auto-assigns `layout(location = N)` to interface `in`/`out` variables lacking explicit layouts.
//! - Packs default-block scalar/vector/matrix `uniform` declarations into a Vulkan uniform block
//!   (`layout(set = 0, binding = 0) uniform _ZydraUniformBlock`).
//! - Splits combined `uniform sampler2D` declarations into separate `texture2D` + `sampler`
//!   bindings required by Vulkan GLSL / WGSL and rewrites sampling calls accordingly.
//! - Parses with `naga::front::glsl::Frontend`, validates with `naga::valid::Validator`,
//!   and emits WGSL via `naga::back::wgsl::write_string`.

use naga::back::wgsl::WriterFlags;
use naga::front::glsl::{Frontend, Options};
use naga::valid::{Capabilities, ValidationFlags, Validator};
use naga::{AddressSpace, Binding, ShaderStage};
use std::collections::{BTreeSet, HashMap};
use zydra_types::{ZydraError, ZydraResult};

/// Shader pipeline stage supported by the GLES -> WGSL compiler.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GlslStage {
    Vertex,
    Fragment,
    Compute,
}

impl GlslStage {
    pub fn to_naga(self) -> ShaderStage {
        match self {
            Self::Vertex => ShaderStage::Vertex,
            Self::Fragment => ShaderStage::Fragment,
            Self::Compute => ShaderStage::Compute,
        }
    }
}

/// Detected source GLSL dialect before normalization.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GlslProfile {
    Es100,
    Es300,
    Es310,
    Core450,
}

/// Reflected vertex input or stage output attribute.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShaderIoVar {
    pub name: String,
    pub location: u32,
}

/// Reflected uniform / sampler resource binding.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShaderResourceBinding {
    pub name: String,
    pub group: u32,
    pub binding: u32,
    pub is_sampler_or_texture: bool,
}

/// Reflection metadata extracted from the validated `naga::Module`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShaderReflection {
    pub stage: GlslStage,
    pub source_profile: GlslProfile,
    pub entry_point: String,
    pub inputs: Vec<ShaderIoVar>,
    pub outputs: Vec<ShaderIoVar>,
    pub resources: Vec<ShaderResourceBinding>,
    /// Uniform member names packed into the default GLES uniform block (if any).
    pub default_uniform_names: Vec<String>,
    /// Combined `sampler2D` uniform names split into `(texture, sampler)` bindings.
    pub sampler_names: Vec<String>,
}

/// Result of compiling a GLSL ES shader into validated WGSL.
#[derive(Debug, Clone)]
pub struct CompiledShader {
    pub stage: GlslStage,
    pub original_source: String,
    pub normalized_glsl: String,
    pub wgsl: String,
    pub reflection: ShaderReflection,
}

/// Output of the GLSL ES -> Vulkan GLSL 450 normalization pass.
#[derive(Debug, Clone)]
pub struct NormalizedGlsl {
    pub source: String,
    pub profile: GlslProfile,
    pub default_uniform_names: Vec<String>,
    pub sampler_names: Vec<String>,
    pub assigned_in_locations: HashMap<String, u32>,
    pub assigned_out_locations: HashMap<String, u32>,
}

/// Normalize a GLSL ES 1.00 / 3.00 / 3.10 shader into Vulkan GLSL 450 core suitable for `naga`.
pub fn preprocess_glsl_es(
    source: &str,
    stage: GlslStage,
    in_location_hints: Option<&HashMap<String, u32>>,
) -> NormalizedGlsl {
    let mut profile = GlslProfile::Es300;
    let mut raw_lines: Vec<String> = Vec::new();

    for line in source.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("#version") {
            if trimmed.contains("100") {
                profile = GlslProfile::Es100;
            } else if trimmed.contains("310") {
                profile = GlslProfile::Es310;
            } else if trimmed.contains("300") {
                profile = GlslProfile::Es300;
            } else if trimmed.contains("440") || trimmed.contains("450") || trimmed.contains("460") {
                profile = GlslProfile::Core450;
            }
            // Strip original #version; we emit `#version 450 core` at the top.
            continue;
        }
        raw_lines.push(line.to_string());
    }

    // Track explicit locations already declared by the author so auto-assignment never collides.
    let mut used_in_locs: BTreeSet<u32> = BTreeSet::new();
    let mut used_out_locs: BTreeSet<u32> = BTreeSet::new();
    let mut used_bindings: BTreeSet<u32> = BTreeSet::new();

    for line in &raw_lines {
        let t = line.trim();
        if let Some(loc) = extract_layout_number(t, "location") {
            if has_keyword_after_layout(t, "in") {
                used_in_locs.insert(loc);
            } else if has_keyword_after_layout(t, "out") {
                used_out_locs.insert(loc);
            }
        }
        if let Some(b) = extract_layout_number(t, "binding") {
            used_bindings.insert(b);
        }
    }

    let mut assigned_in_locations: HashMap<String, u32> = HashMap::new();
    let mut assigned_out_locations: HashMap<String, u32> = HashMap::new();
    let mut default_uniforms: Vec<(String, String)> = Vec::new(); // (decl_without_uniform, name)
    let mut combined_samplers: Vec<(String, String)> = Vec::new(); // (sampler_type, name)
    let mut body_lines: Vec<String> = Vec::with_capacity(raw_lines.len());
    let mut uses_gl_frag_color = false;
    let mut brace_depth: i32 = 0;

    for orig_line in raw_lines {
        let mut line = orig_line;

        // Upgrade GLSL ES 1.00 builtins and keywords.
        if profile == GlslProfile::Es100 {
            line = replace_ident(&line, "texture2D", "texture");
            line = replace_ident(&line, "textureCube", "texture");
            if stage == GlslStage::Fragment && contains_ident(&line, "gl_FragColor") {
                uses_gl_frag_color = true;
                line = replace_ident(&line, "gl_FragColor", "_zydra_frag_color");
            }
        }

        let delta = count_brace_delta(&line);
        let trimmed = line.trim();
        let is_top_level = brace_depth == 0
            && !trimmed.is_empty()
            && !trimmed.starts_with("//")
            && !trimmed.starts_with('#');

        if is_top_level && trimmed.ends_with(';') && !trimmed.contains('{') {
            // 1. Convert GLES 2.0 `attribute` / `varying` at top level.
            let converted = if profile == GlslProfile::Es100 {
                if let Some(rest) = strip_leading_keyword(trimmed, "attribute") {
                    format!("in {rest}")
                } else if let Some(rest) = strip_leading_keyword(trimmed, "varying") {
                    match stage {
                        GlslStage::Vertex => format!("out {rest}"),
                        _ => format!("in {rest}"),
                    }
                } else {
                    trimmed.to_string()
                }
            } else {
                trimmed.to_string()
            };

            // 2. Capture bare `uniform` declarations (without explicit layout or block `{`).
            if let Some(rest) = strip_leading_keyword(&converted, "uniform") {
                let (ty, name) = parse_decl_type_and_name(rest);
                if is_combined_sampler_type(&ty) {
                    if !name.is_empty() {
                        combined_samplers.push((ty, name));
                        continue;
                    }
                } else if !ty.is_empty() && !name.is_empty() {
                    // Strip precision qualifiers inside uniform block members cleanly.
                    let clean_rest = strip_precision_keywords(rest);
                    default_uniforms.push((clean_rest, name));
                    continue;
                }
            }

            // 3. Auto-assign `layout(location = N)` for top-level `in` / `out` lacking `layout(`.
            if !converted.starts_with("layout") {
                if let Some(rest) = strip_leading_keyword(&converted, "in") {
                    let (_, name) = parse_decl_type_and_name(rest);
                    let loc = alloc_location(&name, in_location_hints, &mut used_in_locs);
                    if !name.is_empty() {
                        assigned_in_locations.insert(name, loc);
                    }
                    body_lines.push(format!("layout(location = {loc}) in {rest}"));
                    brace_depth += delta;
                    continue;
                }
                if let Some(rest) = strip_leading_keyword(&converted, "out") {
                    let (_, name) = parse_decl_type_and_name(rest);
                    let loc = alloc_location(&name, None, &mut used_out_locs);
                    if !name.is_empty() {
                        assigned_out_locations.insert(name, loc);
                    }
                    body_lines.push(format!("layout(location = {loc}) out {rest}"));
                    brace_depth += delta;
                    continue;
                }
            } else if let Some(loc) = extract_layout_number(&converted, "location") {
                // Record explicit layout locations for reflection & linking hints.
                if let Some(after) = after_layout_close(&converted) {
                    if let Some(rest) = strip_leading_keyword(after, "in") {
                        let (_, name) = parse_decl_type_and_name(rest);
                        if !name.is_empty() {
                            assigned_in_locations.insert(name, loc);
                        }
                    } else if let Some(rest) = strip_leading_keyword(after, "out") {
                        let (_, name) = parse_decl_type_and_name(rest);
                        if !name.is_empty() {
                            assigned_out_locations.insert(name, loc);
                        }
                    }
                }
            }

            body_lines.push(converted);
        } else {
            body_lines.push(line);
        }

        brace_depth += delta;
    }

    // Rewrite combined sampler references inside shader body:
    // `texture(uTex, uv)` -> `texture(sampler2D(_zydra_tex_uTex, _zydra_smp_uTex), uv)`
    if !combined_samplers.is_empty() {
        for body_line in &mut body_lines {
            for (sty, sname) in &combined_samplers {
                let replacement = format!("{sty}(_zydra_tex_{sname}, _zydra_smp_{sname})");
                *body_line = replace_ident(body_line, sname, &replacement);
            }
        }
    }

    let mut out = String::with_capacity(source.len() + 512);
    out.push_str("#version 450 core\n");

    if uses_gl_frag_color {
        let loc = alloc_location("_zydra_frag_color", None, &mut used_out_locs);
        assigned_out_locations.insert("_zydra_frag_color".into(), loc);
        out.push_str(&format!(
            "layout(location = {loc}) out vec4 _zydra_frag_color;\n"
        ));
    }

    let mut default_uniform_names = Vec::new();
    if !default_uniforms.is_empty() {
        let block_binding = alloc_binding(&mut used_bindings);
        out.push_str(&format!(
            "layout(set = 0, binding = {block_binding}) uniform _ZydraUniformBlock {{\n"
        ));
        for (decl, name) in &default_uniforms {
            out.push_str("    ");
            out.push_str(decl);
            out.push('\n');
            default_uniform_names.push(name.clone());
        }
        out.push_str("} _zydra_u;\n");
        for name in &default_uniform_names {
            out.push_str(&format!("#define {name} _zydra_u.{name}\n"));
        }
    }

    let mut sampler_names = Vec::new();
    for (sty, sname) in &combined_samplers {
        let tex_ty = combined_sampler_to_texture_type(sty);
        let tex_binding = alloc_binding(&mut used_bindings);
        let smp_binding = alloc_binding(&mut used_bindings);
        out.push_str(&format!(
            "layout(set = 0, binding = {tex_binding}) uniform {tex_ty} _zydra_tex_{sname};\n"
        ));
        out.push_str(&format!(
            "layout(set = 0, binding = {smp_binding}) uniform sampler _zydra_smp_{sname};\n"
        ));
        sampler_names.push(sname.clone());
    }

    for line in body_lines {
        out.push_str(&line);
        out.push('\n');
    }

    NormalizedGlsl {
        source: out,
        profile,
        default_uniform_names,
        sampler_names,
        assigned_in_locations,
        assigned_out_locations,
    }
}

/// Compile a GLSL ES (100 / 300 es / 310 es) or GLSL 450 core shader into validated WGSL via `naga`.
pub fn compile_glsl_es_to_wgsl(stage: GlslStage, source: &str) -> ZydraResult<CompiledShader> {
    compile_glsl_es_with_hints(stage, source, None)
}

/// Compile a GLSL ES shader into validated WGSL with optional varying input location hints
/// (used during `glLinkProgram` so vertex outputs and fragment inputs agree on `@location(N)`).
pub fn compile_glsl_es_with_hints(
    stage: GlslStage,
    source: &str,
    in_location_hints: Option<&HashMap<String, u32>>,
) -> ZydraResult<CompiledShader> {
    let normalized = preprocess_glsl_es(source, stage, in_location_hints);

    let mut frontend = Frontend::default();
    let options = Options::from(stage.to_naga());
    let module = frontend
        .parse(&options, &normalized.source)
        .map_err(|errs| {
            ZydraError::Runtime(format!("GLSL ES parse error ({stage:?}): {errs}"))
        })?;

    let mut validator = Validator::new(ValidationFlags::all(), Capabilities::all());
    let info = validator.validate(&module).map_err(|err| {
        ZydraError::Runtime(format!("Naga IR validation failed ({stage:?}): {err}"))
    })?;

    let wgsl = naga::back::wgsl::write_string(&module, &info, WriterFlags::empty()).map_err(|e| {
        ZydraError::Runtime(format!("WGSL emission failed ({stage:?}): {e}"))
    })?;

    let reflection = extract_reflection(&module, stage, &normalized);

    Ok(CompiledShader {
        stage,
        original_source: source.to_string(),
        normalized_glsl: normalized.source,
        wgsl,
        reflection,
    })
}

fn extract_reflection(
    module: &naga::Module,
    stage: GlslStage,
    normalized: &NormalizedGlsl,
) -> ShaderReflection {
    let mut entry_point = String::from("main");
    let mut inputs = Vec::new();
    let mut outputs = Vec::new();

    if let Some(ep) = module.entry_points.first() {
        entry_point = ep.name.clone();
        for arg in &ep.function.arguments {
            if let Some(Binding::Location { location, .. }) = arg.binding {
                inputs.push(ShaderIoVar {
                    name: arg.name.clone().unwrap_or_else(|| format!("in_{location}")),
                    location,
                });
            }
        }
        if let Some(res) = &ep.function.result {
            match &res.binding {
                Some(Binding::Location { location, .. }) => {
                    outputs.push(ShaderIoVar {
                        name: format!("out_{location}"),
                        location: *location,
                    });
                }
                None => {
                    if let naga::TypeInner::Struct { members, .. } = &module.types[res.ty].inner {
                        for m in members {
                            if let Some(Binding::Location { location, .. }) = m.binding {
                                outputs.push(ShaderIoVar {
                                    name: m
                                        .name
                                        .clone()
                                        .unwrap_or_else(|| format!("out_{location}")),
                                    location,
                                });
                            }
                        }
                    }
                }
                _ => {}
            }
        }
    }

    // Enrich input/output names from the GLSL declaration map when available.
    for inp in &mut inputs {
        if let Some((orig_name, _)) = normalized
            .assigned_in_locations
            .iter()
            .find(|(_, &loc)| loc == inp.location)
        {
            inp.name = orig_name.clone();
        }
    }
    for outp in &mut outputs {
        if let Some((orig_name, _)) = normalized
            .assigned_out_locations
            .iter()
            .find(|(_, &loc)| loc == outp.location)
        {
            outp.name = orig_name.clone();
        }
    }

    let mut resources = Vec::new();
    for (_, gv) in module.global_variables.iter() {
        if let Some(rb) = &gv.binding {
            let is_sampler_or_texture = matches!(gv.space, AddressSpace::Handle);
            resources.push(ShaderResourceBinding {
                name: gv
                    .name
                    .clone()
                    .unwrap_or_else(|| format!("binding_{}_{}", rb.group, rb.binding)),
                group: rb.group,
                binding: rb.binding,
                is_sampler_or_texture,
            });
        }
    }

    ShaderReflection {
        stage,
        source_profile: normalized.profile,
        entry_point,
        inputs,
        outputs,
        resources,
        default_uniform_names: normalized.default_uniform_names.clone(),
        sampler_names: normalized.sampler_names.clone(),
    }
}

fn alloc_location(
    name: &str,
    hints: Option<&HashMap<String, u32>>,
    used: &mut BTreeSet<u32>,
) -> u32 {
    if let Some(hint_map) = hints {
        if let Some(&hint_loc) = hint_map.get(name) {
            used.insert(hint_loc);
            return hint_loc;
        }
    }
    let mut loc = 0u32;
    while used.contains(&loc) {
        loc += 1;
    }
    used.insert(loc);
    loc
}

fn alloc_binding(used: &mut BTreeSet<u32>) -> u32 {
    let mut b = 0u32;
    while used.contains(&b) {
        b += 1;
    }
    used.insert(b);
    b
}

fn count_brace_delta(line: &str) -> i32 {
    let code = line.split("//").next().unwrap_or("");
    let opens = code.chars().filter(|&c| c == '{').count() as i32;
    let closes = code.chars().filter(|&c| c == '}').count() as i32;
    opens - closes
}

fn strip_leading_keyword<'a>(s: &'a str, kw: &str) -> Option<&'a str> {
    let rest = s.strip_prefix(kw)?;
    let first = rest.chars().next()?;
    if first.is_whitespace() {
        Some(rest.trim_start())
    } else {
        None
    }
}

fn after_layout_close(s: &str) -> Option<&str> {
    let close = s.find(')')?;
    Some(s[close + 1..].trim_start())
}

fn has_keyword_after_layout(line: &str, kw: &str) -> bool {
    after_layout_close(line)
        .and_then(|after| strip_leading_keyword(after, kw))
        .is_some()
}

fn extract_layout_number(line: &str, key: &str) -> Option<u32> {
    if !line.starts_with("layout") {
        return None;
    }
    let open = line.find('(')?;
    let close = line.find(')')?;
    let inside = &line[open + 1..close];
    for part in inside.split(',') {
        let mut kv = part.split('=');
        let k = kv.next()?.trim();
        if k == key {
            return kv.next()?.trim().parse::<u32>().ok();
        }
    }
    None
}

fn strip_precision_keywords(decl: &str) -> String {
    decl.split_whitespace()
        .filter(|tok| !matches!(*tok, "highp" | "mediump" | "lowp"))
        .collect::<Vec<_>>()
        .join(" ")
}

fn parse_decl_type_and_name(decl_with_semi: &str) -> (String, String) {
    let no_semi = decl_with_semi.trim().trim_end_matches(';').trim();
    let no_init = no_semi.split('=').next().unwrap_or(no_semi).trim();
    let tokens: Vec<&str> = no_init
        .split_whitespace()
        .filter(|tok| {
            !matches!(
                *tok,
                "highp" | "mediump" | "lowp" | "flat" | "smooth" | "noperspective" | "centroid"
            )
        })
        .collect();
    if tokens.len() < 2 {
        return (String::new(), String::new());
    }
    let ty = tokens[0].to_string();
    let raw_name = tokens[1];
    let name = raw_name.split('[').next().unwrap_or(raw_name).to_string();
    (ty, name)
}

fn is_combined_sampler_type(ty: &str) -> bool {
    matches!(
        ty,
        "sampler2D" | "sampler3D" | "samplerCube" | "sampler2DArray" | "isampler2D" | "usampler2D"
    )
}

fn combined_sampler_to_texture_type(ty: &str) -> &'static str {
    match ty {
        "sampler3D" => "texture3D",
        "samplerCube" => "textureCube",
        "sampler2DArray" => "texture2DArray",
        "isampler2D" => "itexture2D",
        "usampler2D" => "utexture2D",
        _ => "texture2D",
    }
}

fn is_ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn contains_ident(haystack: &str, ident: &str) -> bool {
    let bytes = haystack.as_bytes();
    let mut start = 0;
    while let Some(pos) = haystack[start..].find(ident) {
        let abs = start + pos;
        let end = abs + ident.len();
        let before_ok = abs == 0 || !is_ident_char(bytes[abs - 1] as char);
        let after_ok = end == bytes.len() || !is_ident_char(bytes[end] as char);
        if before_ok && after_ok {
            return true;
        }
        start = abs + 1;
    }
    false
}

fn replace_ident(haystack: &str, ident: &str, replacement: &str) -> String {
    if !haystack.contains(ident) {
        return haystack.to_string();
    }
    let mut out = String::with_capacity(haystack.len() + 16);
    let bytes = haystack.as_bytes();
    let mut idx = 0;
    while idx < haystack.len() {
        if haystack[idx..].starts_with(ident) {
            let end = idx + ident.len();
            let before_ok = idx == 0 || !is_ident_char(bytes[idx - 1] as char);
            let after_ok = end == bytes.len() || !is_ident_char(bytes[end] as char);
            if before_ok && after_ok {
                out.push_str(replacement);
                idx = end;
                continue;
            }
        }
        let ch = haystack[idx..].chars().next().unwrap();
        out.push(ch);
        idx += ch.len_utf8();
    }
    out
}
