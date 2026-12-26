use super::*;

pub(super) struct Pipelines {
    pub layers: [RenderPipeline; 4],
    pub mask: RenderPipeline,
    pub output: RenderPipeline,
    layout: BindGroupLayout,
    sampler: Sampler,
}

impl Pipelines {
    pub fn new(device: &Device) -> Self {
        let layout = device.create_bind_group_layout(&BindGroupLayoutDescriptor {
            label: Some("lobby atlas"),
            entries: &[
                BindGroupLayoutEntry {
                    binding: 0,
                    visibility: ShaderStages::FRAGMENT,
                    ty: BindingType::Texture {
                        sample_type: TextureSampleType::Float { filterable: true },
                        view_dimension: TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                BindGroupLayoutEntry {
                    binding: 1,
                    visibility: ShaderStages::FRAGMENT,
                    ty: BindingType::Sampler(SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let shader = device.create_shader_module(include_wgsl!("skin.wgsl"));
        let attributes = vertex_attr_array![0=>Float32x4,1=>Float32x4,2=>Float32x4];
        let buffers = [Some(VertexBufferLayout {
            array_stride: 48,
            step_mode: VertexStepMode::Vertex,
            attributes: &attributes,
        })];
        let create = |blend: Option<BlendState>, masking: bool| {
            let layer = blend.is_some();
            device.create_render_pipeline(&RenderPipelineDescriptor {
                label: Some("lobby animation"),
                layout: Some(&pipeline_layout),
                vertex: VertexState {
                    module: &shader,
                    entry_point: Some(if layer { "vertex" } else { "screen" }),
                    buffers: if layer { &buffers } else { &[] },
                    compilation_options: Default::default(),
                },
                fragment: Some(FragmentState {
                    module: &shader,
                    entry_point: Some(if layer { "shade" } else { "output_pixel" }),
                    targets: &[Some(ColorTargetState {
                        format: FORMAT,
                        blend,
                        write_mask: if masking {
                            ColorWrites::empty()
                        } else {
                            ColorWrites::ALL
                        },
                    })],
                    compilation_options: Default::default(),
                }),
                primitive: Default::default(),
                depth_stencil: layer.then(|| {
                    let face = if masking {
                        StencilFaceState {
                            pass_op: StencilOperation::Invert,
                            ..Default::default()
                        }
                    } else {
                        StencilFaceState {
                            compare: CompareFunction::Equal,
                            ..Default::default()
                        }
                    };
                    DepthStencilState {
                        format: TextureFormat::Stencil8,
                        depth_write_enabled: None,
                        depth_compare: None,
                        stencil: StencilState {
                            front: face,
                            back: face,
                            read_mask: 1,
                            write_mask: 1,
                        },
                        bias: Default::default(),
                    }
                }),
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            })
        };
        let plus = BlendComponent {
            src_factor: BlendFactor::One,
            dst_factor: BlendFactor::One,
            operation: BlendOperation::Add,
        };
        let layers = [
            create(Some(BlendState::PREMULTIPLIED_ALPHA_BLENDING), false),
            create(
                Some(BlendState {
                    color: plus,
                    alpha: plus,
                }),
                false,
            ),
            create(
                Some(BlendState {
                    color: BlendComponent {
                        src_factor: BlendFactor::Dst,
                        dst_factor: BlendFactor::OneMinusSrcAlpha,
                        ..plus
                    },
                    alpha: BlendComponent::OVER,
                }),
                false,
            ),
            create(
                Some(BlendState {
                    color: BlendComponent {
                        dst_factor: BlendFactor::OneMinusSrc,
                        ..plus
                    },
                    alpha: BlendComponent::OVER,
                }),
                false,
            ),
        ];
        let output = create(None, false);
        let mask = create(Some(BlendState::REPLACE), true);
        let sampler = device.create_sampler(&SamplerDescriptor {
            mag_filter: FilterMode::Linear,
            min_filter: FilterMode::Linear,
            mipmap_filter: MipmapFilterMode::Linear,
            ..Default::default()
        });
        Self {
            layers,
            mask,
            output,
            layout,
            sampler,
        }
    }

    pub fn bind(&self, device: &Device, view: &TextureView) -> BindGroup {
        device.create_bind_group(&BindGroupDescriptor {
            label: None,
            layout: &self.layout,
            entries: &[
                BindGroupEntry {
                    binding: 0,
                    resource: BindingResource::TextureView(view),
                },
                BindGroupEntry {
                    binding: 1,
                    resource: BindingResource::Sampler(&self.sampler),
                },
            ],
        })
    }
}
