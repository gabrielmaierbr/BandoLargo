//! O pacote de um lançamento: um zip com uma pasta e os arquivos dentro dela.

use std::fs::{self, File};
use std::io;
use std::path::{Component, Path, PathBuf};

use zip::write::SimpleFileOptions;
use zip::{ZipArchive, ZipWriter};

use crate::{MAX_PACKAGE, Result};

/// Junta o programa e os outros arquivos em `package`, todos direto na pasta `folder`.
///
/// # Errors
/// Quando um arquivo não pode ser lido, ou o pacote não pode ser gravado.
pub fn pack(folder: &str, program: &Path, others: &[&Path], package: &Path) -> Result<()> {
    let mut zip = ZipWriter::new(File::create(package)?);
    let options = SimpleFileOptions::default();
    zip.add_directory(format!("{folder}/"), options)?;
    // No Mac o programa é uma pasta.
    if program.is_dir() {
        let name = program.file_name().and_then(|name| name.to_str()).ok_or("pasta sem nome")?;
        add_folder(&mut zip, program, &format!("{folder}/{name}"))?;
    }
    for file in std::iter::once(&program).chain(others).filter(|file| !file.is_dir()) {
        // No Linux só abre o que tiver permissão, e ela vai no pacote.
        let mode = if *file == program { 0o755 } else { 0o644 };
        let options = options.unix_permissions(mode);
        let name = file.file_name().and_then(|name| name.to_str()).ok_or("arquivo sem nome")?;
        zip.start_file(format!("{folder}/{name}"), options)?;
        io::copy(&mut File::open(file)?, &mut zip)?;
    }
    zip.finish()?;
    Ok(())
}

/// Uma pasta com tudo o que há nela. Os programas do Mac ficam em `MacOS`.
fn add_folder(zip: &mut ZipWriter<File>, from: &Path, to: &str) -> Result<()> {
    let mut all = fs::read_dir(from)?.collect::<io::Result<Vec<_>>>()?;
    all.sort_by_key(fs::DirEntry::file_name);
    for entry in all {
        let name = entry.file_name().into_string().map_err(|_| "arquivo com nome estranho")?;
        let (path, to) = (entry.path(), format!("{to}/{name}"));
        if path.is_dir() {
            add_folder(zip, &path, &to)?;
        } else {
            let mode = if from.ends_with("MacOS") { 0o755 } else { 0o644 };
            zip.start_file(to, SimpleFileOptions::default().unix_permissions(mode))?;
            io::copy(&mut File::open(path)?, zip)?;
        }
    }
    Ok(())
}

/// Onde o que se baixa espera a hora de entrar, ao lado do programa.
pub fn folder(brand: &brand::Brand) -> String {
    format!("{}-atualizacao", brand.name)
}

/// Caminho dentro da pasta do programa. `None` para o que sairia dela, ou mexeria nos dados.
fn inside(folder: &str, path: &Path) -> Option<PathBuf> {
    let path = path.strip_prefix(folder).ok()?;
    let is_plain = path.components().all(|part| matches!(part, Component::Normal(_)));
    let first = path.components().next()?.as_os_str();
    let mut kept = ["Data", "dados"].map(str::to_owned).into_iter();
    let is_data = kept.any(|name| first.eq_ignore_ascii_case(name))
        || brand::ALL.iter().any(|brand| first.eq_ignore_ascii_case(self::folder(brand)));
    (is_plain && !is_data).then(|| path.to_owned())
}

/// Tira tudo do pacote para `target` e devolve o que saiu. Um arquivo fora do lugar recusa o
/// pacote inteiro.
pub fn unpack(folder: &str, package: &Path, target: &Path) -> Result<Vec<PathBuf>> {
    let mut zip = ZipArchive::new(File::open(package)?)?;
    let (mut files, mut total) = (Vec::new(), 0);
    for index in 0..zip.len() {
        let mut entry = zip.by_index(index)?;
        if entry.is_dir() {
            continue;
        }
        let name = entry.enclosed_name().and_then(|path| inside(folder, &path));
        let name = name.ok_or("o pacote tem um arquivo fora do lugar")?;
        // O tamanho anunciado pode mentir: conta o que sai de verdade.
        total += entry.size();
        if total > MAX_PACKAGE {
            return Err("o pacote é grande demais".into());
        }
        let path = target.join(&name);
        fs::create_dir_all(path.parent().unwrap_or(target))?;
        let size = entry.size();
        let copied =
            io::copy(&mut io::Read::take(&mut entry, size + 1), &mut File::create(&path)?)?;
        if copied != size {
            return Err("o pacote está estragado".into());
        }
        files.push(name);
    }
    Ok(files)
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::*;

    #[test]
    fn nothing_leaves_the_folder_or_touches_the_data() {
        let home = std::env::temp_dir().join(format!("turma-pacote-{}", std::process::id()));
        let _ = fs::remove_dir_all(&home);
        fs::create_dir_all(&home).unwrap();
        let package = home.join("p.zip");
        let make = |names: &[&str]| {
            let mut zip = ZipWriter::new(File::create(&package).unwrap());
            for name in names {
                zip.start_file(*name, SimpleFileOptions::default()).unwrap();
                zip.write_all(b"x").unwrap();
            }
            zip.finish().unwrap();
        };
        make(&["Nekoyobu/Nekoyobu.exe", "Nekoyobu/licenses/a.txt"]);
        let files = unpack("Nekoyobu", &package, &home.join("bom")).unwrap();
        assert_eq!(files, [Path::new("Nekoyobu.exe"), Path::new("licenses/a.txt")]);
        for wrong in [
            "outro.exe",
            "../fora.txt",
            "Nekoyobu/../fora.txt",
            "Nekoyobu/Data/Settings/audio.toml",
            "Nekoyobu/data/x",
            "Nekoyobu/Dados/servidor.toml",
            "C:/Windows/x.dll",
        ] {
            make(&["Nekoyobu/Nekoyobu.exe", wrong]);
            assert!(unpack("Nekoyobu", &package, &home.join("ruim")).is_err(), "{wrong}");
        }
        assert!(!home.join("fora.txt").exists());
        fs::remove_dir_all(home).unwrap();
    }
}
