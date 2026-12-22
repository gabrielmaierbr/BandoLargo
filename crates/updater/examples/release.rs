//! Prepara um lançamento. Ver `tools/release.ps1`.
//!
//! ```text
//! release key <chave>                          cria a chave, se ainda não existir
//! release sign <chave> <versão> <programa> <pasta>
//! ```

use std::error::Error;
use std::fs;
use std::path::Path;

use aws_lc_rs::signature::{Ed25519KeyPair, KeyPair};
use bandolargo_updater::{MANIFEST, Manifest, PROGRAM, SIGNATURE, hex};

fn main() -> Result<(), Box<dyn Error>> {
    let words: Vec<String> = std::env::args().skip(1).collect();
    match words.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["key", key] => {
            if !Path::new(key).exists() {
                let pair = Ed25519KeyPair::generate()?;
                fs::write(key, pair.to_pkcs8v1()?.as_ref())?;
            }
            println!("{}", hex(open(key)?.public_key().as_ref()));
        }
        ["sign", key, version, program, folder] => {
            let pair = open(key)?;
            let expected = include_str!("../release.pub").trim();
            if hex(pair.public_key().as_ref()) != expected {
                return Err("esta não é a chave que os programas já distribuídos aceitam".into());
            }
            let folder = Path::new(folder);
            let manifest = Manifest::describe(version, Path::new(program))?;
            let text = serde_json::to_vec_pretty(&manifest)?;
            fs::copy(program, folder.join(PROGRAM))?;
            fs::write(folder.join(SIGNATURE), pair.sign(&text))?;
            fs::write(folder.join(MANIFEST), text)?;
            println!("{} {}", manifest.version, manifest.sha256);
        }
        _ => {
            return Err(
                "uso: release key <chave> | sign <chave> <versão> <programa> <pasta>".into()
            );
        }
    }
    Ok(())
}

fn open(key: &str) -> Result<Ed25519KeyPair, Box<dyn Error>> {
    Ok(Ed25519KeyPair::from_pkcs8(&fs::read(key)?)?)
}
