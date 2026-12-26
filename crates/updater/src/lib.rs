//! Atualização pelos lançamentos do GitHub.
//!
//! `update.json` traz a versão e o resumo do programa, com a assinatura ao lado. Os dois ficam em um
//! ramo do repositório, para a página dos lançamentos ter só o que a pessoa baixa.
//! Só o dono do projeto tem a chave que assina. Uma conta invadida ou um servidor no caminho não
//! bastam para entregar outro programa no lugar.
//!
//! Windows e Linux têm cada um o seu pacote, no mesmo lançamento e na mesma descrição. No Linux o
//! programa é um AppImage, e é o próprio arquivo dele que é trocado.
//!
//! O pacote é um zip com uma pasta, e nela o programa e as licenças. Ele é baixado para uma pasta ao
//! lado do programa, e o que está dentro entra no lugar do atual ao abrir de novo. As preferências
//! nunca vão no pacote nem são tocadas.
//!
//! O programa pode trocar de nome: procura nos dois endereços que conhece, e a descrição assinada
//! diz com que nome vai o pacote. O arquivo que a pessoa abre continua com o nome que ela deu.

mod package;

use std::cmp::Ordering;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write as _};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use aws_lc_rs::digest::{Context, SHA256};
use aws_lc_rs::signature::{ED25519, UnparsedPublicKey};
use serde::{Deserialize, Serialize};
use ureq::Agent;
use ureq::tls::{RootCerts, TlsConfig};

use brand::Brand;
pub use package::{folder, pack};

/// Onde estão as versões de um dos nomes.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Home {
    /// A descrição da mais nova.
    news: String,
    /// O arquivo com ela. A assinatura tem o mesmo nome, com `.sig`.
    manifest: String,
    /// Os pacotes.
    releases: String,
}

impl Home {
    fn of(repository: &str, manifest: &str) -> Self {
        Self {
            news: format!("https://raw.githubusercontent.com/{repository}/atualizacoes"),
            manifest: manifest.to_owned(),
            releases: format!("https://github.com/{repository}/releases"),
        }
    }

    /// Desde a 0.22.0, só o repositório com o nome novo. As versões antigas chegam a ele pelo endereço de
    /// antes, que o GitHub continua atendendo.
    fn all() -> Vec<Self> {
        vec![Self::of(brand::NEW.repository, brand::NEW.manifest)]
    }

    /// Onde a 0.20.0 e a 0.21.0 procuram.
    #[cfg(test)]
    fn before() -> Vec<Self> {
        let (old, new) = (&brand::OLD, &brand::NEW);
        vec![
            Self::of(old.repository, old.manifest),
            Self::of(old.repository, new.manifest),
            Self::of(new.repository, new.manifest),
        ]
    }
}

/// Para que sistema é um programa.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum System {
    Windows,
    Linux,
    /// O servidor de grupo, no Windows.
    Server,
    /// O mesmo, em um Linux sem Docker. Com Docker, quem atualiza é ele.
    LinuxServer,
    /// Uma pasta `.app`, com o programa dentro. Serve aos dois tipos de Mac.
    Mac,
}

impl System {
    pub const HERE: Self = if cfg!(windows) {
        Self::Windows
    } else if cfg!(target_os = "macos") {
        Self::Mac
    } else {
        Self::Linux
    };

    /// Pasta dentro do pacote.
    pub fn folder(self, brand: &Brand) -> String {
        match self {
            Self::Windows | Self::Linux | Self::Mac => brand.name.to_owned(),
            Self::Server | Self::LinuxServer => format!("{}-Servidor", brand.name),
        }
    }

    /// Nome do programa dentro do pacote. A pessoa pode ter dado outro ao dela.
    pub fn program(self, brand: &Brand) -> String {
        match self {
            Self::Windows => format!("{}.exe", brand.name),
            Self::Linux => format!("{}.AppImage", brand.name),
            Self::Server => format!("{}.exe", brand.server),
            Self::LinuxServer => brand.server.to_owned(),
            Self::Mac => format!("{}.app/Contents/MacOS/{}", brand.name, brand.name),
        }
    }

    /// O que se troca: o próprio programa ou, no Mac, a pasta inteira dele.
    fn swapped(self, brand: &Brand) -> String {
        match self {
            Self::Mac => format!("{}.app", brand.name),
            _ => self.program(brand),
        }
    }

    /// Nome do pacote de uma versão.
    pub fn package(self, brand: &Brand, version: &str) -> String {
        let name = match self {
            Self::Windows | Self::Server => "windows-x64",
            Self::Linux | Self::LinuxServer => "linux-x64",
            Self::Mac => "mac",
        };
        format!("{}-{version}-{name}.zip", self.folder(brand))
    }
}
/// Nomes dos dois arquivos que descrevem a versão mais nova.
/// O que já foi baixado, na pasta ao lado do programa.
const MANIFEST: &str = "update.json";
const SIGNATURE: &str = "update.json.sig";
/// O programa que estava em uso, até o novo abrir.
const PREVIOUS: &str = "previous.exe";
/// O pacote baixado, e o que saiu dele enquanto a troca não termina.
const PACKAGE: &str = "package.zip";
const UNPACKED: &str = "new";
/// Começo do nome do que ainda está sendo baixado.
const PARTIAL: &str = "partial-";
/// Chave pública, em hexadecimal. Os testes da troca com o programa de verdade usam outra, dada ao
/// compilar.
pub const KEY: &str = match option_env!("NEKO_TEST_KEY") {
    Some(key) => key,
    None => include_str!("../release.pub"),
};

const MAX_MANIFEST: u64 = 4 * 1024;
const MAX_PACKAGE: u64 = 200 * 1024 * 1024;
const TIMEOUT: Duration = Duration::from_secs(20);
/// O GitHub às vezes entrega uma conexão muito mais lenta que as outras. Passado este tempo, abre
/// outra e continua de onde parou, então quem tem internet lenta também chega ao fim.
const TURN: Duration = Duration::from_secs(12);
/// Conexões seguidas sem receber nada antes de deixar para depois.
const MAX_EMPTY: u32 = 6;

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
    /// Com que nome vão a pasta, o programa e o pacote. Falta enquanto é o primeiro: assim as
    /// versões até a 0.18.0 e esta leem a mesma descrição.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// A versão mais antiga que sabe instalar esta. As outras passam antes por uma no meio.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    /// O programa, conferido depois de sair do pacote. Fica fora de `package` porque era só isto
    /// que as versões até a 0.3.0 liam. O `.exe` solto delas acompanhou até a 0.6.0.
    #[serde(flatten)]
    pub program: Contents,
    /// Falta nos lançamentos até a 0.3.0.
    #[serde(default)]
    pub package: Option<Contents>,
    /// Falta nos lançamentos até a 0.4.0, que eram só para Windows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub linux: Option<Release>,
    /// O servidor de grupo para Windows, a partir da 0.12.0.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server: Option<Release>,
    /// E para Linux sem Docker, a partir da 0.14.2.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub linux_server: Option<Release>,
    /// E para Mac, a partir da 0.22.0.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mac: Option<Release>,
}

/// O que um sistema baixa: o programa, e o pacote em que ele vai.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Release {
    pub program: Contents,
    pub package: Contents,
}

impl Release {
    /// # Errors
    /// Quando um arquivo não pode ser lido.
    pub fn of(program: &Path, package: &Path) -> io::Result<Self> {
        Ok(Self { program: Contents::of(program)?, package: Contents::of(package)? })
    }
}

impl Manifest {
    /// Descreve um lançamento pronto.
    pub fn new(
        version: &str,
        windows: Release,
        linux: Option<Release>,
        server: Option<Release>,
        linux_server: Option<Release>,
    ) -> Self {
        let (program, package) = (windows.program, Some(windows.package));
        // Só um nome diferente do primeiro precisa ser dito.
        let name = (brand::NOW != brand::OLD).then(|| brand::NOW.name.to_owned());
        let from = None;
        Self {
            version: version.to_owned(),
            name,
            from,
            program,
            package,
            linux,
            server,
            linux_server,
            mac: None,
        }
    }

    /// Esta versão sabe instalá-la.
    fn suits(&self, current: &str) -> bool {
        let from = self.from.as_deref().map(Version::parse);
        from.is_none_or(|from| from.is_some_and(|from| Version::parse(current) >= Some(from)))
    }

    /// `None` para um nome que esta versão não conhece.
    fn brand(&self) -> Option<&'static Brand> {
        let Some(name) = &self.name else { return Some(&brand::OLD) };
        brand::ALL.iter().find(|brand| brand.name == name)
    }

    /// A parte deste sistema.
    fn part(&self, system: System) -> Option<(&Contents, &Contents)> {
        match system {
            System::Windows => Some((&self.program, self.package.as_ref()?)),
            System::Linux => self.linux.as_ref().map(|linux| (&linux.program, &linux.package)),
            System::Server => self.server.as_ref().map(|it| (&it.program, &it.package)),
            System::LinuxServer => self.linux_server.as_ref().map(|it| (&it.program, &it.package)),
            System::Mac => self.mac.as_ref().map(|it| (&it.program, &it.package)),
        }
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

/// A versão mais nova, com o texto e a assinatura como vieram.
type Description = (Manifest, Vec<u8>, Vec<u8>);

/// Onde procurar e guardar atualizações.
#[derive(Debug, Clone)]
pub struct Updater {
    /// O do nome de hoje primeiro.
    homes: Vec<Home>,
    key: Vec<u8>,
    current: String,
    system: System,
    program: PathBuf,
    folder: PathBuf,
    /// A pasta do programa só aceita um administrador.
    is_guarded: bool,
}

impl Updater {
    /// `None` em sistemas e compilações que não se atualizam sozinhos.
    pub fn new(current: &str) -> Option<Self> {
        if cfg!(debug_assertions) && option_env!("NEKO_TEST_RELEASES").is_none() {
            return None;
        }
        let program = match System::HERE {
            System::Windows => std::env::current_exe().ok()?,
            // O arquivo que a pessoa abriu. Sem ele, o programa veio de outro jeito, e quem o
            // instalou é quem atualiza.
            System::Linux => PathBuf::from(std::env::var_os("APPIMAGE")?),
            System::Mac => bundle()?,
            System::Server | System::LinuxServer => return None,
        };
        Self::here(current, System::HERE, program)
    }

    /// Do servidor de grupo, fora do Docker. Quem o atualiza é a pessoa, quando quiser.
    pub fn server(current: &str) -> Option<Self> {
        let system = if cfg!(windows) { System::Server } else { System::LinuxServer };
        Self::here(current, system, std::env::current_exe().ok()?)
    }

    fn here(current: &str, system: System, program: PathBuf) -> Option<Self> {
        // Só para testar a troca com o programa de verdade. A assinatura continua valendo.
        let homes = match option_env!("NEKO_TEST_RELEASES") {
            // O outro endereço só tem versão se a prova puser uma lá.
            Some(releases) => ["", "/outro"]
                .iter()
                .zip(&brand::ALL)
                .map(|(other, brand)| Home {
                    news: format!("{releases}{other}/news"),
                    manifest: brand.manifest.to_owned(),
                    releases: format!("{releases}{other}"),
                })
                .collect(),
            None => Home::all(),
        };
        Self::at(homes, unhex(KEY)?, current, (system, program))
    }

    fn at(
        homes: Vec<Home>,
        key: Vec<u8>,
        current: &str,
        (system, program): (System, PathBuf),
    ) -> Option<Self> {
        // Ao lado do programa: a troca só muda nomes, e isso não atravessa de um disco para outro.
        let folder = program.parent()?.join(package::folder(&brand::NOW));
        let current = current.to_owned();
        Some(Self { homes, key, current, system, program, folder, is_guarded: false })
    }

    /// Instalado para todas as contas, o programa fica onde só um administrador mexe. O que se baixa
    /// espera em `folder`, desta pessoa, e quem troca é [`Self::adopt`], com a permissão do sistema.
    #[must_use]
    pub fn guarded(mut self, folder: PathBuf) -> Self {
        (self.folder, self.is_guarded) = (folder, true);
        self
    }

    pub const fn is_guarded(&self) -> bool {
        self.is_guarded
    }

    /// Onde espera o que foi baixado.
    pub fn waiting(&self) -> &Path {
        &self.folder
    }

    /// Faz a troca com o que outra conta baixou em `from`. Roda como administrador, e por isso não
    /// confia em nada dali: lê tudo para a memória, confere, e só então escreve na pasta do
    /// programa, em que os outros não mexem.
    ///
    /// # Errors
    /// Quando o que está ali não é uma versão nova assinada, ou a pasta não deixa trocar.
    pub fn adopt(&self, from: &Path) -> Result<String> {
        let read = |name: &str, most: u64| -> Result<Vec<u8>> {
            let mut content = Vec::new();
            File::open(from.join(name))?.take(most + 1).read_to_end(&mut content)?;
            if content.len() as u64 > most { Err("grande demais".into()) } else { Ok(content) }
        };
        let (text, signature) = (read(MANIFEST, MAX_MANIFEST)?, read(SIGNATURE, MAX_MANIFEST)?);
        let manifest = self.verify(&text, &signature)?;
        let part = manifest
            .part(self.system)
            .filter(|_| manifest.is_newer_than(&self.current) && manifest.suits(&self.current));
        let (_, promised) = part.ok_or("não é uma versão mais nova")?;
        let package = read(PACKAGE, promised.size)?;
        let sum = aws_lc_rs::digest::digest(&SHA256, &package);
        if hex(sum.as_ref()) != promised.sha256 {
            return Err("o pacote não confere".into());
        }
        let _ = fs::remove_dir_all(&self.folder);
        fs::create_dir_all(&self.folder)?;
        fs::write(self.folder.join(PACKAGE), package)?;
        fs::write(self.folder.join(SIGNATURE), signature)?;
        fs::write(self.folder.join(MANIFEST), text)?;
        self.swap()?;
        for name in [SIGNATURE, PACKAGE] {
            let _ = fs::remove_file(self.folder.join(name));
        }
        let _ = fs::remove_dir_all(self.folder.join(UNPACKED));
        Ok(manifest.version)
    }

    /// O programa trocado, que só some quando a cópia aberta fechar.
    pub fn leftover(&self) -> PathBuf {
        self.folder.join(PREVIOUS)
    }

    /// Abre o programa, com estas opções.
    ///
    /// # Errors
    /// Quando o sistema não deixa.
    pub fn start(&self, words: &[&str]) -> Result<()> {
        open(&self.program, words)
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
            .user_agent(brand::NOW.name)
            .build()
            .into()
    }

    /// Se há uma versão mais nova, e qual é. Não baixa nada.
    ///
    /// # Errors
    /// Quando o GitHub não responde, ou o que ele entrega não confere.
    pub fn check(&self) -> Result<Option<String>> {
        let (manifest, ..) = self.description(&Self::agent())?;
        Ok(manifest.is_newer_than(&self.current).then_some(manifest.version))
    }

    /// A mais nova dos dois endereços. Um deles pode não existir: ainda, ou não mais.
    fn description(&self, agent: &Agent) -> Result<Description> {
        let (mut best, mut failure): (Option<Description>, _) = (None, None);
        for home in &self.homes {
            match self.newest(agent, &home.news, &home.manifest) {
                // Há outra antes dela, que vem no outro arquivo.
                Ok(found) if !found.0.suits(&self.current) => {}
                Ok(found) => {
                    let is_better =
                        best.as_ref().is_none_or(|(old, ..)| found.0.is_newer_than(&old.version));
                    if is_better {
                        best = Some(found);
                    }
                }
                // O primeiro erro é o do nome de hoje, que é o que interessa.
                Err(error) => failure = failure.or(Some(error)),
            }
        }
        if let Some(best) = best {
            return Ok(best);
        }
        // Até a 0.7.0, a descrição ia junto de cada lançamento. Continua valendo como reserva.
        let home = self.homes.first().ok_or("sem endereço")?;
        let place = format!("{}/latest/download", home.releases);
        self.newest(agent, &place, &home.manifest).map_err(|error| failure.unwrap_or(error))
    }

    /// Baixa a versão mais nova e a deixa pronta. Devolve qual é, se houver. `progress` recebe
    /// quantos bytes já vieram, e de quantos.
    ///
    /// # Errors
    /// Quando o GitHub não responde, ou o que ele entrega não confere.
    pub fn fetch(&self, progress: &dyn Fn(u64, u64)) -> Result<Option<String>> {
        let agent = Self::agent();
        let (manifest, text, signature) = self.description(&agent)?;
        if !manifest.is_newer_than(&self.current) {
            return Ok(None);
        }
        let (_, package) =
            manifest.part(self.system).ok_or("este lançamento não tem pacote para este sistema")?;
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
        let brand = manifest.brand().ok_or("um nome que esta versão não conhece")?;
        let name = self.system.package(brand, &manifest.version);
        let name = format!("download/v{}/{name}", manifest.version);
        self.download(&agent, (&name, package.size), &partial, progress)?;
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

    /// A descrição da versão mais nova que está em `place`, conferida, com o texto e a assinatura.
    fn newest(&self, agent: &Agent, place: &str, manifest: &str) -> Result<Description> {
        let small = |name: &str| -> Result<Vec<u8>> {
            let mut answer = agent.get(format!("{place}/{name}")).call()?;
            Ok(answer.body_mut().with_config().limit(MAX_MANIFEST).read_to_vec()?)
        };
        let (text, signature) = (small(manifest)?, small(&format!("{manifest}.sig"))?);
        Ok((self.verify(&text, &signature)?, text, signature))
    }

    /// Completa `partial`, em quantas conexões for preciso. Fechar o programa não perde nada.
    fn download(
        &self,
        agent: &Agent,
        (name, size): (&str, u64),
        partial: &Path,
        progress: &dyn Fn(u64, u64),
    ) -> Result<()> {
        // Em qualquer dos dois: se um não tem o pacote, a tentativa seguinte é no outro.
        let mut places = self.homes.iter().map(|home| format!("{}/{name}", home.releases)).cycle();
        let mut address = places.next().ok_or("sem endereço")?;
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
                    let mut block = vec![0; 64 * 1024];
                    let mut here = file.metadata()?.len();
                    let end = loop {
                        match body.read(&mut block) {
                            Ok(0) => break Ok(()),
                            Ok(len) => file.write_all(&block[..len])?,
                            Err(error) => break Err(error),
                        }
                        here = file.metadata().map_or(here, |about| about.len());
                        progress(here.min(size), size);
                    };
                    if let Err(error) = end {
                        failure = Some(error.into());
                    }
                }
                Err(error) => failure = Some(error.into()),
            }
            if file.metadata()?.len() > have {
                empty = 0;
            } else {
                empty += 1;
                address = places.next().unwrap_or(address);
            }
        }
    }

    fn verify(&self, text: &[u8], signature: &[u8]) -> Result<Manifest> {
        UnparsedPublicKey::new(&ED25519, &self.key)
            .verify(text, signature)
            .map_err(|_| "a assinatura da atualização não confere")?;
        let manifest: Manifest = serde_json::from_slice(text)?;
        let is_known = Version::parse(&manifest.version).is_some() && manifest.brand().is_some();
        let makes_sense = {
            let others =
                manifest.linux.iter().chain(&manifest.server).chain(&manifest.linux_server);
            let others = others.chain(&manifest.mac);
            let others = others.flat_map(|it| [&it.program, &it.package]);
            let mut all = [&manifest.program].into_iter().chain(&manifest.package).chain(others);
            all.all(Contents::makes_sense)
        };
        if !(is_known && makes_sense) {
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
            && manifest.part(self.system)?.1.matches(&self.folder.join(PACKAGE));
        is_good.then_some(manifest)
    }

    /// Põe a versão baixada no lugar desta e a abre, com estas opções. Quem chama deve fechar em
    /// seguida.
    ///
    /// # Errors
    /// Quando não há versão pronta ou a pasta não deixa trocar. Nesse caso tudo fica como estava.
    pub fn install(&self, words: &[&str]) -> Result<()> {
        self.swap()?;
        open(&self.program, words)
    }

    /// Troca o arquivo do programa, sem abrir o novo.
    ///
    /// # Errors
    /// Quando não há versão pronta ou a pasta não deixa trocar. Nesse caso tudo fica como estava.
    pub fn swap(&self) -> Result<()> {
        if self.is_guarded {
            return Err("só um administrador troca este programa".into());
        }
        let manifest = self.downloaded().ok_or("nenhuma versão nova pronta")?;
        let (unpacked, previous) = (self.folder.join(UNPACKED), self.folder.join(PREVIOUS));
        let _ = fs::remove_dir_all(&unpacked);
        let brand = manifest.brand().ok_or("um nome que esta versão não conhece")?;
        let folder = self.system.folder(brand);
        let others = package::unpack(&folder, &self.folder.join(PACKAGE), &unpacked)?;
        let name = self.system.program(brand);
        let program = unpacked.join(&name);
        let is_right = manifest.part(self.system).is_some_and(|(it, _)| it.matches(&program));
        if !is_right {
            return Err("o programa dentro do pacote não confere".into());
        }
        allow_running(&program)?;
        discard(&previous);
        let program = unpacked.join(self.system.swapped(brand));
        // O Windows não deixa apagar um programa aberto, mas deixa mudar o nome dele.
        fs::rename(&self.program, &previous)?;
        if let Err(error) = fs::rename(&program, &self.program) {
            fs::rename(&previous, &self.program)?;
            return Err(error.into());
        }
        // As licenças acompanham o programa. Sem elas ele funciona, então uma falha não desfaz nada.
        let home = self.program.parent().unwrap_or(&self.folder);
        let swapped = self.system.swapped(brand);
        for name in others.iter().filter(|other| !other.starts_with(&swapped)) {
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
        clean_up(self.folder.clone());
        // Onde ficava até a 0.12.3.
        if let Some(data) = self.program.parent().map(|home| home.join("Data")) {
            clean_up(data.join("Update"));
        }
        // E com o outro nome, se a troca de nome foi agora.
        if let Some(home) = self.program.parent() {
            clean_up(home.join(package::folder(&brand::OTHER)));
        }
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

/// A pasta `.app` em que este programa está. `None` fora de uma, como ao desenvolver.
pub fn bundle() -> Option<PathBuf> {
    let program = std::env::current_exe().ok()?;
    let folder = program.ancestors().find(|it| it.extension().is_some_and(|it| it == "app"));
    folder.map(Path::to_owned)
}

/// Um arquivo, ou uma pasta inteira. O que está em uso fica para depois.
fn discard(path: &Path) {
    let _ = if path.is_dir() { fs::remove_dir_all(path) } else { fs::remove_file(path) };
}

fn open(program: &Path, words: &[&str]) -> Result<()> {
    let is_bundle = program.extension().is_some_and(|it| it == "app");
    let mut program = if is_bundle {
        // `-n`: a que está fechando ainda conta como aberta.
        let mut open = std::process::Command::new("open");
        open.arg("-n").arg(program).arg("--args");
        open
    } else {
        std::process::Command::new(program)
    };
    // São do AppImage que está fechando. O novo descobre as dele.
    for name in ["APPIMAGE", "APPDIR", "ARGV0", "OWD"] {
        program.env_remove(name);
    }
    program.args(words).spawn()?;
    Ok(())
}

/// Abre outra vez este programa.
///
/// # Errors
/// Quando o sistema não deixa.
pub fn launch(words: &[&str]) -> Result<()> {
    let image = std::env::var_os("APPIMAGE").map(PathBuf::from).or_else(bundle);
    open(&image.map_or_else(std::env::current_exe, Ok)?, words)
}

fn clean_up(folder: PathBuf) {
    let previous = folder.join(PREVIOUS);
    if !previous.exists() {
        return;
    }
    thread::spawn(move || {
        for _ in 0..30 {
            thread::sleep(Duration::from_secs(1));
            discard(&previous);
            if !previous.exists() {
                for name in [SIGNATURE, PACKAGE] {
                    let _ = fs::remove_file(folder.join(name));
                }
                let _ = fs::remove_dir_all(folder.join(UNPACKED));
                // Só some se estiver vazia.
                if fs::remove_dir(&folder).is_ok()
                    && let Some(data) = folder.parent().filter(|it| it.ends_with("Data"))
                {
                    let _ = fs::remove_dir(data);
                }
                return;
            }
        }
    });
}

/// No Linux um arquivo só abre como programa se tiver permissão.
#[cfg(unix)]
fn allow_running(program: &Path) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(program, fs::Permissions::from_mode(0o755))
}

#[cfg(not(unix))]
#[allow(clippy::unnecessary_wraps)]
const fn allow_running(_: &Path) -> io::Result<()> {
    Ok(())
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

    /// Monta um pacote com este programa e uma licença.
    fn package(folder: &Path, system: System, program: &[u8]) -> (PathBuf, PathBuf) {
        let source = folder.join("novo");
        fs::create_dir_all(&source).unwrap();
        let new = source.join(system.program(&brand::NOW));
        fs::write(&new, program).unwrap();
        fs::write(source.join("LICENSE"), "licença nova").unwrap();
        let package = folder.join(system.package(&brand::NOW, "novo"));
        pack(&system.folder(&brand::NOW), &new, &[&source.join("LICENSE")], &package).unwrap();
        (new, package)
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

    /// Programa 0.2.0 instalado, para Windows. O lançamento diz ser `version`, assinado com a chave certa ou
    /// não, e entrega `delivered` no lugar de `promised`.
    fn scene(name: &str, version: &str, honest: bool, delivered: &[u8]) -> Scene {
        dropping(name, version, (honest, System::Windows), delivered, usize::MAX)
    }

    /// O mesmo, com conexões que caem depois de `most` bytes.
    fn dropping(
        name: &str,
        version: &str,
        (honest, system): (bool, System),
        delivered: &[u8],
        most: usize,
    ) -> Scene {
        let folder =
            std::env::temp_dir().join(format!("nekoyobu-atualiza-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        let program = folder.join(system.program(&brand::NOW));
        fs::write(&program, b"programa velho").unwrap();
        let build = |system, program| {
            let (program, package) = package(&folder, system, program);
            (Release::of(&program, &package).unwrap(), package)
        };
        // Cada sistema recebe o seu.
        let (windows, for_windows) = build(System::Windows, b"programa novo");
        let (linux, for_linux) = build(System::Linux, b"appimage novo");
        let promised = if system == System::Windows { for_windows } else { for_linux };
        let manifest = Manifest::new(version, windows, Some(linux), None, None);
        let delivered =
            if delivered == GOOD { fs::read(&promised).unwrap() } else { delivered.to_vec() };
        let text = serde_json::to_vec(&manifest).unwrap();
        let (owner, thief) =
            (Ed25519KeyPair::generate().unwrap(), Ed25519KeyPair::generate().unwrap());
        let signature = if honest { owner.sign(&text) } else { thief.sign(&text) };
        let releases = serve(
            HashMap::from([
                (format!("/news/{MANIFEST}"), text.clone()),
                (format!("/news/{SIGNATURE}"), signature.as_ref().to_vec()),
                (format!("/latest/download/{MANIFEST}"), text),
                (format!("/latest/download/{SIGNATURE}"), signature.as_ref().to_vec()),
                (
                    format!("/download/v{version}/{}", system.package(&brand::NOW, version)),
                    delivered,
                ),
            ]),
            most,
        );
        let key = owner.public_key().as_ref().to_vec();
        let news =
            format!("{releases}{}", if name.starts_with("reserva") { "/nada" } else { "/news" });
        let updater = Updater::at(
            vec![Home { news, manifest: MANIFEST.into(), releases }],
            key,
            "0.2.0",
            (system, program),
        )
        .unwrap();
        Scene { updater, folder }
    }

    #[test]
    fn newer_version_is_fetched_and_takes_the_place() {
        let Scene { updater, .. } = &scene("nova", "0.10.0", true, GOOD);
        let home = updater.program.parent().unwrap();
        fs::write(home.join("LICENSE"), "licença velha").unwrap();
        fs::create_dir_all(home.join("Data/Settings")).unwrap();
        fs::write(home.join("Data/Settings/audio.toml"), "meu").unwrap();
        // Procurar não baixa nada.
        assert_eq!(updater.check().unwrap().as_deref(), Some("0.10.0"));
        assert!(updater.ready().is_none() && !updater.folder.exists());
        assert_eq!(updater.fetch(&|_, _| ()).unwrap().as_deref(), Some("0.10.0"));
        assert_eq!(updater.ready().as_deref(), Some("0.10.0"));
        updater.swap().unwrap();
        assert_eq!(fs::read(&updater.program).unwrap(), b"programa novo");
        assert_eq!(fs::read(updater.folder.join(PREVIOUS)).unwrap(), b"programa velho");
        assert_eq!(fs::read_to_string(home.join("LICENSE")).unwrap(), "licença nova");
        assert_eq!(fs::read_to_string(home.join("Data/Settings/audio.toml")).unwrap(), "meu");
        assert!(updater.ready().is_none() && updater.swap().is_err());
    }

    /// A pessoa pode ter dado outro nome ao AppImage: é aquele arquivo que é trocado.
    #[test]
    fn appimage_is_replaced_where_it_is() {
        let Scene { updater, .. } =
            &dropping("appimage", "0.5.0", (true, System::Linux), GOOD, usize::MAX);
        let mine = updater.program.with_file_name("Meu Turma.AppImage");
        fs::rename(&updater.program, &mine).unwrap();
        let updater = Updater { program: mine, ..updater.clone() };
        assert_eq!(updater.fetch(&|_, _| ()).unwrap().as_deref(), Some("0.5.0"));
        updater.swap().unwrap();
        assert_eq!(fs::read(&updater.program).unwrap(), b"appimage novo");
        assert!(!updater.program.with_file_name("Nekoyobu.AppImage").exists());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&updater.program).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o755);
        }
    }

    /// O programa troca de nome: a versão nova está no outro endereço, em um pacote com o outro nome.
    /// O arquivo que a pessoa abre continua o mesmo, e nada do que é dela se mexe.
    #[test]
    fn a_new_name_arrives_like_any_other_version() {
        let folder = std::env::temp_dir().join(format!("troca-de-nome-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        let owner = Ed25519KeyPair::generate().unwrap();
        for (from, to) in [(brand::OLD, brand::NEW), (brand::NEW, brand::OLD)] {
            for system in [System::Windows, System::Linux, System::Server, System::LinuxServer] {
                let place = folder.join(format!("{}-{system:?}", to.name));
                fs::create_dir_all(place.join("Data/Settings")).unwrap();
                fs::write(place.join("Data/Settings/identity.toml"), "eu").unwrap();
                let mine = place.join(system.program(&from));
                fs::write(&mine, "programa velho").unwrap();
                let source = place.join("fora");
                fs::create_dir_all(&source).unwrap();
                let (program, package) =
                    (source.join(system.program(&to)), source.join("pacote.zip"));
                fs::write(&program, "programa com outro nome").unwrap();
                pack(&system.folder(&to), &program, &[], &package).unwrap();
                let release = || Release::of(&program, &package).unwrap();
                let some = Some(release());
                let manifest = Manifest {
                    name: Some(to.name.to_owned()),
                    ..Manifest::new("0.6.0", release(), some.clone(), some.clone(), some)
                };
                let text = serde_json::to_vec(&manifest).unwrap();
                let signature = owner.sign(&text).as_ref().to_vec();
                // No endereço de sempre, só o que já se tem. No outro, a versão nova.
                let old = Manifest { version: "0.2.0".into(), name: None, ..manifest.clone() };
                let old = serde_json::to_vec(&old).unwrap();
                let old_signature = owner.sign(&old).as_ref().to_vec();
                let zip = fs::read(&package).unwrap();
                let at = serve(
                    HashMap::from([
                        (format!("/um/news/{}", from.manifest), old),
                        (format!("/um/news/{}.sig", from.manifest), old_signature),
                        (format!("/dois/news/{}", to.manifest), text),
                        (format!("/dois/news/{}.sig", to.manifest), signature),
                        (format!("/dois/download/v0.6.0/{}", system.package(&to, "0.6.0")), zip),
                    ]),
                    usize::MAX,
                );
                let homes = [("um", from), ("dois", to)].map(|(it, brand)| Home {
                    news: format!("{at}/{it}/news"),
                    manifest: brand.manifest.to_owned(),
                    releases: format!("{at}/{it}"),
                });
                let key = owner.public_key().as_ref().to_vec();
                let updater =
                    Updater::at(homes.to_vec(), key, "0.2.0", (system, mine.clone())).unwrap();
                assert_eq!(updater.check().unwrap().as_deref(), Some("0.6.0"));
                assert_eq!(updater.fetch(&|_, _| ()).unwrap().as_deref(), Some("0.6.0"));
                updater.swap().unwrap();
                assert_eq!(fs::read_to_string(&mine).unwrap(), "programa com outro nome");
                let kept = fs::read_to_string(place.join("Data/Settings/identity.toml"));
                assert_eq!(kept.unwrap(), "eu");
            }
        }
        // Um terceiro nome, que esta versão não conhece, não instala nada.
        let strange = br#"{"version":"9.0.0","name":"Outro","size":1,"sha256":"00"}"#;
        let strange: Manifest = serde_json::from_slice(strange).unwrap();
        assert!(strange.brand().is_none());
        // Enquanto o nome é o primeiro, a descrição é a mesma de sempre.
        let contents = Contents { size: 1, sha256: "00".into() };
        let release = Release { program: contents.clone(), package: contents };
        let text = serde_json::to_string(&Manifest::new("1.0.0", release, None, None, None));
        assert_eq!(text.unwrap().contains("name"), brand::NOW != brand::OLD);
        fs::remove_dir_all(folder).unwrap();
    }

    /// Até a 0.19.0, só se chega à 0.20.0. Dela em diante, à primeira com o nome novo, que ainda está
    /// no repositório de sempre. O que pede uma versão no meio não aparece para quem não a tem.
    #[test]
    fn the_new_name_is_only_for_who_knows_the_way() {
        let homes = Home::before();
        assert_eq!(Home::all(), homes[2..]);
        let place = |home: &Home| format!("{}/{}", home.news, home.manifest);
        let (old, new) = (brand::OLD.repository, brand::NEW.repository);
        let raw = "https://raw.githubusercontent.com";
        let expected = [
            format!("{raw}/{old}/atualizacoes/update.json"),
            format!("{raw}/{old}/atualizacoes/neko.json"),
            format!("{raw}/{new}/atualizacoes/neko.json"),
        ];
        assert_eq!(homes.iter().map(place).collect::<Vec<_>>(), expected);
        // Onde a 0.19.0 procura o nome novo: esse arquivo não pode existir nunca.
        assert_ne!(brand::NEW.manifest, "nekoyobu.json");

        let owner = Ed25519KeyPair::generate().unwrap();
        let contents = Contents { size: 1, sha256: "00".repeat(32) };
        let release = || Release { program: contents.clone(), package: contents.clone() };
        let version = |version: &str, from: Option<&str>| Manifest {
            from: from.map(str::to_owned),
            ..Manifest::new(version, release(), None, None, None)
        };
        let mut files = HashMap::new();
        for (name, manifest) in [
            ("update.json", version("0.20.0", None)),
            ("neko.json", version("0.21.0", Some("0.20.0"))),
        ] {
            let text = serde_json::to_vec(&manifest).unwrap();
            files.insert(format!("/news/{name}.sig"), owner.sign(&text).as_ref().to_vec());
            files.insert(format!("/news/{name}"), text);
        }
        let at = serve(files, usize::MAX);
        let homes = ["update.json", "neko.json", "nada.json"].map(|name| Home {
            news: format!("{at}/news"),
            manifest: name.to_owned(),
            releases: at.clone(),
        });
        let key = owner.public_key().as_ref().to_vec();
        for (current, found) in [
            ("0.18.0", Some("0.20.0")),
            ("0.19.0", Some("0.20.0")),
            ("0.20.0", Some("0.21.0")),
            ("0.21.0", None),
        ] {
            let mine = (System::Windows, std::env::temp_dir().join("Nekoyobu.exe"));
            let updater = Updater::at(homes.to_vec(), key.clone(), current, mine).unwrap();
            assert_eq!(updater.check().unwrap().as_deref(), found, "{current}");
        }
    }

    /// Para todas as contas: quem baixa não troca, e quem troca confere tudo de novo.
    #[test]
    fn a_shared_program_only_changes_through_who_may() {
        let Scene { updater: high, folder, .. } = &scene("todos", "0.3.0", true, GOOD);
        let mine = folder.join("minha conta");
        let low = high.clone().guarded(mine.clone());
        assert_eq!(low.fetch(&|_, _| ()).unwrap().as_deref(), Some("0.3.0"));
        assert!(low.ready().is_some() && low.swap().is_err() && low.waiting() == mine);
        assert!(!high.folder.exists() && fs::read(&high.program).unwrap() == b"programa velho");
        // Trocado por outro programa enquanto esperava a permissão.
        let package = fs::read(mine.join(PACKAGE)).unwrap();
        for wrong in [&b"outro"[..], &[&package[..], b"!"].concat()] {
            fs::write(mine.join(PACKAGE), wrong).unwrap();
            assert!(high.adopt(&mine).is_err() && !high.folder.exists());
        }
        fs::write(mine.join(PACKAGE), &package).unwrap();
        // Uma versão que não é mais nova não volta no tempo.
        let newer = Updater { current: "0.3.0".into(), ..high.clone() };
        assert!(newer.adopt(&mine).is_err());
        assert_eq!(high.adopt(&mine).unwrap(), "0.3.0");
        assert_ne!(fs::read(&high.program).unwrap(), b"programa velho");
        assert!(high.leftover().exists() && !high.folder.join(PACKAGE).exists());
    }

    /// Um lançamento sem a parte deste sistema não troca nada.
    #[test]
    fn release_without_this_system_is_left_alone() {
        let Scene { updater, .. } = &scene("falta", "0.5.0", true, GOOD);
        let text = br#"{"version":"0.5.0","size":1,"sha256":"00"}"#;
        let manifest: Manifest = serde_json::from_slice(text).unwrap();
        assert!(manifest.part(System::Linux).is_none() && manifest.part(System::Windows).is_none());
        assert_eq!(fs::read(&updater.program).unwrap(), b"programa velho");
    }

    #[test]
    fn download_goes_on_from_where_it_stopped() {
        // Cabem a descrição e a assinatura, mas o programa só vem aos pedaços.
        let program: Vec<u8> = (0..=255).cycle().take(5_000).collect();
        let Scene { updater, .. } =
            &dropping("pedacos", "0.3.0", (true, System::Windows), &program, 700);
        let promised = updater.program.with_file_name("prometido");
        fs::write(&promised, &program).unwrap();
        let promised = Contents::of(&promised).unwrap();
        fs::create_dir_all(&updater.folder).unwrap();
        let partial = updater.folder.join("partial-teste");
        // Parte já tinha vindo antes de o programa fechar.
        fs::write(&partial, &program[..1_000]).unwrap();
        let name = format!("download/v0.3.0/{}", System::Windows.package(&brand::NOW, "0.3.0"));
        let wanted = (&*name, promised.size);
        let seen = std::cell::RefCell::new(Vec::new());
        let progress = |here, all| seen.borrow_mut().push((here, all));
        updater.download(&Updater::agent(), wanted, &partial, &progress).unwrap();
        let seen = seen.into_inner();
        assert!(seen.is_sorted() && seen.len() > 3 && seen.last() == Some(&(5_000, 5_000)));
        assert!(promised.matches(&partial));
        // Um servidor sem nada desiste, sem apagar o que já veio.
        let nowhere = Home {
            news: String::new(),
            manifest: String::new(),
            releases: "http://127.0.0.1:9".into(),
        };
        let gone = Updater { homes: vec![nowhere], ..updater.clone() };
        fs::write(&partial, &program[..1_000]).unwrap();
        assert!(gone.download(&Updater::agent(), wanted, &partial, &|_, _| ()).is_err());
        assert_eq!(fs::metadata(&partial).unwrap().len(), 1_000);
    }

    /// Sem o ramo com a descrição, vale a que estiver no lançamento.
    #[test]
    fn release_page_is_the_second_place_to_look() {
        let Scene { updater, .. } = &scene("reserva", "0.3.0", true, GOOD);
        assert_eq!(updater.fetch(&|_, _| ()).unwrap().as_deref(), Some("0.3.0"));
    }

    #[test]
    fn same_or_older_version_is_ignored() {
        for version in ["0.2.0", "0.1.9"] {
            let Scene { updater, .. } = &scene(version, version, true, GOOD);
            assert_eq!(updater.check().unwrap(), None);
            assert_eq!(updater.fetch(&|_, _| ()).unwrap(), None);
            assert!(!updater.folder.exists());
        }
    }

    #[test]
    fn forged_or_damaged_releases_are_refused() {
        let Scene { updater, .. } = &scene("ladrao", "0.3.0", false, GOOD);
        assert!(updater.fetch(&|_, _| ()).unwrap_err().to_string().contains("assinatura"));
        for (name, delivered) in [
            ("troca", &b"programa ruim"[..]),
            ("corte", b"programa"),
            ("sobra", b"programa novo e mais"),
        ] {
            let Scene { updater, .. } = &scene(name, "0.3.0", true, delivered);
            assert!(updater.fetch(&|_, _| ()).is_err(), "{name}");
            assert!(updater.ready().is_none() && updater.swap().is_err());
            assert_eq!(fs::read(&updater.program).unwrap(), b"programa velho");
        }
        // Trocado na pasta depois de baixado.
        let Scene { updater, .. } = &scene("pasta", "0.3.0", true, GOOD);
        updater.fetch(&|_, _| ()).unwrap();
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
        let (program, package) =
            package(updater.program.parent().unwrap(), System::Windows, b"novo");
        let release = Release::of(&program, &package).unwrap();
        let manifest =
            Manifest::new("0.4.0", release.clone(), Some(release.clone()), Some(release), None);
        let old: Old = serde_json::from_slice(&serde_json::to_vec(&manifest).unwrap()).unwrap();
        assert_eq!((old.version.as_str(), old.size), ("0.4.0", 4));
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
        let folder = std::env::temp_dir().join(format!("nekoyobu-real-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        for system in [System::Windows, System::Linux] {
            let program = folder.join(system.program(&brand::NOW));
            fs::write(&program, b"programa velho").unwrap();
            let key = unhex(KEY).unwrap();
            let places = Home::before();
            let mut updater = Updater::at(places, key, "0.0.1", (system, program.clone())).unwrap();
            let mut way = Vec::new();
            // Uma versão no meio do caminho leva à seguinte.
            while let Some(version) = updater.fetch(&|_, _| ()).unwrap() {
                updater.swap().unwrap();
                let size = fs::metadata(&program).unwrap().len();
                println!("{system:?}: versão {version}, {size} bytes");
                way.push(version.clone());
                updater.current = version;
            }
            assert_eq!(way.first().map(String::as_str), Some("0.20.0"), "{way:?}");
            assert!(way.len() == 2, "{way:?}");
        }
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    #[ignore = "liga para o GitHub"]
    fn github_answers_through_the_encrypted_connection() {
        let program = std::env::temp_dir().join("nenhum.exe");
        let releases = "https://github.com/cli/cli/releases";
        let updater = Updater::at(
            vec![Home {
                news: format!("{releases}/nada"),
                manifest: MANIFEST.into(),
                releases: releases.to_owned(),
            }],
            unhex(KEY).unwrap(),
            "0.2.0",
            (System::Windows, program),
        )
        .unwrap();
        // Esse projeto não tem `update.json`: o que importa é chegar lá.
        assert!(updater.fetch(&|_, _| ()).unwrap_err().to_string().contains("404"));
    }
}
