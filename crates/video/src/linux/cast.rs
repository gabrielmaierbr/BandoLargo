//! Recebe a tela pelo PipeWire.

use std::cell::{Cell, RefCell};
use std::os::fd::OwnedFd;
use std::rc::Rc;
use std::thread;

use pipewire as pw;
use pw::spa;
use spa::buffer::meta::MetaVideoCrop;
use spa::param::ParamType;
use spa::param::format::{FormatProperties, MediaSubtype, MediaType};
use spa::param::video::{VideoFormat, VideoInfoRaw};
use spa::pod::serialize::PodSerializer;
use spa::pod::{Object, Pod, Property, Value, object, property};
use spa::utils::{Direction, Fraction, Rectangle, SpaTypes};

use super::picture::{Order, Raw};
use crate::Result;

/// De onde a imagem vem.
pub struct Origin {
    /// Ligação que o sistema abriu para o que a pessoa escolheu. Sem ela, a comum.
    pub remote: Option<OwnedFd>,
    pub node: u32,
}

/// Captura em andamento. Descartar encerra.
pub struct Cast(pw::channel::Sender<()>);

impl Drop for Cast {
    fn drop(&mut self) {
        let _ = self.0.send(());
    }
}

impl Cast {
    /// `on_frame` roda na thread do PipeWire e precisa ser breve: a imagem é do sistema. Ele é
    /// descartado quando a captura acaba, por pedido, porque a janela fechou ou por uma falha.
    pub fn start(origin: Origin, fps: u32, on_frame: impl FnMut(Raw<'_>) + Send + 'static) -> Self {
        let (quit, quitting) = pw::channel::channel();
        thread::spawn(move || {
            if let Err(error) = run(origin, fps, quitting, on_frame) {
                // Para quem abriu o programa por um terminal.
                eprintln!("captura de tela: {error}");
            }
        });
        Self(quit)
    }
}

struct State<F> {
    format: VideoInfoRaw,
    on_frame: F,
}

fn run(
    origin: Origin,
    fps: u32,
    quitting: pw::channel::Receiver<()>,
    on_frame: impl FnMut(Raw<'_>) + 'static,
) -> Result<()> {
    pw::init();
    let mainloop = pw::main_loop::MainLoopRc::new(None)?;
    let context = pw::context::ContextRc::new(&mainloop, None)?;
    let core = match origin.remote {
        Some(remote) => context.connect_fd_rc(remote, None)?,
        None => context.connect_rc(None)?,
    };
    let quit = mainloop.clone();
    let _quitting = quitting.attach(mainloop.loop_(), move |()| quit.quit());

    let stream = pw::stream::StreamBox::new(
        &core,
        "BandoLargo",
        pw::properties::properties! {
            *pw::keys::MEDIA_TYPE => "Video",
            *pw::keys::MEDIA_CATEGORY => "Capture",
            *pw::keys::MEDIA_ROLE => "Screen",
        },
    )?;
    let stop = mainloop.clone();
    let started = Rc::new(Cell::new(false));
    let failure = Rc::new(RefCell::new(None));
    let failed = failure.clone();
    let state = State { format: VideoInfoRaw::default(), on_frame };
    let _listener = stream
        .add_local_listener_with_user_data(state)
        .state_changed(move |_, _, _, new| {
            use pw::stream::StreamState::{Error, Paused, Streaming, Unconnected};
            match new {
                Paused | Streaming => started.set(true),
                Error(reason) => {
                    *failed.borrow_mut() = Some(reason);
                    stop.quit();
                }
                // A janela fechou.
                Unconnected if started.get() => stop.quit(),
                _ => {}
            }
        })
        .param_changed(|stream, state, id, param| {
            let Some(param) = param.filter(|_| id == ParamType::Format.as_raw()) else { return };
            if state.format.parse(param).is_ok()
                && let Ok(bytes) = wanted_metadata()
                && let Some(pod) = Pod::from_bytes(&bytes)
            {
                // Sem isto, uma janela viria com o espaço vazio em volta dela.
                let _ = stream.update_params(&mut [pod]);
            }
        })
        .process(|stream, state| {
            // Só a mais nova interessa. As outras voltam ao sistema.
            let mut newest = None;
            while let Some(buffer) = stream.dequeue_buffer() {
                newest = Some(buffer);
            }
            let Some(mut buffer) = newest else { return };
            let crop = buffer
                .find_meta::<MetaVideoCrop>()
                .map(MetaVideoCrop::meta_region)
                .filter(|region| region.is_valid())
                .map(|region| (region.position(), region.size()));
            let Some(data) = buffer.datas_mut().first_mut() else { return };
            let (offset, len) = (data.chunk().offset() as usize, data.chunk().size() as usize);
            let stride = data.chunk().stride();
            let size = (state.format.size().width, state.format.size().height);
            let order = match state.format.format() {
                VideoFormat::BGRx | VideoFormat::BGRA => Order::Bgrx,
                _ => Order::Rgbx,
            };
            // Sem dados: só o cursor mudou.
            let Some(bytes) = data.data().filter(|_| len > 0) else { return };
            let Some(bytes) = bytes.get(offset..(offset + len).min(bytes.len())) else { return };
            let pitch = usize::try_from(stride).ok().filter(|pitch| *pitch > 0);
            let raw = Raw { data: bytes, pitch: pitch.unwrap_or(size.0 as usize * 4), size, order };
            if !raw.is_whole() {
                return;
            }
            let raw = match crop {
                Some((from, part)) => {
                    let (x, y) = (from.x.max(0).unsigned_abs(), from.y.max(0).unsigned_abs());
                    if part.width == 0
                        || part.height == 0
                        || x + part.width > size.0
                        || y + part.height > size.1
                    {
                        raw
                    } else {
                        raw.crop((x, y, part.width, part.height))
                    }
                }
                None => raw,
            };
            (state.on_frame)(raw);
        })
        .register()?;

    let bytes = wanted_format(fps)?;
    let pod = Pod::from_bytes(&bytes).ok_or("formato de captura inválido")?;
    stream.connect(
        Direction::Input,
        Some(origin.node),
        pw::stream::StreamFlags::AUTOCONNECT | pw::stream::StreamFlags::MAP_BUFFERS,
        &mut [pod],
    )?;
    mainloop.run();
    failure.take().map_or(Ok(()), |reason: String| Err(reason.into()))
}

pub(super) fn serialize(object: Object) -> Result<Vec<u8>> {
    let written =
        PodSerializer::serialize(std::io::Cursor::new(Vec::new()), &Value::Object(object));
    Ok(written.map_err(|_| "formato de captura inválido")?.0.into_inner())
}

/// Qualquer tamanho, em quatro bytes por ponto, pela memória comum.
fn wanted_format(fps: u32) -> Result<Vec<u8>> {
    serialize(object!(
        SpaTypes::ObjectParamFormat,
        ParamType::EnumFormat,
        property!(FormatProperties::MediaType, Id, MediaType::Video),
        property!(FormatProperties::MediaSubtype, Id, MediaSubtype::Raw),
        property!(
            FormatProperties::VideoFormat,
            Choice,
            Enum,
            Id,
            VideoFormat::BGRx,
            VideoFormat::BGRx,
            VideoFormat::BGRA,
            VideoFormat::RGBx,
            VideoFormat::RGBA
        ),
        property!(
            FormatProperties::VideoSize,
            Choice,
            Range,
            Rectangle,
            Rectangle { width: 1920, height: 1080 },
            Rectangle { width: 1, height: 1 },
            Rectangle { width: 16384, height: 16384 }
        ),
        // Zero à esquerda: o sistema só manda quando algo muda.
        property!(
            FormatProperties::VideoFramerate,
            Choice,
            Range,
            Fraction,
            Fraction { num: fps, denom: 1 },
            Fraction { num: 0, denom: 1 },
            Fraction { num: 1000, denom: 1 }
        ),
    ))
}

/// Pede que cada imagem diga que parte dela é a janela.
fn wanted_metadata() -> Result<Vec<u8>> {
    let size = i32::try_from(size_of::<spa::sys::spa_meta_region>())?;
    serialize(Object {
        type_: SpaTypes::ObjectParamMeta.as_raw(),
        id: ParamType::Meta.as_raw(),
        properties: vec![
            Property::new(
                spa::sys::SPA_PARAM_META_type,
                Value::Id(spa::utils::Id(spa::sys::SPA_META_VideoCrop)),
            ),
            Property::new(spa::sys::SPA_PARAM_META_size, Value::Int(size)),
        ],
    })
}
