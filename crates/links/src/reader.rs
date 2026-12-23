//! Busca a página e a imagem, sem deixar um link alcançar a rede de casa.

use std::io::Read;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, ToSocketAddrs};
use std::sync::Arc;
use std::time::Duration;

use serde::Deserialize;
use ureq::Agent;
use ureq::tls::{RootCerts, TlsConfig};

use crate::page;
use crate::{Page, host};

const TIMEOUT: Duration = Duration::from_secs(8);
/// Quanto se lê de uma página à procura do cabeçalho, e o tamanho de uma imagem.
const MOST_PAGE: u64 = 1024 * 1024;
const MOST_PICTURE: u64 = 6 * 1024 * 1024;
const MOST_TURNS: usize = 5;

pub struct Reader {
    agent: Agent,
    /// Nos testes, a página está neste computador.
    allows_home: bool,
}

impl Default for Reader {
    fn default() -> Self {
        let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
        let tls = TlsConfig::builder()
            .root_certs(RootCerts::PlatformVerifier)
            .unversioned_rustls_crypto_provider(provider)
            .build();
        let agent = Agent::config_builder()
            .tls_config(tls)
            .timeout_global(Some(TIMEOUT))
            // Cada desvio é conferido antes de ser seguido.
            .max_redirects(0)
            .max_redirects_will_error(false)
            .user_agent("Mozilla/5.0 (compatible; LinkPreview/1.0)")
            .build()
            .into();
        Self { agent, allows_home: false }
    }
}

/// Resposta do YouTube sobre um vídeo dele.
#[derive(Deserialize)]
struct Film {
    title: String,
    thumbnail_url: String,
}

impl Reader {
    /// `None` se a página não responder, ou não disser nada de si. Demora: chame fora da janela.
    pub fn look(&self, link: &str) -> Option<Page> {
        let site = host(link)?;
        if ["youtube.com", "m.youtube.com", "music.youtube.com", "youtu.be"]
            .contains(&site.as_str())
            && let Some(page) = self.youtube(link)
        {
            return Some(page);
        }
        let (address, html) = self.fetch(link, MOST_PAGE)?;
        let head = page::read(&String::from_utf8_lossy(&html));
        let title = head.title?;
        let picture = head.picture.and_then(|picture| absolute(&address, &picture));
        let picture = picture.and_then(|picture| Some(self.fetch(&picture, MOST_PICTURE)?.1));
        Some(Page { title, picture })
    }

    /// A página do vídeo muda conforme o país. Este endereço existe para prévias.
    fn youtube(&self, link: &str) -> Option<Page> {
        let about = format!("https://www.youtube.com/oembed?format=json&url={}", escaped(link));
        let Film { title, thumbnail_url } =
            serde_json::from_slice(&self.fetch(&about, MOST_PAGE)?.1).ok()?;
        // As duas primeiras não têm faixas pretas. A maior só existe em vídeos em alta resolução.
        let folder = thumbnail_url.rsplit_once('/').map_or("", |(folder, _)| folder);
        let best = [format!("{folder}/maxresdefault.jpg"), format!("{folder}/mqdefault.jpg")];
        let mut all = best.iter().chain([&thumbnail_url]);
        let picture = all.find_map(|picture| Some(self.fetch(picture, MOST_PICTURE)?.1));
        Some(Page { title, picture })
    }

    /// O começo do que houver neste endereço, e qual ele é depois dos desvios.
    fn fetch(&self, link: &str, most: u64) -> Option<(String, Vec<u8>)> {
        let mut address = link.to_owned();
        for _ in 0..MOST_TURNS {
            if !self.allows_home && !is_public(&address) {
                return None;
            }
            let mut answer = self.agent.get(&address).call().ok()?;
            if answer.status().is_redirection() {
                let to = answer.headers().get("location")?.to_str().ok()?;
                address = absolute(&address, to)?;
                continue;
            }
            let mut data = Vec::new();
            // Uma conexão cortada no fim ainda deixa o que interessa.
            let _ = answer.body_mut().as_reader().take(most).read_to_end(&mut data);
            return (!data.is_empty()).then_some((address, data));
        }
        None
    }
}

/// O endereço que `link` quer dizer dentro de uma página.
fn absolute(page: &str, link: &str) -> Option<String> {
    let link = link.trim();
    let (scheme, rest) = page.split_once("://")?;
    let site = rest.split(['/', '?', '#']).next()?;
    let whole = if link.starts_with("http://") || link.starts_with("https://") {
        link.to_owned()
    } else if let Some(other) = link.strip_prefix("//") {
        format!("{scheme}://{other}")
    } else if link.starts_with('/') {
        format!("{scheme}://{site}{link}")
    } else {
        let folder = page.split(['?', '#']).next()?.rsplit_once('/').map(|(folder, _)| folder);
        let folder = folder.filter(|folder| folder.len() > scheme.len() + 3);
        format!("{}/{link}", folder.map_or_else(|| format!("{scheme}://{site}"), str::to_owned))
    };
    (!whole.contains(char::is_whitespace)).then_some(whole)
}

fn escaped(text: &str) -> String {
    use std::fmt::Write as _;
    text.bytes().fold(String::new(), |mut all, byte| {
        if byte.is_ascii_alphanumeric() || b"-_.~".contains(&byte) {
            all.push(byte.into());
        } else {
            let _ = write!(all, "%{byte:02X}");
        }
        all
    })
}

/// Um link que alguém pediu para mandar não pode mexer no roteador nem em outro aparelho da casa.
fn is_public(address: &str) -> bool {
    let Some((scheme, rest)) = address.split_once("://") else { return false };
    let port = match scheme.to_ascii_lowercase().as_str() {
        "https" => 443,
        "http" => 80,
        _ => return false,
    };
    let place = rest.split(['/', '?', '#', '\\']).next().unwrap_or_default();
    // Com senha ou porta no meio, não é um link comum.
    if place.contains(['@', ':', '[']) {
        return false;
    }
    let Ok(all) = (place, port).to_socket_addrs() else { return false };
    let all: Vec<_> = all.map(|address| address.ip()).collect();
    !all.is_empty() && all.into_iter().all(is_outside)
}

fn is_outside(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(address) => is_outside_v4(address),
        IpAddr::V6(address) => is_outside_v6(address),
    }
}

const fn is_outside_v4(address: Ipv4Addr) -> bool {
    let [first, second, ..] = address.octets();
    !(address.is_private()
        || address.is_loopback()
        || address.is_link_local()
        || address.is_unspecified()
        || address.is_documentation()
        || first == 0
        || first >= 224
        || (first == 100 && second >= 64 && second < 128))
}

fn is_outside_v6(address: Ipv6Addr) -> bool {
    if let Some(inner) = address.to_ipv4() {
        return is_outside_v4(inner);
    }
    // Só a faixa que a internet usa hoje.
    address.segments()[0] & 0xE000 == 0x2000
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;
    use std::thread;

    use super::*;

    /// Um site neste computador: para cada caminho, o código, o desvio e o conteúdo.
    fn site(pages: HashMap<&'static str, (u16, &'static str, Vec<u8>)>) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut lines = BufReader::new(stream.try_clone().unwrap()).lines();
                let first = lines.next().unwrap().unwrap();
                while lines.next().is_some_and(|line| line.is_ok_and(|line| !line.is_empty())) {}
                let path = first.split(' ').nth(1).unwrap();
                let (code, to, body) = pages.get(path).cloned().unwrap_or((404, "", Vec::new()));
                let head = format!(
                    "HTTP/1.1 {code} X\r\nLocation: {to}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(head.as_bytes()).and_then(|()| stream.write_all(&body));
            }
        });
        address
    }

    #[test]
    fn page_and_picture_are_read_after_a_turn() {
        let html =
            b"<meta property=og:title content='Um gol'><meta property=og:image content=/foto.png>";
        let home = site(HashMap::from([
            ("/curto", (302, "/video", Vec::new())),
            ("/video", (200, "", html.to_vec())),
            ("/foto.png", (200, "", b"imagem".to_vec())),
            ("/volta", (302, "/volta", Vec::new())),
            ("/nada", (200, "", b"oi".to_vec())),
        ]));
        let reader = Reader { allows_home: true, ..Reader::default() };
        let page = reader.look(&format!("{home}/curto")).unwrap();
        assert_eq!(page, Page { title: "Um gol".into(), picture: Some(b"imagem".to_vec()) });
        for path in ["volta", "nada", "falta"] {
            assert_eq!(reader.look(&format!("{home}/{path}")), None, "{path}");
        }
        // Fora dos testes, o mesmo endereço nem é chamado.
        assert_eq!(Reader::default().look(&format!("{home}/video")), None);
    }

    #[test]
    fn home_is_out_of_reach() {
        for address in [
            "127.0.0.1",
            "10.1.2.3",
            "192.168.0.1",
            "172.16.0.1",
            "169.254.1.1",
            "100.64.0.1",
            "0.0.0.0",
            "224.0.0.1",
            "::1",
            "fe80::1",
            "fd00::1",
            "::ffff:192.168.0.1",
        ] {
            assert!(!is_outside(address.parse().unwrap()), "{address}");
        }
        for address in ["1.1.1.1", "172.32.0.1", "2606:4700::1111"] {
            assert!(is_outside(address.parse().unwrap()), "{address}");
        }
        for link in
            ["https://1.1.1.1:8080/", "https://a@1.1.1.1/", "file:///c", "http://192.168.0.1/"]
        {
            assert!(!is_public(link), "{link}");
        }
    }

    #[test]
    fn addresses_inside_a_page_become_whole() {
        let is = |link: &str, whole: &str| {
            assert_eq!(absolute("https://a.com/b/c?d", link).as_deref(), Some(whole));
        };
        is("/x.jpg", "https://a.com/x.jpg");
        is("x.jpg", "https://a.com/b/x.jpg");
        is("//cdn.com/x", "https://cdn.com/x");
        is(" http://z.com ", "http://z.com");
        assert_eq!(absolute("https://a.com", "x").as_deref(), Some("https://a.com/x"));
        assert_eq!(escaped("https://a.com/?v=ã&b"), "https%3A%2F%2Fa.com%2F%3Fv%3D%C3%A3%26b");
    }

    #[test]
    #[ignore = "liga para o YouTube e outros sites"]
    fn real_sites_have_previews() {
        for link in [
            "https://www.youtube.com/watch?v=jNQXAC9IVRw",
            "https://youtu.be/dQw4w9WgXcQ",
            "https://vimeo.com/76979871",
            "https://github.com/rust-lang/rust",
        ] {
            let start = std::time::Instant::now();
            let page = Reader::default().look(link);
            let size = page.as_ref().and_then(|page| page.picture.as_ref()).map(Vec::len);
            println!(
                "{link}: {:?}, imagem {size:?}, {:?}",
                page.map(|it| it.title),
                start.elapsed()
            );
        }
    }
}
