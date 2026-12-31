//! Fixed-size indexed RGB decks installed with the system image.
use crate::deck::Card;
use crate::desktop::{Mapping, Result};
use crate::fs;
use gultall_syscall as p;

pub(super) const WIDTH: usize = 96;
pub(super) const HEIGHT: usize = 144;
const PALETTE: usize = 256 * 3;
const FACE: usize = PALETTE + WIDTH * HEIGHT;

#[derive(Clone, Copy)]
pub(super) enum Deck {
    French,
    Neapolitan,
}

impl Deck {
    fn path(self) -> &'static [u8] {
        match self {
            Self::French => b"/usr/share/cards/french.deck",
            Self::Neapolitan => b"/usr/share/cards/neapolitan.deck",
        }
    }

    const fn faces(self) -> usize {
        match self {
            Self::French => 52,
            Self::Neapolitan => 40,
        }
    }
}

/// Owns a private copy of one read-only system asset for the life of a game.
/// Short reads are retried, while wrong-length assets and premature EOF fail launch.
pub(super) struct Atlas {
    deck: Deck,
    data: Mapping,
}

impl Atlas {
    pub(super) fn load(deck: Deck) -> Result<Self> {
        let file = fs::open(deck.path(), 0, p::FS_READ | p::FS_METADATA, None)?;
        let meta = fs::stat(&file)?;
        let size = (deck.faces() + 1) * FACE;
        if meta.kind != p::FS_FILE_KIND || meta.bytes != size as u64 {
            return Err(-22);
        }
        let data = Mapping::new(size)?;
        // SAFETY: data owns a live, private writable mapping of at least size bytes.
        let bytes = unsafe { core::slice::from_raw_parts_mut(data.ptr.as_ptr(), size) };
        let mut offset = 0;
        while offset < size {
            let end = (offset + 64 * 1024).min(size);
            let count = fs::read(&file, offset, &mut bytes[offset..end])?;
            if count == 0 {
                return Err(-5);
            }
            offset += count;
        }
        Ok(Self { deck, data })
    }

    pub(super) fn face(&self, card: Option<Card>) -> Face<'_> {
        // SAFETY: load filled all records, which are now shared read-only until drop.
        let bytes = unsafe {
            core::slice::from_raw_parts(self.data.ptr.as_ptr(), (self.deck.faces() + 1) * FACE)
        };
        Face::from_deck(bytes, self.deck, card).expect("validated deck and card")
    }
}

pub(super) struct Face<'a>(&'a [u8]);

impl<'a> Face<'a> {
    pub(super) fn from_deck(bytes: &'a [u8], deck: Deck, card: Option<Card>) -> Option<Self> {
        let count = deck.faces();
        if bytes.len() != (count + 1) * FACE {
            return None;
        }
        let index = match card {
            Some(Card(index)) if usize::from(index) < count => usize::from(index),
            Some(_) => return None,
            None => count,
        };
        Some(Self(&bytes[index * FACE..][..FACE]))
    }

    pub(super) fn pixel(&self, index: usize) -> u32 {
        let color = usize::from(self.0[PALETTE + index]) * 3;
        let [r, g, b] = self.0[color..][..3].try_into().unwrap();
        u32::from_be_bytes([0, r, g, b])
    }
}
