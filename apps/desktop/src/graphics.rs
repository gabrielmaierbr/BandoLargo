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
