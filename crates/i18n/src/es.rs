use crate::{CaptureTexts, CommonTexts, Texts};

pub(crate) static TEXTS: Texts = Texts {
    common: CommonTexts { language: "Idioma" },
    capture: CaptureTexts {
        window_title: "BandoLargo · Prototipo de captura",
        start: "Capturar pantalla",
        stop: "Detener captura",
        idle_hint: "Elige “Capturar pantalla” para ver aquí el monitor principal.",
        waiting_frame: "Esperando la primera imagen…",
        resolution: "Resolución",
        path: "Ruta",
        path_gpu: "Tarjeta gráfica",
        path_memory: "Memoria",
        captured: "Capturados",
        displayed: "Mostrados",
        copy_time: "Copia de pantalla",
        upload_time: "Envío a la GPU",
        total_time: "De captura a envío",
        unsupported: "La captura de pantalla aún no está disponible en este sistema.",
        failed: |reason| format!("No se pudo capturar la pantalla: {reason}"),
    },
};
