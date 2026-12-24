//! Tela e câmera: as que eu envio, para quem quer ver, e as que eu quero ver.

use crate::peer::Peer;
use std::collections::HashSet;
use std::sync::Arc;
use std::time::Instant;

use bandolargo_protocol::{Codec, Control, PeerId, Stream};

use super::Node;
use crate::feed::{Each, Feed};
use crate::snapshot::Event;

/// Com a tela junto, a câmera fica com uma parte destas da banda.
const CAMERA_PART: u32 = 4;

#[derive(Default)]
struct Mine {
    stream: Option<Stream>,
    /// Taxa desejada, em bits por segundo.
    bitrate: u32,
}

/// O que combinei com os outros. Sobrevive a quedas de conexão.
#[derive(Default)]
pub struct MyVideo {
    pub plays: Vec<Codec>,
    mine: Each<Mine>,
    /// Pessoas cuja imagem eu quero receber.
    pub watching: Each<HashSet<PeerId>>,
    /// Quem assiste à minha tela, como os outros já sabem.
    watchers: Vec<PeerId>,
}

const fn announcement(feed: Feed, stream: Option<Stream>) -> Control {
    match feed {
        Feed::Screen => Control::Sharing(stream),
        Feed::Camera => Control::Camera(stream),
    }
}

const fn wish(feed: Feed, on: bool) -> Control {
    match feed {
        Feed::Screen => Control::Watching(on),
        Feed::Camera => Control::WatchingCamera(on),
    }
}

impl Node {
    /// Conta a quem acabou de se conectar o que vale agora.
    pub(super) fn introduce_video(&mut self, id: PeerId) {
        self.send(id, &Control::Plays(self.video.plays.clone()));
        for feed in Feed::ALL {
            let stream = self.video.mine[feed].stream;
            if stream.is_some() {
                self.send(id, &announcement(feed, stream));
            }
            if self.video.watching[feed].contains(&id) {
                self.send(id, &wish(feed, true));
            }
        }
        if !self.video.watchers.is_empty() {
            self.send(id, &Control::Watchers(self.video.watchers.clone()));
        }
    }

    /// Conta a todos quem assiste à minha tela, quando muda. Só eu sei: cada um pede só a mim.
    pub(super) fn tell_watchers(&mut self) {
        let is_sharing = self.video.mine.screen.stream.is_some();
        let watches = |peer: &&Peer| is_sharing && peer.connected && peer.watches_me.screen;
        let mut now: Vec<_> = self.peers.iter().filter(watches).map(|it| it.member.id).collect();
        now.sort_unstable_by_key(|id| id.0);
        if now != self.video.watchers {
            self.broadcast(&Control::Watchers(now.clone()));
            self.video.watchers = now;
        }
    }

    pub(super) fn share(&mut self, feed: Feed, stream: Option<Stream>, bitrate: u32) {
        if self.video.mine[feed].stream != stream {
            self.broadcast(&announcement(feed, stream));
        }
        self.video.mine[feed] = Mine { stream, bitrate };
        self.tune_video(Instant::now());
        self.publish();
    }

    pub(super) fn watch(&mut self, feed: Feed, person: PeerId, on: bool) {
        let watching = &mut self.video.watching[feed];
        let changed = if on { watching.insert(person) } else { watching.remove(&person) };
        if changed {
            self.send(person, &wish(feed, on));
            self.publish();
        }
    }

    /// Quem envia responde a cada pedido com uma imagem completa, em qualquer versão.
    pub(super) fn watch_again(&mut self, feed: Feed, person: PeerId) {
        if self.video.watching[feed].contains(&person) {
            self.send(person, &wish(feed, true));
        }
    }

    pub(super) fn they_share(&mut self, feed: Feed, from: PeerId, stream: Option<Stream>) {
        let Some(peer) = self.peer(from) else { return };
        let was = std::mem::replace(&mut peer.stream[feed], stream).is_some();
        match (was, stream.is_some()) {
            (false, true) => self.board.tell(Event::ShareStarted(feed, from)),
            (true, false) => {
                peer.watchers.clear();
                self.video.watching[feed].remove(&from);
                self.board.tell(Event::ShareEnded(feed, from));
            }
            _ => {}
        }
    }

    pub(super) fn they_watch(&mut self, feed: Feed, from: PeerId, on: bool) {
        let Some(peer) = self.peer(from) else { return };
        peer.watches_me[feed] = on;
        self.tune_video(Instant::now());
        if on && self.video.mine[feed].stream.is_some() {
            self.board.tell(Event::KeyframeWanted(feed));
        }
    }

    pub(super) fn send_picture(&mut self, feed: Feed, at: u64, codec: Codec, data: &Arc<[u8]>) {
        if self.video.mine[feed].stream.is_none() {
            return;
        }
        for peer in self.peers.iter_mut().filter(|peer| peer.watches_me[feed]) {
            peer.show(feed, at, codec, data);
        }
    }

    pub(super) fn send_sound(&mut self, at: u64, packet: &[u8]) {
        if self.video.mine.screen.stream.is_none() {
            return;
        }
        for peer in self.peers.iter_mut().filter(|peer| peer.watches_me.screen) {
            peer.play(at, packet);
        }
    }

    /// Taxa que esta pessoa deveria receber de cada imagem.
    fn needs(&self, watches: Each<bool>) -> Each<u32> {
        let need = |feed: Feed| {
            let mine = &self.video.mine[feed];
            if mine.stream.is_some() && watches[feed] { mine.bitrate } else { 0 }
        };
        Each { screen: need(Feed::Screen), camera: need(Feed::Camera) }
    }

    /// Procura banda só para quem está assistindo.
    pub(super) fn tune_video(&mut self, now: Instant) {
        for index in 0..self.peers.len() {
            if self.peers[index].connected {
                let needs = self.needs(self.peers[index].watches_me);
                self.peers[index].need_video(needs.screen.saturating_add(needs.camera), now);
            }
        }
    }

    /// O vídeo é codificado uma vez só, então vale a conexão mais lenta de quem assiste.
    pub(super) fn video_limit(&self, feed: Feed) -> Option<u32> {
        self.video.mine[feed].stream?;
        let watching = self.peers.iter().filter(|peer| peer.connected && peer.watches_me[feed]);
        let limit = |peer: &crate::peer::Peer| {
            let needs = self.needs(peer.watches_me);
            let total = peer.video_limit(needs.screen.saturating_add(needs.camera));
            split(total, needs)[feed]
        };
        watching.map(limit).min()
    }
}

/// Divide a banda entre as duas imagens. A tela tem texto e movimento: precisa de mais.
fn split(total: u32, needs: Each<u32>) -> Each<u32> {
    let part = if needs.screen == 0 { total } else { total / CAMERA_PART };
    let camera = needs.camera.min(part);
    Each { screen: needs.screen.min(total - camera), camera }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn camera_never_starves_the_screen() {
        let both = Each { screen: 8_000_000, camera: 1_500_000 };
        assert_eq!(split(20_000_000, both), both);
        let slow = Each { screen: 3_000_000, camera: 1_000_000 };
        assert_eq!(split(4_000_000, both), slow);
        let alone = Each { screen: 0, camera: 1_500_000 };
        assert_eq!(split(1_200_000, alone), Each { screen: 0, camera: 1_200_000 });
    }
}
