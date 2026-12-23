//! Jogo de mentira para conferir o teste de FPS: tela cheia, sem limite de quadros e com a
//! placa ocupada. Fecha sozinho depois dos segundos dados.
//!
//! Com largura e altura, fica atrás das outras janelas, mais leve, e pode ser maior que a tela:
//! `jogo_simulado 60 3840 2160`. É como se mede 4K em um monitor menor. Um quarto número diz
//! quanto pesa cada quadro: 200 é leve, 3000 ocupa uma placa forte. Um quinto, a cada quantas
//! atualizações do monitor desenhar: sem ele, quantas vezes a placa aguentar.
#![allow(unsafe_code)]

use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Direct3D::Fxc::D3DCompile;
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE_HARDWARE, ID3DBlob};
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC};
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{Interface, Result, s, w};

/// O laço ocupa a placa como os efeitos de um jogo.
const SHADER: &str = "
cbuffer C : register(b0) { float4 time; };
float4 vs(uint id : SV_VertexID) : SV_Position {
    return float4(id == 2 ? 3 : -1, id == 1 ? 3 : -1, 0, 1);
}
float4 ps(float4 at : SV_Position) : SV_Target {
    float2 p = at.xy / 300.0; float v = time.x;
    [loop] for (int i = 0; i < 3000; i++) v = sin(v * 1.3 + p.x) + cos(v + p.y * 1.7);
    return float4(0.5 + 0.5 * sin(v + time.x), 0.2, 0.5 + 0.5 * cos(v), 1);
}";

unsafe extern "system" fn window(handle: HWND, code: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    // SAFETY: repassa a mensagem recebida.
    unsafe { DefWindowProcW(handle, code, w, l) }
}

unsafe fn compile(
    entry: windows::core::PCSTR,
    target: windows::core::PCSTR,
    weight: i32,
) -> Result<ID3DBlob> {
    let shader = SHADER.replace("3000", &weight.to_string());
    let mut code = None;
    unsafe {
        D3DCompile(
            shader.as_ptr().cast(),
            shader.len(),
            None,
            None,
            None,
            entry,
            target,
            0,
            0,
            &raw mut code,
            None,
        )?;
    }
    code.ok_or_else(windows::core::Error::empty)
}

fn main() -> Result<()> {
    let number = |index| std::env::args().nth(index).and_then(|text| text.parse::<i32>().ok());
    let pause = number(5).unwrap_or(0).unsigned_abs();
    let seconds = u64::from(number(1).unwrap_or(120).unsigned_abs());
    let size = number(2).zip(number(3));
    let weight = number(4).unwrap_or(if size.is_some() { 200 } else { 3000 });
    // SAFETY: tudo na mesma thread, com ponteiros de variáveis locais vivas em cada chamada.
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let class = WNDCLASSW {
            lpfnWndProc: Some(window),
            lpszClassName: w!("jogo"),
            ..WNDCLASSW::default()
        };
        RegisterClassW(&raw const class);
        let (width, height) =
            size.unwrap_or_else(|| (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)));
        let (extra, shown) = match size {
            Some(_) => (WS_EX_NOACTIVATE | WS_EX_APPWINDOW, WINDOW_STYLE::default()),
            None => (WINDOW_EX_STYLE::default(), WS_VISIBLE),
        };
        let handle = CreateWindowExW(
            extra,
            w!("jogo"),
            w!("Jogo simulado"),
            WS_POPUP | shown,
            0,
            0,
            width,
            height,
            None,
            None,
            None,
            None,
        )?;
        if size.is_some() {
            let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW;
            SetWindowPos(handle, Some(HWND_BOTTOM), 0, 0, 0, 0, flags)?;
        } else {
            let _ = SetForegroundWindow(handle);
        }
        let description = DXGI_SWAP_CHAIN_DESC {
            BufferCount: 3,
            BufferDesc: Common::DXGI_MODE_DESC {
                Width: width.cast_unsigned(),
                Height: height.cast_unsigned(),
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                ..Default::default()
            },
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
            OutputWindow: handle,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Windowed: true.into(),
            SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
            Flags: DXGI_SWAP_CHAIN_FLAG_ALLOW_TEARING.0.cast_unsigned(),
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
        let bytes = |blob: &ID3DBlob| {
            std::slice::from_raw_parts(blob.GetBufferPointer().cast::<u8>(), blob.GetBufferSize())
        };
        let (mut vertex, mut pixel, mut constants) = (None, None, None);
        let code = compile(s!("vs"), s!("vs_5_0"), weight)?;
        device.CreateVertexShader(bytes(&code), None, Some(&raw mut vertex))?;
        let code = compile(s!("ps"), s!("ps_5_0"), weight)?;
        device.CreatePixelShader(bytes(&code), None, Some(&raw mut pixel))?;
        let buffer = D3D11_BUFFER_DESC {
            ByteWidth: 16,
            BindFlags: D3D11_BIND_CONSTANT_BUFFER.0.cast_unsigned(),
            ..Default::default()
        };
        device.CreateBuffer(&raw const buffer, None, Some(&raw mut constants))?;
        let started = Instant::now();
        let (mut frames, mut lasted) = (0_u32, started);
        while started.elapsed() < Duration::from_secs(seconds) {
            let mut message = MSG::default();
            while PeekMessageW(&raw mut message, None, 0, 0, PM_REMOVE).as_bool() {
                if message.message == WM_KEYDOWN {
                    return Ok(());
                }
                DispatchMessageW(&raw const message);
            }
            let mut area = RECT::default();
            GetClientRect(handle, &raw mut area)?;
            let mut target = None;
            let image: ID3D11Texture2D = chain.GetBuffer(0)?;
            device.CreateRenderTargetView(&image, None, Some(&raw mut target))?;
            context.OMSetRenderTargets(Some(&[target]), None);
            #[allow(clippy::cast_precision_loss)]
            context.RSSetViewports(Some(&[D3D11_VIEWPORT {
                Width: area.right as f32,
                Height: area.bottom as f32,
                MaxDepth: 1.0,
                ..Default::default()
            }]));
            let time = [started.elapsed().as_secs_f32(), 0.0, 0.0, 0.0];
            let constants = constants.as_ref().unwrap();
            context.UpdateSubresource(constants, 0, None, time.as_ptr().cast(), 0, 0);
            context.PSSetConstantBuffers(0, Some(&[Some(constants.clone())]));
            context.VSSetShader(vertex.as_ref(), None);
            context.PSSetShader(pixel.as_ref(), None);
            context.IASetPrimitiveTopology(
                windows::Win32::Graphics::Direct3D::D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST,
            );
            context.Draw(3, 0);
            let how = if pause == 0 { DXGI_PRESENT_ALLOW_TEARING } else { DXGI_PRESENT(0) };
            chain.Present(pause, how).ok()?;
            frames += 1;
            if lasted.elapsed() >= Duration::from_secs(1) {
                println!("{:.1}", f64::from(frames) / lasted.elapsed().as_secs_f64());
                (frames, lasted) = (0, Instant::now());
            }
        }
        let _ = device.cast::<IDXGIDevice>();
    }
    Ok(())
}
