//! A chave de um servidor ou de uma pessoa, e o que o TLS precisa dela.

use std::sync::atomic::AtomicU64;
use std::sync::{Arc, Mutex, PoisonError};

use ::aws_lc_rs::digest::{SHA256, digest};
use ::aws_lc_rs::signature::{ED25519, Ed25519KeyPair, KeyPair, UnparsedPublicKey};
use bandolargo_protocol::{Linked, Mood, PublicKey};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::client::{AlwaysResolvesClientRawPublicKeys, ClientConfig};
use rustls::crypto::aws_lc_rs as crypto;
use rustls::crypto::{CryptoProvider, verify_tls13_signature_with_raw_key};
use rustls::pki_types::{
    CertificateDer, PrivatePkcs8KeyDer, ServerName, SubjectPublicKeyInfoDer, UnixTime,
};
use rustls::server::danger::{ClientCertVerified, ClientCertVerifier};
use rustls::server::{AlwaysResolvesServerRawPublicKeys, ServerConfig};
use rustls::sign::CertifiedKey;
use rustls::version::TLS13;
use rustls::{
    CertificateError, DigitallySignedStruct, DistinguishedName, Error, PeerIncompatible,
    SignatureScheme,
};

use crate::Result;

/// O que vem antes dos 32 bytes, nos formatos padrão de uma chave Ed25519.
const PRIVATE: [u8; 16] = [0x30, 0x2e, 2, 1, 0, 0x30, 5, 6, 3, 0x2b, 0x65, 0x70, 4, 0x22, 4, 0x20];
const PUBLIC: [u8; 12] = [0x30, 0x2a, 0x30, 5, 6, 3, 0x2b, 0x65, 0x70, 3, 0x21, 0];

/// SHA-256 em hexadecimal.
pub fn sha256(data: &[u8]) -> String {
    let mut hash = [0; 32];
    hash.copy_from_slice(digest(&SHA256, data).as_ref());
    PublicKey(hash).to_string()
}

pub struct Key {
    seed: [u8; 32],
    pair: Ed25519KeyPair,
    device: String,
    /// Vale também para quando a ligação cair e voltar.
    mood: Arc<Mutex<Mood>>,
    phrase: Arc<Mutex<String>>,
    linked: Arc<Mutex<Option<Arc<Linked>>>>,
    look: Arc<AtomicU64>,
    session: String,
}

impl Key {
    /// # Errors
    /// Quando o sistema não consegue sortear.
    pub fn random_seed() -> Result<[u8; 32]> {
        let mut seed = [0; 32];
        ::aws_lc_rs::rand::fill(&mut seed).map_err(|_| "sem números aleatórios")?;
        Ok(seed)
    }

    pub fn from_seed(seed: [u8; 32]) -> Option<Self> {
        let pair = Ed25519KeyPair::from_seed_unchecked(&seed).ok()?;
        Some(Self {
            seed,
            pair,
            device: String::new(),
            mood: Arc::default(),
            phrase: Arc::default(),
            linked: Arc::default(),
            look: Arc::default(),
            session: String::new(),
        })
    }

    /// Um segredo que só este computador tem. O servidor o reconhece.
    #[must_use]
    pub fn on_device(self, device: &str) -> Self {
        Self { device: device.to_owned(), ..self }
    }

    /// Como apareço nos servidores. Quem o guardar muda também o de uma ligação aberta.
    #[must_use]
    pub fn in_mood(self, mood: Mood) -> Self {
        Self { mood: Arc::new(Mutex::new(mood)), ..self }
    }

    /// A frase do meu perfil, do mesmo jeito.
    #[must_use]
    pub fn with_phrase(self, phrase: &str) -> Self {
        Self { phrase: Arc::new(Mutex::new(phrase.to_owned())), ..self }
    }

    pub(crate) const fn phrase(&self) -> &Arc<Mutex<String>> {
        &self.phrase
    }

    /// Este computador, se a conta tiver uma lista dos que podem usá-la.
    #[must_use]
    pub fn linked_by(self, linked: Option<Arc<Linked>>) -> Self {
        Self { linked: Arc::new(Mutex::new(linked)), ..self }
    }

    /// De quando é o meu perfil aqui.
    #[must_use]
    pub fn looking(self, at: u64) -> Self {
        Self { look: Arc::new(AtomicU64::new(at)), ..self }
    }

    /// Ver [`crate::Hello::session`].
    #[must_use]
    pub fn in_session(self, session: &str) -> Self {
        Self { session: session.to_owned(), ..self }
    }

    pub(crate) fn session(&self) -> &str {
        &self.session
    }

    pub(crate) const fn look(&self) -> &Arc<AtomicU64> {
        &self.look
    }

    pub(crate) const fn linked(&self) -> &Arc<Mutex<Option<Arc<Linked>>>> {
        &self.linked
    }

    pub(crate) const fn mood(&self) -> &Arc<Mutex<Mood>> {
        &self.mood
    }

    pub fn device(&self) -> &str {
        &self.device
    }

    pub fn public(&self) -> PublicKey {
        let mut key = [0; 32];
        key.copy_from_slice(self.pair.public_key().as_ref());
        PublicKey(key)
    }

    pub fn sign(&self, message: &[u8]) -> String {
        self.pair.sign(message).as_ref().iter().map(|byte| format!("{byte:02x}")).collect()
    }

    pub fn is_signed(key: PublicKey, message: &[u8], signature: &str) -> bool {
        let bytes = |at: usize| signature.get(2 * at..2 * at + 2);
        let bytes: Option<Vec<u8>> =
            (0..64).map(|at| u8::from_str_radix(bytes(at)?, 16).ok()).collect();
        signature.len() == 128
            && bytes.is_some_and(|signature| {
                UnparsedPublicKey::new(&ED25519, key.0).verify(message, &signature).is_ok()
            })
    }

    fn certified(&self) -> Result<Arc<CertifiedKey>> {
        let private = PrivatePkcs8KeyDer::from([&PRIVATE[..], &self.seed].concat());
        let public = CertificateDer::from([&PUBLIC[..], &self.public().0].concat());
        let key = crypto::sign::any_eddsa_type(&private)?;
        Ok(Arc::new(CertifiedKey::new(vec![public], key)))
    }

    /// O que [`crate::accept`] usa, uma vez para todas as ligações.
    ///
    /// # Errors
    /// Quando a chave não serve.
    pub fn server(&self) -> Result<Arc<ServerConfig>> {
        let provider = Arc::new(crypto::default_provider());
        let resolver = AlwaysResolvesServerRawPublicKeys::new(self.certified()?);
        let config = ServerConfig::builder_with_provider(provider.clone())
            .with_protocol_versions(&[&TLS13])?
            .with_client_cert_verifier(Arc::new(AnyKey { provider, met: Met::default() }))
            .with_cert_resolver(Arc::new(resolver));
        Ok(Arc::new(config))
    }

    /// `known` é a chave que este servidor já tinha. A que ele mostrar fica em `met`.
    pub(crate) fn client(&self, met: Met) -> Result<Arc<ClientConfig>> {
        let provider = Arc::new(crypto::default_provider());
        let resolver = AlwaysResolvesClientRawPublicKeys::new(self.certified()?);
        let mut config = ClientConfig::builder_with_provider(provider.clone())
            .with_protocol_versions(&[&TLS13])?
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(AnyKey { provider, met }))
            .with_client_cert_resolver(Arc::new(resolver));
        // Não conta a ninguém no caminho que nome a pessoa digitou.
        config.enable_sni = false;
        Ok(Arc::new(config))
    }
}

/// A chave esperada do outro lado, se já se conhecem, e a que ele mostrou.
#[derive(Debug, Clone, Default)]
pub struct Met {
    pub known: Option<PublicKey>,
    pub shown: Arc<Mutex<Option<PublicKey>>>,
}

pub(crate) fn key_of(spki: &[u8]) -> Option<PublicKey> {
    Some(PublicKey(spki.strip_prefix(&PUBLIC)?.try_into().ok()?))
}

/// Aceita qualquer chave Ed25519 que o outro lado prove ter. Quem ele é, decide-se depois.
#[derive(Debug)]
struct AnyKey {
    provider: Arc<CryptoProvider>,
    met: Met,
}

impl AnyKey {
    fn check(&self, spki: &CertificateDer<'_>) -> std::result::Result<(), Error> {
        let key = key_of(spki).ok_or(Error::InvalidCertificate(CertificateError::BadEncoding))?;
        *self.met.shown.lock().unwrap_or_else(PoisonError::into_inner) = Some(key);
        if self.met.known.is_some_and(|known| known != key) {
            let error = CertificateError::ApplicationVerificationFailure;
            return Err(Error::InvalidCertificate(error));
        }
        Ok(())
    }

    fn verify(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        signed: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, Error> {
        let spki = SubjectPublicKeyInfoDer::from(cert.as_ref());
        let known = &self.provider.signature_verification_algorithms;
        verify_tls13_signature_with_raw_key(message, &spki, signed, known)
    }
}

/// O TLS 1.2 não tem como levar só a chave, e nunca é oferecido.
const fn too_old() -> Error {
    Error::PeerIncompatible(PeerIncompatible::Tls12NotOffered)
}

impl ServerCertVerifier for AnyKey {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _: &[CertificateDer<'_>],
        _: &ServerName<'_>,
        _: &[u8],
        _: UnixTime,
    ) -> std::result::Result<ServerCertVerified, Error> {
        self.check(end_entity).map(|()| ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        _: &[u8],
        _: &CertificateDer<'_>,
        _: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, Error> {
        Err(too_old())
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        signed: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, Error> {
        self.verify(message, cert, signed)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        vec![SignatureScheme::ED25519]
    }

    fn requires_raw_public_keys(&self) -> bool {
        true
    }
}

impl ClientCertVerifier for AnyKey {
    fn root_hint_subjects(&self) -> &[DistinguishedName] {
        &[]
    }

    fn verify_client_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _: &[CertificateDer<'_>],
        _: UnixTime,
    ) -> std::result::Result<ClientCertVerified, Error> {
        self.check(end_entity).map(|()| ClientCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        _: &[u8],
        _: &CertificateDer<'_>,
        _: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, Error> {
        Err(too_old())
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        signed: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, Error> {
        self.verify(message, cert, signed)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        vec![SignatureScheme::ED25519]
    }

    fn requires_raw_public_keys(&self) -> bool {
        true
    }
}
