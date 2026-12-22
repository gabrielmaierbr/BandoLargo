//! Quem pode o quê.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    Host,
    Guest,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// Copiar o convite para chamar alguém.
    ShareInvite,
    /// Trocar o convite, e com isso anular o anterior.
    RenewInvite,
    /// Pedir aprovação de quem chega, aceitar e recusar.
    ReviewArrivals,
    RemovePerson,
    RenameRoom,
    /// Passar a sala para outra pessoa.
    HandOver,
    CloseRoom,
}

impl Role {
    pub const fn can(self, action: Action) -> bool {
        match self {
            Self::Host => true,
            Self::Guest => matches!(action, Action::ShareInvite),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guests_only_invite() {
        use Action::*;
        for action in [
            ShareInvite,
            RenewInvite,
            ReviewArrivals,
            RemovePerson,
            RenameRoom,
            HandOver,
            CloseRoom,
        ] {
            assert!(Role::Host.can(action));
            assert_eq!(Role::Guest.can(action), action == ShareInvite);
        }
    }
}
