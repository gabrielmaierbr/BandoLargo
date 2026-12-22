use crate::{CaptureTexts, CommonTexts, Texts};

pub(crate) static TEXTS: Texts = Texts {
    common: CommonTexts { language: "Language" },
    capture: CaptureTexts {
        window_title: "BandoLargo · Capture prototype",
        start: "Capture screen",
        stop: "Stop capture",
        idle_hint: "Choose “Capture screen” to see your main monitor here.",
        waiting_frame: "Waiting for the first image…",
        resolution: "Resolution",
        path: "Path",
        path_gpu: "Graphics card",
        path_memory: "Memory",
        captured: "Captured",
        displayed: "Displayed",
        copy_time: "Screen copy",
        upload_time: "GPU upload",
        total_time: "Capture to upload",
        unsupported: "Screen capture is not available on this system yet.",
        failed: |reason| format!("Could not capture the screen: {reason}"),
    },
};
