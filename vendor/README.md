# Cópias com mudanças

`iced_winit` é a 0.14.1 do [Iced](https://github.com/iced-rs/iced), com licença MIT, e uma mudança
só: nenhuma janela é desenhada mais de 90 vezes por segundo. As linhas mudadas têm “BandoLargo” no
comentário. Ao atualizar o Iced, refazer a cópia e a mudança, ou apagar a pasta e o trecho
`[patch.crates-io]` do `Cargo.toml` se ele já tiver um limite próprio.

Para medir: `cargo run --release -p bandolargo --example ritmo`.

`windows-capture` é a 2.0.1 de [NiiightmareXD](https://github.com/NiiightmareXD/windows-capture), com
licença MIT, e uma mudança só: a captura guarda duas imagens em vez de uma. Com um jogo ocupando a
placa inteira, o envio subiu de 34 para 60 quadros por segundo, e de 16 para 31 em um jogo mais
pesado. Para medir: teste `my_preview_keeps_up_with_a_heavy_game`, em `crates/video/src/mirror.rs`.
