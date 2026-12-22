//! Protótipo da etapa 0: codifica a tela na placa de vídeo com Media Foundation.
//!
//! Mede o tempo da chegada do quadro até os bytes prontos para enviar.
//! Só grava o vídeo quando `--salvar` é usado.

#[cfg(windows)]
mod container;
#[cfg(windows)]
mod encoder;
#[cfg(windows)]
mod gpu;
#[cfg(windows)]
mod options;
#[cfg(windows)]
mod report;
#[cfg(windows)]
mod source;
#[cfg(windows)]
mod timer;

#[cfg(windows)]
type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;

#[cfg(windows)]
fn main() -> Result<()> {
    let options = options::Options::parse(std::env::args().skip(1))?;
    let _timer = options.precise_timer.then(timer::PreciseTimer::start);
    let report = source::run(&options)?;
    println!("{report}");
    Ok(())
}

#[cfg(not(windows))]
fn main() {
    eprintln!("este protótipo só funciona no Windows");
}
