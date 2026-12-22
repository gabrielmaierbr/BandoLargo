use std::time::Duration;

use bandolargo_i18n::Language;

use prototipo_captura::capture::Path;

/// Opções de linha de comando, usadas para medir sem interação.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Options {
    /// `--segundos 10`: captura sozinho, imprime as médias e fecha.
    pub run_for: Option<Duration>,
    /// `--idioma es`: ignora o idioma do sistema.
    pub language: Option<Language>,
    /// `--caminho memoria`: copia pela memória em vez de usar só a placa de vídeo.
    pub path: Path,
}

impl Options {
    pub fn parse(mut args: impl Iterator<Item = String>) -> Result<Self, String> {
        let mut options = Self::default();
        while let Some(name) = args.next() {
            let value = args.next().ok_or_else(|| format!("falta o valor de {name}"))?;
            let invalid = || format!("valor inválido para {name}: {value}");
            match name.as_str() {
                "--segundos" => {
                    let seconds = value.parse().map_err(|_| invalid())?;
                    options.run_for = Some(Duration::from_secs(seconds));
                }
                "--idioma" => {
                    options.language = Some(Language::from_locale(&value).ok_or_else(invalid)?);
                }
                "--caminho" => {
                    options.path = match value.as_str() {
                        "gpu" => Path::Gpu,
                        "memoria" => Path::Memory,
                        _ => return Err(invalid()),
                    };
                }
                _ => return Err(format!("opção desconhecida: {name}")),
            }
        }
        Ok(options)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<Options, String> {
        Options::parse(args.iter().map(ToString::to_string))
    }

    #[test]
    fn reads_options_and_rejects_mistakes() {
        assert_eq!(parse(&[]), Ok(Options::default()));
        let expected = Options {
            run_for: Some(Duration::from_secs(5)),
            language: Some(Language::Spanish),
            path: Path::Memory,
        };
        assert_eq!(
            parse(&["--segundos", "5", "--idioma", "es", "--caminho", "memoria"]),
            Ok(expected)
        );
        assert!(parse(&["--idioma", "fr"]).is_err());
        assert!(parse(&["--caminho", "outro"]).is_err());
        assert!(parse(&["--segundos"]).is_err());
        assert!(parse(&["--outra", "1"]).is_err());
    }
}
