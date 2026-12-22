//! Gravação simples para conferir a qualidade em outro programa.

use std::fs::File;
use std::io::{self, BufWriter, Seek, SeekFrom, Write};
use std::path::Path;

use prototipo_video::Codec;

pub struct Writer<W: Write + Seek> {
    file: W,
    codec: Codec,
    frames: u32,
}

impl Writer<BufWriter<File>> {
    pub fn create(path: &Path, codec: Codec, size: (u32, u32), fps: u32) -> io::Result<Self> {
        Self::new(BufWriter::new(File::create(path)?), codec, size, fps)
    }
}

impl<W: Write + Seek> Writer<W> {
    fn new(mut file: W, codec: Codec, size: (u32, u32), fps: u32) -> io::Result<Self> {
        if codec == Codec::Av1 {
            // IVF: assinatura, versão 0, cabeçalho de 32 bytes, codec, tamanho e tempo.
            file.write_all(b"DKIF\0\0\x20\0AV01")?;
            for side in [size.0, size.1] {
                file.write_all(&u16::try_from(side).map_err(io::Error::other)?.to_le_bytes())?;
            }
            for value in [fps, 1, 0, 0] {
                file.write_all(&value.to_le_bytes())?;
            }
        }
        Ok(Self { file, codec, frames: 0 })
    }

    pub fn write(&mut self, data: &[u8]) -> io::Result<()> {
        if self.codec == Codec::Av1 {
            let size = u32::try_from(data.len()).map_err(io::Error::other)?;
            self.file.write_all(&size.to_le_bytes())?;
            self.file.write_all(&u64::from(self.frames).to_le_bytes())?;
        }
        self.frames += 1;
        self.file.write_all(data)
    }

    pub fn finish(mut self) -> io::Result<W> {
        if self.codec == Codec::Av1 {
            self.file.seek(SeekFrom::Start(24))?;
            self.file.write_all(&self.frames.to_le_bytes())?;
        }
        self.file.flush()?;
        Ok(self.file)
    }
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::*;

    #[test]
    fn ivf_has_header_and_frame_count() {
        let mut writer = Writer::new(Cursor::new(Vec::new()), Codec::Av1, (640, 360), 60).unwrap();
        writer.write(&[1, 2, 3]).unwrap();
        writer.write(&[4]).unwrap();
        let bytes = writer.finish().unwrap().into_inner();
        assert_eq!(&bytes[..12], b"DKIF\0\0\x20\0AV01");
        assert_eq!(bytes[12..16], [128, 2, 104, 1]);
        assert_eq!(bytes[24..28], 2_u32.to_le_bytes());
        assert_eq!(bytes.len(), 32 + (12 + 3) + (12 + 1));
        assert_eq!(bytes[32 + 15 + 4..32 + 15 + 12], 1_u64.to_le_bytes());
    }

    #[test]
    fn h264_is_written_as_is() {
        let mut writer = Writer::new(Cursor::new(Vec::new()), Codec::H264, (640, 360), 60).unwrap();
        writer.write(&[0, 0, 0, 1, 9]).unwrap();
        assert_eq!(writer.finish().unwrap().into_inner(), [0, 0, 0, 1, 9]);
    }
}
