//! Exercise the production grid on the host using private zeroed storage.
mod desktop {
    use std::ptr::NonNull;

    pub type Result<T> = core::result::Result<T, i64>;

    thread_local! {
        static FAIL: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    }

    pub fn fail_next_allocation() {
        FAIL.set(true);
    }

    pub struct Mapping {
        pub ptr: NonNull<u8>,
        _bytes: Box<[u64]>,
    }

    impl Mapping {
        pub fn new(bytes: usize) -> Result<Self> {
            if FAIL.replace(false) {
                return Err(-12);
            }
            let mut storage = vec![0; bytes.div_ceil(size_of::<u64>())].into_boxed_slice();
            let ptr = NonNull::new(storage.as_mut_ptr()).unwrap().cast();
            Ok(Self {
                ptr,
                _bytes: storage,
            })
        }
    }
}

#[path = "../payloads/lib/emoji_catalog.rs"]
mod emoji_catalog;

#[test]
fn split_emoji_keeps_its_cell_through_wrap_reflow_overwrite_and_erase() {
    use emoji_catalog::exact;
    use terminal_grid::Grid;
    use terminal_stream::Parser;

    let mut grid = Grid::new(4, 3).unwrap();
    let mut parser = Parser::default();
    grid.feed(&mut parser, "ABC👩‍".as_bytes());
    assert_eq!((grid.x, grid.y), (4, 0));
    assert_eq!(grid.line(0)[3].emoji, exact("👩"));
    let mut grid = grid.reflow(2, 3).unwrap();
    for byte in "💻".bytes() {
        grid.feed(&mut parser, &[byte]);
    }
    assert_eq!((grid.x, grid.y), (2, 1));
    assert_ne!(exact("👩‍💻"), 0);
    assert_eq!(grid.line(1)[1].emoji, exact("👩‍💻"));
    grid.feed(&mut parser, b"X");
    assert_eq!(grid.line(2)[0].scalar, 'X');
    grid.feed(&mut parser, b"\x1b[2;2HZ");
    assert_eq!(grid.line(1)[1].scalar, 'Z');
    assert_eq!(grid.line(1)[1].emoji, 0);
    grid.feed(&mut parser, b"\x1b[3;1H\x1b[K");
    assert_eq!(grid.line(2)[0].scalar, '\0');
}

#[test]
fn terminal_flag_keycap_modifier_and_presentation_use_single_cells() {
    use emoji_catalog::exact;
    use terminal_grid::Grid;
    use terminal_stream::Parser;

    let forms = ["👍🏽", "🇺🇸", "1️⃣", "❤︎", "❤️"];
    let mut grid = Grid::new(8, 2).unwrap();
    let mut parser = Parser::default();
    grid.feed(&mut parser, forms.concat().as_bytes());
    assert_eq!(grid.x, forms.len());
    for (i, form) in forms.into_iter().enumerate() {
        let id = exact(form);
        assert_eq!(id == 0, i == 3, "{form}");
        assert_eq!(grid.line(0)[i].emoji, id);
    }
}

#[test]
fn unsupported_regional_indicator_pair_preserves_following_flag_across_reads_and_reflow() {
    use emoji_catalog::exact;
    use terminal_grid::Grid;
    use terminal_stream::Parser;

    let us = exact("🇺🇸");
    let au = exact("🇦🇺");
    assert_ne!(us, 0);
    assert_ne!(au, 0);
    assert_ne!(us, au);
    assert_eq!(exact("🇦🇦"), 0);

    // Single write: unsupported AA followed by US must not form AU.
    let mut grid = Grid::new(8, 2).unwrap();
    let mut parser = Parser::default();
    grid.feed(&mut parser, "🇦🇦🇺🇸".as_bytes());
    assert_eq!(grid.x, 3);
    assert_eq!(grid.line(0)[0].scalar, '🇦');
    assert_eq!(grid.line(0)[0].emoji, 0);
    assert_eq!(grid.line(0)[1].scalar, '🇦');
    assert_eq!(grid.line(0)[1].emoji, 0);
    assert_eq!(grid.line(0)[2].emoji, us);

    // Split byte-by-byte across reads with a reflow right after the first RI.
    let mut grid = Grid::new(8, 2).unwrap();
    let mut parser = Parser::default();
    for byte in "🇦".bytes() {
        grid.feed(&mut parser, &[byte]);
    }
    let mut grid = grid.reflow(6, 2).unwrap();
    for byte in "🇦🇺🇸".bytes() {
        grid.feed(&mut parser, &[byte]);
    }
    assert_eq!(grid.x, 3);
    assert_eq!(grid.line(0)[0].emoji, 0);
    assert_eq!(grid.line(0)[1].emoji, 0);
    assert_eq!(grid.line(0)[2].emoji, us);

    // Three As followed by US segments as [AA][AU][S] per UAX #29 GB12/GB13.
    let mut grid = Grid::new(8, 2).unwrap();
    let mut parser = Parser::default();
    grid.feed(&mut parser, "🇦🇦🇦🇺🇸".as_bytes());
    assert_eq!(grid.x, 4);
    assert_eq!(grid.line(0)[0].emoji, 0);
    assert_eq!(grid.line(0)[1].emoji, 0);
    assert_eq!(grid.line(0)[2].emoji, au);
    assert_eq!(grid.line(0)[3].scalar, '🇸');
    assert_eq!(grid.line(0)[3].emoji, 0);
}
#[path = "../payloads/terminal_grid.rs"]
mod terminal_grid;

#[path = "../core/src/terminal.rs"]
mod terminal_stream;

use terminal_grid::Grid;
use terminal_stream::{PALETTE, Parser, Style};

fn print(grid: &mut Grid, data: &[u8]) {
    grid.feed(&mut Parser::default(), data);
}

fn line(grid: &Grid, y: usize) -> Vec<u8> {
    grid.line(y)
        .iter()
        .map(|cell| u8::try_from(cell.scalar).unwrap())
        .collect()
}

#[test]
fn braille_cells_survive_split_output_and_resize() {
    let mut grid = Grid::new(8, 4).unwrap();
    let mut parser = Parser::default();
    grid.feed(&mut parser, b"\x1b[92m\xe2");
    let mut grid = grid.reflow(9, 4).unwrap();
    grid.feed(&mut parser, b"\xa1");
    grid.feed(&mut parser, b"\x81!");
    let cells = grid.line(0);
    assert_eq!(cells[0].scalar, '⡁');
    assert_eq!(cells[0].style().foreground, 10);
    assert_eq!(cells[1].scalar, '!');
    grid.feed(&mut parser, b"\xe2\x1b[0m?");
    assert_eq!(grid.line(0)[2].scalar, char::REPLACEMENT_CHARACTER);
    assert_eq!(grid.line(0)[3].scalar, '?');
}

#[test]
fn utf8_is_incremental_and_keeps_ansi_style_across_clear_and_resize() {
    let mut grid = Grid::new(8, 2).unwrap();
    let mut parser = Parser::default();
    assert!(!grid.feed(&mut parser, b"\x1b[31m\xf0\x9f"));
    assert_eq!(grid.x, 0);
    grid.clear();
    let mut grid = grid.reflow(10, 2).unwrap();
    assert!(!grid.feed(&mut parser, b"\x8c"));
    assert!(grid.feed(&mut parser, b"\xb2\x1b[mA"));
    assert_eq!(grid.line(0)[0].scalar, '🌲');
    assert_eq!(grid.line(0)[0].style().foreground, 1);
    assert_eq!(grid.line(0)[1].scalar, 'A');
    assert_eq!(grid.line(0)[1].style(), Style::default());
}

#[test]
fn malformed_prefixes_recover_before_printable_bytes_and_ignored_controls() {
    let mut grid = Grid::new(14, 2).unwrap();
    let mut parser = Parser::default();
    grid.feed(&mut parser, b"\xe2\x82A\xe0\x80\x80B\xc2\x07\xce\xa9");
    assert_eq!(
        grid.line(0)[..8]
            .iter()
            .map(|cell| cell.scalar)
            .collect::<String>(),
        "�A���B�Ω",
    );
    grid.feed(&mut parser, b"\xf0\x9f");
    assert!(grid.recover_foreground(&mut parser));
    grid.feed(&mut parser, b"!");
    assert_eq!(grid.line(0)[8].scalar, char::REPLACEMENT_CHARACTER);
    assert_eq!(grid.line(0)[9].scalar, '!');
}

#[test]
fn clearing_visible_output_preserves_scrollback_and_accepts_new_output() {
    let mut grid = Grid::new(5, 2).unwrap();
    print(&mut grid, b"old\nfirst\nnew");
    assert_eq!(grid.history_len(), 1);
    assert_eq!(grid.display_line(0)[0].scalar, 'o');
    grid.clear_display();
    assert_eq!(grid.history_len(), 1);
    assert_eq!(grid.display_line(0)[0].scalar, 'o');
    assert_eq!(line(&grid, 0), [0; 5]);
    assert_eq!(line(&grid, 1), [0; 5]);
    assert_eq!((grid.x, grid.y), (0, 0));
    print(&mut grid, b"next");
    assert_eq!(&line(&grid, 0)[..4], b"next");
}

#[test]
fn carriage_return_and_resize_preserve_text_below_cursor() {
    let mut grid = Grid::new(6, 4).unwrap();
    print(&mut grid, b"abcdef\r");

    let mut narrow = grid.reflow(3, 4).unwrap();
    assert_eq!(line(&narrow, 0), b"abc");
    assert_eq!(line(&narrow, 1), b"def");
    assert_eq!((narrow.x, narrow.y), (0, 0));

    let wide = narrow.reflow(6, 4).unwrap();
    assert_eq!(line(&wide, 0), b"abcdef");
    assert_eq!((wide.x, wide.y), (0, 0));

    print(&mut narrow, b"XY");
    let mut wide = narrow.reflow(6, 4).unwrap();
    assert_eq!(line(&wide, 0), b"XYcdef");
    assert_eq!((wide.x, wide.y), (2, 0));
    wide.clear();
    assert_eq!(line(&wide.reflow(3, 2).unwrap(), 0), [0; 3]);
}

#[test]
fn reflow_preserves_the_soft_wrap_chain_below_the_cursor() {
    let mut grid = Grid::new(9, 4).unwrap();
    print(&mut grid, b"abcdefghi\r");
    let narrow = grid.reflow(3, 4).unwrap();
    assert_eq!(line(&narrow, 2), b"ghi");
    let wide = narrow.reflow(9, 4).unwrap();
    assert_eq!(line(&wide, 0), b"abcdefghi");
    assert_eq!(line(&wide, 1), [0; 9]);
    assert_eq!((wide.x, wide.y), (0, 0));
}

#[test]
fn wrap_boundary_preserves_cursor_side_and_pending_wrap() {
    let mut grid = Grid::new(3, 3).unwrap();
    print(&mut grid, b"abc");
    let pending = grid.reflow(3, 3).unwrap();
    assert_eq!((pending.x, pending.y), (3, 0));

    print(&mut grid, b"d\x08");
    let continuation = grid.reflow(3, 3).unwrap();
    assert_eq!((continuation.x, continuation.y), (0, 1));
    let wide = continuation.reflow(6, 3).unwrap();
    assert_eq!((wide.x, wide.y), (3, 0));
}

#[test]
fn stream_style_and_cursor_survive_resize_and_recover_incrementally() {
    let mut grid = Grid::new(5, 4).unwrap();
    let mut parser = Parser::default();
    assert!(!grid.feed(&mut parser, b"\x1b[1;91;4"));
    let mut other = Grid::new(5, 4).unwrap();
    print(&mut other, b"4mZ");
    assert_eq!(line(&other, 0), [b'4', b'm', b'Z', 0, 0]);
    grid.feed(&mut parser, b"4mABCDE\x1b[?25l\x1b[22;39;49m\r");
    let mut grid = grid.reflow(3, 4).unwrap();
    assert!(!grid.cursor_visible);
    let style = Style {
        foreground: 9,
        background: 4,
        bold: true,
    };
    assert!(grid.line(0).iter().all(|cell| cell.style() == style));
    assert_eq!(grid.line(1)[1].style(), style);
    assert_eq!(PALETTE[usize::from(style.foreground)], [255, 85, 85]);
    grid.feed(
        &mut parser,
        b"\x1b[1:2m\x1b[999999A\x1b[38;5;31m\x1b]ignore\n",
    );
    grid.feed(&mut parser, b"still ignored\x07Z\x1b[?25h");
    assert_eq!(grid.line(0)[0].scalar, 'Z');
    assert_eq!(grid.line(0)[0].style(), Style::default());
    assert!(grid.cursor_visible);
}

#[test]
fn erasure_clamps_and_preserves_cursor_and_background_through_scroll() {
    let mut grid = Grid::new(4, 3).unwrap();
    let mut parser = Parser::default();
    grid.feed(&mut parser, b"aaa\nbbb\nccc\x1b[2;2f\x1b[44m\x1b[1K");
    assert_eq!(line(&grid, 1), [0, 0, b'b', 0]);
    assert_eq!(grid.line(1)[1].style().background, 4);
    assert_eq!((grid.x, grid.y), (1, 1));
    grid.feed(&mut parser, b"\x1b[65535B\x1b[65535C\x1b[1D\x1b[J\n");
    assert_eq!(line(&grid, 0), [0, 0, b'b', 0]);
    assert_eq!(grid.line(1)[2].style().background, 4);
    assert!(grid.line(2).iter().all(|cell| cell.style().background == 4));
    let mut grid = grid.reflow(4, 4).unwrap();
    assert_eq!(grid.line(0)[1].style().background, 4);
    assert!(grid.line(2).iter().all(|cell| cell.style().background == 4));
    grid.feed(&mut parser, b"\x1b[1J\x1b[49m\x1b[2K\x1b[?25l\x1b[2J");
    assert_eq!((grid.x, grid.y), (0, 2));
    assert_eq!(grid.line(0)[1].style().background, 0);
    assert!(!grid.cursor_visible);
    grid.feed(&mut parser, b"\x1b[1;31m\x1bc");
    assert_eq!((grid.x, grid.y), (0, 0));
    assert!(grid.cursor_visible);
    assert_eq!(parser.style(), Style::default());
}

#[test]
fn invalid_or_unfunded_reflow_leaves_current_grid_intact() {
    let mut grid = Grid::new(3, 2).unwrap();
    print(&mut grid, b"abc");
    assert!(matches!(grid.reflow(0, 2), Err(-22)));
    assert!(matches!(grid.reflow(usize::MAX, 2), Err(-75)));
    desktop::fail_next_allocation();
    assert!(matches!(grid.reflow(4, 2), Err(-12)));
    assert_eq!(line(&grid, 0), b"abc");
    assert_eq!((grid.x, grid.y), (3, 0));
}

#[test]
fn scrollback_keeps_the_live_grid_and_reflows_history() {
    let mut grid = Grid::new(4, 2).unwrap();
    print(&mut grid, b"once\ntwo\nlive");
    assert_eq!(grid.history_len(), 1);
    assert_eq!(
        grid.display_line(0)
            .iter()
            .map(|c| u8::try_from(c.scalar).unwrap())
            .collect::<Vec<_>>(),
        b"once"
    );
    assert_eq!(line(&grid, 0), b"two\0");
    let narrow = grid.reflow(2, 2).unwrap();
    assert_eq!(
        narrow
            .display_line(0)
            .iter()
            .map(|c| u8::try_from(c.scalar).unwrap())
            .collect::<Vec<_>>(),
        b"on"
    );
    assert_eq!(
        narrow
            .display_line(1)
            .iter()
            .map(|c| u8::try_from(c.scalar).unwrap())
            .collect::<Vec<_>>(),
        b"ce"
    );
    assert!(narrow.history_len() >= 2);
    grid.clear();
    assert_eq!(grid.history_len(), 0);
}

#[test]
fn exhausted_history_does_not_stop_live_output() {
    let mut grid = Grid::new(4, 1).unwrap();
    desktop::fail_next_allocation();
    print(&mut grid, b"once\nlive");
    assert_eq!(grid.history_len(), 0);
    assert_eq!(line(&grid, 0), b"live");
}

#[test]
fn soft_wrap_across_scrollback_survives_widening_and_narrowing() {
    let mut grid = Grid::new(4, 2).unwrap();
    print(&mut grid, b"abcdefghijkl");
    assert_eq!(grid.history_len(), 1);
    let wide = grid.reflow(8, 2).unwrap();
    assert_eq!(wide.history_len(), 0);
    assert_eq!(line(&wide, 0), b"abcdefgh");
    assert_eq!(&line(&wide, 1)[..4], b"ijkl");
    assert_eq!((wide.x, wide.y), (4, 1));
    let narrow = wide.reflow(3, 2).unwrap();
    assert_eq!(narrow.history_len(), 2);
    let back = narrow.reflow(8, 2).unwrap();
    assert_eq!(line(&back, 0), line(&wide, 0));
    assert_eq!(line(&back, 1), line(&wide, 1));
}
