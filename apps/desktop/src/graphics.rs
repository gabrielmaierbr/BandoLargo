//! Escolha do caminho até a placa de vídeo.
#![allow(unsafe_code)] // Variável de ambiente, antes de existir outra thread.

/// Usa só o Direct3D 12 no Windows.
///
/// Sem isto, a biblioteca de desenho também sonda OpenGL e Vulkan ao abrir, e o driver OpenGL de
/// algumas placas Intel derruba o programa. Sem Direct3D 12, a janela é desenhada pelo
/// processador.
///
/// Chamar no início de `main`.
pub fn prefer_direct3d12() {
    const NAME: &str = "WGPU_BACKEND";
    if cfg!(windows) && std::env::var_os(NAME).is_none() {
        // SAFETY: chamada no início de `main`, antes de existir outra thread.
        unsafe { std::env::set_var(NAME, "dx12") };
    }
}

/// Desenha sem a placa de vídeo, que pode ser justo o problema. Chamar no início de `main`.
pub fn draw_by_processor() {
    // SAFETY: chamada no início de `main`, antes de existir outra thread.
    unsafe { std::env::set_var("ICED_BACKEND", "tiny-skia") };
}

/// Usa o X11 no Linux, mesmo dentro do Wayland, que o atende pelo XWayland.
///
/// O Wayland não deixa um programa pôr a própria janela por cima das outras nem saber de um atalho
/// com um jogo na frente. `BANDO_WAYLAND=1` desliga isto.
///
/// Chamar no início de `main`.
pub fn prefer_x11() {
    const NAME: &str = "WAYLAND_DISPLAY";
    let has = |name| std::env::var_os(name).is_some_and(|value| !value.is_empty());
    if cfg!(target_os = "linux") && has(NAME) && has("DISPLAY") && !has("BANDO_WAYLAND") {
        // SAFETY: chamada no início de `main`, antes de existir outra thread.
        unsafe {
            // Os programas que este abrir continuam com o deles.
            if let Some(value) = std::env::var_os(NAME) {
                std::env::set_var(bandolargo_window::KEPT_WAYLAND, value);
            }
            std::env::remove_var(NAME);
        }
    }
}
