//! Scoped macOS `WKWebView` + `WKURLSchemeHandler` renderer strictly for
//! third-party HTML/JS Anki cards (`card.kind == "anki"`).
//!
//! Never used for Markdown, AI assessments, or any native NeonDojo view.
//! Serves HTML card faces and binary media directly from
//! [`neondojo::facade::BackendFacade`] over the custom `neondojo-anki://`
//! scheme with strict Content Security Policy enforcement:
//! - `neondojo-anki://card/{card_id}/{front|back}` → `facade.get_anki_card_face_parts(card_id, side)`
//! - `neondojo-anki://media/{package}/{name}` → `facade.get_anki_media_blob(package, name)`
//!
//! In headless tests (`#[gpui_kit::test]`) or when no live `BackendFacade` or
//! macOS `NSWindow` is present, [`AnkiCardFaceView`] degrades gracefully to a
//! testable GPUI fallback container with zero AppKit/WebKit initialization.

mod xg2anki;

use crate::app_context::DesktopAppContext;
use crate::i18n::current_locale;
use crate::theme::{NeonPalette, NeonTheme, NeonTypographyExt, RgbHex};
use gpui_kit::{
    App, Context, InteractiveElement, IntoElement, ParentElement, Render, SharedString, Styled,
    TestSupportExt, Window, base::StyledExt, div, px,
};
use neondojo::learning::AnkiCardFaceParts;
pub use neondojo::learning::{Side as AnkiCardSide, anki_flashcards::is_valid_media_namespace};
use neondojo_i18n::{I18n, Locale};
use uuid::Uuid;

/// Custom WebKit URL scheme registered exclusively for imported Anki cards.
pub const ANKI_SCHEME: &str = "neondojo-anki";

/// Strict base Content Security Policy enforced on every rendered Anki card face.
/// [`prepare_anki_face`] appends a scoped `base-uri` directive per card face
/// (`base-uri neondojo-anki://media/{package}/;` when a validated media base is present,
/// or `base-uri 'none';` otherwise).
pub const ANKI_CARD_CSP: &str = "sandbox allow-scripts; default-src 'none'; form-action 'none'; img-src neondojo-anki: data:; media-src neondojo-anki: data:; style-src 'unsafe-inline'; script-src 'unsafe-inline'";

/// Content Security Policy applied to binary Anki media responses.
pub const ANKI_MEDIA_CSP: &str = "default-src 'none'; sandbox";

/// Request identifying an imported Anki card face to render in [`AnkiCardFaceView`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnkiCardFaceRequest {
    pub card_id: Uuid,
    pub side: String,
}

impl AnkiCardFaceRequest {
    pub fn new(card_id: Uuid, side: AnkiCardSide) -> Self {
        Self {
            card_id,
            side: side.as_str().to_string(),
        }
    }

    pub fn side_enum(&self) -> Option<AnkiCardSide> {
        AnkiCardSide::parse(&self.side.trim().to_ascii_lowercase())
    }

    /// Returns the canonical custom-scheme URL for this card face.
    pub fn scheme_url(&self) -> Option<String> {
        let side = self.side_enum()?;
        Some(format!(
            "{ANKI_SCHEME}://card/{}/{}",
            self.card_id,
            side.as_str()
        ))
    }
}

/// Parsed route handled by the `neondojo-anki://` `WKURLSchemeHandler`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AnkiSchemeRoute {
    /// `neondojo-anki://card/{card_id}/{front|back}`
    Card { card_id: Uuid, side: AnkiCardSide },
    /// `neondojo-anki://media/{package}/{name}` where `package` is a 64-char hex SHA-256.
    Media { package: String, name: String },
}

/// Decodes RFC-3986 percent-encoded UTF-8 sequences in a single path segment.
fn percent_decode_segment(input: &str) -> Option<String> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut idx = 0;
    while idx < bytes.len() {
        if bytes[idx] == b'%' {
            if idx + 2 >= bytes.len() {
                return None;
            }
            let hi = hex_nibble(bytes[idx + 1])?;
            let lo = hex_nibble(bytes[idx + 2])?;
            out.push((hi << 4) | lo);
            idx += 3;
        } else {
            out.push(bytes[idx]);
            idx += 1;
        }
    }
    String::from_utf8(out).ok()
}

fn hex_nibble(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

/// Parses and strictly validates a `neondojo-anki://` URL.
///
/// Accepts only:
/// - `neondojo-anki://card/{uuid}/{front|back}`
/// - `neondojo-anki://media/{64-hex-sha256}/{filename}` (rejecting traversal, slashes, and control characters)
pub fn parse_anki_scheme_url(url: &str) -> Option<AnkiSchemeRoute> {
    let trimmed = url.trim();
    let (scheme, rest) = trimmed.split_once("://")?;
    if !scheme.eq_ignore_ascii_case(ANKI_SCHEME) {
        return None;
    }

    // Strip query string and fragment before routing.
    let without_fragment = rest.split('#').next().unwrap_or(rest);
    let authority_and_path = without_fragment
        .split('?')
        .next()
        .unwrap_or(without_fragment);

    let (host, path) = authority_and_path.split_once('/')?;
    if path.is_empty() {
        return None;
    }

    match host.to_ascii_lowercase().as_str() {
        "card" => {
            let mut parts = path.split('/');
            let id_str = parts.next()?;
            let side_str = parts.next()?;
            if parts.next().is_some() {
                return None;
            }
            let card_id = Uuid::parse_str(id_str).ok()?;
            let side = AnkiCardSide::parse(&side_str.trim().to_ascii_lowercase())?;
            Some(AnkiSchemeRoute::Card { card_id, side })
        }
        "media" => {
            // Root-relative HTTP media paths in imported HTML and CSS resolve against
            // our media base. Route them without rewriting the template itself.
            let path = path.strip_prefix("api/anki-media/").unwrap_or(path);
            let (package, raw_name) = path.split_once('/')?;
            if raw_name.is_empty() || raw_name.contains('/') {
                return None;
            }
            if !is_valid_media_namespace(package) {
                return None;
            }
            let name = percent_decode_segment(raw_name)?;
            if name.is_empty()
                || name.len() > 255
                || name == "."
                || name == ".."
                || name.contains('/')
                || name.contains('\\')
                || name.chars().any(char::is_control)
            {
                return None;
            }
            Some(AnkiSchemeRoute::Media {
                package: package.to_owned(),
                name,
            })
        }
        _ => None,
    }
}

/// Returns `true` strictly for top-level card-face navigations under
/// `neondojo-anki://card/{uuid}/{front|back}`.
///
/// Rejects all external, file, JavaScript, mailto, data, and media top-level
/// navigations so third-party Anki card scripts or links can never navigate away
/// from the scoped card face.
pub fn is_allowed_navigation_url(url: &str) -> bool {
    matches!(
        parse_anki_scheme_url(url),
        Some(AnkiSchemeRoute::Card { .. })
    )
}

/// WebKit's media decoder probes files using single byte ranges, including
/// the first two bytes before it requests the rest of the track.
fn media_range(
    header: Option<&str>,
    length: usize,
) -> (isize, std::ops::Range<usize>, Option<String>) {
    let Some((start, end)) = header
        .and_then(|h| h.strip_prefix("bytes="))
        .and_then(|r| r.split_once('-'))
    else {
        return (200, 0..length, None);
    };
    let range = match (start, end) {
        ("", suffix) => suffix
            .parse::<usize>()
            .ok()
            .map(|n| length.saturating_sub(n)..length),
        (first, "") => first.parse::<usize>().ok().map(|n| n..length),
        (first, last) => first
            .parse::<usize>()
            .ok()
            .zip(last.parse::<usize>().ok())
            .map(|(a, b)| a..b.saturating_add(1).min(length)),
    };
    match range {
        Some(r) if !r.is_empty() => {
            let value = format!("bytes {}-{}/{}", r.start, r.end - 1, length);
            (206, r, Some(value))
        }
        Some(_) => (416, 0..0, Some(format!("bytes */{length}"))),
        None => (200, 0..length, None), // Ignore malformed and multipart ranges.
    }
}

fn format_css_hex(hex: RgbHex) -> String {
    format!("#{:06x}", hex.0 & 0x00ff_ffff)
}

struct CardFaceDocument {
    html: String,
    policy: String,
}

fn prepare_anki_face(
    parts: &AnkiCardFaceParts,
    palette: NeonPalette,
    review_state: &str,
    locale: Locale,
) -> CardFaceDocument {
    let (base_tag, base_uri) = if is_valid_media_namespace(&parts.package) {
        let base = format!("{ANKI_SCHEME}://media/{}/", parts.package);
        (
            format!(r#"<base href="{base}">"#),
            format!("base-uri {base};"),
        )
    } else {
        (String::new(), "base-uri 'none';".to_owned())
    };
    let policy = format!("{ANKI_CARD_CSP}; {base_uri}");
    let csp_meta = format!(r#"<meta http-equiv="Content-Security-Policy" content="{policy}">"#);
    let dark_mode = palette.mode.is_dark();
    let scheme = if dark_mode { "dark" } else { "light" };
    let bg_hex = format_css_hex(palette.surface_hex);
    let text_hex = format_css_hex(palette.text_hex);
    let theme_style = format!(
        r#"<style data-neondojo-theme="{scheme}">:root{{color-scheme:{scheme};}}html,body{{background:{bg_hex};color:{text_hex};margin:0;padding:12px;}}</style>"#
    );

    let night_classes = if dark_mode {
        " nightMode night_mode"
    } else {
        ""
    };
    let occlusion = if parts.content.contains("anki.imageOcclusion.setup") {
        concat!(
            "<script>",
            include_str!("anki_image_occlusion.js"),
            "</script>"
        )
    } else {
        ""
    };
    let body =
        parts.reviewer_body_with_play_label(I18n::t(locale, "card-practice", "ankiPlayAudio"));
    let reviewer = if parts.xg2anki {
        xg2anki::document_body(review_state, &body).into()
    } else {
        body
    };
    let html = format!(
        r#"<!doctype html><html><head>{csp_meta}<meta charset="utf-8">{base_tag}<style>{}</style>{theme_style}{occlusion}</head><body class="card card{} mac{night_classes}">{reviewer}</body></html>"#,
        parts.style_text(),
        parts.template_number,
    );
    CardFaceDocument { html, policy }
}

// ── Native macOS WKWebView + WKURLSchemeHandler implementation ───────────────

#[cfg(target_os = "macos")]
mod macos {
    use super::{
        ANKI_MEDIA_CSP, ANKI_SCHEME, AnkiSchemeRoute, Locale, current_locale,
        is_allowed_navigation_url, parse_anki_scheme_url, prepare_anki_face,
    };
    use crate::keybindings::{
        CheckOrContinue, CloseModal, FocusSearch, GoHome, OpenCommandPalette, OpenSettings, Quit,
        RateAgain, RateEasy, RateGood, RateHard, SelectWorkspaceAnalysis, SelectWorkspaceExtras,
        SelectWorkspaceLibrary, SelectWorkspacePlay, SelectWorkspacePlayers,
        SelectWorkspacePositions, SelectWorkspaceStudy, ShowAnswer,
    };
    use crate::theme::NeonPalette;
    use block2::DynBlock;
    use dispatch2::{DispatchQueue, MainThreadBound};
    use gpui_kit::{App, NativeView, Window};
    use neondojo::facade::BackendFacade;
    use objc2::rc::Retained;
    use objc2::runtime::{AnyObject, Bool, NSObject, NSObjectProtocol, ProtocolObject};
    use objc2::{
        AnyThread, DeclaredClass, MainThreadMarker, MainThreadOnly, define_class, msg_send,
    };
    use objc2_app_kit::{
        NSAppearance, NSAppearanceCustomization, NSAppearanceNameAqua, NSAppearanceNameDarkAqua,
        NSView,
    };
    use objc2_foundation::{
        NSArray, NSData, NSDictionary, NSError, NSHTTPURLResponse, NSInteger, NSPoint, NSRect,
        NSSize, NSString, NSURL, NSURLRequest, NSURLResponse,
    };
    use objc2_web_kit::{
        WKFrameInfo, WKNavigationAction, WKNavigationActionPolicy, WKNavigationDelegate,
        WKOpenPanelParameters, WKUIDelegate, WKURLSchemeHandler, WKURLSchemeTask, WKWebView,
        WKWebViewConfiguration, WKWebsiteDataStore, WKWindowFeatures,
    };
    use std::collections::HashMap;
    use std::ffi::c_void;
    use std::ptr::NonNull;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};
    use tokio::runtime::Handle;

    unsafe extern "C" {
        static NSApp: *const AnyObject;
    }

    struct SchemeHandlerIvars {
        facade: BackendFacade,
        tokio: Handle,
        appearance: Arc<Mutex<(NeonPalette, Locale)>>,
        active_tasks: Arc<Mutex<HashMap<usize, Arc<AtomicBool>>>>,
        review_state: super::xg2anki::FaceState,
    }

    struct ActiveSchemeTask {
        task: Retained<ProtocolObject<dyn WKURLSchemeTask>>,
        url: Retained<NSURL>,
        task_key: usize,
        cancelled: Arc<AtomicBool>,
        active_tasks: Arc<Mutex<HashMap<usize, Arc<AtomicBool>>>>,
    }

    enum SchemeFetchOutcome {
        Ok {
            content_range: Option<String>,
            status: NSInteger,
            content_type: String,
            csp: String,
            body: Vec<u8>,
        },
        Err {
            code: NSInteger,
            message: String,
        },
    }

    struct PendingSchemeResponse(Option<MainThreadBound<ActiveSchemeTask>>);

    impl PendingSchemeResponse {
        fn complete(mut self, outcome: SchemeFetchOutcome) {
            self.dispatch(Some(outcome));
        }

        fn dispatch(&mut self, outcome: Option<SchemeFetchOutcome>) {
            let Some(task) = self.0.take() else {
                return;
            };
            // Enqueue even on cancellation so a Tokio worker never waits for the main thread
            // to release the WebKit objects, including during runtime shutdown.
            DispatchQueue::main().exec_async(move || {
                let mtm = MainThreadMarker::new().expect("scheme task cleanup runs on main");
                deliver_scheme_response(task.into_inner(mtm), outcome);
            });
        }
    }

    impl Drop for PendingSchemeResponse {
        fn drop(&mut self) {
            self.dispatch(None);
        }
    }

    fn deliver_scheme_response(handle: ActiveSchemeTask, outcome: Option<SchemeFetchOutcome>) {
        if let Ok(mut map) = handle.active_tasks.lock()
            && map
                .get(&handle.task_key)
                .is_some_and(|entry| Arc::ptr_eq(entry, &handle.cancelled))
        {
            map.remove(&handle.task_key);
        }
        let Some(outcome) = outcome else {
            return;
        };
        if handle.cancelled.load(Ordering::Acquire) {
            return;
        }

        match outcome {
            SchemeFetchOutcome::Ok {
                content_range,
                status,
                content_type,
                csp,
                body,
            } => {
                let http_ver = NSString::from_str("HTTP/1.1");
                let k_ct = NSString::from_str("Content-Type");
                let v_ct = NSString::from_str(&content_type);
                let k_csp = NSString::from_str("Content-Security-Policy");
                let v_csp = NSString::from_str(&csp);
                let k_nosniff = NSString::from_str("X-Content-Type-Options");
                let v_nosniff = NSString::from_str("nosniff");
                let k_cache = NSString::from_str("Cache-Control");
                let v_cache = NSString::from_str("no-store");

                let k_len = NSString::from_str("Content-Length");
                let v_len = NSString::from_str(&body.len().to_string());
                let k_range = NSString::from_str("Content-Range");
                let v_range = content_range.as_deref().map(NSString::from_str);
                let mut keys = vec![&*k_ct, &*k_csp, &*k_nosniff, &*k_cache, &*k_len];
                let mut values = vec![&*v_ct, &*v_csp, &*v_nosniff, &*v_cache, &*v_len];
                if let Some(value) = v_range.as_deref() {
                    keys.push(&k_range);
                    values.push(value);
                }
                let headers = NSDictionary::from_slices(&keys, &values);
                let response = NSHTTPURLResponse::initWithURL_statusCode_HTTPVersion_headerFields(
                    NSHTTPURLResponse::alloc(),
                    &handle.url,
                    status,
                    Some(&http_ver),
                    Some(&headers),
                );
                if let Some(http_resp) = response {
                    let ns_resp: &NSURLResponse = &http_resp;
                    let data = NSData::with_bytes(&body);
                    // SAFETY: Called on main thread for an active, unstopped `WKURLSchemeTask`.
                    unsafe {
                        handle.task.didReceiveResponse(ns_resp);
                        handle.task.didReceiveData(&data);
                        handle.task.didFinish();
                    }
                } else {
                    fail_task(&handle.task, -1, "Failed to build HTTP response");
                }
            }
            SchemeFetchOutcome::Err { code, message } => {
                fail_task(&handle.task, code, &message);
            }
        }
    }

    fn fail_task(task: &ProtocolObject<dyn WKURLSchemeTask>, code: NSInteger, _message: &str) {
        let domain = NSString::from_str("org.neondojo.anki-scheme");
        // SAFETY: `userInfo` is absent, so no value in it can have a wrong type.
        let err = unsafe { NSError::errorWithDomain_code_userInfo(&domain, code, None) };
        // SAFETY: every caller runs on the main thread with a task that WebKit has
        // not stopped and that has not finished.
        unsafe {
            task.didFailWithError(&err);
        }
    }

    define_class!(
        #[unsafe(super(NSObject))]
        #[thread_kind = MainThreadOnly]
        #[ivars = SchemeHandlerIvars]
        struct NeondojoAnkiSchemeHandler;

        unsafe impl NSObjectProtocol for NeondojoAnkiSchemeHandler {}

        unsafe impl WKURLSchemeHandler for NeondojoAnkiSchemeHandler {
            #[unsafe(method(webView:startURLSchemeTask:))]
            unsafe fn web_view_start_url_scheme_task(
                &self,
                _web_view: &WKWebView,
                url_scheme_task: &ProtocolObject<dyn WKURLSchemeTask>,
            ) {
                // SAFETY: WebKit passes a live task on the main thread.
                let request = unsafe { url_scheme_task.request() };
                let range = request
                    .valueForHTTPHeaderField(&NSString::from_str("Range"))
                    .map(|v| v.to_string());
                let Some(url) = request.URL() else {
                    fail_task(url_scheme_task, 400, "Missing request URL");
                    return;
                };
                let url_str = url
                    .absoluteString()
                    .map(|s| s.to_string())
                    .unwrap_or_default();

                let Some(route) = parse_anki_scheme_url(&url_str) else {
                    fail_task(url_scheme_task, 404, "Unsupported neondojo-anki route");
                    return;
                };

                let task_key = std::ptr::from_ref(url_scheme_task) as usize;
                let cancelled = Arc::new(AtomicBool::new(false));
                let ivars = self.ivars();
                if let Ok(mut map) = ivars.active_tasks.lock()
                    && let Some(prev) = map.insert(task_key, Arc::clone(&cancelled))
                {
                    prev.store(true, Ordering::Release);
                }

                // SAFETY: the pointer comes from a live reference, so it is valid
                // to retain.
                let retained_task: Retained<ProtocolObject<dyn WKURLSchemeTask>> =
                    unsafe { Retained::retain(std::ptr::from_ref(url_scheme_task).cast_mut()) }
                        .expect("retain WKURLSchemeTask");
                let pending = PendingSchemeResponse(Some(MainThreadBound::new(
                    ActiveSchemeTask {
                        task: retained_task,
                        url,
                        task_key,
                        cancelled,
                        active_tasks: Arc::clone(&ivars.active_tasks),
                    },
                    self.mtm(),
                )));

                let review_state = ivars.review_state.clone();
                let facade = ivars.facade.clone();
                let appearance = Arc::clone(&ivars.appearance);
                let tokio_handle = ivars.tokio.clone();

                tokio_handle.spawn(async move {
                    let outcome = match route {
                        AnkiSchemeRoute::Card { card_id, side } => {
                            match facade.get_anki_card_face_parts(card_id, side).await {
                                Ok(parts) => {
                                    let (active_palette, locale) = appearance
                                        .lock()
                                        .map(|guard| *guard)
                                        .unwrap_or_else(|err| *err.into_inner());
                                    let state = if parts.xg2anki {
                                        review_state.for_face(card_id, side, &parts.package)
                                    } else {
                                        String::new()
                                    };
                                    let doc =
                                        prepare_anki_face(&parts, active_palette, &state, locale);
                                    SchemeFetchOutcome::Ok {
                                        content_range: None,
                                        status: 200,
                                        content_type: "text/html; charset=utf-8".into(),
                                        csp: doc.policy,
                                        body: doc.html.into_bytes(),
                                    }
                                }
                                Err(err) => SchemeFetchOutcome::Err {
                                    code: 404,
                                    message: err.body.error,
                                },
                            }
                        }
                        AnkiSchemeRoute::Media { package, name } => {
                            match facade.get_anki_media_blob(&package, &name).await {
                                Ok(blob) => {
                                    let (status, bytes, content_range) =
                                        super::media_range(range.as_deref(), blob.bytes.len());
                                    let body = if status == 200 {
                                        blob.bytes
                                    } else {
                                        blob.bytes[bytes].to_vec()
                                    };
                                    SchemeFetchOutcome::Ok {
                                        status,
                                        content_range,
                                        content_type: blob.content_type,
                                        csp: ANKI_MEDIA_CSP.into(),
                                        body,
                                    }
                                }
                                Err(err) => SchemeFetchOutcome::Err {
                                    code: 404,
                                    message: err.body.error,
                                },
                            }
                        }
                    };

                    pending.complete(outcome);
                });
            }

            #[unsafe(method(webView:stopURLSchemeTask:))]
            unsafe fn web_view_stop_url_scheme_task(
                &self,
                _web_view: &WKWebView,
                url_scheme_task: &ProtocolObject<dyn WKURLSchemeTask>,
            ) {
                let task_key = std::ptr::from_ref(url_scheme_task) as usize;
                if let Ok(mut map) = self.ivars().active_tasks.lock()
                    && let Some(flag) = map.remove(&task_key)
                {
                    flag.store(true, Ordering::Release);
                }
            }
        }
    );

    impl NeondojoAnkiSchemeHandler {
        fn new(
            mtm: MainThreadMarker,
            facade: BackendFacade,
            tokio: Handle,
            appearance: Arc<Mutex<(NeonPalette, Locale)>>,
            review_state: super::xg2anki::FaceState,
        ) -> Retained<Self> {
            let this = mtm.alloc::<Self>().set_ivars(SchemeHandlerIvars {
                facade,
                tokio,
                appearance,
                active_tasks: Arc::new(Mutex::new(HashMap::new())),
                review_state,
            });
            // SAFETY: `NSObject`'s `init` has this signature, and the instance
            // variables are set.
            unsafe { msg_send![super(this), init] }
        }

        /// Marks every in-flight `WKURLSchemeTask` as cancelled so stale
        /// responses from a previous card can never deliver into the next card.
        fn cancel_all_tasks(&self) {
            if let Ok(mut map) = self.ivars().active_tasks.lock() {
                for (_, cancelled) in map.drain() {
                    cancelled.store(true, Ordering::Release);
                }
            }
        }
    }

    define_class!(
        #[unsafe(super(NSObject))]
        #[thread_kind = MainThreadOnly]
        #[ivars = ()]
        struct NeondojoAnkiNavigationDelegate;

        unsafe impl NSObjectProtocol for NeondojoAnkiNavigationDelegate {}

        unsafe impl WKNavigationDelegate for NeondojoAnkiNavigationDelegate {
            #[unsafe(method(webView:decidePolicyForNavigationAction:decisionHandler:))]
            unsafe fn web_view_decide_policy_for_navigation_action(
                &self,
                _web_view: &WKWebView,
                navigation_action: &WKNavigationAction,
                decision_handler: &DynBlock<dyn Fn(WKNavigationActionPolicy)>,
            ) {
                // SAFETY: WebKit passes a live action on the main thread.
                let url_str = unsafe { navigation_action.request() }
                    .URL()
                    .and_then(|u| u.absoluteString())
                    .map(|s| s.to_string())
                    .unwrap_or_default();
                let policy = if is_allowed_navigation_url(&url_str) {
                    WKNavigationActionPolicy::Allow
                } else {
                    WKNavigationActionPolicy::Cancel
                };
                decision_handler.call((policy,));
            }
        }
    );

    impl NeondojoAnkiNavigationDelegate {
        fn new(mtm: MainThreadMarker) -> Retained<Self> {
            let this = mtm.alloc::<Self>().set_ivars(());
            // SAFETY: `NSObject`'s `init` has this signature, and the instance
            // variables are set.
            unsafe { msg_send![super(this), init] }
        }
    }

    define_class!(
        #[unsafe(super(NSObject))]
        #[thread_kind = MainThreadOnly]
        #[ivars = ()]
        struct NeondojoAnkiUiDelegate;

        unsafe impl NSObjectProtocol for NeondojoAnkiUiDelegate {}

        unsafe impl WKUIDelegate for NeondojoAnkiUiDelegate {
            #[unsafe(method_id(webView:createWebViewWithConfiguration:forNavigationAction:windowFeatures:))]
            unsafe fn web_view_create_web_view(
                &self,
                _web_view: &WKWebView,
                _configuration: &WKWebViewConfiguration,
                _navigation_action: &WKNavigationAction,
                _window_features: &WKWindowFeatures,
            ) -> Option<Retained<WKWebView>> {
                None
            }

            #[unsafe(method(webView:runJavaScriptAlertPanelWithMessage:initiatedByFrame:completionHandler:))]
            unsafe fn web_view_run_js_alert(
                &self,
                _web_view: &WKWebView,
                _message: &NSString,
                _frame: &WKFrameInfo,
                completion_handler: &DynBlock<dyn Fn()>,
            ) {
                completion_handler.call(());
            }

            #[unsafe(method(webView:runJavaScriptConfirmPanelWithMessage:initiatedByFrame:completionHandler:))]
            unsafe fn web_view_run_js_confirm(
                &self,
                _web_view: &WKWebView,
                _message: &NSString,
                _frame: &WKFrameInfo,
                completion_handler: &DynBlock<dyn Fn(Bool)>,
            ) {
                completion_handler.call((Bool::NO,));
            }

            #[unsafe(method(webView:runJavaScriptTextInputPanelWithPrompt:defaultText:initiatedByFrame:completionHandler:))]
            unsafe fn web_view_run_js_prompt(
                &self,
                _web_view: &WKWebView,
                _prompt: &NSString,
                _default_text: Option<&NSString>,
                _frame: &WKFrameInfo,
                completion_handler: &DynBlock<dyn Fn(*mut NSString)>,
            ) {
                completion_handler.call((std::ptr::null_mut(),));
            }

            #[unsafe(method(webView:runOpenPanelWithParameters:initiatedByFrame:completionHandler:))]
            unsafe fn web_view_run_open_panel(
                &self,
                _web_view: &WKWebView,
                _parameters: &WKOpenPanelParameters,
                _frame: &WKFrameInfo,
                completion_handler: &DynBlock<dyn Fn(*mut NSArray<NSURL>)>,
            ) {
                completion_handler.call((std::ptr::null_mut(),));
            }
        }
    );

    impl NeondojoAnkiUiDelegate {
        fn new(mtm: MainThreadMarker) -> Retained<Self> {
            let this = mtm.alloc::<Self>().set_ivars(());
            // SAFETY: `NSObject`'s `init` has this signature, and the instance
            // variables are set.
            unsafe { msg_send![super(this), init] }
        }
    }

    /// Owns a live macOS `WKWebView` composited inside GPUI via [`NativeView`].
    pub(super) struct NativeAnkiWebViewHost {
        web_view: Retained<WKWebView>,
        native_view: NativeView,
        _handler: Retained<NeondojoAnkiSchemeHandler>,
        _nav_delegate: Retained<NeondojoAnkiNavigationDelegate>,
        _ui_delegate: Retained<NeondojoAnkiUiDelegate>,
        appearance: Arc<Mutex<(NeonPalette, Locale)>>,
        loaded_url: Option<String>,
        navigation_generation: std::rc::Rc<std::cell::Cell<u64>>,
        torn_down: bool,
    }

    impl NativeAnkiWebViewHost {
        /// Attempts to create and attach a `WKWebView` backed by `facade` to `window`
        /// via `gpui_kit::NativeView` on the macOS main thread.
        ///
        /// Returns `None` in headless tests (when `NSApp` is uninitialized, not on main
        /// thread, or the platform window cannot composite native views).
        pub(super) fn try_new(
            facade: BackendFacade,
            tokio: Handle,
            palette: NeonPalette,
            reveal: tokio::sync::mpsc::Sender<uuid::Uuid>,
            review_state: super::xg2anki::FaceState,
            window: &mut Window,
            cx: &mut App,
        ) -> Option<Self> {
            let mtm = MainThreadMarker::new()?;
            // Never initialize AppKit in headless test processes where NSApplication was never launched.
            // SAFETY: AppKit defines `NSApp` for the life of the process and only
            // writes it on the main thread, where this runs.
            if unsafe { NSApp.is_null() } {
                return None;
            }

            let appearance = Arc::new(Mutex::new((palette, current_locale(cx))));
            let handler = NeondojoAnkiSchemeHandler::new(
                mtm,
                facade,
                tokio,
                Arc::clone(&appearance),
                review_state,
            );
            let nav_delegate = NeondojoAnkiNavigationDelegate::new(mtm);
            let ui_delegate = NeondojoAnkiUiDelegate::new(mtm);

            // SAFETY: `mtm` proves this is the main thread, which WebKit requires here
            // and for the calls below.
            let config = unsafe { WKWebViewConfiguration::new(mtm) };
            super::xg2anki::install_reveal_handler(mtm, &config, reveal);
            // SAFETY: on the main thread, as `mtm` proves.
            let data_store = unsafe { WKWebsiteDataStore::nonPersistentDataStore(mtm) };
            let scheme = NSString::from_str(ANKI_SCHEME);
            let handler_proto = ProtocolObject::from_ref(&*handler);
            // SAFETY: on the main thread. The scheme is a valid custom one that WebKit
            // does not handle itself, and this new configuration has no handler for it.
            unsafe {
                config.setMediaTypesRequiringUserActionForPlayback(
                    objc2_web_kit::WKAudiovisualMediaTypes::Video,
                );
                config.setWebsiteDataStore(&data_store);
                config.setURLSchemeHandler_forURLScheme(Some(handler_proto), &scheme);
            }

            let zero_rect = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(1.0, 1.0));
            // SAFETY: on the main thread, and `config` is fully set up. WebKit copies it.
            let web_view = unsafe {
                WKWebView::initWithFrame_configuration(mtm.alloc::<WKWebView>(), zero_rect, &config)
            };
            // SAFETY: on the main thread. WebKit holds both delegates weakly, so it
            // never uses one that is gone.
            unsafe {
                web_view.setNavigationDelegate(Some(ProtocolObject::from_ref(&*nav_delegate)));
                web_view.setUIDelegate(Some(ProtocolObject::from_ref(&*ui_delegate)));
            }
            apply_appearance(&web_view, palette.mode.is_dark());

            let view_ptr = NonNull::from(&*web_view).cast::<c_void>();
            // SAFETY: `web_view` is a live `NSView` subclass not attached to any superview.
            let native_view = unsafe { NativeView::new(view_ptr, window, cx) }.ok()?;
            native_view.set_background(palette.surface, cx);
            reserve_desktop_shortcuts(&native_view);

            Some(Self {
                web_view,
                native_view,
                _handler: handler,
                _nav_delegate: nav_delegate,
                _ui_delegate: ui_delegate,
                appearance,
                loaded_url: None,
                navigation_generation: Default::default(),
                torn_down: false,
            })
        }

        pub(super) fn native_view(&self) -> NativeView {
            self.native_view.clone()
        }

        pub(super) fn load_url(&mut self, url_str: &str) {
            if self.loaded_url.as_deref() == Some(url_str) {
                return;
            }
            let Some(url) = NSURL::URLWithString(&NSString::from_str(url_str)) else {
                return;
            };
            let request = NSURLRequest::requestWithURL(&url);
            let previous = self.loaded_url.replace(url_str.to_owned());
            let generation = self.navigation_generation.get().wrapping_add(1);
            self.navigation_generation.set(generation);
            if let Some(card_id) = super::xg2anki::front_to_back(previous.as_deref(), url_str)
                && self._handler.ivars().review_state.has_front(card_id)
            {
                // Capture only the current card's named display values before replacing its DOM.
                super::xg2anki::load_answer(
                    &self.web_view,
                    request,
                    card_id,
                    self._handler.ivars().review_state.clone(),
                    self.navigation_generation.clone(),
                    generation,
                );
            } else {
                self._handler.ivars().review_state.clear();
                // SAFETY: `web_view` is live and can only be used on the main thread.
                let _ = unsafe { self.web_view.loadRequest(&request) };
            }
        }

        pub(super) fn set_palette(&mut self, palette: NeonPalette, cx: &mut App) {
            let changed = {
                let mut guard = self
                    .appearance
                    .lock()
                    .unwrap_or_else(|err| err.into_inner());
                let prev = *guard;
                *guard = (palette, current_locale(cx));
                prev != *guard
            };
            self.native_view.set_background(palette.surface, cx);
            if changed {
                apply_appearance(&self.web_view, palette.mode.is_dark());
                if let Some(url) = self.loaded_url.clone() {
                    self.loaded_url = None;
                    self.load_url(&url);
                }
            }
        }

        /// Resets transient per-card state (in-flight loads, media playback,
        /// timers/DOM, scroll offset) before navigating the reused `WKWebView`
        /// to a new Anki card so Card A state never bleeds into Card B.
        pub(super) fn stop_and_reset_for_card_transition(&mut self) {
            if self.torn_down {
                return;
            }
            self.navigation_generation
                .set(self.navigation_generation.get().wrapping_add(1));
            super::xg2anki::save_display_settings(
                &self.web_view,
                self.loaded_url.as_deref(),
                self._handler.ivars().review_state.clone(),
            );
            self._handler.cancel_all_tasks();
            let cleanup_js = NSString::from_str(
                "(function(){try{document.querySelectorAll('audio,video').forEach(function(m){m.pause();m.src='';});window.scrollTo(0,0);if(document.body){document.body.innerHTML='';}}catch(_){}})();",
            );
            // SAFETY: `web_view` is live and can only be used on the main thread. No
            // completion handler is passed.
            unsafe {
                self.web_view.stopLoading();
                self.web_view
                    .evaluateJavaScript_completionHandler(&cleanup_js, None);
            }
            self.loaded_url = None;
        }

        pub(super) fn teardown(&mut self) {
            if !self.torn_down {
                self.stop_and_reset_for_card_transition();
                self.torn_down = true;
                // SAFETY: `web_view` is live and can only be used on the main thread.
                unsafe {
                    self.web_view.stopLoading();
                    self.web_view.setNavigationDelegate(None);
                    self.web_view.setUIDelegate(None);
                }
                self.loaded_url = None;
            }
        }
    }

    impl super::AnkiWebViewHost for NativeAnkiWebViewHost {
        fn stop_and_reset_for_card_transition(&mut self) {
            Self::stop_and_reset_for_card_transition(self);
        }

        fn load_url(&mut self, url_str: &str) {
            Self::load_url(self, url_str);
        }

        fn set_palette(&mut self, palette: NeonPalette, cx: &mut App) {
            Self::set_palette(self, palette, cx);
        }

        fn teardown(&mut self) {
            Self::teardown(self);
        }

        fn native_view(&self) -> Option<NativeView> {
            Some(Self::native_view(self))
        }
    }

    impl Drop for NativeAnkiWebViewHost {
        fn drop(&mut self) {
            if MainThreadMarker::new().is_some() {
                self.teardown();
            }
        }
    }

    fn reserve_desktop_shortcuts(native_view: &NativeView) {
        native_view.reserve_action::<Quit>();
        native_view.reserve_action::<OpenSettings>();
        native_view.reserve_action::<GoHome>();
        native_view.reserve_action::<SelectWorkspacePlay>();
        native_view.reserve_action::<SelectWorkspaceAnalysis>();
        native_view.reserve_action::<SelectWorkspaceStudy>();
        native_view.reserve_action::<SelectWorkspacePositions>();
        native_view.reserve_action::<SelectWorkspaceLibrary>();
        native_view.reserve_action::<SelectWorkspacePlayers>();
        native_view.reserve_action::<SelectWorkspaceExtras>();
        native_view.reserve_action::<CloseModal>();
        native_view.reserve_action::<FocusSearch>();
        native_view.reserve_action::<OpenCommandPalette>();
        native_view.reserve_action::<ShowAnswer>();
        native_view.reserve_action::<CheckOrContinue>();
        native_view.reserve_action::<RateAgain>();
        native_view.reserve_action::<RateHard>();
        native_view.reserve_action::<RateGood>();
        native_view.reserve_action::<RateEasy>();
    }

    fn apply_appearance(view: &NSView, dark_mode: bool) {
        // SAFETY: AppKit defines both names for the life of the process.
        let name = unsafe {
            if dark_mode {
                NSAppearanceNameDarkAqua
            } else {
                NSAppearanceNameAqua
            }
        };
        let appearance = NSAppearance::appearanceNamed(name);
        view.setAppearance(appearance.as_deref());
    }
}

/// Host abstraction over `macos::NativeAnkiWebViewHost` so `AnkiCardFaceView`
/// can reuse a single `WKWebView` across consecutive Anki cards and unit tests
/// can verify reuse and state-reset semantics deterministically without AppKit.
trait AnkiWebViewHost {
    fn stop_and_reset_for_card_transition(&mut self);
    fn load_url(&mut self, url_str: &str);
    fn set_palette(&mut self, palette: NeonPalette, cx: &mut App);
    fn teardown(&mut self);
    #[cfg(target_os = "macos")]
    fn native_view(&self) -> Option<gpui_kit::NativeView>;
}

/// GPUI view hosting the scoped `WKWebView` strictly for third-party HTML/JS
/// Anki cards (`card.kind == "anki"`).
///
/// Uses `gpui_kit::NativeView` for proper Metal paint-order compositing,
/// modal/popover occlusion, scroll-container clipping, and reserved global/FSRS
/// keyboard shortcuts. Falls back to a clean, testable GPUI card-face container
/// in headless tests (`#[gpui_kit::test]`) or when the library is closed.
pub struct AnkiCardFaceView {
    request: Option<AnkiCardFaceRequest>,
    visible: bool,
    palette: NeonPalette,
    native_host: Option<Box<dyn AnkiWebViewHost>>,
    reveal: tokio::sync::mpsc::Sender<Uuid>,
    review_state: xg2anki::FaceState,
}

pub struct AnkiShowAnswer(pub Uuid);
impl gpui_kit::EventEmitter<AnkiShowAnswer> for AnkiCardFaceView {}

impl AnkiCardFaceView {
    pub fn new(request: Option<AnkiCardFaceRequest>, cx: &mut Context<Self>) -> Self {
        let palette = NeonTheme::current_palette(cx);
        let (reveal, mut commands) = tokio::sync::mpsc::channel::<Uuid>(1);
        cx.spawn(async move |entity, cx| {
            while let Some(card) = commands.recv().await {
                if entity
                    .update(cx, |view, cx| {
                        if view.visible
                            && view.request.as_ref().is_some_and(|r| {
                                r.card_id == card && r.side_enum() == Some(AnkiCardSide::Front)
                            })
                        {
                            cx.emit(AnkiShowAnswer(card));
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        Self {
            request,
            visible: true,
            palette,
            native_host: None,
            reveal,
            review_state: Default::default(),
        }
    }

    #[cfg(test)]
    pub fn request(&self) -> Option<&AnkiCardFaceRequest> {
        self.request.as_ref()
    }

    #[cfg(test)]
    pub fn is_visible(&self) -> bool {
        self.visible
    }

    /// Switches the displayed Anki card face (`front` or `back`) or tears down when `None`.
    ///
    /// Reuses the existing `WKWebView` host across consecutive Anki cards instead
    /// of tearing down and recreating `WKWebView` + `NativeView` on every FSRS
    /// card transition, resetting transient card state before loading the next card.
    pub fn set_request(&mut self, request: Option<AnkiCardFaceRequest>, cx: &mut Context<Self>) {
        if self.request == request {
            return;
        }
        let card_changed = match (&self.request, &request) {
            (Some(a), Some(b)) => a.card_id != b.card_id,
            _ => true,
        };
        self.request = request;

        if self.request.is_none() {
            if let Some(mut host) = self.native_host.take() {
                host.teardown();
            }
        } else if let (Some(req), Some(host)) = (&self.request, &mut self.native_host) {
            if card_changed {
                host.stop_and_reset_for_card_transition();
            }
            if let Some(url) = req.scheme_url() {
                host.load_url(&url);
            }
        }

        cx.notify();
    }

    /// Shows or hides the underlying native `WKWebView` so it never bleeds over
    /// sibling tabs, modals, or hidden workspaces.
    pub fn set_visible(&mut self, visible: bool, cx: &mut Context<Self>) {
        if self.visible == visible {
            return;
        }
        self.visible = visible;
        cx.notify();
    }

    /// Explicitly stops loading and releases any attached native `WKWebView`.
    pub fn teardown(&mut self) {
        if let Some(mut host) = self.native_host.take() {
            host.teardown();
        }
    }

    #[cfg(target_os = "macos")]
    fn ensure_native_host(&mut self, palette: NeonPalette, window: &mut Window, cx: &mut App) {
        if !self.visible {
            return;
        }
        let Some(req) = &self.request else {
            return;
        };
        let Some(url) = req.scheme_url() else {
            return;
        };
        self.palette = palette;

        if self.native_host.is_none() {
            let facade = cx
                .try_global::<DesktopAppContext>()
                .and_then(|c| c.facade());
            let tokio = cx
                .try_global::<crate::tokio_bridge::TokioBridge>()
                .map(|_| crate::tokio_bridge::TokioBridge::handle(cx));
            if let (Some(facade), Some(tokio)) = (facade, tokio) {
                self.native_host = macos::NativeAnkiWebViewHost::try_new(
                    facade,
                    tokio,
                    palette,
                    self.reveal.clone(),
                    self.review_state.clone(),
                    window,
                    cx,
                )
                .map(|host| Box::new(host) as Box<dyn AnkiWebViewHost>);
            }
        }

        if let Some(host) = &mut self.native_host {
            host.set_palette(palette, cx);
            host.load_url(&url);
        }
    }
}

impl Drop for AnkiCardFaceView {
    fn drop(&mut self) {
        self.teardown();
    }
}

impl Render for AnkiCardFaceView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = NeonTheme::current_palette(cx);
        let locale = current_locale(cx);
        self.palette = p;

        #[cfg(target_os = "macos")]
        self.ensure_native_host(p, window, cx);
        #[cfg(not(target_os = "macos"))]
        let _ = window;

        let native_element = {
            #[cfg(target_os = "macos")]
            {
                if self.visible {
                    self.native_host
                        .as_deref()
                        .and_then(AnkiWebViewHost::native_view)
                } else {
                    None
                }
            }
            #[cfg(not(target_os = "macos"))]
            {
                None::<gpui_kit::Empty>
            }
        };
        let has_native_host = native_element.is_some();

        let side_label = self
            .request
            .as_ref()
            .and_then(AnkiCardFaceRequest::side_enum)
            .map(|side| match side {
                AnkiCardSide::Front => I18n::t(locale, "learning", "question"),
                AnkiCardSide::Back => I18n::t(locale, "learning", "solution"),
            })
            .unwrap_or("Anki");
        let scheme_url = self
            .request
            .as_ref()
            .and_then(AnkiCardFaceRequest::scheme_url)
            .unwrap_or_else(|| format!("{ANKI_SCHEME}://card/none"));

        let mut container = div()
            .id("anki-card-face-view")
            .test_support()
            .relative()
            .w_full()
            // Match the browser card viewport. WebKit scrolls longer documents inside it.
            .h((window.viewport_size().height * 0.65).clamp(px(384.), px(832.)))
            .flex_shrink_0()
            .rounded(px(8.0))
            .border_1()
            .border_color(p.border)
            .bg(p.surface)
            .overflow_hidden();

        if let Some(native_view) = native_element {
            container = container.child(native_view);
        } else {
            container =
                container.child(
                    div()
                        .v_flex()
                        .size_full()
                        .p(px(14.0))
                        .gap(px(8.0))
                        .child(
                            div()
                                .h_flex()
                                .items_center()
                                .justify_between()
                                .gap(px(8.0))
                                .child(div().text_label().text_color(p.text).child(
                                    SharedString::from(format!(
                                        "{} · {side_label}",
                                        I18n::t(locale, "card-search", "anki")
                                    )),
                                ))
                                .child(
                                    div()
                                        .text_micro()
                                        .mono_font()
                                        .px(px(6.0))
                                        .py(px(2.0))
                                        .rounded(px(4.0))
                                        .bg(p.surface_alt)
                                        .text_color(p.muted)
                                        .child(if has_native_host {
                                            "WKWebView · CSP"
                                        } else {
                                            "Anki HTML · CSP"
                                        }),
                                ),
                        )
                        .child(
                            div()
                                .text_meta()
                                .mono_font()
                                .text_color(p.muted)
                                .truncate()
                                .child(scheme_url),
                        ),
                );
        }

        container
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::configure_app;
    use crate::local_state::LocalUiState;
    use gpui_kit::{AppContext, WindowOptions, test::TestWindowExt};

    const VALID_PKG: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

    #[test]
    fn serves_webkit_media_ranges_and_reports_the_full_length() {
        assert_eq!(
            media_range(Some("bytes=0-1"), 100),
            (206, 0..2, Some("bytes 0-1/100".into()))
        );
        assert_eq!(media_range(Some("bytes=-4"), 100).1, 96..100);
        assert_eq!(media_range(Some("bytes=95-"), 100).1, 95..100);
        assert_eq!(media_range(Some("bytes=4-999"), 100).1, 4..100);
        assert_eq!(
            media_range(Some("bytes=100-"), 100),
            (416, 0..0, Some("bytes */100".into()))
        );
        assert_eq!(media_range(None, 100), (200, 0..100, None));
    }

    #[test]
    fn parses_valid_card_and_media_scheme_urls() {
        let id = Uuid::new_v4();
        assert_eq!(
            parse_anki_scheme_url(&format!("neondojo-anki://card/{id}/front")),
            Some(AnkiSchemeRoute::Card {
                card_id: id,
                side: AnkiCardSide::Front,
            })
        );
        assert_eq!(
            parse_anki_scheme_url(&format!("NEONDOJO-ANKI://card/{id}/BACK?v=1#top")),
            Some(AnkiSchemeRoute::Card {
                card_id: id,
                side: AnkiCardSide::Back,
            })
        );
        assert_eq!(
            parse_anki_scheme_url(&format!(
                "neondojo-anki://media/{VALID_PKG}/board%20shot%201.png"
            )),
            Some(AnkiSchemeRoute::Media {
                package: VALID_PKG.to_string(),
                name: "board shot 1.png".to_string(),
            })
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn root_relative_and_package_relative_media_resolve_through_the_same_handler() {
        use objc2_foundation::{NSString, NSURL};

        for package in [
            VALID_PKG.to_owned(),
            format!("ndeck-{VALID_PKG}-{VALID_PKG}"),
        ] {
            let base = NSURL::URLWithString(&NSString::from_str(&format!(
                "neondojo-anki://media/{package}/"
            )))
            .unwrap();
            for path in [
                "sample%20image.png".into(),
                format!("/api/anki-media/{package}/sample%20image.png"),
            ] {
                let url =
                    NSURL::URLWithString_relativeToURL(&NSString::from_str(&path), Some(&base))
                        .unwrap()
                        .absoluteString()
                        .unwrap();
                assert_eq!(
                    parse_anki_scheme_url(&url.to_string()),
                    Some(AnkiSchemeRoute::Media {
                        package: package.clone(),
                        name: "sample image.png".into(),
                    })
                );
            }
        }
    }

    #[test]
    fn rejects_invalid_schemes_uuids_packages_and_path_traversal() {
        let id = Uuid::new_v4();
        assert_eq!(parse_anki_scheme_url("https://example.com/a/b"), None);
        assert_eq!(parse_anki_scheme_url("file:///etc/passwd"), None);
        assert_eq!(
            parse_anki_scheme_url("neondojo-anki://card/not-a-uuid/front"),
            None
        );
        assert_eq!(
            parse_anki_scheme_url(&format!("neondojo-anki://card/{id}/sideways")),
            None
        );
        assert_eq!(
            parse_anki_scheme_url(&format!("neondojo-anki://card/{id}/front/extra")),
            None
        );
        // Package must be exact 64-char hex SHA-256
        assert_eq!(
            parse_anki_scheme_url("neondojo-anki://media/short/img.png"),
            None
        );
        assert_eq!(
            parse_anki_scheme_url(&format!(
                "neondojo-anki://media/{}z/img.png",
                &VALID_PKG[..63]
            )),
            None
        );
        // Path traversal and nested slashes rejected
        assert_eq!(
            parse_anki_scheme_url(&format!("neondojo-anki://media/{VALID_PKG}/../secret.png")),
            None
        );
        assert_eq!(
            parse_anki_scheme_url(&format!(
                "neondojo-anki://media/{VALID_PKG}/%2e%2e%2fsecret"
            )),
            None
        );
        assert_eq!(
            parse_anki_scheme_url(&format!("neondojo-anki://media/{VALID_PKG}/a/b.png")),
            None
        );
        assert_eq!(
            parse_anki_scheme_url(&format!("neondojo-anki://media/{VALID_PKG}/")),
            None
        );
        assert_eq!(
            parse_anki_scheme_url("neondojo-anki://unknown/foo/bar"),
            None
        );
    }

    #[test]
    fn card_csp_enforces_sandbox_and_blocks_base_and_form_hijacking() {
        for directive in [
            "sandbox allow-scripts;",
            "default-src 'none';",
            "form-action 'none';",
            "img-src neondojo-anki: data:;",
            "media-src neondojo-anki: data:;",
            "style-src 'unsafe-inline';",
            "script-src 'unsafe-inline'",
        ] {
            assert!(
                ANKI_CARD_CSP.contains(directive),
                "ANKI_CARD_CSP missing {directive}: {ANKI_CARD_CSP}"
            );
        }
        assert!(
            !ANKI_CARD_CSP.contains("base-uri"),
            "ANKI_CARD_CSP must not hardcode base-uri; prepare_anki_face scopes it per card"
        );
    }

    #[test]
    fn navigation_policy_only_allows_neondojo_anki_card_urls() {
        let id = Uuid::new_v4();
        assert!(is_allowed_navigation_url(&format!(
            "neondojo-anki://card/{id}/front"
        )));
        assert!(is_allowed_navigation_url(&format!(
            "neondojo-anki://card/{id}/back"
        )));
        for blocked in [
            "https://example.com",
            "http://localhost:8787/",
            "file:///etc/passwd",
            "javascript:alert(1)",
            "mailto:user@example.com",
            "about:blank",
            "data:text/html,<script>alert(1)</script>",
            &format!("neondojo-anki://media/{VALID_PKG}/pos.png"),
        ] {
            assert!(
                !is_allowed_navigation_url(blocked),
                "navigation policy must reject {blocked}"
            );
        }
    }

    #[test]
    fn structured_faces_preserve_templates_and_render_the_trusted_shell_in_both_palettes() {
        use crate::theme::{NeonPaletteId, ResolvedMode};

        let parts = AnkiCardFaceParts {
            xg2anki: false,
            audio: None,
            package: VALID_PKG.to_string(),
            css: r#".card::after { content: "<body>"; }"#.to_owned(),
            template_number: 12,
            content: format!(
                r#"<img src="pos.png"><img src="/api/anki-media/{VALID_PKG}/extra.png"><a href='/api/anki-media/{VALID_PKG}/detail.png'>detail</a>"#
            ),
        };

        let club_light = NeonPalette::resolve(NeonPaletteId::Club, ResolvedMode::Light);
        let light = prepare_anki_face(&parts, club_light, "{}", Locale::En);
        let policy = light.policy;
        assert!(policy.contains(&format!("base-uri neondojo-anki://media/{VALID_PKG}/;")));
        assert!(!policy.contains("base-uri 'none'"));
        let light = light.html;
        assert!(light.contains(&format!(
            r#"<meta http-equiv="Content-Security-Policy" content="{policy}">"#
        )));
        assert!(light.contains(&format!(
            r#"<base href="neondojo-anki://media/{VALID_PKG}/">"#
        )));
        assert!(light.contains(&parts.content));
        assert!(light.contains(&parts.css));
        assert!(light.starts_with("<!doctype html><html><head><meta http-equiv="));
        assert!(light.contains(r#"<body class="card card12 mac">"#));
        assert!(light.contains("color-scheme:light"));
        assert!(light.contains("background:#fbfdf9;color:#22332c"));
        assert!(!light.contains("nightMode"));

        let paper_dark = NeonPalette::resolve(NeonPaletteId::Paper, ResolvedMode::Dark);
        let dark = prepare_anki_face(&parts, paper_dark, "{}", Locale::En).html;
        assert!(dark.contains(&format!(
            r#"<meta http-equiv="Content-Security-Policy" content="{policy}">"#
        )));
        assert!(dark.contains(&format!(
            r#"<base href="neondojo-anki://media/{VALID_PKG}/">"#
        )));
        assert!(dark.contains("color-scheme:dark"));
        assert!(dark.contains("background:#28221f;color:#f0e7dc"));
        assert!(dark.contains(r#"<body class="card card12 mac nightMode night_mode">"#));
        assert!(dark.contains(&parts.css));

        // An invalid stored fingerprint cannot contribute to the base tag or policy.
        let graphite_dark = NeonPalette::resolve(NeonPaletteId::Graphite, ResolvedMode::Dark);
        let incomplete = AnkiCardFaceParts {
            audio: None,
            package: "missing".into(),
            content: "<p>Hello</p>".into(),
            ..parts
        };
        let fragment_doc = prepare_anki_face(&incomplete, graphite_dark, "{}", Locale::En);
        assert!(!fragment_doc.html.contains("<base "));
        assert!(fragment_doc.policy.contains(ANKI_CARD_CSP));
        assert!(fragment_doc.policy.contains("base-uri 'none';"));
        let fragment = fragment_doc.html;
        assert!(fragment.contains(&fragment_doc.policy));
        assert!(fragment.contains("nightMode"));
        assert!(fragment.contains("background:#1f232a;color:#e8ecf2"));
        assert!(fragment.contains("<p>Hello</p>"));
    }

    #[gpui_kit::test]
    async fn anki_card_face_view_renders_and_switches_cleanly_in_headless_mode(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            configure_app(LocalUiState::default(), false, cx);
        });

        let card_a = Uuid::new_v4();
        let card_b = Uuid::new_v4();

        let (window, view) = cx
            .update(|cx| {
                gpui_kit::open_window(WindowOptions::default(), cx, |_window, cx| {
                    cx.new(|cx| {
                        AnkiCardFaceView::new(
                            Some(AnkiCardFaceRequest::new(card_a, AnkiCardSide::Front)),
                            cx,
                        )
                    })
                })
            })
            .expect("open headless window for AnkiCardFaceView");

        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            assert!(window.find("anki-card-face-view").visible());
            assert_eq!(
                view.read(cx)
                    .request()
                    .and_then(AnkiCardFaceRequest::scheme_url),
                Some(format!("neondojo-anki://card/{card_a}/front"))
            );

            // Switch to back face
            view.update(cx, |v, cx| {
                v.set_request(
                    Some(AnkiCardFaceRequest::new(card_a, AnkiCardSide::Back)),
                    cx,
                );
            });
            window.render_frame(cx);
            assert_eq!(
                view.read(cx)
                    .request()
                    .and_then(AnkiCardFaceRequest::scheme_url),
                Some(format!("neondojo-anki://card/{card_a}/back"))
            );

            // Switch to different card and toggle visibility
            view.update(cx, |v, cx| {
                v.set_request(
                    Some(AnkiCardFaceRequest::new(card_b, AnkiCardSide::Front)),
                    cx,
                );
                v.set_visible(false, cx);
            });
            window.render_frame(cx);
            assert!(!view.read(cx).is_visible());

            // Clear request (teardown)
            view.update(cx, |v, cx| {
                v.set_request(None, cx);
            });
            window.render_frame(cx);
            assert!(view.read(cx).request().is_none());
        })
        .expect("update headless window for AnkiCardFaceView");
    }

    #[gpui_kit::test]
    async fn anki_card_face_view_reuses_host_across_consecutive_cards_and_resets_state(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use std::sync::{Arc, Mutex};

        #[derive(Default)]
        struct MockHostLog {
            events: Vec<String>,
            loaded_url: Option<String>,
            reset_count: usize,
            teardown_count: usize,
        }

        struct MockAnkiWebViewHost {
            log: Arc<Mutex<MockHostLog>>,
        }

        impl AnkiWebViewHost for MockAnkiWebViewHost {
            fn stop_and_reset_for_card_transition(&mut self) {
                let mut log = self.log.lock().unwrap();
                log.reset_count += 1;
                log.loaded_url = None;
                log.events.push("reset".to_string());
            }

            fn load_url(&mut self, url_str: &str) {
                let mut log = self.log.lock().unwrap();
                if log.loaded_url.as_deref() == Some(url_str) {
                    return;
                }
                log.loaded_url = Some(url_str.to_string());
                log.events.push(format!("load:{url_str}"));
            }

            fn set_palette(&mut self, _palette: NeonPalette, _cx: &mut App) {}

            fn teardown(&mut self) {
                let mut log = self.log.lock().unwrap();
                log.teardown_count += 1;
                log.loaded_url = None;
                log.events.push("teardown".to_string());
            }

            #[cfg(target_os = "macos")]
            fn native_view(&self) -> Option<gpui_kit::NativeView> {
                None
            }
        }

        cx.update(|cx| {
            gpui_kit::init(cx);
            configure_app(LocalUiState::default(), false, cx);
        });

        let card_a = Uuid::new_v4();
        let card_b = Uuid::new_v4();
        let log = Arc::new(Mutex::new(MockHostLog::default()));
        let host_log = Arc::clone(&log);

        let view = cx.update(|cx| {
            cx.new(|cx| {
                let mut v = AnkiCardFaceView::new(
                    Some(AnkiCardFaceRequest::new(card_a, AnkiCardSide::Front)),
                    cx,
                );
                v.native_host = Some(Box::new(MockAnkiWebViewHost { log: host_log }));
                v
            })
        });

        cx.update(|cx| {
            // Same card front -> back: reuses host without reset or teardown.
            view.update(cx, |v, cx| {
                v.set_request(
                    Some(AnkiCardFaceRequest::new(card_a, AnkiCardSide::Back)),
                    cx,
                );
            });
            assert!(view.read(cx).native_host.is_some());

            // Consecutive card A -> card B: reuses host, resets state first, then loads card B.
            view.update(cx, |v, cx| {
                v.set_request(
                    Some(AnkiCardFaceRequest::new(card_b, AnkiCardSide::Front)),
                    cx,
                );
            });
            assert!(
                view.read(cx).native_host.is_some(),
                "host must be reused across consecutive Anki cards instead of torn down"
            );
        });

        {
            let guard = log.lock().unwrap();
            assert_eq!(guard.teardown_count, 0, "no teardown between cards");
            assert_eq!(
                guard.reset_count, 1,
                "card A -> B must reset transient state"
            );
            assert_eq!(
                guard.events,
                vec![
                    format!("load:neondojo-anki://card/{card_a}/back"),
                    "reset".to_string(),
                    format!("load:neondojo-anki://card/{card_b}/front"),
                ]
            );
        }

        // Leaving Anki review (`None`) tears down and releases the host cleanly.
        cx.update(|cx| {
            view.update(cx, |v, cx| {
                v.set_request(None, cx);
            });
            assert!(view.read(cx).native_host.is_none());
        });
        assert_eq!(log.lock().unwrap().teardown_count, 1);
    }
}
