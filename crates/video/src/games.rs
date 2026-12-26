//! Qual janela aberta é um jogo. Tudo fica neste computador: só se olha onde o programa está, o que o
//! próprio Windows já sabe dele, e se ele cobre o monitor. Nada do jogo é aberto nem lido, para nenhum
//! antitrapaça estranhar.

#[cfg(windows)]
pub use system::{game, is_open};

use std::sync::Arc;
use std::time::Duration;

#[cfg(windows)]
use nekoyobu_protocol::GAME_ICON;

use crate::Source;

/// Um jogo aberto.
#[derive(Debug, Clone, PartialEq)]
pub struct Game {
    pub source: Source,
    /// O nome do arquivo, sem `.exe` e em minúsculas. É o que se ignora.
    pub program: String,
    /// Há quanto tempo o programa dele está aberto.
    pub running: Duration,
    /// O ícone do programa, com [`GAME_ICON`] pontos de lado, em RGBA.
    pub icon: Option<Arc<[u8]>>,
}

/// Se o programa deste jogo continua aberto, mesmo com a janela minimizada.
#[cfg(not(windows))]
pub fn is_open(_: &Game) -> bool {
    false
}

/// No Linux quem escolhe a janela é a pessoa, em uma pergunta do sistema.
#[cfg(not(windows))]
pub fn game(_: &[String]) -> Option<Game> {
    None
}

#[cfg(any(windows, test))]
/// Programas que ocupam a tela inteira, ou ficam nas pastas dos jogos, e não são um.
#[rustfmt::skip]
const NOT_GAMES: &[&str] = &[
    // Navegadores.
    "chrome", "msedge", "firefox", "opera", "opera_gx", "brave", "vivaldi", "arc", "zen", "waterfox",
    "librewolf", "chromium", "browser", "iexplore", "tor", "thorium", "msedgewebview2",
    // Lojas e iniciadores.
    "steam", "steamwebhelper", "epicgameslauncher", "epicwebhelper", "eossdk-win64-shipping",
    "galaxyclient", "gog galaxy", "battle.net", "agent", "riotclientservices", "riotclientux",
    "riotclientuxrender", "leagueclient", "leagueclientux", "leagueclientuxrender", "upc",
    "ubisoftconnect", "uplaywebcore", "eadesktop", "ealauncher", "origin", "rockstar games launcher",
    "launcher", "launcherpatcher", "socialclubhelper", "bethesda.net_launcher", "amazon games ui",
    "itch", "playnite.desktopapp", "playnite.fullscreenapp", "heroic", "xboxpcapp", "gamebar",
    "gamebarftserver", "minecraftlauncher", "prismlauncher", "multimc", "curseforge", "modrinth app",
    "overwolf", "wallpaper32", "wallpaper64", "wallpaperservice32", "ui32", "ui64",
    // Conversa e transmissão.
    "discord", "discordcanary", "discordptb", "bandolargo", "nekoyobu", "ts3client_win64", "teamspeak", "slack",
    "ms-teams", "teams", "zoom", "skype", "telegram", "whatsapp", "signal", "obs64", "obs32",
    "streamlabs obs", "xsplit.core", "medal", "outplayed", "parsecd", "anydesk", "teamviewer",
    "rustdesk", "mstsc",
    // Filme e música.
    "vlc", "mpc-hc64", "mpc-hc", "mpc-be64", "mpv", "mpvnet", "potplayermini64", "potplayer", "kodi",
    "plex", "plex htpc", "stremio", "stremio-shell-ng", "wmplayer", "video.ui", "microsoft.media.player",
    "netflix", "primevideo", "disneyplus", "spotify", "itunes", "applemusic", "foobar2000", "aimp",
    // Trabalho e edição.
    "powerpnt", "winword", "excel", "outlook", "onenote", "acrobat", "acrord32", "foxitpdfreader",
    "sumatrapdf", "photoshop", "illustrator", "adobe premiere pro", "afterfx", "resolve", "capcut",
    "blender", "unity", "unity hub", "unrealeditor", "ue4editor", "godot", "devenv", "code", "cursor",
    "rider64", "idea64", "pycharm64", "webstorm64", "clion64", "sublime_text", "notepad", "notepad++",
    "windowsterminal", "cmd", "powershell", "pwsh", "obsidian", "notion", "figma", "krita", "gimp",
    "aseprite", "soundpad", "voicemeeter", "voicemeeterpro", "voicemeeter8x64", "vmware",
    "virtualboxvm", "vmconnect",
    // Do sistema e dos aparelhos.
    "explorer", "taskmgr", "applicationframehost", "systemsettings", "textinputhost", "lockapp",
    "searchhost", "startmenuexperiencehost", "shellexperiencehost", "snippingtool", "screenclippinghost",
    "photos", "microsoft.photos", "calc", "calculatorapp", "mspaint", "dwm", "nvidia app",
    "nvidia overlay", "nvidia share", "radeonsoftware", "amdrssrcext", "msiafterburner", "rtss",
    "icue", "lghub", "razer synapse 3", "armourycrate", "hwinfo64", "cpuz", "gpu-z", "3dmark",
    "crashreportclient", "unitycrashhandler64", "unitycrashhandler32", "easyanticheat_eos",
    "easyanticheat", "beservice", "vcredist_x64", "setup", "uninstall", "unins000", "updater",
];

#[cfg(any(windows, test))]
/// Pedaços do caminho que só existem onde um jogo foi instalado.
const HOMES: &[&str] = &[
    "\\steamapps\\common\\",
    "\\epic games\\",
    "\\gog games\\",
    "\\gog galaxy\\games\\",
    "\\xboxgames\\",
    "\\riot games\\",
    "\\ubisoft game launcher\\games\\",
    "\\ea games\\",
    "\\origin games\\",
    "\\rockstar games\\",
    "\\amazon games\\library\\",
    "\\roblox\\",
    "\\world of warcraft\\",
    "\\overwatch\\",
    "\\diablo",
    "\\hoyoplay\\games\\",
];

#[cfg(any(windows, test))]
/// O que se sabe de uma janela.
#[derive(Debug, Clone, Default)]
struct Clues<'a> {
    /// O caminho do programa, em minúsculas.
    path: &'a str,
    title: &'a str,
    /// O Windows o tem na lista de jogos dele.
    is_known: bool,
    /// Cobre um monitor inteiro, sem moldura.
    covers: bool,
}

#[cfg(any(windows, test))]
fn program_of(path: &str) -> &str {
    let name = path.rsplit(['\\', '/']).next().unwrap_or(path);
    name.strip_suffix(".exe").unwrap_or(name)
}

#[cfg(any(windows, test))]
fn is_game(clues: &Clues, ignored: &[String]) -> bool {
    let (path, program) = (clues.path, program_of(clues.path));
    let is_system =
        path.contains("\\windows\\system32\\") || path.contains("\\windows\\systemapps\\");
    if program.is_empty()
        || is_system
        || NOT_GAMES.contains(&program)
        || ignored.iter().any(|it| it == program)
    {
        return false;
    }
    // O Minecraft é um programa Java qualquer: só o título diz.
    let is_minecraft = program == "javaw" && clues.title.starts_with("Minecraft");
    if program == "javaw" || program == "java" {
        return is_minecraft;
    }
    // De uma pasta de jogos, mesmo em uma janela pequena. De outro lugar, só cobrindo a tela.
    HOMES.iter().any(|home| path.contains(home)) || clues.is_known || clues.covers
}

#[cfg(windows)]
mod system {
    #![allow(unsafe_code)] // Consultas ao sistema sobre janelas e programas abertos.

    use std::collections::HashSet;
    use std::ffi::c_void;
    use std::sync::{Arc, Mutex, PoisonError};
    use std::time::{Duration, Instant};

    use fast_image_resize::images::{Image, ImageRef};
    use fast_image_resize::{PixelType, Resizer};
    use windows::Win32::Foundation::{CloseHandle, ERROR_SUCCESS, FILETIME, HWND};
    use windows::Win32::Graphics::Gdi::{
        BI_RGB, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, DeleteObject, GetDC, GetDIBits,
        HBITMAP, ReleaseDC,
    };
    use windows::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_READ, RRF_RT_REG_SZ, RegCloseKey, RegEnumKeyExW, RegGetValueW,
        RegOpenKeyExW,
    };
    use windows::Win32::System::SystemInformation::GetSystemTimeAsFileTime;
    use windows::Win32::System::Threading::{
        GetExitCodeProcess, GetProcessTimes, OpenProcess, PROCESS_NAME_WIN32,
        PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        DestroyIcon, GWL_STYLE, GetForegroundWindow, GetIconInfo, GetWindowLongW, HICON, ICONINFO,
        PrivateExtractIconsW, WS_CAPTION,
    };
    use windows::core::{PCWSTR, PWSTR, w};

    use super::{Clues, GAME_ICON, Game, is_game, program_of};
    use crate::{Source, SourceId};

    /// A lista do Windows muda pouco, e abrir tantas chaves a toda hora seria à toa.
    const AGAIN: Duration = Duration::from_secs(60);
    const LONGEST: usize = 1024;

    static KNOWN: Mutex<Option<(Instant, HashSet<String>)>> = Mutex::new(None);

    /// O caminho do programa, e há quanto tempo está aberto.
    fn about(process: u32) -> Option<(String, Duration)> {
        let mut path = [0; LONGEST];
        let mut len = LONGEST as u32;
        let mut started = FILETIME::default();
        // SAFETY: o identificador é fechado aqui, e o texto tem o tamanho dito.
        unsafe {
            let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, process).ok()?;
            let path = PWSTR(path.as_mut_ptr());
            let done = QueryFullProcessImageNameW(handle, PROCESS_NAME_WIN32, path, &raw mut len);
            let mut other = [FILETIME::default(); 3];
            let [exited, kernel, user] = &mut other;
            let _ = GetProcessTimes(handle, &raw mut started, exited, kernel, user);
            let _ = CloseHandle(handle);
            done.ok()?;
        }
        let path = String::from_utf16_lossy(path.get(..len as usize)?).to_lowercase();
        // Os dois em décimos de microssegundo, desde 1601.
        let ticks = |it: FILETIME| u64::from(it.dwHighDateTime) << 32 | u64::from(it.dwLowDateTime);
        // SAFETY: sem parâmetros. Devolve uma cópia.
        let now = ticks(unsafe { GetSystemTimeAsFileTime() });
        let started = Some(ticks(started)).filter(|it| *it > 0).unwrap_or(now);
        Some((path, Duration::from_micros(now.saturating_sub(started) / 10)))
    }

    /// Se o programa deste jogo continua aberto, mesmo com a janela minimizada.
    pub fn is_open(game: &Game) -> bool {
        const RUNNING: u32 = 259;
        let Some(process) = game.source.process else { return false };
        let mut code = 0;
        // SAFETY: o identificador é fechado aqui.
        unsafe {
            let Ok(handle) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, process) else {
                return false;
            };
            let done = GetExitCodeProcess(handle, &raw mut code);
            let _ = CloseHandle(handle);
            done.is_ok() && code == RUNNING
        }
    }

    /// Os programas que a barra de jogos do Windows já reconheceu.
    fn read_known() -> HashSet<String> {
        let mut all = HashSet::new();
        let mut store = HKEY::default();
        let place = w!("System\\GameConfigStore\\Children");
        // SAFETY: só leitura, com os tamanhos ditos, e a chave é fechada no fim.
        unsafe {
            if RegOpenKeyExW(HKEY_CURRENT_USER, place, None, KEY_READ, &raw mut store)
                != ERROR_SUCCESS
            {
                return all;
            }
            for index in 0..512 {
                let mut name = [0_u16; 128];
                let mut len = name.len() as u32;
                let text = Some(PWSTR(name.as_mut_ptr()));
                if RegEnumKeyExW(store, index, text, &raw mut len, None, None, None, None)
                    != ERROR_SUCCESS
                {
                    break;
                }
                let mut path = [0_u16; LONGEST];
                let mut size = size_of_val(&path) as u32;
                let found = RegGetValueW(
                    store,
                    PCWSTR(name.as_ptr()),
                    w!("MatchedExeFullPath"),
                    RRF_RT_REG_SZ,
                    None,
                    Some(path.as_mut_ptr().cast::<c_void>()),
                    Some(&raw mut size),
                );
                if found == ERROR_SUCCESS {
                    let end = path.iter().position(|letter| *letter == 0).unwrap_or(0);
                    all.insert(String::from_utf16_lossy(&path[..end]).to_lowercase());
                }
            }
            let _ = RegCloseKey(store);
        }
        all
    }

    fn is_known(path: &str) -> bool {
        let mut known = KNOWN.lock().unwrap_or_else(PoisonError::into_inner);
        if known.as_ref().is_none_or(|(since, _)| since.elapsed() > AGAIN) {
            *known = Some((Instant::now(), read_known()));
        }
        known.as_ref().is_some_and(|(_, all)| all.contains(path))
    }

    /// Cobre o monitor em que está, e não tem barra de título.
    fn covers(source: &Source, window: isize) -> bool {
        let monitors = crate::sources::monitor_sizes();
        // SAFETY: consulta sobre uma janela que pode até já ter fechado.
        let style = unsafe { GetWindowLongW(HWND(window as *mut c_void), GWL_STYLE) };
        let has_title = style as u32 & WS_CAPTION.0 == WS_CAPTION.0;
        !has_title && monitors.contains(&source.size)
    }

    /// O jogo aberto agora. Com mais de um, o que está na frente ou, sem isso, o mais recente.
    /// `ignored` são nomes de arquivo, como em [`Game::program`]. Leva alguns milésimos.
    pub fn game(ignored: &[String]) -> Option<Game> {
        // SAFETY: sem parâmetros.
        let front = unsafe { GetForegroundWindow() }.0 as isize;
        let mut found: Vec<_> = crate::sources::windows()
            .into_iter()
            .filter_map(|source| {
                let SourceId::Window(window) = source.id else { return None };
                let (path, running) = about(source.process?)?;
                let clues = Clues {
                    path: &path,
                    title: &source.name,
                    is_known: is_known(&path),
                    covers: covers(&source, window),
                };
                let program = program_of(&path).to_owned();
                let is_one = is_game(&clues, ignored);
                is_one.then_some((window, path, Game { source, program, running, icon: None }))
            })
            .collect();
        let at = found.iter().position(|(window, ..)| *window == front).unwrap_or(0);
        (at < found.len()).then(|| {
            let (_, path, game) = found.swap_remove(at);
            Game { icon: icon(&path), ..game }
        })
    }

    /// O último ícone lido, e de que programa. Ele não muda com o jogo aberto.
    fn icon(path: &str) -> Option<Arc<[u8]>> {
        type Last = Option<(String, Option<Arc<[u8]>>)>;
        static LAST: Mutex<Last> = Mutex::new(None);
        let mut last = LAST.lock().unwrap_or_else(PoisonError::into_inner);
        if last.as_ref().is_none_or(|(of, _)| of != path) {
            *last = Some((path.to_owned(), read_icon(path).map(Into::into)));
        }
        last.as_ref().and_then(|(_, icon)| icon.clone())
    }

    /// O ícone que o Explorer mostra para este programa.
    pub fn read_icon(path: &str) -> Option<Vec<u8>> {
        /// Maior que o que se mostra, para reduzir com calma.
        const SIDE: i32 = 64;
        let mut name = [0_u16; 260];
        let words: Vec<u16> = path.encode_utf16().collect();
        name.get_mut(..words.len()).filter(|_| words.len() < 260)?.copy_from_slice(&words);
        let mut found = [HICON::default()];
        // SAFETY: o nome termina em zero, e o ícone e as imagens dele são soltos aqui.
        let pixels = unsafe {
            let count = PrivateExtractIconsW(&name, 0, SIDE, SIDE, Some(&mut found), None, 0);
            let icon = found[0];
            if count == 0 || count == u32::MAX || icon.is_invalid() {
                return None;
            }
            let mut about = ICONINFO::default();
            let has_about = GetIconInfo(icon, &raw mut about).is_ok();
            let color = has_about.then(|| dots(about.hbmColor, SIDE)).flatten();
            let mask = has_about.then(|| dots(about.hbmMask, SIDE)).flatten();
            if has_about {
                let _ = DeleteObject(about.hbmColor.into());
                let _ = DeleteObject(about.hbmMask.into());
            }
            let _ = DestroyIcon(icon);
            let mut color = color?;
            // Os antigos não têm transparência na imagem: ela fica na máscara, branca onde não há nada.
            if color.as_chunks::<4>().0.iter().all(|dot| dot[3] == 0) {
                let mask = mask?;
                let dots = color.as_chunks_mut::<4>().0.iter_mut();
                for (dot, mask) in dots.zip(mask.as_chunks::<4>().0) {
                    dot[3] = if mask[0] == 0 { 255 } else { 0 };
                }
            }
            color
        };
        let side = SIDE.unsigned_abs();
        let source = ImageRef::new(side, side, &pixels, PixelType::U8x4).ok()?;
        let mut small = Image::new(GAME_ICON, GAME_ICON, PixelType::U8x4);
        Resizer::new().resize(&source, &mut small, None).ok()?;
        let mut small = small.into_vec();
        // O Windows guarda em azul, verde e vermelho.
        small.as_chunks_mut::<4>().0.iter_mut().for_each(|dot| dot.swap(0, 2));
        // Tudo transparente não é um ícone.
        small.as_chunks::<4>().0.iter().any(|dot| dot[3] > 0).then_some(small)
    }

    /// Os pontos de uma imagem do Windows, de cima para baixo.
    unsafe fn dots(bitmap: HBITMAP, side: i32) -> Option<Vec<u8>> {
        let size = u32::try_from(size_of::<BITMAPINFOHEADER>()).ok()?;
        let mut about = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size,
                biWidth: side,
                biHeight: -side,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let lines = side.unsigned_abs();
        let mut dots = vec![0_u8; (lines * lines * 4) as usize];
        // SAFETY: o espaço é o de `side` linhas de `side` pontos, e a tela emprestada é devolvida.
        let done = unsafe {
            let screen = GetDC(None);
            let to = Some(dots.as_mut_ptr().cast::<c_void>());
            let done = GetDIBits(screen, bitmap, 0, lines, to, &raw mut about, DIB_RGB_COLORS);
            ReleaseDC(None, screen);
            done
        };
        (done == side).then_some(dots)
    }

    #[cfg(test)]
    mod tests {
        /// Todo programa com ícone o mostra, com partes transparentes. Um sem ícone, não.
        #[test]
        fn a_program_shows_its_icon() {
            let icon = super::read_icon("c:\\windows\\explorer.exe").unwrap();
            assert_eq!(icon.len(), (super::GAME_ICON * super::GAME_ICON * 4) as usize);
            let clear = icon.as_chunks::<4>().0.iter().filter(|dot| dot[3] == 0).count();
            assert!(clear > 0 && clear < icon.len() / 4, "{clear}");
            assert!(super::read_icon("c:\\nao\\existe.exe").is_none());
        }

        /// O tempo conta desde que o programa abriu.
        #[test]
        fn a_program_tells_its_path_and_age() {
            let start = std::time::Instant::now();
            std::thread::sleep(std::time::Duration::from_millis(120));
            let (path, age) = super::about(std::process::id()).unwrap();
            assert!(path.ends_with(".exe") && age >= start.elapsed(), "{path} {age:?}");
            assert!(age < std::time::Duration::from_secs(3600), "{age:?}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn games_are_told_from_everything_else() {
        let judge = |path: &str, title: &str, is_known, covers| {
            let path = path.to_lowercase();
            is_game(&Clues { path: &path, title, is_known, covers }, &["meuapp".to_owned()])
        };
        let steam = "D:\\SteamLibrary\\steamapps\\common\\";
        for path in [
            format!("{steam}Counter-Strike Global Offensive\\game\\bin\\win64\\cs2.exe"),
            "C:\\Riot Games\\VALORANT\\live\\ShooterGame\\Binaries\\Win64\\VALORANT-Win64-Shipping.exe".into(),
            "C:\\XboxGames\\Forza Horizon 5\\Content\\ForzaHorizon5.exe".into(),
            "C:\\Users\\Ana\\AppData\\Local\\Roblox\\Versions\\v1\\RobloxPlayerBeta.exe".into(),
        ] {
            assert!(judge(&path, "", false, false), "{path}");
        }
        // Do lado dos jogos, mas não são um.
        for path in [
            "C:\\Riot Games\\Riot Client\\RiotClientServices.exe".to_owned(),
            "C:\\Program Files\\Epic Games\\Launcher\\EpicGamesLauncher.exe".into(),
            format!("{steam}wallpaper_engine\\wallpaper64.exe"),
        ] {
            assert!(!judge(&path, "", true, true), "{path}");
        }
        // Tela cheia não basta para um navegador, um filme ou uma apresentação.
        for program in ["chrome", "vlc", "POWERPNT", "Discord", "obs64", "MeuApp"] {
            assert!(!judge(&format!("C:\\Program Files\\x\\{program}.exe"), "", true, true));
        }
        assert!(!judge("C:\\Windows\\System32\\qualquer.exe", "", false, true));
        // De fora das lojas, vale cobrir a tela, ou o Windows já o conhecer.
        let other = "E:\\Emuladores\\jogo antigo.exe";
        assert_eq!(
            [(false, false), (true, false), (false, true)].map(|it| judge(other, "", it.0, it.1)),
            [false, true, true]
        );
        // O Minecraft é um Java como outro qualquer.
        let java = "C:\\Program Files\\Java\\bin\\javaw.exe";
        assert!(judge(java, "Minecraft 1.21.4 - Multiplayer", false, false));
        assert!(!judge(java, "Planilha da firma", true, true));
        // Todos em minúsculas, ou nunca seriam reconhecidos.
        assert!(NOT_GAMES.iter().chain(HOMES).all(|it| *it == it.to_lowercase()));
    }

    #[cfg(windows)]
    #[test]
    fn looking_is_quick() {
        let start = std::time::Instant::now();
        let _ = game(&[]);
        let _ = game(&[]);
        let start = (start.elapsed(), std::time::Instant::now());
        let _ = game(&[]);
        println!("primeiras {:?}, depois {:?}", start.0, start.1.elapsed());
        assert!(start.1.elapsed() < std::time::Duration::from_millis(400));
    }

    /// Antes, abrir o jogo simulado de uma pasta com `steamapps\\common` no caminho.
    #[cfg(windows)]
    #[test]
    #[ignore = "precisa do jogo simulado aberto"]
    fn an_open_game_is_found() {
        let found = game(&[]).expect("nenhum jogo");
        println!("{} ({}) {:?}", found.source.name, found.program, found.source.size);
        assert!(found.program == "jogo_simulado" && is_open(&found));
        assert_ne!(game(&["jogo_simulado".into()]).map(|it| it.program), Some(found.program));
    }
}
