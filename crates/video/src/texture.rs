//! Textura compartilhada entre a captura (Direct3D 11) e a janela (Direct3D 12).
//!
//! A captura copia o quadro dentro da placa e espera a cópia terminar antes de publicar.
//! A janela segura o `Arc` até a placa acabar de ler. Assim ninguém escreve no que o outro lê.
//!
#![allow(unsafe_code)]

use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use windows::Win32::Foundation::{GENERIC_ALL, HANDLE, WAIT_OBJECT_0};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_RENDER_TARGET, D3D11_BIND_SHADER_RESOURCE, D3D11_FENCE_FLAG_SHARED,
    D3D11_RESOURCE_MISC_SHARED, D3D11_RESOURCE_MISC_SHARED_NTHANDLE, D3D11_TEXTURE2D_DESC,
    D3D11_USAGE_DEFAULT, ID3D11Device, ID3D11Device1, ID3D11Device5, ID3D11DeviceContext,
    ID3D11DeviceContext4, ID3D11Fence, ID3D11Texture2D,
};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC};
use windows::Win32::Graphics::Dxgi::IDXGIResource1;
use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};
use windows::core::{Error, Interface, PCWSTR, Result};

/// Um na tela, um publicado, um sendo escrito e um de folga.
const RING_SIZE: usize = 4;
/// Várias sendo escritas ao mesmo tempo, com a janela também atrasada pela placa.
const LONG_RING: usize = 8;
const TIMEOUT_MS: u32 = 1000;

/// Referência a uma textura da captura que outro dispositivo pode abrir.
#[derive(Debug)]
pub struct SharedTexture {
    pub id: u64,
    handle: OwnedHandle,
}

impl SharedTexture {
    /// A mesma textura, em outro dispositivo da mesma placa.
    pub fn open_on(&self, device: &ID3D11Device) -> Result<ID3D11Texture2D> {
        let device: ID3D11Device1 = device.cast()?;
        // SAFETY: o identificador fica aberto enquanto `self` existir.
        unsafe { device.OpenSharedResource1(HANDLE(self.handle.as_raw_handle())) }
    }
}

struct Slot {
    texture: ID3D11Texture2D,
    shared: Arc<SharedTexture>,
}

/// Conjunto de texturas reutilizadas pela captura.
pub struct TextureRing {
    device: ID3D11Device,
    pub marks: Marks,
    size: (u32, u32),
    slots: Vec<Slot>,
    most: usize,
}

impl TextureRing {
    pub fn new(device: &ID3D11Device, context: &ID3D11DeviceContext) -> Result<Self> {
        let marks = Marks::new(device, context)?;
        let (size, slots, most) = ((0, 0), Vec::new(), RING_SIZE);
        Ok(Self { device: device.clone(), marks, size, slots, most })
    }

    /// Para quem pede a imagem seguinte sem esperar a anterior.
    pub fn long(device: &ID3D11Device, context: &ID3D11DeviceContext) -> Result<Self> {
        Ok(Self { most: LONG_RING, ..Self::new(device, context)? })
    }

    /// Entrega uma textura livre para `draw` preencher e espera a placa terminar.
    pub fn write(
        &mut self,
        size: (u32, u32),
        draw: impl FnOnce(&ID3D11Texture2D) -> Result<()>,
    ) -> Result<Option<Arc<SharedTexture>>> {
        let Some((texture, end)) = self.write_later(size, draw)? else { return Ok(None) };
        end.wait()?;
        Ok(Some(texture))
    }

    /// Como [`Self::write`], sem esperar: a textura só vale depois de `End`. Com um jogo usando a
    /// placa inteira, a espera passa de 60 ms.
    pub fn write_later(
        &mut self,
        size: (u32, u32),
        draw: impl FnOnce(&ID3D11Texture2D) -> Result<()>,
    ) -> Result<Option<(Arc<SharedTexture>, End)>> {
        if self.size != size {
            self.slots.clear();
            self.size = size;
        }
        // Só o próprio anel guarda a referência: a janela já terminou com ela.
        let free = self.slots.iter_mut().position(|slot| Arc::get_mut(&mut slot.shared).is_some());
        let index = match free {
            Some(index) => index,
            None if self.slots.len() < self.most => {
                self.slots.push(self.create_slot()?);
                self.slots.len() - 1
            }
            None => return Ok(None),
        };
        draw(&self.slots[index].texture)?;
        Ok(Some((self.slots[index].shared.clone(), self.marks.end()?)))
    }

    fn create_slot(&self) -> Result<Slot> {
        let description = D3D11_TEXTURE2D_DESC {
            Width: self.size.0,
            Height: self.size.1,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: (D3D11_BIND_SHADER_RESOURCE.0 | D3D11_BIND_RENDER_TARGET.0) as u32,
            CPUAccessFlags: 0,
            MiscFlags: (D3D11_RESOURCE_MISC_SHARED.0 | D3D11_RESOURCE_MISC_SHARED_NTHANDLE.0)
                as u32,
        };
        let mut texture = None;
        // SAFETY: a descrição é válida durante a chamada e o resultado é conferido.
        unsafe { self.device.CreateTexture2D(&description, None, Some(&mut texture))? };
        let texture = texture.ok_or_else(Error::empty)?;
        let resource: IDXGIResource1 = texture.cast()?;
        // SAFETY: a textura foi criada para compartilhamento. O identificador novo é só nosso.
        let handle = unsafe {
            let handle = resource.CreateSharedHandle(None, GENERIC_ALL.0, PCWSTR::null())?;
            OwnedHandle::from_raw_handle(handle.0)
        };
        static NEXT_ID: AtomicU64 = AtomicU64::new(1);
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        Ok(Slot { texture, shared: Arc::new(SharedTexture { id, handle }) })
    }
}

/// Marca, na fila da placa, até onde ela já trabalhou.
pub struct Marks {
    context: ID3D11DeviceContext4,
    fence: ID3D11Fence,
    value: u64,
}

impl Marks {
    pub fn new(device: &ID3D11Device, context: &ID3D11DeviceContext) -> Result<Self> {
        let device: ID3D11Device5 = device.cast()?;
        let mut fence: Option<ID3D11Fence> = None;
        // SAFETY: `fence` recebe a interface pedida e é conferida abaixo.
        unsafe { device.CreateFence(0, D3D11_FENCE_FLAG_SHARED, &mut fence)? };
        Ok(Self { context: context.cast()?, fence: fence.ok_or_else(Error::empty)?, value: 0 })
    }

    /// O fim de tudo o que foi pedido até aqui.
    pub fn end(&mut self) -> Result<End> {
        self.value += 1;
        // SAFETY: a cerca é do mesmo dispositivo que o contexto.
        unsafe {
            self.context.Signal(&self.fence, self.value)?;
            self.context.Flush();
        }
        Ok(End { fence: self.fence.clone(), value: self.value })
    }

    /// A mesma marca, para outro dispositivo da mesma placa esperar.
    pub fn open_on(&self, device: &ID3D11Device) -> Result<ID3D11Fence> {
        let device: ID3D11Device5 = device.cast()?;
        let mut fence: Option<ID3D11Fence> = None;
        // SAFETY: o identificador é só nosso, e fecha depois que o outro dispositivo abriu o dele.
        unsafe {
            let handle = self.fence.CreateSharedHandle(None, GENERIC_ALL.0, PCWSTR::null())?;
            let handle = OwnedHandle::from_raw_handle(handle.0);
            device.OpenSharedFence(HANDLE(handle.as_raw_handle()), &mut fence)?;
        }
        fence.ok_or_else(Error::empty)
    }
}

/// O instante em que a placa termina um trabalho.
pub struct End {
    fence: ID3D11Fence,
    pub value: u64,
}

impl End {
    pub fn wait(&self) -> Result<()> {
        // SAFETY: o evento vive até o fim da espera, e a cerca, tanto quanto `self`.
        let result = unsafe {
            if self.fence.GetCompletedValue() >= self.value {
                return Ok(());
            }
            let event = CreateEventW(None, false, false, PCWSTR::null())?;
            let event = OwnedHandle::from_raw_handle(event.0);
            let raw = HANDLE(event.as_raw_handle());
            self.fence.SetEventOnCompletion(self.value, raw)?;
            WaitForSingleObject(raw, TIMEOUT_MS)
        };
        if result == WAIT_OBJECT_0 { Ok(()) } else { Err(Error::from_thread()) }
    }
}

/// Abre a textura da captura no dispositivo da janela.
///
/// Devolve `None` se a janela não usa Direct3D 12 ou está em outra placa.
pub fn import(
    device: &wgpu::Device,
    _: &wgpu::Queue,
    shared: &SharedTexture,
    size: wgpu::Extent3d,
) -> Option<wgpu::Texture> {
    use windows_wgpu::Win32::Foundation::HANDLE;
    use windows_wgpu::Win32::Graphics::Direct3D12::ID3D12Resource;

    let format = wgpu::TextureFormat::Bgra8Unorm;
    let dimension = wgpu::TextureDimension::D2;
    let mut resource: Option<ID3D12Resource> = None;
    // SAFETY: o dispositivo só é usado durante a chamada. O identificador está aberto e o
    // Direct3D recusa, com erro, o que não puder abrir.
    unsafe {
        let hal = device.as_hal::<wgpu::hal::api::Dx12>()?;
        let handle = HANDLE(shared.handle.as_raw_handle());
        hal.raw_device().OpenSharedHandle(handle, &mut resource).ok()?;
    }
    // SAFETY: `create_slot` criou a textura com este formato, tamanho, um nível e uma amostra.
    unsafe {
        let texture =
            wgpu::hal::dx12::Device::texture_from_raw(resource?, format, dimension, size, 1, 1);
        Some(device.create_texture_from_hal::<wgpu::hal::api::Dx12>(
            texture,
            &wgpu::TextureDescriptor {
                label: Some("tela: textura compartilhada"),
                size,
                mip_level_count: 1,
                sample_count: 1,
                dimension,
                format,
                usage: wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            },
        ))
    }
}

/// Nada a fazer: a textura é a mesma da captura.
pub const fn refresh(_: &wgpu::Queue, _: &wgpu::Texture, _: &SharedTexture) {}

/// Identifica a placa usada pela janela, se ela usa Direct3D 12.
pub fn adapter(device: &wgpu::Device) -> Option<i64> {
    // SAFETY: consulta sem guardar o dispositivo.
    let luid = unsafe { device.as_hal::<wgpu::hal::api::Dx12>()?.raw_device().GetAdapterLuid() };
    Some((i64::from(luid.HighPart) << 32) | i64::from(luid.LowPart))
}
