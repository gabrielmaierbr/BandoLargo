//! Fotos de perfil: a minha, já pequena para mandar, e as de quem está na sala.
//!
//! Uma foto animada vai em duas versões: a parada, que todas as versões do programa mostram, e
//! os quadros, cada um em JPEG, em um formato só nosso.

use std::collections::HashMap;
use std::hash::Hash;
use std::ops::RangeInclusive;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError, Weak};
use std::time::{Duration, Instant};

use iced::Rectangle;
use iced::widget::image::Handle;
use image::RgbaImage;
use image::imageops::{self, FilterType};
use nekoyobu_hub::Sign;
use nekoyobu_network::{
    GAME_ICON, Look, MOST_MOTION, MOST_PHOTO, PeerId, Person, Photo, PublicKey,
};

use crate::pictures::{self, Film, Reel};

/// O que se aceita de outra pessoa.
const LARGEST: u32 = 512;

/// O feitio do recorte.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Shape {
    /// A foto.
    #[default]
    Square,
    /// A imagem que fica atrás dela no perfil, e a do alto de um servidor.
    Wide,
    /// A que fica atrás do nome de um canal.
    Strip,
    Sticker,
    /// O que fica em volta da foto.
    Effect,
}

impl Shape {
    /// Largura para cada ponto de altura.
    pub const fn ratio(self) -> f32 {
        match self {
            Self::Square | Self::Sticker | Self::Effect => 1.0,
            Self::Wide => 2.5,
            // O lugar que ela tem na lista, sem a borda: 192 por 50.
            Self::Strip => 3.84,
        }
    }

    /// Larguras, em pontos, da preferida ao último recurso. A primeira basta para o maior lugar em
    /// que aparece, em uma tela com escala.
    const fn stills(self) -> [u32; 3] {
        match self {
            Self::Square | Self::Sticker | Self::Effect => [224, 160, 128],
            Self::Wide | Self::Strip => [480, 360, 240],
        }
    }

    /// Larguras de uma animada, da preferida ao último recurso.
    const fn motions(self) -> [u32; 3] {
        match self {
            Self::Square | Self::Sticker | Self::Effect => [160, 128, 96],
            Self::Wide | Self::Strip => [400, 280, 160],
        }
    }
}

/// O feitio de cada imagem larga de um servidor.
pub const fn shape_of(sign: Sign) -> Shape {
    match sign {
        Sign::Server => Shape::Wide,
        Sign::Text(_) | Sign::Voice(_) => Shape::Strip,
    }
}

/// Quadros que vão. De uma animação mais longa, alguns são pulados.
const MOST_FRAMES: usize = 48;
/// Quadros que chegam a ser lidos do arquivo escolhido.
const MOST_READ: usize = 400;
/// Começo dos quadros, para não confundir com outra coisa.
const MARK: &[u8; 8] = b"BANDOGIF";

/// O arquivo, e a imagem que há nele. O mesmo com os quadros, se ela for animada.
#[derive(Debug, Default)]
struct Portrait {
    photo: Arc<[u8]>,
    shown: Option<Handle>,
    motion: Photo,
    /// Cada quadro ocupa memória: com o programa esquecido atrás de outro, eles saem.
    film: Option<Film>,
    shape: Shape,
}

/// Prontas para mostrar. Sem `PeerId`, a minha.
#[derive(Debug, Default)]
pub struct Portraits {
    all: HashMap<Option<PeerId>, Portrait>,
    /// As dos membros dos servidores.
    members: HashMap<PublicKey, Portrait>,
    /// As imagens largas: sem chave, a minha. As outras, só enquanto o perfil está aberto.
    banners: HashMap<Option<PublicKey>, Portrait>,
    /// O efeito em volta da foto: de quem está na sala e, sem `PeerId`, o meu.
    effects: HashMap<Option<PeerId>, Portrait>,
    /// O de quem está com o perfil aberto aqui.
    worn: HashMap<PublicKey, Portrait>,
    /// As capas do que cada um ouve. Sem chave, a minha.
    covers: HashMap<Option<PublicKey>, Portrait>,
    /// O ícone do jogo aberto de cada um. Sem chave, o do meu.
    icons: HashMap<Option<PublicKey>, (Arc<[u8]>, Handle)>,
    /// As largas dos servidores e dos canais, pela chave do servidor.
    signs: HashMap<(PublicKey, Sign), Portrait>,
    /// Com outro programa na frente, as animadas param, para não gastar a placa de vídeo.
    pub is_still: bool,
    /// Desde quando estão paradas, e se os quadros já saíram da memória.
    still_since: Option<Instant>,
    is_resting: bool,
}

/// Até soltar os quadros. Quem só foi ver outra janela não espera nada ao voltar.
const REST: Duration = Duration::from_secs(20);

impl Portraits {
    /// Solta os quadros de quem ficou muito tempo parado, e os abre de novo na volta.
    pub fn follow_focus(&mut self, now: Instant) {
        let since = self.still_since.get_or_insert(now);
        if !self.is_still {
            self.still_since = None;
        } else if self.is_resting || now.duration_since(*since) < REST {
            return;
        }
        if self.is_still != self.is_resting {
            self.is_resting = self.is_still;
            let is_resting = self.is_resting;
            for portrait in self.everyone() {
                portrait.roll(is_resting);
            }
        }
    }

    fn everyone(&mut self) -> impl Iterator<Item = &mut Portrait> {
        let people = self.all.values_mut().chain(self.members.values_mut());
        let wide = self.banners.values_mut().chain(self.covers.values_mut());
        let effects = self.effects.values_mut().chain(self.worn.values_mut());
        people.chain(wide).chain(self.signs.values_mut()).chain(effects)
    }

    pub fn of(&self, id: Option<PeerId>) -> Option<&Handle> {
        self.show(self.all.get(&id)?)
    }

    pub fn of_member(&self, key: PublicKey) -> Option<&Handle> {
        self.show(self.members.get(&key)?)
    }

    pub fn cover(&self, key: Option<PublicKey>) -> Option<&Handle> {
        self.show(self.covers.get(&key)?)
    }

    pub fn set_cover(&mut self, key: Option<PublicKey>, cover: Photo) {
        put(&mut self.covers, key, cover, None, Shape::Square, self.is_resting);
    }

    /// As de quem ainda ouve algo. A minha fica.
    pub fn keep_covers(&mut self, wants: impl Fn(&PublicKey) -> bool) {
        self.covers.retain(|key, _| key.as_ref().is_none_or(&wants));
    }

    pub fn icon(&self, key: Option<PublicKey>) -> Option<&Handle> {
        self.icons.get(&key).map(|(_, icon)| icon)
    }

    /// Já vem em pontos, no tamanho certo: não há arquivo a abrir.
    pub fn set_icon(&mut self, key: Option<PublicKey>, icon: Photo) {
        let Some(icon) = icon.filter(|icon| icon.len() == (GAME_ICON * GAME_ICON * 4) as usize)
        else {
            self.icons.remove(&key);
            return;
        };
        if self.icons.get(&key).is_none_or(|(known, _)| *known != icon) {
            let handle = Handle::from_rgba(GAME_ICON, GAME_ICON, icon.to_vec());
            self.icons.insert(key, (icon, handle));
        }
    }

    pub fn keep_icons(&mut self, wants: impl Fn(&PublicKey) -> bool) {
        self.icons.retain(|key, _| key.as_ref().is_none_or(&wants));
    }

    pub fn sign(&self, server: PublicKey, of: Sign) -> Option<&Handle> {
        self.show(self.signs.get(&(server, of))?)
    }

    pub fn set_sign(&mut self, of: (PublicKey, Sign), look: Look) {
        put(&mut self.signs, of, look.still, look.motion, shape_of(of.1), self.is_resting);
    }

    pub fn keep_signs(&mut self, wants: impl Fn(&(PublicKey, Sign)) -> bool) {
        self.signs.retain(|of, _| wants(of));
    }

    fn show<'a>(&self, portrait: &'a Portrait) -> Option<&'a Handle> {
        let film = portrait.film.as_ref().filter(|_| !self.is_still);
        film.map(Film::now).or(portrait.shown.as_ref())
    }

    pub fn banner(&self, key: Option<PublicKey>) -> Option<&Handle> {
        self.show(self.banners.get(&key)?)
    }

    pub fn my_banner(&self) -> Look {
        self.banners.get(&None).map_or_else(Look::default, |mine| Look {
            still: Some(mine.photo.clone()),
            motion: mine.motion.clone(),
        })
    }

    pub fn set_banner(&mut self, key: Option<PublicKey>, banner: Look) {
        put(&mut self.banners, key, banner.still, banner.motion, Shape::Wide, self.is_resting);
    }

    /// O efeito em volta da foto de alguém da sala, ou da minha. Parado, com outro programa na frente.
    pub fn effect(&self, id: Option<PeerId>) -> Option<&Handle> {
        self.around(self.effects.get(&id)?)
    }

    /// O mesmo, de quem está com o perfil aberto.
    pub fn effect_of(&self, key: PublicKey) -> Option<&Handle> {
        self.around(self.worn.get(&key)?)
    }

    fn around<'a>(&self, portrait: &'a Portrait) -> Option<&'a Handle> {
        let film = portrait.film.as_ref()?;
        if self.is_still { film.frames().first().map(|(first, _)| first) } else { Some(film.now()) }
    }

    pub fn my_effect(&self) -> Look {
        self.effects.get(&None).map_or_else(Look::default, |mine| Look {
            still: Some(mine.photo.clone()),
            motion: mine.motion.clone(),
        })
    }

    pub fn set_effect(&mut self, id: Option<PeerId>, effect: Look) {
        let Look { still, motion } = effect;
        put(&mut self.effects, id, still, motion, Shape::Effect, self.is_resting);
    }

    pub fn wear(&mut self, key: PublicKey, effect: Look) {
        put(&mut self.worn, key, effect.still, effect.motion, Shape::Effect, self.is_resting);
    }

    /// Algum efeito à vista se move. O meu também aparece onde eu o escolho.
    pub fn has_moving_effect(&self, is_in_call: bool, is_mine_seen: bool) -> bool {
        let is_moving = |it: &Portrait| it.film.as_ref().is_some_and(|it| it.frames().len() > 1);
        let mine =
            self.effects.iter().filter(|(id, _)| is_in_call || (is_mine_seen && id.is_none()));
        !self.is_still && mine.map(|(_, it)| it).chain(self.worn.values()).any(is_moving)
    }

    /// Fica só a minha: cada quadro das outras ocupa memória.
    pub fn close_banners(&mut self) {
        self.worn.clear();
        self.banners.retain(|key, _| key.is_none());
    }

    /// Alguma imagem larga à vista se move.
    pub fn has_moving_banner(&self, is_mine_seen: bool) -> bool {
        let mut all = self.banners.iter().filter(|(key, _)| key.is_some() || is_mine_seen);
        !self.is_still && all.any(|(_, it)| it.film.is_some())
    }

    /// Alguma se move agora. As dos membros só contam com um servidor à vista.
    pub fn is_moving(&self, has_members: bool) -> bool {
        let members = self.members.values().chain(self.signs.values());
        let members = members.filter(|_| has_members);
        !self.is_still && self.all.values().chain(members).any(|it| it.film.is_some())
    }

    /// A minha, e a versão animada dela.
    pub fn mine(&self) -> (Photo, Photo) {
        let mine = self.all.get(&None);
        mine.map_or((None, None), |mine| (Some(mine.photo.clone()), mine.motion.clone()))
    }

    pub fn set(&mut self, id: Option<PeerId>, photo: Photo, motion: Photo) {
        put(&mut self.all, id, photo, motion, Shape::Square, self.is_resting);
    }

    pub fn set_member(&mut self, key: PublicKey, photo: Photo, motion: Photo) {
        put(&mut self.members, key, photo, motion, Shape::Square, self.is_resting);
    }

    pub fn keep_members(&mut self, wants: impl Fn(&PublicKey) -> bool) {
        self.members.retain(|key, _| wants(key));
    }

    /// As de quem está na sala agora. A minha fica.
    pub fn follow(&mut self, people: &[Person]) {
        self.all.retain(|id, _| id.is_none_or(|id| people.iter().any(|person| person.id == id)));
        self.effects.retain(|id, _| id.is_none_or(|id| people.iter().any(|it| it.id == id)));
        for person in people {
            self.set_effect(Some(person.id), person.effect.clone());
            self.set(Some(person.id), person.photo.clone(), person.motion.clone());
        }
    }
}

impl Portrait {
    fn roll(&mut self, is_resting: bool) {
        let motion = self.motion.as_deref().filter(|_| !is_resting);
        self.film = motion.and_then(|motion| read_frames(motion, self.shape));
    }
}

fn put<K: Copy + Eq + Hash>(
    all: &mut HashMap<K, Portrait>,
    id: K,
    photo: Photo,
    motion: Photo,
    shape: Shape,
    is_resting: bool,
) {
    let Some(photo) = photo else {
        all.remove(&id);
        return;
    };
    if all.get(&id).is_none_or(|known| known.photo != photo) {
        let shown = pictures::open_small(&photo, LARGEST).map(|(handle, _)| handle);
        all.insert(id, Portrait { photo, shown, shape, ..Portrait::default() });
    }
    if let Some(known) = all.get_mut(&id).filter(|known| known.motion != motion) {
        known.motion = motion;
        known.roll(is_resting);
    }
}

/// A versão animada de uma foto de perfil, salva neste computador.
pub fn film(motion: &[u8]) -> Option<Film> {
    read_frames(motion, Shape::Square)
}

/// Os quadros em um arquivo só: quantos são e, de cada um, a duração, o tamanho e o JPEG.
fn write_frames(frames: &[(Vec<u8>, Duration)]) -> Option<Vec<u8>> {
    let mut file = MARK.to_vec();
    file.push(u8::try_from(frames.len()).ok()?);
    for (picture, pace) in frames {
        let pace = u16::try_from(pace.as_millis()).unwrap_or(u16::MAX);
        file.extend(pace.to_be_bytes());
        file.extend(u16::try_from(picture.len()).ok()?.to_be_bytes());
        file.extend(picture);
    }
    (file.len() <= MOST_MOTION).then_some(file)
}

/// O contrário. Vem de outra pessoa, e pode ser qualquer coisa.
/// O resumo do arquivo, os quadros e o tamanho deles.
type Rolled = (String, Weak<Reel>, (u32, u32));

fn read_frames(file: &[u8], shape: Shape) -> Option<Film> {
    /// As que estão abertas, pelo resumo do arquivo. A foto de um amigo aparece na lista, no
    /// servidor e na chamada, e basta abri-la uma vez.
    static OPEN: Mutex<Vec<Rolled>> = Mutex::new(Vec::new());
    let name = nekoyobu_hub::sha256(file);
    let mut open = OPEN.lock().unwrap_or_else(PoisonError::into_inner);
    open.retain(|(_, frames, _)| frames.strong_count() > 0);
    let known = open.iter().find(|(known, ..)| *known == name);
    if let Some((frames, size)) = known.and_then(|(_, it, size)| Some((it.upgrade()?, *size))) {
        return Film::new(frames, size);
    }
    let film = open_frames(file, shape)?;
    open.push((name, Arc::downgrade(film.frames()), film.size()));
    Some(film)
}

fn open_frames(file: &[u8], shape: Shape) -> Option<Film> {
    if shape == Shape::Effect {
        return crate::effect::open(file);
    }
    let (count, mut rest) = file.strip_prefix(MARK)?.split_first()?;
    if usize::from(*count) > MOST_FRAMES || *count < 2 {
        return None;
    }
    let (mut frames, mut end, mut size) = (Vec::new(), Duration::ZERO, (0, 0));
    for _ in 0..*count {
        let (head, content) = rest.split_first_chunk::<4>()?;
        let pace = u64::from(u16::from_be_bytes([head[0], head[1]]));
        let len = usize::from(u16::from_be_bytes([head[2], head[3]]));
        let (picture, left) = content.split_at_checked(len)?;
        let (handle, dimensions) = pictures::open_small(picture, shape.motions()[0])?;
        end += Duration::from_millis(pace.max(20));
        frames.push((handle, end));
        (rest, size) = (left, dimensions);
    }
    Film::new(frames.into(), size)
}

/// Imagem escolhida, à espera do recorte.
pub struct Draft {
    path: PathBuf,
    whole: RgbaImage,
    pub handle: Handle,
    /// O fundo de uma faixa em que a imagem não chega às bordas.
    pub backdrop: Handle,
    pub size: (u32, u32),
}

impl std::fmt::Debug for Draft {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Draft").field("size", &self.size).finish_non_exhaustive()
    }
}

/// Basta para o recorte mais aproximado, sem pesar na memória.
const DRAFT: u32 = 1600;
/// A que aparece na janela. As maiores que 2 MB só são desenhadas um instante depois.
const SHOWN: u32 = 700;

/// Demora um pouco: chame fora da janela.
pub fn open(path: &Path) -> Option<Draft> {
    let whole = pictures::pixels(path)?;
    let whole = RgbaImage::from_raw(whole.size.0, whole.size.1, whole.rgba)?;
    let whole = at_most(whole, DRAFT);
    let shown = at_most(whole.clone(), SHOWN);
    let handle = Handle::from_rgba(shown.width(), shown.height(), shown.into_raw());
    let size = whole.dimensions();
    let backdrop = backdrop_of(&whole, 480);
    let backdrop = Handle::from_rgba(backdrop.width(), backdrop.height(), backdrop.into_raw());
    Some(Draft { path: path.to_owned(), whole, handle, backdrop, size })
}

/// As cores da própria imagem, borradas e escuras, no tamanho de uma faixa.
#[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn backdrop_of(whole: &RgbaImage, wide: u32) -> RgbaImage {
    let few = part_of(whole, Cut::new(Shape::Strip), 8);
    let mut few = imageops::blur(&few, 1.0);
    for pixel in few.pixels_mut() {
        let [r, g, b, a] = pixel.0;
        // O que é transparente vira escuro.
        let dim = |it: u8| (u16::from(it) * u16::from(a) / 255 * 2 / 5) as u8;
        pixel.0 = [dim(r), dim(g), dim(b), 255];
    }
    let tall = (wide as f32 / Shape::Strip.ratio()).round() as u32;
    imageops::resize(&few, wide, tall.max(1), FilterType::CatmullRom)
}

fn at_most(picture: RgbaImage, most: u32) -> RgbaImage {
    let (width, height) = picture.dimensions();
    let longest = width.max(height);
    if longest <= most {
        return picture;
    }
    let part = |side: u32| {
        u32::try_from(u64::from(side) * u64::from(most) / u64::from(longest)).unwrap_or(most).max(1)
    };
    imageops::resize(&picture, part(width), part(height), FilterType::Triangle)
}

/// A parte escolhida: o centro, em parte da imagem, e quanto ela foi aproximada, em porcentagem.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Cut {
    pub x: f32,
    pub y: f32,
    pub zoom: u16,
    pub shape: Shape,
}

impl Default for Cut {
    fn default() -> Self {
        Self { x: 0.5, y: 0.5, zoom: 100, shape: Shape::Square }
    }
}

#[allow(clippy::cast_precision_loss)]
impl Cut {
    /// Em 100, a imagem cobre o lugar todo. Em uma faixa dá para afastar mais, até ela caber inteira.
    pub const fn zooms(shape: Shape) -> RangeInclusive<u16> {
        match shape {
            Shape::Strip | Shape::Sticker => 25..=400,
            Shape::Square | Shape::Wide | Shape::Effect => 100..=400,
        }
    }

    pub fn new(shape: Shape) -> Self {
        Self { shape, ..Self::default() }
    }

    /// Afastado até a imagem caber inteira em um quadrado.
    pub fn whole(self, (width, height): (u32, u32)) -> Self {
        let part = width.min(height) * 100 / width.max(height).max(1);
        Self { zoom: u16::try_from(part).unwrap_or(100), ..self }.inside((width, height))
    }

    /// Largura e altura da parte, em pontos da imagem.
    fn area(self, (width, height): (u32, u32)) -> (f32, f32) {
        let ratio = self.shape.ratio();
        let wide = (width as f32).min(height as f32 * ratio) * 100.0 / f32::from(self.zoom.max(1));
        (wide, wide / ratio)
    }

    /// Sem passar das bordas da imagem.
    pub fn inside(self, size: (u32, u32)) -> Self {
        let zooms = Self::zooms(self.shape);
        let zoom = self.zoom.clamp(*zooms.start(), *zooms.end());
        let area = Self { zoom, ..self }.area(size);
        let hold = |center: f32, part: f32, whole: u32| {
            let margin = part / 2.0 / whole as f32;
            // Menor que o lugar, ela anda dentro dele. Maior, não passa das bordas.
            center.clamp(margin.min(1.0 - margin), margin.max(1.0 - margin))
        };
        let (x, y) = (hold(self.x, area.0, size.0), hold(self.y, area.1, size.1));
        Self { x, y, zoom, ..self }
    }

    /// Arrastada por esta distância, com a parte mostrada em `shown` pontos de largura.
    pub fn moved(self, size: (u32, u32), by: (f32, f32), shown: f32) -> Self {
        let scale = self.area(size).0 / shown;
        let (x, y) = (by.0 * scale / size.0 as f32, by.1 * scale / size.1 as f32);
        Self { x: self.x - x, y: self.y - y, ..self }
    }

    /// Onde desenhar a imagem inteira para a parte ocupar `shown` pontos de largura.
    pub fn place(self, size: (u32, u32), shown: f32) -> Rectangle {
        let scale = shown / self.area(size).0;
        let (width, height) = (size.0 as f32 * scale, size.1 as f32 * scale);
        let tall = shown / self.shape.ratio();
        let (x, y) = (shown / 2.0 - self.x * width, tall / 2.0 - self.y * height);
        Rectangle { x, y, width, height }
    }
}

/// A parte escolhida, com `shown` pontos de largura e a transparência que tiver.
pub fn cut_out(draft: &Draft, cut: Cut, shown: u32) -> RgbaImage {
    part_of(&draft.whole, cut, shown)
}

/// O recorte, pequeno, em JPEG, e os quadros dele, se a imagem for animada. Demora um pouco: chame
/// fora da janela.
pub fn make(draft: &Draft, cut: Cut) -> Option<Made> {
    let photo = cut.shape.stills().into_iter().find_map(|width| {
        // Uma imagem cheia de detalhes só cabe menor.
        pictures::jpeg(&part_of(&draft.whole, cut, width), MOST_PHOTO)
    })?;
    Some(Made { photo, motion: animate(draft, cut) })
}

/// Pronta para guardar e mandar.
#[derive(Debug, Clone)]
pub struct Made {
    pub photo: Vec<u8>,
    pub motion: Option<Vec<u8>>,
}

/// `None` se a imagem for parada.
fn animate(draft: &Draft, cut: Cut) -> Option<Vec<u8>> {
    let frames = pictures::each_frame(&draft.path).take(MOST_READ);
    let frames: Vec<_> =
        frames.map(|(frame, pace)| (part_of(&frame, cut, cut.shape.motions()[0]), pace)).collect();
    if frames.len() < 2 {
        return None;
    }
    // Pulando alguns, os que ficam duram mais, e o ritmo é o mesmo.
    let step = frames.len().div_ceil(MOST_FRAMES);
    let kept: Vec<_> = frames
        .chunks(step)
        .map(|some| (&some[0].0, some.iter().map(|(_, pace)| *pace).sum::<Duration>()))
        .collect();
    let most = (MOST_MOTION - MARK.len() - 1) / kept.len() - 4;
    cut.shape.motions().into_iter().find_map(|side| {
        let small = |(frame, pace): &(&RgbaImage, Duration)| {
            let frame = at_most((*frame).clone(), side);
            Some((pictures::jpeg(&frame, most)?, *pace))
        };
        write_frames(&kept.iter().map(small).collect::<Option<Vec<_>>>()?)
    })
}

/// A parte escolhida, com `shown` pontos de largura.
#[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn part_of(whole: &RgbaImage, cut: Cut, shown: u32) -> RgbaImage {
    let (width, height) = whole.dimensions();
    let cut = cut.inside((width, height));
    let high = ((shown as f32 / cut.shape.ratio()).round() as u32).max(1);
    if cut.zoom < 100 {
        let place = cut.place((width, height), shown as f32);
        let side = |it: f32| (it.round() as u32).max(1);
        let small =
            imageops::resize(whole, side(place.width), side(place.height), FilterType::Lanczos3);
        let mut all = match cut.shape {
            // Em volta de um sticker não há nada.
            Shape::Sticker => RgbaImage::new(shown, high),
            _ => backdrop_of(whole, shown),
        };
        imageops::overlay(&mut all, &small, place.x.round() as i64, place.y.round() as i64);
        return all;
    }
    let (wide, tall) = cut.area((width, height));
    let within = |part: f32, whole: u32| (part.round() as u32).clamp(1, whole);
    let (wide, tall) = (within(wide, width), within(tall, height));
    let start = |center: f32, part: u32, whole: u32| {
        let start = center.mul_add(whole as f32, -(part as f32 / 2.0));
        (start.round().max(0.0) as u32).min(whole - part)
    };
    let (x, y) = (start(cut.x, wide, width), start(cut.y, tall, height));
    let part = imageops::crop_imm(whole, x, y, wide, tall);
    imageops::resize(&*part, shown, high, FilterType::Lanczos3)
}

#[cfg(test)]
mod tests {
    use image::Rgba;

    use super::*;

    /// Com outra palavra aqui, as fotos animadas já escolhidas não abririam.
    #[test]
    fn words_inside_the_math_never_change() {
        assert_eq!(brand::print(&[MARK]), 0xc80d_a174_7c54_2603);
    }

    /// A imagem tem quatro cores, uma em cada canto.
    #[test]
    fn the_chosen_part_is_what_goes() {
        let whole = RgbaImage::from_fn(400, 200, |x, y| {
            Rgba([if x < 200 { 250 } else { 10 }, if y < 100 { 250 } else { 10 }, 60, 255])
        });
        let handle = Handle::from_rgba(1, 1, vec![0; 4]);
        let backdrop = handle.clone();
        let draft = Draft { path: PathBuf::new(), whole, handle, backdrop, size: (400, 200) };
        let color = |cut: Cut| {
            let photo = make(&draft, cut).unwrap().photo;
            let [r, g, ..] = image::load_from_memory(&photo).unwrap().to_rgb8()[(112, 112)].0;
            (r > 128, g > 128)
        };
        let at = |x, y| Cut { x, y, zoom: 200, ..Cut::default() };
        assert_eq!(color(at(0.2, 0.2)), (true, true));
        assert_eq!(color(at(0.9, 0.9)), (false, false));
        // Arrastar a imagem para a direita mostra o que está à esquerda, e nunca passa da borda.
        let cut = Cut::default().moved((400, 200), (150.0, 0.0), 300.0);
        assert!((cut.x - 0.25).abs() < 0.001, "{cut:?}");
        let far = cut.moved((400, 200), (9_000.0, 9_000.0), 300.0).inside((400, 200));
        assert_eq!((far.x, far.y), (0.25, 0.5));
        assert_eq!(Cut { zoom: 9_000, ..cut }.inside((400, 200)).zoom, 400);
        // O quadrado escolhido ocupa a área inteira.
        let place = Cut::default().place((400, 200), 300.0);
        assert_eq!((place.x, place.y, place.width, place.height), (-150.0, 0.0, 600.0, 300.0));
        // A larga pega a largura toda, e corta em cima e embaixo.
        // Em uma faixa, a imagem inteira cabe, e anda dentro dela sem ser cortada.
        let strip = Cut { zoom: 25, x: 9.0, ..Cut::new(Shape::Strip) }.inside((400, 200));
        let place = strip.place((400, 200), 384.0);
        assert!(place.x.abs() < 0.01 && place.y >= 0.0 && place.height <= 100.0, "{place:?}");
        let made = part_of(&draft.whole, strip, 384);
        assert_eq!(made.dimensions(), (384, 100));
        let left = made[(10, (place.y + 5.0) as u32)].0;
        assert!(
            left[0] > 200 && made[(380, 50)].0[0] < 120,
            "à esquerda, com o fundo escuro ao lado"
        );
        let wide = Cut::new(Shape::Wide);
        let place = wide.place((400, 200), 300.0);
        assert_eq!((place.x, place.y, place.width, place.height), (0.0, -15.0, 300.0, 150.0));
        let made = make(&draft, wide).unwrap().photo;
        let made = image::load_from_memory(&made).unwrap();
        assert_eq!((made.width(), made.height()), (480, 192));
        assert!((Cut { y: 0.0, ..wide }.inside((400, 200)).y - 0.4).abs() < 0.001);
    }

    #[test]
    fn a_gif_keeps_moving_and_always_fits() {
        use image::codecs::gif::GifEncoder;
        use image::{Delay, Frame};

        let path = std::env::temp_dir().join(format!("turma-perfil-{}.gif", std::process::id()));
        // Cem quadros de chiado, o pior caso, de 40 ms.
        let mut seed = 7_u32;
        let frames = (0..100).map(|_| {
            let picture = RgbaImage::from_fn(200, 150, |_, _| {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let [a, b, c, _] = seed.to_le_bytes();
                Rgba([a, b, c, 255])
            });
            Frame::from_parts(picture, 0, 0, Delay::from_numer_denom_ms(40, 1))
        });
        GifEncoder::new(std::fs::File::create(&path).unwrap()).encode_frames(frames).unwrap();
        let made = make(&open(&path).unwrap(), Cut::default()).unwrap();
        let motion = made.motion.unwrap();
        assert!(motion.len() <= MOST_MOTION && made.photo.len() <= MOST_PHOTO);
        assert_eq!(usize::from(motion[MARK.len()]), 100_usize.div_ceil(3));
        let mut portraits = Portraits::default();
        portraits.set(None, Some(made.photo.clone().into()), Some(motion.clone().into()));
        assert!(portraits.is_moving(false) && portraits.mine().1.is_some());
        let still = |portraits: &Portraits| portraits.all[&None].shown.as_ref().unwrap().id();
        assert_ne!(portraits.of(None).unwrap().id(), still(&portraits));
        // A larga também se move, e a dos outros sai da memória ao fechar o perfil.
        let wide = make(&open(&path).unwrap(), Cut::new(Shape::Wide)).unwrap();
        assert!(wide.motion.as_ref().is_some_and(|motion| motion.len() <= MOST_MOTION));
        let look = Look { still: Some(wide.photo.into()), motion: wide.motion.map(Into::into) };
        let bia = Some(PublicKey([2; 32]));
        portraits.set_banner(None, look.clone());
        portraits.set_banner(bia, look.clone());
        assert!(portraits.my_banner() == look && portraits.banner(bia).is_some());
        assert!(portraits.has_moving_banner(false));
        portraits.close_banners();
        assert!(!portraits.has_moving_banner(false) && portraits.has_moving_banner(true));
        // A mesma, em outro lugar, usa os mesmos quadros. Esquecida, eles saem, e voltam depois.
        portraits.set_member(
            PublicKey([3; 32]),
            Some(made.photo.into()),
            Some(motion.clone().into()),
        );
        let frames = |it: &Portrait| it.film.as_ref().map(|film| film.frames().clone());
        let (mine, member) =
            (frames(&portraits.all[&None]), frames(&portraits.members[&PublicKey([3; 32])]));
        assert!(Arc::ptr_eq(&mine.unwrap(), &member.unwrap()));
        let now = Instant::now();
        portraits.is_still = true;
        portraits.follow_focus(now);
        assert!(portraits.all[&None].film.is_some());
        portraits.follow_focus(now + REST);
        assert!(portraits.everyone().all(|it| it.film.is_none()));
        portraits.is_still = false;
        portraits.follow_focus(now + REST);
        assert!(portraits.is_moving(false) && portraits.has_moving_banner(true));
        // Com outro programa na frente, fica parada.
        portraits.is_still = true;
        assert!(
            !portraits.is_moving(false) && portraits.of(None).unwrap().id() == still(&portraits)
        );
        // Cortada, ou com quadros demais, não derruba nada: fica a parada.
        let mut many = motion.clone();
        many[MARK.len()] = 255;
        for wrong in [&motion[..motion.len() - 1], &motion[..20], &many, b"nada"] {
            assert!(read_frames(wrong, Shape::Square).is_none());
        }
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn photos_are_cut_square_and_always_fit() {
        let path = std::env::temp_dir().join(format!("turma-foto-{}.png", std::process::id()));
        // Chiado, o pior caso para comprimir, com as pontas de outra cor.
        let mut seed = 7_u32;
        RgbaImage::from_fn(900, 300, |x, _| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let [a, b, c, _] = seed.to_le_bytes();
            if (300..600).contains(&x) { Rgba([a, b, c, 255]) } else { Rgba([255, 0, 0, 255]) }
        })
        .save(&path)
        .unwrap();
        let draft = open(&path).unwrap();
        let Made { photo, motion } = make(&draft, Cut::default()).unwrap();
        assert!(motion.is_none());
        assert!(photo.len() <= MOST_PHOTO, "{}", photo.len());
        let mut portraits = Portraits::default();
        portraits.set(None, Some(photo.into()), None);
        assert!(portraits.of(None).is_some());
        // Nem toda imagem é uma imagem.
        portraits.set(Some(PeerId(1)), Some(vec![0xFF, 0xD8, 0xFF, 0].into()), None);
        assert!(portraits.of(Some(PeerId(1))).is_none());
        portraits.follow(&[]);
        assert!(portraits.mine().0.is_some() && portraits.all.len() == 1);
        portraits.set(None, None, None);
        assert!(portraits.mine().0.is_none());
        std::fs::write(&path, b"nada").unwrap();
        assert!(open(&path).is_none());
        std::fs::remove_file(path).unwrap();
    }
}
