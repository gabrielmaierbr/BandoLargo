//! Componente Iced que desenha o quadro mais novo direto com WGPU.

use std::sync::Arc;
use std::time::Instant;

use iced::widget::shader;
use iced::{Rectangle, mouse, wgpu};

use crate::frame::{Frame, Shared};

pub struct Screen {
    pub shared: Arc<Shared>,
}

impl<Message> shader::Program<Message> for Screen {
    type State = ();
    type Primitive = ScreenPrimitive;

    fn draw(&self, (): &(), _cursor: mouse::Cursor, _bounds: Rectangle) -> ScreenPrimitive {
        ScreenPrimitive { shared: self.shared.clone(), frame: self.shared.latest() }
    }
}

#[derive(Debug)]
pub struct ScreenPrimitive {
    shared: Arc<Shared>,
    frame: Option<Arc<Frame>>,
}

impl shader::Primitive for ScreenPrimitive {
    type Pipeline = Pipeline;

    fn prepare(
        &self,
        pipeline: &mut Pipeline,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        bounds: &Rectangle,
        _viewport: &shader::Viewport,
    ) {
        let Some(frame) = &self.frame else { return };
        let scale = fit(frame.width, frame.height, bounds.width, bounds.height);
        queue.write_buffer(&pipeline.uniforms, 0, bytemuck::cast_slice(&scale));

        let image = pipeline.image_for(device, frame);
        if image.sequence == frame.sequence {
            return;
        }
        image.sequence = frame.sequence;
        let started = Instant::now();
        queue.write_texture(
            image.texture.as_image_copy(),
            &frame.pixels,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(frame.row_pitch),
                rows_per_image: None,
            },
            image.texture.size(),
        );
        self.shared.record_display(started.elapsed(), frame.arrived.elapsed());
    }

    fn draw(&self, pipeline: &Pipeline, pass: &mut wgpu::RenderPass<'_>) -> bool {
        if let (Some(_), Some(image)) = (&self.frame, &pipeline.image) {
            pass.set_pipeline(&pipeline.render);
            pass.set_bind_group(0, &image.bindings, &[]);
            pass.draw(0..4, 0..1);
        }
        true
    }
}

struct Image {
    texture: wgpu::Texture,
    bindings: wgpu::BindGroup,
    sequence: u64,
}

pub struct Pipeline {
    render: wgpu::RenderPipeline,
    uniforms: wgpu::Buffer,
    sampler: wgpu::Sampler,
    image_format: wgpu::TextureFormat,
    image: Option<Image>,
}

impl shader::Pipeline for Pipeline {
    fn new(device: &wgpu::Device, _queue: &wgpu::Queue, format: wgpu::TextureFormat) -> Self {
        let module = device.create_shader_module(wgpu::include_wgsl!("screen.wgsl"));
        let render = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("tela"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs_main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[],
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleStrip,
                ..wgpu::PrimitiveState::default()
            },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs_main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &[Some(format.into())],
            }),
            multiview: None,
            cache: None,
        });
        let uniforms = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("tela: proporção"),
            size: 8,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..wgpu::SamplerDescriptor::default()
        });
        // Mesma codificação do destino, para não alterar as cores.
        let image_format = if format.is_srgb() {
            wgpu::TextureFormat::Bgra8UnormSrgb
        } else {
            wgpu::TextureFormat::Bgra8Unorm
        };
        Self { render, uniforms, sampler, image_format, image: None }
    }
}

impl Pipeline {
    /// Reaproveita a textura enquanto o tamanho da captura não mudar.
    fn image_for(&mut self, device: &wgpu::Device, frame: &Frame) -> &mut Image {
        let size =
            wgpu::Extent3d { width: frame.width, height: frame.height, depth_or_array_layers: 1 };
        if self.image.as_ref().is_some_and(|image| image.texture.size() != size) {
            self.image = None;
        }
        self.image.get_or_insert_with(|| {
            let texture = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("tela: quadro"),
                size,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: self.image_format,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            });
            let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
            let bindings = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("tela"),
                layout: &self.render.get_bind_group_layout(0),
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: self.uniforms.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(&view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::Sampler(&self.sampler),
                    },
                ],
            });
            Image { texture, bindings, sequence: 0 }
        })
    }
}

/// Fração da área usada em cada eixo para caber sem distorcer.
#[allow(clippy::cast_precision_loss)]
fn fit(width: u32, height: u32, area_width: f32, area_height: f32) -> [f32; 2] {
    let image = width as f32 / height as f32;
    let area = area_width / area_height;
    if image > area { [1.0, area / image] } else { [image / area, 1.0] }
}

#[cfg(test)]
mod tests {
    use super::fit;

    #[test]
    fn keeps_aspect_ratio() {
        assert_eq!(fit(1920, 1080, 1920.0, 1080.0), [1.0, 1.0]);
        assert_eq!(fit(2000, 1000, 1000.0, 1000.0), [1.0, 0.5]);
        assert_eq!(fit(1000, 2000, 1000.0, 1000.0), [0.5, 1.0]);
    }
}
