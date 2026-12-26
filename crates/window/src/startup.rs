//! Abrir junto com o computador, sem instalar nada: uma linha que o sistema lê quando a pessoa
//! entra na conta dela, e que ela liga e desliga nas preferências.

use std::io;
use std::path::{Path, PathBuf};

/// Pede para abrir só o ícone ao lado do relógio.
pub const HIDDEN: &str = "--escondido";

/// O arquivo que a pessoa abre. No AppImage, ele, e não a pasta temporária de onde ele roda.
fn program() -> Option<PathBuf> {
    let image = std::env::var_os("APPIMAGE").map(PathBuf::from);
    image.or_else(|| std::env::current_exe().ok())
}

/// Falso também quando quem abre sozinho é outra cópia do programa, em outra pasta.
pub fn starts_with_system() -> bool {
    program().is_some_and(|program| {
        let line = line(&program);
        brand::ALL.iter().any(|brand| system::read(brand.name).as_ref() == Some(&line))
    })
}

/// Liga ou desliga.
pub fn start_with_system(on: bool) -> io::Result<()> {
    if on {
        let program = program().ok_or(io::ErrorKind::NotFound)?;
        system::write(NAME, &line(&program))?;
    } else {
        system::remove(NAME)?;
    }
    forget_other();
    Ok(())
}

/// A linha com o outro nome não pode abrir este programa uma segunda vez, nem depois de desligado.
fn forget_other() {
    let ours = program().map(|program| line(&program));
    if ours.is_some() && system::read(brand::OTHER.name) == ours {
        let _ = system::remove(brand::OTHER.name);
    }
}

/// A pasta mudou de lugar: a linha passa a apontar para cá. Se a de lá ainda existe, é outra cópia, e
/// fica como está.
///
/// Vale também para a linha com o outro nome, que passa a ter o de hoje.
pub fn follow_folder() {
    let Some(ours) = program().map(|program| line(&program)) else { return };
    let is_gone = |old: &str| {
        let path = old.strip_prefix('"').and_then(|rest| rest.split_once('"'));
        path.is_some_and(|(path, _)| !Path::new(path).exists())
    };
    if system::read(NAME).is_some_and(|old| is_gone(&old)) {
        let _ = system::write(NAME, &ours);
    }
    let other = system::read(brand::OTHER.name);
    if other.is_some_and(|old| old == ours || is_gone(&old)) {
        let is_done = system::read(NAME).is_some() || system::write(NAME, &ours).is_ok();
        if is_done {
            let _ = system::remove(brand::OTHER.name);
        }
    }
}

const NAME: &str = brand::NOW.name;

fn line(program: &Path) -> String {
    format!("\"{}\" {HIDDEN}", program.display())
}

#[cfg(windows)]
mod system {
    #![allow(unsafe_code)] // Um valor no registro desta conta.

    use std::io;

    use windows::Win32::Foundation::ERROR_FILE_NOT_FOUND;
    use windows::Win32::System::Registry::{
        HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ, RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW,
    };
    use windows::core::{HSTRING, PCWSTR, w};

    /// A lista do que abre com a conta, a mesma que o Gerenciador de Tarefas mostra.
    const LIST: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");

    pub fn read(name: &str) -> Option<String> {
        let mut text = vec![0_u16; 2048];
        let mut size = u32::try_from(size_of_val(&text[..])).ok()?;
        // SAFETY: `size` diz quantos bytes cabem em `text`, e volta com quantos foram escritos.
        let answer = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                LIST,
                &HSTRING::from(name),
                RRF_RT_REG_SZ,
                None,
                Some(text.as_mut_ptr().cast()),
                Some(&raw mut size),
            )
        };
        answer.ok().ok()?;
        let end = text.iter().position(|letter| *letter == 0)?;
        String::from_utf16(&text[..end]).ok()
    }

    pub fn write(name: &str, line: &str) -> io::Result<()> {
        let line: Vec<u16> = line.encode_utf16().chain([0]).collect();
        let size = u32::try_from(size_of_val(&line[..])).map_err(io::Error::other)?;
        let data = Some(line.as_ptr().cast());
        // SAFETY: `size` são os bytes de `line`, que termina em zero e vive durante a chamada.
        let answer = unsafe {
            RegSetKeyValueW(HKEY_CURRENT_USER, LIST, &HSTRING::from(name), REG_SZ.0, data, size)
        };
        answer.ok().map_err(io::Error::other)
    }

    pub fn remove(name: &str) -> io::Result<()> {
        // SAFETY: os textos vivem durante a chamada.
        let answer = unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, LIST, &HSTRING::from(name)) };
        if answer == ERROR_FILE_NOT_FOUND {
            return Ok(());
        }
        answer.ok().map_err(io::Error::other)
    }
}

/// O jeito do Mac: um arquivo que o sistema lê ao entrar na conta.
#[cfg(target_os = "macos")]
mod system {
    use std::path::PathBuf;
    use std::{env, fs, io};

    fn file(name: &str) -> Option<PathBuf> {
        let home = PathBuf::from(env::var_os("HOME")?);
        Some(home.join("Library/LaunchAgents").join(format!("{name}.plist")))
    }

    pub fn read(name: &str) -> Option<String> {
        let text = fs::read_to_string(file(name)?).ok()?;
        let line = text.lines().find_map(|line| line.trim().strip_prefix("<!-- "))?;
        Some(line.strip_suffix(" -->")?.to_owned())
    }

    pub fn write(name: &str, line: &str) -> io::Result<()> {
        let file = file(name).ok_or(io::ErrorKind::NotFound)?;
        if let Some(folder) = file.parent() {
            fs::create_dir_all(folder)?;
        }
        let words = line.strip_prefix('"').and_then(|rest| rest.split_once('"'));
        let (program, words) = words.ok_or(io::ErrorKind::InvalidInput)?;
        // Estes virariam outra instrução dentro do arquivo.
        if line.contains(['<', '>', '&', '\n'])
            || line.contains("--\u{20}")
            || program.contains("--")
        {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let words = std::iter::once(program).chain(words.split_whitespace());
        let words: String = words.map(|it| format!("<string>{it}</string>")).collect();
        let text = format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!-- {line} -->\n<plist version=\"1.0\"><dict>\
             <key>Label</key><string>{name}</string><key>RunAtLoad</key><true/>\
             <key>ProgramArguments</key><array>{words}</array></dict></plist>\n"
        );
        fs::write(file, text)
    }

    pub fn remove(name: &str) -> io::Result<()> {
        match fs::remove_file(file(name).ok_or(io::ErrorKind::NotFound)?) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        }
    }
}

/// O padrão dos ambientes do Linux: um arquivo na pasta `autostart`.
#[cfg(target_os = "linux")]
mod system {
    use std::path::PathBuf;
    use std::{env, fs, io};

    use super::NAME;

    fn file(name: &str) -> Option<PathBuf> {
        let folder = env::var_os("XDG_CONFIG_HOME").map(PathBuf::from);
        let folder = folder.filter(|folder| folder.is_absolute());
        let folder =
            folder.or_else(|| Some(PathBuf::from(env::var_os("HOME")?).join(".config")))?;
        Some(folder.join("autostart").join(format!("{name}.desktop")))
    }

    pub fn read(name: &str) -> Option<String> {
        let text = fs::read_to_string(file(name)?).ok()?;
        let line = text.lines().find_map(|line| line.strip_prefix("Exec="))?;
        Some(line.replace("%%", "%"))
    }

    pub fn write(name: &str, line: &str) -> io::Result<()> {
        let file = file(name).ok_or(io::ErrorKind::NotFound)?;
        if let Some(folder) = file.parent() {
            fs::create_dir_all(folder)?;
        }
        // Uma quebra de linha no caminho viraria outra instrução.
        if line.contains(['\n', '\r', '\\', '`', '$']) {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let line = line.replace('%', "%%");
        let text = format!(
            "[Desktop Entry]\nType=Application\nName={NAME}\nExec={line}\nTerminal=false\n"
        );
        fs::write(file, text)
    }

    pub fn remove(name: &str) -> io::Result<()> {
        match fs::remove_file(file(name).ok_or(io::ErrorKind::NotFound)?) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_line_comes_and_goes() {
        // Outro nome, para não mexer no que a pessoa escolheu.
        let name = format!("Nekoyobu-teste-{}", std::process::id());
        assert_eq!(system::read(&name), None);
        system::remove(&name).unwrap();
        let line = line(Path::new("/pasta com espaço/ção 100%/Nekoyobu"));
        system::write(&name, &line).unwrap();
        assert_eq!(system::read(&name).as_deref(), Some(line.as_str()));
        system::remove(&name).unwrap();
        assert_eq!(system::read(&name), None);
    }
}
