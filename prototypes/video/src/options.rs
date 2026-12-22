use std::path::PathBuf;
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Codec {
    H264,
    Av1,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Input {
    /// Monitor principal.
    Screen,
    /// Quadros NV12 crus pela entrada padrão, com largura e altura.
    Stdin { width: u32, height: u32 },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Options {
    /// `--codec h264` ou `av1`
    pub codec: Codec,
    /// `--mbps 20`
    pub mbps: u32,
    /// `--fps 60`
    pub fps: u32,
    /// `--segundos 5`: duração da captura da tela.
    pub run_for: Duration,
    /// `--entrada 2560x1440`: lê NV12 da entrada padrão em vez da tela.
    pub input: Input,
    /// `--ritmo sim`: entrega os quadros da entrada padrão no tempo certo.
    pub paced: bool,
    /// `--salvar arquivo`: H.264 puro ou AV1 em IVF.
    pub save: Option<PathBuf>,
    /// `--relogio padrao`: não pede precisão ao Windows, para comparar.
    pub precise_timer: bool,
}

impl Options {
    pub fn parse(mut args: impl Iterator<Item = String>) -> Result<Self, String> {
        let mut options = Self {
            codec: Codec::H264,
            mbps: 20,
            fps: 60,
            run_for: Duration::from_secs(5),
            input: Input::Screen,
            paced: false,
            save: None,
            precise_timer: true,
        };
        while let Some(name) = args.next() {
            let value = args.next().ok_or_else(|| format!("falta o valor de {name}"))?;
            let invalid = || format!("valor inválido para {name}: {value}");
            let number =
                || value.parse::<u32>().ok().filter(|n| (1..=1000).contains(n)).ok_or_else(invalid);
            match name.as_str() {
                "--codec" => {
                    options.codec = match value.as_str() {
                        "h264" => Codec::H264,
                        "av1" => Codec::Av1,
                        _ => return Err(invalid()),
                    }
                }
                "--mbps" => options.mbps = number()?,
                "--fps" => options.fps = number()?,
                "--segundos" => options.run_for = Duration::from_secs(number()?.into()),
                "--entrada" => {
                    let (width, height) = value.split_once('x').ok_or_else(invalid)?;
                    let side = |text: &str| {
                        text.parse::<u32>()
                            .ok()
                            .filter(|n| (64..=8192).contains(n) && n % 2 == 0)
                            .ok_or_else(invalid)
                    };
                    options.input = Input::Stdin { width: side(width)?, height: side(height)? };
                }
                "--ritmo" => options.paced = value == "sim",
                "--relogio" => {
                    options.precise_timer = match value.as_str() {
                        "preciso" => true,
                        "padrao" => false,
                        _ => return Err(invalid()),
                    }
                }
                "--salvar" => options.save = Some(value.into()),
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
        let options = parse(&["--codec", "av1", "--entrada", "2560x1440", "--mbps", "8"]).unwrap();
        assert_eq!(options.codec, Codec::Av1);
        assert_eq!(options.mbps, 8);
        assert_eq!(options.input, Input::Stdin { width: 2560, height: 1440 });
        for wrong in
            [["--codec", "vp9"], ["--entrada", "2561x1440"], ["--mbps", "0"], ["--relogio", "x"]]
        {
            assert!(parse(&wrong).is_err(), "{wrong:?}");
        }
    }
}
