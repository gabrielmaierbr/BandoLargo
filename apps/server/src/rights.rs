//! O que cada pessoa pode ver e fazer, pelo papel dela e pelos cargos.

use bandolargo_hub::{Access, Grade, Member, Power, Role};
use bandolargo_protocol::PublicKey;

use crate::store::Eyes;

/// Quem passa por um canal.
#[derive(Debug, Clone, Default)]
pub struct Door {
    pub access: Access,
    /// Só estas pessoas, sejam da administração ou não.
    pub circle: Option<Vec<PublicKey>>,
    /// Quem já digitou o PIN. `None`: não há um.
    pub opened: Option<Vec<PublicKey>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rights {
    pub key: PublicKey,
    pub role: Role,
    grades: Vec<i64>,
    powers: Vec<Power>,
}

impl Rights {
    pub fn of(member: &Member, grades: &[Grade]) -> Self {
        let mine = grades.iter().filter(|grade| member.grades.contains(&grade.id));
        let powers = mine.flat_map(|grade| grade.powers.iter().copied()).collect();
        Self { key: member.key, role: member.role, grades: member.grades.clone(), powers }
    }

    pub fn can(&self, power: Power) -> bool {
        self.role >= Role::Admin || self.powers.contains(&power)
    }

    /// As mensagens que só alguns veem: as minhas, ou todas, para quem cuida delas.
    pub fn eyes(&self) -> Eyes {
        Eyes { key: self.key, all: self.can(Power::Messages) }
    }

    /// Sabe que o canal existe.
    pub fn sees(&self, door: &Door) -> bool {
        match &door.circle {
            Some(people) => people.contains(&self.key),
            None => door.access.lets(self.role, &self.grades),
        }
    }

    /// Passou do PIN. A administração pode trocá-lo, e por isso não precisa dele.
    pub fn passes(&self, door: &Door) -> bool {
        let is_open = door.opened.as_ref().is_none_or(|opened| opened.contains(&self.key));
        is_open || self.role >= Role::Admin
    }

    /// Lê, escreve e fala nele.
    pub fn enters(&self, door: &Door) -> bool {
        self.sees(door) && self.passes(door)
    }

    /// Ninguém bloqueia quem manda tanto quanto ele.
    pub fn is_above(&self, other: &Self) -> bool {
        let rank = |it: &Self| (it.role, !it.powers.is_empty());
        rank(self) > rank(other)
    }
}
