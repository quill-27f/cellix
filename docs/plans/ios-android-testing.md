# iOS and Android testing in Cellix (0.43, to-do #135)

Written 30 December 2026. Nothing here is built, and no simulator was booted for it.

What the person asked: "I would like to add two new features, iOS tests, Android tests within
Cellix similar to Browser tests. If the machine supports iOS tests (like mac) it should be enabled
and should open as a side bar, same valid for android and with the same setup of browser so if its
vitrine or SSH these devices data should be in the remote machine rather than the main machine for
privacy."

## 1. Recommendation

Build one **Device pane** beside the editor, with iOS and Android behind the same small contract.

- **The device runs on the workspace's machine.** The workspace's server starts it, talks to it and
  keeps its data. A window gets a picture and sends touches and keys over the connection it already
  has. If that machine can't run the device, the pane says why. It never uses another machine.
- **Android uses Google's own emulator interface** (its local gRPC service) for picture and touch,
  and `adb` for keys, apps, logs and the screen's structure. This is the lower-risk half.
- **iOS uses Apple's supported tools only in the first release:** `simctl` for the device and its
  picture, and a small XCUITest driver for touch, text and structure. This gives a slower picture
  than Apple's private screen interface, but input through private interfaces has broken in both of
  the last two major Xcode versions.
- **Agents use `cellix device …`**, shaped like `cellix browser …`, with the same approval,
  visible actions and Take over.
- **A project's own tests** (XCUITest, Gradle/Espresso, Maestro) run through
  `cellix device test -- COMMAND`, and their results open in the pane.

**Riskiest assumption:** that Apple's supported tools alone can carry an iOS pane a person is happy
to use, on a Mac reached over SSH, with Xcode 27's Device Hub open or closed. The first task is a
small spike that tests exactly that. Android and the shared parts don't depend on its result.

## 2. What runs where

| Workspace's machine | iOS | Android |
|---|---|---|
| Mac with full Xcode and an iOS runtime | Yes | Yes, with the SDK, an image and a virtual device |
| Mac with only the command line tools | No: "Install Xcode" | As above |
| Linux, x86-64, with usable KVM | No: needs a Mac | Yes, with the SDK, an image and a virtual device |
| Linux without KVM (many containers and cloud boxes) | No: needs a Mac | No: "This machine has no hardware virtualization" |
| Linux on ARM | No: needs a Mac | Treat as no until an official emulator is confirmed |
| Windows | No | Later: Windows work is paused |

**Both beliefs in the brief hold.**

- iOS: Xcode 27.3 "requires a Mac running macOS Tahoe 26.6 or later" [1]. Apple's agreement allows its
  software "only for execution on an Apple-branded product running macOS" [2].
- Android: Google documents KVM as the acceleration on Linux and Hypervisor.framework on a Mac [3].
  Without it the emulator can run, but must translate code block by block, which Google says "can
  be quite slow". We should refuse that case and give the reason. Google also says an accelerated
  emulator can't run inside another VM [3]. In practice nested virtualization exists: AWS names
  Android Studio emulators as a use for it, on listed Intel instance types with the option turned
  on [4], and Google Cloud supports nested KVM when enabled [5]. So **test the machine, never guess
  from its name.**

Checks, all read-only: `xcode-select -p`, `xcodebuild -version`, `simctl list runtimes`; and
`emulator -accel-check`, `-list-avds`, `adb version`. Look for the Android SDK in `ANDROID_HOME`,
`ANDROID_SDK_ROOT` and its usual folders, not just PATH: on this Mac both tools are installed and
work, but neither is on PATH. Cellix installs nothing and accepts no licence for the person.

## 3. Privacy

| Data | Where it lives |
|---|---|
| Device, installed apps, app data, accounts, clipboard | Workspace's machine only |
| Screenshots, recordings, logs, test results | Workspace's machine only, in files private to the user |
| Approvals for a device or app | Workspace's machine |
| Live picture | Sent to windows showing the pane; newest frame kept in memory only |
| Taps and keys | Sent to the workspace's machine; never logged |

**What Desktop may keep:** the last decoded picture, in memory. It is dropped when the pane is
hidden or closed, the device changes, the connection drops, or Desktop quits. After a dropped
connection the pane shows "Not connected", not an old picture. Desktop writes no frame, log or
screen text to disk, settings, diagnostics or notifications. "Save to this Mac" is a separate,
explicit press by the person, as for browser downloads. A terminal workspace over SSH also sends
the picture to the person's terminal, whose own memory Cellix can't clear.

**No silent fallback.** Every request carries the workspace server's identity. If the remote
machine can't run the device, the pane names the machine and the reason, and offers no local start.

**On a shared remote machine:**

- Start the emulator with its gRPC service on loopback and `-grpc-use-token`. The installed
  emulator documents both. Never use the bare `-grpc` option, which turns its default token off.
- `adb`'s server listens on local TCP port 5037 [6], which other users of the machine may be able to
  reach. `adb -L` accepts another socket. Try a private one; if that doesn't work, say so in the pane.
- Pass `-no-audio` and `-no-metrics`, both in the installed emulator's help.
- Don't sync the clipboard. Paste sends only what the person pastes.

## 4. iOS: picture, touch and structure

### What Apple supports

`simctl` can create, boot, shut down and erase devices; install, launch and stop apps; open links;
take screenshots; record video; and set privacy, location, appearance and text size. Its help has
**no command for touch, keys or the accessibility tree**. `devicectl` in Xcode 27 adds screenshots,
recordings, orientation and more, but its command list has no touch either.

XCUITest is Apple's supported way to act on an app. It has taps and drags at coordinates, typing,
screenshots and a structure snapshot [7][8].

Xcode 27 also has its own agent tools. Agents "can now boot simulators, install and launch apps,
synthesize touch events, and capture screenshots" [9]. Outside agents reach Xcode through
`xcrun mcpbridge`, after the person allows it in Xcode's settings, with the project open [10]. A
headless mode is a preview and is turned on with `sudo` [9]. It's a good tool for an agent, but not
a base for the pane: it has its own permission system and I found no live picture in it.

### Why not the private interfaces

Most tools that show a fast simulator read its screen, and send touches, through Apple's private
SimulatorKit and CoreSimulator frameworks. The touch side keeps breaking:

- Baguette says the call idb and AXe relied on stopped working with iOS 26 [11].
- Xcode 27 replaced Simulator.app with **Device Hub**, which starts its own input service in each
  device. Older-style touches then report success and do nothing. Baguette's repair restarts the
  device's input and home screen, closing running apps [12]. serve-sim documents the same [13].
- An October 2026 report found screen-level clicks failing on Xcode 27.1 while Maestro's taps, which
  go through an XCUITest runner, worked on the same simulator [14].

Apple's agreement also bars reverse engineering its software, and making it available over a network
"where they could be run or used by multiple computers at the same time" [2]. I'm not a lawyer. This
is a reason to prefer public tools and one viewing machine at a time, and to ask before going further.

### Recommendation

| Need | First release | If the spike shows it's too slow |
|---|---|---|
| Picture | `simctl io screenshot` in a loop, or `recordVideo` if it can be read live | Ask the person about a private, read-only picture helper in its own process |
| Tap, swipe, text | Our XCUITest driver, public calls only | Same; no private input |
| A person's drag | Sent when the button is released | Live dragging can wait |
| Structure | XCUITest `snapshot()` | Same |

The driver's source ships with Cellix and is built with the person's own Xcode, on the workspace's
machine, then kept per Xcode version. That avoids shipping Apple's code and mismatched versions. The
first start is therefore slower and must show progress.

Known weakness: Maestro has an open report of typing killing its iOS driver on iOS 27.2 [15], so an
XCUITest driver isn't trouble-free. Cellix must notice a dead driver, say so and restart it, never
repeating an action that may have landed.

### Tools considered (checked on GitHub, 30 December 2026)

| Tool | Licence | State | Use |
|---|---|---|---|
| idb | MIT | v1.8.0, 30 November | Reference; private frameworks |
| Baguette | Apache-2.0 | v0.7.0, 27 December | Best reference for both platforms; private frameworks |
| serve-sim | Apache-2.0 | Changed 29 December | Reference for slow links |
| SimDeck | MIT | v0.2.2, 18 December | Reference; private frameworks |
| AXe | GPL-3.0 | v2.4.1, 27 December | Don't copy or link: Cellix is MIT or Apache-2.0 |
| WebDriverAgent | BSD | v16.15.3, 16 October | Fallback if our driver proves costly |
| mobile-mcp | Apache-2.0 | 1.0.25, 30 December | An agent can use it by itself; not a base |

Don't depend on any of them at run time. They move quickly, have their own servers and approvals,
and would each need installing on every remote machine.

## 5. Android: picture, touch and structure

| Way | For | Against |
|---|---|---|
| **Emulator gRPC** | Ships with the emulator; `streamScreenshot`, `sendTouch` with several fingers, clipboard, location; token protected | Google's file calls it "experimental" and says it may change without notice; emulators only |
| `adb` alone | Stable, documented | Too slow for a live picture |
| scrcpy's server | Apache-2.0, very active, compressed video, also works on real phones | Client and server must be exactly the same version; its protocol is internal and may change at any time [16] |

**Recommendation: gRPC for picture and touch, `adb` for the rest.** The interface file is
Apache-2.0 and installed beside the emulator. Check the methods at start, and refuse an unknown
version with a clear message. Keep scrcpy for real phones, later.

Baguette did this in November and reports two useful facts [17]: a raw full-size picture is about
10 MB, so ask for a smaller one or use shared memory; and key events sent by gRPC are dropped on
phone profiles without a hardware keyboard, so use `adb` for keys.

**Structure:** `adb shell uiautomator dump`, parsed to the same shape as iOS. It's one snapshot at a
time and can be slow on a moving screen, so read it on request, not per frame.

## 6. The pane

The person picks the look on the design canvas before it's built (task 2). What it must hold:

- device picker, saying which machine it's on; Start, Stop, Home, Back on Android, Rotate, Screenshot
- the live screen, with touches by mouse and keys going to the device when it has the keyboard
- who is driving, the agent's last touch, and Take over
- Tests and Logs, and the empty, starting, unavailable and disconnected states

It's one pane with a device picker, not two sidebars. It opens beside the editor like the browser,
and stays unavailable, with the reason, where neither platform can run.

It's a new surface, so it's built for the state route only (`docs/plans/client-drawing.md`,
section 9). The device, its state, the test rows and the structure are typed rows. A press names the
device, its run and the picture it was made on, so a late tap can't land after a restart or a
rotation. An older window or server gets a plain "update Cellix" line.

**In a terminal:**

| Terminal | Gets |
|---|---|
| With pictures (Kitty graphics) | A still that refreshes after each action and at a slow rate; clicks work |
| Text only | Device state, the screen's structure as a list whose rows can be pressed, typing, tests, logs and Screenshot to a file. It says that the picture needs a terminal with graphics or Desktop |

So everything except seeing the pixels works on the cell tier.

## 7. What agents can do

One command, `cellix device`, with the browser's words wherever the action is the same:

```
cellix device status | list
cellix device start NAME | stop
cellix device [--device ID] install PATH | launch APP | terminate APP | open URL
cellix device [--device ID] screenshot PATH | tree [--interactive] | find TEXT
cellix device [--device ID] tap REF | tap X Y | swipe X0 Y0 X1 Y1 | type TEXT | key NAME
cellix device [--device ID] rotate DIR | scheme light|dark | logs
cellix device test [--device ID] -- PROGRAM [ARG ...]
```

- `tap`, not `click`: it's what mobile tools call it. References come from `tree` and `find`.
- `status` explains what's missing on this machine, so an agent doesn't try to install it.
- The set is closed, as for the browser: no general shell, `adb` or `simctl` command.
- Paths belong to the calling machine, which is the device's machine.
- Exit code 75 still means "a question is already up, try again".

**Approval**

- The first start or action asks. The default is no. Choices are Once and Allow for this project.
- A grant covers one device and one app (its bundle ID or package name). That's the counterpart of
  the browser's site. Check which app is in front before each action and before returning its
  screen or text.
- System settings, app stores, wallets and password apps are off limits to agents. Signing in stays
  with the person. `open` with a web address goes through the browser's existing site rules.
- A device the person started is asked about every time, since it may hold their own accounts.
- Take over cancels what's queued and refuses agents until control is given back.

An agent that can already run shell commands can call `adb` or `simctl` itself. This approval covers
Cellix's commands; the agent's own command permissions cover the rest. The docs should say so.

## 8. A project's own tests

`cellix device test -- PROGRAM …` runs the project's command in the caller's folder, as
`cellix browser preview` does, and tells it which device to use. It doesn't invent build settings.

| Tests | Result read from |
|---|---|
| XCUITest | The `.xcresult` bundle, through `xcresulttool get test-results`, present in Xcode 27.3 |
| Espresso and other instrumented tests | Gradle's XML files in `build/outputs/androidTest-results/connected/` [18] |
| Maestro | JUnit XML from `--format junit` [19] |

The pane lists passed, failed and skipped tests, with the message, a link to the file and line when
the result has one, and the failure's screenshot. "Send to agent" works as it does for a comment.

Maestro is Apache-2.0, needs Java 17 and collects analytics unless `MAESTRO_CLI_NO_ANALYTICS` is
set [19]. Use the person's own install, set that variable, and don't bundle it.

Apple warns that parallel tests may run on simulators you can't see [9]. Show those as results only.

## 9. Speed and connection

Budgets to test against (**my targets, not measurements**):

| | Same machine | SSH or Vitrine |
|---|---|---|
| Picture, moving | Android 20 a second; iOS 5 or more | 5 to 10 a second |
| Picture, still | Nothing sent | Nothing sent |
| Data | – | At most 4 Mbit/s, less when slow |
| Tap to visible change | Under 300 ms Android, 500 ms iOS | The same plus one round trip |

- Start with JPEG at the pane's size, about half the device's width. It's simple, works on every
  system and avoids a video codec. H.264 comes later if the measurements call for it; serve-sim caps
  its H.264 at 5 Mbit/s over a tunnel [20], so this range is realistic.
- One frame in flight per window. A new frame replaces a waiting one, and the window acknowledges
  each. A slow link gets fewer pictures, never late ones.
- Typing and workspace updates always go first. On Vitrine's shared console, pictures take a
  low-priority channel with a limited window, as forwarded browser ports do now. No second
  connection is opened.
- Only one window gets the live picture: the one with input. Others say where it's shown.

## 10. Cost and lifecycle

Google recommends 16 GB of RAM and 16 GB of disk for the emulator [21]. The Android devices on this
Mac are each set to 2 GB of memory, before the emulator's own use. On disk here, the emulator is
1.2 GB and the system images 3.8 GB. iOS memory use wasn't measured, because that needs a boot; the
spike does it.

- **One running device per workspace** in the first release. Before a start, compare free memory
  with the need and warn. Show each device on the Machine page under its workspace.
- **Whoever started it owns it.** Record what Cellix starts, with its process and start time. Cellix
  stops only those. A device that was already on is labelled "Started outside Cellix". It can be used
  after approval, but never stopped, erased or reconfigured by Cellix.
- **Cellix's own iOS devices** go in a separate set (`simctl --set`), so they don't mix with the
  person's. The spike must check that XCUITest and Device Hub behave with that.
- **Android** runs one of the person's virtual devices without a window. If that one is already
  running outside Cellix, offer to use it rather than start a copy.
- Closing the pane hides it. The device stops 15 minutes after its last use by a person, agent or
  test, or when the workspace ends. A dropped connection doesn't stop it at once.
- After a server crash, the next one takes back a device only if process and start time both match.
  The emulator's `-idle-grpc-timeout` is the backstop.
- Quitting Device Hub can shut down every booted simulator [12]. Treat that as a normal stop.

## 11. Testing it

1. **A fake device** speaks the same contract: a small drawn app with a button, a field, a list and
   a structure. App, state-route, PTY and Desktop tests use it on Linux and macOS alike, in every
   check. It can also be slow, crash, rotate, change app mid-action and return late frames.
2. **Fake tools** (`simctl`, `xcodebuild`, `adb`, `emulator`, a small gRPC server) test the real
   adapters, with saved result files. Tests must prove that the fake ran, and never see the person's
   own devices, SDK or `adb` server.
3. **Privacy tests** put a marker on the fake remote screen, then search the local home, cache,
   settings, logs and crash folders for it.
4. **Real devices** run in `harness/x devices`, a new hand check that needs the person's yes. It
   isn't part of `verify`.

GitHub's Linux runners support Android hardware acceleration [22], so a nightly Android run is
possible later. Keep real simulators out of the required checks: slow and unsteady.

## 12. First release, and later

**0.43:** the pane; one iOS simulator or Android emulator at a time; tap, swipe, type, rotate,
screenshot, structure, logs; install, launch, open a link; light and dark; approval and Take over;
own tests with results; SSH and Vitrine; terminals.

**Later:** real devices by cable; H.264; live dragging and two-finger gestures on iOS; several
devices and size sweeps; network, location and language settings; video recording; audio and camera;
watch, TV and foldables; creating Android devices or installing SDK parts from Cellix; Windows; the
nightly real-device run. Nothing here puts Cellix on a phone or sends notifications to one.

If the iOS spike fails and the person says no to private interfaces, ship Android in 0.43 and give
iOS a still picture with taps, clearly labelled. Don't hold Android back.

## 13. Order of work

| # | Task | Needs |
|---|---|---|
| 1 | Spike: iOS on supported tools | – |
| 2 | Design on the canvas, picked by the person | – (uses 1's numbers) |
| 3 | Device contract, machine check and fake device | – |
| 4 | Start, stop and ownership | 3 |
| 5 | The pane in Desktop, on the state route | 2, 4 |
| 6 | Agent commands, approval and Take over | 5 |
| 7 | Android emulator | 4, 6 |
| 8 | iOS Simulator | 1, 4, 6 |
| 9 | SSH and Vitrine | 5, 6 |
| 10 | Terminals, with and without graphics | 2, 6 |
| 11 | A project's own tests and results | 6, 7, 8 |
| 12 | Whole-feature check and release notes | all |

**The spike passes** when, on a Cellix-owned simulator, with supported tools only: the picture
changes at least 5 times a second at half size; the median tap shows within 500 ms; 100 taps and 20
typed strings all land, with Device Hub closed, open, and opened midway; and it all works from an
SSH session, both with a person logged in at the Mac and with nobody logged in. It also records
memory, processor use and start time. It's throwaway code outside the product.

## 14. Decisions for the person

| Decision | Suggestion |
|---|---|
| May Cellix use Apple's private interfaces, if the spike finds the supported picture too slow? | Not in 0.43 for input. Decide on a read-only picture helper with the numbers in hand |
| Must both platforms ship together? | No. Aim for both, but ship Android if iOS isn't ready |
| May the spike boot simulators on this Mac, and use Remote Login to test SSH to itself? | Yes to booting a separate Cellix-owned device; Remote Login only for the test, turned on by the person |
| May agents use a device the person started? | Yes, but ask every time |
| When does an unused device stop? | 15 minutes after its last use |
| Which look? | Picked on the canvas, task 2 |

## 15. Not verified

- No device was booted. Every speed in section 9 is a target.
- Whether a simulator boots over SSH with nobody logged in. I found no Apple statement; the
  simulator service is per user, so it may need a login.
- Whether `recordVideo` can be read while recording, and how fast repeated screenshots are.
- Whether XCUITest and Device Hub work with a separate device set.
- Whether a private `adb` socket works with Gradle and Maestro.
- Official emulator support for Linux on ARM. I found none in 2026 sources.
- Whether the person's Vitrine machines have KVM. They weren't contacted. `emulator -accel-check`
  there will answer it, once the SDK is present.
- Statements about other tools come from their own documents; I didn't run them.

## Sources

Facts about command options come from the tools installed here: Xcode 27.3 (27C47), Android Emulator
37.2.12 and platform-tools 37.0.1. The rest was read on 30 December 2026.

1. https://developer.apple.com/documentation/xcode-release-notes/xcode-27_3-release-notes
2. https://www.apple.com/legal/sla/docs/xcode.pdf (opening note, 2.2, 2.5, 2.7)
3. https://developer.android.com/studio/run/emulator-acceleration
4. https://docs.aws.amazon.com/AWSEC2/latest/UserGuide/amazon-ec2-nested-virtualization.html
5. https://docs.cloud.google.com/compute/docs/instances/nested-virtualization/overview
6. https://developer.android.com/tools/adb
7. https://developer.apple.com/documentation/xcuiautomation/xcuicoordinate
8. https://developer.apple.com/documentation/xcuiautomation/xcuielementsnapshotproviding
9. https://developer.apple.com/documentation/xcode-release-notes/xcode-27-release-notes
10. https://developer.apple.com/documentation/xcode/giving-external-agents-access-to-xcode
11. https://github.com/tddworks/baguette
12. https://github.com/tddworks/baguette/blob/main/docs/features/device-hub/design.md
13. https://github.com/EvanBacon/serve-sim/blob/main/packages/serve-sim/README.md
14. https://forum.cursor.com/t/self-hosted-macos-worker-computer-use-clicks-on-xcode-27-device-hub-simulator-dont-register-as-taps-screenshots-work-android-emulator-works/176076
15. https://github.com/mobile-dev-inc/Maestro/issues/3757
16. https://github.com/Genymobile/scrcpy/blob/master/doc/develop.md
17. https://github.com/tddworks/baguette/blob/main/docs/features/android/design.md
18. https://developer.android.com/studio/test/command-line
19. https://docs.maestro.dev/llms-full.txt (reports, installation, environment variables)
20. https://github.com/EvanBacon/serve-sim/blob/main/docs/remote.md
21. https://developer.android.com/studio/run/emulator
22. https://docs.github.com/en/actions/reference/runners/github-hosted-runners

Other tools: https://github.com/meta/idb, https://github.com/NativeScript/SimDeck,
https://github.com/cameroncooke/AXe, https://github.com/appium/WebDriverAgent,
https://github.com/mobile-next/mobile-mcp, https://github.com/mobile-dev-inc/Maestro
