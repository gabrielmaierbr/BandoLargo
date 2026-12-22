//! Telas: a que eu compartilho, para quem quer ver, e as que eu quero ver.

use std::collections::HashSet;
use std::sync::Arc;
use std::time::Instant;

use bandolargo_protocol::{Codec, Control, PeerId, Stream};

use super::Node;
use crate::snapshot::Event;

/// O que combinei com os outros. Sobrevive a quedas de conexão.
#[derive(Default)]
pub struct MyScreen {
    pub plays: Vec<Codec>,
    stream: Option<Stream>,
    /// Taxa desejada, em bits por segundo.
    bitrate: u32,
    /// Pessoas cuja tela eu quero receber.
    pub watching: HashSet<PeerId>,
}

impl Node {
    /// Conta a quem acabou de se conectar o que vale agora.
    pub(super) fn introduce_screen(&mut self, id: PeerId) {
        self.send(id, &Control::Plays(self.screen.plays.clone()));
        if self.screen.stream.is_some() {
            self.send(id, &Control::Sharing(self.screen.stream));
        }
        if self.screen.watching.contains(&id) {
            self.send(id, &Control::Watching(true));
        }
    }

    pub(super) fn share(&mut self, stream: Option<Stream>, bitrate: u32) {
        if self.screen.stream != stream {
            self.broadcast(&Control::Sharing(stream));
        }
        (self.screen.stream, self.screen.bitrate) = (stream, bitrate);
        self.tune_video(Instant::now());
        self.publish();
    }

    pub(super) fn watch(&mut self, person: PeerId, on: bool) {
        let changed = if on {
            self.screen.watching.insert(person)
        } else {
            self.screen.watching.remove(&person)
        };
        if changed {
            self.send(person, &Control::Watching(on));
            self.publish();
        }
    }

    pub(super) fn they_share(&mut self, from: PeerId, stream: Option<Stream>) {
        let Some(peer) = self.peer(from) else { return };
        let was = std::mem::replace(&mut peer.stream, stream).is_some();
        match (was, stream.is_some()) {
            (false, true) => self.board.tell(Event::ShareStarted(from)),
            (true, false) => {
                self.screen.watching.remove(&from);
                self.board.tell(Event::ShareEnded(from));
            }
            _ => {}
        }
    }

    pub(super) fn they_watch(&mut self, from: PeerId, on: bool) {
        let Some(peer) = self.peer(from) else { return };
        peer.watches_me = on;
        self.tune_video(Instant::now());
        if on && self.screen.stream.is_some() {
            self.board.tell(Event::KeyframeWanted);
        }
    }

    pub(super) fn send_picture(&mut self, at: u64, codec: Codec, data: &Arc<[u8]>) {
        if self.screen.stream.is_none() {
            return;
        }
        for peer in self.peers.iter_mut().filter(|peer| peer.watches_me) {
            peer.show(at, codec, data);
        }
    }

    pub(super) fn send_sound(&mut self, at: u64, packet: &[u8]) {
        if self.screen.stream.is_none() {
            return;
        }
        for peer in self.peers.iter_mut().filter(|peer| peer.watches_me) {
            peer.play(at, packet);
        }
    }

    /// Procura banda só para quem está assistindo.
    pub(super) fn tune_video(&mut self, now: Instant) {
        let bitrate = if self.screen.stream.is_some() { self.screen.bitrate } else { 0 };
        for peer in self.peers.iter_mut().filter(|peer| peer.connected) {
            peer.need_video(if peer.watches_me { bitrate } else { 0 }, now);
        }
    }

    /// O vídeo é codificado uma vez só, então vale a conexão mais lenta de quem assiste.
    pub(super) fn video_limit(&self) -> Option<u32> {
        self.screen.stream?;
        let watching = self.peers.iter().filter(|peer| peer.connected && peer.watches_me);
        watching.map(|peer| peer.video_limit(self.screen.bitrate)).min()
    }
}
