# Cópias com mudanças

`iced_winit` é a 0.14.1 do [Iced](https://github.com/iced-rs/iced), com licença MIT, e uma mudança
só: nenhuma janela é desenhada mais de 90 vezes por segundo. As linhas mudadas têm “BandoLargo” no
comentário. Ao atualizar o Iced, refazer a cópia e a mudança, ou apagar a pasta e o trecho
`[patch.crates-io]` do `Cargo.toml` se ele já tiver um limite próprio.

Para medir: `cargo run --release -p bandolargo --example ritmo`.
