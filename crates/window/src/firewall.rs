//! O firewall do Windows. Sem permissão, ele só deixa entrar a resposta de quem este computador
//! chamou primeiro, e em algumas redes o endereço de quem responde muda no caminho.

/// Se alguém de fora consegue chegar até o programa.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Firewall {
    /// Permitido, ou não há firewall do Windows em uso.
    #[default]
    Open,
    /// O Windows ainda não perguntou à pessoa.
    Unasked,
    /// A pessoa não permitiu, e o Windows não pergunta de novo.
    Blocked,
}

/// O que uma regra diz sobre este programa.
#[cfg_attr(not(windows), allow(dead_code))]
struct Rule {
    allows: bool,
    /// Em quais tipos de rede ela vale.
    profiles: i32,
    /// 17 é UDP, por onde passa a chamada, e 256 é qualquer um.
    protocol: i32,
}

/// Bloquear ganha de permitir, como no Windows.
#[cfg_attr(not(windows), allow(dead_code))]
fn judge(rules: &[Rule], profiles: i32) -> Firewall {
    let valid = |rule: &&Rule| rule.profiles & profiles != 0 && matches!(rule.protocol, 17 | 256);
    let mut answer = Firewall::Unasked;
    for rule in rules.iter().filter(valid) {
        if !rule.allows {
            return Firewall::Blocked;
        }
        answer = Firewall::Open;
    }
    answer
}

#[cfg(not(windows))]
mod system {
    use std::net::TcpListener;

    /// As distribuições não perguntam nada, e não há como saber por igual em todas.
    pub const fn firewall() -> super::Firewall {
        super::Firewall::Open
    }

    pub const fn ask_firewall() -> Option<TcpListener> {
        None
    }

    pub const fn open_firewall() {}
}

#[cfg(windows)]
mod system {
    #![allow(unsafe_code)] // Leitura das regras pelo COM do Windows.

    use std::net::{Ipv4Addr, TcpListener};

    use windows::Win32::Foundation::S_OK;
    use windows::Win32::NetworkManagement::WindowsFirewall::{
        INetFwPolicy2, INetFwRule, NET_FW_ACTION_ALLOW, NET_FW_PROFILE_TYPE2,
        NET_FW_PROFILE2_DOMAIN, NET_FW_PROFILE2_PRIVATE, NET_FW_PROFILE2_PUBLIC,
        NET_FW_RULE_DIR_IN, NetFwPolicy2,
    };
    use windows::Win32::System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, IDispatch,
    };
    use windows::Win32::System::Ole::IEnumVARIANT;
    use windows::Win32::System::Variant::VARIANT;
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    use windows::core::{Interface, Result, w};

    use super::{Firewall, Rule, judge};

    /// Lê todas as regras: chame fora da janela. Sem conseguir ler, não acusa nada.
    pub fn firewall() -> Firewall {
        let Ok(program) = std::env::current_exe() else { return Firewall::Open };
        look(&program.to_string_lossy()).unwrap_or_default()
    }

    pub fn look(program: &str) -> Result<Firewall> {
        // SAFETY: a thread liga o COM antes de usar, e os objetos se soltam sozinhos no fim.
        unsafe {
            // Já ligado de outro jeito nesta thread também serve.
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let policy: INetFwPolicy2 =
                CoCreateInstance(&NetFwPolicy2, None, CLSCTX_INPROC_SERVER)?;
            let profiles = policy.CurrentProfileTypes()?;
            let now = [NET_FW_PROFILE2_DOMAIN, NET_FW_PROFILE2_PRIVATE, NET_FW_PROFILE2_PUBLIC];
            let now = now.into_iter().filter(|kind| kind.0 & profiles != 0);
            let mut guarded = 0;
            for kind in now {
                let kind = NET_FW_PROFILE_TYPE2(kind.0);
                if policy.get_FirewallEnabled(kind)?.as_bool() {
                    if policy.get_BlockAllInboundTraffic(kind)?.as_bool() {
                        return Ok(Firewall::Blocked);
                    }
                    guarded |= kind.0;
                }
            }
            if guarded == 0 {
                return Ok(Firewall::Open);
            }
            let list: IEnumVARIANT = policy.Rules()?._NewEnum()?.cast()?;
            let mut found = Vec::new();
            loop {
                let (mut item, mut count) = ([VARIANT::default()], 0);
                if list.Next(&mut item, &raw mut count) != S_OK || count == 0 {
                    break;
                }
                let Ok(rule) = IDispatch::try_from(&item[0]) else { continue };
                let Ok(rule) = rule.cast::<INetFwRule>() else { continue };
                // Muitas regras são de serviços, sem programa.
                let is_ours = rule
                    .ApplicationName()
                    .is_ok_and(|name| name.to_string().to_lowercase() == program.to_lowercase());
                if is_ours && rule.Enabled()?.as_bool() && rule.Direction()? == NET_FW_RULE_DIR_IN {
                    found.push(Rule {
                        allows: rule.Action()? == NET_FW_ACTION_ALLOW,
                        profiles: rule.Profiles()?,
                        protocol: rule.Protocol()?,
                    });
                }
            }
            Ok(judge(&found, guarded))
        }
    }

    /// Faz o Windows perguntar. Ele só pergunta a quem espera ligações, então esta porta fica aberta
    /// enquanto a resposta não vem. Ninguém atende nela: o programa não a usa para nada.
    pub fn ask_firewall() -> Option<TcpListener> {
        TcpListener::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()
    }

    /// Abre a página do Windows em que a pessoa marca os programas permitidos.
    pub fn open_firewall() {
        let page = w!("/name Microsoft.WindowsFirewall /page pageConfigureApps");
        // SAFETY: os textos vivem durante a chamada.
        unsafe {
            ShellExecuteW(None, w!("open"), w!("control.exe"), page, None, SW_SHOWNORMAL);
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn a_program_nobody_knows_was_never_asked_about() {
            // Com o firewall desligado, ou bloqueando tudo, a resposta é a mesma para qualquer um.
            let unknown = look("C:\\não\\existe.exe").unwrap();
            println!("{unknown:?}, e este teste: {:?}", firewall());
        }

        #[test]
        #[ignore = "confere um programa indicado em BANDO_PROGRAM"]
        fn the_named_program() {
            println!("resposta: {:?}", look(&std::env::var("BANDO_PROGRAM").unwrap()).unwrap());
        }
    }
}

pub use system::{ask_firewall, firewall, open_firewall};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rules_only_count_for_the_network_in_use() {
        let (private, public) = (2, 4);
        let rule = |allows, profiles, protocol| Rule { allows, profiles, protocol };
        assert_eq!(judge(&[], public), Firewall::Unasked);
        assert_eq!(judge(&[rule(true, public, 17)], public), Firewall::Open);
        assert_eq!(judge(&[rule(true, public | private, 256)], private), Firewall::Open);
        // Permitido em casa não vale na rede do café.
        assert_eq!(judge(&[rule(true, private, 17)], public), Firewall::Unasked);
        // Só TCP não serve para a chamada.
        assert_eq!(judge(&[rule(true, public, 6)], public), Firewall::Unasked);
        let both = [rule(true, public, 17), rule(false, public, 17)];
        assert_eq!(judge(&both, public), Firewall::Blocked);
    }
}
