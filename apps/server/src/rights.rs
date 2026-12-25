//! O que cada pessoa pode ver e fazer, pelo papel dela e pelos cargos.

use bandolargo_hub::{Access, Grade, Member, Power, Role};
use bandolargo_protocol::PublicKey;

use crate::store::Eyes;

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

    pub fn sees(&self, access: Option<&Access>) -> bool {
        access.is_none_or(|access| access.lets(self.role, &self.grades))
    }

    /// Ninguém bloqueia quem manda tanto quanto ele.
    pub fn is_above(&self, other: &Self) -> bool {
        let rank = |it: &Self| (it.role, !it.powers.is_empty());
        rank(self) > rank(other)
    }
}
