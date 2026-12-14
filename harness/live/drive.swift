// Drives real macOS apps for harness/live/hand.py: what a person's hands do, through the
// accessibility API and posted events, which macOS allows only a process it trusts (the
// terminal it runs in needs Accessibility and Screen Recording in System Settings).
//
//   drive trusted                       prints "ax post capture", each true or false
//   drive locked                        whether the screen is locked
//   drive quit <pid>                    asks the app to quit, as the Dock's Quit does
//   drive key <pid> cmd+q               the keys, to that app
//   drive find <pid> <words>            prints "x y w h" of the first element saying them
//   drive press <pid> <words>           presses it
//   drive window <pid>                  prints "x y w h" of the app's first window
//   drive front <pid>                   brings the app to the front
//   drive drag x0 y0 x1 y1 [ms]         a held drag, over ms milliseconds (300)
//   drive shot <pid> <out.png>          a picture of the app's first window
//   drive said <pid>                    every element with its frame and words, one a line
import AppKit
import ApplicationServices
import CoreGraphics
import Foundation

func fail(_ s: String) -> Never {
    FileHandle.standardError.write((s + "\n").data(using: .utf8)!)
    exit(1)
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

func post(_ type: CGEventType, _ at: CGPoint) {
    CGEvent(mouseEventSource: nil, mouseType: type, mouseCursorPosition: at, mouseButton: .left)?
        .post(tap: .cghidEventTap)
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
case "front":
    guard args.count == 3, let p = Int32(args[2]),
        let running = NSRunningApplication(processIdentifier: p)
    else { fail("drive: no app with that pid") }
    print(running.activate())
case "key":
    guard args.count == 4, let p = Int32(args[2]) else { fail("drive: key <pid> cmd+q") }
    let parts = args[3].lowercased().split(separator: "+")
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
    let codes: [String: CGKeyCode] = ["q": 12, "w": 13, "return": 36, "escape": 53, "n": 45]
    guard let key = parts.last, let code = codes[String(key)] else { fail("drive: unknown key") }
    NSRunningApplication(processIdentifier: p)?.activate()
    usleep(300_000)
    for down in [true, false] {
        let e = CGEvent(keyboardEventSource: nil, virtualKey: code, keyDown: down)
        e?.flags = flags
        e?.postToPid(p)
        usleep(30_000)
    }
    print("sent")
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
