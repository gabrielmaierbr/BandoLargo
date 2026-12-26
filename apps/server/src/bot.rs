//! A ponte de um bot: fala com o servidor por ele, e com o programa dele em linhas de JSON. Quem
//! escreve o bot não precisa saber de chaves, assinaturas nem da rede. Ver `BOTS.md`.

use std::collections::{HashMap, HashSet, VecDeque};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use nekoyobu_hub::{
    Address, Ask, Attached, BotKey, Client, Event, Key, Member, Music, Phase, Post, Result, Said,
    State, upload,
};
use nekoyobu_protocol::PublicKey;
use ogg::Opus;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::live::{Live, Source, Step};

const TURN: Duration = Duration::from_millis(40);
/// Mensagens que o bot ainda pode responder.
const RECENT: usize = 1000;
/// Sem o servidor responder por este tempo ao ligar, avisa.
const PATIENCE: Duration = Duration::from_secs(20);

/// Quanto o servidor leva para aceitar um som ao vivo.
const ACCEPTS: Duration = Duration::from_secs(5);
const LIVE_SINCE: [u32; 3] = [0, 22, 0];

/// Se o servidor é de antes desta versão.
fn older(running: &str, than: [u32; 3]) -> bool {
    let mut parts = running.split('.').map(|it| it.parse().unwrap_or(0));
    [(); 3].map(|()| parts.next().unwrap_or(0)) < than
}

/// Um canal, pelo número ou pelo nome.
#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
enum Place {
    Id(i64),
    Name(String),
}

const fn yes() -> bool {
    true
}

/// O que o bot pede.
#[derive(Debug, Deserialize)]
#[serde(tag = "do", rename_all = "snake_case")]
enum Order {
    Say {
        channel: Place,
        #[serde(default)]
        text: String,
        #[serde(default)]
        reply_to: Option<i64>,
        #[serde(default)]
        files: Vec<PathBuf>,
    },
    Typing {
        channel: Place,
    },
    React {
        message: i64,
        emoji: String,
        #[serde(default = "yes")]
        on: bool,
    },
    Pin {
        message: i64,
        #[serde(default = "yes")]
        on: bool,
    },
    Delete {
        message: i64,
    },
    /// Leva alguém a outro canal de voz.
    Move {
        member: String,
        voice: Place,
    },
    /// Tira alguém do canal de voz.
    Expel {
        member: String,
    },
    Hush {
        member: String,
        #[serde(default)]
        voice: Option<Place>,
        #[serde(default = "yes")]
        on: bool,
    },
    Ban {
        member: String,
    },
    Admit {
        member: String,
        #[serde(default = "yes")]
        yes: bool,
    },
    Play {
        voice: Place,
        /// Um arquivo deste computador, ou o som ao vivo.
        #[serde(default)]
        file: Option<PathBuf>,
        #[serde(default)]
        live: Option<Source>,
        #[serde(default)]
        title: Option<String>,
    },
    Stop {
        voice: Place,
    },
    /// Conta de novo como está tudo.
    State,
}

/// O que ficou pronto em outra thread.
enum Done {
    Say { channel: i64, text: String, reply_to: Option<i64>, files: Vec<Attached> },
    Play(Music),
    Failed(String),
}

struct Bridge<'a> {
    client: Client,
    me: Key,
    address: Address,
    key: BotKey,
    out: &'a mut dyn FnMut(Value) -> Result<()>,
    done: (Sender<Done>, Receiver<Done>),
    tickets: u64,
    /// A assinatura de cada mensagem recente, para responder.
    recent: VecDeque<(i64, String)>,
    /// Quem está dentro, online, e em que canal de voz.
    known: HashMap<PublicKey, (bool, Option<i64>)>,
    waiting: HashSet<PublicKey>,
    /// Quando acaba o que pus para tocar em cada canal.
    playing: HashMap<i64, Instant>,
    /// O que toca ao vivo em cada canal.
    lives: HashMap<i64, Live>,
}

fn now() -> u64 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    u64::try_from(now.as_millis()).unwrap_or_default()
}

fn voice_of(state: &State, key: PublicKey) -> Option<i64> {
    state.voices.iter().find(|voice| voice.people.contains(&key)).map(|voice| voice.id)
}

fn person(state: &State, member: &Member) -> Value {
    let grades = state.grades.iter().filter(|it| member.grades.contains(&it.id));
    json!({
        "key": member.key.to_string(),
        "name": member.name,
        "role": member.role,
        "grades": grades.map(|it| it.name.clone()).collect::<Vec<_>>(),
        "bot": member.bot,
        "online": member.online,
        "voice": voice_of(state, member.key),
    })
}

/// A música no formato que todos os programas abrem. Outro formato passa pelo ffmpeg.
fn prepare(file: &Path) -> std::result::Result<(PathBuf, u64, bool), String> {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let read = |path: &Path| {
        let size = std::fs::metadata(path).ok()?.len();
        let data = (size <= Music::BIGGEST).then(|| std::fs::read(path).ok())??;
        Some(Opus::read(&data)?.millis())
    };
    if let Some(lasts) = read(file) {
        return Ok((file.to_owned(), lasts, false));
    }
    let number = NEXT.fetch_add(1, Ordering::Relaxed);
    let made = std::env::temp_dir().join(format!("bot-musica-{}-{number}.ogg", std::process::id()));
    let mut ffmpeg = Command::new("ffmpeg");
    ffmpeg.args(["-nostdin", "-v", "error", "-y", "-i"]).arg(file);
    ffmpeg.args(["-vn", "-map_metadata", "-1", "-ac", "2", "-ar", "48000", "-c:a", "libopus"]);
    ffmpeg.args(["-b:a", "128k", "-frame_duration", "10", "-f", "ogg"]).arg(&made);
    let output = ffmpeg.stdin(Stdio::null()).output();
    let output = output.map_err(|_| "ffmpeg não encontrado: instale-o para tocar este formato")?;
    if !output.status.success() {
        let words = String::from_utf8_lossy(&output.stderr);
        return Err(format!("ffmpeg: {}", words.lines().last().unwrap_or("não abriu o arquivo")));
    }
    match read(&made) {
        Some(lasts) => Ok((made, lasts, true)),
        None => {
            let _ = std::fs::remove_file(&made);
            Err("grande demais para tocar".into())
        }
    }
}

impl Bridge<'_> {
    fn error(&mut self, why: &str) -> Result<()> {
        (self.out)(json!({ "event": "error", "why": why }))
    }

    fn channel(&self, place: &Place) -> Option<i64> {
        self.client.with(|state| match place {
            Place::Id(id) => Some(*id),
            Place::Name(name) => {
                let name = name.trim_start_matches('#').trim();
                state.channels.iter().find(|it| it.name.eq_ignore_ascii_case(name)).map(|it| it.id)
            }
        })
    }

    fn voice(&self, place: &Place) -> Option<i64> {
        self.client.with(|state| match place {
            Place::Id(id) => Some(*id),
            Place::Name(name) => {
                state.voices.iter().find(|it| it.name.eq_ignore_ascii_case(name)).map(|it| it.id)
            }
        })
    }

    /// Tudo o que há no servidor, para o bot se situar.
    fn tell_state(&mut self, event: &str) -> Result<()> {
        let me = self.me.public();
        let words = self.client.with(|state| {
            let mine = state.members.iter().find(|it| it.key == me);
            json!({
                "event": event,
                "server": state.server,
                "me": mine.map(|it| person(state, it)),
                "channels": state.channels.iter()
                    .map(|it| json!({ "id": it.id, "name": it.name }))
                    .collect::<Vec<_>>(),
                "voices": state.voices.iter()
                    .map(|it| json!({
                        "id": it.id,
                        "name": it.name,
                        "people": it.people.iter().map(ToString::to_string).collect::<Vec<_>>(),
                    }))
                    .collect::<Vec<_>>(),
                "members": state.members.iter().map(|it| person(state, it)).collect::<Vec<_>>(),
            })
        });
        (self.out)(words)
    }

    fn hear(&mut self, said: &Said) -> Result<()> {
        let me = self.me.public();
        self.recent.push_back((said.id, said.post.signature.clone()));
        if self.recent.len() > RECENT {
            self.recent.pop_front();
        }
        let words = self.client.with(|state| {
            let author = state.members.iter().find(|it| it.key == said.author);
            let mine = state.members.iter().find(|it| it.key == me);
            let mark = mine.map(|it| format!("@{}", it.name).to_lowercase());
            let is_marked = mark.is_some_and(|it| said.text().to_lowercase().contains(&it));
            let answers_me = said.quoted.as_ref().is_some_and(|it| it.author == me);
            let channel = state.channel(said.post.channel).map(|it| it.name.clone());
            json!({
                "event": "message",
                "id": said.id,
                "channel": said.post.channel,
                "channel_name": channel,
                "text": said.text(),
                "author": author.map(|it| person(state, it)),
                "mentions_me": is_marked || answers_me,
                "reply_to": said.post.reply.as_ref().map(|it| it.to),
                "files": said.post.files.iter()
                    .map(|it| json!({ "name": it.name, "size": it.size }))
                    .collect::<Vec<_>>(),
            })
        });
        (self.out)(words)
    }

    /// Quem entrou, saiu ou mudou de canal desde a última vez.
    fn follow_people(&mut self) -> Result<()> {
        let mut news = Vec::new();
        let (now, waiting) = self.client.with(|state| {
            let of = |member: &Member| (member.online, voice_of(state, member.key));
            let now: HashMap<_, _> = state.members.iter().map(|it| (it.key, of(it))).collect();
            for member in &state.members {
                let (online, voice) = now[&member.key];
                let mut tell = |event: &str| {
                    news.push(json!({ "event": event, "member": person(state, member) }));
                };
                match self.known.get(&member.key) {
                    None => tell("joined"),
                    Some((was, before)) => {
                        if *was != online {
                            tell(if online { "online" } else { "offline" });
                        }
                        if *before != voice {
                            tell("voice");
                        }
                    }
                }
            }
            for key in self.known.keys().filter(|key| !now.contains_key(key)) {
                news.push(json!({ "event": "left", "member": { "key": key.to_string() } }));
            }
            for member in state.waiting.iter().filter(|it| !self.waiting.contains(&it.key)) {
                news.push(json!({ "event": "waiting", "member": person(state, member) }));
            }
            (now, state.waiting.iter().map(|it| it.key).collect())
        });
        (self.known, self.waiting) = (now, waiting);
        news.into_iter().try_for_each(|it| (self.out)(it))
    }

    fn say(&mut self, channel: i64, text: String, reply: Option<i64>, files: Vec<Attached>) {
        self.tickets += 1;
        let server = self.key.server;
        let post = Post::write(&self.me, server, (channel, now()), text, files);
        let of = reply.and_then(|id| self.recent.iter().find(|(it, _)| *it == id).cloned());
        let post = match of {
            Some((to, of)) => post.replying(&self.me, server, to, of),
            None => post,
        };
        self.client.ask(Ask::Say { ticket: self.tickets, post });
    }

    fn obey(&mut self, order: Order) -> std::result::Result<(), String> {
        let member =
            |text: &str| text.parse::<PublicKey>().map_err(|_| "member inválido".to_owned());
        let no_channel = || "canal não encontrado".to_owned();
        let me = || self.key.key().ok_or("chave inválida");
        let ask = match order {
            Order::Say { channel, text, reply_to, files } => {
                let channel = self.channel(&channel).ok_or_else(no_channel)?;
                if files.is_empty() {
                    self.say(channel, text, reply_to, Vec::new());
                    return Ok(());
                }
                let (address, me, server) = (self.address.clone(), me()?, self.key.server);
                let done = self.done.0.clone();
                thread::spawn(move || {
                    let one = |path: &PathBuf| {
                        let name = path.file_name()?.to_str()?.to_owned();
                        upload((&address, &me, server), path, name, |_| true).ok()
                    };
                    let all: Option<Vec<_>> = files.iter().map(one).collect();
                    let _ = done.send(match all {
                        Some(files) => Done::Say { channel, text, reply_to, files },
                        None => Done::Failed("não deu para mandar os arquivos".into()),
                    });
                });
                return Ok(());
            }
            Order::Play { voice, live: Some(source), title, .. } => {
                let voice = self.voice(&voice).ok_or_else(no_channel)?;
                if self.client.with(|it| older(&it.running, LIVE_SINCE)) {
                    return Err(
                        "o som ao vivo precisa de um servidor na 0.22.0 ou mais novo".into()
                    );
                }
                let title = title.unwrap_or_else(|| source.title());
                let (by, sha256) = (self.me.public(), String::new());
                let music =
                    Music { voice, by, title, sha256, size: 0, lasts: 0, at: 0, live: true };
                let live = Live::start(&source, music)?;
                self.playing.remove(&voice);
                self.lives.insert(voice, live);
                return Ok(());
            }
            Order::Play { file: None, .. } => return Err("falta o arquivo em `file`".into()),
            Order::Play { voice, file: Some(file), title, .. } => {
                let voice = self.voice(&voice).ok_or_else(no_channel)?;
                let (address, me, server) = (self.address.clone(), me()?, self.key.server);
                let by = self.me.public();
                let done = self.done.0.clone();
                thread::spawn(move || {
                    let made = (|| {
                        let (path, lasts, is_made) = prepare(&file)?;
                        let name = "musica.ogg".to_owned();
                        let sent = upload((&address, &me, server), &path, name, |_| true);
                        if is_made {
                            let _ = std::fs::remove_file(&path);
                        }
                        let sent = sent.map_err(|_| "não deu para mandar a música")?;
                        let stem = file.file_stem().map(|it| it.to_string_lossy().into_owned());
                        let title = title.or(stem).unwrap_or_default();
                        let Attached { sha256, size, .. } = sent;
                        Ok::<_, String>(Music {
                            voice,
                            by,
                            title,
                            sha256,
                            size,
                            lasts,
                            at: 0,
                            live: false,
                        })
                    })();
                    let _ = done.send(made.map_or_else(Done::Failed, Done::Play));
                });
                return Ok(());
            }
            Order::Stop { voice } => {
                let voice = self.voice(&voice).ok_or_else(no_channel)?;
                self.playing.remove(&voice);
                self.lives.remove(&voice);
                Ask::Stop { voice }
            }
            Order::Typing { channel } => {
                Ask::Typing { channel: self.channel(&channel).ok_or_else(no_channel)? }
            }
            Order::React { message: id, emoji, on } => Ask::React { id, emoji, on },
            Order::Pin { message: id, on } => Ask::Pin { id, on },
            Order::Delete { message: id } => Ask::Delete { id },
            Order::Move { member: who, voice } => {
                let channel = self.voice(&voice).ok_or_else(no_channel)?;
                Ask::Carry { key: member(&who)?, channel, keep: true }
            }
            Order::Expel { member: who } => Ask::Expel(member(&who)?),
            Order::Hush { member: who, voice, on } => {
                let voice = match voice {
                    Some(voice) => Some(self.voice(&voice).ok_or_else(no_channel)?),
                    None => None,
                };
                Ask::Hush { key: member(&who)?, voice, on }
            }
            Order::Ban { member: who } => Ask::Ban { key: member(&who)?, on: true },
            Order::Admit { member: who, yes } => Ask::Admit { key: member(&who)?, yes },
            Order::State => {
                return self.tell_state("state").map_err(|error| error.to_string());
            }
        };
        self.client.ask(ask);
        Ok(())
    }

    fn follow_done(&mut self) -> Result<()> {
        while let Ok(done) = self.done.1.try_recv() {
            match done {
                Done::Say { channel, text, reply_to, files } => {
                    self.say(channel, text, reply_to, files);
                }
                Done::Play(music) => {
                    let end = Instant::now() + Duration::from_millis(music.lasts);
                    self.playing.insert(music.voice, end);
                    self.lives.remove(&music.voice);
                    self.client.ask(Ask::Play(music));
                }
                Done::Failed(why) => self.error(&why)?,
            }
        }
        let over: Vec<_> = self
            .playing
            .iter()
            .filter(|(_, end)| **end <= Instant::now())
            .map(|it| *it.0)
            .collect();
        for voice in over {
            self.playing.remove(&voice);
            (self.out)(json!({ "event": "music_end", "voice": voice }))?;
        }
        Ok(())
    }
}

impl Bridge<'_> {
    /// Manda o que já deu a hora de cada som ao vivo, e fecha os que acabaram.
    fn follow_lives(&mut self) -> Result<()> {
        let (me, now) = (self.me.public(), Instant::now());
        let mut over = Vec::new();
        for (voice, live) in &mut self.lives {
            let (is_open, is_shown, is_hushed) = self.client.with(|it| {
                let is_it = |it: &Music| it.live && it.voice == *voice && it.by == me;
                let mine = it.members.iter().find(|it| it.key == me);
                let is_shown = it.musics.iter().any(|(it, _)| is_it(it));
                (it.phase == Phase::Open, is_shown, mine.is_some_and(|it| it.is_hushed(*voice)))
            });
            if !is_open {
                // Ao voltar, conta de novo.
                (live.told, live.is_seen) = (None, false);
            } else if live.told.is_none() {
                live.told = Some(now);
                self.client.ask(Ask::Play(live.music.clone()));
            }
            live.is_seen |= is_shown;
            if is_open && !live.is_seen {
                // O som espera o servidor aceitar.
                if live.told.is_some_and(|told| told.elapsed() > ACCEPTS) {
                    over.push((*voice, Some("o servidor não deixou tocar aqui".into()), false));
                }
                continue;
            }
            if is_open && is_hushed {
                over.push((*voice, Some("o bot foi calado neste canal".into()), true));
                continue;
            }
            // Alguém parou, ou outro bot tomou o lugar.
            if is_open && !is_shown {
                over.push((*voice, None, false));
                continue;
            }
            match live.step(now, is_open) {
                Step::Send(piece) => {
                    self.client.ask(Ask::Sound { voice: *voice, piece: piece.write() });
                }
                Step::Wait => {}
                Step::Over(why) => over.push((*voice, why, is_open)),
            }
        }
        for (voice, why, is_mine) in over {
            self.lives.remove(&voice);
            if is_mine {
                self.client.ask(Ask::Stop { voice });
            }
            if let Some(why) = why {
                self.error(&why)?;
            }
            (self.out)(json!({ "event": "music_end", "voice": voice }))?;
        }
        Ok(())
    }
}

/// Fica no servidor como este bot até as linhas acabarem. `out` recebe o que acontece, uma coisa por
/// vez.
///
/// # Errors
/// Quando a chave não serve mais, ou o programa do bot fechou.
pub fn serve(
    key: BotKey,
    lines: &Receiver<String>,
    out: &mut dyn FnMut(Value) -> Result<()>,
) -> Result<()> {
    let address: Address = key.address.parse().map_err(|()| "o endereço na chave não serve")?;
    let me = || key.key().ok_or("a chave não serve");
    let client = Client::open(address.clone(), me()?, String::new(), Some(key.server), None);
    let mut bridge = Bridge {
        client,
        me: me()?,
        address,
        key: key.clone(),
        out,
        done: channel(),
        tickets: 0,
        recent: VecDeque::new(),
        known: HashMap::new(),
        waiting: HashSet::new(),
        playing: HashMap::new(),
        lives: HashMap::new(),
    };
    let (start, mut is_ready, mut warned) = (Instant::now(), false, false);
    loop {
        let (phase, is_new) = bridge.client.with(|it| (it.phase, it.is_newest));
        if phase.is_over() {
            return Err("o servidor não aceita mais esta chave".into());
        }
        if !is_ready {
            // A lista de quem está dentro vem logo depois das boas-vindas.
            let has_all = bridge.client.with(|it| {
                it.members.iter().any(|it| it.key == bridge.me.public()) && !it.voices.is_empty()
            });
            if phase == Phase::Open && is_new && has_all {
                is_ready = true;
                bridge.known = bridge.client.with(|it| {
                    let of = |member: &Member| (member.online, voice_of(it, member.key));
                    it.members.iter().map(|member| (member.key, of(member))).collect()
                });
                bridge.tell_state("ready")?;
            } else {
                if start.elapsed() > PATIENCE && !warned {
                    warned = true;
                    bridge.error("o servidor não respondeu ainda")?;
                }
                thread::sleep(TURN);
                continue;
            }
        }
        while let Some(event) = bridge.client.poll() {
            match event {
                Event::Said(said) => bridge.hear(&said)?,
                Event::Trouble(why) => bridge.error(&format!("{why:?}"))?,
                _ => {}
            }
        }
        if phase == Phase::Open {
            bridge.follow_people()?;
        }
        bridge.follow_done()?;
        bridge.follow_lives()?;
        loop {
            let line = match lines.try_recv() {
                Ok(line) => line,
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => return Ok(()),
            };
            if line.trim().is_empty() {
                continue;
            }
            let order = serde_json::from_str::<Order>(&line).map_err(|error| error.to_string());
            if let Err(why) = order.and_then(|order| bridge.obey(order)) {
                bridge.error(&why)?;
            }
        }
        thread::sleep(TURN);
    }
}

fn read_lines(from: impl std::io::Read + Send + 'static) -> Receiver<String> {
    let (lines, read) = channel();
    thread::spawn(move || {
        for line in BufReader::new(from).lines().map_while(std::io::Result::ok) {
            if lines.send(line).is_err() {
                break;
            }
        }
    });
    read
}

fn write_line(to: &mut impl Write, words: &Value) -> Result<()> {
    writeln!(to, "{words}")?;
    to.flush()?;
    Ok(())
}

/// Liga o programa do bot e conversa com ele. Sem um, conversa com quem abriu a ponte.
///
/// # Errors
/// Quando o programa não abre, ou a chave não serve.
pub fn run(key: &str, command: &[&str]) -> Result<()> {
    // Em um arquivo, a chave não aparece na lista de programas abertos do computador.
    let key = match key.strip_prefix('@') {
        Some(file) => std::fs::read_to_string(file)?,
        None => key.to_owned(),
    };
    let key: BotKey = key.parse().map_err(|()| "isto não é a chave de um bot")?;
    let Some((program, rest)) = command.split_first() else {
        let lines = read_lines(std::io::stdin());
        let mut stdout = std::io::stdout();
        return serve(key, &lines, &mut |words| write_line(&mut stdout, &words));
    };
    let mut child = Command::new(program)
        .args(rest)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        // O Python guarda o que escreve até encher uma página, e o bot pareceria mudo.
        .env("PYTHONUNBUFFERED", "1")
        .env("PYTHONIOENCODING", "utf-8")
        .spawn()
        .map_err(|error| format!("não deu para abrir {program}: {error}"))?;
    let (Some(mut to), Some(from)) = (child.stdin.take(), child.stdout.take()) else {
        return Err("sem como falar com o programa do bot".into());
    };
    let lines = read_lines(from);
    let result = serve(key, &lines, &mut |words| write_line(&mut to, &words));
    let _ = child.kill();
    let _ = child.wait();
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "precisa do ffmpeg instalado"]
    fn any_format_becomes_ours() {
        let song = std::env::temp_dir().join(format!("bot-prova-{}.mp3", std::process::id()));
        let made = Command::new("ffmpeg")
            .args(["-v", "error", "-y", "-f", "lavfi", "-i", "sine=duration=3"])
            .arg(&song)
            .status();
        assert!(made.unwrap().success());
        let (path, lasts, is_made) = prepare(&song).unwrap();
        assert!(is_made && (2_900..3_200).contains(&lasts), "{lasts}");
        // Já no formato certo, vai como está.
        assert_eq!(prepare(&path).unwrap(), (path.clone(), lasts, false));
        assert!(prepare(Path::new("nao-existe.mp3")).is_err());
        std::fs::remove_file(song).unwrap();
        std::fs::remove_file(path).unwrap();
    }
}
