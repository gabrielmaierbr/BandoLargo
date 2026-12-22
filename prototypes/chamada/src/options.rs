use std::path::PathBuf;
use std::time::Duration;

use bandolargo_i18n::Language;

/// Opções de linha de comando, para testar sem clicar.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Options {
    /// `--idioma es`
    pub language: Option<Language>,
    /// `--criar convite.txt`: cria a chamada e grava o convite no arquivo.
    pub host: Option<PathBuf>,
    /// `--entrar convite`
    pub join: Option<String>,
    /// `--compartilhar sim`: envia a tela ao conectar.
    pub share: bool,
    /// `--volume 30`: de 0 a 100.
    pub volume: Option<u8>,
    /// `--segundos 10`: mede a partir da conexão, mostra o resumo e fecha.
    /// Com `--medir-jogo`, é a duração de cada trecho.
    pub run_for: Option<Duration>,
    /// `--formato h264`: finge que só este formato existe aqui.
    pub only_h264: bool,
    /// `--ponte sim`: codifica como se fosse em outra placa.
    pub other_card: bool,
    /// `--medir sim`: compara ajustes do codificador, grava o resultado e fecha.
    pub measure: bool,
    /// `--medir-jogo sim`: mede a perda de FPS de um jogo. Precisa de administrador.
    pub game: bool,
}

impl Options {
    pub fn parse(mut args: impl Iterator<Item = String>) -> Result<Self, String> {
        let mut options = Self::default();
        while let Some(name) = args.next() {
            let value = args.next().ok_or_else(|| format!("falta o valor de {name}"))?;
            let invalid = || format!("valor inválido para {name}: {value}");
            match name.as_str() {
                "--idioma" => {
                    options.language = Some(Language::from_locale(&value).ok_or_else(invalid)?);
                }
                "--criar" => options.host = Some(value.into()),
                "--entrar" => options.join = Some(value),
                "--compartilhar" => options.share = value == "sim",
                "--volume" => {
                    let volume = value.parse().ok().filter(|volume| *volume <= 100);
                    options.volume = Some(volume.ok_or_else(invalid)?);
                }
                "--segundos" => {
                    let seconds = value.parse().map_err(|_| invalid())?;
                    options.run_for = Some(Duration::from_secs(seconds));
                }
                "--ponte" => options.other_card = value == "sim",
                "--medir" => options.measure = value == "sim",
                "--medir-jogo" => options.game = value == "sim",
                "--formato" if value == "h264" => options.only_h264 = true,
                _ => return Err(format!("opção desconhecida: {name} {value}")),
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
        let options = parse(&["--entrar", "x", "--volume", "0", "--formato", "h264"]).unwrap();
        assert_eq!(options.join.as_deref(), Some("x"));
        assert_eq!(options.volume, Some(0));
        assert!(options.only_h264);
        for wrong in [["--volume", "101"], ["--formato", "vp9"], ["--idioma", "fr"]] {
            assert!(parse(&wrong).is_err(), "{wrong:?}");
        }
    }
}
