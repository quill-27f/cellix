// Runs the bundled axe-core (axe.min.js, unmodified) on the page and answers with each
// violation's nodes and where they are, in viewport CSS pixels.
(async () => {
  const result = await axe.run(document, { resultTypes: ['violations'] });
  const box = (target) => {
    try {
      const sel = target.length === 1 ? target[0] : null;
      const el = typeof sel === 'string' ? document.querySelector(sel) : null;
      if (!el) return null;
      const r = el.getBoundingClientRect();
      return [Math.round(r.left), Math.round(r.top), Math.round(r.width), Math.round(r.height)];
    } catch (e) { return null; }
  };
  return {
    version: axe.version,
    violations: result.violations.slice(0, 25).map((v) => ({
      id: v.id, impact: v.impact || 'minor', help: v.help, total: v.nodes.length,
      nodes: v.nodes.slice(0, 5).map((n) => ({
        target: n.target.map((t) => (Array.isArray(t) ? t.join(' ') : t)).join(' '),
        box: box(n.target),
        why: (n.failureSummary || '').split('\n').slice(1, 2).join('').trim().slice(0, 200),
      })),
    })),
  };
})()
