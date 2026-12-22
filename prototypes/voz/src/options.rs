use std::time::Duration;

/// Opções de linha de comando do teste de voz.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Options {
    /// `--listar sim`: só mostra os dispositivos, sem abrir o microfone.
    pub list_only: bool,
    /// `--segundos 10`
    pub run_for: Duration,
    /// `--quadro 10` ou `20`, em milissegundos.
    pub frame_ms: usize,
    /// `--folga 1`: quadros guardados antes de tocar.
    pub margin: usize,
    /// `--volume 50`: de 0 a 100. Zero mede sem tocar nada.
    pub volume: u8,
    /// `--audio curto`: períodos curtos do WASAPI. `--audio cpal`: fila padrão.
    pub backend: Backend,
    /// `--periodos 1`: períodos na fila de saída ao começar, só em `curto`.
    pub output_periods: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Backend {
    LowLatency,
    Cpal,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            list_only: false,
            run_for: Duration::from_secs(10),
            frame_ms: 10,
            margin: 1,
            volume: 50,
            backend: if cfg!(windows) { Backend::LowLatency } else { Backend::Cpal },
            output_periods: 1,
        }
    }
}

impl Options {
    pub fn parse(mut args: impl Iterator<Item = String>) -> Result<Self, String> {
        let mut options = Self::default();
        while let Some(name) = args.next() {
            let value = args.next().ok_or_else(|| format!("falta o valor de {name}"))?;
            let invalid = || format!("valor inválido para {name}: {value}");
            let number = || value.parse::<u8>().map_err(|_| invalid());
            match name.as_str() {
                "--listar" => options.list_only = value == "sim",
                "--segundos" => options.run_for = Duration::from_secs(number()?.into()),
                "--quadro" => {
                    options.frame_ms = match number()? {
                        ms @ (10 | 20) => ms.into(),
                        _ => return Err(invalid()),
                    }
                }
                "--folga" => {
                    options.margin =
                        Some(number()?).filter(|m| *m <= 10).ok_or_else(invalid)?.into()
                }
                "--volume" => {
                    options.volume = Some(number()?).filter(|v| *v <= 100).ok_or_else(invalid)?
                }
                "--audio" => {
                    options.backend = match value.as_str() {
                        "curto" => Backend::LowLatency,
                        "cpal" => Backend::Cpal,
                        _ => return Err(invalid()),
                    }
                }
                "--periodos" => {
                    options.output_periods =
                        Some(number()?).filter(|p| (1..=8).contains(p)).ok_or_else(invalid)?.into();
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
        let options = parse(&["--quadro", "20", "--volume", "0", "--folga", "2"]).unwrap();
        assert_eq!((options.frame_ms, options.volume, options.margin), (20, 0, 2));
        for wrong in [
            ["--quadro", "15"],
            ["--volume", "101"],
            ["--folga", "11"],
            ["--periodos", "0"],
            ["--x", "1"],
        ] {
            assert!(parse(&wrong).is_err(), "{wrong:?}");
        }
    }
}
