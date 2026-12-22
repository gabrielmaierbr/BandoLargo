//! Telas e câmeras dos outros: recebe, decodifica e guarda para a janela desenhar.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};

use bandolargo_audio::Volume;
use bandolargo_network::{Feed, MediaSender, PeerId, Picture};
use bandolargo_video::{Packet, Screen, Viewer};
use tokio::sync::Notify;

/// Acorda a janela quando chega uma imagem. Várias juntas acordam uma vez só.
static ARRIVED: Notify = Notify::const_new();

pub async fn next_picture() {
    ARRIVED.notified().await;
}

#[derive(Default)]
struct Watched {
    screen: Arc<Screen>,
    volume: Volume,
    /// Só existe enquanto a tela está sendo assistida.
    viewer: Option<Viewer>,
    active: bool,
}

/// Clonar compartilha as mesmas telas.
#[derive(Clone, Default)]
pub struct Screens {
    all: Arc<Mutex<HashMap<(Feed, PeerId), Watched>>>,
    /// Só se conhece depois de a sala existir.
    media: Arc<OnceLock<MediaSender>>,
}

impl Screens {
    fn lock(&self) -> MutexGuard<'_, HashMap<(Feed, PeerId), Watched>> {
        self.all.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn connect(&self, media: MediaSender) {
        Screen::on_publish(|| ARRIVED.notify_one());
        let _ = self.media.set(media);
    }

    /// Começa ou para de decodificar. Parado, não gasta placa nem memória.
    pub fn set_active(&self, feed: Feed, person: PeerId, active: bool) {
        let mut all = self.lock();
        let watched = all.entry((feed, person)).or_default();
        if watched.active != active {
            watched.active = active;
            watched.viewer = None;
            watched.screen = Arc::default();
        }
    }

    pub fn screen(&self, feed: Feed, person: PeerId) -> Option<Arc<Screen>> {
        let all = self.lock();
        all.get(&(feed, person)).filter(|watched| watched.active).map(|it| it.screen.clone())
    }

    /// Volume do som da tela desta pessoa. Fica o mesmo se ela parar e voltar.
    pub fn volume(&self, person: PeerId) -> Volume {
        self.lock().entry((Feed::Screen, person)).or_default().volume.clone()
    }

    pub fn show(&self, feed: Feed, person: PeerId, picture: Picture) {
        let mut all = self.lock();
        // O que chega depois de parar de assistir já não interessa.
        let Some(watched) = all.get_mut(&(feed, person)).filter(|watched| watched.active) else {
            return;
        };
        let viewer = watched.viewer.get_or_insert_with(|| {
            let media = self.media.clone();
            Viewer::start(watched.screen.clone(), move || {
                if let Some(media) = media.get() {
                    media.ask_keyframe(feed, person);
                }
            })
        });
        viewer.push(Packet {
            codec: picture.codec,
            data: picture.data,
            is_keyframe: picture.is_keyframe,
            contiguous: picture.contiguous,
            captured_at: picture.captured_at,
        });
    }
}
