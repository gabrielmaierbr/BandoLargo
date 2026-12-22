//! Componente Iced que desenha o quadro mais novo direto com WGPU.

use std::sync::Arc;
use std::time::Instant;

use iced::widget::shader;
use iced::{Rectangle, mouse, wgpu};

use crate::frame::{Frame, Pixels, Shared};
#[cfg(windows)]
use crate::gpu;

/// Texturas abertas ao mesmo tempo. Cobre todas as que a captura reutiliza.
const MAX_IMAGES: usize = 4;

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
        #[cfg(windows)]
        if self.shared.adapter().is_none()
            && let Some(luid) = gpu::adapter(device)
        {
            self.shared.set_adapter(luid);
        }
        let Some(frame) = &self.frame else { return };
        let scale = fit(frame.width, frame.height, bounds.width, bounds.height);
        queue.write_buffer(&pipeline.uniforms, 0, bytemuck::cast_slice(&scale));

        if pipeline.current.as_ref().is_some_and(|current| Arc::ptr_eq(current, frame)) {
            return;
        }
        let started = Instant::now();
        if !pipeline.load(device, queue, frame) {
            self.shared.reject_gpu();
            return;
        }
        if let Some(previous) = pipeline.current.replace(frame.clone()) {
            // O último envio que leu o quadro anterior já foi feito. Solta quando ele acabar.
            queue.on_submitted_work_done(move || drop(previous));
        }
        self.shared.record_display(started.elapsed(), frame.arrived.elapsed());
    }

    fn draw(&self, pipeline: &Pipeline, pass: &mut wgpu::RenderPass<'_>) -> bool {
        if let (Some(_), Some(image)) = (&self.frame, pipeline.images.get(pipeline.shown)) {
            pass.set_pipeline(&pipeline.render);
            pass.set_bind_group(0, &image.bindings, &[]);
            pass.draw(0..4, 0..1);
        }
        true
    }
}

struct Image {
    /// Identificador da textura compartilhada, ou zero para a cópia da memória.
    id: u64,
    texture: wgpu::Texture,
    bindings: wgpu::BindGroup,
}

pub struct Pipeline {
    render: wgpu::RenderPipeline,
    uniforms: wgpu::Buffer,
    sampler: wgpu::Sampler,
    image_format: wgpu::TextureFormat,
    images: Vec<Image>,
    shown: usize,
    /// Mantém a textura reservada enquanto está na tela.
    current: Option<Arc<Frame>>,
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
        Self {
            render,
            uniforms,
            sampler,
            image_format,
            images: Vec::new(),
            shown: 0,
            current: None,
        }
    }
}

impl Pipeline {
    /// Deixa o quadro pronto para desenhar. `false` se a textura não puder ser aberta.
    fn load(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, frame: &Frame) -> bool {
        let size =
            wgpu::Extent3d { width: frame.width, height: frame.height, depth_or_array_layers: 1 };
        let id = match &frame.pixels {
            Pixels::Memory { .. } => 0,
            #[cfg(windows)]
            Pixels::Gpu(texture) => texture.id,
        };
        let index = if let Some(index) =
            self.images.iter().position(|image| image.id == id && image.texture.size() == size)
        {
            index
        } else {
            let texture = match &frame.pixels {
                Pixels::Memory { .. } => self.create_texture(device, size),
                #[cfg(windows)]
                Pixels::Gpu(shared) => {
                    // A importação não converte cores: só serve para destino sem sRGB.
                    if self.image_format != wgpu::TextureFormat::Bgra8Unorm {
                        return false;
                    }
                    let Some(texture) = gpu::import(device, shared, size) else { return false };
                    texture
                }
            };
            if self.images.len() == MAX_IMAGES {
                self.images.remove(0);
            }
            self.images.push(self.bind(device, id, texture));
            self.images.len() - 1
        };
        self.shown = index;

        if let Pixels::Memory { row_pitch, bytes } = &frame.pixels {
            queue.write_texture(
                self.images[index].texture.as_image_copy(),
                bytes,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(*row_pitch),
                    rows_per_image: None,
                },
                size,
            );
        }
        true
    }

    fn create_texture(&self, device: &wgpu::Device, size: wgpu::Extent3d) -> wgpu::Texture {
        device.create_texture(&wgpu::TextureDescriptor {
            label: Some("tela: cópia da memória"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: self.image_format,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        })
    }

    fn bind(&self, device: &wgpu::Device, id: u64, texture: wgpu::Texture) -> Image {
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let bindings = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("tela"),
            layout: &self.render.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: self.uniforms.as_entire_binding() },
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
        Image { id, texture, bindings }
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
