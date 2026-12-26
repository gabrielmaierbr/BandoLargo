//! Webcam.

use std::sync::mpsc::channel;
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use block2::RcBlock;
use dispatch2::DispatchQueue;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Bool, ProtocolObject};
use objc2::{AnyThread, DefinedClass, define_class, msg_send};
use objc2_av_foundation::{
    AVAuthorizationStatus, AVCaptureConnection, AVCaptureDevice, AVCaptureDeviceInput,
    AVCaptureOutput, AVCaptureSession, AVCaptureVideoDataOutput,
    AVCaptureVideoDataOutputSampleBufferDelegate, AVMediaTypeVideo,
};
use objc2_core_media::{CMSampleBuffer, CMTime, CMVideoFormatDescriptionGetDimensions};
use objc2_core_video::{kCVPixelBufferPixelFormatTypeKey, kCVPixelFormatType_32BGRA};
use objc2_foundation::{NSDictionary, NSNumber, NSObject, NSObjectProtocol, NSString};

use crate::{Image, with_image};

/// Uma câmera do computador.
#[derive(Debug, Clone)]
pub struct Eye {
    pub id: String,
    pub name: String,
}

type OnImage = Box<dyn FnMut(Image<'_>) + Send>;

define_class!(
    #[unsafe(super(NSObject))]
    #[name = "NekoyobuCamera"]
    #[ivars = Mutex<OnImage>]
    struct Taker;

    unsafe impl NSObjectProtocol for Taker {}

    unsafe impl AVCaptureVideoDataOutputSampleBufferDelegate for Taker {
        #[unsafe(method(captureOutput:didOutputSampleBuffer:fromConnection:))]
        unsafe fn took(
            &self,
            _: &AVCaptureOutput,
            sample: &CMSampleBuffer,
            _: &AVCaptureConnection,
        ) {
            let mut see = self.ivars().lock().unwrap_or_else(PoisonError::into_inner);
            with_image(sample, &mut *see);
        }
    }
);

impl Taker {
    fn new(see: OnImage) -> Retained<Self> {
        let this = Self::alloc().set_ivars(Mutex::new(see));
        // SAFETY: o começo comum de um objeto.
        unsafe { msg_send![super(this), init] }
    }
}

pub fn eyes() -> Vec<Eye> {
    // SAFETY: só leituras.
    unsafe {
        let Some(kind) = AVMediaTypeVideo else { return Vec::new() };
        #[allow(deprecated)]
        // A que a substitui pede a lista de tipos de câmera, que cresce a cada ano.
        let all = AVCaptureDevice::devicesWithMediaType(kind);
        let eye = |device: Retained<AVCaptureDevice>| Eye {
            id: device.uniqueID().to_string(),
            name: device.localizedName().to_string(),
        };
        all.iter().map(eye).collect()
    }
}

/// A pessoa deixou usar a câmera. Na primeira vez, o sistema pergunta, e isto espera a resposta.
fn is_allowed() -> bool {
    // SAFETY: o bloco vive até ser chamado.
    unsafe {
        let Some(kind) = AVMediaTypeVideo else { return false };
        match AVCaptureDevice::authorizationStatusForMediaType(kind) {
            AVAuthorizationStatus::Authorized => true,
            AVAuthorizationStatus::NotDetermined => {
                let (sender, answer) = channel();
                let done = RcBlock::new(move |yes: Bool| {
                    let _ = sender.send(yes.as_bool());
                });
                AVCaptureDevice::requestAccessForMediaType_completionHandler(kind, &done);
                answer.recv_timeout(Duration::from_secs(120)).unwrap_or(false)
            }
            _ => false,
        }
    }
}

/// Por que uma câmera não abriu.
#[derive(Debug)]
pub enum Trouble {
    Blocked,
    Gone,
    Failed(String),
}

/// Câmera ligada. Descartar a desliga. Fica na thread que a abriu.
pub struct Lens {
    session: Retained<AVCaptureSession>,
    device: Retained<AVCaptureDevice>,
    _taker: Retained<Taker>,
}

impl Lens {
    /// `height` e `fps`: o que se quer. Vale o formato mais próximo que a câmera tiver.
    ///
    /// # Errors
    /// Quando a pessoa não deixa, ou a câmera sumiu.
    pub fn open(
        id: &str,
        (height, fps): (u32, u32),
        on_image: impl FnMut(Image<'_>) + Send + 'static,
    ) -> Result<Self, Trouble> {
        if !is_allowed() {
            return Err(Trouble::Blocked);
        }
        let failed = |error: Retained<objc2_foundation::NSError>| {
            Trouble::Failed(error.localizedDescription().to_string())
        };
        // SAFETY: objetos novos, usados só por esta thread.
        unsafe {
            let device = AVCaptureDevice::deviceWithUniqueID(&NSString::from_str(id));
            let device = device.ok_or(Trouble::Gone)?;
            let input =
                AVCaptureDeviceInput::deviceInputWithDevice_error(&device).map_err(failed)?;
            let session = AVCaptureSession::new();
            session.beginConfiguration();
            if !session.canAddInput(&input) {
                return Err(Trouble::Failed("a câmera não aceita outro programa".into()));
            }
            session.addInput(&input);
            let output = AVCaptureVideoDataOutput::new();
            output.setAlwaysDiscardsLateVideoFrames(true);
            let format = NSNumber::new_u32(kCVPixelFormatType_32BGRA);
            let format: Retained<AnyObject> = Retained::cast_unchecked(format);
            // O nome da opção é o mesmo objeto nas duas bibliotecas.
            let name = &*std::ptr::from_ref(kCVPixelBufferPixelFormatTypeKey).cast::<NSString>();
            output.setVideoSettings(Some(&NSDictionary::from_retained_objects(&[name], &[format])));
            let taker = Taker::new(Box::new(on_image));
            let queue = DispatchQueue::new("nekoyobu.camera", None);
            output.setSampleBufferDelegate_queue(
                Some(ProtocolObject::from_ref(&*taker)),
                Some(&queue),
            );
            if !session.canAddOutput(&output) {
                return Err(Trouble::Failed("a câmera não entrega imagem".into()));
            }
            session.addOutput(&output);
            session.commitConfiguration();
            tune(&device, height, fps);
            session.startRunning();
            Ok(Self { session, device, _taker: taker })
        }
    }

    pub fn is_there(&self) -> bool {
        // SAFETY: só leituras.
        unsafe { self.session.isRunning() && self.device.isConnected() }
    }
}

impl Drop for Lens {
    fn drop(&mut self) {
        // SAFETY: parar mais de uma vez não faz nada.
        unsafe { self.session.stopRunning() };
    }
}

/// Escolhe o formato da câmera: o ritmo vale mais que o tamanho.
unsafe fn tune(device: &AVCaptureDevice, height: u32, fps: u32) {
    // SAFETY: a câmera fica presa enquanto muda.
    unsafe {
        let distance = |format: &objc2_av_foundation::AVCaptureDeviceFormat| {
            let size = CMVideoFormatDescriptionGetDimensions(&format.formatDescription());
            let ranges = format.videoSupportedFrameRateRanges();
            let fastest = ranges.iter().map(|range| range.maxFrameRate()).fold(0.0, f64::max);
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let missing = (f64::from(fps) - fastest).max(0.0).round() as u32;
            (missing, i64::from(size.height).abs_diff(i64::from(height)))
        };
        let formats = device.formats();
        let Some(best) = formats.iter().min_by_key(|format| distance(format)) else { return };
        if device.lockForConfiguration().is_err() {
            return;
        }
        device.setActiveFormat(&best);
        if distance(&best).0 == 0 {
            let pace = CMTime::new(1, i32::try_from(fps).unwrap_or(30).max(1));
            device.setActiveVideoMinFrameDuration(pace);
        }
        device.unlockForConfiguration();
    }
}
