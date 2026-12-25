//! Os nomes do programa: o de hoje e o que ele pode vir a ter.
//!
//! O programa entende os dois em tudo o que encontra pelo caminho: convites, pasta de dados,
//! atualizações, abrir com o computador. Escreve sempre com [`NOW`]. Trocar de nome é trocar essa
//! escolha, e quem tem uma versão desde a 0.19.0 acompanha sem perder nada.
//!
//! O que entra em contas de assinatura e de cifra não está aqui, e nunca muda: ver os testes que
//! se chamam `words_inside_the_math_never_change`.

use std::path::PathBuf;

/// Um nome, em cada lugar em que ele aparece fora dos textos.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Brand {
    /// Pasta de dados, janela, pacote e arquivo do programa.
    pub name: &'static str,
    /// Arquivo do servidor de grupo.
    pub server: &'static str,
    /// Onde ficam o código e os lançamentos, no GitHub.
    pub repository: &'static str,
    /// A descrição da versão mais nova. São arquivos diferentes de propósito: as versões até a
    /// 0.18.0 só sabem baixar pacotes com o primeiro nome. Depois da troca, `update.json` fica
    /// parado na última versão com ele, e quem é antigo passa por ela antes de seguir.
    pub manifest: &'static str,
    /// Começo do código de uma sala.
    pub invite: &'static str,
    /// Fim do nome de um perfil exportado.
    pub file: &'static str,
    /// Fim do nome de cada cópia de um servidor.
    pub backup: &'static str,
    /// Variável que diz ao servidor onde estão os dados, no Docker.
    pub data: &'static str,
    /// Começo dos cabeçalhos trocados com os pontos de encontro.
    pub header: &'static str,
}

pub const OLD: Brand = Brand {
    name: "BandoLargo",
    server: "bandolargo-servidor",
    repository: "gabrielmaierbr/BandoLargo",
    manifest: "update.json",
    invite: "BANDO-",
    file: "bandolargo",
    backup: ".bando",
    data: "BANDO_DADOS",
    header: "X-Bando",
};

pub const NEW: Brand = Brand {
    name: "Nekoyobu",
    server: "nekoyobu-servidor",
    repository: "gabrielmaierbr/Nekoyobu",
    manifest: "nekoyobu.json",
    invite: "NEKO-",
    file: "nekoyobu",
    backup: ".neko",
    data: "NEKO_DADOS",
    header: "X-Neko",
};

/// Só ao compilar para uma prova: o programa como ele seria com o outro nome.
const IS_TRIAL: bool = option_env!("TRIAL_BRAND").is_some();

/// O nome de hoje.
pub const NOW: Brand = if IS_TRIAL { NEW } else { OLD };
/// O outro, que também vale para ler.
pub const OTHER: Brand = if IS_TRIAL { OLD } else { NEW };
pub const ALL: [Brand; 2] = [NOW, OTHER];

/// Como um código de sala começa quando é mostrado a alguém.
pub const INVITE: &str = NEW.invite;

/// O código sem o começo, qualquer que seja ele. `None` se não é de uma sala.
pub fn bare_invite(text: &str) -> Option<&str> {
    ALL.iter().find_map(|brand| text.strip_prefix(brand.invite))
}

/// O lugar com o nome de hoje, ou o do outro nome se só ele existir. Assim quem já usa o programa
/// continua com o que tem, onde sempre esteve.
pub fn find(at: impl Fn(&Brand) -> PathBuf) -> PathBuf {
    ALL.iter().map(&at).find(|place| place.exists()).unwrap_or_else(|| at(&NOW))
}

/// A variável do Docker com a pasta dos dados, com qualquer dos nomes.
pub fn data_variable() -> Option<PathBuf> {
    ALL.iter().find_map(|brand| std::env::var_os(brand.data)).map(PathBuf::from)
}

/// Um número para estes bytes (FNV-1a), para os testes que seguram as palavras de dentro das contas.
/// Uma troca de nome feita no projeto inteiro mudaria a palavra e também o teste que a repetisse. O
/// número, não.
pub fn print(words: &[&[u8]]) -> u64 {
    words.concat().iter().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_person_already_has_is_found_with_either_name() {
        let root = std::env::temp_dir().join(format!("nomes-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let at = |brand: &Brand| root.join(brand.name);
        assert_eq!(find(at), at(&NOW));
        std::fs::create_dir_all(at(&OTHER)).unwrap();
        assert_eq!(find(at), at(&OTHER));
        std::fs::create_dir_all(at(&NOW)).unwrap();
        assert_eq!(find(at), at(&NOW));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn both_names_are_understood_everywhere() {
        assert_eq!(bare_invite("BANDO-AB"), Some("AB"));
        assert_eq!(bare_invite("NEKO-AB"), Some("AB"));
        assert_eq!(bare_invite("OUTRO-AB"), None);
        assert_ne!(NOW, OTHER);
        // Nada do nome novo pode se confundir com o antigo: cada um tem o próprio lugar.
        let parts = |it: Brand| {
            let files = [it.manifest, it.file, it.backup];
            let words = [it.name, it.server, it.repository, it.invite, it.data, it.header];
            words.into_iter().chain(files)
        };
        assert!(parts(OLD).zip(parts(NEW)).all(|(old, new)| old != new));
    }
}
