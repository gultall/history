#![allow(dead_code)] // Rendering and syscall entry points run in guest qualification.

#[path = "../payloads/app_menu.rs"]
mod app_menu;
#[path = "../payloads/lib/buffer.rs"]
mod buffer;
#[path = "../payloads/card_games/cards_art.rs"]
mod cards_art;
#[path = "../payloads/card_games/deck.rs"]
mod deck;
#[path = "../payloads/desktop.rs"]
mod desktop;
#[path = "../payloads/lib/fs.rs"]
mod fs;
#[path = "../payloads/card_games/pine.rs"]
mod pine;
#[path = "../payloads/card_games/scopa.rs"]
mod scopa;
#[path = "../payloads/card_games/score.rs"]
mod score;
#[path = "../payloads/lib/shuffle.rs"]
mod shuffle;
#[path = "../payloads/card_games/summit.rs"]
mod summit;
#[path = "../payloads/lib/ui_font.rs"]
mod ui_font;

#[test]
fn shipped_decks_have_distinct_faces_and_a_back() {
    use cards_art::{Deck, Face, HEIGHT, WIDTH};
    use deck::Card;
    for (kind, bytes, count) in [
        (
            Deck::French,
            include_bytes!("../vendor/playing-cards/french.deck").as_slice(),
            52,
        ),
        (
            Deck::Neapolitan,
            include_bytes!("../vendor/playing-cards/neapolitan.deck").as_slice(),
            40,
        ),
    ] {
        let rendered: Vec<Vec<_>> = (0..=count)
            .map(|index| {
                let face =
                    Face::from_deck(bytes, kind, (index < count).then_some(Card(index))).unwrap();
                (0..WIDTH * HEIGHT).map(|pixel| face.pixel(pixel)).collect()
            })
            .collect();
        for (index, face) in rendered.iter().enumerate() {
            assert!(!rendered[..index].contains(face));
            assert!(face.iter().any(|&pixel| pixel != face[0]));
        }
        assert!(Face::from_deck(bytes, kind, Some(Card(count))).is_none());
        assert!(Face::from_deck(&bytes[1..], kind, None).is_none());
    }
}
