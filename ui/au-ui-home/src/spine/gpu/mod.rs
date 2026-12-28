//! One offscreen renderer per active skeleton. Only the final frame crosses
//! back to GPUI. All device work, including waiting for the copy, runs on the
//! existing background worker. No adapter or a lost device uses the CPU path.
use super::{
    Atlas, RgbaImage,
    geometry::{Bounds, Draw},
};
use std::time::Duration;
use wgpu::*;

mod batch;
mod pipeline;
use batch::Batch;

const FORMAT: TextureFormat = TextureFormat::Rgba8Unorm;
const TIMEOUT: Duration = Duration::from_secs(2);
const OUTPUT_ROWS: u32 = 512;

pub(super) struct Renderer {
    device: Device,
    queue: Queue,
    pages: Vec<TextureView>,
    groups: std::collections::HashMap<[usize; 7], BindGroup>,
    pipelines: pipeline::Pipelines,
    target: Option<Target>,
    vertices: Buffer,
    batch: Batch,
}

struct Target {
    size: Extent3d,
    layer: TextureView,
    stencil: TextureView,
    sample: BindGroup,
    output: Texture,
    readback: Buffer,
    pitch: u32,
}

fn texture(device: &Device, size: Extent3d, usage: TextureUsages, levels: u32) -> Texture {
    device.create_texture(&TextureDescriptor {
        label: Some("lobby image"),
        size,
        mip_level_count: levels,
        sample_count: 1,
        dimension: TextureDimension::D2,
        format: FORMAT,
        usage,
        texture_binding_view_dimension: None,
        view_formats: &[],
    })
}

fn open_device(backends: Backends) -> Option<(Device, Queue)> {
    let instance = Instance::new(InstanceDescriptor {
        backends,
        ..InstanceDescriptor::new_without_display_handle()
    });
    let adapter = pollster::block_on(instance.request_adapter(&RequestAdapterOptions {
        power_preference: PowerPreference::LowPower,
        ..Default::default()
    }))
    .ok()?;
    if adapter.get_info().device_type == DeviceType::Cpu {
        return None;
    }
    pollster::block_on(adapter.request_device(&DeviceDescriptor {
        label: Some("lobby animation"),
        // DX12 reserves this heap up front. Each group needs eight views,
        // with at most 16 atlas pages, 1024 layers and 2048 emitters.
        required_limits: Limits {
            max_non_sampler_bindings: 32_768,
            ..Default::default()
        },
        memory_hints: MemoryHints::Manual {
            suballocated_device_memory_block_size: (4 << 20)..(8 << 20),
        },
        ..Default::default()
    }))
    .ok()
}

impl Renderer {
    pub(super) fn new(sheets: &mut [super::sheet::Sheet]) -> Option<Self> {
        // Avoid loading every graphics driver for one offscreen device.
        #[cfg(windows)]
        let (device, queue) = open_device(Backends::DX12).or_else(|| open_device(Backends::all() - Backends::DX12))?;
        #[cfg(not(windows))]
        let (device, queue) = open_device(Backends::all())?;
        let pipelines = pipeline::Pipelines::new(&device);
        let mut pages = Vec::new();
        let mut staged = 0;
        for sheet in sheets {
            let page = sheet.pixels()?;
            let (w, h) = page.dimensions();
            if w.max(h) > device.limits().max_texture_dimension_2d {
                return None;
            }
            let levels = (1 + w.min(h).ilog2()).min(3);
            let image = texture(
                &device,
                Extent3d {
                    width: w,
                    height: h,
                    depth_or_array_layers: 1,
                },
                TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
                levels,
            );
            let mut scaled = None;
            for level in 0..levels {
                let src = scaled.as_ref().unwrap_or(page);
                let size = Extent3d {
                    width: src.width(),
                    height: src.height(),
                    depth_or_array_layers: 1,
                };
                queue.write_texture(
                    TexelCopyTextureInfo {
                        mip_level: level,
                        ..image.as_image_copy()
                    },
                    src.as_raw(),
                    TexelCopyBufferLayout {
                        bytes_per_row: Some(size.width * 4),
                        ..Default::default()
                    },
                    size,
                );
                staged += src.len();
                // Retire staging copies during loading instead of keeping the
                // whole pack's mip chain alive until the first rendered frame.
                if staged >= 8 << 20 {
                    let submission = queue.submit([]);
                    device
                        .poll(PollType::Wait {
                            submission_index: submission,
                            timeout: Some(TIMEOUT),
                        })
                        .ok()?;
                    staged = 0;
                }
                if level + 1 < levels {
                    scaled = Some(image::imageops::thumbnail(src, size.width / 2, size.height / 2));
                }
            }
            pages.push(image.create_view(&Default::default()));
            sheet.uploaded();
        }
        let vertices = buffer(&device, 65536, BufferUsages::VERTEX | BufferUsages::COPY_DST);
        Some(Self {
            device,
            queue,
            pages,
            groups: Default::default(),
            pipelines,
            target: None,
            vertices,
            batch: Batch::default(),
        })
    }

    fn target(&self, size: Extent3d) -> Target {
        let layer = texture(
            &self.device,
            size,
            TextureUsages::RENDER_ATTACHMENT | TextureUsages::TEXTURE_BINDING,
            1,
        )
        .create_view(&Default::default());
        let stencil = self
            .device
            .create_texture(&TextureDescriptor {
                label: Some("lobby clipping mask"),
                size,
                mip_level_count: 1,
                sample_count: 1,
                dimension: TextureDimension::D2,
                format: TextureFormat::Stencil8,
                usage: TextureUsages::RENDER_ATTACHMENT | TextureUsages::TRANSIENT_ATTACHMENT,
                texture_binding_view_dimension: None,
                view_formats: &[],
            })
            .create_view(&Default::default());
        let sample = self.pipelines.bind(&self.device, [&layer; 7]);
        let output = texture(
            &self.device,
            Extent3d {
                height: size.height.min(OUTPUT_ROWS),
                ..size
            },
            TextureUsages::RENDER_ATTACHMENT | TextureUsages::COPY_SRC,
            1,
        );
        let pitch = (size.width * 4).next_multiple_of(COPY_BYTES_PER_ROW_ALIGNMENT);
        let readback = buffer(
            &self.device,
            u64::from(pitch * size.height),
            BufferUsages::COPY_DST | BufferUsages::MAP_READ,
        );
        Target {
            size,
            layer,
            stencil,
            sample,
            output,
            readback,
            pitch,
        }
    }

    pub(super) fn render(
        &mut self,
        atlas: &Atlas,
        draw: &[Draw<'_>],
        bounds: Bounds,
        height: u32,
    ) -> Option<RgbaImage> {
        let size = self.batch.prepare(atlas, draw, bounds, height)?;
        self.queue
            .write_buffer(&self.pipelines.params, 0, bytemuck::cast_slice(&self.batch.params));
        for cmd in &self.batch.commands {
            self.groups
                .entry(cmd.pages)
                .or_insert_with(|| self.pipelines.bind(&self.device, cmd.pages.map(|i| &self.pages[i])));
        }
        if self.target.as_ref().is_none_or(|t| t.size != size) {
            self.target = Some(self.target(size));
        }
        let target = self.target.as_ref()?;
        let data = bytemuck::cast_slice(&self.batch.vertices);
        if data.len() as u64 > self.vertices.size() {
            self.vertices = buffer(
                &self.device,
                data.len().next_power_of_two() as u64,
                BufferUsages::VERTEX | BufferUsages::COPY_DST,
            );
        }
        if !data.is_empty() {
            self.queue.write_buffer(&self.vertices, 0, data);
        }
        let mut encoder = self.device.create_command_encoder(&Default::default());
        {
            let mut pass = pass(&mut encoder, &target.layer, Some(&target.stencil));
            pass.set_vertex_buffer(0, self.vertices.slice(..));
            let mut active = None;
            for cmd in &self.batch.commands {
                if active != cmd.clip.as_ref() {
                    pass.set_pipeline(&self.pipelines.mask);
                    pass.set_bind_group(0, self.groups.get(&cmd.pages)?, &[]);
                    for range in active.into_iter().chain(cmd.clip.as_ref()) {
                        pass.draw(range.clone(), 0..1);
                    }
                    active = cmd.clip.as_ref();
                    pass.set_stencil_reference(u32::from(active.is_some()));
                }
                pass.set_pipeline(self.pipelines.layers.get(cmd.mode)?);
                pass.set_bind_group(0, self.groups.get(&cmd.pages)?, &[]);
                pass.draw(cmd.range.clone(), cmd.material..cmd.material + 1);
            }
        }
        // Convert strips into the same readback buffer. Only the blended
        // layer needs a full-size texture, and the frame still maps once.
        let output = target.output.create_view(&Default::default());
        for row in (0..size.height).step_by(OUTPUT_ROWS as usize) {
            let height = (size.height - row).min(OUTPUT_ROWS);
            {
                let mut pass = pass(&mut encoder, &output, None);
                pass.set_pipeline(&self.pipelines.output);
                pass.set_bind_group(0, &target.sample, &[]);
                pass.set_scissor_rect(0, 0, size.width, height);
                pass.draw(0..3, row..row + 1);
            }
            encoder.copy_texture_to_buffer(
                target.output.as_image_copy(),
                TexelCopyBufferInfo {
                    buffer: &target.readback,
                    layout: TexelCopyBufferLayout {
                        offset: u64::from(row * target.pitch),
                        bytes_per_row: Some(target.pitch),
                        ..Default::default()
                    },
                },
                Extent3d { height, ..size },
            );
        }
        let submission = self.queue.submit([encoder.finish()]);
        let (tx, rx) = std::sync::mpsc::channel();
        target.readback.slice(..).map_async(MapMode::Read, move |result| {
            let _ = tx.send(result);
        });
        self.device
            .poll(PollType::Wait {
                submission_index: submission,
                timeout: Some(TIMEOUT),
            })
            .ok()?;
        rx.recv_timeout(TIMEOUT).ok()?.ok()?;
        let width = size.width as usize * 4;
        let mut pixels = Vec::with_capacity(width * size.height as usize);
        {
            let bytes = target.readback.slice(..).get_mapped_range().ok()?;
            let pitch = target.pitch as usize;
            if pitch == width {
                pixels.extend_from_slice(&bytes);
            } else {
                for row in bytes.chunks_exact(pitch) {
                    pixels.extend_from_slice(&row[..width]);
                }
            }
        }
        target.readback.unmap();
        RgbaImage::from_raw(size.width, size.height, pixels)
    }
}

fn buffer(device: &Device, size: u64, usage: BufferUsages) -> Buffer {
    device.create_buffer(&BufferDescriptor {
        label: Some("lobby frame"),
        size,
        usage,
        mapped_at_creation: false,
    })
}

fn pass<'a>(encoder: &'a mut CommandEncoder, view: &TextureView, stencil: Option<&TextureView>) -> RenderPass<'a> {
    encoder.begin_render_pass(&RenderPassDescriptor {
        depth_stencil_attachment: stencil.map(|view| RenderPassDepthStencilAttachment {
            view,
            depth_ops: None,
            stencil_ops: Some(Operations {
                load: LoadOp::Clear(0),
                store: StoreOp::Discard,
            }),
        }),
        color_attachments: &[Some(RenderPassColorAttachment {
            view,
            resolve_target: None,
            depth_slice: None,
            ops: Operations {
                load: LoadOp::Clear(Color::TRANSPARENT),
                store: StoreOp::Store,
            },
        })],
        ..Default::default()
    })
}
