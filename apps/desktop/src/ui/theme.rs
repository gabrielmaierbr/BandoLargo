//! Visual “Cabine Tática”, escuro e claro. Medidas e cores vêm de `Identidade visual`.
//!
//! Passar o mouse só muda cor e borda. Nenhum estado muda o tamanho de um controle.

use super::motion::mix;
use iced::widget::{checkbox, container, pick_list, progress_bar, radio, scrollable, slider, svg};
use iced::widget::{overlay::menu, text, text_input};
use iced::{Border, Color, Shadow, Theme, border, theme};
use nekoyobu_network::Mood;

/// Cantos de quase tudo.
pub const RADIUS: f32 = 10.0;
/// Peças internas ou menores que 32 px.
pub const SMALL_RADIUS: f32 = 6.0;
const CHECK_RADIUS: f32 = 4.0;
pub const EDGE: f32 = 1.5;
const FADED: f32 = 0.42;

/// Alturas dos controles.
pub const CONTROL: f32 = 38.0;
pub const CONTROL_SMALL: f32 = 32.0;
pub const CONTROL_LARGE: f32 = 44.0;
/// Larguras fixas dos botões. O texto muda com o idioma e o estado, o botão não.
pub const SMALL: f32 = 108.0;
pub const MEDIUM: f32 = 142.0;
pub const LARGE: f32 = 198.0;
/// Botões da barra da chamada, e em janela estreita.
pub const MEDIA: f32 = 152.0;
pub const MEDIA_NARROW: f32 = 130.0;
/// “Compartilhando” não cabe no botão estreito.
pub const SHARE_NARROW: f32 = 138.0;
/// Espaço de cada lado do texto de um botão.
pub const BUTTON_PADDING: u16 = 8;

#[derive(Debug)]
pub struct Colors {
    pub background: Color,
    pub subtle: Color,
    pub surface: Color,
    pub elevated: Color,
    pub hover: Color,
    pub pressed: Color,
    pub inset: Color,
    pub text: Color,
    pub secondary: Color,
    pub muted: Color,
    pub edge: Color,
    pub strong_edge: Color,
    /// Contorno da barra de volume.
    pub rail: Color,
    /// Borda de uma chave desligada, e ligada.
    pub switch_off: Color,
    pub switch_on: Color,
    pub accent: Color,
    pub accent_hover: Color,
    pub on_accent: Color,
    pub success: Color,
    pub warning: Color,
    pub danger: Color,
    pub danger_hover: Color,
    pub on_danger: Color,
    pub info: Color,
    /// Só o microfone desligado. Quem também não ouve fica em `danger`.
    pub hushed: Color,
    /// Uma versão nova.
    pub fresh: Color,
    /// Quantas coisas há por ler. Se destaca até em cima do rosa.
    pub notice: Color,
    pub on_notice: Color,
    /// Contorno do controle em foco, para quem usa o teclado.
    pub focus: Color,
    /// Fundo e letra das iniciais.
    pub avatars: [(Color, Color); 5],
}

const fn hex(rgb: u32) -> Color {
    Color::from_rgb8((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8)
}

static DARK: Colors = Colors {
    background: hex(0x0A_0A0D),
    subtle: hex(0x12_1216),
    surface: hex(0x19_191F),
    elevated: hex(0x20_2027),
    hover: hex(0x28_2831),
    pressed: hex(0x31_313C),
    inset: hex(0x0D_0D11),
    text: hex(0xFF_FFFF),
    secondary: hex(0xC4_C4CE),
    muted: hex(0x8A_8A97),
    edge: hex(0x27_2730),
    strong_edge: hex(0x3A_3A47),
    rail: hex(0x45_4552),
    switch_off: hex(0x58_5865),
    switch_on: hex(0xC3_2E7C),
    accent: hex(0xFF_389D),
    accent_hover: hex(0xFF_57AD),
    on_accent: hex(0x0D_0D12),
    success: hex(0x24_C98D),
    warning: hex(0xF5_A524),
    danger: hex(0xF0_483E),
    danger_hover: hex(0xF5_645B),
    on_danger: hex(0x0D_0D12),
    info: hex(0x4D_A3FF),
    hushed: hex(0xB4_9BFF),
    fresh: hex(0xB9_E35C),
    notice: hex(0xFF_D60A),
    on_notice: hex(0x0D_0D12),
    focus: hex(0xFF_FFFF),
    avatars: [
        (hex(0x2E_223A), hex(0xE9_B8FF)),
        (hex(0x1B_2F38), hex(0x8E_E5FF)),
        (hex(0x2E_2B1C), hex(0xFF_E08A)),
        (hex(0x1B_3328), hex(0x8F_F0C4)),
        (hex(0x36_2226), hex(0xFF_B3B0)),
    ],
};

static LIGHT: Colors = Colors {
    background: hex(0xF9_F6FA),
    subtle: hex(0xF1_ECF4),
    surface: hex(0xFF_FFFF),
    elevated: hex(0xFF_FFFF),
    hover: hex(0xF4_EEF7),
    pressed: hex(0xEA_E1EF),
    inset: hex(0xEF_E9F3),
    text: hex(0x0D_0D12),
    secondary: hex(0x55_4B5F),
    muted: hex(0x76_6B82),
    edge: hex(0xDE_D6E5),
    strong_edge: hex(0xC3_B6CF),
    rail: hex(0xC7_BDCE),
    switch_off: hex(0x94_869F),
    switch_on: hex(0xCC_0066),
    accent: hex(0xCC_0066),
    accent_hover: hex(0xAD_0057),
    on_accent: hex(0xFF_FFFF),
    success: hex(0x0C_8A5C),
    warning: hex(0xB8_6E00),
    danger: hex(0xC9_2A2A),
    danger_hover: hex(0xAB_2020),
    on_danger: hex(0xFF_FFFF),
    info: hex(0x15_65C0),
    hushed: hex(0x6B_46C9),
    fresh: hex(0x4B_7300),
    notice: hex(0xFF_C800),
    on_notice: hex(0x0D_0D12),
    focus: hex(0x0D_0D12),
    avatars: [
        (hex(0xF3_E5FA), hex(0x66_248A)),
        (hex(0xE1_F2FA), hex(0x0D_5E82)),
        (hex(0xFB_F1D9), hex(0x7D_5300)),
        (hex(0xE0_F5EC), hex(0x0C_6B47)),
        (hex(0xFC_E5E5), hex(0x99_1F1F)),
    ],
};

/// As cores do escuro sobre preto puro: em uma tela OLED, o fundo fica apagado.
static OLED: Colors = Colors {
    background: hex(0x00_0000),
    subtle: hex(0x00_0000),
    surface: hex(0x00_0000),
    elevated: hex(0x0B_0B0E),
    hover: hex(0x1A_1A21),
    pressed: hex(0x26_262F),
    inset: hex(0x00_0000),
    edge: hex(0x22_222A),
    ..DARK
};

/// Bordas claras, fundo preto e nenhum texto acinzentado.
static CONTRAST: Colors = Colors {
    background: hex(0x00_0000),
    subtle: hex(0x00_0000),
    surface: hex(0x00_0000),
    elevated: hex(0x0A_0A0A),
    hover: hex(0x2B_2B2B),
    pressed: hex(0x40_4040),
    inset: hex(0x00_0000),
    text: hex(0xFF_FFFF),
    secondary: hex(0xF0_F0F0),
    muted: hex(0xC8_C8C8),
    edge: hex(0xA0_A0A0),
    strong_edge: hex(0xFF_FFFF),
    rail: hex(0x88_8888),
    switch_off: hex(0xFF_FFFF),
    switch_on: hex(0xFF_7AC0),
    accent: hex(0xFF_7AC0),
    accent_hover: hex(0xFF_A3D4),
    on_accent: hex(0x00_0000),
    success: hex(0x4D_F0B0),
    warning: hex(0xFF_CC4D),
    danger: hex(0xFF_8A82),
    danger_hover: hex(0xFF_ABA5),
    on_danger: hex(0x00_0000),
    info: hex(0x8C_C5FF),
    hushed: hex(0xCD_BAFF),
    fresh: hex(0xD0_F47F),
    notice: hex(0xFF_E600),
    on_notice: hex(0x00_0000),
    focus: hex(0xFF_E600),
    avatars: [
        (hex(0x1C_0F26), hex(0xE9_B8FF)),
        (hex(0x06_1C24), hex(0x8E_E5FF)),
        (hex(0x1F_1B06), hex(0xFF_E08A)),
        (hex(0x06_2016), hex(0x8F_F0C4)),
        (hex(0x26_0D11), hex(0xFF_B3B0)),
    ],
};

/// Qual conjunto de cores está em uso.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Dark,
    Light,
    Oled,
    Contrast,
}

impl Tone {
    pub const fn is_dark(self) -> bool {
        !matches!(self, Self::Light)
    }
}

pub fn colors(theme: &Theme) -> &'static Colors {
    let theme::Palette { background, primary, .. } = theme.palette();
    // Os dois de fundo preto se separam pela cor de destaque.
    if background == CONTRAST.background {
        if primary == CONTRAST.accent { &CONTRAST } else { &OLED }
    } else if background == LIGHT.background {
        &LIGHT
    } else {
        &DARK
    }
}

/// Cor escolhida depois de saber o tema.
pub type Pick = fn(&Colors) -> Color;

pub fn new(tone: Tone) -> Theme {
    let (name, c) = match tone {
        Tone::Dark => ("Gato Ninja", &DARK),
        Tone::Light => ("Gato Ninja claro", &LIGHT),
        Tone::Oled => ("Gato Ninja OLED", &OLED),
        Tone::Contrast => ("Gato Ninja alto contraste", &CONTRAST),
    };
    let palette = theme::Palette {
        background: c.background,
        text: c.text,
        primary: c.accent,
        success: c.success,
        warning: c.warning,
        danger: c.danger,
    };
    Theme::custom(name, palette)
}

fn frame(color: Color) -> Border {
    border::rounded(RADIUS).width(EDGE).color(color)
}

// ---------- textos e ícones

pub fn tinted(pick: Pick) -> impl Fn(&Theme) -> text::Style {
    move |theme| text::Style { color: Some(pick(colors(theme))) }
}

/// A cor de um cargo.
fn grade_color(c: &Colors, index: u8) -> Color {
    let others = [c.accent, c.warning, c.danger];
    let mut all = c.avatars.iter().map(|(_, ink)| *ink).chain(others);
    all.nth(usize::from(index)).unwrap_or(c.secondary)
}

pub fn grade(index: u8) -> impl Fn(&Theme) -> text::Style {
    move |theme| text::Style { color: Some(grade_color(colors(theme), index)) }
}

/// Uma amostra dela. A escolhida tem contorno.
pub fn swatch(index: u8, is_chosen: bool) -> impl Fn(&Theme) -> container::Style {
    move |theme| {
        let c = colors(theme);
        let edge = if is_chosen { c.text } else { Color::TRANSPARENT };
        let border = border::rounded(SMALL_RADIUS).color(edge).width(2);
        container::Style { border, ..container::background(grade_color(c, index)) }
    }
}

pub fn icon(pick: Pick) -> impl Fn(&Theme, svg::Status) -> svg::Style {
    move |theme, _| svg::Style { color: Some(pick(colors(theme))) }
}

// ---------- botões

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// A ação principal da tela. Uma só, embaixo à direita.
    Primary,
    Secondary,
    /// Ação discreta, sem moldura.
    Quiet,
    /// Encerra algo de vez.
    Danger,
    /// O microfone desligado de propósito.
    Muted,
    /// Sem som nenhum, como o áudio total desligado.
    Deaf,
    /// Controle ligado, mas reduzido de propósito, como o áudio total mais baixo.
    Reduced,
    /// Há gente lá, e dá para entrar.
    Open,
    /// Opção escolhida entre várias.
    Selected,
    /// Um valor que também se clica, como a porcentagem do volume.
    Badge,
    /// Bloqueado por outro controle.
    Locked,
    /// Controle da barra da chamada.
    Media,
    /// Minimizar e maximizar.
    Frame,
    /// Fechar a janela.
    Close,
}

impl Kind {
    pub const fn radius(self) -> f32 {
        match self {
            // Encostados na borda da janela.
            Self::Frame | Self::Close => 0.0,
            Self::Badge => SMALL_RADIUS,
            _ => RADIUS,
        }
    }
}

/// O que o mouse está fazendo com um botão.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Touch {
    Idle,
    Hovered,
    Pressed,
    #[default]
    Disabled,
}

/// Cores de um botão em um instante.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Look {
    pub fill: Color,
    pub edge: Color,
    pub ink: Color,
    pub icon: Color,
}

/// Os mesmos valores de `ui.css`, na referência visual.
pub fn look(kind: Kind, touch: Touch, c: &Colors) -> Look {
    let pressed = touch == Touch::Pressed;
    let hovered = pressed || touch == Touch::Hovered;
    let none = Color::TRANSPARENT;
    let tint = |base: Color, amount| mix(base, c.accent, amount);
    let when = |on: bool, yes: Color, no: Color| if on { yes } else { no };
    let (fill, edge, ink, icon) = match kind {
        Kind::Secondary => {
            let lit = when(pressed, tint(c.pressed, 0.16), tint(c.hover, 0.10));
            let edge = when(hovered, c.accent.scale_alpha(0.45), c.strong_edge);
            (when(hovered, lit, c.elevated), edge, c.text, c.text)
        }
        Kind::Media => {
            let lit = tint(c.elevated, if pressed { 0.20 } else { 0.13 });
            let edge = when(hovered, c.accent, c.strong_edge);
            let icon = when(hovered, c.accent, c.text);
            (when(hovered, lit, c.elevated), edge, c.text, icon)
        }
        Kind::Quiet => {
            let ink = when(hovered, c.text, c.secondary);
            (when(pressed, c.pressed, when(hovered, c.hover, none)), none, ink, ink)
        }
        // Cor cheia só em peças pequenas. Nos botões, o mesmo tom suave com contorno.
        Kind::Muted => {
            let fill = c.hushed.scale_alpha(if hovered { 0.26 } else { 0.15 });
            (fill, c.hushed, c.hushed, c.hushed)
        }
        Kind::Danger | Kind::Deaf => {
            let fill = c.danger.scale_alpha(if hovered { 0.28 } else { 0.16 });
            (fill, c.danger, c.danger_hover, c.danger_hover)
        }
        Kind::Reduced => {
            let fill = c.warning.scale_alpha(if hovered { 0.24 } else { 0.14 });
            (fill, c.warning, c.warning, c.warning)
        }
        Kind::Open => {
            let fill = c.success.scale_alpha(if hovered { 0.24 } else { 0.14 });
            let edge = c.success.scale_alpha(if hovered { 0.85 } else { 0.55 });
            (fill, edge, c.success, c.success)
        }
        Kind::Locked => (c.inset, c.edge, c.muted, c.muted),
        Kind::Primary | Kind::Selected | Kind::Badge => {
            let fill = c.accent.scale_alpha(if hovered { 0.22 } else { 0.14 });
            let edge = c.accent.scale_alpha(if hovered { 0.75 } else { 0.45 });
            (fill, edge, c.accent, c.accent)
        }
        Kind::Frame => {
            let ink = when(hovered, c.text, c.secondary);
            (when(pressed, c.pressed, when(hovered, c.hover, none)), none, ink, ink)
        }
        Kind::Close => {
            let ink = when(hovered, c.on_danger, c.secondary);
            (when(pressed, c.danger_hover, when(hovered, c.danger, none)), none, ink, ink)
        }
    };
    let alpha = if touch == Touch::Disabled && kind != Kind::Locked { FADED } else { 1.0 };
    Look {
        fill: fill.scale_alpha(alpha),
        edge: edge.scale_alpha(alpha),
        ink: ink.scale_alpha(alpha),
        icon: icon.scale_alpha(alpha),
    }
}

// ---------- caixas

pub fn plain(pick: Pick) -> impl Fn(&Theme) -> container::Style {
    move |theme| container::background(pick(colors(theme)))
}

/// Cartões, barra da chamada e diálogos.
pub fn panel(theme: &Theme) -> container::Style {
    let c = colors(theme);
    container::Style { border: frame(c.edge), ..container::background(c.surface) }
}

/// As partes da tela, separadas por um respiro.
pub fn block(theme: &Theme) -> container::Style {
    let c = colors(theme);
    let border = border::rounded(RADIUS).width(1).color(c.edge);
    container::Style { border, ..container::background(c.subtle) }
}

/// Texto para copiar e área funda.
pub fn inset(theme: &Theme) -> container::Style {
    let c = colors(theme);
    container::Style { border: frame(c.strong_edge), ..container::background(c.inset) }
}

/// Aviso com a cor do que aconteceu.
/// O quadradinho de uma opção de menu.
pub fn tick(is_on: bool) -> impl Fn(&Theme) -> container::Style {
    move |theme| {
        let c = colors(theme);
        let edge = if is_on { c.accent } else { c.secondary };
        container::Style {
            border: border::rounded(CHECK_RADIUS).color(edge).width(EDGE),
            ..container::Style::default()
        }
    }
}

pub fn alert(pick: Pick) -> impl Fn(&Theme) -> container::Style {
    move |theme| {
        let color = pick(colors(theme));
        container::Style {
            border: frame(color.scale_alpha(0.45)),
            ..container::background(color.scale_alpha(0.15))
        }
    }
}

/// O número do que há por ler.
pub fn count(theme: &Theme) -> container::Style {
    let c = colors(theme);
    container::Style {
        text_color: Some(c.on_notice),
        border: border::rounded(SMALL_RADIUS),
        ..container::background(c.notice)
    }
}

/// Selo pequeno.
pub fn badge(pick: Pick) -> impl Fn(&Theme) -> container::Style {
    move |theme| {
        let color = pick(colors(theme));
        container::Style {
            text_color: Some(color),
            border: border::rounded(SMALL_RADIUS),
            ..container::background(color.scale_alpha(0.16))
        }
    }
}

/// Se um amigo está online. O contorno separa a marca da foto embaixo dela.
/// `None` para quem está fora.
pub fn dot(mood: Option<Mood>) -> impl Fn(&Theme) -> container::Style {
    move |theme| {
        let c = colors(theme);
        let color = mood_color(mood)(c);
        let border = border::rounded(4).color(c.subtle).width(2);
        container::Style { border, ..container::background(color) }
    }
}

/// A cor de destaque, para quem não recebe o tema ao desenhar.
pub const fn accent(dark: bool) -> Color {
    if dark { DARK.accent } else { LIGHT.accent }
}

/// Atrás de um pedaço de código.
pub fn code(dark: bool) -> Color {
    if dark { DARK.strong_edge.scale_alpha(0.55) } else { LIGHT.strong_edge.scale_alpha(0.45) }
}

/// O que tapa um spoiler.
pub const fn lid(dark: bool) -> Color {
    if dark { DARK.secondary } else { LIGHT.secondary }
}

/// A cor de cada status.
pub fn mood_color(mood: Option<Mood>) -> Pick {
    match mood {
        Some(Mood::Online) => |c| c.success,
        Some(Mood::Away) => |c| c.warning,
        Some(Mood::Busy) => |c| c.danger,
        Some(Mood::Invisible) | None => |c| c.muted,
    }
}

/// Como está a voz de alguém, na cor do contorno.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Voice {
    #[default]
    Quiet,
    Speaking,
    /// Só com o microfone desligado: ainda ouve.
    Muted,
    /// Não fala nem ouve.
    Deaf,
    /// Com o próprio áudio reduzido, e calado agora.
    Reduced,
    /// Silenciado por mim, e só para mim.
    Silenced,
}

impl Voice {
    const fn edge(self, c: &Colors, quiet: Color) -> Color {
        match self {
            Self::Quiet => quiet,
            Self::Speaking => c.success,
            Self::Muted => c.hushed,
            Self::Deaf => c.danger,
            Self::Reduced | Self::Silenced => c.warning,
        }
    }
}

/// Cartão de uma pessoa. O contorno é verde para quem fala, lilás para quem está sem microfone,
/// vermelho para quem também não ouve e amarelo para quem reduziu o próprio áudio.
pub fn tile(voice: Voice) -> impl Fn(&Theme) -> container::Style {
    move |theme| {
        let c = colors(theme);
        let edge = voice.edge(c, c.edge);
        container::Style { border: frame(edge).width(2), ..container::background(c.surface) }
    }
}

/// Alguém na lista de um canal de voz: o mesmo contorno do cartão, sem ele quando não há o que dizer.
pub fn seat(voice: Voice) -> impl Fn(&Theme) -> container::Style {
    move |theme| {
        let edge = voice.edge(colors(theme), Color::TRANSPARENT);
        container::Style { border: frame(edge).width(1), ..container::Style::default() }
    }
}

/// Do nada, em cima, ao escuro, embaixo: um texto se lê sobre qualquer imagem, nos dois temas.
pub fn shade(_: &Theme) -> container::Style {
    let dark = |alpha| Color::from_rgba(0.0, 0.0, 0.0, alpha);
    let fall = iced::gradient::Linear::new(iced::Degrees(180.0))
        .add_stop(0.0, dark(0.0))
        .add_stop(1.0, dark(0.82));
    container::Style {
        text_color: Some(Color::WHITE),
        border: border::rounded(RADIUS - 2.0),
        ..container::background(iced::Background::Gradient(fall.into()))
    }
}

/// Fundo de um vídeo, escuro nos dois temas.
pub fn film(_: &Theme) -> container::Style {
    let border = border::rounded(SMALL_RADIUS).width(1).color(DARK.edge);
    container::Style { border, ..container::background(DARK.background) }
}

pub fn avatar(index: usize, voice: Voice) -> impl Fn(&Theme) -> container::Style {
    move |theme| {
        let c = colors(theme);
        let (fill, ink) = c.avatars[index % c.avatars.len()];
        let edge = voice.edge(c, fill);
        container::Style {
            text_color: Some(ink),
            border: frame(edge).width(2),
            ..container::background(fill)
        }
    }
}

/// Aviso pequeno, por cima do que estiver na tela.
pub fn toast(pick: Pick) -> impl Fn(&Theme) -> container::Style {
    move |theme| {
        let c = colors(theme);
        let edge = mix(c.strong_edge, pick(c), 0.55);
        container::Style {
            text_color: Some(c.text),
            border: frame(edge),
            ..container::background(c.elevated)
        }
    }
}

/// No lugar da imagem larga de quem não escolheu uma.
pub fn cover(index: usize, corners: border::Radius) -> impl Fn(&Theme) -> container::Style {
    move |theme| {
        let c = colors(theme);
        let (fill, ink) = c.avatars[index % c.avatars.len()];
        let border = border::rounded(corners);
        container::Style { border, ..container::background(mix(fill, ink, 0.18)) }
    }
}

/// Contorno da foto por cima da imagem larga, da cor do quadro.
pub fn ring(theme: &Theme) -> container::Style {
    let c = colors(theme);
    container::Style { border: border::rounded(RADIUS + 4.0), ..container::background(c.surface) }
}

/// Escurece a tela atrás de um diálogo.
pub fn veil(_: &Theme) -> container::Style {
    container::background(Color::BLACK.scale_alpha(0.6))
}

// ---------- campos

pub fn input(theme: &Theme, status: text_input::Status) -> text_input::Style {
    let c = colors(theme);
    let edge = match status {
        text_input::Status::Focused { .. } => c.accent,
        text_input::Status::Hovered => c.muted,
        text_input::Status::Active | text_input::Status::Disabled => c.strong_edge,
    };
    text_input::Style {
        background: c.inset.into(),
        border: frame(edge),
        icon: c.secondary,
        placeholder: c.muted,
        value: c.text,
        selection: c.accent.scale_alpha(0.35),
    }
}

pub fn select(theme: &Theme, status: pick_list::Status) -> pick_list::Style {
    let c = colors(theme);
    let edge = match status {
        pick_list::Status::Opened { .. } => c.accent,
        pick_list::Status::Hovered => c.muted,
        pick_list::Status::Active => c.strong_edge,
    };
    pick_list::Style {
        text_color: c.text,
        placeholder_color: c.muted,
        handle_color: c.secondary,
        background: c.inset.into(),
        border: frame(edge),
    }
}

pub fn menu(theme: &Theme) -> menu::Style {
    let c = colors(theme);
    menu::Style {
        background: c.elevated.into(),
        border: frame(c.strong_edge),
        text_color: c.text,
        selected_text_color: c.accent,
        selected_background: c.accent.scale_alpha(0.14).into(),
        shadow: Shadow::default(),
    }
}

pub fn check(theme: &Theme, status: checkbox::Status) -> checkbox::Style {
    let c = colors(theme);
    let (checkbox::Status::Active { is_checked }
    | checkbox::Status::Hovered { is_checked }
    | checkbox::Status::Disabled { is_checked }) = status;
    let hovered = matches!(status, checkbox::Status::Hovered { .. });
    let edge = if is_checked || hovered { c.accent } else { c.strong_edge };
    checkbox::Style {
        background: if is_checked { c.accent } else { c.inset }.into(),
        icon_color: c.on_accent,
        border: border::rounded(CHECK_RADIUS).width(EDGE).color(edge),
        text_color: Some(c.text),
    }
}

pub fn choice(theme: &Theme, status: radio::Status) -> radio::Style {
    let c = colors(theme);
    let (radio::Status::Active { is_selected } | radio::Status::Hovered { is_selected }) = status;
    let hovered = matches!(status, radio::Status::Hovered { .. });
    radio::Style {
        background: c.inset.into(),
        dot_color: c.accent,
        border_width: EDGE,
        border_color: if is_selected || hovered { c.accent } else { c.strong_edge },
        text_color: Some(c.text),
    }
}

/// As barras de arrastar têm desenho próprio. Ver `volume.rs`. Do Iced fica só o tamanho da peça.
pub fn grip(_: &Theme, _: slider::Status) -> slider::Style {
    let none = iced::Background::Color(Color::TRANSPARENT);
    slider::Style {
        rail: slider::Rail { backgrounds: (none, none), width: 0.0, border: Border::default() },
        handle: slider::Handle {
            shape: slider::HandleShape::Rectangle { width: 20, border_radius: 0.into() },
            background: none,
            border_width: 0.0,
            border_color: Color::TRANSPARENT,
        },
    }
}

pub fn meter(theme: &Theme) -> progress_bar::Style {
    let c = colors(theme);
    progress_bar::Style {
        background: c.pressed.into(),
        bar: c.success.into(),
        border: border::rounded(SMALL_RADIUS),
    }
}

pub fn scroll(theme: &Theme, status: scrollable::Status) -> scrollable::Style {
    let c = colors(theme);
    let mut style = scrollable::default(theme, status);
    let active = !matches!(status, scrollable::Status::Active { .. });
    for rail in [&mut style.vertical_rail, &mut style.horizontal_rail] {
        rail.background = None;
        rail.scroller.background = if active { c.muted } else { c.strong_edge }.into();
        rail.scroller.border = border::rounded(4);
    }
    style
}

#[cfg(test)]
mod tests {
    use super::*;

    fn contrast(a: Color, b: Color) -> f32 {
        let (a, b) = (a.relative_luminance(), b.relative_luminance());
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    #[test]
    fn text_is_readable_in_every_theme() {
        for (tone, c, least) in [
            (Tone::Dark, &DARK, 4.5),
            (Tone::Light, &LIGHT, 4.5),
            (Tone::Oled, &OLED, 4.5),
            (Tone::Contrast, &CONTRAST, 7.0),
        ] {
            let mut pairs = vec![
                (c.on_accent, c.accent),
                (c.on_accent, c.accent_hover),
                (c.on_danger, c.danger),
                (c.on_danger, c.danger_hover),
                (c.on_notice, c.notice),
            ];
            for surface in [c.background, c.subtle, c.surface, c.elevated, c.inset] {
                pairs.extend([
                    (c.text, surface),
                    (c.secondary, surface),
                    (c.hushed, surface),
                    (c.fresh, surface),
                ]);
            }
            pairs.extend(c.avatars.iter().map(|(fill, ink)| (*ink, *fill)));
            for (ink, fill) in pairs {
                assert!(contrast(ink, fill) >= least, "{ink:?} sobre {fill:?}");
            }
            let theme = new(tone);
            assert!(std::ptr::eq(colors(&theme), c));
            assert_eq!(theme.extended_palette().is_dark, tone.is_dark());
        }
        // No alto contraste, as bordas também precisam aparecer bem.
        for edge in [CONTRAST.edge, CONTRAST.strong_edge, CONTRAST.muted] {
            assert!(contrast(edge, CONTRAST.background) >= 4.5);
        }
    }
}
