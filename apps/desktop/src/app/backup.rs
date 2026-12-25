//! Backup dos servidores que ficam neste computador, e a volta deles.

use std::path::{Path, PathBuf};
use std::time::Instant;

use bandolargo_hub::Setup;
use bandolargo_network::{PublicKey, clean_file_name, code};
use bandolargo_server::backup::{self, Backups, Plan, Status};
use bandolargo_storage::{SavedBackup, SavedServer};
use iced::{Task, clipboard};

use super::hosting::prepare;
use super::hubs::{HubDialog, HubMessage, HubPage, Live};
use super::{App, Message, dialog, in_background};

/// Pastas que algum programa manda sozinho para a internet.
const CLOUDS: [&str; 10] = [
    "onedrive",
    "google drive",
    "googledrive",
    "meu drive",
    "my drive",
    "dropbox",
    "icloud",
    "pcloud",
    "nextcloud",
    "mega",
];

#[derive(Debug, Clone)]
pub enum BackupMessage {
    Choose,
    Chosen(PathBuf),
    Hours(u32),
    Keep(u32),
    Lock(bool),
    CopyCode,
    Save,
    Stop,
    Now,
    /// A pasta de onde trazer um servidor de volta.
    Find,
    Found(PathBuf),
    Pick(u64),
    Code(String),
    Restore,
    Restored(Option<Box<(Setup, PathBuf, usize)>>),
}

/// Um servidor sendo trazido de volta.
#[derive(Debug, Clone, Default)]
pub struct Restoring {
    pub folder: Option<PathBuf>,
    /// Da mais nova à mais antiga.
    pub copies: Vec<u64>,
    pub picked: Option<u64>,
    pub code: String,
    /// O código está na própria pasta.
    pub is_open: bool,
    pub is_busy: bool,
}

/// Um que está sendo feito, com a pasta do servidor.
pub struct Kept {
    server: PathBuf,
    backups: Backups,
}

fn is_cloud(folder: &Path) -> bool {
    let is_one = |name: &str| {
        CLOUDS.iter().any(|cloud| name == *cloud || name.starts_with(&format!("{cloud} ")))
    };
    let names = folder.components().map(|it| it.as_os_str().to_string_lossy().to_lowercase());
    names.into_iter().any(|name| is_one(&name))
}

fn plan_of(saved: &SavedBackup) -> Plan {
    let SavedBackup { folder, hours, keep, code, locked } = saved.clone();
    Plan { folder, hours, keep, code, locked }
}

impl App {
    /// O servidor à vista, se ele fica aqui.
    fn hosted_here(&self) -> Option<&SavedServer> {
        self.shown().and_then(|index| self.settings.servers.get(index)).filter(|it| it.here)
    }

    /// Como está o backup do servidor à vista.
    fn backup_status(&self) -> Option<Status> {
        let kept = self.hubs.backups.get(&self.hosted_here()?.key)?;
        Some(kept.backups.status())
    }

    /// Liga os que a pessoa pediu, e desliga os outros.
    pub(super) fn follow_backups(&mut self) {
        let servers = self.settings.servers.iter().filter(|it| it.here);
        let mut wanted = Vec::new();
        for saved in servers.filter(|it| self.hubs.hosted.contains_key(&it.key)) {
            let folder = saved.backup.as_ref().and_then(|_| self.hosting_folder(saved));
            if let Some((backup, folder)) = saved.backup.as_ref().zip(folder) {
                wanted.push((saved.key.clone(), plan_of(backup), folder));
            }
        }
        self.hubs.backups.retain(|key, kept| {
            let is_it = |(other, plan, folder): &(String, Plan, PathBuf)| {
                other == key && *plan == kept.backups.plan && *folder == kept.server
            };
            wanted.iter().any(is_it)
        });
        for (key, plan, server) in wanted {
            if self.hubs.backups.contains_key(&key) {
                continue;
            }
            let index = self.settings.servers.iter().position(|it| it.key == key);
            let Some(setup) = index.and_then(|index| self.setup_of(index)) else { continue };
            let backups = Backups::start(server.clone(), setup, plan);
            self.hubs.backups.insert(key, Kept { server, backups });
        }
        self.hubs.backup_status = self.backup_status();
    }

    pub(super) fn open_backup(&mut self) {
        let saved = self.hosted_here().and_then(|saved| saved.backup.clone());
        self.hubs.backup = saved.unwrap_or_default();
    }

    pub(super) fn backup(&mut self, message: BackupMessage) -> Task<Message> {
        let send = |message| Message::Hub(HubMessage::Backup(message));
        match message {
            BackupMessage::Choose => {
                let chosen = dialog(self.main, |dialog| dialog.pick_folder());
                return chosen.and_then(move |folder| {
                    Task::done(send(BackupMessage::Chosen(folder.path().to_owned())))
                });
            }
            BackupMessage::Chosen(base) => {
                let Some(saved) = self.hosted_here() else { return Task::none() };
                let name = clean_file_name(&format!("Backup {}", saved.name));
                // Quem aponta a própria pasta de antes continua nela.
                let is_it = !backup::all(&base).is_empty();
                let folder = if is_it { base.clone() } else { base.join(name) };
                let draft = &mut self.hubs.backup;
                (draft.folder, draft.locked) = (folder, is_cloud(&base));
                if draft.code.is_empty() {
                    draft.code = backup::new_code().unwrap_or_default();
                }
            }
            BackupMessage::Hours(hours) => self.hubs.backup.hours = hours,
            BackupMessage::Keep(keep) => self.hubs.backup.keep = keep,
            BackupMessage::Lock(on) => self.hubs.backup.locked = on,
            BackupMessage::CopyCode => {
                self.news = Some((self.t().room.copied.to_owned(), Instant::now()));
                return clipboard::write(self.hubs.backup.code.clone());
            }
            BackupMessage::Save => {
                let draft = self.hubs.backup.clone();
                let Some(index) = self.shown() else { return Task::none() };
                if draft.folder.as_os_str().is_empty() || draft.code.is_empty() {
                    return Task::none();
                }
                self.settings.servers[index].backup = Some(draft);
                self.hubs.dialog = None;
                self.persist();
                self.follow_backups();
            }
            BackupMessage::Stop => {
                if let Some(index) = self.shown() {
                    self.settings.servers[index].backup = None;
                    self.hubs.dialog = None;
                    self.persist();
                    self.follow_backups();
                }
            }
            BackupMessage::Now => {
                let kept = self.hosted_here().and_then(|it| self.hubs.backups.get(&it.key));
                if let Some(kept) = kept {
                    kept.backups.now();
                }
            }
            BackupMessage::Find => {
                let chosen = dialog(self.main, |dialog| dialog.pick_folder());
                return chosen.and_then(move |folder| {
                    Task::done(send(BackupMessage::Found(folder.path().to_owned())))
                });
            }
            BackupMessage::Found(folder) => {
                let copies = backup::all(&folder);
                let code = backup::code_in(&folder);
                self.hubs.restoring = Restoring {
                    picked: copies.first().copied(),
                    is_open: code.is_some(),
                    code: code.unwrap_or_default(),
                    copies,
                    folder: Some(folder),
                    is_busy: false,
                };
            }
            BackupMessage::Pick(at) => self.hubs.restoring.picked = Some(at),
            BackupMessage::Code(code) => self.hubs.restoring.code = code,
            BackupMessage::Restore => {
                let Restoring { folder, picked, code, is_busy, .. } = &mut self.hubs.restoring;
                let (Some(folder), Some(at), false) = (folder.clone(), *picked, *is_busy) else {
                    return Task::none();
                };
                *is_busy = true;
                let code = code.clone();
                let data = self.store.as_ref().and_then(bandolargo_storage::Store::folder);
                let Some(base) = data.map(|data| data.join("Servers")) else {
                    return Task::none();
                };
                return in_background(move || bring(&folder, at, &code, &base).ok().map(Box::new))
                    .map(move |done| send(BackupMessage::Restored(done.flatten())));
            }
            BackupMessage::Restored(done) => return self.restored(done.map(|it| *it)),
        }
        Task::none()
    }

    fn restored(&mut self, done: Option<(Setup, PathBuf, usize)>) -> Task<Message> {
        self.hubs.restoring.is_busy = false;
        let t = &self.t().hub;
        let Some((setup, folder, missing)) = done else {
            self.news = Some((t.restore_failed.to_owned(), Instant::now()));
            return Task::none();
        };
        let words = match missing {
            0 => t.restored.to_owned(),
            missing => (t.restored_without)(&missing.to_string()),
        };
        self.news = Some((words, Instant::now()));
        let key = setup.key().map(|key| key.public()).unwrap_or(PublicKey([0; 32]));
        let from = self.hubs.restoring.folder.take();
        // Continua a fazer cópias no mesmo lugar.
        let backup = from.map(|folder| SavedBackup {
            folder,
            code: self.hubs.restoring.code.clone(),
            locked: !self.hubs.restoring.is_open,
            ..SavedBackup::default()
        });
        let saved = SavedServer {
            address: code(key),
            name: setup.name.clone(),
            key: key.to_string(),
            setup: setup.text(),
            here: true,
            folder: Some(folder),
            backup,
            ..SavedServer::default()
        };
        self.hubs.restoring = Restoring::default();
        self.hubs.hosted.remove(&saved.key);
        self.hubs.broken.remove(&saved.key);
        let old = self.settings.servers.iter().position(|it| it.key == saved.key);
        let index = old.unwrap_or(self.settings.servers.len());
        if old.is_some() {
            // O que estava no lugar dele continua na pasta em que estava.
            self.settings.servers[index] = saved;
            self.hubs.lives[index] = Live::default();
        } else {
            self.settings.servers.push(saved);
            self.hubs.lives.push(Live::default());
        }
        self.persist();
        self.follow_hubs();
        self.hub(HubMessage::Go(Some(HubPage::Manage(index))))
    }
}

/// Traz a cópia para uma pasta nova, ao lado das outras. Nenhuma que já exista é tocada.
pub(super) fn bring(
    folder: &Path,
    at: u64,
    secret: &str,
    base: &Path,
) -> bandolargo_hub::Result<(Setup, PathBuf, usize)> {
    let fresh = |name: &str| {
        let others = (2..1000).map(|number| base.join(format!("{name} {number}")));
        std::iter::once(base.join(name)).chain(others).find(|it| !it.exists())
    };
    let arriving = fresh("Restaurando").ok_or("sem lugar")?;
    let (setup, missing) = match backup::restore(folder, at, secret, &arriving) {
        Ok(done) => done,
        Err(error) => {
            // Só o que este pedido criou.
            let _ = std::fs::remove_dir_all(&arriving);
            return Err(error);
        }
    };
    let key = setup.key().ok_or("sem chave")?.public();
    let place = fresh(&clean_file_name(&format!("{} (backup)", setup.name))).ok_or("sem lugar")?;
    std::fs::rename(&arriving, &place)?;
    prepare(&place, &code(key), None)?;
    Ok((setup, place, missing))
}

/// O que preparar ao abrir um destes quadros.
pub(super) fn open(app: &mut App, dialog: Option<HubDialog>) {
    match dialog {
        Some(HubDialog::Backup) => app.open_backup(),
        Some(HubDialog::Restore) => app.hubs.restoring = Restoring::default(),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cloud_is_known_by_its_folder() {
        for path in
            ["C:/Users/x/OneDrive/a", "G:/Meu Drive", "/home/x/Dropbox/b", "C:/OneDrive - Loja"]
        {
            assert!(is_cloud(Path::new(path)), "{path}");
        }
        for path in ["D:/Backup", "/home/x/omega", "C:/Users/Megan"] {
            assert!(!is_cloud(Path::new(path)), "{path}");
        }
    }
}
