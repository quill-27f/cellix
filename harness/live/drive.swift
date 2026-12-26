// Drives real macOS apps for harness/live/hand.py: what a person's hands do, through the
// accessibility API and posted events, which macOS allows only a process it trusts (the
// terminal it runs in needs Accessibility and Screen Recording in System Settings).
//
//   drive trusted                       prints "ax post capture", each true or false
//   drive locked                        whether the screen is locked
//   drive quit <pid>                    asks the app to quit, as the Dock's Quit does
//   drive key <pid> cmd+q               the keys, to that app
//   drive keycheck cmd+q                whether `key` can send that, sending nothing
//   drive type <pid> <words>            types the words into that app
//   drive find <pid> <words>            prints "x y w h" of the first element saying them
//   drive press <pid> <words>           presses it
//   drive window <pid>                  prints "x y w h" of the app's first window
//   drive front <pid>                   brings the app to the front
//   drive frontmost                     the pid of the app in front
//   drive drag x0 y0 x1 y1 [ms]         a held drag, over ms milliseconds (300)
//   drive move x y [ctrl|cmd]           the pointer to x y, with Ctrl or Command held
//   drive click x y [ctrl|cmd|right]    a press there: with Ctrl or Command, or the right button
//   drive cursor                        the pointer's shape now: arrow, hand, ibeam or other
//   drive read <pid>                    the words a picture of the app's first window shows, read
//                                       as a person reads them: "x y w h|words" a line, on screen
//   drive shot <pid> <out.png>          a picture of the app's first window
//   drive said <pid>                    every element with its frame and words, one a line
import AppKit
import ApplicationServices
import CoreGraphics
import Foundation
import Vision

func fail(_ s: String) -> Never {
    FileHandle.standardError.write((s + "\n").data(using: .utf8)!)
    exit(1)
}

let keyCodes: [String: CGKeyCode] = [
    "q": 12, "w": 13, "return": 36, "escape": 53, "n": 45, "p": 35, "`": 50, "b": 11, "v": 9,
]

/// The modifiers and key code of a combo such as cmd+shift+b, or exit saying which part is unknown.
func combo(_ text: String) -> (CGEventFlags, CGKeyCode) {
    let parts = text.lowercased().split(separator: "+")
    var flags: CGEventFlags = []
    for m in parts.dropLast() {
        switch m {
        case "cmd": flags.insert(.maskCommand)
        case "shift": flags.insert(.maskShift)
        case "alt", "option": flags.insert(.maskAlternate)
        case "ctrl": flags.insert(.maskControl)
        default: fail("drive: unknown modifier \(m)")
        }
    }
    guard let key = parts.last, let code = keyCodes[String(key)] else { fail("drive: unknown key in \(text)") }
    return (flags, code)
}

let args = CommandLine.arguments
guard args.count >= 2 else { fail("drive: no command") }

func attribute(_ e: AXUIElement, _ name: String) -> AnyObject? {
    var value: AnyObject?
    return AXUIElementCopyAttributeValue(e, name as CFString, &value) == .success ? value : nil
}

func words(_ e: AXUIElement) -> [String] {
    [kAXTitleAttribute, kAXDescriptionAttribute, kAXValueAttribute, kAXLabelValueAttribute]
        .compactMap { attribute(e, $0) as? String }
        .filter { !$0.isEmpty }
}

func frame(_ e: AXUIElement) -> CGRect? {
    guard let p = attribute(e, kAXPositionAttribute), let s = attribute(e, kAXSizeAttribute)
    else { return nil }
    var point = CGPoint.zero
    var size = CGSize.zero
    AXValueGetValue(p as! AXValue, .cgPoint, &point)
    AXValueGetValue(s as! AXValue, .cgSize, &size)
    return CGRect(origin: point, size: size)
}

/// Every element under `root`, depth first, to a depth egui's trees don't pass.
func walk(_ root: AXUIElement, _ depth: Int = 0, _ visit: (AXUIElement) -> Bool) -> Bool {
    if visit(root) { return true }
    if depth > 40 { return false }
    for child in (attribute(root, kAXChildrenAttribute) as? [AXUIElement]) ?? [] {
        if walk(child, depth + 1, visit) { return true }
    }
    return false
}

func app(_ pid: String) -> AXUIElement {
    guard let p = Int32(pid) else { fail("drive: not a pid: \(pid)") }
    let element = AXUIElementCreateApplication(p)
    // egui's accessibility tree is built only once something asks for it.
    AXUIElementSetAttributeValue(element, "AXEnhancedUserInterface" as CFString, kCFBooleanTrue)
    AXUIElementSetAttributeValue(element, "AXManualAccessibility" as CFString, kCFBooleanTrue)
    return element
}

func find(_ pid: String, _ wanted: String) -> AXUIElement? {
    let root = app(pid)
    var found: AXUIElement?
    // The tree can take a moment to appear after it's first asked for.
    for _ in 0..<20 {
        _ = walk(root) { e in
            if words(e).contains(wanted) { found = e; return true }
            return false
        }
        if found != nil { return found }
        usleep(150_000)
    }
    return nil
}

func post(_ type: CGEventType, _ at: CGPoint, _ flags: CGEventFlags = [],
          _ button: CGMouseButton = .left) {
    let e = CGEvent(mouseEventSource: nil, mouseType: type, mouseCursorPosition: at,
                    mouseButton: button)
    e?.flags = flags
    e?.post(tap: .cghidEventTap)
}

/// The point and modifier a move or click names: `x y [ctrl|cmd|right]`.
func spot(_ usage: String) -> (CGPoint, CGEventFlags, Bool) {
    guard args.count >= 4, let x = Double(args[2]), let y = Double(args[3]) else { fail(usage) }
    var flags: CGEventFlags = []
    var right = false
    for word in args.dropFirst(4) {
        switch word {
        case "ctrl": flags.insert(.maskControl)
        case "cmd": flags.insert(.maskCommand)
        case "right": right = true
        default: fail(usage)
        }
    }
    return (CGPoint(x: x, y: y), flags, right)
}

/// Each of the system's cursors by its hot spot and size, which tell them apart.
func shape(_ c: NSCursor) -> String {
    "\(c.hotSpot.x),\(c.hotSpot.y),\(c.image.size.width),\(c.image.size.height)"
}

switch args[1] {
case "trusted":
    print(AXIsProcessTrusted(), CGPreflightPostEventAccess(), CGPreflightScreenCaptureAccess())
case "locked":
    // A locked screen shows no app's windows, and nothing can be pressed in them.
    let session = CGSessionCopyCurrentDictionary() as? [String: Any] ?? [:]
    print((session["CGSSessionScreenIsLocked"] as? Bool) ?? false)
case "quit":
    guard args.count == 3, let p = Int32(args[2]),
        let running = NSRunningApplication(processIdentifier: p)
    else { fail("drive: no app with that pid") }
    print(running.terminate())
case "frontmost":
    // The pid of the app in front, so a check can stop rather than type into another one.
    print(NSWorkspace.shared.frontmostApplication?.processIdentifier ?? 0)
case "front":
    guard args.count == 3, let p = Int32(args[2]),
        let running = NSRunningApplication(processIdentifier: p)
    else { fail("drive: no app with that pid") }
    print(running.activate())
case "keycheck":
    // Whether a combo is one `key` can send, with nothing sent: for a trial run with no window.
    guard args.count == 3 else { fail("drive: keycheck cmd+q") }
    _ = combo(args[2])
    print("ok")
case "key":
    guard args.count == 4, let p = Int32(args[2]) else { fail("drive: key <pid> cmd+q") }
    let (flags, code) = combo(args[3])
    NSRunningApplication(processIdentifier: p)?.activate()
    usleep(300_000)
    for down in [true, false] {
        let e = CGEvent(keyboardEventSource: nil, virtualKey: code, keyDown: down)
        e?.flags = flags
        e?.postToPid(p)
        usleep(30_000)
    }
    print("sent")
case "type":
    guard args.count == 4, let p = Int32(args[2]) else { fail("drive: type <pid> <words>") }
    // Send the physical keys of the US layout used by these checks. A sequence
    // of key-code zero events can be read as repeated A by native views.
    let rows: [(String, String, [CGKeyCode])] = [
        ("abcdefghijklmnopqrstuvwxyz", "ABCDEFGHIJKLMNOPQRSTUVWXYZ",
         [0,11,8,2,14,3,5,4,34,38,40,37,46,45,31,35,12,15,1,17,32,9,13,7,16,6]),
        ("1234567890", "!@#$%^&*()", [18,19,20,21,23,22,26,28,25,29]),
        ("-=[];',./ ", "_+{}:\"<>? ", [27,24,33,30,41,39,43,47,44,49]),
    ]
    for c in args[3] {
        guard NSWorkspace.shared.frontmostApplication?.processIdentifier == p else {
            fail("drive: another app is now in front")
        }
        var key: (CGKeyCode, CGEventFlags)?
        for (lower, upper, codes) in rows {
            if let i = Array(lower).firstIndex(of: c) { key = (codes[i], []); break }
            if let i = Array(upper).firstIndex(of: c) { key = (codes[i], .maskShift); break }
        }
        let units = Array(String(c).utf16)
        for down in [true, false] {
            let e = CGEvent(keyboardEventSource: nil, virtualKey: key?.0 ?? 0, keyDown: down)
            e?.flags = key?.1 ?? []
            e?.keyboardSetUnicodeString(stringLength: units.count, unicodeString: units)
            e?.postToPid(p)
            usleep(15_000)
        }
    }
    print("typed")
case "find", "press":
    guard args.count == 4 else { fail("drive: \(args[1]) <pid> <words>") }
    guard let e = find(args[2], args[3]) else { fail("drive: nothing says \(args[3])") }
    if args[1] == "press" {
        let r = AXUIElementPerformAction(e, kAXPressAction as CFString)
        if r != .success {
            // Some of egui's widgets take a click, not an action.
            guard let f = frame(e) else { fail("drive: \(args[3]) can't be pressed (\(r.rawValue))") }
            let at = CGPoint(x: f.midX, y: f.midY)
            post(.mouseMoved, at)
            usleep(50_000)
            post(.leftMouseDown, at)
            usleep(50_000)
            post(.leftMouseUp, at)
        }
        print("pressed")
    } else if let f = frame(e) {
        print(Int(f.minX), Int(f.minY), Int(f.width), Int(f.height))
    }
case "window":
    guard args.count == 3 else { fail("drive: window <pid>") }
    let root = app(args[2])
    var shown: CGRect?
    for _ in 0..<40 {
        if let w = (attribute(root, kAXWindowsAttribute) as? [AXUIElement])?.first {
            shown = frame(w)
        }
        if shown != nil { break }
        usleep(250_000)
    }
    guard let f = shown else { fail("drive: no window") }
    print(Int(f.minX), Int(f.minY), Int(f.width), Int(f.height))
case "drag":
    guard args.count >= 6, let x0 = Double(args[2]), let y0 = Double(args[3]),
        let x1 = Double(args[4]), let y1 = Double(args[5])
    else { fail("drive: drag x0 y0 x1 y1 [ms]") }
    let ms = args.count > 6 ? Double(args[6]) ?? 300 : 300
    let steps = max(Int(ms / 8), 2)
    post(.mouseMoved, CGPoint(x: x0, y: y0))
    usleep(100_000)
    post(.leftMouseDown, CGPoint(x: x0, y: y0))
    usleep(60_000)
    for i in 1...steps {
        let t = Double(i) / Double(steps)
        post(.leftMouseDragged, CGPoint(x: x0 + (x1 - x0) * t, y: y0 + (y1 - y0) * t))
        usleep(useconds_t(ms * 1000 / Double(steps)))
    }
    usleep(60_000)
    post(.leftMouseUp, CGPoint(x: x1, y: y1))
    print("dragged")
case "move":
    let (at, flags, _) = spot("drive: move x y [ctrl|cmd]")
    if !flags.isEmpty {
        // A modifier pressed where the pointer stands, as a person's hand does first.
        let e = CGEvent(source: nil)
        e?.type = .flagsChanged
        e?.flags = flags
        e?.location = at
        e?.post(tap: .cghidEventTap)
        usleep(30_000)
    }
    post(.mouseMoved, at, flags)
    print("moved")
case "click":
    let (at, flags, right) = spot("drive: click x y [ctrl|cmd|right]")
    post(.mouseMoved, at, flags)
    usleep(80_000)
    post(right ? .rightMouseDown : .leftMouseDown, at, flags, right ? .right : .left)
    usleep(60_000)
    post(right ? .rightMouseUp : .leftMouseUp, at, flags, right ? .right : .left)
    print("clicked")
case "cursor":
    // The system's cursors have their shapes only once the process is an app.
    _ = NSApplication.shared
    guard let now = NSCursor.currentSystem else { fail("drive: no system cursor") }
    let known: [(String, NSCursor)] = [
        ("arrow", .arrow), ("hand", .pointingHand), ("ibeam", .iBeam),
        ("resize-lr", .resizeLeftRight), ("resize-ud", .resizeUpDown),
    ]
    print(known.first(where: { shape($0.1) == shape(now) })?.0 ?? "other \(shape(now))")
case "shot":
    guard args.count == 4, let p = Int(args[2]) else { fail("drive: shot <pid> <out.png>") }
    let list = CGWindowListCopyWindowInfo([.optionOnScreenOnly], kCGNullWindowID) as? [[String: Any]] ?? []
    guard let w = list.first(where: {
        ($0[kCGWindowOwnerPID as String] as? Int) == p && ($0[kCGWindowLayer as String] as? Int) == 0
    }), let id = w[kCGWindowNumber as String] as? Int else { fail("drive: no window to take") }
    let task = Process()
    task.executableURL = URL(fileURLWithPath: "/usr/sbin/screencapture")
    task.arguments = ["-x", "-o", "-l\(id)", args[3]]
    try task.run()
    task.waitUntilExit()
    print(task.terminationStatus == 0 ? "taken" : "failed")
case "read":
    // Cellix's grid is drawn, not described to accessibility, so its words are read off a
    // picture of the window, as a person reads them.
    guard args.count == 3, let p = Int(args[2]) else { fail("drive: read <pid>") }
    let list = CGWindowListCopyWindowInfo([.optionOnScreenOnly], kCGNullWindowID) as? [[String: Any]] ?? []
    guard let w = list.first(where: {
        ($0[kCGWindowOwnerPID as String] as? Int) == p && ($0[kCGWindowLayer as String] as? Int) == 0
    }), let id = w[kCGWindowNumber as String] as? Int,
        let bounds = w[kCGWindowBounds as String] as? [String: Double]
    else { fail("drive: no window to read") }
    let png = NSTemporaryDirectory() + "drive-read-\(getpid()).png"
    let task = Process()
    task.executableURL = URL(fileURLWithPath: "/usr/sbin/screencapture")
    task.arguments = ["-x", "-o", "-l\(id)", png]
    try task.run()
    task.waitUntilExit()
    defer { try? FileManager.default.removeItem(atPath: png) }
    guard let image = NSImage(contentsOfFile: png)?.cgImage(forProposedRect: nil, context: nil, hints: nil)
    else { fail("drive: no picture to read") }
    let request = VNRecognizeTextRequest()
    request.recognitionLevel = .accurate
    request.usesLanguageCorrection = false
    try VNImageRequestHandler(cgImage: image).perform([request])
    let (x0, y0) = (bounds["X"] ?? 0, bounds["Y"] ?? 0)
    let (width, height) = (bounds["Width"] ?? 0, bounds["Height"] ?? 0)
    for seen in request.results ?? [] {
        guard let text = seen.topCandidates(1).first?.string else { continue }
        // Vision's box is a fraction of the picture, from its bottom left.
        let b = seen.boundingBox
        let x = x0 + b.minX * width, y = y0 + (1 - b.maxY) * height
        print(String(format: "%.0f %.0f %.0f %.0f|%@", x, y, b.width * width, b.height * height, text))
    }
case "said":
    // Every element with its frame, "role x y w h | words": what can be found, and where.
    guard args.count == 3 else { fail("drive: said <pid>") }
    _ = walk(app(args[2])) { e in
        let role = attribute(e, kAXRoleAttribute) as? String ?? "?"
        if let f = frame(e) {
            print(role, Int(f.minX), Int(f.minY), Int(f.width), Int(f.height), "|",
                  words(e).joined(separator: " | "))
        }
        return false
    }
default:
    fail("drive: unknown command \(args[1])")
}
