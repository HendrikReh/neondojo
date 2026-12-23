//! The original XG2Anki reviewer uses Anki's show-answer command and stores
//! its multiple-choice answer and display settings on the current document.
use super::{AnkiCardSide, AnkiSchemeRoute, parse_anki_scheme_url};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use uuid::Uuid;

const REVIEW_VALUES: &[&str] = &[
    "answerOld",
    "bad",
    "candidatelist",
    "choice",
    "good",
    "settings",
    "xgid",
];

#[derive(Default)]
struct DisplayState {
    current: Option<(Uuid, AnkiCardSide, String)>,
    settings_revision: u64,
    answer: Option<(Uuid, String)>,
    // This deck editor sets session cookies in Anki Desktop.
    settings: BTreeMap<String, String>,
}

#[derive(Clone, Default)]
pub(super) struct FaceState(Arc<Mutex<DisplayState>>);

impl FaceState {
    pub(super) fn clear(&self) {
        let mut state = self.0.lock().unwrap_or_else(|e| e.into_inner());
        state.current = None;
        state.answer = None;
    }

    pub(super) fn has_front(&self, id: Uuid) -> bool {
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .current
            .as_ref()
            .is_some_and(|(card, side, _)| *card == id && *side == AnkiCardSide::Front)
    }

    fn set(&self, id: Uuid, json: &str) {
        let Ok(mut values) = serde_json::from_str::<BTreeMap<String, String>>(json) else {
            return;
        };
        values.retain(|key, value| REVIEW_VALUES.contains(&key.as_str()) && value.len() <= 8192);
        let mut state = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let Some((card, AnkiCardSide::Front, package)) = state.current.clone() else {
            return;
        };
        if card != id {
            return;
        }
        if let Some(settings) = values.get("settings") {
            state.settings_revision = state.settings_revision.wrapping_add(1);
            state.settings.insert(package, settings.clone());
        }
        let escaped = serde_json::to_string(&values)
            .unwrap_or_default()
            .replace('<', r"\u003c");
        state.answer = Some((id, escaped));
    }

    pub(super) fn for_face(&self, id: Uuid, side: AnkiCardSide, package: &str) -> String {
        let mut state = self.0.lock().unwrap_or_else(|e| e.into_inner());
        state.current = Some((id, side, package.to_owned()));
        if side == AnkiCardSide::Back
            && let Some((stored, values)) = &state.answer
            && *stored == id
        {
            return values.clone();
        }
        state
            .settings
            .get(package)
            .map(|s| {
                serde_json::json!({"settings":s})
                    .to_string()
                    .replace('<', r"\u003c")
            })
            .unwrap_or_else(|| "{}".into())
    }
}

pub(super) fn document_body(state: &str, face: &str) -> String {
    let body = serde_json::to_string(face)
        .expect("serializable HTML")
        .replace('<', r"\u003c");
    format!(
        "<div id=qa></div><script type=application/json id=nd-original-face>{body}</script><script>Object.assign(document.body.dataset,{state});{}</script>",
        include_str!("xg2anki_reviewer.js")
    )
}

pub(super) fn front_to_back(from: Option<&str>, to: &str) -> Option<Uuid> {
    match (parse_anki_scheme_url(from?), parse_anki_scheme_url(to)) {
        (
            Some(AnkiSchemeRoute::Card {
                card_id,
                side: AnkiCardSide::Front,
            }),
            Some(AnkiSchemeRoute::Card {
                card_id: next,
                side: AnkiCardSide::Back,
            }),
        ) if card_id == next => Some(card_id),
        _ => None,
    }
}

#[cfg(target_os = "macos")]
pub(super) use macos::{install_reveal_handler, load_answer, save_display_settings};

#[cfg(target_os = "macos")]
mod macos {
    use super::*;
    use block2::RcBlock;
    use objc2::rc::Retained;
    use objc2::runtime::{AnyObject, NSObject, NSObjectProtocol, ProtocolObject};
    use objc2::{DeclaredClass, MainThreadMarker, MainThreadOnly, Message, define_class, msg_send};
    use objc2_foundation::{NSError, NSString, NSURLRequest};
    use objc2_web_kit::{
        WKScriptMessage, WKScriptMessageHandler, WKUserContentController, WKWebView,
        WKWebViewConfiguration,
    };
    use std::{cell::Cell, rc::Rc};
    use tokio::sync::mpsc::Sender;

    define_class!(
        #[unsafe(super(NSObject))]
        #[thread_kind = MainThreadOnly]
        #[ivars = Sender<Uuid>]
        struct Xg2AnkiRevealHandler;
        unsafe impl NSObjectProtocol for Xg2AnkiRevealHandler {}
        unsafe impl WKScriptMessageHandler for Xg2AnkiRevealHandler {
            #[unsafe(method(userContentController:didReceiveScriptMessage:))]
            unsafe fn on_command(&self, _: &WKUserContentController, message: &WKScriptMessage) {
                // SAFETY: WebKit passes a live message on the main thread.
                let frame = unsafe { message.frameInfo() };
                // SAFETY: `frame` is retained, and this is the main thread.
                if !unsafe { frame.isMainFrame() } {
                    return;
                }
                // SAFETY: as for `frameInfo`. The body's type is checked before use.
                let body = unsafe { message.body() };
                if !body.downcast_ref::<NSString>().is_some_and(|s| s.to_string() == "ans") {
                    return;
                }
                // SAFETY: as for `isMainFrame`.
                let url = unsafe { frame.request() }.URL().and_then(|u| u.absoluteString());
                if let Some(AnkiSchemeRoute::Card {card_id, side: AnkiCardSide::Front}) =
                    url.and_then(|s| parse_anki_scheme_url(&s.to_string())) {
                    let _ = self.ivars().try_send(card_id);
                }
            }
        }
    );

    pub(crate) fn install_reveal_handler(
        mtm: MainThreadMarker,
        config: &WKWebViewConfiguration,
        tx: Sender<Uuid>,
    ) {
        let object = mtm.alloc::<Xg2AnkiRevealHandler>().set_ivars(tx);
        // SAFETY: `NSObject`'s `init` has this signature, and the instance variables
        // are set.
        let handler: Retained<Xg2AnkiRevealHandler> = unsafe { msg_send![super(object), init] };
        // SAFETY: `mtm` proves this is the main thread. The new configuration has no
        // handler with this name yet, and it retains this one.
        unsafe {
            config.userContentController().addScriptMessageHandler_name(
                ProtocolObject::from_ref(&*handler),
                &NSString::from_str("xg2ankiReview"),
            )
        };
    }

    /// The author also puts the settings editor on the answer. Capture its
    /// value when a review ends or the user switches back to the native board.
    pub(crate) fn save_display_settings(view: &WKWebView, url: Option<&str>, state: FaceState) {
        let Some(AnkiSchemeRoute::Card { card_id, side }) = url.and_then(parse_anki_scheme_url)
        else {
            return;
        };
        let (package, revision) = {
            let mut display = state.0.lock().unwrap_or_else(|e| e.into_inner());
            let Some((card, shown, package)) = display.current.clone() else {
                return;
            };
            if card != card_id || side != shown {
                return;
            }
            display.settings_revision = display.settings_revision.wrapping_add(1);
            (package, display.settings_revision)
        };
        let retained = view.retain();
        let callback = RcBlock::new(move |result: *mut AnyObject, _: *mut NSError| {
            let _keep_view_alive = &retained;
            // SAFETY: WebKit passes null or an object that lives until this returns.
            let Some(value) =
                (unsafe { result.as_ref() }).and_then(|v| v.downcast_ref::<NSString>())
            else {
                return;
            };
            if value.length() > 8192 {
                return;
            }
            let mut display = state.0.lock().unwrap_or_else(|e| e.into_inner());
            if display.settings_revision == revision {
                display.settings.insert(package.clone(), value.to_string());
            }
        });
        let capture = format!(
            "location.pathname==='/{card_id}/{}' ? document.body.dataset.settings : null",
            side.as_str()
        );
        // SAFETY: a `WKWebView` can only be used on the main thread, where WebKit also
        // calls the handler. The handler's type matches and WebKit copies the block.
        unsafe {
            view.evaluateJavaScript_completionHandler(
                &NSString::from_str(&capture),
                Some(&callback),
            )
        };
    }

    pub(crate) fn load_answer(
        view: &WKWebView,
        request: Retained<NSURLRequest>,
        card: Uuid,
        state: FaceState,
        generation: Rc<Cell<u64>>,
        expected: u64,
    ) {
        let web_view = view.retain();
        let callback = RcBlock::new(move |result: *mut AnyObject, _: *mut NSError| {
            if generation.get() != expected {
                return;
            }
            // SAFETY: WebKit passes null or an object that lives until this returns.
            let result = unsafe { result.as_ref() };
            if let Some(json) = result.and_then(|obj| obj.downcast_ref::<NSString>())
                && json.length() < 64 * 1024
            {
                state.set(card, &json.to_string());
            }
            // SAFETY: WebKit calls completion handlers on the main thread, and the
            // block retains `web_view`.
            unsafe { web_view.loadRequest(&request) };
        });
        let capture = format!(
            "(()=>{{if(location.pathname!=='/{card}/front'||!window.pycmd)return null;return JSON.stringify(Object.fromEntries({:?}.map(k=>[k,document.body.dataset[k]||''])));}})()",
            REVIEW_VALUES
        );
        // SAFETY: a `WKWebView` can only be used on the main thread, where WebKit also
        // calls the handler. The handler's type matches and WebKit copies the block.
        unsafe {
            view.evaluateJavaScript_completionHandler(
                &NSString::from_str(&capture),
                Some(&callback),
            )
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_named_values_reach_the_back_of_the_same_card() {
        let state = FaceState::default();
        let card = Uuid::new_v4();
        state.for_face(card, AnkiCardSide::Front, "package");
        state.set(
            card,
            r#"{"choice":"a","settings":"</script>","other":"omit"}"#,
        );
        assert_eq!(
            state.for_face(card, AnkiCardSide::Back, "package"),
            r#"{"choice":"a","settings":"\u003c/script>"}"#
        );
        state.clear();
        assert_eq!(
            state.for_face(Uuid::new_v4(), AnkiCardSide::Front, "package"),
            r#"{"settings":"\u003c/script>"}"#
        );
        assert_eq!(state.for_face(card, AnkiCardSide::Front, "another"), "{}");
        assert_eq!(
            state.for_face(Uuid::new_v4(), AnkiCardSide::Back, "another"),
            "{}"
        );
    }
}
