//! Imagem do monitor pela duplicação da área de trabalho, para o Windows 10.
//!
//! Lá, a captura comum desenha uma borda amarela que nenhum programa consegue tirar. Esta não
//! desenha nada, mas só mostra o monitor inteiro e deixa o ponteiro do mouse por nossa conta.
#![allow(unsafe_code)]

use std::ffi::c_void;
use std::thread;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::E_ACCESSDENIED;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_RENDER_TARGET, D3D11_BIND_SHADER_RESOURCE, D3D11_RESOURCE_MISC_GDI_COMPATIBLE,
    D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT, ID3D11Texture2D,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_MODE_ROTATION_IDENTITY, DXGI_MODE_ROTATION_UNSPECIFIED,
    DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, DXGI_ERROR_ACCESS_LOST, DXGI_ERROR_INVALID_CALL, DXGI_ERROR_WAIT_TIMEOUT,
    DXGI_OUTDUPL_FRAME_INFO, IDXGIAdapter1, IDXGIFactory1, IDXGIOutput1, IDXGIOutputDuplication,
    IDXGISurface1,
};
use windows::Win32::Graphics::Gdi::{DeleteObject, HMONITOR};
use windows::Win32::UI::WindowsAndMessaging::{
    CURSOR_SHOWING, CURSORINFO, DI_NORMAL, DrawIconEx, GetCursorInfo, GetIconInfo, HCURSOR,
    ICONINFO,
};
use windows::core::{Error, Interface};

use crate::Result;
use crate::capture::Device;
use crate::gpu::{card_of, create_device};

/// Espera por uma mudança na tela.
const TIMEOUT_MS: u32 = 50;
/// Trocar de resolução ou entrar em tela cheia derruba a duplicação por um instante.
const RETRY: Duration = Duration::from_millis(100);
const GIVE_UP: Duration = Duration::from_secs(20);

/// O monitor, sendo copiado.
pub struct Duplicate {
    monitor: isize,
    pub device: Device,
    output: IDXGIOutput1,
    source: Option<IDXGIOutputDuplication>,
    /// A tela sem o ponteiro, e com ele.
    clean: Option<ID3D11Texture2D>,
    drawn: Option<ID3D11Texture2D>,
    /// A primeira notícia costuma ser só do ponteiro, com a imagem ainda vazia.
    is_empty: bool,
    /// Perdida quantas vezes seguidas, sem nenhuma imagem no meio.
    losses: u32,
    size: (u32, u32),
    origin: (i32, i32),
    pointer: Pointer,
}

/// O ponteiro do mouse como está agora.
#[derive(Default, Clone, Copy, PartialEq)]
struct Pointer {
    /// O Windows o desenha por fora da imagem.
    is_apart: bool,
    shape: isize,
    at: (i32, i32),
    /// Ponto dele que marca a posição.
    spot: (i32, i32),
}

fn monitor_output(monitor: isize) -> Result<(IDXGIAdapter1, IDXGIOutput1)> {
    // SAFETY: percorre placas e monitores até o Windows avisar que acabaram.
    unsafe {
        let factory: IDXGIFactory1 = CreateDXGIFactory1()?;
        for card in (0..).map_while(|index| factory.EnumAdapters1(index).ok()) {
            for output in (0..).map_while(|index| card.EnumOutputs(index).ok()) {
                if output.GetDesc()?.Monitor == HMONITOR(monitor as *mut c_void) {
                    return Ok((card, output.cast()?));
                }
            }
        }
    }
    Err("o monitor não existe mais".into())
}

impl Duplicate {
    pub fn open(monitor: isize) -> Result<Self> {
        let (card, output) = monitor_output(monitor)?;
        // SAFETY: consultas aos próprios objetos.
        let (luid, about) = unsafe { (card.GetDesc1()?.AdapterLuid, output.GetDesc()?) };
        // Um monitor girado chega deitado. Ele fica com a captura comum.
        if ![DXGI_MODE_ROTATION_IDENTITY, DXGI_MODE_ROTATION_UNSPECIFIED].contains(&about.Rotation)
        {
            return Err("monitor girado".into());
        }
        let luid = (i64::from(luid.HighPart) << 32) | i64::from(luid.LowPart);
        let device = create_device(Some(luid))?;
        debug_assert_eq!(card_of(&device.0).ok(), Some(luid));
        let area = about.DesktopCoordinates;
        let mut duplicate = Self {
            monitor,
            device,
            output,
            source: None,
            clean: None,
            drawn: None,
            is_empty: true,
            losses: 0,
            size: (0, 0),
            origin: (area.left, area.top),
            pointer: Pointer::default(),
        };
        duplicate.connect()?;
        Ok(duplicate)
    }

    pub const fn size(&self) -> (u32, u32) {
        self.size
    }

    fn connect(&mut self) -> Result<()> {
        // Só pode haver uma por vez neste dispositivo.
        self.source = None;
        // SAFETY: o dispositivo é da placa deste monitor.
        let source = unsafe { self.output.DuplicateOutput(&self.device.0)? };
        // SAFETY: consulta ao próprio objeto.
        let mode = unsafe { source.GetDesc() }.ModeDesc;
        let size = (mode.Width, mode.Height);
        if size != self.size || self.clean.is_none() {
            self.size = size;
            self.clean = Some(self.texture(0)?);
            self.is_empty = true;
            // O ponteiro é desenhado pelo Windows, do mesmo jeito que na tela.
            self.drawn = Some(self.texture(D3D11_RESOURCE_MISC_GDI_COMPATIBLE.0.cast_unsigned())?);
        }
        self.source = Some(source);
        Ok(())
    }

    fn texture(&self, misc: u32) -> Result<ID3D11Texture2D> {
        let about = D3D11_TEXTURE2D_DESC {
            Width: self.size.0,
            Height: self.size.1,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0).cast_unsigned(),
            CPUAccessFlags: 0,
            MiscFlags: misc,
        };
        let mut texture = None;
        // SAFETY: a descrição vive durante a chamada e o resultado é conferido.
        unsafe { self.device.0.CreateTexture2D(&raw const about, None, Some(&raw mut texture))? };
        Ok(texture.ok_or_else(Error::empty)?)
    }

    /// Conecta de novo depois de uma troca de modo, ou desiste.
    pub fn recover(&mut self, stop: impl Fn() -> bool) -> Result<()> {
        let started = Instant::now();
        self.losses += 1;
        if self.losses > 1 {
            // Enquanto um jogo troca a resolução, o Windows aceita abrir de novo e derruba em
            // seguida. Sem pausa, seriam milhares de tentativas por segundo, todas na placa.
            thread::sleep(RETRY);
        }
        loop {
            // O monitor pode ter mudado de lugar, ou sumido.
            let again = monitor_output(self.monitor).and_then(|(_, output)| {
                // SAFETY: consulta ao próprio objeto.
                let area = unsafe { output.GetDesc()? }.DesktopCoordinates;
                self.origin = (area.left, area.top);
                self.output = output;
                self.connect()
            });
            match again {
                Ok(()) => return Ok(()),
                Err(error) if started.elapsed() > GIVE_UP || stop() => return Err(error),
                Err(_) => thread::sleep(RETRY),
            }
        }
    }

    /// Espera a tela ou o ponteiro mudar. `None` quando nada mudou, ou quando é preciso
    /// [`Self::recover`], que o segundo valor avisa.
    pub fn next(&mut self) -> Result<(Option<ID3D11Texture2D>, bool)> {
        let (Some(source), Some(clean), Some(drawn)) = (&self.source, &self.clean, &self.drawn)
        else {
            return Ok((None, true));
        };
        let (mut info, mut resource) = (DXGI_OUTDUPL_FRAME_INFO::default(), None);
        // SAFETY: os destinos vivem durante a chamada. A imagem só é lida até `ReleaseFrame`, e a
        // cópia já está na fila da placa quando ela é devolvida.
        unsafe {
            match source.AcquireNextFrame(TIMEOUT_MS, &raw mut info, &raw mut resource) {
                Ok(()) => self.losses = 0,
                Err(error) if error.code() == DXGI_ERROR_WAIT_TIMEOUT => return Ok((None, false)),
                Err(error)
                    if [DXGI_ERROR_ACCESS_LOST, DXGI_ERROR_INVALID_CALL, E_ACCESSDENIED]
                        .contains(&error.code()) =>
                {
                    return Ok((None, true));
                }
                Err(error) => return Err(error.into()),
            }
            let has_changed = info.LastPresentTime != 0;
            if has_changed && let Some(resource) = resource {
                self.device.1.CopyResource(clean, &resource.cast::<ID3D11Texture2D>()?);
                self.is_empty = false;
            }
            source.ReleaseFrame()?;
            if info.LastMouseUpdateTime != 0 {
                self.pointer.is_apart = info.PointerPosition.Visible.as_bool();
            }
            let now = self.pointer.now();
            let before = std::mem::replace(&mut self.pointer, now);
            if self.is_empty || !has_changed && before == self.pointer {
                return Ok((None, false));
            }
            if self.pointer.shape == 0 {
                return Ok((Some(clean.clone()), false));
            }
            self.device.1.CopyResource(drawn, clean);
            // Sem o ponteiro a imagem ainda serve.
            let _ = self.pointer.draw(drawn, self.origin);
            Ok((Some(drawn.clone()), false))
        }
    }
}

impl Pointer {
    fn now(self) -> Self {
        let mut info = CURSORINFO {
            cbSize: u32::try_from(size_of::<CURSORINFO>()).unwrap_or(0),
            ..CURSORINFO::default()
        };
        // SAFETY: a estrutura informa o próprio tamanho.
        let is_known = unsafe { GetCursorInfo(&raw mut info) }.is_ok();
        let hidden = Self { is_apart: self.is_apart, ..Self::default() };
        if !is_known || !self.is_apart || info.flags != CURSOR_SHOWING {
            return hidden;
        }
        let shape = info.hCursor.0 as isize;
        // Pedir o ponto certo copia as imagens dele: só quando a forma muda.
        let spot = if shape == self.shape { Some(self.spot) } else { spot_of(info.hCursor) };
        let at = (info.ptScreenPos.x, info.ptScreenPos.y);
        spot.map_or(hidden, |spot| Self { shape, at, spot, ..self })
    }

    fn draw(self, target: &ID3D11Texture2D, origin: (i32, i32)) -> Result<()> {
        let surface: IDXGISurface1 = target.cast()?;
        let at = (self.at.0 - self.spot.0 - origin.0, self.at.1 - self.spot.1 - origin.1);
        // SAFETY: a textura foi criada para o desenho do Windows, e ele acaba em `ReleaseDC`.
        unsafe {
            let dc = surface.GetDC(false)?;
            let shape = HCURSOR(self.shape as *mut c_void).into();
            let drawn = DrawIconEx(dc, at.0, at.1, shape, 0, 0, 0, None, DI_NORMAL);
            surface.ReleaseDC(None)?;
            Ok(drawn?)
        }
    }
}

fn spot_of(shape: HCURSOR) -> Option<(i32, i32)> {
    let mut info = ICONINFO::default();
    // SAFETY: o destino vive durante a chamada. As duas imagens devolvidas são só nossas.
    unsafe {
        GetIconInfo(shape.into(), &raw mut info).ok()?;
        for image in [info.hbmMask, info.hbmColor] {
            if !image.is_invalid() {
                let _ = DeleteObject(image.into());
            }
        }
    }
    Some((info.xHotspot.cast_signed(), info.yHotspot.cast_signed()))
}

#[cfg(test)]
mod tests {
    use windows::Win32::Graphics::Direct3D11::{
        D3D11_CPU_ACCESS_READ, D3D11_MAP_READ, D3D11_MAPPED_SUBRESOURCE, D3D11_USAGE_STAGING,
    };

    use super::*;
    use crate::SourceId;
    use crate::sources::list;

    fn pixels(copy: &Duplicate, texture: &ID3D11Texture2D) -> Vec<[u8; 3]> {
        let mut about = D3D11_TEXTURE2D_DESC::default();
        let mut readable = None;
        // SAFETY: a memória mapeada tem todas as linhas e só é lida até `Unmap`.
        unsafe {
            texture.GetDesc(&raw mut about);
            (about.Usage, about.BindFlags, about.MiscFlags) = (D3D11_USAGE_STAGING, 0, 0);
            about.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0.cast_unsigned();
            let (device, context) = &copy.device;
            device.CreateTexture2D(&raw const about, None, Some(&raw mut readable)).unwrap();
            let readable = readable.unwrap();
            context.CopyResource(&readable, texture);
            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
            context.Map(&readable, 0, D3D11_MAP_READ, 0, Some(&raw mut mapped)).unwrap();
            let mut all = Vec::new();
            for line in 0..about.Height as usize {
                let start = mapped.pData.cast::<u8>().add(line * mapped.RowPitch as usize);
                let row = std::slice::from_raw_parts(start, about.Width as usize * 4);
                all.extend(row.as_chunks::<4>().0.iter().map(|[b, g, r, _]| [*b, *g, *r]));
            }
            context.Unmap(&readable, 0);
            all
        }
    }

    /// Nada é gravado: só se comparam as duas imagens na memória.
    #[test]
    #[ignore = "olha a tela deste computador"]
    fn the_screen_comes_whole_and_with_the_pointer() {
        let mut seen = 0;
        for source in list() {
            if let SourceId::Monitor(id) = source.id {
                seen += 1;
                check(id, source.size);
            }
        }
        assert!(seen > 0);
    }

    fn check(id: isize, size: (u32, u32)) {
        let mut copy = Duplicate::open(id).unwrap();
        assert_eq!(copy.size(), size);
        let started = Instant::now();
        let picture = loop {
            assert!(started.elapsed() < Duration::from_secs(5), "nenhuma imagem");
            if let (Some(picture), _) = copy.next().unwrap() {
                break picture;
            }
        };
        let clean = pixels(&copy, copy.clean.as_ref().unwrap());
        assert!(clean.iter().any(|pixel| *pixel != clean[0]), "tela de uma cor só");
        let drawn = pixels(&copy, &picture);
        let pointer = copy.pointer;
        let width = size.0 as usize;
        let changed = clean.iter().zip(&drawn).enumerate().filter(|(_, (a, b))| a != b);
        let changed: Vec<_> = changed.map(|(at, _)| (at % width, at / width)).collect();
        println!(
            "{size:?}, ponteiro {:?} {:?}, {} pontos",
            pointer.is_apart,
            pointer.at,
            changed.len()
        );
        if pointer.shape != 0 {
            assert!(!changed.is_empty(), "o ponteiro não apareceu");
            let x = pointer.at.0 - copy.origin.0;
            let y = pointer.at.1 - copy.origin.1;
            let is_near = |(a, b): &(usize, usize)| {
                (*a as i32 - x).abs() < 130 && (*b as i32 - y).abs() < 130
            };
            assert!(changed.iter().all(is_near), "mudou longe do ponteiro");
        }
    }
}
