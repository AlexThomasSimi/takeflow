//! The backdrop: aurora gradient rendered into an offscreen texture, blurred by a
//! separable Gaussian in two more passes, then encoded for egui to draw.
//!
//! Everything here is a port of the CSS in `apps/takeflow/ui/styles.css`:
//! `.aurora` (vertical gradient), `.blob-a/b/c` (radial gradients with `blur(90px)`).
//! The one deliberate difference is the blur: a real `blur(90px)` would need a
//! kernel far wider than 33 taps, so the aurora is drawn at 1/6 resolution and the
//! sigma is scaled to match, which lands the visible softness in the same place.

use std::sync::Arc;

use eframe::egui;
use eframe::egui_wgpu::{self, wgpu};

/// The aurora is rendered at 1/SCALE of the window resolution and upscaled by the
/// sampler, which is what makes a wide blur affordable. It cannot go much lower:
/// at 1/6 a sigma wide enough to match `blur(90px)` averages the whole target into
/// flat navy and every blob disappears.
const SCALE: u32 = 2;
/// Gaussian sigma in texels of the downsampled target. 90 CSS px / 2, clamped by the
/// 16-texel kernel radius, so the effective blur is ~65 px of screen distance.
const SIGMA: f32 = 16.0;

/// Matches `background: linear-gradient(180deg, #0b1526 0%, #0a1220 52%, #070b13 100%)`.
const GRADIENT_TOP: [u8; 3] = [0x0b, 0x15, 0x26];
const GRADIENT_MID: [u8; 3] = [0x0a, 0x12, 0x20];
const GRADIENT_BOTTOM: [u8; 3] = [0x07, 0x0b, 0x13];

/// Overall opacity of the backdrop. Below 1 so the DWM acrylic behind the window
/// still contributes, exactly like the Tauri window does not (but could).
const BACKDROP_ALPHA: f32 = 0.88;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct AuroraUniforms {
    size: [f32; 2],
    _pad0: [f32; 2],
    blobs: [[f32; 4]; 3],
    colors: [[f32; 4]; 3],
    top: [f32; 4],
    mid: [f32; 4],
    bottom: [f32; 4],
    global: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct CompositeUniforms {
    scale: [f32; 2],
    _pad: [f32; 2],
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct BlurUniforms {
    dir: [f32; 2],
    texel: [f32; 2],
    sigma: f32,
    _pad: [f32; 3],
}

struct Targets {
    width: u32,
    height: u32,
    texture_id: egui::TextureId,
    // Kept alive: every bind group built for this size pointed at one of these,
    // and the texture id registered with egui still resolves to the third one.
    _textures: [wgpu::Texture; 3],
}

pub struct Glass {
    device: wgpu::Device,
    queue: wgpu::Queue,
    renderer: Arc<egui::epaint::mutex::RwLock<egui_wgpu::Renderer>>,
    aurora_pipeline: wgpu::RenderPipeline,
    blur_pipeline: wgpu::RenderPipeline,
    composite_pipeline: wgpu::RenderPipeline,
    composite_layout: wgpu::BindGroupLayout,
    texture_layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    aurora_uniforms: wgpu::Buffer,
    blur_uniforms_h: wgpu::Buffer,
    blur_uniforms_v: wgpu::Buffer,
    composite_uniforms: wgpu::Buffer,
    aurora_bind: wgpu::BindGroup,
    targets: Option<Targets>,
}

impl Glass {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let state = cc.wgpu_render_state.as_ref().expect("takeflow-egui needs the wgpu renderer");
        let device = state.device.clone();
        let queue = state.queue.clone();

        let aurora_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("aurora"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../shaders/aurora.wgsl").into()),
        });
        let blur_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("blur"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../shaders/blur.wgsl").into()),
        });
        let composite_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("composite"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../shaders/composite.wgsl").into()),
        });

        let blob_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("blob"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
                count: None,
            }],
        });

        let texture_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("texture"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });

        let composite_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("composite"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });

        let aurora_pipeline = build_pipeline(&device, &aurora_shader, &blob_layout, wgpu::TextureFormat::Rgba16Float, "aurora");
        let blur_pipeline = build_pipeline(&device, &blur_shader, &texture_layout, wgpu::TextureFormat::Rgba16Float, "blur");
        let composite_pipeline = build_pipeline(
            &device,
            &composite_shader,
            &composite_layout,
            // egui only accepts Rgba8Unorm for user textures.
            wgpu::TextureFormat::Rgba8Unorm,
            "composite",
        );

        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("glass"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });

        let aurora_uniforms = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aurora uniforms"),
            size: std::mem::size_of::<AuroraUniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let blur_uniforms_h = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("blur uniforms h"),
            size: std::mem::size_of::<BlurUniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let blur_uniforms_v = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("blur uniforms v"),
            size: std::mem::size_of::<BlurUniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let composite_uniforms = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("composite uniforms"),
            size: std::mem::size_of::<CompositeUniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let aurora_bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("aurora"),
            layout: &blob_layout,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: aurora_uniforms.as_entire_binding() }],
        });

        Self {
            device,
            queue,
            renderer: state.renderer.clone(),
            aurora_pipeline,
            blur_pipeline,
            composite_pipeline,
            composite_layout,
            texture_layout,
            sampler,
            aurora_uniforms,
            blur_uniforms_h,
            blur_uniforms_v,
            composite_uniforms,
            aurora_bind,
            targets: None,
        }
    }

    /// The egui texture holding the finished backdrop, re-rendered whenever the
    /// window changes size.
    pub fn texture(&mut self, size_in_points: egui::Vec2, pixels_per_point: f32) -> egui::TextureId {
        let width = ((size_in_points.x * pixels_per_point).round() as u32).max(1);
        let height = ((size_in_points.y * pixels_per_point).round() as u32).max(1);

        if self.targets.as_ref().map(|targets| targets.width == width && targets.height == height) != Some(true) {
            self.render(width, height, pixels_per_point);
        }

        self.targets.as_ref().expect("targets exist after render").texture_id
    }

    fn render(&mut self, width: u32, height: u32, pixels_per_point: f32) {
        let aurora_width = (width / SCALE).max(16);
        let aurora_height = (height / SCALE).max(16);

        let aurora_texture = create_texture(&self.device, aurora_width, aurora_height, wgpu::TextureFormat::Rgba16Float);
        let scratch_texture = create_texture(&self.device, aurora_width, aurora_height, wgpu::TextureFormat::Rgba16Float);
        // egui only accepts Rgba8Unorm for textures it draws.
        let output_texture = create_texture(&self.device, width, height, wgpu::TextureFormat::Rgba8Unorm);
        let view_a = aurora_texture.create_view(&Default::default());
        let view_b = scratch_texture.create_view(&Default::default());
        let view_out = output_texture.create_view(&Default::default());

        let aurora_data = aurora_uniforms(width, height, aurora_width, aurora_height, pixels_per_point);
        self.queue.write_buffer(&self.aurora_uniforms, 0, bytemuck::bytes_of(&aurora_data));

        let texel = [1.0 / aurora_width as f32, 1.0 / aurora_height as f32];
        let horizontal = BlurUniforms { dir: [1.0, 0.0], texel, sigma: SIGMA, _pad: [0.0; 3] };
        let vertical = BlurUniforms { dir: [0.0, 1.0], texel, sigma: SIGMA, _pad: [0.0; 3] };
        self.queue.write_buffer(&self.blur_uniforms_h, 0, bytemuck::bytes_of(&horizontal));
        self.queue.write_buffer(&self.blur_uniforms_v, 0, bytemuck::bytes_of(&vertical));

        let bind = |uniform: &wgpu::Buffer, view: &wgpu::TextureView| {
            self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("blur"),
                layout: &self.texture_layout,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: uniform.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(view) },
                    wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&self.sampler) },
                ],
            })
        };
        let bind_h = bind(&self.blur_uniforms_h, &view_a);
        let bind_v = bind(&self.blur_uniforms_v, &view_b);

        let composite_data = CompositeUniforms {
            // The fragment coordinate is in output pixels, so UV is one over the
            // output size. Dividing by the aurora size instead pushes UV past 1 and
            // clamps every sample to the texture edge.
            scale: [1.0 / width as f32, 1.0 / height as f32],
            _pad: [0.0; 2],
        };
        self.queue.write_buffer(&self.composite_uniforms, 0, bytemuck::bytes_of(&composite_data));

        let bind_composite = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("composite"),
            layout: &self.composite_layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: self.composite_uniforms.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&view_a) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&self.sampler) },
            ],
        });

        let mut encoder = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("glass") });

        fullscreen_pass(&mut encoder, "aurora", &view_a, |pass| {
            pass.set_pipeline(&self.aurora_pipeline);
            pass.set_bind_group(0, &self.aurora_bind, &[]);
        });
        fullscreen_pass(&mut encoder, "blur horizontal", &view_b, |pass| {
            pass.set_pipeline(&self.blur_pipeline);
            pass.set_bind_group(0, &bind_h, &[]);
        });
        fullscreen_pass(&mut encoder, "blur vertical", &view_a, |pass| {
            pass.set_pipeline(&self.blur_pipeline);
            pass.set_bind_group(0, &bind_v, &[]);
        });
        fullscreen_pass(&mut encoder, "composite", &view_out, |pass| {
            pass.set_pipeline(&self.composite_pipeline);
            pass.set_bind_group(0, &bind_composite, &[]);
        });

        self.queue.submit(Some(encoder.finish()));

        let previous = self.targets.as_ref().map(|targets| targets.texture_id);
        let mut renderer = self.renderer.write();
        let texture_id = match previous {
            Some(id) => {
                renderer.update_egui_texture_from_wgpu_texture(&self.device, &view_out, wgpu::FilterMode::Linear, id);
                id
            }
            None => renderer.register_native_texture(&self.device, &view_out, wgpu::FilterMode::Linear),
        };
        drop(renderer);

        self.targets = Some(Targets { width, height, texture_id, _textures: [aurora_texture, scratch_texture, output_texture] });
    }
}

fn build_pipeline(
    device: &wgpu::Device,
    shader: &wgpu::ShaderModule,
    layout: &wgpu::BindGroupLayout,
    format: wgpu::TextureFormat,
    label: &str,
) -> wgpu::RenderPipeline {
    let pipeline_layout =
        device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some(label), bind_group_layouts: &[Some(layout)], immediate_size: 0 });

    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(label),
        layout: Some(&pipeline_layout),
        vertex: wgpu::VertexState { module: shader, entry_point: Some("vs"), compilation_options: Default::default(), buffers: &[] },
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: Some("fs"),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState { format, blend: None, write_mask: wgpu::ColorWrites::ALL })],
        }),
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        multiview_mask: None,
        cache: None,
    })
}

fn create_texture(device: &wgpu::Device, width: u32, height: u32, format: wgpu::TextureFormat) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("glass target"),
        size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    })
}

fn fullscreen_pass(encoder: &mut wgpu::CommandEncoder, label: &str, view: &wgpu::TextureView, record: impl FnOnce(&mut wgpu::RenderPass<'_>)) {
    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some(label),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Store },
        })],
        depth_stencil_attachment: None,
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    });
    record(&mut pass);
    pass.draw(0..3, 0..1);
}

/// Ports the three `.blob-*` rules. Positions are in CSS pixels in the stylesheet,
/// so they are scaled by the pixels-per-point and by the aurora downsample.
fn aurora_uniforms(width: u32, height: u32, aurora_width: u32, aurora_height: u32, pixels_per_point: f32) -> AuroraUniforms {
    let sx = aurora_width as f32 / width as f32;
    let sy = aurora_height as f32 / height as f32;
    let px = |v: f32| v * pixels_per_point;

    // .blob-a { width/height: 620px; left: -80px; top: -230px; }
    let a = [px(230.0) * sx, px(80.0) * sy, px(310.0) * sx, 0.7 * 0.5];
    // .blob-b { width/height: 560px; left: 34%; top: 90px; }
    let b = [(0.34 * width as f32 + px(280.0)) * sx, px(90.0 + 280.0) * sy, px(280.0) * sx, 0.6 * 0.5];
    // .blob-c { width/height: 660px; right: 2%; bottom: -340px; }
    let c = [(width as f32 * 0.98 - px(330.0)) * sx, (height as f32 + px(340.0) - px(330.0)) * sy, px(330.0) * sx, 0.42 * 0.5];

    AuroraUniforms {
        size: [aurora_width as f32, aurora_height as f32],
        _pad0: [0.0; 2],
        blobs: [a, b, c],
        colors: [linear_rgba([88, 214, 255], 1.0), linear_rgba([142, 122, 255], 1.0), linear_rgba([255, 158, 122], 1.0)],
        top: linear_rgba(GRADIENT_TOP, 1.0),
        mid: linear_rgba(GRADIENT_MID, 1.0),
        bottom: linear_rgba(GRADIENT_BOTTOM, 1.0),
        global: [BACKDROP_ALPHA, 0.0, 0.0, 0.0],
    }
}

fn linear_rgba(rgb: [u8; 3], alpha: f32) -> [f32; 4] {
    [srgb_to_linear(rgb[0]), srgb_to_linear(rgb[1]), srgb_to_linear(rgb[2]), alpha]
}

fn srgb_to_linear(channel: u8) -> f32 {
    let c = channel as f32 / 255.0;
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}
