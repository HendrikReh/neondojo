use super::*;
use gpui_kit::{Role, TestAppContext, WindowOptions, test::TestWindowExt};

#[gpui_kit::test]
fn analysis_default_radios_follow_engine_capabilities_and_apply(cx: &mut TestAppContext) {
    let (window, settings) = cx.update(|cx| {
        gpui_kit::init(cx);
        crate::configure_app(LocalUiState::default(), false, cx);
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| {
                SettingsDialogView::new(
                    SettingsCategory::Analysis,
                    None,
                    None,
                    ModalBusyLock::new(false),
                    None,
                    window,
                    cx,
                )
            })
        })
        .unwrap()
    });
    cx.update_window(window, |_, window, cx| {
        let engines = "settings-analysis-engine-group";
        let depths = "settings-analysis-depth-group";
        settings.update(cx, |view, cx| {
            view.engines.push(EngineInfo {
                id: "bgsage".into(),
                name: "NeonGammon".into(),
                available: true,
                version: None,
                fork: None,
                plies: vec![2, 4],
                difficulty_presets: None,
                max_parallel_threads: None,
            });
            cx.notify();
        });
        window.render_frame(cx);
        assert_eq!(
            window.within(engines).find_by_label("GNUbg").checked(),
            Some(true)
        );
        assert_eq!(
            window.within(depths).find_by_label("3-ply").checked(),
            Some(true)
        );
        window.within(depths).click(4usize, cx);
        assert_eq!(settings.read(cx).draft.draft_config.analysis.plies, 5);
        window.within(engines).click(1usize, cx);
        window.render_frame(cx);
        let radios = window.within(depths).find_all_by_role(Role::RadioButton);
        assert_eq!(
            radios
                .iter()
                .map(|r| (r.label(), r.checked()))
                .collect::<Vec<_>>(),
            [(Some("2-ply"), Some(true)), (Some("4-ply"), Some(false))]
        );
        assert_eq!(
            window.within(engines).find_by_label("NeonGammon").checked(),
            Some(true)
        );
        window.within(depths).click(1usize, cx);
        window.within(engines).click(0usize, cx);
        window.render_frame(cx);
        assert_eq!(
            window.within(depths).find_by_label("4-ply").checked(),
            Some(true)
        );
        window.within(engines).click(1usize, cx);
        window.render_frame(cx);
        let draft = &settings.read(cx).draft;
        assert_eq!(
            draft.saved_config.analysis.engine,
            ConfigurationEngine::Gnubg
        );
        assert_eq!(draft.saved_config.analysis.plies, 3);
        window.click("settings-modal-apply", cx);
        let draft = &settings.read(cx).draft;
        assert_eq!(
            draft.saved_config.analysis.engine,
            ConfigurationEngine::OpenSage
        );
        assert_eq!(draft.saved_config.analysis.plies, 4);
        assert!(!draft.is_dirty());

        settings.update(cx, |view, cx| {
            view.engines[0].plies.clear();
            cx.notify();
        });
        window.render_frame(cx);
        assert_eq!(window.within(engines).find(1usize).disabled(), Some(true));
        assert_eq!(
            window
                .within("settings-modal-body")
                .find_all_by_role(Role::RadioButton)
                .len(),
            2
        );
        window.within(engines).click(0usize, cx);
        window.render_frame(cx);
        window.within(engines).click(1usize, cx);
        assert_eq!(
            settings.read(cx).draft.draft_config.analysis.engine,
            ConfigurationEngine::Gnubg
        );
    })
    .unwrap();
}
