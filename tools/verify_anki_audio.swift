// Developer-side playback check. The Rust verifier supplies the real reviewer
// body and media from SQLite, plus the ordered AV lists produced by Anki.
import AppKit
import WebKit

struct Fixture: Decodable {
    struct Page: Decodable {
        let key, body, package: String
        let queue: [String]
        let replay: String?
    }
    struct Clip: Decodable { let mime: String; let bytes: Data }
    let pages: [Page]
    let media: [String: Clip]
}

func fail(_ message: String) -> Never {
    FileHandle.standardError.write(Data((message + "\n").utf8))
    exit(1)
}

final class PlaybackCheck: NSObject, WKURLSchemeHandler, WKScriptMessageHandler {
    let fixture: Fixture
    var index = -1
    var started: [String] = []
    var ended: [String] = []
    var loaded = false
    var replaying = false
    var checking = false
    var view: WKWebView!
    var window: NSWindow!

    init(_ fixture: Fixture) { self.fixture = fixture }
    var page: Fixture.Page { fixture.pages[index] }
    var expected: [String] { replaying ? [page.replay!] : page.queue }

    func run() {
        let config = WKWebViewConfiguration()
        config.websiteDataStore = .nonPersistent()
        config.mediaTypesRequiringUserActionForPlayback = .video
        config.setURLSchemeHandler(self, forURLScheme: "neondojo-anki")
        config.userContentController.add(self, name: "playback")
        let observer = #"""
        const report = (event, name = "") => window.webkit.messageHandlers.playback.postMessage([location.pathname,event,name]);
        for (const event of ["playing","ended","error"]) {
            document.addEventListener(event, e => {
                if (e.target instanceof HTMLAudioElement) {
                    report(event, decodeURIComponent(new URL(e.target.currentSrc || e.target.src).pathname.split("/").pop()));
                }
            }, true);
        }
        window.addEventListener("load", () => report("load"));
        """#
        config.userContentController.addUserScript(WKUserScript(source: observer, injectionTime: .atDocumentStart, forMainFrameOnly: true))
        view = WKWebView(frame: NSRect(x: 0, y: 0, width: 300, height: 200), configuration: config)
        window = NSWindow(contentRect: view.frame, styleMask: [.borderless], backing: .buffered, defer: false)
        window.contentView = view
        window.orderBack(nil)
        advance()
    }

    func advance() {
        index += 1
        if index == fixture.pages.count {
            print("WebKit played the Anki queues for \(index) faces, including silent sides and manual replay")
            exit(0)
        }
        started = []; ended = []; loaded = false; replaying = false; checking = false
        let current = index
        DispatchQueue.main.asyncAfter(deadline: .now() + 15) {
            if self.index == current { fail("\(self.page.key) timed out after \(self.ended), expected \(self.expected)") }
        }
        view.load(URLRequest(url: URL(string: "neondojo-anki://card/\(index)")!))
    }

    func webView(_ view: WKWebView, start task: WKURLSchemeTask) {
        let url = task.request.url!
        let bytes: Data
        let mime: String
        var headers = ["X-Content-Type-Options": "nosniff"]
        if url.host == "card" {
            let base = "neondojo-anki://media/\(page.package)/"
            let html = "<!doctype html><meta charset=utf-8><base href=\"\(base)\"><body>\(page.body)</body>"
            bytes = Data(html.utf8); mime = "text/html; charset=utf-8"
            headers["Content-Security-Policy"] = "sandbox allow-scripts; default-src 'none'; script-src 'unsafe-inline'; media-src neondojo-anki:; base-uri \(base)"
        } else {
            guard url.host == "media", url.pathComponents.dropFirst().first == page.package,
                  let clip = fixture.media[url.lastPathComponent] else { fail("Unexpected media request \(url)") }
            bytes = clip.bytes; mime = clip.mime
        }
        headers["Content-Type"] = mime
        headers["Content-Length"] = String(bytes.count)
        task.didReceive(HTTPURLResponse(url: url, statusCode: 200, httpVersion: "HTTP/1.1", headerFields: headers)!)
        task.didReceive(bytes)
        task.didFinish()
    }
    func webView(_ view: WKWebView, stop task: WKURLSchemeTask) {}

    func userContentController(_ controller: WKUserContentController, didReceive message: WKScriptMessage) {
        guard let fields = message.body as? [String], fields.count == 3, fields[0] == "/\(index)" else { return }
        switch fields[1] {
        case "load": loaded = true
        case "playing": started.append(fields[2])
        case "ended": ended.append(fields[2])
        default: fail("\(page.key) audio error for \(fields[2])")
        }
        guard expected.starts(with: started), expected.starts(with: ended) else {
            fail("\(page.key) played \(started), ended \(ended), expected \(expected)")
        }
        if loaded && started == expected && ended == expected && !checking {
            checking = true
            // Leave time for an erroneous extra track to start, including on silent faces.
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.2) {
                if !self.replaying, let name = self.page.replay {
                    self.replaying = true; self.started = []; self.ended = []; self.checking = false
                    self.view.callAsyncJavaScript(
                        "const b = [...document.querySelectorAll('button')].find(b => b.title === 'Play ' + name); b.click()",
                        arguments: ["name": name], in: nil, in: .page
                    ) { result in if case .failure(let error) = result { fail("Missing replay control: \(error)") } }
                } else { self.advance() }
            }
        }
    }
}

_ = NSApplication.shared
let fixture = try JSONDecoder().decode(Fixture.self, from: Data(contentsOf: URL(fileURLWithPath: CommandLine.arguments[1])))
let check = PlaybackCheck(fixture)
check.run()
NSApplication.shared.run()
