//! Voz e vídeo de mentira, com formato válido e conteúdo conferível.

use crate::peer::Codec;

/// Voz de 10 ms a 64 kbps.
pub const VOICE_LEN: usize = 80;

/// Pacote com o índice depois do byte de configuração do Opus.
pub fn voice(index: u32) -> Vec<u8> {
    let mut data = vec![0x55; VOICE_LEN];
    data[0] = 0x78;
    data[1..5].copy_from_slice(&index.to_be_bytes());
    data
}

pub fn voice_index(data: &[u8]) -> Option<u32> {
    if data.len() != VOICE_LEN {
        return None;
    }
    Some(u32::from_be_bytes(data.get(1..5)?.try_into().ok()?))
}

/// Conteúdo do quadro. Sem zeros, para não imitar os separadores do H.264.
pub fn body(index: u32, len: usize) -> Vec<u8> {
    let mut data: Vec<u8> = (0..len)
        .map(|position| {
            let mixed = (index as usize * 31 + position * 7 + position / 251) % 255;
            u8::try_from(mixed + 1).unwrap_or(1)
        })
        .collect();
    for (shift, byte) in data.iter_mut().take(4).enumerate() {
        *byte = 0x80 | u8::try_from((index >> (7 * shift)) & 0x7F).unwrap_or(0);
    }
    data
}

pub fn wrap(codec: Codec, is_key: bool, body: &[u8]) -> Vec<u8> {
    let mut frame = match codec {
        // Separador e cabeçalho de quadro completo ou parcial.
        Codec::H264 => vec![0, 0, 0, 1, if is_key { 0x65 } else { 0x41 }],
        Codec::Av1 => {
            // Bloco do tipo quadro, com o tamanho em grupos de sete bits.
            let mut header = vec![0x32];
            let mut rest = body.len();
            loop {
                let more = if rest > 0x7F { 0x80 } else { 0 };
                header.push(u8::try_from(rest & 0x7F).unwrap_or(0) | more);
                rest >>= 7;
                if rest == 0 {
                    break header;
                }
            }
        }
    };
    frame.extend_from_slice(body);
    frame
}

/// Índice de um quadro recebido, se ele chegou inteiro e sem alteração.
///
/// `sizes` traz o tamanho do conteúdo enviado em cada índice. As bibliotecas podem trocar o
/// cabeçalho, mas não o conteúdo.
pub fn video_index(received: &[u8], sizes: &[usize], next: usize) -> Option<usize> {
    let near = next.saturating_sub(120)..sizes.len();
    near.into_iter().find(|&index| {
        received.len() >= sizes[index]
            && received.len() - sizes[index] <= 16
            && u32::try_from(index).is_ok_and(|id| received.ends_with(&body(id, sizes[index])))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn voice_round_trips() {
        assert_eq!(voice_index(&voice(70_000)), Some(70_000));
        assert_eq!(voice_index(&[1, 2]), None);
    }

    #[test]
    fn video_is_recognized_only_when_intact() {
        let sizes = [500, 700, 700];
        for codec in [Codec::H264, Codec::Av1] {
            let mut frame = wrap(codec, true, &body(2, 700));
            assert_eq!(video_index(&frame, &sizes, 0), Some(2));
            frame[300] ^= 1;
            assert_eq!(video_index(&frame, &sizes, 0), None);
        }
        assert!(!body(5, 4000).contains(&0));
    }
}
