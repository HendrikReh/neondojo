import AppKit
import WebKit

struct Mask: Codable, Equatable {
  let pixels: [String: String]
  let border, toggle: Bool
}
struct Fixture: Decodable {
  struct Card: Decodable { let name, css, front, back: String }
  let cards: [Card]
  let reference: [String: Mask]
  let script, probe: String
}
final class Check: NSObject, WKNavigationDelegate, WKURLSchemeHandler {
  let source: Fixture
  var web: WKWebView!
  var panel: NSWindow!
  var page = -1
  var differences = 0
  var card: Fixture.Card { source.cards[page / 2] }
  var side: String { page.isMultiple(of: 2) ? "front" : "back" }
  init(_ fixture: Fixture) { source = fixture }
  func run() {
    let config = WKWebViewConfiguration()
    config.websiteDataStore = .nonPersistent()
    config.setURLSchemeHandler(self, forURLScheme: "neondojo-anki")
    web = WKWebView(frame: NSRect(x: 0, y: 0, width: 960, height: 720), configuration: config)
    web.navigationDelegate = self
    panel = NSWindow(
      contentRect: web.frame, styleMask: [.borderless], backing: .buffered, defer: false)
    panel.contentView = web
    panel.orderBack(nil)
    next()
  }
  func next() {
    page += 1
    if page == source.cards.count * 2 {
      print(
        "\(source.reference.count) Anki/WK mask states, \(differences) pixel or visibility differences"
      )
      exit(differences == 0 ? 0 : 1)
    }
    let current = page
    DispatchQueue.main.asyncAfter(deadline: .now() + 10) {
      if self.page == current {
        print("Mask check timeout")
        exit(2)
      }
    }
    web.load(URLRequest(url: URL(string: "neondojo-anki://card/\(page)")!))
  }
  func webView(_ view: WKWebView, start task: WKURLSchemeTask) {
    let body = side == "front" ? card.front : card.back
    let html =
      "<!doctype html><meta charset=utf-8><style>\(card.css)</style><script>\(source.script)</script><body class='card card1 mac'>\(body)</body>"
    task.didReceive(
      HTTPURLResponse(
        url: task.request.url!, statusCode: 200, httpVersion: "HTTP/1.1",
        headerFields: [
          "Content-Type": "text/html",
          "Content-Security-Policy":
            "sandbox allow-scripts; default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; img-src data:",
        ])!)
    task.didReceive(Data(html.utf8))
    task.didFinish()
  }
  func webView(_ view: WKWebView, stop task: WKURLSchemeTask) {}
  func webView(_ view: WKWebView, didFinish navigation: WKNavigation!) {
    DispatchQueue.main.asyncAfter(deadline: .now() + 0.1) { self.test("shown") }
  }
  func test(_ action: String) {
    let command =
      action == "click"
      ? "document.querySelector('#toggle').click();"
      : action == "keyboard" ? "window.dispatchEvent(new KeyboardEvent('keydown',{key:'M'}));" : ""
    web.evaluateJavaScript(command + source.probe) { res, err in
      guard let json = res as? String,
        let actual = try? JSONDecoder().decode(Mask.self, from: Data(json.utf8))
      else {
        print(String(describing: err))
        exit(2)
      }
      let key = "\(self.card.name)/\(self.side)/\(action)"
      let want = self.source.reference[key]!
      if actual != want {
        for (p, color) in want.pixels.sorted(by: { $0.key < $1.key })
        where actual.pixels[p] != color {
          print("\(key) \(p): Anki \(color), WK \(actual.pixels[p]!)")
        }
        if want.border != actual.border {
          print("\(key) border: Anki \(want.border), WK \(actual.border)")
        }
        if want.toggle != actual.toggle {
          print("\(key) toggle: Anki \(want.toggle), WK \(actual.toggle)")
        }
        self.differences += 1
      }
      if self.side == "back" && action == "shown" {
        self.test("click")
      } else if self.side == "back" && action == "click" {
        self.test("keyboard")
      } else {
        self.next()
      }
    }
  }
}
_ = NSApplication.shared
let file = URL(fileURLWithPath: CommandLine.arguments[1])
let check = Check(try JSONDecoder().decode(Fixture.self, from: Data(contentsOf: file)))
check.run()
NSApplication.shared.run()
