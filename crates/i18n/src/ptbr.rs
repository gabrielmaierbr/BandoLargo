use crate::{CaptureTexts, CommonTexts, Texts};

pub(crate) static TEXTS: Texts = Texts {
    common: CommonTexts { language: "Idioma" },
    capture: CaptureTexts {
        window_title: "BandoLargo · Protótipo de captura",
        start: "Capturar tela",
        stop: "Parar captura",
        idle_hint: "Escolha “Capturar tela” para ver o monitor principal aqui.",
        waiting_frame: "Aguardando a primeira imagem…",
        resolution: "Resolução",
        path: "Caminho",
        path_gpu: "Placa de vídeo",
        path_memory: "Memória",
        captured: "Capturados",
        displayed: "Exibidos",
        copy_time: "Cópia da tela",
        upload_time: "Envio à GPU",
        total_time: "Captura até envio",
        unsupported: "A captura de tela ainda não está disponível neste sistema.",
        failed: |reason| format!("Não foi possível capturar a tela: {reason}"),
    },
};
