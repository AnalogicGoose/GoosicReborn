//! Shader compilation helpers. SparkGlass does not own the GL context here —
//! the host (an example sandbox today, a platform adapter eventually) creates
//! it and hands us a current `glow::Context` per the FROZEN context-ownership
//! rule.

use glow::HasContext;

/// Compiles and links a vertex/fragment pair. The fragment sources are the
/// same `glass.frag` / `glass_mask.frag` / `blur.frag` files the Macroquad
/// renderer uses — only the vertex stage differs, because it is pipeline
/// plumbing, not material behavior.
pub unsafe fn compile_program(
    gl: &glow::Context,
    vertex_src: &str,
    fragment_src: &str,
) -> Result<glow::NativeProgram, String> {
    unsafe {
        let vertex = compile_stage(gl, glow::VERTEX_SHADER, vertex_src)?;
        let fragment = compile_stage(gl, glow::FRAGMENT_SHADER, fragment_src)?;

        let program = gl.create_program().map_err(|e| format!("create_program: {e}"))?;
        gl.attach_shader(program, vertex);
        gl.attach_shader(program, fragment);
        gl.link_program(program);

        gl.delete_shader(vertex);
        gl.delete_shader(fragment);

        if !gl.get_program_link_status(program) {
            let log = gl.get_program_info_log(program);
            gl.delete_program(program);
            return Err(format!("program link failed: {log}"));
        }
        Ok(program)
    }
}

unsafe fn compile_stage(
    gl: &glow::Context,
    stage: u32,
    src: &str,
) -> Result<glow::NativeShader, String> {
    unsafe {
        let shader = gl.create_shader(stage).map_err(|e| format!("create_shader: {e}"))?;
        gl.shader_source(shader, &source_for_context(gl, stage, src));
        gl.compile_shader(shader);
        if !gl.get_shader_compile_status(shader) {
            let log = gl.get_shader_info_log(shader);
            gl.delete_shader(shader);
            return Err(format!("shader compile failed: {log}"));
        }
        Ok(shader)
    }
}

/// Goosic addition: the shaders are GLSL ES 1.00, which a GLES context takes as written. GDK
/// hands out a desktop GL core context on most Linux desktops, and a core context only takes
/// desktop GLSL, so there the same source is restated as GLSL 1.50: `attribute` and `varying`
/// become `in` and `out`, `texture2D` becomes `texture`, and `gl_FragColor` becomes a declared
/// output. The material itself is untouched.
fn source_for_context<'a>(
    gl: &glow::Context,
    stage: u32,
    src: &'a str,
) -> std::borrow::Cow<'a, str> {
    if gl.version().is_embedded {
        return std::borrow::Cow::Borrowed(src);
    }
    std::borrow::Cow::Owned(desktop_glsl(stage == glow::VERTEX_SHADER, src))
}

/// GLSL ES 1.00 source restated as desktop GLSL 1.50; see [`source_for_context`].
pub(crate) fn desktop_glsl(vertex: bool, src: &str) -> String {
    let body: String = src
        .lines()
        .filter(|line| !line.trim_start().starts_with("#version"))
        .map(|line| format!("{line}\n"))
        .collect();
    let body = replace_word(&body, "texture2D", "texture");
    let body = replace_word(&body, "gl_FragColor", "goosic_frag_color");
    let body = if vertex {
        replace_word(&replace_word(&body, "attribute", "in"), "varying", "out")
    } else {
        replace_word(&body, "varying", "in")
    };
    let prelude = if vertex {
        "#version 150\n"
    } else {
        "#version 150\nout vec4 goosic_frag_color;\n"
    };
    format!("{prelude}{body}")
}

/// Replaces `word` where it stands as a whole identifier.
fn replace_word(text: &str, word: &str, with: &str) -> String {
    let is_ident = |c: char| c.is_ascii_alphanumeric() || c == '_';
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(word) {
        let before = rest[..at].chars().next_back();
        let after = rest[at + word.len()..].chars().next();
        out.push_str(&rest[..at]);
        if before.is_some_and(is_ident) || after.is_some_and(is_ident) {
            out.push_str(word);
        } else {
            out.push_str(with);
        }
        rest = &rest[at + word.len()..];
    }
    out.push_str(rest);
    out
}
