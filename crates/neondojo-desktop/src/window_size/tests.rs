use super::*;

#[gpui_kit::test]
fn menu_zoom_dispatch_preserves_and_restores_the_original_frame(cx: &mut gpui_kit::TestAppContext) {
    use gpui_kit::{AppContext, test::TestWindowExt};

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("ui-state.json");
    let handle = cx.update(|cx| {
        gpui_kit::init(cx);
        crate::configure_app(LocalUiState::default(), false, cx);
        gpui_kit::open_window(gpui_kit::WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| {
                install(window, path.clone(), cx);
                crate::AppShell::new(None, window, cx)
            })
        })
        .unwrap()
        .0
    });
    cx.update_window(handle, |_, window, cx| {
        window.activate_window();
        window.render_frame(cx);
    })
    .unwrap();
    cx.run_until_parked();
    let original = cx.update(|cx| cx.global::<LocalUiState>().window_bounds.unwrap());
    for zoomed in [true, false] {
        cx.update(|cx| cx.dispatch_action(&crate::ZoomWindow));
        cx.run_until_parked();
        let saved = cx.update(|cx| cx.global::<LocalUiState>().window_bounds.unwrap());
        assert_eq!(saved.maximized, zoomed);
        if zoomed {
            assert_eq!(frame(saved), frame(original));
        }
    }
    LocalUiState::flush_pending_saves();
}

fn rect(x: f32, y: f32, w: f32, h: f32) -> Frame {
    Bounds::new(point(px(x), px(y)), size(px(w), px(h)))
}

#[test]
fn legacy_state_preserves_the_outer_frame_and_defaults_to_unlimited() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("ui-state.json");
    let bounds = rect(40., 66., 1622., 931.);
    let state = LocalUiState {
        window_bounds: Some(preference(bounds, false)),
        ..Default::default()
    };
    let mut json = serde_json::to_value(state).unwrap();
    json.as_object_mut().unwrap().remove("window_size");
    std::fs::write(&path, json.to_string()).unwrap();
    let loaded = LocalUiState::load_or_default(&path);
    assert_eq!(loaded.window_size, WindowSizePref::default());
    assert_eq!(
        initial_frame(&loaded, rect(0., 30., 2560., 1380.), false),
        bounds
    );
}

#[test]
fn apply_and_display_changes_only_shrink_oversized_axes() {
    let large = rect(0., 30., 3008., 1640.);
    let original = rect(120., 84., 2200., 950.);
    let mut pref = WindowSizePref {
        preset: Preset::Desktop27,
        custom: None,
    };
    let reduced = fit(original, large, pref.effective(large.size), false);
    assert_eq!(reduced, rect(120., 84., 1920., 950.));
    assert_eq!(fit(reduced, large, large.size, false), reduced);
    pref.preset = Preset::Desktop32;
    let small = rect(40., 25., 1680., 1000.);
    assert_eq!(pref.effective(small.size), small.size);
    let moved = fit(reduced, small, pref.effective(small.size), false);
    assert_eq!(moved, rect(40., 75., 1680., 950.));
    assert_eq!(fit(moved, large, pref.effective(large.size), false), moved);
    assert_eq!(pref.limits(), [Some(2240), Some(1260)]);
}

#[test]
fn zoom_persists_restore_frame_and_independent_custom_limits() {
    let usable = rect(0., 30., 3008., 1640.);
    let original = rect(50., 112., 1480., 900.);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("ui-state.json");
    for (limits, expected) in [
        ([Some(1800), None], rect(604., 30., 1800., 1640.)),
        ([None, Some(1000)], rect(0., 350., 3008., 1000.)),
    ] {
        let pref = WindowSizePref {
            preset: Preset::Custom,
            custom: Some(limits),
        };
        let maximum = pref.effective(usable.size);
        let (zoomed, restore) = toggle_zoom(original, None, usable, maximum);
        assert_eq!(zoomed, expected);
        let state = LocalUiState {
            window_size: pref,
            window_display: Some(uuid::Uuid::new_v4()),
            window_bounds: Some(restore),
            ..Default::default()
        };
        state.save_atomic(&path).unwrap();
        let loaded = LocalUiState::load_or_default(&path);
        assert_eq!(loaded.window_size, pref);
        assert_eq!(loaded.window_display, state.window_display);
        assert_eq!(initial_frame(&loaded, usable, false), expected);
        let (restored, normal) = toggle_zoom(expected, loaded.window_bounds, usable, maximum);
        assert!(!normal.maximized);
        assert_eq!(restored, original);
    }
}

#[test]
fn native_rounding_does_not_drop_the_zoom_restore_frame() {
    let usable = rect(0., 30., 3007., 1639.);
    let maximum = size(px(1800.), px(1000.));
    assert!(matches_zoom(
        rect(604., 349., 1800., 1000.),
        usable,
        maximum
    ));
    assert!(!matches_zoom(
        rect(430., 100., 1800., 1000.),
        usable,
        maximum
    ));
}

#[test]
fn disconnected_display_recovers_on_primary_without_losing_limits() {
    let usable = rect(24., 37., 1710., 1030.);
    let state = LocalUiState {
        window_size: WindowSizePref {
            preset: Preset::Desktop27,
            custom: None,
        },
        window_bounds: Some(preference(rect(1100., 450., 2100., 880.), false)),
        ..Default::default()
    };
    let recovered = initial_frame(&state, usable, true);
    assert_eq!(recovered.center(), usable.center());
    assert_eq!(dimensions(recovered.size), [1710, 880]);
    assert_eq!(state.window_size.limits(), [Some(1920), Some(1080)]);
}
