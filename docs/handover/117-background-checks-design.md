# #117 item 2 · Background UI checks: design (claude-browser, 17 December, draft)

Source: BROWSER-039.md §5. Nothing here is built. Wire additions need a minor from the lead.

## Where it sits

`crates/cellix-components/src/cdp.rs` owns every DevTools command an agent action can issue (`Page::act`, `Page::computer`). Desktop (Chromium over CDP) and the pixel terminal's browser both call it through the `Transport` trait, so each new verb is written once and runs on both. Wire: `cellix-wire::browser::{Verb, computer::Input}`.

## Wire additions (one minor, golden files)

Added to `computer::Input` (they act on the tab, like `Zoom`), each validated in `Input::validate`:

- `Emulate { what: Emulation }`, with `Emulation` one of: `Viewport{width,height,dpr,mobile,touch}`, `Device{name}` (preset table in the wire crate so both ends agree), `ColorScheme{light|dark}`, `ReducedMotion{bool}`, `ForcedColors{bool}`, `Print{bool}`, `Cpu{rate}`, `Network{preset|offline|latency,down,up}`, `Geo{lat,lon}`, `Timezone{id}`, `Locale{tag}`, `Reset`.
- `Capture { target: Full | Element{ref_or_selector} }` (viewport and `Zoom` already exist).
- `Audit { kind: Console | Requests | Axe | Vitals }`.
- Background tabs: `Verb::Open { url, background: bool }` and the tab list's `background` + owner name.

**Decision (claude-2, 18 Dec): emulation is the tab's state, not the session's.** DevTools drops overrides with its session and each action opens one, so the host keeps an `Emulated` per tab (Desktop `Web`, terminal browser by target) and `act` applies it first in every session; `Reset` clears it, closing the tab drops it. An agent can emulate, click, scroll and capture as separate actions. A visible marker on the tab (with a clear control) is still to build. Wire minors are integers (dpr in hundredths, geo in millionths) because `Verb` is `Eq`.

`Sweep` is not a wire verb: the CLI runs it as Open (background) → Emulate → Navigate → Capture per cell, so a failed cell is reported alone.

## CDP mapping (cdp.rs)

| Verb | Commands |
|---|---|
| Viewport / Device | `Emulation.setDeviceMetricsOverride`, `setTouchEmulationEnabled`, `setEmitTouchEventsForMouse`, UA via `Emulation.setUserAgentOverride` |
| Scheme, motion, forced colors, print | `Emulation.setEmulatedMedia` (`prefers-color-scheme`, `prefers-reduced-motion`, `forced-colors`, media `print`) |
| CPU / network | `Emulation.setCPUThrottlingRate`, `Network.emulateNetworkConditions` |
| Geo / timezone / locale | `Emulation.setGeolocationOverride`, `setTimezoneOverride`, `setLocaleOverride` |
| Reset | the matching `clear*Override` calls; the tab also resets when its agent releases it |
| Full page | `Page.getLayoutMetrics` then `captureScreenshot` with `captureBeyondViewport` and a clip of the content size, bounded by the existing 32 MP cap |
| Element | `DOM.getBoxModel` for a ref or selector, scrolled into view, then `clip` |
| Console / requests | existing `Console` collector, filtered to errors; `Network.loadingFailed` and status ≥ 400 |
| Axe | inject the bundled axe-core into the isolated world, `axe.run`, map nodes to selectors and `DOM.getBoxModel` boxes |
| Vitals | `PerformanceObserver` for `layout-shift`, plus `PerformanceNavigationTiming` |

Coordinates stay in CSS px of the top-level viewport, so after `Emulate Viewport` a screenshot's size is the emulated viewport and clicks land where the picture shows.

## Background tabs

Terminal browser: a CDP target created with `Target.createTarget {background:true}` and never activated: no focus or pane change by construction. Desktop: an off-screen CEF browser (windowless) in `page.mm`, same CDP surface; promotion moves its content into a visible tab without reloading. Site approvals apply as for any tab; "Allow for this project" already covers local servers and forwarded SSH ports.

## Proof (red first)

Fixture site with breakpoints, a dark scheme and a deliberate overflow at ≤ 480 px. Test: a background tab at 390 px finds the overflow through `Audit axe`/layout and a screenshot, while the foreground tab stays on another URL and focus never moves. Run on Mac and Linux (terminal browser), local and over SSH; a Desktop scene for the tab list.

## Order

1. Emulation + captures in `cdp.rs` with terminal-browser tests (no Desktop build).
2. Audits, sweep, manifest, overflow fixture proof.
3. Desktop background tabs, tab list, plugin skill recipe (Claude Code, Codex, Gemini).

## Results (2026-12-22, claude-browser)

Each item with its proof, or the limitation it ships with. "Live" is `harness/x browser-linux`: the
real binary, a real Chromium in the Linux container, a fixture site, locally and over SSH.

| Item | Proof | Limitation |
|---|---|---|
| Emulation (viewport, DPR, touch, scheme, motion, forced colors, print, CPU and network, geo, timezone, locale, reset), kept per tab | Unit tests on a fake page (`cdp/tests.rs`, wire 1.22); live: set, click, scroll, read, reset in `browser_emulation.py` | Desktop's `page.mm` path is built by verify, not driven against a window in this pass |
| Full-page and element capture | Unit tests; live in the same script | Bounded by the 32 MP cap |
| Sweep with a manifest | Unit tests (`browser_cli/sweep`); live: sizes by schemes, a failed cell reported alone, the sweep's tab closed after | Takes a foreground tab, then closes it |
| Audit failures | Unit tests, red seen; live: the console error and the 404 listed, a plain `console.log` not | A subframe's failed load can appear, as `Log.entryAdded` has no frame |
| Audit layout | Unit tests, red seen (limit from the emulated width, not `innerWidth`); live at 390 px and in phone mode after a navigate: "the content is 600 px wide in 390 px", a layout shift, timings | |
| Audit axe | Unit tests, red seen; live: `image-alt` critical and `color-contrast` serious with boxes. axe-core 4.11.4 vendored unmodified, MPL-2.0 beside it; the binary holds its 564,211 bytes once (0.47% of a 120 MB release build) | |
| The overflow-bug fixture proof | `harness/live/audit.html` (600 px block at 390 px, a missing stylesheet, a console error, pale text, no alt, a late block): the three audits above on Linux, locally and over SSH | Mac and Desktop not rerun in this pass: `browser_flow.py` has the same fixture and needs `harness/guard.sh --gpu` |
| The plugin skill recipe | `cellix-browser-checks` in the Claude Code, Codex and Gemini plugins; tests that each unpacks it and that every command it names is in the CLI's help | No agent has been run with it loaded |
| An older Desktop | "Update Desktop to audit pages" at once (`a_desktop_before_the_audits_is_told_so_at_once`, wire 1.36) | |
| Background tabs | Not built | The terminal browser can't: Electron answers `Target.createTarget` with "Not supported". Desktop's off-screen CEF browser is #161 for 0.41, with its own design. Release notes say so |
