//! O arquivo de uma denúncia: a conversa, para uma pessoa ler e um perito conferir.

use std::fmt::Write as _;

use bandolargo_hub::Said;
use bandolargo_i18n::Texts;
use bandolargo_network::{Content, Proof, PublicKey, STAMP_KEY, code, hash};

use crate::journal::{CallLog, Entry, What, Who};

/// O texto vem de quem está sendo denunciado: nada dele pode virar parte da página.
fn safe(text: &str) -> String {
    text.chars().fold(String::with_capacity(text.len()), |mut all, letter| {
        match letter {
            '&' => all.push_str("&amp;"),
            '<' => all.push_str("&lt;"),
            '>' => all.push_str("&gt;"),
            '"' => all.push_str("&quot;"),
            '\'' => all.push_str("&#39;"),
            '\n' => all.push_str("<br>"),
            letter => all.push(letter),
        }
        all
    })
}

/// Data, hora e fuso, por extenso o bastante para não deixar dúvida.
fn when(at: u64) -> String {
    let seconds = at / 1000;
    let Some(moment) = bandolargo_window::local_moment(seconds) else {
        return format!("{seconds} s UTC");
    };
    let offset = moment.offset(seconds);
    let sign = if offset < 0 { '-' } else { '+' };
    let (hours, minutes) = (offset.abs() / 60, offset.abs() % 60);
    let bandolargo_window::Moment { year, month, day, hour, minute, second } = moment;
    format!(
        "{year:04}-{month:02}-{day:02} {hour:02}:{minute:02}:{second:02} \
         (UTC{sign}{hours:02}:{minutes:02})"
    )
}

/// Se esta linha entra em uma denúncia contra `about`. Uma conversa particular com outra pessoa
/// não tem nada a ver com ela, e fica de fora.
fn belongs(entry: &Entry, about: &Who) -> bool {
    match &entry.what {
        What::Said { who, to: Some(to), .. } | What::File { who, to: Some(to), .. } => {
            who.is(about) || to.is(about)
        }
        _ => true,
    }
}

const STYLE: &str = "body{font:14px/1.5 system-ui,sans-serif;margin:32px auto;max-width:1000px;\
    padding:0 16px;color:#111}h1{font-size:22px}h2{font-size:16px;margin-top:28px}\
    table{border-collapse:collapse;width:100%}\
    td,th{border:1px solid #bbb;padding:6px 8px;text-align:left;vertical-align:top;\
    overflow-wrap:anywhere}th{background:#eee}tr.about{background:#fdeaea}\
    pre{white-space:pre-wrap;overflow-wrap:anywhere;font-size:11px;border:1px solid #bbb;padding:8px}";

/// A página inteira, que abre em qualquer navegador e vira PDF pela impressão.
pub fn page(t: &Texts, log: &CallLog, about: &Who, now: u64) -> String {
    let s = &t.safety;
    let entries: Vec<_> = log.entries.iter().filter(|entry| belongs(entry, about)).collect();
    let mut out = String::new();
    let mut add = |text: &str| out.push_str(text);
    add("<!DOCTYPE html>\n<html><head><meta charset=\"utf-8\">");
    // Mesmo que algo escapasse, o navegador não executa nem busca nada.
    add("<meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'none'; \
         style-src 'unsafe-inline'\">");
    add(&format!("<title>{}</title><style>{STYLE}</style></head><body>", safe(s.doc_title)));
    add(&format!("<h1>{}</h1><table>", safe(s.doc_title)));
    let whose = |who: &Who| {
        let key = who.key.map(|key| format!(" ({})", code(key))).unwrap_or_default();
        let mine = if who.mine { format!(" ({})", s.doc_you) } else { key };
        safe(&format!("{}{mine}", who.name))
    };
    for (name, value) in [
        (s.doc_reported, whose(about)),
        (s.doc_room, safe(&log.room)),
        (s.doc_from, when(log.call)),
        (s.doc_made, when(now)),
    ] {
        add(&format!("<tr><th>{}</th><td>{value}</td></tr>", safe(name)));
    }
    add(&format!("</table><p>{}</p><h2>{}</h2><table><tr>", safe(s.doc_note), safe(s.doc_people)));
    for name in [s.doc_when, s.doc_who, s.doc_event, s.doc_code, s.doc_ip] {
        add(&format!("<th>{}</th>", safe(name)));
    }
    add("</tr>");
    for entry in &entries {
        let (who, event) = match &entry.what {
            What::Here(who) => (who, s.doc_here),
            What::Left(who) => (who, s.doc_left),
            _ => continue,
        };
        let key = who.key.map_or_else(|| "—".to_owned(), code);
        let address = who.address.as_deref().unwrap_or("—");
        add(&format!(
            "<tr{}><td>{}</td><td>{}</td><td>{}</td><td>{key}</td><td>{}</td></tr>",
            if who.is(about) { " class=\"about\"" } else { "" },
            when(entry.at),
            safe(&who.name),
            safe(event),
            safe(address),
        ));
    }
    add(&format!("</table><h2>{}</h2><table><tr>", safe(s.doc_messages)));
    for name in [s.doc_when, s.doc_who, s.doc_event, s.doc_signature] {
        add(&format!("<th>{}</th>", safe(name)));
    }
    add("</tr>");
    let mut proofs: Vec<&Proof> = Vec::new();
    for entry in &entries {
        let (who, to, words, proof) = match &entry.what {
            What::Said { who, to, text, proof } => (who, to, safe(text), proof.as_deref()),
            What::File { who, to, number, name, size } => {
                let proof = proof_of(&log.entries, who, *number);
                let mut words = safe(&(s.doc_file)(name));
                let _ = write!(words, "<br>{size} bytes");
                if let Some(Content::File { sha256, .. }) =
                    proof.map(|proof| &proof.statement.content)
                {
                    let _ = write!(words, "<br>SHA-256: {}", safe(sha256));
                }
                (who, to, words, proof)
            }
            _ => continue,
        };
        // Conferida de novo aqui, e não só quando chegou.
        let proof = proof.filter(|proof| proof.is_valid());
        proofs.extend(proof);
        let private =
            to.as_ref().map(|to| format!("<b>{}</b><br>", safe(&(s.doc_private)(&to.name))));
        add(&format!(
            "<tr{}><td>{}</td><td>{}</td><td>{}{words}</td><td>{}</td></tr>",
            if who.is(about) { " class=\"about\"" } else { "" },
            when(entry.at),
            whose(who),
            private.unwrap_or_default(),
            safe(if proof.is_some() { s.doc_signed } else { s.doc_unsigned }),
        ));
    }
    add(&format!(
        "</table><h2>{}</h2><p>{}</p><pre>",
        safe(s.doc_technical),
        safe(s.doc_technical_text)
    ));
    let stamps = log.stamps();
    for proof in proofs {
        add(&safe(&serde_json::to_string(proof).unwrap_or_default()));
        add("\n");
    }
    add("</pre>");
    if !stamps.is_empty() {
        add(&format!("<h2>{}</h2><p>{}</p><table>", safe(s.doc_stamps), safe(s.doc_stamps_text)));
        for (lines, stamp) in &stamps {
            let covers = (s.doc_stamp_covers)(&lines.to_string());
            add(&format!("<tr><td>{}</td><td>{}</td></tr>", when(stamp.at), safe(&covers)));
        }
        add("</table><pre>");
        // O que não tem a ver com a denúncia vai só como resumo, para a conta fechar.
        let own = log.entries.iter().filter(|it| !matches!(it.what, What::Stamped { .. }));
        for (entry, line) in own.zip(&log.lines) {
            if belongs(entry, about) {
                add(&safe(line));
            } else {
                add(&format!("sha256:{}", PublicKey(hash(line.as_bytes()))));
            }
            add("\n");
        }
        for (lines, stamp) in stamps {
            add(&safe(&format!("{lines} {}", serde_json::to_string(stamp).unwrap_or_default())));
            add("\n");
        }
        add(&format!("Ed25519: {STAMP_KEY}</pre>"));
    }
    add("</body></html>\n");
    out
}

/// Uma mensagem de um servidor, com a assinatura que prova de quem é. `place` diz onde foi escrita.
pub fn of_message(t: &Texts, (place, server): (&str, PublicKey), said: &Said, now: u64) -> String {
    let s = &t.safety;
    let mut out = String::new();
    let mut add = |text: &str| out.push_str(text);
    add("<!DOCTYPE html>\n<html><head><meta charset=\"utf-8\">");
    add("<meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'none'; \
         style-src 'unsafe-inline'\">");
    add(&format!("<title>{}</title><style>{STYLE}</style></head><body>", safe(s.doc_title)));
    add(&format!("<h1>{}</h1><table>", safe(s.doc_title)));
    for (name, value) in [
        (s.doc_reported, safe(&format!("{} ({})", said.name, code(said.author)))),
        (s.doc_room, safe(&format!("{place} ({})", code(server)))),
        (s.doc_when, when(said.post.at)),
        (s.doc_made, when(now)),
    ] {
        add(&format!("<tr><th>{}</th><td>{value}</td></tr>", safe(name)));
    }
    add(&format!("</table><h2>{}</h2><table>", safe(s.doc_messages)));
    // O que foi escrito primeiro, e como está agora.
    let edited = said.edit.as_ref().map(|edit| (edit.at, &edit.text));
    for (at, text) in [(said.post.at, &said.post.text)].into_iter().chain(edited) {
        add(&format!("<tr><td>{}</td><td>{}</td></tr>", when(at), safe(text)));
    }
    for file in &said.post.files {
        let words = safe(&(s.doc_file)(&file.name));
        let (size, hash) = (file.size, safe(&file.sha256));
        add(&format!("<tr><td></td><td>{words}<br>{size} bytes<br>SHA-256: {hash}</td></tr>"));
    }
    let proof = serde_json::json!({
        "server": server, "author": said.author, "post": said.post, "edit": said.edit,
    });
    add(&format!(
        "</table><h2>{}</h2><p>{}</p><pre>{}</pre></body></html>\n",
        safe(s.doc_technical),
        safe(s.doc_post_text),
        safe(&proof.to_string()),
    ));
    out
}

/// A assinatura deste arquivo, anotada depois da oferta.
fn proof_of<'a>(entries: &'a [Entry], who: &Who, number: u32) -> Option<&'a Proof> {
    entries.iter().find_map(|entry| match &entry.what {
        What::Proven(proof) if Some(proof.key) == who.key => {
            Some(&**proof).filter(|proof| proof.statement.number == number)
        }
        _ => None,
    })
}

#[cfg(test)]
mod tests {
    use bandolargo_i18n::Language;
    use bandolargo_network::PublicKey;

    use super::*;

    #[test]
    fn only_what_matters_goes_in_and_nothing_runs() {
        let who = |name: &str, key: u8, mine| Who {
            name: name.into(),
            key: Some(PublicKey([key; 32])),
            address: Some(format!("200.1.2.{key}:4000")),
            mine,
        };
        let (ana, eve, bia) =
            (who("Ana", 1, true), who("<b>Eva</b>", 2, false), who("Bia", 3, false));
        let said = |from: &Who, to: Option<&Who>, text: &str| What::Said {
            who: from.clone(),
            to: to.cloned(),
            text: text.into(),
            proof: None,
        };
        let entries = [
            What::Here(eve.clone()),
            said(&eve, None, "<script>alert(1)</script>\n\"ameaça\""),
            said(&eve, Some(&ana), "só para Ana"),
            said(&ana, Some(&bia), "segredo com Bia"),
            said(&bia, None, "gente?"),
            What::File { who: eve.clone(), to: None, number: 9, name: "x.png".into(), size: 5 },
            What::Left(eve.clone()),
        ];
        let entry = |what| Entry {
            at: 1_790_000_000_000,
            call: 1_790_000_000_000,
            room: "Sala".into(),
            what,
        };
        let entries = entries.into_iter().map(entry).collect();
        let (room, lines) = ("Sala".into(), Vec::new());
        let log = CallLog { call: 1_790_000_000_000, room, entries, lines };
        for language in Language::ALL {
            let page = page(language.texts(), &log, &eve, 1_790_000_100_000);
            assert!(!page.contains("<script") && page.contains("&lt;script&gt;alert(1)"));
            assert!(!page.contains("<b>Eva") && page.contains("&lt;b&gt;Eva"));
            assert!(
                page.contains("só para Ana") && page.contains("gente?") && page.contains("x.png")
            );
            assert!(!page.contains("segredo com Bia"), "conversa de outra pessoa");
            assert!(page.contains("200.1.2.2:4000") && page.contains("2026-09-2"));
        }
    }
}
