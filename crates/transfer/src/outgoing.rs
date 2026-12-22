//! Lê um arquivo em blocos, fora da thread da rede: um disco lento não pode calar a voz.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError, sync_channel};
use std::thread;

use aws_lc_rs::digest::{Context, SHA256};

use crate::{Digest, FileTrouble};

/// Bytes por bloco. Pequeno, para não segurar a voz em uma internet lenta.
pub const BLOCK: usize = 8 * 1024;
/// Blocos lidos com antecedência.
const AHEAD: usize = 256;

/// Tamanho, se for um arquivo comum que dê para ler.
pub fn size_of(path: &Path) -> Result<u64, FileTrouble> {
    let fail = |error: io::Error| FileTrouble::Unreadable(error.to_string());
    let about = File::open(path).and_then(|file| file.metadata()).map_err(fail)?;
    if about.is_file() { Ok(about.len()) } else { Err(fail(io::ErrorKind::IsADirectory.into())) }
}

/// Leitura em andamento. Descartar encerra.
pub struct Reader {
    blocks: Receiver<io::Result<Vec<u8>>>,
    /// Quanto falta entregar.
    left: u64,
}

impl Reader {
    /// Lê de `from` até `size`, o tamanho combinado.
    pub fn start(path: PathBuf, from: u64, size: u64) -> Self {
        let (sender, blocks) = sync_channel(AHEAD);
        let left = size.saturating_sub(from);
        thread::spawn(move || {
            let mut file = match open_at(&path, from) {
                Ok(file) => file,
                Err(error) => {
                    let _ = sender.send(Err(error));
                    return;
                }
            };
            let mut left = left;
            while left > 0 {
                let len = usize::try_from(left).unwrap_or(BLOCK).min(BLOCK);
                let mut block = vec![0; len];
                let read = file.read_exact(&mut block).map(|()| block);
                let is_over = read.is_err();
                // Quem recebia desistiu.
                if sender.send(read).is_err() || is_over {
                    return;
                }
                left -= len as u64;
            }
        });
        Self { blocks, left }
    }

    /// `Ok(None)` quando não há bloco pronto agora, ou nada mais a ler.
    pub fn take(&mut self) -> Result<Option<Vec<u8>>, FileTrouble> {
        if self.left == 0 {
            return Ok(None);
        }
        match self.blocks.try_recv() {
            Ok(Ok(block)) => {
                self.left -= block.len() as u64;
                Ok(Some(block))
            }
            Ok(Err(error)) => Err(FileTrouble::Unreadable(error.to_string())),
            Err(TryRecvError::Empty) => Ok(None),
            Err(TryRecvError::Disconnected) => {
                Err(FileTrouble::Unreadable("a leitura parou".into()))
            }
        }
    }
}

fn open_at(path: &Path, from: u64) -> io::Result<File> {
    let mut file = File::open(path)?;
    file.seek(SeekFrom::Start(from))?;
    Ok(file)
}

/// Resumo dos primeiros `size` bytes. Lê o arquivo inteiro.
pub fn digest(path: &Path, size: u64) -> Result<Digest, FileTrouble> {
    let fail = |error: io::Error| FileTrouble::Unreadable(error.to_string());
    let mut file = File::open(path).map_err(fail)?.take(size);
    let (mut context, mut buffer, mut total) = (Context::new(&SHA256), vec![0; 256 * 1024], 0);
    loop {
        let read = file.read(&mut buffer).map_err(fail)?;
        if read == 0 {
            break;
        }
        context.update(&buffer[..read]);
        total += read as u64;
    }
    if total != size {
        return Err(FileTrouble::Changed);
    }
    finish(context)
}

pub fn finish(context: Context) -> Result<Digest, FileTrouble> {
    Digest::try_from(context.finish().as_ref()).map_err(|_| FileTrouble::Changed)
}
