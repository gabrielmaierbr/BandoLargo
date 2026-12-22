//! Atualização pelos lançamentos do GitHub.
//!
//! Cada lançamento traz `update.json`, com a versão e o resumo do programa, e a assinatura dele.
//! Só o dono do projeto tem a chave que assina. Uma conta invadida ou um servidor no caminho não
//! bastam para entregar outro programa no lugar.
//!
//! O pacote é um zip com uma pasta, e nela o programa e as licenças. Ele é baixado para
//! `Data/Update`, e o que está dentro entra no lugar do atual ao abrir de novo. As preferências
//! nunca vão no pacote nem são tocadas.

mod package;

use std::cmp::Ordering;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use aws_lc_rs::digest::{Context, SHA256};
use aws_lc_rs::signature::{ED25519, UnparsedPublicKey};
use serde::{Deserialize, Serialize};
use ureq::Agent;
use ureq::tls::{RootCerts, TlsConfig};

const RELEASES: &str = "https://github.com/gabrielmaierbr/BandoLargo/releases";
pub use package::pack;

/// Pasta dentro do pacote.
pub const FOLDER: &str = "BandoLargo";
pub const PROGRAM: &str = "BandoLargo.exe";
/// Nomes dos arquivos em cada lançamento.
pub const MANIFEST: &str = "update.json";
pub const SIGNATURE: &str = "update.json.sig";
/// O programa que estava em uso, até o novo abrir.
const PREVIOUS: &str = "previous.exe";
/// O pacote baixado, e o que saiu dele enquanto a troca não termina.
const PACKAGE: &str = "package.zip";
const UNPACKED: &str = "new";
/// Começo do nome do que ainda está sendo baixado.
const PARTIAL: &str = "partial-";
/// Chave pública, em hexadecimal.
const KEY: &str = include_str!("../release.pub");

const MAX_MANIFEST: u64 = 4 * 1024;
const MAX_PACKAGE: u64 = 200 * 1024 * 1024;
const TIMEOUT: Duration = Duration::from_secs(20);
/// O GitHub às vezes entrega uma conexão muito mais lenta que as outras. Passado este tempo, abre
/// outra e continua de onde parou, então quem tem internet lenta também chega ao fim.
const TURN: Duration = Duration::from_secs(12);
/// Conexões seguidas sem receber nada antes de deixar para depois.
const MAX_EMPTY: u32 = 4;

pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;

/// `maior.menor.correção`, na ordem.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version(u32, u32, u32);

impl Version {
    pub fn parse(text: &str) -> Option<Self> {
        let mut parts = text.split('.').map(|part| part.parse().ok());
        let version = Self(parts.next()??, parts.next()??, parts.next()??);
        parts.next().is_none().then_some(version)
    }
}

/// Tamanho e resumo de um arquivo.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Contents {
    pub size: u64,
    pub sha256: String,
}

impl Contents {
    /// # Errors
    /// Quando o arquivo não pode ser lido.
    pub fn of(file: &Path) -> io::Result<Self> {
        Ok(Self { size: fs::metadata(file)?.len(), sha256: digest(file)? })
    }

    fn matches(&self, file: &Path) -> bool {
        fs::metadata(file).is_ok_and(|about| about.len() == self.size)
            && digest(file).is_ok_and(|sha256| sha256 == self.sha256)
    }

    fn makes_sense(&self) -> bool {
        self.size <= MAX_PACKAGE && unhex(&self.sha256).is_some_and(|sum| sum.len() == 32)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    pub version: String,
    /// O programa. Fica fora de `package` porque é só isto que as versões até a 0.3.0 leem.
    #[serde(flatten)]
    pub program: Contents,
    /// Falta nos lançamentos até a 0.3.0.
    #[serde(default)]
    pub package: Option<Contents>,
}

/// Nome do pacote de uma versão.
pub fn package_name(version: &str) -> String {
    format!("{FOLDER}-{version}-windows-x64.zip")
}

impl Manifest {
    /// Descreve um lançamento pronto.
    ///
    /// # Errors
    /// Quando o arquivo não pode ser lido.
    pub fn describe(version: &str, program: &Path, package: &Path) -> io::Result<Self> {
        let (program, package) = (Contents::of(program)?, Contents::of(package)?);
        Ok(Self { version: version.to_owned(), program, package: Some(package) })
    }

    fn is_newer_than(&self, current: &str) -> bool {
        match (Version::parse(&self.version), Version::parse(current)) {
            (Some(new), Some(current)) => new.cmp(&current) == Ordering::Greater,
            _ => false,
        }
    }
}

pub fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    bytes.iter().fold(String::new(), |mut text, byte| {
        let _ = write!(text, "{byte:02x}");
        text
    })
}

fn unhex(text: &str) -> Option<Vec<u8>> {
    let (pairs, []) = text.trim().as_bytes().as_chunks::<2>() else { return None };
    let byte = |pair: &[u8; 2]| u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok();
    pairs.iter().map(byte).collect()
}

fn digest(path: &Path) -> io::Result<String> {
    let mut file = File::open(path)?;
    let mut context = Context::new(&SHA256);
    let mut buffer = vec![0; 64 * 1024];
    loop {
        match file.read(&mut buffer)? {
            0 => return Ok(hex(context.finish().as_ref())),
            len => context.update(&buffer[..len]),
        }
    }
}

/// Onde procurar e guardar atualizações.
#[derive(Debug, Clone)]
pub struct Updater {
    releases: String,
    key: Vec<u8>,
    current: String,
    program: PathBuf,
    folder: PathBuf,
}

impl Updater {
    /// `None` em sistemas e compilações que não se atualizam sozinhos.
    pub fn new(current: &str) -> Option<Self> {
        if !cfg!(windows)
            || (cfg!(debug_assertions) && option_env!("BANDO_TEST_RELEASES").is_none())
        {
            return None;
        }
        // Só para testar a troca com o programa de verdade. A assinatura continua valendo.
        let releases = option_env!("BANDO_TEST_RELEASES").unwrap_or(RELEASES);
        Self::at(releases, unhex(KEY)?, current, std::env::current_exe().ok()?)
    }

    fn at(releases: &str, key: Vec<u8>, current: &str, program: PathBuf) -> Option<Self> {
        let folder = program.parent()?.join("Data").join("Update");
        let (releases, current) = (releases.to_owned(), current.to_owned());
        Some(Self { releases, key, current, program, folder })
    }

    fn agent() -> Agent {
        let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
        let tls = TlsConfig::builder()
            .root_certs(RootCerts::PlatformVerifier)
            .unversioned_rustls_crypto_provider(provider)
            .build();
        Agent::config_builder()
            .tls_config(tls)
            .timeout_connect(Some(TIMEOUT))
            .timeout_recv_response(Some(TIMEOUT))
            .timeout_recv_body(Some(TURN))
            .user_agent("BandoLargo")
            .build()
            .into()
    }

    /// Procura uma versão mais nova e a deixa pronta. Devolve qual é, se houver.
    ///
    /// # Errors
    /// Quando o GitHub não responde, ou o que ele entrega não confere.
    pub fn fetch(&self) -> Result<Option<String>> {
        let agent = Self::agent();
        let small = |name: &str| -> Result<Vec<u8>> {
            let mut answer =
                agent.get(format!("{}/latest/download/{name}", self.releases)).call()?;
            Ok(answer.body_mut().with_config().limit(MAX_MANIFEST).read_to_vec()?)
        };
        let (text, signature) = (small(MANIFEST)?, small(SIGNATURE)?);
        let manifest = self.verify(&text, &signature)?;
        if !manifest.is_newer_than(&self.current) {
            return Ok(None);
        }
        let package = manifest.package.as_ref().ok_or("este lançamento não tem pacote")?;
        let ready = self.ready();
        if ready.as_ref() == Some(&manifest.version) {
            return Ok(ready);
        }
        // O nome diz de qual pacote é o pedaço que já veio.
        let partial = self.folder.join(format!("{PARTIAL}{}", &package.sha256[..16]));
        if !partial.exists() {
            self.clear();
        }
        fs::create_dir_all(&self.folder)?;
        self.download(&agent, (&manifest.version, package.size), &partial)?;
        if !package.matches(&partial) {
            let _ = fs::remove_file(&partial);
            return Err("o arquivo baixado não confere".into());
        }
        // O pacote primeiro: sem os outros dois, ele é ignorado.
        fs::rename(&partial, self.folder.join(PACKAGE))?;
        fs::write(self.folder.join(SIGNATURE), signature)?;
        fs::write(self.folder.join(MANIFEST), text)?;
        Ok(Some(manifest.version))
    }

    /// Completa `partial`, em quantas conexões for preciso. Fechar o programa não perde nada.
    fn download(&self, agent: &Agent, (version, size): (&str, u64), partial: &Path) -> Result<()> {
        let name = package_name(version);
        let address = format!("{}/download/v{}/{name}", self.releases, version);
        let mut file = OpenOptions::new().create(true).append(true).open(partial)?;
        let (mut empty, mut failure) = (0, None);
        loop {
            let have = file.metadata()?.len();
            if have >= size {
                return Ok(file.sync_all()?);
            }
            if empty == MAX_EMPTY {
                return Err(failure.unwrap_or_else(|| "o arquivo veio incompleto".into()));
            }
            match agent.get(&address).header("Range", format!("bytes={have}-")).call() {
                Ok(mut answer) => {
                    if have > 0 && answer.status() != 206 {
                        // Mandou desde o começo.
                        file.set_len(0)?;
                    }
                    let left = size + 1 - file.metadata()?.len();
                    let mut body = answer.body_mut().as_reader().take(left);
                    // O que chegou antes de um erro já está no arquivo.
                    if let Err(error) = io::copy(&mut body, &mut file) {
                        failure = Some(error.into());
                    }
                }
                Err(error) => failure = Some(error.into()),
            }
            empty = if file.metadata()?.len() > have { 0 } else { empty + 1 };
        }
    }

    fn verify(&self, text: &[u8], signature: &[u8]) -> Result<Manifest> {
        UnparsedPublicKey::new(&ED25519, &self.key)
            .verify(text, signature)
            .map_err(|_| "a assinatura da atualização não confere")?;
        let manifest: Manifest = serde_json::from_slice(text)?;
        let is_known = Version::parse(&manifest.version).is_some();
        if !(is_known
            && manifest.program.makes_sense()
            && manifest.package.as_ref().is_none_or(Contents::makes_sense))
        {
            return Err("a descrição da atualização não faz sentido".into());
        }
        Ok(manifest)
    }

    /// Versão já baixada, conferida de novo: a pasta não é protegida.
    pub fn ready(&self) -> Option<String> {
        self.downloaded().map(|manifest| manifest.version)
    }

    fn downloaded(&self) -> Option<Manifest> {
        let read = |name| fs::read(self.folder.join(name)).ok();
        let manifest = self.verify(&read(MANIFEST)?, &read(SIGNATURE)?).ok()?;
        let is_good = manifest.is_newer_than(&self.current)
            && manifest.package.as_ref()?.matches(&self.folder.join(PACKAGE));
        is_good.then_some(manifest)
    }

    /// Põe a versão baixada no lugar desta e a abre. Quem chama deve fechar em seguida.
    ///
    /// # Errors
    /// Quando não há versão pronta ou a pasta não deixa trocar. Nesse caso tudo fica como estava.
    pub fn install(&self) -> Result<()> {
        self.swap()?;
        std::process::Command::new(&self.program).spawn()?;
        Ok(())
    }

    fn swap(&self) -> Result<()> {
        let manifest = self.downloaded().ok_or("nenhuma versão nova pronta")?;
        let (unpacked, previous) = (self.folder.join(UNPACKED), self.folder.join(PREVIOUS));
        let _ = fs::remove_dir_all(&unpacked);
        let others = package::unpack(&self.folder.join(PACKAGE), &unpacked)?;
        let program = unpacked.join(PROGRAM);
        if !manifest.program.matches(&program) {
            return Err("o programa dentro do pacote não confere".into());
        }
        let _ = fs::remove_file(&previous);
        // O Windows não deixa apagar um programa aberto, mas deixa mudar o nome dele.
        fs::rename(&self.program, &previous)?;
        if let Err(error) = fs::rename(&program, &self.program) {
            fs::rename(&previous, &self.program)?;
            return Err(error.into());
        }
        // As licenças acompanham o programa. Sem elas ele funciona, então uma falha não desfaz nada.
        let home = self.program.parent().unwrap_or(&self.folder);
        for name in others.iter().filter(|name| *name != Path::new(PROGRAM)) {
            let target = home.join(name);
            if let Some(folder) = target.parent() {
                let _ = fs::create_dir_all(folder);
            }
            let _ = fs::rename(unpacked.join(name), target);
        }
        let _ = fs::remove_file(self.folder.join(MANIFEST));
        Ok(())
    }

    /// Apaga o que sobrou da versão anterior, que ainda pode estar fechando.
    pub fn clean_up(&self) {
        let (previous, folder) = (self.folder.join(PREVIOUS), self.folder.clone());
        if !previous.exists() {
            return;
        }
        thread::spawn(move || {
            for _ in 0..30 {
                thread::sleep(Duration::from_secs(1));
                if fs::remove_file(&previous).is_ok() {
                    for name in [SIGNATURE, PACKAGE] {
                        let _ = fs::remove_file(folder.join(name));
                    }
                    let _ = fs::remove_dir_all(folder.join(UNPACKED));
                    // Só some se estiver vazia.
                    let _ = fs::remove_dir(&folder);
                    return;
                }
            }
        });
    }

    /// Descarta o que foi baixado.
    pub fn clear(&self) {
        let Ok(files) = fs::read_dir(&self.folder) else { return };
        for file in files.flatten().filter(|file| file.file_name() != PREVIOUS) {
            if fs::remove_file(file.path()).is_err() {
                let _ = fs::remove_dir_all(file.path());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;

    use aws_lc_rs::signature::{Ed25519KeyPair, KeyPair};

    use super::*;

    /// Um “GitHub” neste computador, com os arquivos dados. Cada conexão cai depois de `most`
    /// bytes.
    fn serve(files: HashMap<String, Vec<u8>>, most: usize) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut lines = BufReader::new(stream.try_clone().unwrap()).lines();
                let first = lines.next().unwrap().unwrap();
                let head: Vec<_> =
                    lines.map_while(|line| line.ok().filter(|l| !l.is_empty())).collect();
                let start = head.iter().find_map(|line| {
                    line.to_lowercase()
                        .strip_prefix("range: bytes=")?
                        .trim_end_matches('-')
                        .parse()
                        .ok()
                });
                let path = first.split(' ').nth(1).unwrap();
                let (status, body) = match (files.get(path), start) {
                    (None, _) => ("404 Not Found", &[][..]),
                    (Some(body), None) => ("200 OK", &body[..]),
                    (Some(body), Some(start)) => {
                        ("206 Partial Content", &body[body.len().min(start)..])
                    }
                };
                let head = format!(
                    "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream
                    .write_all(head.as_bytes())
                    .and_then(|()| stream.write_all(&body[..body.len().min(most)]));
            }
        });
        address
    }

    /// Entrega o pacote prometido.
    const GOOD: &[u8] = b"";
    const NEW: &str = "novo/BandoLargo.exe";

    /// Monta um pacote com este programa e uma licença.
    fn package(folder: &Path, program: &[u8]) -> PathBuf {
        let source = folder.join("novo");
        fs::create_dir_all(&source).unwrap();
        fs::write(folder.join(NEW), program).unwrap();
        fs::write(source.join("LICENSE"), "licença nova").unwrap();
        let package = folder.join("pacote.zip");
        pack(&[&folder.join(NEW), &source.join("LICENSE")], &package).unwrap();
        package
    }

    struct Scene {
        updater: Updater,
        folder: PathBuf,
    }

    impl Drop for Scene {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.folder);
        }
    }

    /// Programa 0.2.0 instalado. O lançamento diz ser `version`, assinado com a chave certa ou
    /// não, e entrega `delivered` no lugar de `promised`.
    fn scene(name: &str, version: &str, honest: bool, delivered: &[u8]) -> Scene {
        dropping(name, version, honest, delivered, usize::MAX)
    }

    /// O mesmo, com conexões que caem depois de `most` bytes.
    fn dropping(name: &str, version: &str, honest: bool, delivered: &[u8], most: usize) -> Scene {
        let folder =
            std::env::temp_dir().join(format!("bandolargo-atualiza-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        let program = folder.join("BandoLargo.exe");
        fs::write(&program, b"programa velho").unwrap();
        let promised = package(&folder, b"programa novo");
        let manifest = Manifest::describe(version, &folder.join(NEW), &promised).unwrap();
        let delivered =
            if delivered == GOOD { fs::read(&promised).unwrap() } else { delivered.to_vec() };
        let text = serde_json::to_vec(&manifest).unwrap();
        let (owner, thief) =
            (Ed25519KeyPair::generate().unwrap(), Ed25519KeyPair::generate().unwrap());
        let signature = if honest { owner.sign(&text) } else { thief.sign(&text) };
        let releases = serve(
            HashMap::from([
                (format!("/latest/download/{MANIFEST}"), text),
                (format!("/latest/download/{SIGNATURE}"), signature.as_ref().to_vec()),
                (format!("/download/v{version}/{}", package_name(version)), delivered),
            ]),
            most,
        );
        let key = owner.public_key().as_ref().to_vec();
        Scene { updater: Updater::at(&releases, key, "0.2.0", program).unwrap(), folder }
    }

    #[test]
    fn newer_version_is_fetched_and_takes_the_place() {
        let Scene { updater, .. } = &scene("nova", "0.10.0", true, GOOD);
        let home = updater.program.parent().unwrap();
        fs::write(home.join("LICENSE"), "licença velha").unwrap();
        fs::create_dir_all(home.join("Data/Settings")).unwrap();
        fs::write(home.join("Data/Settings/audio.toml"), "meu").unwrap();
        assert_eq!(updater.fetch().unwrap().as_deref(), Some("0.10.0"));
        assert_eq!(updater.ready().as_deref(), Some("0.10.0"));
        updater.swap().unwrap();
        assert_eq!(fs::read(&updater.program).unwrap(), b"programa novo");
        assert_eq!(fs::read(updater.folder.join(PREVIOUS)).unwrap(), b"programa velho");
        assert_eq!(fs::read_to_string(home.join("LICENSE")).unwrap(), "licença nova");
        assert_eq!(fs::read_to_string(home.join("Data/Settings/audio.toml")).unwrap(), "meu");
        assert!(updater.ready().is_none() && updater.swap().is_err());
    }

    #[test]
    fn download_goes_on_from_where_it_stopped() {
        // Cabem a descrição e a assinatura, mas o programa só vem aos pedaços.
        let program: Vec<u8> = (0..=255).cycle().take(5_000).collect();
        let Scene { updater, .. } = &dropping("pedacos", "0.3.0", true, &program, 700);
        let promised = updater.program.with_file_name("prometido");
        fs::write(&promised, &program).unwrap();
        let manifest = Manifest::describe("0.3.0", &promised, &promised).unwrap();
        fs::create_dir_all(&updater.folder).unwrap();
        let partial = updater.folder.join("partial-teste");
        // Parte já tinha vindo antes de o programa fechar.
        fs::write(&partial, &program[..1_000]).unwrap();
        let promised = manifest.package.unwrap();
        let wanted = ("0.3.0", promised.size);
        updater.download(&Updater::agent(), wanted, &partial).unwrap();
        assert!(promised.matches(&partial));
        // Um servidor sem nada desiste, sem apagar o que já veio.
        let gone = Updater { releases: "http://127.0.0.1:9".into(), ..updater.clone() };
        fs::write(&partial, &program[..1_000]).unwrap();
        assert!(gone.download(&Updater::agent(), wanted, &partial).is_err());
        assert_eq!(fs::metadata(&partial).unwrap().len(), 1_000);
    }

    #[test]
    fn same_or_older_version_is_ignored() {
        for version in ["0.2.0", "0.1.9"] {
            let Scene { updater, .. } = &scene(version, version, true, GOOD);
            assert_eq!(updater.fetch().unwrap(), None);
            assert!(!updater.folder.exists());
        }
    }

    #[test]
    fn forged_or_damaged_releases_are_refused() {
        let Scene { updater, .. } = &scene("ladrao", "0.3.0", false, GOOD);
        assert!(updater.fetch().unwrap_err().to_string().contains("assinatura"));
        for (name, delivered) in [
            ("troca", &b"programa ruim"[..]),
            ("corte", b"programa"),
            ("sobra", b"programa novo e mais"),
        ] {
            let Scene { updater, .. } = &scene(name, "0.3.0", true, delivered);
            assert!(updater.fetch().is_err(), "{name}");
            assert!(updater.ready().is_none() && updater.swap().is_err());
            assert_eq!(fs::read(&updater.program).unwrap(), b"programa velho");
        }
        // Trocado na pasta depois de baixado.
        let Scene { updater, .. } = &scene("pasta", "0.3.0", true, GOOD);
        updater.fetch().unwrap();
        fs::write(updater.folder.join(PACKAGE), b"pacote ruim").unwrap();
        assert!(updater.swap().is_err());
        assert_eq!(fs::read(&updater.program).unwrap(), b"programa velho");
    }

    /// As versões até a 0.3.0 só conhecem estes três campos, e baixam o programa solto.
    #[test]
    fn older_programs_still_understand_the_manifest() {
        #[derive(Deserialize)]
        struct Old {
            version: String,
            size: u64,
            sha256: String,
        }
        let Scene { updater, .. } = &scene("antigas", "0.4.0", true, GOOD);
        let program = updater.program.with_file_name(NEW);
        let package = updater.program.with_file_name("pacote.zip");
        let manifest = Manifest::describe("0.4.0", &program, &package).unwrap();
        let old: Old = serde_json::from_slice(&serde_json::to_vec(&manifest).unwrap()).unwrap();
        assert_eq!((old.version.as_str(), old.size), ("0.4.0", 13));
        assert_eq!(old.sha256, digest(&program).unwrap());
    }

    #[test]
    fn versions_are_numbers_not_letters() {
        let version = |text| Version::parse(text);
        assert!(version("0.10.0") > version("0.9.9") && version("1.0.0") > version("0.99.0"));
        for wrong in ["", "1.0", "1.0.0.0", "1.0.x", "v1.0.0", "1.0.0-beta"] {
            assert_eq!(version(wrong), None, "{wrong}");
        }
        assert_eq!(unhex(KEY).unwrap().len(), 32);
    }

    /// Rodar depois de cada lançamento: é o que os programas já distribuídos vão fazer.
    #[test]
    #[ignore = "baixa o último lançamento do GitHub"]
    fn published_release_is_accepted_by_older_programs() {
        let folder = std::env::temp_dir().join(format!("bandolargo-real-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let program = folder.join(PROGRAM);
        fs::write(&program, b"programa velho").unwrap();
        let updater = Updater::at(RELEASES, unhex(KEY).unwrap(), "0.0.1", program.clone()).unwrap();
        let version = updater.fetch().unwrap().expect("nenhuma versão publicada");
        updater.swap().unwrap();
        println!("versão {version}, {} bytes", fs::metadata(&program).unwrap().len());
        let same = Updater { current: version, ..updater };
        assert_eq!(same.fetch().unwrap(), None);
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    #[ignore = "liga para o GitHub"]
    fn github_answers_through_the_encrypted_connection() {
        let program = std::env::temp_dir().join("nenhum.exe");
        let releases = "https://github.com/cli/cli/releases";
        let updater = Updater::at(releases, unhex(KEY).unwrap(), "0.2.0", program).unwrap();
        // Esse projeto não tem `update.json`: o que importa é chegar lá.
        assert!(updater.fetch().unwrap_err().to_string().contains("404"));
    }
}
