---
name: cellix-browser-checks
description: Check a web page you are building from Cellix's browser: look at it at phone, tablet and desktop sizes in light and dark, then run the audits (console and network failures, layout overflow, layout shift and timings, axe accessibility) with `cellix browser`. Use when a page or a front-end change must be checked for responsive layout, accessibility or load errors before you call it done, or when the person reports a bug that shows only at one size.
---

# Checking a page in Cellix's browser

`cellix browser` drives the browser tab the person can see beside you, in Cellix's terminal
browser or in Desktop. The person approves each site once; if they decline, the command says not to
retry: don't, and leave sign-ins to them. A preview of your dev server is `cellix browser preview URL
-- PROGRAM`; it runs until Ctrl+C.

## The recipe

1. **Open it.** `cellix browser open URL` prints the tab; pass `--tab ID` after `browser` to every
   later command so a second tab can't take it.
2. **Look at every size at once.** `cellix browser sweep URL --out DIR` takes a full-page picture
   at 390x844, 768x1024 and 1280x800 in light and dark and writes `DIR/manifest.json`. Read the
   manifest, then each picture. A cell that failed is reported alone: look at that one first.
   Other sizes: `--sizes 360x640,1440x900`; one scheme: `--schemes dark`.
3. **Reproduce at the size that broke.** `cellix browser --tab ID emulate size 390 844 --dpr 3
   --mobile --touch`, then `navigate URL` again so the page lays out for it. The emulation stays
   through clicks and scrolls, and the tab shows an Emulating line with a Clear button. Also
   `emulate scheme dark`, `motion on`, `forced-colors on`, `print on`, `cpu 4`, `network 150
   1600000 750000`, `offline`, `locale de-DE`, `timezone Europe/Berlin`, `geo 52.5 13.4`.
4. **Audit.** Each prints a few lines you can act on:
   - `audit failures`: console errors and asserts, uncaught exceptions, and requests that came
     back 400 or more or never answered, each with its address. Plain `console.log` isn't one.
   - `audit layout`: what sticks out past the width you emulate ("the content is 600 px wide in
     390 px", with the outermost elements), the layout shift (the sum and the worst three
     shifts) and the load timings. Run it **after** emulating: it compares with the emulated
     width, not with the page's own, since a phone lays an overflowing page out as wide as its
     content.
   - `audit axe`: axe-core's violations by impact, each with the first five elements' selector,
     box `[x y w h]` in the same pixels as `click`, and why. Take the boxes to `capture element
     SELECTOR PATH` or `zoom` to see them.
5. **Fix, then repeat from step 3.** Finish with `emulate reset`, and `close` a tab you opened.

## Notes

- Coordinates are viewport CSS pixels. Take a screenshot, act, then check the next screenshot.
- `capture full PATH` takes the whole page, `capture element SELECTOR PATH` one element.
- `read`, `tree --interactive`, `find TEXT`, `console` and `network` read the page without
  pictures; `click REF`, `type REF TEXT` and `form-input REF TEXT` act on a reference from them.
- The terminal browser works on the visible tab only: it has no background tabs.
- "Update Desktop to audit pages" means the person's Desktop is older than the audits: say so,
  and use `console` and `network` meanwhile.
