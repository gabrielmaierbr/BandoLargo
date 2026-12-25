//! Quem passa da porta de um canal: um PIN, ou só algumas pessoas escolhidas, com o aval de toda a
//! administração. Desde a 0.19.0.

use serde::{Deserialize, Serialize};

use crate::{Named, Sign};

/// Um PIN de canal.
pub fn is_pin(pin: &str) -> bool {
    (4..=32).contains(&pin.chars().count())
}

/// Alguém da administração quer que só estas pessoas vejam um canal. Nada muda até todos os outros
/// da administração concordarem: um deles pode perder o acesso.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Proposal {
    pub id: i64,
    pub of: Sign,
    pub place: String,
    pub by: Named,
    pub people: Vec<Named>,
    /// Quem ainda não respondeu.
    pub waiting: Vec<Named>,
}

/// Um canal que só algumas pessoas veem, para a administração que ficou de fora: ela sabe que ele
/// existe e de quem é, e pode apagá-lo, mas não lê nada.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Apart {
    pub of: Sign,
    pub place: String,
    pub people: Vec<Named>,
}

/// Só para a administração.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Circles {
    pub proposals: Vec<Proposal>,
    pub apart: Vec<Apart>,
}
