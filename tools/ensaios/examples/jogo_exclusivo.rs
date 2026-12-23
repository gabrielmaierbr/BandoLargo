//! Jogo de mentira que toma o monitor só para si, como os antigos: `jogo_exclusivo 8`, ou com
//! outra resolução, `jogo_exclusivo 8 1920 1080`. Troca de cor quatro vezes por segundo e fecha
//! sozinho.
//!
//! O Windows costuma transformar a tela cheia exclusiva em uma janela sem bordas. Para impedir,
//! abrir com `__COMPAT_LAYER=DISABLEDXMAXIMIZEDWINDOWEDMODE`.
#![allow(unsafe_code)]

use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_HARDWARE;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_SAMPLE_DESC};
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{Result, w};

unsafe extern "system" fn window(handle: HWND, code: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    // SAFETY: repassa a mensagem recebida.
    unsafe { DefWindowProcW(handle, code, w, l) }
}

fn main() -> Result<()> {
    let number = |index| std::env::args().nth(index).and_then(|text| text.parse::<u32>().ok());
    let seconds = u64::from(number(1).unwrap_or(8));
    // SAFETY: tudo na mesma thread, com ponteiros de variáveis locais vivas em cada chamada.
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let class = WNDCLASSW {
            lpfnWndProc: Some(window),
            lpszClassName: w!("exclusivo"),
            ..WNDCLASSW::default()
        };
        RegisterClassW(&raw const class);
        let screen = (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN));
        let usual = (screen.0.cast_unsigned(), screen.1.cast_unsigned());
        let (width, height) = number(2).zip(number(3)).unwrap_or(usual);
        let style = WS_POPUP | WS_VISIBLE;
        let handle = CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            w!("exclusivo"),
            w!("Jogo exclusivo"),
            style,
            0,
            0,
            screen.0,
            screen.1,
            None,
            None,
            None,
            None,
        )?;
        let _ = SetForegroundWindow(handle);
        let description = DXGI_SWAP_CHAIN_DESC {
            BufferCount: 1,
            BufferDesc: Common::DXGI_MODE_DESC {
                Width: width,
                Height: height,
                Format: DXGI_FORMAT_R8G8B8A8_UNORM,
                ..Default::default()
            },
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
            OutputWindow: handle,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Windowed: true.into(),
            SwapEffect: DXGI_SWAP_EFFECT_DISCARD,
            Flags: DXGI_SWAP_CHAIN_FLAG_ALLOW_MODE_SWITCH.0.cast_unsigned(),
        };
        let (mut chain, mut device, mut context) = (None, None, None);
        D3D11CreateDeviceAndSwapChain(
            None,
            D3D_DRIVER_TYPE_HARDWARE,
            Default::default(),
            D3D11_CREATE_DEVICE_FLAG(0),
            None,
            D3D11_SDK_VERSION,
            Some(&raw const description),
            Some(&raw mut chain),
            Some(&raw mut device),
            None,
            Some(&raw mut context),
        )?;
        let (chain, device, context): (IDXGISwapChain, ID3D11Device, ID3D11DeviceContext) =
            (chain.unwrap(), device.unwrap(), context.unwrap());
        let started = Instant::now();
        let mut is_full = false;
        while started.elapsed() < Duration::from_secs(seconds) {
            let mut message = MSG::default();
            while PeekMessageW(&raw mut message, None, 0, 0, PM_REMOVE).as_bool() {
                DispatchMessageW(&raw const message);
            }
            if !is_full {
                is_full = chain.SetFullscreenState(true, None).is_ok();
                chain.ResizeBuffers(
                    0,
                    0,
                    0,
                    DXGI_FORMAT_R8G8B8A8_UNORM,
                    DXGI_SWAP_CHAIN_FLAG_ALLOW_MODE_SWITCH,
                )?;
                println!("tela só para mim: {is_full}");
            }
            let back: ID3D11Texture2D = chain.GetBuffer(0)?;
            let mut target = None;
            device.CreateRenderTargetView(&back, None, Some(&raw mut target))?;
            let is_odd = started.elapsed().as_millis() / 250 % 2 == 1;
            let color = if is_odd { [0.9, 0.2, 0.1, 1.0] } else { [0.1, 0.8, 0.2, 1.0] };
            context.ClearRenderTargetView(target.as_ref().unwrap(), &color);
            drop((target, back));
            let _ = chain.Present(1, DXGI_PRESENT(0)).ok();
        }
        // Sem devolver a tela antes, fechar pode deixar o monitor preso.
        chain.SetFullscreenState(false, None)?;
        DestroyWindow(handle)
    }
}
