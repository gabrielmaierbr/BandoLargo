//! Liga o servidor de um grupo. Ver `docker/LEIA-ME.md`.

use std::path::PathBuf;
use std::time::Duration;

use bandolargo_hub::{Address, Key, PORT, Result, Setup, connect};
use bandolargo_server::{DATABASE, Server};

const HELP: &str = "\
Servidor do BandoLargo

  bandolargo-servidor [pasta]           liga, com os dados nesta pasta (padrão: dados)
  bandolargo-servidor saude [porta]     confere se há um ligado neste computador
  bandolargo-servidor atualizar         baixa a versão mais nova (no Docker, use atualizar.sh)

Na primeira vez, cria a configuração em servidor.toml. No Docker, a pasta vem de BANDO_DADOS.";

fn main() {
    let words: Vec<_> = std::env::args().skip(1).collect();
    let words: Vec<_> = words.iter().map(String::as_str).collect();
    let result = match words[..] {
        ["ajuda" | "-h" | "--help", ..] => return println!("{HELP}"),
        ["atualizar", ..] => update(),
        ["saude", ref rest @ ..] => check(rest.first().and_then(|it| it.parse().ok())),
        ref words => run(words.first().map(PathBuf::from)),
    };
    if let Err(error) = result {
        eprintln!("{error}");
        std::process::exit(1);
    }
}

fn check(port: Option<u16>) -> Result<()> {
    let me = Key::from_seed(Key::random_seed()?).ok_or("sem chave")?;
    let address = Address { host: "127.0.0.1".into(), port: port.unwrap_or(PORT) };
    connect(&address, &me, None).map(|line| line.close())
}

/// Dentro do Docker, o programa não se troca: a pasta dele é só de leitura.
fn updater() -> Option<bandolargo_updater::Updater> {
    let is_docker = std::env::var_os("BANDO_DADOS").is_some();
    if is_docker { None } else { bandolargo_updater::Updater::server(env!("CARGO_PKG_VERSION")) }
}

fn update() -> Result<()> {
    let updater = updater().ok_or("no Docker, rode atualizar.sh na pasta do compose.yml")?;
    println!("Procurando…");
    match updater.fetch(&|_, _| {})? {
        Some(version) => {
            updater.swap()?;
            println!("Pronto: {version}. Se o servidor estiver aberto, feche e abra de novo.");
        }
        None => println!("Já é a mais nova."),
    }
    Ok(())
}

/// Conta, ao ligar e uma vez por dia, que há uma versão nova. Quem hospeda decide quando trocar.
fn look_for_updates() {
    let Some(updater) = updater() else { return };
    let script = if cfg!(windows) { "atualizar.bat" } else { "atualizar.sh" };
    updater.clean_up();
    std::thread::spawn(move || {
        loop {
            if let Ok(Some(version)) = updater.check() {
                println!("Há uma versão nova, a {version}. Para trocar, use o {script}.");
            }
            std::thread::sleep(Duration::from_secs(24 * 3600));
        }
    });
}

fn run(folder: Option<PathBuf>) -> Result<()> {
    let folder = folder.or_else(|| std::env::var_os("BANDO_DADOS").map(PathBuf::from));
    let folder = folder.unwrap_or_else(|| PathBuf::from("dados"));
    if !folder.join(Setup::FILE).exists() {
        // Um banco sem a configuração: criar outra chave faria dele outro servidor.
        if folder.join(DATABASE).exists() {
            return Err("há dados aqui, mas falta o servidor.toml. Traga a cópia dele.".into());
        }
        Setup::new("", None)?.write(&folder)?;
    }
    let setup = Setup::read(&folder)?;
    // Um servidor parado agora há pouco pode ainda estar largando a porta.
    let mut server = Server::start(&folder, &setup, &Server::EVERYONE);
    for _ in 0..10 {
        if server.is_ok() {
            break;
        }
        std::thread::sleep(Duration::from_millis(500));
        server = Server::start(&folder, &setup, &Server::EVERYONE);
    }
    let server = server?;
    let place = std::path::absolute(&folder).unwrap_or(folder);
    println!("Ligado na porta {}, com os dados em {}", server.address.port(), place.display());
    if let Some(code) = &server.code {
        println!("Para ser o dono, entre pelo programa com este código: {code}");
    }
    look_for_updates();
    server.stay()
}
