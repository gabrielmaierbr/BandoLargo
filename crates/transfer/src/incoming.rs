//! Grava o que chega em um arquivo provisório, e só no fim dá a ele o nome escolhido.

use std::fs::{self, File, OpenOptions};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread;

use aws_lc_rs::digest::{Context, SHA256};

use crate::outgoing::finish;
use crate::{Digest, FileTrouble, space};

/// Folga além do tamanho do arquivo, para não encher o disco.
const MARGIN: u64 = 64 * 1024 * 1024;

pub enum Progress {
    /// O arquivo provisório, que cresce em ordem até o fim.
    Opened(PathBuf),
    /// Bytes já gravados.
    Written(u64),
    /// Conferido e com o nome definitivo.
    Kept(PathBuf),
    Failed(FileTrouble),
}

enum Work {
    Block(Vec<u8>),
    Finish(Digest),
}

/// Gravação em andamento. Descartar antes do fim apaga o que foi recebido.
pub struct Writer(Sender<Work>);

impl Writer {
    /// `target` foi escolhido pela pessoa neste computador. Com `replaces`, ela já aceitou
    /// trocar o arquivo que está lá. `report` roda na thread da gravação.
    pub fn start(
        target: PathBuf,
        replaces: bool,
        size: u64,
        report: impl Fn(Progress) + Send + 'static,
    ) -> Self {
        let (sender, work) = channel();
        thread::spawn(move || match run((&target, replaces), size, &work, &report) {
            Ok(Some(path)) => report(Progress::Kept(path)),
            // Desistiram.
            Ok(None) => {}
            Err(trouble) => report(Progress::Failed(trouble)),
        });
        Self(sender)
    }

    /// Os blocos chegam em ordem, sem pular nenhum.
    pub fn write(&self, block: Vec<u8>) {
        let _ = self.0.send(Work::Block(block));
    }

    /// Não vem mais nada. Confere com o resumo de quem mandou.
    pub fn finish(&self, digest: Digest) {
        let _ = self.0.send(Work::Finish(digest));
    }
}

fn fail(error: &std::io::Error) -> FileTrouble {
    match error.kind() {
        ErrorKind::StorageFull | ErrorKind::QuotaExceeded | ErrorKind::FileTooLarge => {
            FileTrouble::NoSpace
        }
        _ => FileTrouble::Unwritable(error.to_string()),
    }
}

/// Arquivo provisório. Some se não for guardado.
struct Partial {
    path: PathBuf,
    file: Option<File>,
}

impl Drop for Partial {
    fn drop(&mut self) {
        // Fechar antes: o Windows não apaga um arquivo aberto.
        self.file = None;
        let _ = fs::remove_file(&self.path);
    }
}

impl Partial {
    fn create(target: &Path) -> Result<Self, FileTrouble> {
        let name = target.file_name().unwrap_or_default().to_string_lossy();
        for number in 0..100 {
            let path = target.with_file_name(format!("{name}.{number}.parcial"));
            match OpenOptions::new().write(true).create_new(true).open(&path) {
                Ok(file) => return Ok(Self { path, file: Some(file) }),
                Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
                Err(error) => return Err(fail(&error)),
            }
        }
        Err(fail(&ErrorKind::AlreadyExists.into()))
    }
}

fn run(
    (target, replaces): (&Path, bool),
    size: u64,
    work: &Receiver<Work>,
    report: &impl Fn(Progress),
) -> Result<Option<PathBuf>, FileTrouble> {
    let folder = target.parent().ok_or_else(|| fail(&ErrorKind::NotFound.into()))?;
    if space::free(folder).is_some_and(|free| free < size.saturating_add(MARGIN)) {
        return Err(FileTrouble::NoSpace);
    }
    let mut partial = Partial::create(target)?;
    let (mut context, mut written) = (Context::new(&SHA256), 0);
    report(Progress::Opened(partial.path.clone()));
    // Avisa que está pronto para receber.
    report(Progress::Written(0));
    let expected = loop {
        match work.recv() {
            Ok(Work::Block(block)) => {
                written += block.len() as u64;
                if written > size {
                    return Err(FileTrouble::Changed);
                }
                context.update(&block);
                if let Some(file) = &mut partial.file {
                    file.write_all(&block).map_err(|error| fail(&error))?;
                }
                report(Progress::Written(written));
            }
            Ok(Work::Finish(digest)) => break digest,
            Err(_) => return Ok(None),
        }
    };
    if written != size || finish(context)? != expected {
        return Err(FileTrouble::Changed);
    }
    if let Some(file) = partial.file.take() {
        file.sync_all().map_err(|error| fail(&error))?;
    }
    keep(&partial.path, target, replaces).map(Some)
}

/// Dá o nome definitivo sem apagar nada que já exista: na dúvida, numera.
fn keep(partial: &Path, target: &Path, replaces: bool) -> Result<PathBuf, FileTrouble> {
    mark_as_foreign(partial);
    if replaces {
        fs::rename(partial, target).map_err(|error| fail(&error))?;
        return Ok(target.to_owned());
    }
    let stem = target.file_stem().unwrap_or_default().to_string_lossy();
    let extension = target.extension().map(|it| format!(".{}", it.to_string_lossy()));
    for number in 1..1000 {
        let path = if number == 1 {
            target.to_owned()
        } else {
            let extension = extension.as_deref().unwrap_or_default();
            target.with_file_name(format!("{stem} ({number}){extension}"))
        };
        // Reserva o nome antes: `rename` passaria por cima de outro arquivo.
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(_) => {
                return match fs::rename(partial, &path) {
                    Ok(()) => Ok(path),
                    Err(error) => {
                        let _ = fs::remove_file(&path);
                        Err(fail(&error))
                    }
                };
            }
            Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
            Err(error) => return Err(fail(&error)),
        }
    }
    Err(fail(&ErrorKind::AlreadyExists.into()))
}

/// Conta ao Windows que o arquivo veio de fora, como fazem os navegadores. Assim ele avisa antes
/// de executar um programa. Discos sem este recurso ficam sem a marca.
fn mark_as_foreign(path: &Path) {
    if cfg!(windows) {
        let mut stream = path.as_os_str().to_owned();
        stream.push(":Zone.Identifier");
        let _ = fs::write(stream, "[ZoneTransfer]\r\nZoneId=3\r\n");
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::{BLOCK, Reader, digest};

    fn folder(name: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!("turma-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        path
    }

    fn start(target: PathBuf, size: u64) -> (Writer, Receiver<Progress>) {
        let (sender, progress) = channel();
        (Writer::start(target, false, size, move |it| drop(sender.send(it))), progress)
    }

    fn end(progress: &Receiver<Progress>) -> Result<PathBuf, FileTrouble> {
        loop {
            match progress.recv_timeout(Duration::from_secs(5)).unwrap() {
                Progress::Opened(_) | Progress::Written(_) => {}
                Progress::Kept(path) => return Ok(path),
                Progress::Failed(trouble) => return Err(trouble),
            }
        }
    }

    fn files(folder: &Path) -> Vec<String> {
        let mut names: Vec<_> = fs::read_dir(folder)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn file_arrives_whole_even_when_resumed_and_never_replaces_another() {
        let home = folder("inteiro");
        let (source, target) = (home.join("de.bin"), home.join("para.bin"));
        let content: Vec<u8> = (0..BLOCK * 3 + 7).map(|index| (index % 251) as u8).collect();
        fs::write(&source, &content).unwrap();
        fs::write(&target, "já existia").unwrap();
        let size = content.len() as u64;
        let (writer, progress) = start(target.clone(), size);
        let mut sent = 0;
        // A leitura recomeça no meio, como depois de uma queda.
        for stop in [BLOCK as u64 * 2, size] {
            let mut reader = Reader::start(source.clone(), sent, size);
            while sent < stop {
                if let Some(block) = reader.take().unwrap() {
                    sent += block.len() as u64;
                    writer.write(block);
                }
            }
        }
        writer.finish(digest(&source, size).unwrap());
        let kept = end(&progress).unwrap();
        assert_eq!(kept, home.join("para (2).bin"));
        assert_eq!(fs::read(&kept).unwrap(), content);
        assert_eq!(fs::read(&target).unwrap(), "já existia".as_bytes());
        if cfg!(windows) {
            let mark = fs::read_to_string(format!("{}:Zone.Identifier", kept.display()));
            assert!(mark.unwrap().contains("ZoneId=3"));
        }
        assert_eq!(files(&home), ["de.bin", "para (2).bin", "para.bin"]);
        fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn replaces_only_when_the_person_agreed() {
        let home = folder("troca");
        let target = home.join("a.txt");
        fs::write(&target, "antigo").unwrap();
        let (sender, progress) = channel();
        let writer = Writer::start(target.clone(), true, 4, move |it| drop(sender.send(it)));
        writer.write(b"novo".to_vec());
        let source = home.join("fonte");
        fs::write(&source, "novo").unwrap();
        writer.finish(digest(&source, 4).unwrap());
        assert_eq!(end(&progress).unwrap(), target);
        assert_eq!(fs::read_to_string(&target).unwrap(), "novo");
        fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn nothing_is_left_behind_when_it_goes_wrong() {
        let home = folder("sobras");
        let target = home.join("a.txt");
        // Conteúdo diferente do combinado.
        let (writer, progress) = start(target.clone(), 3);
        writer.write(b"abc".to_vec());
        writer.finish([0; 32]);
        assert_eq!(end(&progress), Err(FileTrouble::Changed));
        // Mais do que foi anunciado.
        let (writer, progress) = start(target.clone(), 3);
        writer.write(b"abcd".to_vec());
        assert_eq!(end(&progress), Err(FileTrouble::Changed));
        // Desistência no meio.
        let (writer, progress) = start(target.clone(), 3);
        writer.write(b"a".to_vec());
        drop(writer);
        while progress.recv().is_ok() {}
        // Maior que qualquer disco.
        if cfg!(windows) {
            let (_writer, progress) = start(target, u64::MAX / 2);
            assert_eq!(end(&progress), Err(FileTrouble::NoSpace));
        }
        let (_writer, progress) = start(home.join("não existe").join("b.txt"), 1);
        assert!(matches!(end(&progress), Err(FileTrouble::Unwritable(_) | FileTrouble::NoSpace)));
        std::thread::sleep(Duration::from_millis(50));
        assert!(files(&home).is_empty(), "{:?}", files(&home));
        fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn empty_and_missing_files() {
        let home = folder("vazio");
        let source = home.join("vazio");
        fs::write(&source, "").unwrap();
        let (writer, progress) = start(home.join("copia"), 0);
        writer.finish(digest(&source, 0).unwrap());
        assert_eq!(end(&progress).unwrap(), home.join("copia"));
        assert_eq!(digest(&source, 5), Err(FileTrouble::Changed));
        assert!(crate::size_of(&home).is_err() && crate::size_of(&home.join("x")).is_err());
        let mut reader = Reader::start(home.join("x"), 0, 5);
        let error = loop {
            match reader.take() {
                Ok(_) => std::thread::yield_now(),
                Err(error) => break error,
            }
        };
        assert!(matches!(error, FileTrouble::Unreadable(_)));
        fs::remove_dir_all(home).unwrap();
    }
}
