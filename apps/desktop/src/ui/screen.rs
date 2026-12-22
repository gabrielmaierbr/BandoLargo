//! Desenha a imagem mais nova de cada tela direto na placa de vídeo.

use std::collections::HashMap;
use std::sync::Arc;

use bandolargo_video::{Frame, Screen, adapter, import};
use iced::widget::shader;
use iced::{Element, Fill, Rectangle, mouse, wgpu};

/// Texturas abertas ao mesmo tempo por tela. Cobre todas as que o decodificador reutiliza.
const MAX_IMAGES: usize = 4;

/// A tela inteira, sem cortar nem distorcer.
pub fn view<'a, Message: 'a>(screen: Arc<Screen>) -> Element<'a, Message> {
    iced::widget::shader(Program(screen)).width(Fill).height(Fill).into()
}

struct Program(Arc<Screen>);

impl<Message> shader::Program<Message> for Program {
    type State = ();
    type Primitive = Primitive;

    fn draw(&self, (): &(), _: mouse::Cursor, _: Rectangle) -> Primitive {
        Primitive { id: self.0.id, frame: self.0.latest() }
    }
}

#[derive(Debug)]
struct Primitive {
    /// De que tela é.
    id: u64,
    frame: Option<Arc<Frame>>,
}

impl shader::Primitive for Primitive {
    type Pipeline = Pipeline;

    fn prepare(
        &self,
        pipeline: &mut Pipeline,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        bounds: &Rectangle,
        _: &shader::Viewport,
    ) {
        let Some(frame) = &self.frame else { return };
        let Pipeline { render, sampler, slots } = pipeline;
        let slot = slots.entry(self.id).or_insert_with(|| Slot::new(device));
        slot.used = true;
        let scale = fit(frame.size, (bounds.width, bounds.height));
        let bytes: Vec<u8> = scale.iter().flat_map(|value| value.to_ne_bytes()).collect();
        queue.write_buffer(&slot.uniforms, 0, &bytes);
        if slot.current.as_ref().is_some_and(|current| Arc::ptr_eq(current, frame))
            || !slot.load(device, render, sampler, frame)
        {
            return;
        }
        if let Some(previous) = slot.current.replace(frame.clone()) {
            // O último envio que leu a imagem anterior já foi feito. Solta quando ele acabar.
            queue.on_submitted_work_done(move || drop(previous));
        }
    }

    fn draw(&self, pipeline: &Pipeline, pass: &mut wgpu::RenderPass<'_>) -> bool {
        let slot = pipeline.slots.get(&self.id);
        if let Some(image) = slot.and_then(|slot| slot.images.get(slot.shown)) {
            pass.set_pipeline(&pipeline.render);
            pass.set_bind_group(0, &image.bindings, &[]);
            pass.draw(0..4, 0..1);
        }
        true
    }
}

struct Image {
    /// Identificador da textura compartilhada.
    id: u64,
    size: (u32, u32),
    bindings: wgpu::BindGroup,
}

/// O que cada tela precisa para ser desenhada.
struct Slot {
    uniforms: wgpu::Buffer,
    images: Vec<Image>,
    shown: usize,
    /// Mantém a textura reservada enquanto está à vista.
    current: Option<Arc<Frame>>,
    used: bool,
}

pub struct Pipeline {
    render: wgpu::RenderPipeline,
    sampler: wgpu::Sampler,
    slots: HashMap<u64, Slot>,
}

impl shader::Pipeline for Pipeline {
    fn new(device: &wgpu::Device, _: &wgpu::Queue, format: wgpu::TextureFormat) -> Self {
        // Quem recebe decodifica na placa que desenha a janela.
        if let Some(luid) = adapter(device) {
            Screen::set_window_adapter(luid);
        }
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
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..wgpu::SamplerDescriptor::default()
        });
        Self { render, sampler, slots: HashMap::new() }
    }

    fn trim(&mut self) {
        self.slots.retain(|_, slot| std::mem::take(&mut slot.used));
    }
}

impl Slot {
    fn new(device: &wgpu::Device) -> Self {
        let uniforms = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("tela: proporção"),
            size: 8,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Self { uniforms, images: Vec::new(), shown: 0, current: None, used: true }
    }

    /// Deixa a imagem pronta para desenhar. `false` se a textura não puder ser aberta.
    fn load(
        &mut self,
        device: &wgpu::Device,
        render: &wgpu::RenderPipeline,
        sampler: &wgpu::Sampler,
        frame: &Frame,
    ) -> bool {
        let id = frame.texture.id;
        let known = |image: &Image| image.id == id && image.size == frame.size;
        if let Some(index) = self.images.iter().position(known) {
            self.shown = index;
            return true;
        }
        let (width, height) = frame.size;
        let size = wgpu::Extent3d { width, height, depth_or_array_layers: 1 };
        let Some(texture) = import(device, &frame.texture, size) else { return false };
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let bindings = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("tela"),
            layout: &render.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: self.uniforms.as_entire_binding() },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(sampler),
                },
            ],
        });
        if self.images.len() == MAX_IMAGES {
            self.images.remove(0);
        }
        self.images.push(Image { id, size: frame.size, bindings });
        self.shown = self.images.len() - 1;
        true
    }
}

/// Fração da área usada em cada eixo para caber sem distorcer.
#[allow(clippy::cast_precision_loss)]
fn fit((width, height): (u32, u32), (area_width, area_height): (f32, f32)) -> [f32; 2] {
    let image = width as f32 / height as f32;
    let area = area_width / area_height;
    if image > area { [1.0, area / image] } else { [image / area, 1.0] }
}

#[cfg(test)]
mod tests {
    use super::fit;

    #[test]
    fn keeps_aspect_ratio() {
        assert_eq!(fit((1920, 1080), (1920.0, 1080.0)), [1.0, 1.0]);
        assert_eq!(fit((2000, 1000), (1000.0, 1000.0)), [1.0, 0.5]);
        assert_eq!(fit((1000, 2000), (1000.0, 1000.0)), [0.5, 1.0]);
    }
}
