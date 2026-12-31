//! Gap buffer checks with zeroed, fallible host storage.
mod desktop {
    use std::{cell::Cell, ptr::NonNull};

    pub type Result<T> = core::result::Result<T, i64>;
    pub struct Handle(pub u64);
    impl Handle {
        pub fn new(value: i64) -> Result<Self> {
            status(value).map(Self)
        }
    }
    pub fn status(value: i64) -> Result<u64> {
        if value < 0 {
            Err(value)
        } else {
            Ok(value as u64)
        }
    }

    thread_local! {
        static DENY: Cell<bool> = const { Cell::new(false) };
    }

    pub fn deny_allocation() {
        DENY.set(true);
    }

    pub struct Mapping {
        pub ptr: NonNull<u8>,
        pub size: usize,
        _bytes: Box<[u8]>,
    }

    impl Mapping {
        pub fn new(size: usize) -> Result<Self> {
            if DENY.get() {
                return Err(-12);
            }
            let size = size.next_multiple_of(4096);
            let mut bytes = vec![0; size].into_boxed_slice();
            let ptr = NonNull::new(bytes.as_mut_ptr()).unwrap();
            Ok(Self {
                ptr,
                size,
                _bytes: bytes,
            })
        }
    }
}

#[allow(dead_code)]
#[path = "../payloads/editor_buffer.rs"]
mod editor_buffer;

#[allow(dead_code)]
#[path = "../payloads/lib/buffer.rs"]
mod storage;

use editor_buffer::{Buffer, History, Position};

fn insert(doc: &mut Buffer, byte: u8) -> Result<(), i64> {
    let mut bytes = [0; 4];
    doc.replace(
        doc.caret,
        doc.caret,
        char::from(byte).encode_utf8(&mut bytes),
    )
}

#[test]
fn insertion_and_deletion_move_the_gap_and_preserve_the_suffix() {
    let mut doc = Buffer::new().unwrap();
    for &byte in b"first\nthird" {
        insert(&mut doc, byte).unwrap();
    }
    assert_eq!(doc.lines, 2);
    doc.move_to(6);
    for &byte in b"second\n" {
        insert(&mut doc, byte).unwrap();
    }
    assert_eq!(doc.lines, 3);
    assert_eq!(doc.line_start(15), 13);
    assert_eq!(doc.at_column(13, 2, 4), (15, 2));
    doc.move_to(5);
    doc.replace(5, 6, "").unwrap();
    assert_eq!(doc.lines, 2);
    let bytes: Vec<_> = (0..doc.len()).map(|i| doc.byte(i).unwrap()).collect();
    assert_eq!(bytes, b"firstsecond\nthird");
}

#[test]
fn failed_growth_preserves_both_sides_and_caret() {
    let mut doc = Buffer::new().unwrap();
    for byte in (b'a'..=b'z').cycle().take(4096) {
        insert(&mut doc, byte).unwrap();
    }
    doc.move_to(2390);
    let expected: Vec<_> = (0..doc.len()).map(|i| doc.byte(i).unwrap()).collect();
    desktop::deny_allocation();
    assert_eq!(insert(&mut doc, b'X'), Err(-12));
    assert_eq!(doc.caret, 2390);
    assert_eq!(doc.lines, 1);
    assert_eq!(doc.len(), expected.len());
    assert!((0..doc.len()).all(|i| doc.byte(i) == Some(expected[i])));
}

#[test]
fn tabs_advance_to_the_next_stop_without_changing_document_bytes() {
    let mut doc = Buffer::new().unwrap();
    for byte in b"ab\tc\tZ\n" {
        insert(&mut doc, *byte).unwrap();
    }
    assert_eq!(doc.column(0, 5, 4), 8);
    assert_eq!(doc.column(0, 5, 6), 12);
    assert_eq!(doc.at_column(0, 7, 4), (4, 5));
    assert_eq!(doc.nearest_column(0, 6, 4), 4);
    assert_eq!(doc.nearest_column(0, 7, 4), 5);
    assert_eq!(doc.at_column(0, 8, 4), (5, 8));
    assert_eq!(doc.at_column(0, 100, 4), (6, 9));
    assert_eq!(doc.byte(2), Some(b'\t'));
    assert_eq!(doc.byte(4), Some(b'\t'));
}

#[test]
fn replacing_a_selection_funds_the_change_and_preserves_utf8_and_newlines() {
    let mut doc = Buffer::new().unwrap();
    doc.replace(0, 0, "first\r\nΩ third").unwrap();
    doc.move_to(7);
    let selection = doc.range(5, 9).concat();
    assert_eq!(selection, "\r\nΩ".as_bytes());
    doc.replace(5, 9, "🌲\n").unwrap();
    assert_eq!(
        doc.range(0, doc.len()).concat(),
        "first🌲\n third".as_bytes()
    );
    assert_eq!(doc.lines, 2);
    assert_eq!(doc.caret, 10);
    assert_eq!(doc.previous(9), 5);

    desktop::deny_allocation();
    assert_eq!(doc.replace(0, 5, &"x".repeat(5000)), Err(-12));
    assert_eq!(
        doc.range(0, doc.len()).concat(),
        "first🌲\n third".as_bytes()
    );
    assert_eq!(doc.caret, 10);
}

#[test]
fn undo_restores_selection_and_saved_checkpoint_without_allocation() {
    let mut doc = Buffer::new().unwrap();
    let mut history = History::new();
    doc.replace(0, 0, "first\r\nΩ third").unwrap();
    doc.move_to(5);
    history.saved();
    let position = Position {
        caret: 5,
        mark: Some(9),
        row: 0,
    };
    history.replace(&mut doc, position, 5..9, "🌲").unwrap();
    assert!(history.modified());
    desktop::deny_allocation();
    assert_eq!(history.undo(&mut doc), Some((5, position)));
    assert_eq!(
        doc.range(0, doc.len()).concat(),
        "first\r\nΩ third".as_bytes()
    );
    assert_eq!(doc.caret, 5);
    assert!(!history.modified());
}

#[test]
fn failed_inverse_allocation_preserves_the_existing_undo_and_document() {
    let mut doc = Buffer::new().unwrap();
    let mut history = History::new();
    let initial = Position {
        caret: 0,
        mark: None,
        row: 0,
    };
    history
        .replace(&mut doc, initial, 0..0, "some text")
        .unwrap();
    let end = Position {
        caret: 9,
        mark: None,
        row: 0,
    };
    desktop::deny_allocation();
    assert_eq!(history.replace(&mut doc, end, 0..9, ""), Err(-12));
    assert_eq!(doc.range(0, doc.len()).concat(), b"some text");
    assert_eq!(doc.caret, end.caret);
    assert_eq!(history.undo(&mut doc), Some((0, initial)));
    assert!(!history.modified());
}

#[test]
fn grapheme_navigation_handles_each_scalar_boundary_inside_the_gap() {
    let clusters = ["x", "e\u{301}", "👍🏽", "🇺🇸", "1️⃣", "👩‍💻", "\r\n", "z"];
    let text = clusters.concat();
    let mut edges = vec![0];
    for cluster in clusters {
        edges.push(edges.last().unwrap() + cluster.len());
    }
    let mut doc = Buffer::new().unwrap();
    doc.replace(0, 0, &text).unwrap();
    for (split, _) in text.char_indices().chain([(text.len(), '\0')]) {
        doc.move_to(split);
        for adjacent in edges.windows(2) {
            assert_eq!(doc.next(adjacent[0]), adjacent[1], "gap at {split}");
            assert_eq!(doc.previous(adjacent[1]), adjacent[0], "gap at {split}");
        }
    }
    assert_eq!(doc.line_end(0), edges[6]);
    assert!(doc.line_break(edges[6]));
}

#[test]
fn inserting_a_base_before_a_combining_mark_snaps_to_the_joined_boundary() {
    let mut doc = Buffer::new().unwrap();
    doc.replace(0, 0, "\u{301}x").unwrap();
    doc.replace(0, 0, "e").unwrap();
    assert_eq!(doc.caret, 1);
    doc.snap_forward();
    assert_eq!(doc.caret, "e\u{301}".len());
}

#[test]
fn unicode_17_grapheme_break_conformance_across_the_editor_gap() {
    let suite = include_str!("../vendor/unicode-segmentation/GraphemeBreakTest.txt");
    let mut doc = Buffer::new().unwrap();
    for (line, case) in suite.lines().enumerate() {
        let mut text = String::new();
        let mut edges = Vec::new();
        for token in case.split('#').next().unwrap().split_whitespace() {
            match token {
                "×" => (),
                "÷" => edges.push(text.len()),
                code => text.push(char::from_u32(u32::from_str_radix(code, 16).unwrap()).unwrap()),
            }
        }
        if edges.is_empty() {
            continue;
        }
        doc.replace(0, doc.len(), &text).unwrap();
        for (split, _) in text.char_indices().chain([(text.len(), '\0')]) {
            doc.move_to(split);
            for (start, &edge) in edges.iter().enumerate() {
                assert!(
                    doc.boundaries(edge)
                        .eq(edges.iter().copied().skip(start + 1)),
                    "line {}, gap at {split}, scan starts at {edge}",
                    line + 1
                );
            }
            for adjacent in edges.windows(2) {
                assert_eq!(
                    doc.next(adjacent[0]),
                    adjacent[1],
                    "line {}, gap at {split}",
                    line + 1
                );
                assert_eq!(
                    doc.previous(adjacent[1]),
                    adjacent[0],
                    "line {}, gap at {split}",
                    line + 1
                );
            }
        }
    }
}

#[test]
fn history_evicts_old_records_and_can_keep_one_oversized_inverse() {
    let mut doc = Buffer::new().unwrap();
    let mut history = History::new();
    let initial = Position {
        caret: 0,
        mark: None,
        row: 0,
    };
    for i in 0..257 {
        let position = Position {
            caret: i,
            ..initial
        };
        history.replace(&mut doc, position, i..i, "a").unwrap();
    }
    for _ in 0..256 {
        assert!(history.undo(&mut doc).is_some());
    }
    assert_eq!(doc.len(), 1);
    assert!(history.undo(&mut doc).is_none());
    assert!(history.modified());

    let text = "x".repeat(8 * 1024 * 1024 + 1);
    doc.replace(0, 1, &text).unwrap();
    doc.move_to(0);
    history = History::new();
    history
        .replace(&mut doc, initial, 0..text.len(), "")
        .unwrap();
    assert_eq!(doc.len(), 0);
    assert_eq!(history.undo(&mut doc), Some((0, initial)));
    assert_eq!(doc.range(0, text.len()).concat(), text.as_bytes());
}
