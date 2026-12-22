//! As duas imagens que cada pessoa pode enviar.

use std::ops::{Index, IndexMut};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Feed {
    Screen,
    Camera,
}

impl Feed {
    pub const ALL: [Self; 2] = [Self::Screen, Self::Camera];
}

/// Um valor para a tela e outro para a câmera.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Each<T> {
    pub screen: T,
    pub camera: T,
}

impl<T> Index<Feed> for Each<T> {
    type Output = T;

    fn index(&self, feed: Feed) -> &T {
        match feed {
            Feed::Screen => &self.screen,
            Feed::Camera => &self.camera,
        }
    }
}

impl<T> IndexMut<Feed> for Each<T> {
    fn index_mut(&mut self, feed: Feed) -> &mut T {
        match feed {
            Feed::Screen => &mut self.screen,
            Feed::Camera => &mut self.camera,
        }
    }
}
