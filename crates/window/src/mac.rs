//! O que o programa pergunta ao Mac, além do que divide com o Linux.
#![allow(unsafe_code)] // Chamadas às bibliotecas da Apple.

use std::ffi::c_void;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2_app_kit::NSWorkspace;
use objc2_foundation::{
    NSActivityOptions, NSDictionary, NSDistributedNotificationCenter, NSNotification, NSNumber,
    NSObjectProtocol, NSProcessInfo, NSString,
};

use crate::Awake;
use crate::music::Track;

type Text = *const c_void;

#[link(name = "IOKit", kind = "framework")]
unsafe extern "C" {
    fn IOPMAssertionCreateWithName(kind: Text, level: u32, reason: Text, id: *mut u32) -> i32;
    fn IOPMAssertionRelease(id: u32) -> i32;
}

#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C" {
    fn CGEventSourceSecondsSinceLastEventType(source: i32, event: u32) -> f64;
}

/// Segura a tela acesa, ou só o computador. Descartar solta.
///
/// Também avisa que o programa não pode esperar, como a Apple pede a quem leva voz: atrás de outro, como
/// um jogo, o Mac pode juntar os relógios dele para gastar menos energia.
#[derive(Debug)]
pub struct Keeper {
    hold: u32,
    hurry: Retained<ProtocolObject<dyn NSObjectProtocol>>,
}

impl Keeper {
    pub fn new(level: Awake) -> Option<Self> {
        const ON: u32 = 255;
        let kind = match level {
            Awake::Screen => "PreventUserIdleDisplaySleep",
            _ => "PreventUserIdleSystemSleep",
        };
        // O texto do Foundation é o mesmo objeto que esta biblioteca espera.
        let (kind, reason) = (NSString::from_str(kind), NSString::from_str("Nekoyobu"));
        let mut id = 0;
        // SAFETY: os textos vivem durante a chamada, e o número é escrito nela.
        let status = unsafe {
            let text = |text: &NSString| std::ptr::from_ref(text).cast();
            IOPMAssertionCreateWithName(text(&kind), ON, text(&reason), &raw mut id)
        };
        let how = NSActivityOptions::UserInitiatedAllowingIdleSystemSleep
            | NSActivityOptions::LatencyCritical;
        let hurry = NSProcessInfo::processInfo().beginActivityWithOptions_reason(how, &reason);
        (status == 0).then_some(Self { hold: id, hurry })
    }
}

impl Drop for Keeper {
    fn drop(&mut self) {
        // SAFETY: cada pedido é solto uma vez, e veio de `new`.
        unsafe {
            IOPMAssertionRelease(self.hold);
            NSProcessInfo::processInfo().endActivity(&self.hurry);
        }
    }
}

/// Há quanto tempo ninguém mexe no computador.
pub fn idle() -> Option<Duration> {
    /// Qualquer tecla, clique ou movimento.
    const ANY: u32 = u32::MAX;
    /// Vindo de um aparelho de verdade.
    const HARDWARE: i32 = 1;
    // SAFETY: consulta sem ponteiros.
    let seconds = unsafe { CGEventSourceSecondsSinceLastEventType(HARDWARE, ANY) };
    Duration::try_from_secs_f64(seconds).ok()
}

pub fn wants_animations() -> bool {
    !NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion()
}

pub fn wants_contrast() -> bool {
    NSWorkspace::sharedWorkspace().accessibilityDisplayShouldIncreaseContrast()
}

/// O que o Spotify contou por último, e quando.
static HEARD: Mutex<Option<(Track, Instant)>> = Mutex::new(None);

/// Ouve o Spotify contar a todos o que toca. Ele mesmo avisa, a cada mudança: nada é perguntado, e por
/// isso o Mac não pede permissão nenhuma. Chamar uma vez, na thread da janela.
pub fn follow_spotify() {
    let name = NSString::from_str("com.spotify.client.PlaybackStateChanged");
    let heard = RcBlock::new(|notice: std::ptr::NonNull<NSNotification>| {
        // SAFETY: o aviso vive durante a chamada.
        let about = unsafe { notice.as_ref() }.userInfo();
        let track = about.and_then(|about| read(&about));
        *HEARD.lock().unwrap_or_else(PoisonError::into_inner) =
            track.map(|it| (it, Instant::now()));
    });
    let center = NSDistributedNotificationCenter::defaultCenter();
    // SAFETY: o bloco não guarda nada, e vale enquanto o programa estiver aberto.
    unsafe {
        let kept =
            center.addObserverForName_object_queue_usingBlock(Some(&name), None, None, &heard);
        std::mem::forget(kept);
    }
}

fn read(about: &NSDictionary) -> Option<Track> {
    let value = |name: &str| -> Option<Retained<AnyObject>> {
        about.objectForKey(NSString::from_str(name).as_ref())
    };
    let text = |name: &str| {
        let value = value(name).and_then(|it| it.downcast::<NSString>().ok());
        value.map(|it| it.to_string()).unwrap_or_default()
    };
    let number = |name: &str| {
        let value = value(name).and_then(|it| it.downcast::<NSNumber>().ok());
        value.map_or(0.0, |it| it.doubleValue().max(0.0))
    };
    let span = |seconds: f64| Duration::try_from_secs_f64(seconds).unwrap_or_default();
    let title = text("Name");
    (text("Player State") == "Playing" && !title.is_empty()).then(|| Track {
        title,
        artist: text("Artist"),
        album: text("Album"),
        at: span(number("Playback Position")),
        length: span(number("Duration") / 1000.0),
    })
}

pub fn track() -> Option<Track> {
    let heard = HEARD.lock().unwrap_or_else(PoisonError::into_inner);
    let (track, since) = heard.as_ref()?;
    let at = track.at + since.elapsed();
    // Fechado, o Spotify não avisa. A faixa que já teria acabado há um tempo não toca mais.
    if !track.length.is_zero() && at > track.length + Duration::from_secs(5) {
        return None;
    }
    let at = if track.length.is_zero() { at } else { at.min(track.length) };
    Some(Track { at, ..track.clone() })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_mac_answers() {
        assert!(idle().is_some());
        let _ = (wants_animations(), wants_contrast());
        assert!(Keeper::new(Awake::Screen).is_some() && track().is_none());
    }

    #[test]
    fn a_song_is_read_from_what_spotify_tells() {
        let text =
            |text: &str| -> Retained<AnyObject> { NSString::from_str(text).into_super().into() };
        let number = |number: f64| -> Retained<AnyObject> {
            NSNumber::new_f64(number).into_super().into_super().into()
        };
        let make = |state: &str| {
            let keys = ["Player State", "Name", "Artist", "Duration", "Playback Position"];
            let keys = keys.map(NSString::from_str);
            let values =
                [text(state), text("Chuva"), text("Gatos"), number(222_000.0), number(61.5)];
            NSDictionary::from_retained_objects(&keys.each_ref().map(|it| &**it), &values)
        };
        // SAFETY: só muda como o compilador vê as chaves e os valores.
        let look = |about: Retained<NSDictionary<NSString, AnyObject>>| unsafe {
            read(&Retained::cast_unchecked::<NSDictionary>(about))
        };
        let track = look(make("Playing")).unwrap();
        assert_eq!((track.title.as_str(), track.artist.as_str()), ("Chuva", "Gatos"));
        assert_eq!((track.at.as_millis(), track.length.as_secs()), (61_500, 222));
        assert_eq!(look(make("Paused")), None);
    }

    /// Quanto dura de verdade uma espera de 10 ms, sozinha e em chamada. Nos Macs do GitHub, 35 ms dos dois
    /// jeitos. Falta medir em um computador de verdade.
    #[test]
    #[ignore = "mede"]
    fn how_long_a_short_wait_is() {
        let measure = |name: &str| {
            let mut all: Vec<_> = (0..150)
                .map(|_| {
                    let start = Instant::now();
                    std::thread::sleep(Duration::from_millis(10));
                    start.elapsed()
                })
                .collect();
            all.sort();
            println!("{name}: metade em {:?}, 95% em {:?}, pior {:?}", all[75], all[142], all[149]);
        };
        measure("sem pedir nada");
        let keeper = Keeper::new(Awake::Computer).unwrap();
        measure("em chamada");
        drop(keeper);
    }
}
