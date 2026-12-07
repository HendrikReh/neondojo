// Developer-only companion to verify_xg2anki_display.py. The optional card
// templates and their media stay in temporary local files.
import AppKit
import UniformTypeIdentifiers
import WebKit

struct Snapshot: Codable, Equatable {
    struct Region: Codable, Equatable { let display, width, text: String }
    let settings, choice: String
    let options: [String: String]
    let regions: [String: Region]
}
struct Fixture: Decodable {
    struct Page: Decodable {
        let key, option, kind, side, css, body: String
        let expected: Snapshot
    }
    let pages: [Page]
    let probe, action, bridge, media: String
}
func fail(_ message: String) -> Never {
    FileHandle.standardError.write(Data((message + "\n").utf8))
    exit(1)
}
final class DisplayCheck: NSObject, WKNavigationDelegate, WKURLSchemeHandler, WKScriptMessageHandler {
    let fixture: Fixture
    var index = -1
    var state = "{}"
    var revealReceived = false
    var submitted = false
    var view: WKWebView!
    var window: NSWindow!
    var page: Fixture.Page { fixture.pages[index] }
    var path: String { "/\(index / 2)/\(page.side)" }
    init(_ fixture: Fixture) { self.fixture = fixture }

    func run() {
        let config = WKWebViewConfiguration()
        config.websiteDataStore = .nonPersistent()
        config.userContentController.add(self, name: "xg2ankiReview")
        config.setURLSchemeHandler(self, forURLScheme: "neondojo-anki")
        view = WKWebView(frame: NSRect(x: 0, y: 0, width: 960, height: 720), configuration: config)
        view.navigationDelegate = self
        window = NSWindow(contentRect: view.frame, styleMask: [.borderless], backing: .buffered, defer: false)
        window.contentView = view
        window.orderBack(nil)
        advance()
    }
    func advance() {
        index += 1
        if index == fixture.pages.count {
            print("Matched \(index) checker/cube reviewer faces in Anki Qt and WebKit, including typed settings and show-answer commands")
            exit(0)
        }
        revealReceived = false
        submitted = false
        if page.side == "front" { state = "{}" }
        let current = index
        DispatchQueue.main.asyncAfter(deadline: .now()+15) {
            if self.index == current { fail("Timeout for \(self.page.option) \(self.page.side)") }
        }
        view.load(URLRequest(url: URL(string: "neondojo-anki://card\(path)")!))
    }
    func webView(_ view: WKWebView, start task: WKURLSchemeTask) {
        let url = task.request.url!
        let bytes: Data
        var headers = [String:String]()
        if url.host == "card" && url.path == path {
            let base = "neondojo-anki://media/package/"
            let policy = "sandbox allow-scripts; default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; img-src neondojo-anki: data:; media-src neondojo-anki: data:; base-uri \(base)"
            let body = String(decoding: try! JSONEncoder().encode(page.body), as: UTF8.self).replacingOccurrences(of:"<", with:"\\u003c")
            let html = "<!doctype html><meta charset=utf-8><base href=\"\(base)\"><style>\(page.css)</style><body class=\"card card1 mac\"><div id=qa></div><script type=application/json id=nd-original-face>\(body)</script><script>Object.assign(document.body.dataset,\(state));\(fixture.bridge)</script></body>"
            headers["Content-Security-Policy"] = policy
            headers["Content-Type"] = "text/html; charset=utf-8"
            bytes = Data(html.utf8)
        } else if url.host == "media" && url.pathComponents.count == 3 && url.pathComponents[1] == "package" {
            let name = url.lastPathComponent
            guard name != ".", name != "..", !name.contains("/") else { fail("Invalid asset") }
            let file = URL(fileURLWithPath:fixture.media).appendingPathComponent(name)
            guard let data = try? Data(contentsOf: file) else {
                task.didFailWithError(URLError(.fileDoesNotExist)); return
            }
            headers["Content-Type"] = UTType(filenameExtension:file.pathExtension)?.preferredMIMEType ?? "application/octet-stream"
            bytes = data
        } else { task.didFailWithError(URLError(.unsupportedURL)); return }
        task.didReceive(HTTPURLResponse(url:url, statusCode:200, httpVersion:"HTTP/1.1", headerFields:headers)!)
        task.didReceive(bytes)
        task.didFinish()
    }
    func webView(_ view: WKWebView, stop task: WKURLSchemeTask) {}
    func webView(_ view: WKWebView, didFinish navigation: WKNavigation!) {
        view.evaluateJavaScript(fixture.probe) { result, error in
            guard let raw = result as? String, let actual = try? JSONDecoder().decode(Snapshot.self, from:Data(raw.utf8)) else {
                fail("Probe \(self.page.option) \(self.page.side): \(String(describing:error))")
            }
            let expected = self.page.expected
            guard actual == expected else {
                let opts = expected.options.filter { actual.options[$0.key] != $0.value }
                let regions = expected.regions.filter { actual.regions[$0.key] != $0.value }
                fail("\(self.page.kind)/\(self.page.option)/\(self.page.side) differs: settings \(actual.settings) vs \(expected.settings), choice \(actual.choice) vs \(expected.choice), options \(opts), regions \(regions) vs \(actual.regions.filter {regions[$0.key] != nil})")
            }
            if self.page.option == "typed" && self.page.side == "front" {
                self.view.evaluateJavaScript(self.fixture.action) { data, error in
                    guard let json = data as? String else { fail("Typed response failed: \(String(describing: error))") }
                    self.state = json.replacingOccurrences(of:"<", with:"\\u003c")
                    self.submitted = true
                    if self.revealReceived { self.advance() }
                }
            } else { self.advance() }
        }
    }
    func userContentController(_ controller: WKUserContentController, didReceive message: WKScriptMessage) {
        guard message.frameInfo.isMainFrame && message.frameInfo.request.url?.path == path
              && page.side == "front" && page.option == "typed" && message.body as? String == "ans"
              else { fail("Unexpected reviewer command") }
        revealReceived = true
        if submitted { advance() }
    }
}
_ = NSApplication.shared
let fixture = try JSONDecoder().decode(Fixture.self, from: Data(contentsOf: URL(fileURLWithPath:CommandLine.arguments[1])))
let check = DisplayCheck(fixture)
check.run()
NSApplication.shared.run()
