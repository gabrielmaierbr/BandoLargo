//! Avisos entre programas já conectados, pelo canal de dados.

use std::net::SocketAddr;

use serde::{Deserialize, Serialize};

use crate::file::FileNote;
use crate::mood::Presence;
use crate::roster::{Badge, Roster};
use crate::who::PublicKey;

/// Nenhuma mensagem legítima chega perto disto.
const MAX_MESSAGE: usize = 64 * 1024;

/// Identifica uma pessoa dentro da sala, sorteado pelo anfitrião.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct PeerId(pub u32);

/// Os endereços de alguém, contados só a quem ela escolheu e que a escolheu também.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ways {
    /// Nas redes em que o computador está.
    pub own: Vec<SocketAddr>,
    /// Como a internet vê a placa principal. Mais de um quer dizer que a rede troca de porta.
    pub seen: Vec<SocketAddr>,
    /// E as outras placas.
    pub aside: Vec<SocketAddr>,
}

impl Ways {
    /// Mais que isto em cada lista não ajuda, e só faria bater em portas alheias.
    pub const MOST: usize = 8;
}

impl PeerId {
    /// # Errors
    /// Quando o sistema não consegue sortear.
    pub fn random() -> Result<Self, getrandom::Error> {
        getrandom::u32().map(Self)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Member {
    pub id: PeerId,
    pub name: String,
    /// Onde esta pessoa atenderia a porta se virasse anfitriã.
    #[serde(default)]
    pub addresses: Vec<SocketAddr>,
}

/// Formato de vídeo.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Codec {
    H264,
    Av1,
}

/// Quem pode guardar a sala e abri-la outro dia. Escolha de quem a criou.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Keeping {
    /// Como nas versões até a 0.6.0.
    #[default]
    Everyone,
    /// Os outros só entram com ela aberta.
    Owner,
    Nobody,
}

/// Tela que alguém está compartilhando.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stream {
    pub size: (u32, u32),
    pub fps: u32,
    /// Vai junto o som do computador ou da janela.
    pub has_sound: bool,
}

/// Assinatura de uma mensagem ou arquivo, e o que quem recebe não teria como saber.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Signed {
    /// Milésimos desde 1970, no relógio de quem escreveu.
    pub at: u64,
    pub room: String,
    /// Em particular, para quem tem esta chave.
    pub to: Option<PublicKey>,
    /// Em hexadecimal.
    pub signature: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Control {
    /// Hora de quem pergunta.
    Ping(u64),
    /// Hora da pergunta e hora de quem responde.
    Pong(u64, u64),
    /// Microfone mudo e áudio total desligado de quem envia.
    Muted {
        mic: bool,
        all: bool,
    },
    /// Quem envia começou ou parou de falar. Só vai a quem desligou o áudio total, que não recebe
    /// som nenhum e assim não teria como saber. Desde a 0.15.4.
    Speaking(bool),
    /// Formatos de vídeo que o computador de quem envia consegue mostrar.
    Plays(Vec<Codec>),
    /// O que quem envia está compartilhando.
    Sharing(Option<Stream>),
    /// Quem envia quer, ou não quer mais, receber a sua tela.
    Watching(bool),
    /// Quem está assistindo à tela de quem envia, para todos saberem. Desde a 0.15.2.
    Watchers(Vec<PeerId>),
    /// A câmera de quem envia está ligada. Nunca tem som.
    Camera(Option<Stream>),
    /// Quem envia quer, ou não quer mais, receber a sua câmera.
    WatchingCamera(bool),
    /// Mensagem escrita. O número cresce a cada uma, para quem recebe reconhecer as repetidas.
    Say {
        number: u32,
        text: String,
        /// Só para quem a recebe, e não para a sala toda.
        private: bool,
        /// Falta nas versões até a 0.8.0.
        #[serde(default)]
        signed: Option<Signed>,
    },
    /// O que há no link da mensagem com este número, já mandada.
    Preview {
        number: u32,
        link: String,
        title: String,
        /// JPEG pequeno, em base64. Vazio, não há.
        picture: String,
    },
    /// Recebi as suas mensagens até este número.
    Heard(u32),
    /// Sobre um arquivo.
    File(FileNote),
    /// Quem está na sala, na ordem de chegada. Só vale vindo do anfitrião.
    Members(Vec<Member>),
    /// Proposta de conexão direta entre dois convidados, levada pelo anfitrião. A resposta repete
    /// o número da proposta, para uma atrasada não se confundir com outra.
    Offer {
        from: PeerId,
        to: PeerId,
        attempt: u32,
        sdp: String,
    },
    Answer {
        from: PeerId,
        to: PeerId,
        attempt: u32,
        sdp: String,
    },
    /// O anfitrião encerrou a sala para todos.
    Closed,
    /// Saí por vontade própria.
    Bye,
    /// O anfitrião tirou você da sala.
    Removed,
    /// Senha para voltar à sala depois de uma queda. Só vale vinda do anfitrião.
    Pass(String),
    /// Convite atual, para qualquer um poder chamar mais gente. Só vale vindo do anfitrião.
    Invite(String),
    /// O que a sala tem de seu. Só vale vindo do anfitrião. As versões antigas não mandam `keeping`.
    Room {
        name: String,
        owner: Option<PublicKey>,
        #[serde(default)]
        keeping: Keeping,
    },
    /// Foto de quem envia, em base64. Vazia, não há.
    Photo(String),
    /// Uma parte da versão animada da foto, em base64, depois da parada. As versões até a 0.9.0 a
    /// ignoram, e ficam com a parada.
    Motion {
        part: u8,
        of: u8,
        data: String,
    },
    /// A imagem larga que fica atrás da foto no perfil, como [`Self::Photo`]. As versões até a 0.13.5
    /// ignoram estas duas.
    Banner(String),
    MovingBanner {
        part: u8,
        of: u8,
        data: String,
    },
    /// O efeito em volta da foto, como as duas de cima. Desde a 0.23.0.
    Effect(String),
    MovingEffect {
        part: u8,
        of: u8,
        data: String,
    },
    /// Entre amigos: vem para esta sala.
    Call {
        invite: String,
        room: String,
    },
    /// O convite do amigo chegou, e a pessoa está sendo avisada.
    Ringing,
    /// A pessoa chamada não quer vir agora. Desde a 0.16.0, como a de baixo.
    Declined,
    /// Quem chamou desistiu, ou já saiu da sala.
    CallOff,
    /// Entre amigos: como quem envia quer aparecer, e o que está jogando. Desde a 0.16.1.
    Presence(Presence),
    /// A frase do perfil de quem envia. Vazia, não há. Desde a 0.17.1.
    Phrase(String),
    /// Quem envia está escrevendo para quem recebe. Desde a 0.20.0, como a de baixo.
    Typing,
    /// Quem envia salvou os últimos segundos da tela desta pessoa.
    Clipped(PeerId),
    /// Onde ninguém vê o endereço de ninguém: por quem envia, os dois podem se ligar direto. Só com
    /// os dois dizendo isto alguém conta o endereço. Desde a 0.21.0, como a de baixo.
    Near,
    /// Por onde quem envia é alcançado sem passar pelo servidor.
    Ways(Ways),
    /// Quanto quem envia reduziu o próprio áudio, no que fala e no que ouve, em porcentagem.
    Reduced(u8),
    /// Quem envia tem esta chave, com a assinatura que prova isso nesta conexão.
    Identity {
        key: PublicKey,
        proof: Vec<u8>,
    },
    /// Este computador é um dos que podem usar a conta. Vem antes de `Identity`, de quem vinculou
    /// algum, e de novo quando a lista muda. Desde a 0.17.1, como o de baixo.
    Badge(Badge),
    /// A conta de quem recebe tem esta lista, e o computador dela não está nela.
    Unlinked(Roster),
    /// Sou o dono da sala e quero ser o anfitrião.
    Claim,
    /// O anfitrião vai passar a sala para `to`.
    Handover {
        to: PeerId,
    },
    /// Perdi o anfitrião desta geração.
    HostLost {
        epoch: u64,
    },
    /// Assumi a sala. Cada troca aumenta a geração.
    NewHost {
        epoch: u64,
        addresses: Vec<SocketAddr>,
    },
}

impl Control {
    pub fn encode(&self) -> Vec<u8> {
        // Tipos simples: a conversão não falha.
        serde_json::to_vec(self).unwrap_or_default()
    }

    /// `None` para o que não for uma mensagem conhecida.
    pub fn decode(data: &[u8]) -> Option<Self> {
        if data.len() > MAX_MESSAGE {
            return None;
        }
        serde_json::from_slice(data).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn older_versions_talk_without_signatures() {
        let old = br#"{"Say":{"number":1,"text":"oi","private":false}}"#;
        let say = |signed| Control::Say { number: 1, text: "oi".into(), private: false, signed };
        assert_eq!(Control::decode(old), Some(say(None)));
        let signed = Signed { at: 5, room: "Sala".into(), to: None, signature: "aa".into() };
        assert_eq!(Control::decode(&say(Some(signed.clone())).encode()), Some(say(Some(signed))));
    }

    #[test]
    fn round_trips_and_ignores_garbage() {
        let member = Member { id: PeerId(7), name: "Zé \"1\"".into(), addresses: Vec::new() };
        for message in [
            Control::Pong(u64::MAX, 9),
            Control::Muted { mic: true, all: false },
            Control::Members(vec![member]),
            Control::Offer { from: PeerId(1), to: PeerId(2), attempt: 3, sdp: "v=0\r\n".into() },
            Control::Closed,
            Control::Say { number: 1, text: "oi 🐱\n\"".into(), private: true, signed: None },
            Control::Preview {
                number: 1,
                link: "https://a.com".into(),
                title: "Gol".into(),
                picture: String::new(),
            },
            Control::Heard(1),
            Control::Room {
                name: "Sala".into(),
                owner: Some(PublicKey([9; 32])),
                keeping: Keeping::Owner,
            },
            Control::Photo("QUJD".into()),
            Control::Motion { part: 0, of: 2, data: "QUJD".into() },
            Control::Banner("QUJD".into()),
            Control::MovingBanner { part: 1, of: 2, data: "QUJD".into() },
            Control::Effect("QUJD".into()),
            Control::MovingEffect { part: 1, of: 2, data: "QUJD".into() },
            Control::Reduced(50),
            Control::Call { invite: "BANDO-X".into(), room: "Sala".into() },
            Control::Ringing,
            Control::Declined,
            Control::CallOff,
            Control::Presence(Presence::default()),
            Control::Phrase("Já volto".into()),
            Control::Identity { key: PublicKey([1; 32]), proof: vec![2; 64] },
            Control::Claim,
            Control::Near,
            Control::Ways(Ways { own: vec!["192.168.0.2:5".parse().unwrap()], ..Ways::default() }),
            Control::File(FileNote::Digest { number: 1, digest: [255; 32], signed: None }),
            Control::Camera(None),
            Control::WatchingCamera(true),
            Control::Plays(vec![Codec::Av1, Codec::H264]),
            Control::Watchers(vec![PeerId(2), PeerId(5)]),
            Control::Speaking(true),
            Control::Sharing(Some(Stream { size: (2560, 1440), fps: 60, has_sound: true })),
            Control::NewHost { epoch: 3, addresses: vec!["[::1]:5".parse().unwrap()] },
        ] {
            assert_eq!(Control::decode(&message.encode()), Some(message));
        }
        // De uma versão que não conhece a regra, a sala continua sendo de todos.
        let old = Control::decode(br#"{"Room":{"name":"Sala","owner":null}}"#);
        let keeping = Keeping::Everyone;
        assert_eq!(old, Some(Control::Room { name: "Sala".into(), owner: None, keeping }));
        let huge = format!("{{\"Ping\":1{}}}", " ".repeat(MAX_MESSAGE));
        for garbage in ["", "{}", "{\"Ping\":-1}", "{\"Apagar\":1}", "\u{0}\u{1}", &huge] {
            assert_eq!(Control::decode(garbage.as_bytes()), None);
        }
    }
}
