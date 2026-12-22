//! Prepara um lançamento. Ver `tools/release.ps1`.
//!
//! ```text
//! release key <chave>                          cria a chave, se ainda não existir
//! release sign <chave> <versão> <pasta> <programa> <outros arquivos>…
//! ```

use std::error::Error;
use std::fs;
use std::path::Path;

use aws_lc_rs::signature::{Ed25519KeyPair, KeyPair};
use bandolargo_updater::{MANIFEST, Manifest, PROGRAM, SIGNATURE, hex, pack, package_name};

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
        ["sign", key, version, folder, program, ref others @ ..] => {
            let pair = open(key)?;
            let expected = include_str!("../release.pub").trim();
            if hex(pair.public_key().as_ref()) != expected {
                return Err("esta não é a chave que os programas já distribuídos aceitam".into());
            }
            let folder = Path::new(folder);
            let package = folder.join(package_name(version));
            let files: Vec<_> = std::iter::once(program).chain(others.iter().copied()).collect();
            let files: Vec<_> = files.into_iter().map(Path::new).collect();
            pack(&files, &package)?;
            let manifest = Manifest::describe(version, Path::new(program), &package)?;
            let text = serde_json::to_vec_pretty(&manifest)?;
            // Solto, só para quem ainda está na 0.3.0 ou antes: elas não conhecem o pacote.
            fs::copy(program, folder.join(PROGRAM))?;
            fs::write(folder.join(SIGNATURE), pair.sign(&text))?;
            fs::write(folder.join(MANIFEST), text)?;
            println!("{}", package.display());
        }
        _ => {
            return Err(
                "uso: release key <chave> | sign <chave> <versão> <pasta> <programa> <outros>…"
                    .into(),
            );
        }
    }
    Ok(())
}

fn open(key: &str) -> Result<Ed25519KeyPair, Box<dyn Error + Send + Sync>> {
    Ok(Ed25519KeyPair::from_pkcs8(&fs::read(key)?)?)
}
