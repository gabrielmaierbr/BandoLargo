//! Perfis e PIN. Um teste só: a camada do PIN vale para o programa inteiro.

use std::fs;
use std::path::Path;

use bandolargo_storage::{Record, SavedRoom, Settings, Store, pin, profiles};

fn everything(data: &Path) -> String {
    let mut all = String::new();
    for folder in ["Settings", "Record"] {
        for entry in fs::read_dir(data.join(folder)).unwrap() {
            let path = entry.unwrap().path();
            if path.is_file() && !path.ends_with("pin.toml") {
                all += &fs::read_to_string(path).unwrap();
            }
        }
    }
    all
}

#[test]
fn each_profile_keeps_to_itself_and_the_pin_closes_it() {
    let root = std::env::temp_dir().join(format!("bando-perfis-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let fill = |data: &Path, name: &str| {
        let store = Store::at(data);
        let mut settings = Settings::default();
        settings.interface.nickname = name.into();
        settings.rooms.push(SavedRoom { key: format!("sala de {name}"), ..SavedRoom::default() });
        store.save(&settings).unwrap();
        let device = store.device().unwrap();
        (store.identity(&format!("segredo de {name}")).unwrap(), device)
    };
    fill(&root, "Ana");
    assert_eq!(profiles::all(&root).len(), 1);
    profiles::set_last(&root, "");
    assert!(!root.join("Profiles").exists(), "quem tem um só não ganha pasta");

    let id = profiles::create(&root).unwrap();
    let data = profiles::folder(&root, &id);
    let (_, device) = fill(&data, "Leo");
    let record = Record::at(&data);
    record.write(1_790_000_000, "oi, tudo bem?").unwrap();
    profiles::set_last(&root, &id);
    assert_eq!(profiles::last(&root), id);
    let names: Vec<_> = profiles::all(&root).into_iter().map(|it| (it.name, it.has_pin)).collect();
    assert_eq!(names, [("Ana".into(), false), ("Leo".into(), false)]);

    // Com o PIN, só ele abre. O nome continua à vista, para se escolher o perfil.
    assert_eq!(pin::set(&data, "", "123"), Err(pin::Trouble::Size));
    pin::set(&data, "", "4321").unwrap();
    let store = Store::at(&data);
    let is_open = || {
        let rooms = store.load().rooms;
        let words = record.read();
        store.secret().as_deref() == Some("segredo de Leo")
            && rooms.len() == 1
            && rooms[0].key == "sala de Leo"
            && words == ["oi, tudo bem?"]
            && store.device().as_ref() == Some(&device)
    };
    assert!(is_open());
    // O que se guarda depois também entra na camada.
    record.write(1_790_000_100, "mais uma").unwrap();
    pin::lock();
    assert!(store.secret().is_none() && store.load().rooms.is_empty() && record.read().is_empty());
    assert_eq!(store.device(), None);
    // Abrir sem o PIN não cria outra identidade por cima.
    let before = everything(&data);
    assert_eq!(store.identity("outra"), None);
    assert_eq!(everything(&data), before);
    let leo = &profiles::all(&root)[1];
    assert!(leo.has_pin && leo.name == "Leo");
    // O outro perfil não tem nada com isso.
    assert_eq!(Store::at(&root).secret().as_deref(), Some("segredo de Ana"));

    // Errar demais faz esperar, e nem o certo passa.
    for _ in 0..4 {
        assert_eq!(pin::unlock(&data, "0000"), Err(pin::Trouble::Wrong));
    }
    assert!(
        matches!(pin::unlock(&data, "0000"), Err(pin::Trouble::Wait(left)) if left.as_secs() >= 29)
    );
    assert!(matches!(pin::unlock(&data, "4321"), Err(pin::Trouble::Wait(_))));
    let file = data.join("Settings/pin.toml");
    let text = fs::read_to_string(&file).unwrap();
    let text: Vec<_> = text
        .lines()
        .map(|line| if line.starts_with("until") { "until = 0" } else { line })
        .collect();
    fs::write(&file, text.join("\n")).unwrap();
    let start = std::time::Instant::now();
    pin::unlock(&data, "4321").unwrap();
    println!("abrir com o PIN: {:?}", start.elapsed());
    assert_eq!(record.read().len(), 2);

    // Trocar pede o de antes.
    assert_eq!(pin::set(&data, "1111", "8765"), Err(pin::Trouble::Wrong));
    pin::set(&data, "4321", "8765 letras").unwrap();
    pin::lock();
    assert_eq!(pin::unlock(&data, "4321"), Err(pin::Trouble::Wrong));
    pin::unlock(&data, "8765 letras").unwrap();
    assert_eq!(store.secret().as_deref(), Some("segredo de Leo"));

    // Caiu no meio de pôr o PIN: metade dos arquivos ainda sem a camada. Na volta, termina.
    let text = fs::read_to_string(&file).unwrap();
    fs::write(&file, format!("{text}changing = true\n")).unwrap();
    pin::lock();
    pin::unlock(&data, "8765 letras").unwrap();
    assert!(!fs::read_to_string(&file).unwrap().contains("changing"));

    // Tirado, volta a abrir direto, com tudo no lugar.
    assert_eq!(pin::remove(&data, "errado"), Err(pin::Trouble::Wrong));
    pin::remove(&data, "8765 letras").unwrap();
    assert!(!pin::is_set(&data) && record.read().len() == 2);
    assert_eq!(store.secret().as_deref(), Some("segredo de Leo"));

    assert!(profiles::remove(&root, "").is_err() && profiles::remove(&root, "..").is_err());
    profiles::remove(&root, &id).unwrap();
    assert!(profiles::all(&root).len() == 1 && profiles::last(&root).is_empty());
    assert_ne!(profiles::create(&root).unwrap(), "");
    fs::remove_dir_all(&root).unwrap();
}
