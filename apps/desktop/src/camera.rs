//! A minha câmera: primeiro só a prévia, e depois no ar.

use std::sync::Arc;
use std::time::Instant;

use bandolargo_network::{Codec, Each, Feed, Room, Snapshot, Stream};
use bandolargo_storage::VideoFormat;
use bandolargo_video::{Camera, CameraTrouble, Device, Publisher, Quality, Screen};

use crate::sharing::{Keyframes, common, is_noticeable, share};

/// Um rosto parado pede menos que um jogo, em porcentagem da taxa da tela.
const FACE_PART: u32 = 60;

pub struct MyCamera {
    camera: Camera,
    pub screen: Arc<Screen>,
    quality: Quality,
    /// Os outros já veem.
    pub on_air: bool,
    publisher: Option<(Publisher, Vec<Codec>)>,
    /// O que os outros já sabem, e a taxa desejada.
    announced: Option<(Stream, u32)>,
    /// Última taxa pedida ao codificador.
    bitrate: u32,
    keyframes: Keyframes,
}

impl std::fmt::Debug for MyCamera {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MyCamera").field("on_air", &self.on_air).finish_non_exhaustive()
    }
}

impl MyCamera {
    /// A mesma câmera, ainda aberta, para uma chamada nova.
    pub fn moved(self) -> Self {
        Self {
            publisher: None,
            announced: None,
            bitrate: 0,
            keyframes: Keyframes::default(),
            ..self
        }
    }

    /// Liga a câmera, só para a própria pessoa.
    pub fn open(id: String, quality: Quality) -> Self {
        let screen = Arc::<Screen>::default();
        Self {
            camera: Camera::open(id, quality, screen.clone()),
            screen,
            quality,
            on_air: false,
            publisher: None,
            announced: None,
            bitrate: 0,
            keyframes: Keyframes::default(),
        }
    }

    /// O que os outros sabem dela.
    pub fn stream(&self) -> Option<Stream> {
        self.announced.map(|(stream, _)| stream)
    }

    pub fn trouble(&self) -> Option<CameraTrouble> {
        self.camera.trouble()
    }

    pub fn request_keyframe(&mut self) {
        self.keyframes.ask();
        self.send_keyframe();
    }

    fn send_keyframe(&mut self) {
        if let Some((publisher, _)) = &self.publisher
            && self.keyframes.is_due(Instant::now())
        {
            publisher.request_keyframe();
        }
    }

    /// Quanto do limite de envio ela está usando.
    pub fn usage(&self, snapshot: &Snapshot) -> u32 {
        let watching = snapshot.people.iter().filter(|person| person.watches_me.camera).count();
        let people = u32::try_from(watching).unwrap_or(0);
        if self.publisher.is_some() { self.bitrate.saturating_mul(people) } else { 0 }
    }

    /// Acompanha quem vê e a banda. Chamar várias vezes por segundo.
    pub fn tick(
        &mut self,
        snapshot: &Snapshot,
        room: &Room,
        (upload, device): (u32, &Device),
    ) -> Option<CameraTrouble> {
        if let Some(trouble) = self.trouble() {
            return Some(trouble);
        }
        if let Some(end) = self.publisher.as_ref().and_then(|(publisher, _)| publisher.ended()) {
            return Some(end.map_or(CameraTrouble::Gone, CameraTrouble::Failed));
        }
        self.send_keyframe();
        let size = self.camera.output().filter(|_| self.on_air)?;
        let watching: Vec<_> = snapshot.people.iter().filter(|it| it.watches_me.camera).collect();
        let codecs = common(VideoFormat::Automatic, &watching);
        let used = self.publisher.as_ref().and_then(|(publisher, _)| publisher.stats().codec);
        let target = self.quality.bitrate(size, used.unwrap_or(codecs[0])) / 100 * FACE_PART;
        let stream = Stream { size, fps: self.quality.fps, has_sound: false };
        if self.announced != Some((stream, target)) {
            self.announced = Some((stream, target));
            room.share(Feed::Camera, Some(stream), target);
        }
        if watching.is_empty() {
            self.publisher = None;
            return None;
        }
        let bitrate = share(target, upload, watching.len(), snapshot.video_limit.camera);
        match &self.publisher {
            Some((publisher, current)) if *current == codecs => {
                if is_noticeable(self.bitrate, bitrate) {
                    publisher.set_bitrate(bitrate);
                    self.bitrate = bitrate;
                }
            }
            _ => {
                // O anterior termina antes: algumas placas limitam os codificadores abertos.
                self.publisher = None;
                self.bitrate = bitrate;
                let media = room.media();
                let send = move |encoded: bandolargo_video::Encoded| {
                    media.picture(Feed::Camera, encoded.captured_at, encoded.codec, encoded.data);
                };
                self.publisher =
                    Publisher::camera(&self.camera, codecs.clone(), bitrate, device.clone(), send)
                        .map(|publisher| (publisher, codecs));
            }
        }
        None
    }
}

/// Divide o limite de envio. Com a tela no ar, a câmera fica com no máximo um quarto.
pub const fn budgets(upload: u32, is_sharing: bool, camera: u32) -> Each<u32> {
    Each {
        screen: upload.saturating_sub(camera),
        camera: if is_sharing { upload / 4 } else { upload },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn screen_and_camera_share_the_upload() {
        let both = budgets(40_000_000, true, 3_000_000);
        assert_eq!(both, Each { screen: 37_000_000, camera: 10_000_000 });
        assert_eq!(budgets(40_000_000, false, 0).camera, 40_000_000);
    }
}
