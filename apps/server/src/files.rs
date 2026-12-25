//! Os arquivos na pasta, pelo resumo do conteúdo: o mesmo mandado duas vezes ocupa uma.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use aws_lc_rs::digest::{Context, SHA256};

/// O que ficou pela metade espera por este tempo quem o mandava.
const HALF_WAY: Duration = Duration::from_secs(2 * 24 * 3600);
const PIECE: usize = 256 * 1024;
const KEPT: &str = "arquivos";

pub struct Files {
    kept: PathBuf,
    arriving: PathBuf,
}

/// Só o que é mesmo um resumo vira nome de arquivo.
pub fn is_hash(text: &str) -> bool {
    text.len() == 64 && text.bytes().all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

/// Onde fica um arquivo inteiro, na pasta de um servidor.
pub fn place_in(folder: &Path, sha256: &str) -> PathBuf {
    folder.join(KEPT).join(&sha256[..2]).join(sha256)
}

/// Todos os arquivos inteiros, pelo resumo.
pub fn all(folder: &Path) -> io::Result<Vec<(String, PathBuf)>> {
    let mut all = Vec::new();
    for drawer in fs::read_dir(folder.join(KEPT))? {
        let drawer = drawer?.path();
        if !drawer.is_dir() {
            continue;
        }
        for file in fs::read_dir(drawer)? {
            let file = file?;
            let name = file.file_name().to_string_lossy().into_owned();
            if is_hash(&name) {
                all.push((name, file.path()));
            }
        }
    }
    Ok(all)
}

/// Os arquivos inteiros. O que estava chegando a pessoa manda de novo.
pub fn copy(from: &Path, to: &Path) -> io::Result<()> {
    let (from, to) = (from.join(KEPT), to.join(KEPT));
    fs::create_dir_all(&to)?;
    for drawer in fs::read_dir(from)? {
        let drawer = drawer?;
        let target = to.join(drawer.file_name());
        fs::create_dir_all(&target)?;
        for file in fs::read_dir(drawer.path())? {
            let file = file?;
            match fs::copy(file.path(), target.join(file.file_name())) {
                // Apagado agora, por quem o mandou.
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                other => _ = other?,
            }
        }
    }
    Ok(())
}

impl Files {
    pub fn open(folder: &Path) -> io::Result<Self> {
        let files = Self { kept: folder.join(KEPT), arriving: folder.join("chegando") };
        fs::create_dir_all(&files.kept)?;
        fs::create_dir_all(&files.arriving)?;
        Ok(files)
    }

    fn place(&self, sha256: &str) -> PathBuf {
        self.kept.join(&sha256[..2]).join(sha256)
    }

    pub fn read(&self, sha256: &str, from: u64) -> io::Result<File> {
        let mut file = File::open(self.place(sha256))?;
        file.seek(SeekFrom::Start(from))?;
        Ok(file)
    }

    /// Começa ou continua a receber. `who` separa duas pessoas mandando o mesmo.
    pub fn receive(&self, sha256: &str, who: &str, size: u64) -> io::Result<Arriving> {
        let path = self.arriving.join(format!("{sha256}-{who}"));
        let mut file =
            OpenOptions::new().create(true).truncate(false).read(true).write(true).open(&path)?;
        let (mut context, mut at, mut buffer) = (Context::new(&SHA256), 0, vec![0; PIECE]);
        loop {
            let len = file.read(&mut buffer)?;
            if len == 0 || at + len as u64 > size {
                break;
            }
            context.update(&buffer[..len]);
            at += len as u64;
        }
        file.set_len(at)?;
        file.seek(SeekFrom::Start(at))?;
        Ok(Arriving { path, file, context, at })
    }

    /// Confere e guarda. Falso, e some, se o conteúdo for outro.
    pub fn keep(&self, arriving: Arriving, sha256: &str) -> io::Result<bool> {
        let Arriving { path, file, context, .. } = arriving;
        file.sync_all()?;
        drop(file);
        let hash = context.finish();
        let hash: String = hash.as_ref().iter().map(|byte| format!("{byte:02x}")).collect();
        if hash != sha256 {
            fs::remove_file(path)?;
            return Ok(false);
        }
        let place = self.place(sha256);
        fs::create_dir_all(place.parent().unwrap_or(&self.kept))?;
        fs::rename(path, place)?;
        Ok(true)
    }

    pub fn delete(&self, sha256: &str) {
        let _ = fs::remove_file(self.place(sha256));
    }

    /// Joga fora o que ficou pela metade e ninguém voltou para terminar.
    pub fn sweep(&self) {
        for file in fs::read_dir(&self.arriving).into_iter().flatten().flatten() {
            let age = file.metadata().and_then(|it| it.modified()).ok();
            let age = age.and_then(|at| SystemTime::now().duration_since(at).ok());
            if age.is_some_and(|age| age > HALF_WAY) {
                let _ = fs::remove_file(file.path());
            }
        }
    }
}

pub struct Arriving {
    path: PathBuf,
    file: File,
    context: Context,
    pub at: u64,
}

impl Arriving {
    pub fn write(&mut self, data: &[u8]) -> io::Result<()> {
        self.file.write_all(data)?;
        self.context.update(data);
        self.at += data.len() as u64;
        Ok(())
    }
}
