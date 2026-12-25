//! Salvar os últimos segundos da tela de alguém.

use std::path::{Path, PathBuf};
use std::time::Instant;

use bandolargo_network::{PeerId, clean_file_name};
use iced::Task;

use super::{App, Message, Stage, in_background};
use crate::call::Moment;
use crate::journal::now;
use crate::ui::widgets::shorten;

/// Um nome que diz de quem é e de quando, em qualquer sistema.
fn name(who: &str, seconds: u64) -> String {
    let when = bandolargo_window::local_moment(seconds).map_or_else(String::new, |it| {
        format!(
            " {}-{:02}-{:02} {:02}h{:02}m{:02}",
            it.year, it.month, it.day, it.hour, it.minute, it.second
        )
    });
    clean_file_name(&format!("{}{when}.mp4", shorten(who, 40)))
}

/// Escreve inteiro antes de ganhar o nome: uma falta de espaço não deixa um vídeo pela metade.
fn keep(moment: &Moment, folder: &Path, name: &str) -> Option<PathBuf> {
    let film = moment.write()?;
    std::fs::create_dir_all(folder).ok()?;
    let (path, draft) = (folder.join(name), folder.join(format!("{name}.parte")));
    let written = std::fs::write(&draft, film).and_then(|()| std::fs::rename(&draft, &path));
    if written.is_err() {
        let _ = std::fs::remove_file(draft);
        return None;
    }
    Some(path)
}

impl App {
    pub(super) fn keep_moment(&mut self, id: PeerId) -> Task<Message> {
        let t = &self.t().share;
        let Stage::Call(call) = &self.stage else { return Task::none() };
        let Some(moment) = call.moment(id) else {
            self.news = Some((t.clip_soon.to_owned(), Instant::now()));
            return Task::none();
        };
        let person = call.snapshot.people.iter().find(|person| person.id == id);
        let name = name(person.map_or("", |person| &person.name), now() / 1000);
        self.news = Some((t.clip_saving.to_owned(), Instant::now()));
        let folder = self.clips_folder();
        in_background(move || keep(&moment, &folder?, &name))
            .map(move |path| Message::Clipped(id, path.flatten()))
    }

    fn clips_folder(&self) -> Option<PathBuf> {
        if cfg!(test) {
            return self.store.as_ref()?.folder().map(|data| data.join("Clipes"));
        }
        Some(bandolargo_window::videos()?.join(brand::NOW.name))
    }

    pub(super) fn clipped(&mut self, of: PeerId, path: Option<PathBuf>) {
        let t = &self.t().share;
        if path.is_none() {
            self.news = Some((t.clip_failed.to_owned(), Instant::now()));
            return;
        }
        (self.clip, self.news) = (path, None);
        // Só agora, que existe mesmo um arquivo.
        self.with_room(|room| room.clipped(of));
    }

    /// Alguém salvou um trecho de uma tela em que a minha voz pode estar.
    pub(super) fn heard_clip(&mut self, by: PeerId, of: PeerId) {
        let Stage::Call(call) = &self.stage else { return };
        let person = |id| call.snapshot.people.iter().find(|person| person.id == id);
        let Some(by) = person(by).map(|person| shorten(&person.name, 24)) else { return };
        let t = &self.t().share;
        let words = match person(of) {
            Some(of) => (t.clipped)(&by, &shorten(&of.name, 24)),
            // Quem está na sala e não é nenhum dos outros sou eu.
            None => (t.clipped_mine)(&by),
        };
        self.news = Some((words, Instant::now()));
    }
}

#[cfg(test)]
mod tests {
    use bandolargo_storage::Store;

    use super::super::tests::{app, until};
    use super::*;
    use crate::ui::stage::StageMessage;

    /// Ana salva um trecho da tela de Leo. Ele fica sabendo, e o arquivo tem o tempo certo.
    #[test]
    fn a_moment_is_kept_and_everyone_knows() {
        let place = std::env::temp_dir().join(format!("bando-clipe-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&place);
        let (mut ana, mut leo) = (app("Ana"), app("Leo"));
        ana.store = Some(Store::at(&place));
        let _ = ana.update(Message::PrepareRoom);
        let _ = ana.update(Message::Enter);
        let invite = |app: &App| match &app.stage {
            Stage::Call(call) => call.snapshot.invite.as_ref().map(ToString::to_string),
            _ => None,
        };
        until([&mut ana, &mut leo], "convite", |ana, _| invite(ana).is_some());
        let code = invite(&ana).unwrap();
        assert!(code.starts_with("NEKO-"));
        let _ = leo.update(Message::Pasted(Some(code)));
        let _ = leo.update(Message::PrepareJoin);
        let _ = leo.update(Message::Enter);
        let other = |app: &App| match &app.stage {
            Stage::Call(call) => {
                call.snapshot.people.iter().find(|it| it.connected).map(|it| it.id)
            }
            _ => None,
        };
        until([&mut ana, &mut leo], "conexão", |ana, leo| {
            other(ana).is_some() && other(leo).is_some()
        });
        let his = other(&ana).unwrap();
        // Sem nada na tela ainda, só avisa.
        let _ = ana.update(Message::Stage(StageMessage::Keep(his)));
        assert_eq!(ana.news.take().unwrap().0, ana.t().share.clip_soon);
        let moment = {
            let Stage::Call(call) = &mut ana.stage else { panic!() };
            call.pretend_watching(his, 2);
            call.moment(his).unwrap()
        };
        let folder = ana.clips_folder().unwrap();
        let path = keep(&moment, &folder, &name("Leo", 1_790_000_000)).unwrap();
        let film = std::fs::read(&path).unwrap();
        assert!(film[4..8] == *b"ftyp" && film.windows(4).any(|it| it == b"Opus"));
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 1, "nada pela metade");
        leo.news = None;
        let _ = ana.update(Message::Clipped(his, Some(path)));
        assert!(ana.clip.is_some());
        let mine = (leo.t().share.clipped_mine)("Ana");
        until([&mut ana, &mut leo], "o aviso", |_, leo| {
            leo.news.as_ref().is_some_and(|(words, _)| *words == mine)
        });
        let _ = ana.update(Message::Clipped(his, None));
        assert_eq!(ana.news.take().unwrap().0, ana.t().share.clip_failed);
        drop((ana, leo));
        std::fs::remove_dir_all(place).unwrap();
    }

    #[test]
    fn a_name_works_in_any_system() {
        let name = name("Zé: o \"bom\"/*", 1_790_000_000);
        assert!(name.ends_with(".mp4") && name.contains("2026-09-21"), "{name}");
        assert!(!name.contains(['/', '\\', ':', '"', '*']), "{name}");
    }
}
