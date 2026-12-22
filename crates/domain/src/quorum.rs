//! Maioria, para só existir um anfitrião quando a sala se parte.

/// Mais da metade de quem estava na sala antes da queda, contando quem caiu.
pub const fn has_majority(present: usize, before: usize) -> bool {
    present * 2 > before
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_sides_never_both_win() {
        for before in 1..=15 {
            for side in 0..=before {
                assert!(!(has_majority(side, before) && has_majority(before - side, before)));
            }
        }
        assert!(has_majority(2, 3));
        // Metade não basta: do outro lado pode haver um anfitrião vivo.
        assert!(!has_majority(1, 2) && !has_majority(2, 4));
    }
}
