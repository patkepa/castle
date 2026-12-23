use super::{Model, Orbit, Vertex};
use anyhow::{Context, Result, ensure};
use wgpu::{
    util::{BufferInitDescriptor, DeviceExt},
    *,
};

const COLOR: TextureFormat = TextureFormat::Bgra8UnormSrgb;
const DEPTH: TextureFormat = TextureFormat::Depth32Float;

pub struct Renderer {
    device: Device,
    queue: Queue,
    pipeline: RenderPipeline,
}

pub struct Scene {
    vertices: Buffer,
    indices: Buffer,
    parts: Vec<(std::ops::Range<u32>, Option<usize>)>,
    materials: Vec<BindGroup>,
    center: [f32; 3],
    radius: f32,
}

impl Renderer {
    pub fn new() -> Result<Self> {
        ensure!(
            !Instance::enabled_backend_features().is_empty(),
            "No GPU backend"
        );
        let instance = Instance::default();
        let adapter = pollster::block_on(instance.request_adapter(&Default::default()))?;
        let (device, queue) =
            pollster::block_on(adapter.request_device(&DeviceDescriptor::default()))?;
        let scope = device.push_error_scope(ErrorFilter::Validation);
        let module = device.create_shader_module(include_wgsl!("preview.wgsl"));
        let attributes =
            vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x2, 3 => Float32x4];
        let pipeline = device.create_render_pipeline(&RenderPipelineDescriptor {
            label: Some("Model preview"),
            layout: None,
            vertex: VertexState {
                module: &module,
                entry_point: None,
                compilation_options: Default::default(),
                buffers: &[Some(VertexBufferLayout {
                    array_stride: size_of::<Vertex>() as u64,
                    step_mode: VertexStepMode::Vertex,
                    attributes: &attributes,
                })],
            },
            primitive: Default::default(),
            depth_stencil: Some(DepthStencilState {
                format: DEPTH,
                depth_write_enabled: Some(true),
                depth_compare: Some(CompareFunction::Less),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            fragment: Some(FragmentState {
                module: &module,
                entry_point: None,
                compilation_options: Default::default(),
                targets: &[Some(COLOR.into())],
            }),
            multiview_mask: None,
            cache: None,
        });
        if let Some(error) = pollster::block_on(scope.pop()) {
            anyhow::bail!("{error}");
        }
        Ok(Self {
            device,
            queue,
            pipeline,
        })
    }

    fn buffer(&self, contents: &[u8], usage: BufferUsages) -> Buffer {
        self.device.create_buffer_init(&BufferInitDescriptor {
            label: None,
            contents,
            usage,
        })
    }

    pub fn upload(&self, model: Model) -> Result<Scene> {
        let (center, radius) = model.bounds()?;
        let sampler = self.device.create_sampler(&SamplerDescriptor {
            address_mode_u: AddressMode::Repeat,
            address_mode_v: AddressMode::Repeat,
            mag_filter: FilterMode::Linear,
            min_filter: FilterMode::Linear,
            ..Default::default()
        });
        let white = image::RgbaImage::from_pixel(1, 1, image::Rgba([255; 4]));
        let materials = std::iter::once(white)
            .chain(model.textures)
            .map(|image| {
                let texture = self.device.create_texture_with_data(
                    &self.queue,
                    &descriptor(
                        image.width(),
                        image.height(),
                        TextureFormat::Rgba8UnormSrgb,
                        TextureUsages::TEXTURE_BINDING,
                    ),
                    Default::default(),
                    image.as_raw(),
                );
                self.device.create_bind_group(&BindGroupDescriptor {
                    label: None,
                    layout: &self.pipeline.get_bind_group_layout(1),
                    entries: &[
                        BindGroupEntry {
                            binding: 0,
                            resource: BindingResource::TextureView(
                                &texture.create_view(&Default::default()),
                            ),
                        },
                        BindGroupEntry {
                            binding: 1,
                            resource: BindingResource::Sampler(&sampler),
                        },
                    ],
                })
            })
            .collect();
        Ok(Scene {
            center,
            radius,
            materials,
            parts: model.parts,
            vertices: self.buffer(bytemuck::cast_slice(&model.vertices), BufferUsages::VERTEX),
            indices: self.buffer(bytemuck::cast_slice(&model.indices), BufferUsages::INDEX),
        })
    }

    /// Render tightly packed BGRA pixels. Call off the UI thread.
    pub fn frame(&self, scene: &Scene, view: Orbit, width: u32, height: u32) -> Result<Vec<u8>> {
        ensure!(
            (1..=2048).contains(&width) && (1..=2048).contains(&height),
            "Invalid frame size"
        );
        let [x, y, z] = scene.center;
        let scale = view.zoom * width.min(height) as f32;
        let camera = [
            x,
            y,
            z,
            scene.radius,
            view.yaw,
            view.pitch,
            scale / width as f32,
            scale / height as f32,
        ];
        let uniform = self.buffer(bytemuck::cast_slice(&camera), BufferUsages::UNIFORM);
        let group = self.device.create_bind_group(&BindGroupDescriptor {
            label: None,
            layout: &self.pipeline.get_bind_group_layout(0),
            entries: &[BindGroupEntry {
                binding: 0,
                resource: uniform.as_entire_binding(),
            }],
        });
        let color = self.device.create_texture(&descriptor(
            width,
            height,
            COLOR,
            TextureUsages::RENDER_ATTACHMENT | TextureUsages::COPY_SRC,
        ));
        let depth = self.device.create_texture(&descriptor(
            width,
            height,
            DEPTH,
            TextureUsages::RENDER_ATTACHMENT,
        ));
        let mut encoder = self.device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_render_pass(&RenderPassDescriptor {
                color_attachments: &[Some(RenderPassColorAttachment {
                    view: &color.create_view(&Default::default()),
                    depth_slice: None,
                    resolve_target: None,
                    ops: Operations {
                        load: LoadOp::Clear(Color::TRANSPARENT),
                        store: StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(RenderPassDepthStencilAttachment {
                    view: &depth.create_view(&Default::default()),
                    depth_ops: Some(Operations {
                        load: LoadOp::Clear(1.),
                        store: StoreOp::Discard,
                    }),
                    stencil_ops: None,
                }),
                ..Default::default()
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &group, &[]);
            pass.set_vertex_buffer(0, scene.vertices.slice(..));
            pass.set_index_buffer(scene.indices.slice(..), IndexFormat::Uint32);
            for (range, texture) in &scene.parts {
                pass.set_bind_group(1, &scene.materials[texture.map_or(0, |i| i + 1)], &[]);
                pass.draw_indexed(range.clone(), 0, 0..1);
            }
        }
        let stride = (width * 4).next_multiple_of(COPY_BYTES_PER_ROW_ALIGNMENT);
        let output = self.device.create_buffer(&BufferDescriptor {
            label: None,
            size: u64::from(stride * height),
            usage: BufferUsages::COPY_DST | BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        encoder.copy_texture_to_buffer(
            color.as_image_copy(),
            TexelCopyBufferInfo {
                buffer: &output,
                layout: TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(stride),
                    rows_per_image: None,
                },
            },
            color.size(),
        );
        self.queue.submit([encoder.finish()]);
        let (tx, rx) = std::sync::mpsc::channel();
        output.map_async(MapMode::Read, .., move |r| {
            let _ = tx.send(r);
        });
        self.device
            .poll(PollType::wait_indefinitely())
            .context("GPU readback")?;
        rx.recv()??;
        let mapped = output.get_mapped_range(..)?;
        let mut pixels = Vec::with_capacity((width * height * 4) as usize);
        for row in mapped.chunks_exact(stride as usize) {
            pixels.extend_from_slice(&row[..width as usize * 4]);
        }
        Ok(pixels)
    }
}

fn descriptor(
    width: u32,
    height: u32,
    format: TextureFormat,
    usage: TextureUsages,
) -> TextureDescriptor<'static> {
    TextureDescriptor {
        label: None,
        size: Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: TextureDimension::D2,
        format,
        usage,
        texture_binding_view_dimension: None,
        view_formats: &[],
    }
}
