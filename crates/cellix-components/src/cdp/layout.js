// Measures the page against the width a tab is emulating: `limit` is that width in CSS pixels.
// In a phone layout Chromium lays an overflowing page out at its content width, so
// `innerWidth` follows the content and cannot be the yardstick.
(async (limit) => {
  const root = document.documentElement;
  const content = Math.max(root.scrollWidth, document.body ? document.body.scrollWidth : 0);
  const path = (el) => {
    const parts = [];
    for (let n = el; n && n.nodeType === 1 && parts.length < 4; n = n.parentElement) {
      let part = n.localName;
      if (n.id) { parts.push(part + '#' + n.id); break; }
      const cls = (n.getAttribute('class') || '').trim().split(/\s+/).filter(Boolean)[0];
      if (cls) part += '.' + cls;
      parts.push(part);
    }
    return parts.reverse().join(' > ');
  };
  const over = new Map();
  if (content > limit) {
    for (const el of document.body ? document.body.querySelectorAll('*') : []) {
      const r = el.getBoundingClientRect();
      if (r.width > 0 && r.right > limit + 1) {
        over.set(el, [Math.round(r.left), Math.round(r.right)]);
        if (over.size >= 400) break;
      }
    }
  }
  // Keep the outermost offenders: an element inside another that sticks out is its victim.
  const offenders = [...over]
    .filter(([el]) => { for (let n = el.parentElement; n; n = n.parentElement) if (over.has(n)) return false; return true; })
    .slice(0, 20)
    .map(([el, [left, right]]) => [path(el), left, right]);
  const watch = (type) => new Promise((done) => {
    try {
      const seen = [];
      const o = new PerformanceObserver((l) => seen.push(...l.getEntries()));
      o.observe({ type, buffered: true });
      setTimeout(() => { o.disconnect(); done(seen); }, 0);
    } catch (e) { done([]); }
  });
  const shifts = (await watch('layout-shift')).filter((s) => !s.hadRecentInput);
  const lcp = (await watch('largest-contentful-paint')).pop();
  const nav = performance.getEntriesByType('navigation')[0];
  const fcp = performance.getEntriesByName('first-contentful-paint')[0];
  const ms = (n) => (n === undefined ? null : Math.round(n));
  return {
    content, limit, inner: innerWidth, offenders,
    shift: Math.round(shifts.reduce((a, s) => a + s.value, 0) * 1000),
    shifts: shifts.length,
    worst: shifts.slice().sort((a, b) => b.value - a.value).slice(0, 3).map((s) => [
      Math.round(s.value * 1000),
      (s.sources || []).slice(0, 1).map((x) => x.node ? path(x.node) : '').join(''),
    ]),
    timing: nav ? {
      ttfb: ms(nav.responseStart), dom: ms(nav.domContentLoadedEventEnd), load: ms(nav.loadEventEnd),
      fcp: ms(fcp && fcp.startTime), lcp: ms(lcp && lcp.startTime),
    } : null,
  };
})
