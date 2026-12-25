//! Liga o servidor de um grupo. Ver `docker/LEIA-ME.md`.

use std::path::{Path, PathBuf};
use std::time::Duration;

use bandolargo_hub::{Address, Key, PORT, Result, Setup, connect};
use bandolargo_server::backup::{self, Backups, Plan};
use bandolargo_server::{DATABASE, Server, bot};

const HELP: &str = "\
Servidor do BandoLargo

  bandolargo-servidor [pasta]           liga, com os dados nesta pasta (padrão: dados)
  bandolargo-servidor saude [porta]     confere se há um ligado neste computador
  bandolargo-servidor atualizar         baixa a versão mais nova (no Docker, use atualizar.sh)
  bandolargo-servidor atualizador       escreve o atualizar.sh desta versão
  bandolargo-servidor copia [pasta]     faz agora o backup descrito em servidor.toml
  bandolargo-servidor bot <chave> [-- programa do bot]
                                        liga um bot, que conversa em linhas de JSON. Ver BOTS.md
  bandolargo-servidor codigo            sorteia um código para backup_code
  bandolargo-servidor restaurar <backup> <pasta nova> [código] [número]
                                        traz um backup de volta: sem número, o mais novo

Na primeira vez, cria a configuração em servidor.toml. No Docker, a pasta vem de BANDO_DADOS.";

fn main() {
    let words: Vec<_> = std::env::args().skip(1).collect();
    let words: Vec<_> = words.iter().map(String::as_str).collect();
    let result = match words[..] {
        ["ajuda" | "-h" | "--help", ..] => return println!("{HELP}"),
        ["atualizar", ..] => update(),
        ["copia", ref rest @ ..] => copy(rest.first().map(PathBuf::from)),
        ["bot", key, "--", ref command @ ..] => bot::run(key, command),
        ["bot", key] => bot::run(key, &[]),
        ["bot", ..] => Err("uso: bot <chave> -- <programa do bot>".into()),
        // Da imagem, que ninguém troca por dentro: na pasta dos dados, uma falha do servidor viraria
        // um comando no computador de quem hospeda.
        ["atualizador", ..] => return print!("{}", include_str!("../docker/atualizar.sh")),
        ["codigo", ..] => backup::new_code().map(|code| println!("{code}")),
        ["restaurar", from, to, ref rest @ ..] => restore(from.as_ref(), to.as_ref(), rest),
        ["restaurar", ref rest @ ..] => list(rest.first().map(PathBuf::from)),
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
    let is_docker = brand::data_variable().is_some();
    if is_docker { None } else { bandolargo_updater::Updater::server(env!("CARGO_PKG_VERSION")) }
}

fn update() -> Result<()> {
    let updater = updater().ok_or("no Docker, rode atualizar.sh na pasta do compose.yml")?;
    // Pedido por update.sh ou actualizar.sh.
    let english = std::env::var("SERVER_LANG").is_ok_and(|it| it == "en");
    let say = |ours: &str, theirs: &str| println!("{}", if english { theirs } else { ours });
    say("Procurando…", "Looking for a new version…");
    match updater.fetch(&|_, _| {})? {
        Some(version) => {
            updater.swap()?;
            say(
                &format!("Pronto: {version}. Se o servidor estiver aberto, feche e abra de novo."),
                &format!("Done: {version}. If the server is open, close it and open it again."),
            );
        }
        None => say("Já é a mais nova.", "Already the latest version."),
    }
    Ok(())
}

/// Conta, ao ligar e uma vez por dia, que há uma versão nova. Quem hospeda decide quando trocar.
fn look_for_updates() {
    let is_docker = brand::data_variable().is_some();
    let updater = bandolargo_updater::Updater::server(env!("CARGO_PKG_VERSION"));
    let Some(updater) = updater else { return };
    let script = if cfg!(windows) { "atualizar.bat" } else { "atualizar.sh" };
    if !is_docker {
        updater.clean_up();
    }
    std::thread::spawn(move || {
        loop {
            if let Ok(Some(version)) = updater.check() {
                println!("Há uma versão nova, a {version}. Para trocar, use o {script}.");
            }
            std::thread::sleep(Duration::from_secs(24 * 3600));
        }
    });
}

fn data(folder: Option<PathBuf>) -> PathBuf {
    let folder = folder.or_else(brand::data_variable);
    folder.unwrap_or_else(|| PathBuf::from("dados"))
}

/// Dia e hora em UTC, sem depender do fuso de quem hospeda.
fn moment(at: u64) -> String {
    let (days, rest) = (at / 86_400, at % 86_400);
    // As contas de Howard Hinnant: o ano começa em março, e o dia a mais fica no fim.
    let shifted = days + 719_468;
    let (era, day) = (shifted / 146_097, shifted % 146_097);
    let year = (day - day / 1460 + day / 36_524 - day / 146_096) / 365;
    let day = day - (365 * year + year / 4 - year / 100);
    let month = (5 * day + 2) / 153;
    let day = day - (153 * month + 2) / 5 + 1;
    let month = if month < 10 { month + 3 } else { month - 9 };
    let year = era * 400 + year + u64::from(month <= 2);
    format!("{year}-{month:02}-{day:02} {:02}:{:02} UTC", rest / 3600, rest / 60 % 60)
}

fn copy(folder: Option<PathBuf>) -> Result<()> {
    let folder = data(folder);
    let setup = Setup::read(&folder)?;
    let plan = Plan::of(&setup)?.ok_or("escreva em servidor.toml a pasta do backup")?;
    let at = backup::make(&folder, &setup, &plan)?;
    println!("Pronto: {}, em {}", moment(at), plan.folder.display());
    Ok(())
}

fn list(folder: Option<PathBuf>) -> Result<()> {
    let folder = folder.ok_or("diga a pasta do backup")?;
    let all = backup::all(&folder);
    if all.is_empty() {
        return Err("não há backup nessa pasta".into());
    }
    for (at, made) in all.iter().enumerate() {
        println!("{}. {}", at + 1, moment(*made));
    }
    println!(
        "Para trazer um: bandolargo-servidor restaurar <backup> <pasta nova> [código] [número]"
    );
    Ok(())
}

fn restore(from: &Path, to: &Path, rest: &[&str]) -> Result<()> {
    let number = rest.iter().find_map(|it| it.parse::<usize>().ok()).unwrap_or(1);
    let code = rest.iter().find(|it| it.parse::<usize>().is_err()).map(|it| (*it).to_owned());
    let code = code.or_else(|| backup::code_in(from)).ok_or("falta o código do backup")?;
    let all = backup::all(from);
    let at = number.checked_sub(1).and_then(|at| all.get(at)).ok_or("não há esse backup")?;
    let (setup, missing) = backup::restore(from, *at, &code, to)?;
    setup.write(to)?;
    println!("Pronto, em {}. O backup é de {}.", to.display(), moment(*at));
    if missing > 0 {
        println!("Faltaram {missing} arquivos do chat.");
    }
    Ok(())
}

fn run(folder: Option<PathBuf>) -> Result<()> {
    let folder = data(folder);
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
    // Fica até o fim do programa, que é quando `stay` acaba.
    let _backups = Plan::of(&setup)?.map(|plan| {
        println!("Backup a cada {} h em {}", plan.hours, plan.folder.display());
        Backups::start(folder.clone(), setup.clone(), plan)
    });
    let place = std::path::absolute(&folder).unwrap_or(folder);
    println!("Ligado na porta {}, com os dados em {}", server.address.port(), place.display());
    if let Some(code) = &server.code {
        println!("Para ser o dono, entre pelo programa com este código: {code}");
    }
    look_for_updates();
    server.stay()
}

#[cfg(test)]
mod tests {
    #[test]
    fn days_are_right_around_the_leap() {
        let read = [0, 951_782_399, 951_782_400, 951_868_800, 1_798_203_912].map(super::moment);
        let days = ["1970-01-01 00:00", "2000-02-28 23:59", "2000-02-29 00:00", "2000-03-01 00:00"];
        for (read, day) in read.iter().zip(days) {
            assert_eq!(*read, format!("{day} UTC"));
        }
        assert!(read[4].starts_with("2026-12-25"), "{}", read[4]);
    }
}
