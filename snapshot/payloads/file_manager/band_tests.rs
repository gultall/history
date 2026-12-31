//! Exercise selection via the same press, motion and release events as the compositor.
use super::*;
use core::mem::ManuallyDrop;

fn folder(icons: bool, count: usize) -> ManuallyDrop<Window> {
    let mut window = tests::test_window();
    for i in 0..count {
        window
            .page
            .listing
            .append(format!("file-{i}").as_bytes(), p::FS_FILE_KIND)
            .unwrap();
    }
    window.page.layout.enabled = icons;
    window.arrange();
    window
}

fn at(x: usize, y: usize) -> u64 {
    x as u64 | (y as u64) << 32
}

// Drag up and left from whitespace to cover items 1 and 2, then shrink to just 2.
fn points(window: &Window) -> (u64, u64, u64) {
    if window.page.layout.enabled {
        let a = window.tile(1).unwrap();
        let b = window.tile(2).unwrap();
        let y = a.y + icons::SIDE / 2;
        (
            at(b.x + b.width - 2, b.y + b.height - 2),
            at(a.x + a.width / 2, y),
            at(b.x + b.width / 2, y),
        )
    } else {
        let pane = view::selection_pane(window);
        let row_center = |row: usize| at(pane.x + 20, pane.y + row * view::ROW + view::ROW / 2);
        (
            at(pane.x + pane.width / 2, pane.y + 3 * view::ROW + 10),
            row_center(1),
            row_center(2),
        )
    }
}

#[test]
fn background_click_clears_selection_and_an_item_press_still_arms_file_drag() {
    for icons in [false, true] {
        let mut window = folder(icons, 3);
        let (empty, item, _) = points(&window);
        window.select_all();
        window.event(WINDOW_FILE_PRESS, empty, 1).unwrap();
        assert!(!window.drag.in_progress());
        window
            .event(WINDOW_BUTTON, empty, u64::from(p::BTN_LEFT))
            .unwrap();
        assert!(window.page.selection.is_empty());
        assert_eq!(window.page.selected, None);
        assert_eq!(window.page.selection_anchor, None);
        window.event(WINDOW_FILE_PRESS, item, 2).unwrap();
        assert!(window.drag.in_progress());
        assert!(window.band_rect().is_none());
        window
            .event(WINDOW_BUTTON, item, u64::from(p::BTN_LEFT))
            .unwrap();
        assert_eq!(&*window.page.selection, &[1]);
    }
}

#[test]
fn live_selection_recomputes_from_the_original_set_and_commits_on_release() {
    for icons in [false, true] {
        for (modifier, expanded, shrunk) in [
            (None, &[1, 2][..], &[2][..]),
            (Some(29), &[0, 2], &[0, 1, 2]),    // Control
            (Some(42), &[0, 1, 2], &[0, 1, 2]), // Shift
        ] {
            let mut window = folder(icons, 3);
            let (empty, wide, narrow) = points(&window);
            window.select(0);
            window.toggle_select(1);
            if let Some(code) = modifier {
                window.event(WINDOW_KEY, code, 1).unwrap();
            }
            window.event(WINDOW_FILE_PRESS, empty, 1).unwrap();
            for (point, expected) in [(wide, expanded), (narrow, shrunk), (wide, expanded)] {
                window.event(WINDOW_MOTION, point, 0).unwrap();
                assert!(window.band_rect().is_some());
                assert_eq!(&*window.page.selection, expected);
            }
            window
                .event(WINDOW_BUTTON, wide, u64::from(p::BTN_LEFT))
                .unwrap();
            assert!(window.band_rect().is_none());
            assert_eq!(&*window.page.selection, expanded);
        }
    }
}

#[test]
fn escape_restores_selection_focus_and_anchor_even_after_button_release() {
    for icons in [false, true] {
        let mut window = folder(icons, 3);
        let (empty, wide, _) = points(&window);
        window.select(0);
        window.range_select(1, false);
        window.event(WINDOW_FILE_PRESS, empty, 1).unwrap();
        window.event(WINDOW_MOTION, wide, 0).unwrap();
        assert_eq!(&*window.page.selection, &[1, 2]);
        window.event(WINDOW_KEY, 1, 1).unwrap();
        assert!(window.band_rect().is_none());
        window
            .event(WINDOW_BUTTON, wide, u64::from(p::BTN_LEFT))
            .unwrap();
        assert_eq!(&*window.page.selection, &[0, 1]);
        assert_eq!(window.page.selected, Some(1));
        assert_eq!(window.page.selection_anchor, Some(0));
    }
}

#[test]
fn scrolling_the_icon_band_keeps_offscreen_items_selected() {
    let mut window = folder(true, 30);
    let pane = window.icon_pane();
    let start = at(pane.x + 1, pane.y + 1);
    let end = at(pane.x + pane.width - 2, pane.y + pane.height - 2);
    window.event(WINDOW_FILE_PRESS, start, 1).unwrap();
    window.event(WINDOW_MOTION, end, 0).unwrap();
    window.band_tick(0);
    assert_eq!(window.page.layout.scroll, 0);
    window.band_tick(250_000_000);
    assert!(window.page.layout.scroll > 0);
    assert!(window.tile(0).is_none());
    assert!(window.is_selected(0));
    assert!(window.is_selected(10));
    window
        .event(WINDOW_BUTTON, end, u64::from(p::BTN_LEFT))
        .unwrap();
    let scroll = window.page.layout.scroll;
    window.band_tick(u64::MAX);
    assert_eq!(window.page.layout.scroll, scroll);
}

#[test]
fn a_full_list_can_scroll_up_from_a_drag_in_the_right_margin() {
    let mut window = folder(false, 30);
    window.page.top = 5;
    let pane = view::selection_pane(&window);
    let start = at(pane.x + pane.width - 2, pane.y + 3 * view::ROW + 8);
    let end = at(pane.x + 20, pane.y + 1);
    window.event(WINDOW_FILE_PRESS, start, 1).unwrap();
    window.event(WINDOW_MOTION, end, 0).unwrap();
    window.band_tick(u64::MAX);
    assert!(window.page.top < 5);
    assert!(window.is_selected(window.page.top));
    assert!(window.is_selected(8));
    assert!(!window.is_selected(9));
    window
        .event(WINDOW_BUTTON, end, u64::from(p::BTN_LEFT))
        .unwrap();
    assert!(window.band_rect().is_none());
}

#[test]
fn leaving_the_window_clips_the_band_and_release_uses_the_last_pointer_position() {
    for icons in [false, true] {
        let mut window = folder(icons, 3);
        let (empty, _, narrow) = points(&window);
        window.event(WINDOW_FILE_PRESS, empty, 1).unwrap();
        // Both coordinates are signed -1 in the compositor protocol.
        window.event(WINDOW_MOTION, u64::MAX, 0).unwrap();
        let pane = view::selection_pane(&window);
        let band = window.band_rect().unwrap();
        assert_eq!((band.x, band.y), (pane.x, pane.y));
        assert_eq!(&*window.page.selection, &[0, 1, 2]);
        window
            .event(WINDOW_BUTTON, narrow, u64::from(p::BTN_LEFT))
            .unwrap();
        assert_eq!(&*window.page.selection, &[2]);
    }
}

#[test]
fn reset_cancels_a_pending_press_or_active_drag_before_refresh() {
    for icons in [false, true] {
        let mut window = folder(icons, 3);
        let (empty, wide, _) = points(&window);
        window.select(0);
        for point in [empty + 1, wide] {
            window.event(WINDOW_FILE_PRESS, empty, 1).unwrap();
            assert!(!window.idle_for_refresh());
            window.event(WINDOW_MOTION, point, 0).unwrap();
            assert_eq!(window.band_rect().is_some(), point == wide);
            window.event(WINDOW_RESET, 0, 0).unwrap();
            assert!(window.idle_for_refresh());
            assert!(window.band_rect().is_none());
            assert_eq!(&*window.page.selection, &[0]);
        }
    }
}

// Calling Window::event keeps the native decoder entry points reachable at
// link time. The host test binary has no decoder and these gestures never load images.
mod native {
    use core::{ffi::c_void, sync::atomic::AtomicBool};

    #[unsafe(no_mangle)]
    extern "C" fn image_open_bounded(
        _: *const u8,
        _: usize,
        _: bool,
        _: u32,
        _: *mut *mut c_void,
        _: *mut c_void,
    ) -> i32 {
        unreachable!()
    }

    #[unsafe(no_mangle)]
    extern "C" fn image_close(_: *mut c_void) {
        unreachable!()
    }

    #[unsafe(no_mangle)]
    extern "C" fn thumbnail_decode(
        _: *const u8,
        _: usize,
        _: *mut u8,
        _: *mut u32,
        _: *mut u32,
        _: *mut u32,
        _: extern "C" fn(*const AtomicBool) -> i32,
        _: *const AtomicBool,
    ) -> i32 {
        unreachable!()
    }
}
