//! Para os testes: um programa que mostra um vídeo pelo PipeWire, como faz o ambiente gráfico.

use std::rc::Rc;
use std::sync::mpsc::channel;
use std::thread;
use std::time::Duration;

use pipewire as pw;
use pw::spa;
use spa::param::ParamType;
use spa::param::format::{FormatProperties, MediaSubtype, MediaType};
use spa::param::video::VideoFormat;
use spa::pod::{Object, Pod, Property, Value, object, property};
use spa::utils::{Direction, Fraction, Rectangle, SpaTypes};

use super::cast::serialize;

pub const SIZE: (u32, u32) = (1280, 720);

/// Cor de cada metade, que muda com o tempo na da esquerda.
fn paint(bytes: &mut [u8], index: u32) {
    let stride = SIZE.0 as usize * 4;
    for (y, line) in bytes.chunks_exact_mut(stride).enumerate() {
        for (x, pixel) in line.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let moving = ((x as u32 + index * 8) / 32 + y as u32 / 32) % 2 * 200;
            *pixel = if x < 640 { [moving as u8, 40, 40, 255] } else { [0, 0, 220, 255] };
        }
    }
}

/// Começa a mostrar e devolve o número do nó. Continua até o teste acabar.
pub fn show() -> u32 {
    let (sender, node) = channel();
    thread::spawn(move || {
        pw::init();
        let mainloop = pw::main_loop::MainLoopRc::new(None).unwrap();
        let context = pw::context::ContextRc::new(&mainloop, None).unwrap();
        let core = context.connect_rc(None).unwrap();
        let properties = pw::properties::properties! {
            *pw::keys::MEDIA_CLASS => "Video/Source",
            *pw::keys::NODE_NAME => "prova",
        };
        let stream = pw::stream::StreamRc::new(core, "prova", properties).unwrap();
        let mut sender = Some(sender);
        let _listener = stream
            .add_local_listener_with_user_data(0_u32)
            .state_changed(move |stream, _, _, new| {
                println!("fonte: {new:?}");
                if matches!(new, pw::stream::StreamState::Paused)
                    && let Some(sender) = sender.take()
                {
                    sender.send(stream.node_id()).unwrap();
                }
            })
            .param_changed(|stream, _, id, param| {
                if id != ParamType::Format.as_raw() || param.is_none() {
                    return;
                }
                let stride = SIZE.0 as i32 * 4;
                let number = |key, value| Property::new(key, Value::Int(value));
                let buffers = serialize(Object {
                    type_: SpaTypes::ObjectParamBuffers.as_raw(),
                    id: ParamType::Buffers.as_raw(),
                    properties: vec![
                        number(spa::sys::SPA_PARAM_BUFFERS_buffers, 4),
                        number(spa::sys::SPA_PARAM_BUFFERS_blocks, 1),
                        number(spa::sys::SPA_PARAM_BUFFERS_size, stride * SIZE.1 as i32),
                        number(spa::sys::SPA_PARAM_BUFFERS_stride, stride),
                    ],
                });
                let buffers = buffers.unwrap();
                stream.update_params(&mut [Pod::from_bytes(&buffers).unwrap()]).unwrap();
            })
            .process(|stream, index| {
                let Some(mut buffer) = stream.dequeue_buffer() else { return };
                let data = &mut buffer.datas_mut()[0];
                if let Some(bytes) = data.data() {
                    paint(bytes, *index);
                }
                let stride = SIZE.0 as i32 * 4;
                *data.chunk_mut().offset_mut() = 0;
                *data.chunk_mut().stride_mut() = stride;
                *data.chunk_mut().size_mut() = SIZE.0 * SIZE.1 * 4;
                *index += 1;
            })
            .register()
            .unwrap();
        let format = serialize(object!(
            SpaTypes::ObjectParamFormat,
            ParamType::EnumFormat,
            property!(FormatProperties::MediaType, Id, MediaType::Video),
            property!(FormatProperties::MediaSubtype, Id, MediaSubtype::Raw),
            property!(FormatProperties::VideoFormat, Id, VideoFormat::BGRx),
            property!(
                FormatProperties::VideoSize,
                Rectangle,
                Rectangle { width: SIZE.0, height: SIZE.1 }
            ),
            property!(FormatProperties::VideoFramerate, Fraction, Fraction { num: 60, denom: 1 }),
        ));
        let format = format.unwrap();
        stream
            .connect(
                Direction::Output,
                None,
                pw::stream::StreamFlags::DRIVER | pw::stream::StreamFlags::MAP_BUFFERS,
                &mut [Pod::from_bytes(&format).unwrap()],
            )
            .unwrap();
        let pulse = Rc::new(stream.clone());
        let timer = mainloop.loop_().add_timer(move |_| {
            // Sem ninguém assistindo, não há o que fazer.
            let _ = pulse.trigger_process();
        });
        let each = Some(Duration::from_micros(16_667));
        timer.update_timer(Some(Duration::from_millis(10)), each).into_result().unwrap();
        mainloop.run();
    });
    node.recv_timeout(Duration::from_secs(5)).expect("a fonte não começou")
}
