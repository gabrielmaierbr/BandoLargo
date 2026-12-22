/// Todos os textos do programa, agrupados por tela.
///
/// Textos com valores são funções, porque a ordem das palavras muda por idioma.
#[derive(Debug)]
pub struct Texts {
    pub common: CommonTexts,
    pub capture: CaptureTexts,
}

#[derive(Debug)]
pub struct CommonTexts {
    pub language: &'static str,
}

#[derive(Debug)]
pub struct CaptureTexts {
    pub window_title: &'static str,
    pub start: &'static str,
    pub stop: &'static str,
    pub idle_hint: &'static str,
    pub waiting_frame: &'static str,
    pub resolution: &'static str,
    pub path: &'static str,
    pub path_gpu: &'static str,
    pub path_memory: &'static str,
    pub captured: &'static str,
    pub displayed: &'static str,
    pub copy_time: &'static str,
    pub upload_time: &'static str,
    pub total_time: &'static str,
    pub unsupported: &'static str,
    pub failed: fn(&str) -> String,
}
