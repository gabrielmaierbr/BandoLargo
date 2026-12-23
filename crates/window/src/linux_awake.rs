//! Segura a tela acesa no Linux. O pedido vale enquanto a conexão com o ambiente estiver aberta.

use std::collections::HashMap;
use std::sync::mpsc::{Sender, channel};

use zbus::{Connection, Variant};

use crate::Awake;

const NAME: &str = "BandoLargo";
const REASON: &str = "Chamada em andamento";

/// Descartar solta tudo.
#[derive(Debug)]
pub struct Keeper(#[allow(dead_code)] Sender<()>);

impl Keeper {
    /// Pede em outra thread, porque o ambiente pode demorar a responder.
    pub fn new(level: Awake) -> Option<Self> {
        let (keep, dropped) = channel();
        let hold = move || {
            let connection = zbus::block_on(ask(level));
            // Só acorda com o descarte de `keep`.
            let _ = dropped.recv();
            drop(connection);
        };
        std::thread::Builder::new().name("tela acesa".into()).spawn(hold).ok()?;
        Some(Self(keep))
    }
}

/// Cada ambiente entende um dos dois pedidos, ou os dois. Repetir não faz mal.
async fn ask(level: Awake) -> Option<Connection> {
    let connection = Connection::session().await.ok()?;
    if level == Awake::Screen {
        let _ = connection
            .call_method(
                Some("org.freedesktop.ScreenSaver"),
                "/org/freedesktop/ScreenSaver",
                Some("org.freedesktop.ScreenSaver"),
                "Inhibit",
                &(NAME, REASON),
            )
            .await;
    }
    // 4 é suspender o computador, e 8 é apagar a tela.
    let what = if level == Awake::Screen { 12_u32 } else { 4 };
    let options = HashMap::from([("reason", Variant::from(REASON))]);
    let _ = connection
        .call_method(
            Some("org.freedesktop.portal.Desktop"),
            "/org/freedesktop/portal/desktop",
            Some("org.freedesktop.portal.Inhibit"),
            "Inhibit",
            &("", what, options),
        )
        .await;
    Some(connection)
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    use super::*;

    type Asked = Arc<Mutex<Vec<(String, String)>>>;

    struct Desktop(Asked);

    #[zbus::interface(name = "org.freedesktop.ScreenSaver")]
    impl Desktop {
        fn inhibit(
            &self,
            name: String,
            _reason: String,
            #[zbus(header)] header: zbus::message::Header<'_>,
        ) -> u32 {
            let from = header.sender().map(ToString::to_string).unwrap_or_default();
            self.0.lock().unwrap().push((name, from));
            7
        }
    }

    #[test]
    #[ignore = "precisa de um ambiente só dele: dbus-run-session"]
    fn desktop_is_asked_and_released() {
        let asked = Asked::default();
        let desktop = zbus::block_on(async {
            zbus::connection::Builder::session()
                .name("org.freedesktop.ScreenSaver")
                .serve_at("/org/freedesktop/ScreenSaver", Desktop(asked.clone()))
                .build()
                .await
        })
        .unwrap();
        let is_there = |who: &str| {
            let answer = zbus::block_on(desktop.call_method(
                Some("org.freedesktop.DBus"),
                "/org/freedesktop/DBus",
                Some("org.freedesktop.DBus"),
                "NameHasOwner",
                &who,
            ));
            answer.unwrap().body().deserialize::<bool>().unwrap()
        };
        let wait = |what: &str, done: &dyn Fn() -> bool| {
            let start = Instant::now();
            while !done() {
                assert!(start.elapsed() < Duration::from_secs(10), "não aconteceu: {what}");
                std::thread::sleep(Duration::from_millis(20));
            }
        };
        let keeper = Keeper::new(Awake::Screen).unwrap();
        wait("pedido", &|| !asked.lock().unwrap().is_empty());
        let (name, from) = asked.lock().unwrap()[0].clone();
        assert_eq!(name, NAME);
        assert!(is_there(&from));
        // Sem a conexão, o ambiente esquece o pedido.
        drop(keeper);
        wait("soltar", &|| !is_there(&from));
    }
}
