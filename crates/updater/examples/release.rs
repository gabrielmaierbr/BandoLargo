//! Prepara um lançamento. Ver `tools/release.ps1`.
//!
//! ```text
//! release key <chave>                          cria a chave, se ainda não existir
//! release sign <chave> <versão> <pasta> <programa do Windows> <AppImage> <servidor do Windows> \
//!     <outros arquivos>…
//! release docker <pacote> <compose.yml> <outros arquivos>…
//! ```

use std::error::Error;
use std::fs;
use std::path::Path;

use aws_lc_rs::signature::{Ed25519KeyPair, KeyPair};
use bandolargo_updater::{KEY, MANIFEST, Manifest, Release, SIGNATURE, System, hex, pack};

/// O que vai com o servidor, além do programa.
const KIT: &str = "apps/server/docker";

fn main() -> Result<(), Box<dyn Error + Send + Sync>> {
    let words: Vec<String> = std::env::args().skip(1).collect();
    match words.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["key", key] => {
            if !Path::new(key).exists() {
                let pair = Ed25519KeyPair::generate()?;
                fs::write(key, pair.to_pkcs8v1()?.as_ref())?;
            }
            println!("{}", hex(open(key)?.public_key().as_ref()));
        }
        ["docker", package, compose, ref others @ ..] => {
            let others: Vec<_> = others.iter().map(Path::new).collect();
            pack(System::Server.folder(), Path::new(compose), &others, Path::new(package))?;
            println!("{package}");
        }
        ["sign", key, version, folder, windows, linux, server, ref others @ ..] => {
            let pair = open(key)?;
            if hex(pair.public_key().as_ref()) != KEY.trim() {
                return Err("esta não é a chave que os programas já distribuídos aceitam".into());
            }
            let folder = Path::new(folder);
            let others: Vec<_> = others.iter().map(Path::new).collect();
            let build = |system: System,
                         program: &str|
             -> Result<_, Box<dyn Error + Send + Sync>> {
                let (program, package) = (Path::new(program), folder.join(system.package(version)));
                if program.file_name() != Some(system.program().as_ref()) {
                    return Err(format!("o programa precisa se chamar {}", system.program()).into());
                }
                let kit = ["LEIA-ME.txt", "atualizar.bat"].map(|name| Path::new(KIT).join(name));
                let mut others = others.clone();
                if system == System::Server {
                    others.extend(kit.iter().map(std::path::PathBuf::as_path));
                }
                pack(system.folder(), program, &others, &package)?;
                println!("{}", package.display());
                Ok(Release::of(program, &package)?)
            };
            let linux = build(System::Linux, linux)?;
            let (windows, server) =
                (build(System::Windows, windows)?, build(System::Server, server)?);
            let manifest = Manifest::new(version, windows, Some(linux), Some(server));
            let text = serde_json::to_vec_pretty(&manifest)?;
            fs::write(folder.join(SIGNATURE), pair.sign(&text))?;
            fs::write(folder.join(MANIFEST), text)?;
        }
        _ => {
            return Err("uso: release key <chave> | \
                 sign <chave> <versão> <pasta> <programa do Windows> <AppImage> <servidor> <outros>… | \
                 docker <pacote> <compose.yml> <outros>…"
                .into());
        }
    }
    Ok(())
}

fn open(key: &str) -> Result<Ed25519KeyPair, Box<dyn Error + Send + Sync>> {
    Ok(Ed25519KeyPair::from_pkcs8(&fs::read(key)?)?)
}
