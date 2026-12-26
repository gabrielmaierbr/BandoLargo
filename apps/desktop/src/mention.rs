//! Marcar alguém com @ na conversa de um servidor.
//!
//! A marca é só o nome, no meio do texto: assim ela vale em qualquer versão do servidor, e um
//! programa antigo a mostra como foi escrita. Com dois membros de mesmo nome, vão junto as quatro
//! primeiras letras do ID.

use std::ops::Range;

use nekoyobu_hub::{Access, Member, Said};
use nekoyobu_network::{PublicKey, code};

/// Letras de um nome, e de sobra.
const LONGEST: usize = 40;
/// Quantas pessoas a lista oferece.
pub const OFFERED: usize = 6;

/// Um nome no texto, e a quem ele pode se referir.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mark {
    pub range: Range<usize>,
    pub who: Vec<PublicKey>,
}

fn is_same(one: char, other: char) -> bool {
    one == other || one.to_lowercase().eq(other.to_lowercase())
}

/// Até onde `text` começa com este nome, em bytes.
fn starts_with(text: &str, name: &str) -> Option<usize> {
    let mut rest = text.chars();
    let begins = !name.is_empty()
        && name.chars().all(|want| rest.next().is_some_and(|got| is_same(got, want)));
    begins.then(|| text.len() - rest.as_str().len())
}

fn is_word(letter: Option<char>) -> bool {
    letter.is_some_and(char::is_alphanumeric)
}

/// As primeiras letras do ID, que separam quem tem o mesmo nome.
fn short(key: PublicKey) -> String {
    code(key).chars().take(4).collect()
}

/// Todas as marcas de um texto. O que está dentro de um link não é uma.
pub fn find(text: &str, members: &[Member]) -> Vec<Mark> {
    if members.is_empty() || !text.contains('@') {
        return Vec::new();
    }
    let links = nekoyobu_links::find(text);
    let mut all: Vec<Mark> = Vec::new();
    for (at, _) in text.match_indices('@') {
        let is_free = !is_word(text[..at].chars().next_back())
            && links.iter().all(|link| !link.contains(&at))
            && all.last().is_none_or(|mark| mark.range.end <= at);
        let after = &text[at + 1..];
        let named = members.iter().filter_map(|member| {
            let len = starts_with(after, &member.name)?;
            (!is_word(after[len..].chars().next())).then_some((len, member.key))
        });
        let named: Vec<_> = named.filter(|_| is_free).collect();
        // “Ana Clara” não é “Ana”.
        let Some(longest) = named.iter().map(|(len, _)| *len).max() else { continue };
        let mut who: Vec<_> =
            named.iter().filter(|(len, _)| *len == longest).map(|(_, key)| *key).collect();
        let mut end = at + 1 + longest;
        if let Some(rest) = text[end..].strip_prefix('#') {
            let one = who.iter().copied().find(|key| {
                let len = starts_with(rest, &short(*key));
                len.is_some_and(|len| !is_word(rest[len..].chars().next()))
            });
            if let Some(one) = one {
                (who, end) = (vec![one], end + 1 + short(one).len());
            }
        }
        all.push(Mark { range: at..end, who });
    }
    all
}

/// Esta pessoa foi marcada aqui.
pub fn calls(text: &str, members: &[Member], who: PublicKey) -> bool {
    find(text, members).iter().any(|mark| mark.who.contains(&who))
}

/// É para esta pessoa: ela foi marcada, ou responde a algo dela.
pub fn is_for(said: &Said, members: &[Member], who: PublicKey) -> bool {
    let answers = said.quoted.as_ref().is_some_and(|quoted| quoted.author == who);
    answers || calls(said.text(), members, who)
}

/// O que se escreveu depois do último @, se ainda se está escolhendo alguém.
fn typing(draft: &str) -> Option<(usize, &str)> {
    let at = draft.rfind('@')?;
    let after = &draft[at + 1..];
    let is_open = !is_word(draft[..at].chars().next_back())
        && !after.starts_with(char::is_whitespace)
        && after.chars().count() <= LONGEST;
    is_open.then_some((at, after))
}

/// Quem oferecer enquanto se escreve, os mais prováveis primeiro. Só quem vê o canal.
pub fn offer<'a>(
    draft: &str,
    members: &'a [Member],
    access: Option<&Access>,
    me: Option<PublicKey>,
) -> Vec<&'a Member> {
    let Some((_, typed)) = typing(draft) else { return Vec::new() };
    let sees = |it: &&Member| access.is_none_or(|access| access.lets(it.role, &it.grades));
    let fits = |member: &&'a Member| {
        let mut words = member.name.split_whitespace();
        typed.is_empty()
            || starts_with(&member.name, typed).is_some()
            || words.any(|word| starts_with(word, typed).is_some())
    };
    let all = members.iter().filter(|it| Some(it.key) != me && !it.name.is_empty());
    let mut all: Vec<_> = all.filter(sees).filter(fits).collect();
    all.sort_by_key(|it| {
        let is_start = typed.is_empty() || starts_with(&it.name, typed).is_some();
        (!is_start, !it.online, it.name.to_lowercase())
    });
    all.truncate(OFFERED);
    all
}

/// O mesmo nome em outra pessoa.
pub fn is_shared(member: &Member, members: &[Member]) -> bool {
    let is_twin = |it: &Member| {
        it.key != member.key && starts_with(&it.name, &member.name) == Some(it.name.len())
    };
    members.iter().any(is_twin)
}

/// O nome com o que o separa dos outros, se preciso.
pub fn name_of(member: &Member, members: &[Member]) -> String {
    if is_shared(member, members) {
        format!("{}#{}", member.name, short(member.key))
    } else {
        member.name.clone()
    }
}

/// O rascunho com esta pessoa marcada no lugar do que se escrevia.
pub fn complete(draft: &str, member: &Member, members: &[Member]) -> String {
    let at = typing(draft).map_or(draft.len(), |(at, _)| at);
    format!("{}@{} ", &draft[..at], name_of(member, members))
}

#[cfg(test)]
mod tests {
    use nekoyobu_hub::Role;

    use super::*;

    fn member(key: u8, name: &str) -> Member {
        Member {
            key: PublicKey([key; 32]),
            name: name.into(),
            role: Role::Member,
            online: true,
            mood: Default::default(),
            phrase: String::new(),
            face: None,
            banner: None,
            effect: None,
            grades: Vec::new(),
            hushed: Vec::new(),
            guarded: false,
            bot: false,
            made: false,
            real: None,
            color: None,
        }
    }

    #[test]
    fn a_name_after_the_sign_is_a_mark() {
        let all = [member(1, "Ana"), member(2, "Ana Clara"), member(3, "Zé"), member(4, "J.R.")];
        let who = |text: &str| -> Vec<Vec<u8>> {
            let marks = find(text, &all);
            marks.iter().map(|mark| mark.who.iter().map(|key| key.0[0]).collect()).collect()
        };
        assert_eq!(who("oi @Ana, tudo bem?"), [[1]]);
        assert_eq!(
            who("@ana clara e @ZÉ!"),
            [[2], [3]],
            "o nome mais longo, sem ligar para maiúsculas"
        );
        assert_eq!(who("(@J.R.) @Ana"), [[4], [1]]);
        for text in ["ana@zé.com", "@Anabela", "@ Ana", "Ana", "@", "@Bia", "https://a.com/@Ana"] {
            assert!(who(text).is_empty(), "{text}");
        }
        assert!(calls("vem @zé", &all, PublicKey([3; 32])));
        assert!(!calls("vem @zé", &all, PublicKey([1; 32])));
        assert_eq!(find("ação @Zé 🐱", &all)[0].range, 7..11);
    }

    #[test]
    fn the_same_name_is_told_apart_by_the_id() {
        let all = [member(1, "Leo"), member(2, "leo"), member(3, "Bia")];
        let both = &find("@Leo", &all)[0].who;
        assert_eq!(both.len(), 2, "sem o ID, vale para os dois");
        for one in &all[..2] {
            let text = complete("oi @l", one, &all);
            assert!(text.starts_with("oi @") && text.ends_with(' ') && text.contains('#'));
            let marks = find(&text, &all);
            assert_eq!(marks[0].who, [one.key]);
            assert_eq!(marks[0].range, 3..text.trim_end().len());
        }
        assert_eq!(complete("oi @b", &all[2], &all), "oi @Bia ");
    }

    #[test]
    fn who_can_see_the_channel_is_offered_while_typing() {
        let mut all =
            [member(1, "Ana Clara"), member(2, "Leo"), member(3, "Clara"), member(4, "Ze")];
        (all[2].online, all[3].grades) = (false, vec![7]);
        let me = Some(PublicKey([2; 32]));
        let names = |draft: &str, access: Option<&Access>| -> Vec<String> {
            offer(draft, &all, access, me).iter().map(|it| it.name.clone()).collect()
        };
        assert_eq!(names("oi @", None), ["Ana Clara", "Ze", "Clara"], "fora do ar por último");
        assert_eq!(names("@cla", None), ["Clara", "Ana Clara"], "o começo do nome vale mais");
        assert_eq!(names("@ana cl", None), ["Ana Clara"]);
        assert_eq!(names("@", Some(&Access::Only(vec![7]))), ["Ze"]);
        for draft in ["", "oi", "@Leo", "@Clara ", "a@cla", "@ ana"] {
            assert!(names(draft, None).is_empty(), "{draft}");
        }
    }
}
