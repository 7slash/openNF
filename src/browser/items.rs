use super::Item;
use std::{ops::Index, sync::Arc};

// Clone just the page being edited if another reader still has the old snapshot.
const PAGE: usize = 256;

#[derive(Default, Clone)]
pub struct Items {
    pages: Arc<Vec<Arc<Vec<Item>>>>,
    len: usize,
}

impl From<Vec<Item>> for Items {
    fn from(items: Vec<Item>) -> Self {
        let len = items.len();
        let mut items = items.into_iter();
        let pages = (0..len.div_ceil(PAGE))
            .map(|_| Arc::new(items.by_ref().take(PAGE).collect()))
            .collect();
        Self {
            pages: Arc::new(pages),
            len,
        }
    }
}

impl Index<usize> for Items {
    type Output = Item;

    fn index(&self, idx: usize) -> &Item {
        &self.pages[idx / PAGE][idx % PAGE]
    }
}

impl Items {
    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn iter(&self) -> impl Iterator<Item = &Item> {
        self.pages.iter().flat_map(|page| page.iter())
    }

    pub(super) fn get_mut(&mut self, idx: usize) -> &mut Item {
        let pages = Arc::make_mut(&mut self.pages);
        &mut Arc::make_mut(&mut pages[idx / PAGE])[idx % PAGE]
    }
}
