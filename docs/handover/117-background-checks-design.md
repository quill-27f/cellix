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
