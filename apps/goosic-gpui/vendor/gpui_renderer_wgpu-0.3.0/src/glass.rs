//! GOOSIC-SPIKE: SparkGlass's material pipeline inside GPUI's wgpu renderer.
//!
//! SparkGlass v0.2.0 (MIT, github.com/AnalogicGoose/SparkGlass) ships its material as GLSL ES
//! 1.00 fragment shaders for a host-owned GL context. Its calibration lives in those shaders, so
//! they are used as shipped (`src/spark_glass/*.frag`, identical to the v0.2.0 tag except for the
//! `u_detail` uniform and its two uses in `glass.frag`, all marked) and restated here, at load
//! time, as Vulkan-flavoured GLSL 4.50 that wgpu's GLSL front end accepts:
//! loose uniforms become one std140 block, each `sampler2D` becomes a texture plus a shared
//! sampler, and `texture2D` becomes an explicit-LOD sample so it is valid in non-uniform control
//! flow. The pass order mirrors `GlGlassRenderer::render`: for each surface, blur what is below
//! it, draw the glass over it, then add the surface to the stack mask.
//!
//! Two coordinate differences from GL are handled here rather than in the shaders' logic: wgpu
//! textures are top-down, so the vertical flip in `screen_uv` is removed, and the vertex stage
//! hands the blur pass an unflipped `v_uv`.

use std::collections::HashMap;
use std::sync::Arc;

use gpui::{DevicePixels, PaintGlass, Size, GLASS_MARGIN};

const GLASS_FRAG: &str = include_str!("spark_glass/glass.frag");
const BLUR_FRAG: &str = include_str!("spark_glass/blur.frag");
const MASK_FRAG: &str = include_str!("spark_glass/glass_mask.frag");
const SIDEBAR_FRAG: &str = include_str!("sidebar.frag");

/// The sidebar's glow is a 60-point blur, drawn this many times smaller than the frame.
const GLOW_SHRINK: u32 = 8;
const GLOW_SIGMA: f32 = 60.;
/// The sidebar's own blur in points: what its `frost` is a multiple of, by the display's scale.
const SIDEBAR_BLUR: f32 = 14.5;

/// Uniform slots are this far apart, the alignment every backend accepts for a buffer offset.
const SLOT: u64 = 256;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Float,
    Vec2,
    Vec4,
}

struct UniformLayout {
    fields: HashMap<String, (u32, Kind)>,
    size: u32,
}

impl UniformLayout {
    /// std140 offsets for the declarations, in order.
    fn new(decls: &[(Kind, String)]) -> Self {
        let mut offset = 0u32;
        let mut fields = HashMap::new();
        for (kind, name) in decls {
            let (align, size) = match kind {
                Kind::Float => (4, 4),
                Kind::Vec2 => (8, 8),
                Kind::Vec4 => (16, 16),
            };
            offset = offset.next_multiple_of(align);
            fields.insert(name.clone(), (offset, *kind));
            offset += size;
        }
        Self {
            fields,
            size: offset.next_multiple_of(16).max(16),
        }
    }
}

struct Uniforms<'a> {
    layout: &'a UniformLayout,
    bytes: Vec<u8>,
}

impl<'a> Uniforms<'a> {
    fn new(layout: &'a UniformLayout) -> Self {
        Self {
            layout,
            bytes: vec![0; layout.size as usize],
        }
    }

    fn set(&mut self, name: &str, values: &[f32]) -> &mut Self {
        if let Some((offset, kind)) = self.layout.fields.get(name) {
            let count = match kind {
                Kind::Float => 1,
                Kind::Vec2 => 2,
                Kind::Vec4 => 4,
            };
            debug_assert_eq!(values.len(), count, "uniform {name}");
            for (index, value) in values.iter().take(count).enumerate() {
                let at = *offset as usize + index * 4;
                self.bytes[at..at + 4].copy_from_slice(&value.to_ne_bytes());
            }
        }
        self
    }
}

/// One SparkGlass shader, restated for wgpu.
struct Translated {
    vertex: String,
    fragment: String,
    layout: UniformLayout,
    textures: Vec<String>,
}

/// Restates a SparkGlass GLSL ES 1.00 fragment shader as GLSL 4.50, with a matching vertex
/// shader that positions the quad the way SparkGlass's own vertex shader does.
fn translate(source: &str) -> Translated {
    let mut decls = vec![
        (Kind::Vec4, "u_rect".to_owned()),
        (Kind::Vec2, "u_ndc_size".to_owned()),
    ];
    let mut textures = Vec::new();
    let mut body = String::new();
    for line in source.lines() {
        let trimmed = line.trim_start();
        if trimmed.starts_with("#version") || trimmed.starts_with("precision ") {
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("uniform ") {
            let rest = rest.split("//").next().unwrap_or("").trim();
            let rest = rest.trim_end_matches(';');
            let mut parts = rest.split_whitespace();
            let (Some(ty), Some(name)) = (parts.next(), parts.next()) else {
                body.push_str(line);
                body.push('\n');
                continue;
            };
            match ty {
                "float" => decls.push((Kind::Float, name.to_owned())),
                "vec2" => decls.push((Kind::Vec2, name.to_owned())),
                "vec4" => decls.push((Kind::Vec4, name.to_owned())),
                "sampler2D" => textures.push(name.to_owned()),
                other => panic!("SparkGlass uniform of unexpected type {other}"),
            }
            continue;
        }
        if trimmed.starts_with("varying vec2 v_px") {
            body.push_str("layout(location = 0) in vec2 v_px;\n");
            continue;
        }
        if trimmed.starts_with("varying vec2 v_uv") {
            body.push_str("layout(location = 1) in vec2 v_uv;\n");
            continue;
        }
        body.push_str(line);
        body.push('\n');
    }

    // GL textures are bottom-up; wgpu's are top-down.
    body = body.replace("    uv.y = 1.0 - uv.y;\n", "");

    // A sampler cannot be a function argument here, so the one helper that takes one is
    // written out once per texture it is called with.
    if let Some(start) = body.find("vec3 sample_dispersed(sampler2D tex,") {
        let end = start + body[start..].find("\n}\n").expect("sample_dispersed body") + 3;
        let function = body[start..end].to_owned();
        let mut copies = String::new();
        for texture in &textures {
            let call = format!("sample_dispersed({texture},");
            if body.contains(&call) {
                copies.push_str(
                    &function
                        .replace("sample_dispersed(sampler2D tex,", &format!("sample_dispersed_{texture}("))
                        .replace("texture2D(tex,", &format!("texture2D({texture},")),
                );
            }
        }
        body.replace_range(start..end, &copies);
        // Longest names first, so `u_scene` does not match inside `u_scene_blur`.
        let mut by_length = textures.clone();
        by_length.sort_by_key(|name| std::cmp::Reverse(name.len()));
        for texture in &by_length {
            body = body.replace(
                &format!("sample_dispersed({texture},"),
                &format!("sample_dispersed_{texture}("),
            );
        }
    }

    body = rewrite_texture_calls(&body);
    body = body.replace("gl_FragColor", "goosic_frag_color");

    let layout = UniformLayout::new(&decls);
    let mut block = String::from("layout(set = 0, binding = 0, std140) uniform Params {\n");
    for (kind, name) in &decls {
        let ty = match kind {
            Kind::Float => "float",
            Kind::Vec2 => "vec2",
            Kind::Vec4 => "vec4",
        };
        block.push_str(&format!("    {ty} {name};\n"));
    }
    block.push_str("};\n");

    let mut fragment = String::from("#version 450\n");
    fragment.push_str(&block);
    for (index, texture) in textures.iter().enumerate() {
        fragment.push_str(&format!(
            "layout(set = 0, binding = {}) uniform texture2D {texture};\n",
            index + 1
        ));
    }
    fragment.push_str(&format!(
        "layout(set = 0, binding = {}) uniform sampler goosic_sampler;\n",
        textures.len() + 1
    ));
    fragment.push_str("layout(location = 0) out vec4 goosic_frag_color;\n");
    fragment.push_str(&body);

    let vertex = format!(
        "#version 450\n{block}\
         layout(location = 0) out vec2 v_px;\n\
         layout(location = 1) out vec2 v_uv;\n\
         void main() {{\n\
         \x20   vec2 a_uv = vec2(float(gl_VertexIndex & 1), float((gl_VertexIndex >> 1) & 1));\n\
         \x20   vec2 pos = u_rect.xy + a_uv * u_rect.zw;\n\
         \x20   v_px = pos;\n\
         \x20   v_uv = a_uv;\n\
         \x20   vec2 ndc = (pos / u_ndc_size) * 2.0 - 1.0;\n\
         \x20   ndc.y = -ndc.y;\n\
         \x20   gl_Position = vec4(ndc, 0.0, 1.0);\n\
         }}\n"
    );

    Translated {
        vertex,
        fragment,
        layout,
        textures,
    }
}

/// `texture2D(t, uv)` becomes `textureLod(sampler2D(t, goosic_sampler), uv, 0.0)`. None of these
/// targets has mipmaps, so level 0 is what an implicit-LOD sample would have read.
fn rewrite_texture_calls(source: &str) -> String {
    let mut out = String::with_capacity(source.len() + 1024);
    let mut rest = source;
    while let Some(at) = rest.find("texture2D(") {
        out.push_str(&rest[..at]);
        let args_start = at + "texture2D(".len();
        let bytes = rest.as_bytes();
        let mut depth = 1;
        let mut index = args_start;
        let mut comma = None;
        while depth > 0 {
            match bytes[index] {
                b'(' => depth += 1,
                b')' => depth -= 1,
                b',' if depth == 1 && comma.is_none() => comma = Some(index),
                _ => {}
            }
            index += 1;
        }
        let comma = comma.expect("texture2D call without a coordinate");
        let texture = rest[args_start..comma].trim();
        let coordinate = &rest[comma + 1..index - 1];
        out.push_str(&format!(
            "textureLod(sampler2D({texture}, goosic_sampler),{coordinate}, 0.0)"
        ));
        rest = &rest[index..];
    }
    out.push_str(rest);
    out
}

struct Program {
    pipeline: wgpu::RenderPipeline,
    bind_group_layout: wgpu::BindGroupLayout,
    layout: UniformLayout,
    texture_count: usize,
}

impl Program {
    fn new(
        device: &wgpu::Device,
        name: &str,
        source: &str,
        format: wgpu::TextureFormat,
        blend: Option<wgpu::BlendState>,
    ) -> Self {
        let translated = translate(source);
        let vertex = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some(name),
            source: wgpu::ShaderSource::Glsl {
                shader: translated.vertex.into(),
                stage: wgpu::naga::ShaderStage::Vertex,
                defines: &[],
            },
        });
        let fragment = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some(name),
            source: wgpu::ShaderSource::Glsl {
                shader: translated.fragment.into(),
                stage: wgpu::naga::ShaderStage::Fragment,
                defines: &[],
            },
        });
        let mut entries = vec![wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        }];
        for index in 0..translated.textures.len() {
            entries.push(wgpu::BindGroupLayoutEntry {
                binding: index as u32 + 1,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            });
        }
        entries.push(wgpu::BindGroupLayoutEntry {
            binding: translated.textures.len() as u32 + 1,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
            count: None,
        });
        let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some(name),
            entries: &entries,
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some(name),
            bind_group_layouts: &[Some(&bind_group_layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some(name),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &vertex,
                entry_point: Some("main"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &fragment,
                entry_point: Some("main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleStrip,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });
        Self {
            pipeline,
            bind_group_layout,
            layout: translated.layout,
            texture_count: translated.textures.len(),
        }
    }
}

struct Target {
    texture: wgpu::Texture,
    view: wgpu::TextureView,
}

impl Target {
    fn new(device: &wgpu::Device, name: &str, format: wgpu::TextureFormat, w: u32, h: u32) -> Self {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some(name),
            size: wgpu::Extent3d {
                width: w.max(1),
                height: h.max(1),
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let view = texture.create_view(&Default::default());
        Self { texture, view }
    }

    fn size(&self) -> (f32, f32) {
        (self.texture.width() as f32, self.texture.height() as f32)
    }
}

/// Part of the frame, in its own pixels: x0, y0, x1, y1.
///
/// Every pass is limited to what its glass can show. Without that a small round button cost as
/// much as a glass the size of the window, and a page of shelves has a pair of them on each.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Region([f32; 4]);

impl Region {
    fn around(shape: &gpui::Bounds<gpui::ScaledPixels>) -> Self {
        let (x, y) = (shape.origin.x.0, shape.origin.y.0);
        Self([x, y, x + shape.size.width.0, y + shape.size.height.0])
    }

    fn grown(self, by_x: f32, by_y: f32) -> Self {
        let [x0, y0, x1, y1] = self.0;
        Self([x0 - by_x, y0 - by_y, x1 + by_x, y1 + by_y])
    }

    fn within(self, width: f32, height: f32) -> Self {
        self.and(Self([0., 0., width, height]))
    }

    fn and(self, other: Self) -> Self {
        let ([a0, b0, a1, b1], [c0, d0, c1, d1]) = (self.0, other.0);
        Self([a0.max(c0), b0.max(d0), a1.min(c1), b1.min(d1)])
    }

    fn is_empty(self) -> bool {
        self.0[2] <= self.0[0] || self.0[3] <= self.0[1]
    }

    /// The whole pixels it touches on a target drawn `shrink` times smaller than the frame.
    fn scissor(self, shrink: f32, target: (f32, f32)) -> (u32, u32, u32, u32) {
        let [x0, y0, x1, y1] = self.0.map(|edge| edge / shrink);
        let x0 = x0.floor().clamp(0., target.0);
        let y0 = y0.floor().clamp(0., target.1);
        let x1 = x1.ceil().clamp(x0, target.0);
        let y1 = y1.ceil().clamp(y0, target.1);
        (x0 as u32, y0 as u32, (x1 - x0) as u32, (y1 - y0) as u32)
    }
}

/// How far outside its own shape a glass reads the frame: the lens, the rim's reflection and the
/// taps of its frost.
const READS_BEYOND: f32 = GLASS_MARGIN;

struct Targets {
    width: u32,
    height: u32,
    scene: Target,
    blur: Target,
    blur_tmp: Target,
    mask: Target,
    mask_blur: Target,
    mask_blur_tmp: Target,
    glow: Target,
    glow_tmp: Target,
    /// Stands for a stack mask with no glass in it.
    no_mask: Target,
}

pub(crate) struct GlassRenderer {
    device: Arc<wgpu::Device>,
    queue: Arc<wgpu::Queue>,
    format: wgpu::TextureFormat,
    sampler: wgpu::Sampler,
    glass: Program,
    blur: Program,
    mask: Program,
    sidebar: Program,
    uniforms: wgpu::Buffer,
    slots: u64,
    next_slot: u64,
    targets: Option<Targets>,
    /// Where this frame's glasses are so far, which is where the stack mask is not empty.
    drawn: Vec<Region>,
}

impl GlassRenderer {
    pub(crate) fn new(
        device: Arc<wgpu::Device>,
        queue: Arc<wgpu::Queue>,
        format: wgpu::TextureFormat,
    ) -> Self {
        let alpha_blend = Some(wgpu::BlendState::ALPHA_BLENDING);
        let glass = Program::new(&device, "spark_glass", GLASS_FRAG, format, alpha_blend);
        let blur = Program::new(&device, "spark_glass_blur", BLUR_FRAG, format, None);
        let mask = Program::new(&device, "spark_glass_mask", MASK_FRAG, format, None);
        let sidebar = Program::new(&device, "goosic_sidebar", SIDEBAR_FRAG, format, alpha_blend);
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("spark_glass"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let slots = 64;
        let uniforms = Self::uniform_buffer(&device, slots);
        Self {
            device,
            queue,
            format,
            sampler,
            glass,
            blur,
            mask,
            sidebar,
            uniforms,
            slots,
            next_slot: 0,
            targets: None,
            drawn: Vec::new(),
        }
    }

    fn uniform_buffer(device: &wgpu::Device, slots: u64) -> wgpu::Buffer {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("spark_glass_uniforms"),
            size: slots * SLOT,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    }

    pub(crate) fn format(&self) -> wgpu::TextureFormat {
        self.format
    }

    /// Prepares the targets for a frame with `glass_count` surfaces and clears the stack mask.
    pub(crate) fn begin_frame(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        size: Size<DevicePixels>,
        glass_count: usize,
    ) {
        let (width, height) = (size.width.0 as u32, size.height.0 as u32);
        // Eight draws per surface: two three-draw blurs (backdrop and mask), the glass, the mask.
        // A sidebar takes seven: two three-draw blurs (near and glow) and itself.
        let needed = (glass_count as u64 * 8).max(8);
        if needed > self.slots {
            self.slots = needed.next_power_of_two();
            self.uniforms = Self::uniform_buffer(&self.device, self.slots);
        }
        self.next_slot = 0;
        self.drawn.clear();
        if self
            .targets
            .as_ref()
            .is_none_or(|t| t.width != width || t.height != height)
        {
            let (hw, hh) = ((width / 2).max(1), (height / 2).max(1));
            let d = &self.device;
            let f = self.format;
            self.targets = Some(Targets {
                width,
                height,
                scene: Target::new(d, "glass_scene", f, width, height),
                blur: Target::new(d, "glass_blur", f, hw, hh),
                blur_tmp: Target::new(d, "glass_blur_tmp", f, hw, hh),
                mask: Target::new(d, "glass_mask", f, width, height),
                mask_blur: Target::new(d, "glass_mask_blur", f, hw, hh),
                mask_blur_tmp: Target::new(d, "glass_mask_blur_tmp", f, hw, hh),
                glow: Target::new(d, "glass_glow", f, width / GLOW_SHRINK, height / GLOW_SHRINK),
                glow_tmp: Target::new(
                    d,
                    "glass_glow_tmp",
                    f,
                    width / GLOW_SHRINK,
                    height / GLOW_SHRINK,
                ),
                // A new texture is zeroed, which is an empty mask.
                no_mask: Target::new(d, "glass_no_mask", f, 1, 1),
            });
        }
        let targets = self.targets.as_ref().expect("glass targets");
        encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("glass_mask_clear"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &targets.mask.view,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    store: wgpu::StoreOp::Store,
                },
                depth_slice: None,
            })],
            ..Default::default()
        });
    }

    fn write_slot(&mut self, bytes: &[u8]) -> u64 {
        let offset = self.next_slot * SLOT;
        self.next_slot += 1;
        self.queue.write_buffer(&self.uniforms, offset, bytes);
        offset
    }

    fn bind(
        &self,
        program: &Program,
        offset: u64,
        textures: &[&wgpu::TextureView],
    ) -> wgpu::BindGroup {
        debug_assert_eq!(textures.len(), program.texture_count);
        let mut entries = vec![wgpu::BindGroupEntry {
            binding: 0,
            resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                buffer: &self.uniforms,
                offset,
                size: wgpu::BufferSize::new(program.layout.size as u64),
            }),
        }];
        for (index, view) in textures.iter().enumerate() {
            entries.push(wgpu::BindGroupEntry {
                binding: index as u32 + 1,
                resource: wgpu::BindingResource::TextureView(view),
            });
        }
        entries.push(wgpu::BindGroupEntry {
            binding: textures.len() as u32 + 1,
            resource: wgpu::BindingResource::Sampler(&self.sampler),
        });
        self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &program.bind_group_layout,
            entries: &entries,
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn draw(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        program: &Program,
        target: &wgpu::TextureView,
        bind_group: &wgpu::BindGroup,
        scissor: Option<(u32, u32, u32, u32)>,
    ) {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("spark_glass_pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
                depth_slice: None,
            })],
            ..Default::default()
        });
        pass.set_pipeline(&program.pipeline);
        pass.set_bind_group(0, bind_group, &[]);
        if let Some((x, y, w, h)) = scissor {
            if w == 0 || h == 0 {
                return;
            }
            pass.set_scissor_rect(x, y, w, h);
        }
        pass.draw(0..4, 0..1);
    }

    /// `blur_into` from SparkGlass: downsample `source` into `output`, then a horizontal and a
    /// vertical Gaussian pass through `scratch`. Only `region` of the result is right: each pass
    /// covers that and what the next one reads around it. `shrink` is how much smaller than the
    /// frame the output is.
    #[allow(clippy::too_many_arguments)]
    fn blur_into(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        source: &wgpu::TextureView,
        output: &Target,
        scratch: &Target,
        sigma: f32,
        region: Region,
        shrink: f32,
    ) {
        let (hw, hh) = output.size();
        // The shader's taps reach three sigma, and linear sampling one texel more.
        let reach = (3. * sigma + 2.) * shrink;
        let read = Some(region.grown(reach, reach).scissor(shrink, (hw, hh)));
        let across = Some(region.grown(0., reach).scissor(shrink, (hw, hh)));
        let shown = Some(region.scissor(shrink, (hw, hh)));
        let layout = &self.blur.layout;
        let mut copy = Uniforms::new(layout);
        copy.set("u_rect", &[0.0, 0.0, hw, hh])
            .set("u_ndc_size", &[hw, hh])
            .set("u_texel", &[1.0 / hw, 1.0 / hh])
            .set("u_direction", &[1.0, 0.0])
            .set("u_sigma", &[0.0]);
        let mut horizontal = Uniforms::new(layout);
        horizontal
            .set("u_rect", &[0.0, 0.0, hw, hh])
            .set("u_ndc_size", &[hw, hh])
            .set("u_texel", &[1.0 / hw, 1.0 / hh])
            .set("u_direction", &[1.0, 0.0])
            .set("u_sigma", &[sigma]);
        let mut vertical = Uniforms::new(layout);
        vertical
            .set("u_rect", &[0.0, 0.0, hw, hh])
            .set("u_ndc_size", &[hw, hh])
            .set("u_texel", &[1.0 / hw, 1.0 / hh])
            .set("u_direction", &[0.0, 1.0])
            .set("u_sigma", &[sigma]);
        let (copy, horizontal, vertical) = (copy.bytes, horizontal.bytes, vertical.bytes);
        let copy_at = self.write_slot(&copy);
        let h_at = self.write_slot(&horizontal);
        let v_at = self.write_slot(&vertical);
        let bind = self.bind(&self.blur, copy_at, &[source]);
        self.draw(encoder, &self.blur, &output.view, &bind, read);
        let bind = self.bind(&self.blur, h_at, &[&output.view]);
        self.draw(encoder, &self.blur, &scratch.view, &bind, across);
        let bind = self.bind(&self.blur, v_at, &[&scratch.view]);
        self.draw(encoder, &self.blur, &output.view, &bind, shown);
    }

    /// Draws the sidebar's own material over the frame, whose near blur is already in `targets`.
    fn draw_sidebar(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        frame_view: &wgpu::TextureView,
        glass: &PaintGlass,
        page: [f32; 3],
        targets: &Targets,
        region: Region,
        scissor: Option<(u32, u32, u32, u32)>,
    ) {
        let params = glass.params;
        let scale = params.frost / SIDEBAR_BLUR;
        // The near blur is smooth enough to shrink without aliasing.
        self.blur_into(
            encoder,
            &targets.blur.view,
            &targets.glow,
            &targets.glow_tmp,
            GLOW_SIGMA * scale / GLOW_SHRINK as f32,
            region,
            GLOW_SHRINK as f32,
        );
        let (width, height) = (targets.width as f32, targets.height as f32);
        let shape = glass.shape;
        let (w, h) = (shape.size.width.0, shape.size.height.0);
        let mut uniforms = Uniforms::new(&self.sidebar.layout);
        uniforms
            .set(
                "u_rect",
                &[
                    shape.origin.x.0 - GLASS_MARGIN,
                    shape.origin.y.0 - GLASS_MARGIN,
                    w + 2.0 * GLASS_MARGIN,
                    h + 2.0 * GLASS_MARGIN,
                ],
            )
            .set("u_ndc_size", &[width, height])
            .set("u_center", &[shape.origin.x.0 + w * 0.5, shape.origin.y.0 + h * 0.5])
            .set("u_size", &[w, h])
            .set("u_radius", &[glass.corner_radius.0])
            .set("u_scale", &[scale])
            .set("u_shadow", &[params.shadow])
            .set("u_dark", &[if params.dark_tint { 1.0 } else { 0.0 }])
            .set("u_opacity", &[params.opacity])
            .set("u_page", &[page[0], page[1], page[2], 1.0]);
        let bytes = uniforms.bytes;
        let at = self.write_slot(&bytes);
        let bind = self.bind(&self.sidebar, at, &[&targets.blur.view, &targets.glow.view]);
        self.draw(encoder, &self.sidebar, frame_view, &bind, scissor);
    }

    /// Draws one surface over `frame`, which must be the texture behind `frame_view`.
    pub(crate) fn draw_glass(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        frame: &wgpu::Texture,
        frame_view: &wgpu::TextureView,
        glass: &PaintGlass,
    ) {
        let targets = self.targets.take().expect("begin_frame before draw_glass");
        let (width, height) = (targets.width as f32, targets.height as f32);
        let params = glass.params;
        let frost = params.frost;
        let sigma = frost * 0.5;
        let clip = Region::around(&glass.content_mask.bounds).within(width, height);
        let shape = Region::around(&glass.shape);
        let painted = shape.grown(GLASS_MARGIN, GLASS_MARGIN).and(clip);
        if painted.is_empty() {
            self.targets = Some(targets);
            return;
        }
        let scissor = Some(painted.scissor(1., (width, height)));
        let region = shape
            .and(clip.grown(READS_BEYOND, READS_BEYOND))
            .grown(READS_BEYOND, READS_BEYOND)
            .within(width, height);
        // The sidebar's glow is a blur of this blur, and reaches much further.
        let near = if params.sidebar_page.is_some() {
            let glow = 3. * GLOW_SIGMA * frost / SIDEBAR_BLUR + 4. * GLOW_SHRINK as f32;
            region.grown(glow, glow)
        } else {
            region
        };
        let reads = (3. * sigma + 4.) * 2.;
        let (x, y, w, h) = near.grown(reads, reads).scissor(1., (width, height));
        let part = |texture| wgpu::TexelCopyTextureInfo {
            texture,
            mip_level: 0,
            origin: wgpu::Origin3d { x, y, z: 0 },
            aspect: wgpu::TextureAspect::All,
        };
        encoder.copy_texture_to_texture(
            part(frame),
            part(&targets.scene.texture),
            wgpu::Extent3d {
                width: w.min(frame.width().saturating_sub(x)),
                height: h.min(frame.height().saturating_sub(y)),
                depth_or_array_layers: 1,
            },
        );
        self.blur_into(
            encoder,
            &targets.scene.view,
            &targets.blur,
            &targets.blur_tmp,
            sigma,
            near,
            2.,
        );
        if let Some(page) = params.sidebar_page {
            self.draw_sidebar(encoder, frame_view, glass, page, &targets, region, scissor);
            self.targets = Some(targets);
            return;
        }
        let seen = region.grown(reads, reads);
        let stacked = self.drawn.iter().any(|other| !other.and(seen).is_empty());
        if stacked {
            self.blur_into(
                encoder,
                &targets.mask.view,
                &targets.mask_blur,
                &targets.mask_blur_tmp,
                sigma,
                region,
                2.,
            );
        }
        self.drawn.push(painted);

        let shape = glass.shape;
        let center = [
            shape.origin.x.0 + shape.size.width.0 * 0.5,
            shape.origin.y.0 + shape.size.height.0 * 0.5,
        ];
        let shape_size = [shape.size.width.0, shape.size.height.0];
        let rect = [
            shape.origin.x.0 - GLASS_MARGIN,
            shape.origin.y.0 - GLASS_MARGIN,
            shape_size[0] + 2.0 * GLASS_MARGIN,
            shape_size[1] + 2.0 * GLASS_MARGIN,
        ];

        let mut glass_uniforms = Uniforms::new(&self.glass.layout);
        glass_uniforms
            .set("u_rect", &rect)
            .set("u_ndc_size", &[width, height])
            .set("u_resolution", &[width, height])
            .set("u_center", &center)
            .set("u_size", &shape_size)
            .set("u_radius", &[glass.corner_radius.0])
            .set("u_smoothing", &[params.smoothing])
            .set("u_refraction", &[params.refraction])
            .set("u_depth", &[params.depth])
            .set("u_dispersion", &[params.dispersion])
            .set("u_frost", &[frost])
            .set("u_light_intensity", &[params.light_intensity])
            .set("u_light_angle", &[params.light_angle])
            .set("u_splay", &[params.splay])
            .set("u_tint_mode", &[if params.dark_tint { 1.0 } else { 0.0 }])
            .set("u_tint", &[params.tint])
            .set("u_shadow", &[params.shadow])
            .set("u_saturation", &[params.saturation])
            .set("u_brightness", &[params.brightness])
            .set("u_contrast", &[params.contrast])
            .set("u_clear_dimming", &[params.clear_dimming])
            .set("u_adaptive_response", &[params.adaptive_response])
            .set("u_ambient_reflection", &[params.ambient_reflection])
            .set("u_interaction", &[params.interaction])
            .set("u_detail", &[params.detail])
            .set("u_opacity", &[params.opacity])
            .set("u_merge", &[0.0]);
        let glass_bytes = glass_uniforms.bytes;
        let glass_at = self.write_slot(&glass_bytes);

        let mut mask_uniforms = Uniforms::new(&self.mask.layout);
        mask_uniforms
            .set("u_rect", &rect)
            .set("u_ndc_size", &[width, height])
            .set("u_center", &center)
            .set("u_size", &shape_size)
            .set("u_radius", &[glass.corner_radius.0])
            .set("u_smoothing", &[params.smoothing]);
        let mask_bytes = mask_uniforms.bytes;
        let mask_at = self.write_slot(&mask_bytes);

        let mask_blur = if stacked {
            &targets.mask_blur
        } else {
            &targets.no_mask
        };
        let bind = self.bind(
            &self.glass,
            glass_at,
            &[&targets.scene.view, &targets.blur.view, &mask_blur.view],
        );
        self.draw(encoder, &self.glass, frame_view, &bind, scissor);
        let bind = self.bind(&self.mask, mask_at, &[]);
        self.draw(encoder, &self.mask, &targets.mask.view, &bind, scissor);
        self.targets = Some(targets);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn translates_every_spark_glass_shader() {
        for source in [GLASS_FRAG, BLUR_FRAG, MASK_FRAG, SIDEBAR_FRAG] {
            let translated = translate(source);
            assert!(!translated.fragment.contains("texture2D("));
            assert!(!translated.fragment.contains("gl_FragColor"));
            assert!(!translated.fragment.contains("sampler2D tex"));
            for (source, stage) in [
                (&translated.vertex, wgpu::naga::ShaderStage::Vertex),
                (&translated.fragment, wgpu::naga::ShaderStage::Fragment),
            ] {
                let module = wgpu::naga::front::glsl::Frontend::default()
                    .parse(&wgpu::naga::front::glsl::Options::from(stage), source)
                    .unwrap_or_else(|error| panic!("{}\n{source}", error.emit_to_string(source)));
                wgpu::naga::valid::Validator::new(
                    wgpu::naga::valid::ValidationFlags::all(),
                    wgpu::naga::valid::Capabilities::default(),
                )
                .validate(&module)
                .unwrap_or_else(|error| panic!("{error:?}"));
            }
        }
    }

    #[test]
    fn a_region_covers_whole_pixels_and_stays_on_its_target() {
        let button = Region([101., 41., 157., 97.]);
        assert_eq!(button.scissor(1., (800., 600.)), (101, 41, 56, 56));
        // Half-size targets round outwards, so nothing the glass shows is left stale.
        assert_eq!(button.scissor(2., (400., 300.)), (50, 20, 29, 29));
        assert_eq!(button.grown(200., 0.).scissor(1., (300., 600.)), (0, 41, 300, 56));
        assert!(button.and(Region([0., 200., 800., 600.])).is_empty());
        let gone = Region([900., 700., 950., 750.]).scissor(1., (800., 600.));
        assert_eq!((gone.2, gone.3), (0, 0));
    }

    #[test]
    fn std140_offsets() {
        let layout = UniformLayout::new(&[
            (Kind::Vec4, "a".into()),
            (Kind::Vec2, "b".into()),
            (Kind::Float, "c".into()),
            (Kind::Vec2, "d".into()),
        ]);
        assert_eq!(layout.fields["a"].0, 0);
        assert_eq!(layout.fields["b"].0, 16);
        assert_eq!(layout.fields["c"].0, 24);
        assert_eq!(layout.fields["d"].0, 32);
        assert_eq!(layout.size, 48);
    }
}
